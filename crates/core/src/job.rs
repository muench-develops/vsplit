//! Separation jobs: a fixed pool of worker threads runs submitted tasks in order, with
//! status, progress and cancellation per job.

use std::collections::HashMap;
use std::fs;
use std::iter;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::audio::SourceReader;
use crate::band::{BandLimit, apply_band_filters, band_filters};
use crate::device::Device;
use crate::disk_space::{check_disk_space, free_bytes};
use crate::domain::{AudioBuffer, JobId, ModelId, OutputFormat, Stem};
use crate::download::ModelCache;
use crate::encode::{DEFAULT_NAMING, Level, StemWriter, named_path, output_path};
use crate::ensemble::{EnsembleMember, average_backends, check_ensemble};
use crate::error::{Error, ErrorReport, Result};
use crate::priority::Priority;
use crate::registry::{Estimate, ModelInfo, Registry};
use crate::run_info::{EnsembleInfo, RunInfo, StemFile, file_sha256};
use crate::segment::{CancellationToken, Phase, Segmentation, Stems, overlap_add};
use crate::separate::{Separator, separate};
use crate::verify::residual;

/// Work of one job: gets its cancellation token and a progress callback (0..1).
type Task = Box<dyn FnOnce(&CancellationToken, &mut dyn FnMut(f32)) -> Result<Outcome> + Send>;

/// Result of a finished job.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Outcome {
    /// Written files.
    pub outputs: Vec<PathBuf>,
    /// Estimated peak of the audio buffers in MiB, without the model itself.
    pub peak_memory_mb: Option<u64>,
    /// What the user should know about the run, such as a retry after running out of memory.
    pub notes: Vec<String>,
    /// Level of each written stem file, in the order of `outputs`; stems left out by
    /// [`SeparateRequest::skip_silent`] are only named in `notes`.
    pub levels: Vec<StemLevel>,
    /// Factor all stems were scaled by with [`Headroom::Normalize`]; dividing by it gives
    /// stems that add up to the original again.
    pub gain: Option<f32>,
    /// Whether every model of the run allows commercial use, see
    /// [`ModelInfo::commercial_use`]; `None` where no registry model was named.
    pub commercial_use: Option<bool>,
}

/// Level of one written stem, measured before the samples are converted to the output
/// format and after any [`Headroom`] gain.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StemLevel {
    /// Stem name as in the file name, e.g. `vocals` or `drums+bass`.
    pub stem: String,
    /// Highest sample in dBFS; above 0 is louder than full scale. `None` for silence.
    pub peak_dbfs: Option<f64>,
    /// Highest value between the samples in dBTP after ITU-R BS.1770-4 (four times
    /// oversampled); can be above `peak_dbfs`. `None` for silence.
    pub true_peak_dbtp: Option<f64>,
    /// Samples cut off at full scale by an integer format (WAV 16/24, FLAC); always 0 for `wav32f`.
    pub clipped_samples: u64,
    /// Loudness over the whole file as RMS in dBFS. `None` for silence.
    pub rms_dbfs: Option<f64>,
    /// Integrated loudness in LUFS after ITU-R BS.1770-4. `None` for silence, for audio
    /// shorter than 400 ms and when everything is below the -70 LUFS gate.
    pub loudness_lufs: Option<f64>,
    /// Loudness range in LU after EBU Tech 3342, rounded to 0.1 LU: how far the short-term
    /// loudness (3 s windows) varies. `None` for silence and audio shorter than 3 s.
    pub loudness_range_lu: Option<f64>,
    /// DC offset: largest absolute mean of a channel in dBFS, rounded to 0.1 dB. `None` for
    /// silence and a mean of exactly 0.
    pub dc_offset_dbfs: Option<f64>,
    /// Clipped peaks: runs of at least 3 equal samples in a channel at or above -1 dBFS
    /// and within 1 % of the highest sample.
    pub flat_peaks: u64,
    /// Gain applied for [`SeparateRequest::target_lufs`]; `None` without a target and for
    /// stems without a loudness value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f64>,
}

/// RMS below which a stem counts as nearly silent, e.g. drums of a song without drums.
pub const SILENT_RMS_DBFS: f64 = -60.0;

/// `amplitude` in dBFS rounded to 0.1 dB; `None` for 0.
pub(crate) fn dbfs_tenth(amplitude: f64) -> Option<f64> {
    (amplitude > 0.0).then(|| (200.0 * amplitude.log10()).round() / 10.0)
}

impl StemLevel {
    pub(crate) fn new(stem: String, level: Level) -> Self {
        Self {
            stem,
            peak_dbfs: db(level.peak),
            true_peak_dbtp: db(level.true_peak),
            clipped_samples: level.clipped,
            rms_dbfs: (level.sum_squares > 0.0)
                .then(|| 10.0 * (level.sum_squares / level.samples as f64).log10()),
            loudness_lufs: level.lufs,
            loudness_range_lu: level.lra,
            dc_offset_dbfs: dbfs_tenth(level.dc),
            flat_peaks: level.flat_peaks,
            gain_db: None,
        }
    }

    fn is_silent(&self) -> bool {
        self.rms_dbfs.is_none_or(|rms| rms < SILENT_RMS_DBFS)
    }

    fn silence_note(&self) -> String {
        match self.rms_dbfs {
            Some(rms) => format!("{} is nearly silent ({rms:.1} dBFS RMS)", self.stem),
            None => format!("{} is silent", self.stem),
        }
    }

    fn clipping_note(&self) -> Option<String> {
        (self.clipped_samples > 0).then(|| {
            format!(
                "{} peaks at {:+.1} dBFS; {} samples were clipped (headroom \"normalize\" avoids this)",
                self.stem,
                self.peak_dbfs.unwrap_or_default(),
                self.clipped_samples
            )
        })
    }

    /// Only when no sample clipped, which [`clipping_note`](Self::clipping_note) covers.
    fn true_peak_note(&self) -> Option<String> {
        let dbtp = self
            .true_peak_dbtp
            .filter(|&tp| tp > 0.0 && self.clipped_samples == 0)?;
        Some(format!(
            "{} has a true peak of {dbtp:+.1} dBTP; it can clip after D/A conversion or lossy encoding",
            self.stem
        ))
    }
}

/// Level in dB relative to full scale; `None` for silence.
fn db(peak: f32) -> Option<f64> {
    (peak > 0.0).then(|| 20.0 * f64::from(peak).log10())
}

/// What to do about stems louder than full scale.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Headroom {
    /// Write as is; integer formats clip and the outcome says so.
    #[default]
    Off,
    /// Scale all stems by one factor so the loudest peak stays at or below -0.1 dBFS.
    Normalize,
}

const TARGET_NOTE: &str =
    "target_lufs scales each stem by its own factor; the stems no longer add up to the original";

/// -0.1 dBFS, the loudest peak [`Headroom::Normalize`] leaves.
const HEADROOM_CEILING: f32 = 0.988_553_1;

impl From<Vec<PathBuf>> for Outcome {
    fn from(outputs: Vec<PathBuf>) -> Self {
        Self {
            outputs,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Queued,
    Running,
    /// Waits at its next checkpoint until resumed; a paused queued job holds its place.
    Paused,
    Done,
    Failed,
    Cancelled,
}

/// Snapshot of a job.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JobStatus {
    pub state: JobState,
    /// From 0 to 1.
    pub progress: f32,
    /// Written files, set when the job is done.
    pub outputs: Vec<PathBuf>,
    /// Set when the job is done, see [`Outcome`].
    pub peak_memory_mb: Option<u64>,
    pub notes: Vec<String>,
    /// Set when the job is done, see [`Outcome::levels`].
    pub levels: Vec<StemLevel>,
    /// Set when the job is done, see [`Outcome::commercial_use`].
    pub commercial_use: Option<bool>,
    /// Error of a failed job.
    pub error: Option<ErrorReport>,
    /// Seconds left, extrapolated from the time the progress so far took, so paused time
    /// does not count. Set while the job runs or is paused, once there is progress.
    pub eta_s: Option<f64>,
    /// Real-time factor: processing time per second of audio, if the job knows its length.
    pub rtf: Option<f64>,
    /// What the job is doing while it runs or is paused, as reported on its token.
    #[serde(flatten)]
    pub phase: Option<Phase>,
}

struct Entry {
    status: JobStatus,
    cancel: CancellationToken,
    started: bool,
    audio_s: Option<f64>,
    /// Time spent running, without the current stretch since `since`.
    active: Duration,
    since: Option<Instant>,
}

impl Entry {
    fn run(&mut self) {
        self.status.state = JobState::Running;
        self.since = Some(Instant::now());
    }

    fn halt(&mut self) {
        if let Some(since) = self.since.take() {
            self.active += since.elapsed();
        }
    }

    fn snapshot(&self) -> JobStatus {
        let mut status = self.status.clone();
        if matches!(status.state, JobState::Running | JobState::Paused) {
            status.phase = self.cancel.phase();
        }
        let p = f64::from(status.progress);
        if p > 0.0 {
            let active = self.active + self.since.map_or(Duration::ZERO, |t| t.elapsed());
            let whole_job = active.as_secs_f64() / p;
            status.rtf = self.audio_s.map(|audio_s| whole_job / audio_s);
            status.eta_s = matches!(status.state, JobState::Running | JobState::Paused)
                .then(|| whole_job * (1.0 - p));
        }
        status
    }
}

// shortcut: jobs stay listed for the process lifetime (a few hundred bytes each); prune finished ones if batches of many thousand files show up.
type Jobs = Mutex<HashMap<JobId, Entry>>;

/// Runs jobs in the background, at most `max_parallel` at a time, in submission order.
pub struct JobManager {
    jobs: Arc<Jobs>,
    queue: Sender<(JobId, Task)>,
    next_id: AtomicU64,
}

impl JobManager {
    /// Starts `max_parallel` workers (at least one).
    pub fn new(max_parallel: usize) -> Self {
        let (queue, receiver) = channel();
        let receiver = Arc::new(Mutex::new(receiver));
        let jobs = Arc::new(Jobs::default());
        for _ in 0..max_parallel.max(1) {
            let (receiver, jobs) = (receiver.clone(), jobs.clone());
            thread::spawn(move || work(&receiver, &jobs));
        }
        Self {
            jobs,
            queue,
            next_id: AtomicU64::new(1),
        }
    }

    /// Queues `task` and returns its id right away.
    pub fn submit(
        &self,
        task: impl FnOnce(&CancellationToken, &mut dyn FnMut(f32)) -> Result<Outcome> + Send + 'static,
    ) -> JobId {
        self.submit_timed(None, task)
    }

    /// [`submit`](Self::submit) for a job over `audio_s` seconds of audio, so its status
    /// can report the real-time factor.
    pub fn submit_timed(
        &self,
        audio_s: Option<f64>,
        task: impl FnOnce(&CancellationToken, &mut dyn FnMut(f32)) -> Result<Outcome> + Send + 'static,
    ) -> JobId {
        let id = JobId::new(self.next_id.fetch_add(1, Ordering::Relaxed));
        let status = JobStatus {
            state: JobState::Queued,
            progress: 0.0,
            outputs: Vec::new(),
            peak_memory_mb: None,
            notes: Vec::new(),
            levels: Vec::new(),
            commercial_use: None,
            error: None,
            eta_s: None,
            rtf: None,
            phase: None,
        };
        let entry = Entry {
            status,
            cancel: CancellationToken::new(),
            started: false,
            audio_s,
            active: Duration::ZERO,
            since: None,
        };
        lock(&self.jobs).insert(id, entry);
        self.queue
            .send((id, Box::new(task)))
            .expect("workers run as long as the manager");
        id
    }

    pub fn status(&self, id: JobId) -> Result<JobStatus> {
        lock(&self.jobs)
            .get(&id)
            .map(Entry::snapshot)
            .ok_or(Error::UnknownJob(id))
    }

    /// Asks a job to stop: a queued job never starts, a running one ends as cancelled at
    /// its next checkpoint, a finished one stays as it is.
    pub fn cancel(&self, id: JobId) -> Result<()> {
        let mut jobs = lock(&self.jobs);
        let entry = jobs.get_mut(&id).ok_or(Error::UnknownJob(id))?;
        entry.cancel.cancel();
        if !entry.started {
            entry.status.state = JobState::Cancelled;
        }
        Ok(())
    }

    /// Holds a queued or running job at its next checkpoint, keeping its progress; other
    /// jobs are left as they are.
    pub fn pause(&self, id: JobId) -> Result<()> {
        self.with_entry(id, |entry| {
            if matches!(entry.status.state, JobState::Queued | JobState::Running) {
                entry.cancel.pause();
                entry.halt();
                entry.status.state = JobState::Paused;
            }
        })
    }

    /// Lets a paused job go on; other jobs are left as they are.
    pub fn resume(&self, id: JobId) -> Result<()> {
        self.with_entry(id, |entry| {
            if entry.status.state == JobState::Paused {
                entry.cancel.resume();
                if entry.started {
                    entry.run();
                } else {
                    entry.status.state = JobState::Queued;
                }
            }
        })
    }

    fn with_entry(&self, id: JobId, f: impl FnOnce(&mut Entry)) -> Result<()> {
        let mut jobs = lock(&self.jobs);
        f(jobs.get_mut(&id).ok_or(Error::UnknownJob(id))?);
        Ok(())
    }
}

fn work(queue: &Mutex<Receiver<(JobId, Task)>>, jobs: &Jobs) {
    loop {
        // Own statement, so the queue lock is released before the job runs.
        let next = lock(queue).recv();
        let Ok((id, task)) = next else {
            return;
        };
        let Some(cancel) = start(jobs, id) else {
            continue;
        };
        let mut progress = |p: f32| update(jobs, id, |e| e.status.progress = p);
        let result = catch_unwind(AssertUnwindSafe(|| task(&cancel, &mut progress)));
        update(jobs, id, |e| {
            e.halt();
            finish(&mut e.status, result);
        });
    }
}

fn finish(s: &mut JobStatus, result: std::thread::Result<Result<Outcome>>) {
    match result {
        Ok(Ok(outcome)) => {
            s.state = JobState::Done;
            s.progress = 1.0;
            s.outputs = outcome.outputs;
            s.peak_memory_mb = outcome.peak_memory_mb;
            s.notes = outcome.notes;
            s.levels = outcome.levels;
            s.commercial_use = outcome.commercial_use;
        }
        Ok(Err(Error::Cancelled)) => s.state = JobState::Cancelled,
        Ok(Err(e)) => fail(s, &e),
        Err(_) => fail(s, &Error::Crashed),
    }
}

/// Marks job `id` running and returns its token, or `None` if it was cancelled while queued.
fn start(jobs: &Jobs, id: JobId) -> Option<CancellationToken> {
    let mut jobs = lock(jobs);
    let entry = jobs.get_mut(&id)?;
    if entry.cancel.is_cancelled() {
        entry.status.state = JobState::Cancelled;
        return None;
    }
    entry.started = true;
    if !entry.cancel.is_paused() {
        entry.run();
    }
    Some(entry.cancel.clone())
}

fn update(jobs: &Jobs, id: JobId, f: impl FnOnce(&mut Entry)) {
    if let Some(entry) = lock(jobs).get_mut(&id) {
        f(entry);
    }
}

fn fail(status: &mut JobStatus, error: &Error) {
    status.state = JobState::Failed;
    status.error = Some(error.report());
}

/// A panicking job must not take the manager down with it, so poisoned locks are reused.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Input of [`separate_file`].
#[derive(Debug, Clone, PartialEq)]
pub struct SeparateRequest {
    pub input: PathBuf,
    pub model: ModelId,
    pub stems: Vec<Stem>,
    /// `None` keeps the source bit depth ([`OutputFormat::matching`]).
    pub format: Option<OutputFormat>,
    pub out_dir: PathBuf,
    pub overwrite: bool,
    /// Upper bound for the audio buffers in MiB; `None` means [`DEFAULT_MEMORY_MB`].
    pub max_memory_mb: Option<u64>,
    /// Scheduling priority of the separation threads.
    pub priority: Priority,
    /// Upper bound for the inference threads, at most one per core; `None` lets the runtime pick.
    pub threads: Option<usize>,
    /// Stem file names below `out_dir`, see [`validate_naming`](crate::validate_naming); `None` means [`DEFAULT_NAMING`].
    pub naming: Option<String>,
    /// Write the sum of the requested stems as one file named e.g. `drums+bass+other`.
    pub combine: bool,
    /// Hardware for the inference; falls back to the CPU with a note in [`Outcome::notes`].
    pub device: Device,
    pub headroom: Headroom,
    /// Extra runs per block with the input delayed by up to [`MAX_SHIFT_SECONDS`], averaged
    /// with the plain run after moving the stems back; 0 turns this off, at most [`MAX_SHIFTS`].
    pub shifts: u32,
    /// Rounds of multichannel Wiener filtering on the stems of spectral models, 0 (off) to
    /// [`MAX_WIENER_ITERATIONS`]; see [`check_wiener_iterations`].
    pub wiener_iterations: u32,
    /// Fraction of each model segment shared with the next, from 0 to [`MAX_OVERLAP`];
    /// more smooths the seams and costs more compute. `None` means [`DEFAULT_OVERLAP`].
    pub overlap: Option<f32>,
    /// Models whose stems are averaged with their weights, in place of `model`; empty runs
    /// `model` alone. See [`ensemble_members`](crate::ensemble_members).
    pub ensemble: Vec<EnsembleMember>,
    /// Leave out stems below [`SILENT_RMS_DBFS`] instead of writing them; either way they
    /// are named in [`Outcome::notes`].
    pub skip_silent: bool,
    /// High- and low-pass filters per model stem; what they remove goes to the residual.
    pub band_limits: Vec<BandLimit>,
    /// Return the stems of an earlier run instead of computing them again, if its sidecar
    /// names the same source, models and settings and every stem file is unchanged.
    pub reuse: bool,
    /// Scale each stem on its own to this integrated loudness in LUFS, from
    /// [`MIN_TARGET_LUFS`] to 0, but no higher than a peak of -0.1 dBFS. Excludes
    /// [`Headroom::Normalize`]; the residual is computed before.
    pub target_lufs: Option<f64>,
}

/// Lowest [`SeparateRequest::target_lufs`].
pub const MIN_TARGET_LUFS: f64 = -40.0;

/// [`SeparateRequest::overlap`] without a value: a quarter of every segment.
pub const DEFAULT_OVERLAP: f32 = 0.25;

/// Upper bound of [`SeparateRequest::overlap`]; at 0.9 every sample runs through the model ten times.
pub const MAX_OVERLAP: f32 = 0.9;

/// Upper bound of [`SeparateRequest::shifts`]; each shift costs one more model run.
pub const MAX_SHIFTS: u32 = 8;

/// Upper bound of [`SeparateRequest::wiener_iterations`]; later rounds change little.
pub const MAX_WIENER_ITERATIONS: u32 = 3;

/// Longest delay of a shifted run.
pub const MAX_SHIFT_SECONDS: f32 = 0.5;

/// Memory budget of a request without `max_memory_mb`.
pub const DEFAULT_MEMORY_MB: u64 = 2048;

/// Block-long f32 buffers per channel that one block needs at most on its way from the
/// decoder through the model to the stems.
const BUFFERS_PER_FRAME: usize = 24;

/// Shorter blocks would mostly add crossfades.
const MIN_BLOCK_FRAMES: usize = 1 << 15;

/// Models run on stereo, so blocks are sized for at least two channels.
const MODEL_CHANNELS: usize = 2;

/// Separates one block of audio into the requested model stems, in requested order, each
/// as long as the block. `progress` goes from 0 to 1 within the block.
pub type Backend<'a> = dyn FnMut(&AudioBuffer, &CancellationToken, &mut dyn FnMut(f32)) -> Result<Vec<(Stem, AudioBuffer)>>
    + 'a;

/// Separates a file end to end: install the model if needed, separate, then write one
/// file per requested stem and a [`RunInfo`] sidecar. The outputs are the model stems in
/// requested order, then [`Stem::Residual`] if requested, then the sidecar.
pub fn separate_file(
    request: &SeparateRequest,
    registry: &Registry,
    cache: &ModelCache,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    if !request.out_dir.is_dir() {
        return Err(Error::InvalidOutputDir(request.out_dir.clone()));
    }
    let models = request_models(request, registry)?;
    for (model, _) in &models {
        check_wiener_iterations(request.wiener_iterations, model)?;
    }
    // An unreadable input or invalid band limits fail before any download.
    let source = SourceReader::open(&request.input)?;
    band_filters(
        &request.band_limits,
        &request.stems,
        source.sample_rate.get(),
    )?;
    let bits = source.bits_per_sample;
    let format = request
        .format
        .unwrap_or_else(|| OutputFormat::matching(bits));
    let request = &SeparateRequest {
        format: Some(format),
        ..request.clone()
    };
    let stems = &model_stems(&request.stems);
    let overlap = request.overlap.unwrap_or(DEFAULT_OVERLAP);
    // Loaded with the first block, so reused stems need neither download nor model.
    let mut separators: Vec<Option<Separator>> = models.iter().map(|_| None).collect();
    let mut outcome = {
        let mut backends: Vec<(Box<Backend>, f32)> = separators
            .iter_mut()
            .zip(&models)
            .map(|(slot, (model, weight))| {
                let backend: Box<Backend> = Box::new(move |block, cancel, progress| {
                    let separator = match slot {
                        Some(separator) => separator,
                        None => slot.insert(cancel.in_phase(Phase::LoadModel, || {
                            progress(0.0);
                            let dir = cache.install(model, |_, _| {})?;
                            Separator::load_with(
                                model,
                                &dir,
                                request.priority,
                                request.threads,
                                request.device,
                            )
                            .map(|s| s.with_wiener_iterations(request.wiener_iterations))
                        })?),
                    };
                    separate(block, separator, stems, overlap, cancel, progress)
                });
                (backend, *weight)
            })
            .collect();
        let mut backend = match backends.len() {
            1 => backends.remove(0).0,
            _ => average_backends(backends),
        };
        separate_file_recorded(request, &models, &mut backend, cancel, progress)?
    };
    for fallback in separators.iter().flatten().filter_map(Separator::fallback) {
        if !outcome.notes.iter().any(|note| note == fallback) {
            outcome.notes.push(fallback.to_owned());
        }
    }
    Ok(outcome)
}

/// The model of `request`, or the members of its ensemble, with their weights.
fn request_models(request: &SeparateRequest, registry: &Registry) -> Result<Vec<(ModelInfo, f32)>> {
    if request.ensemble.is_empty() {
        let model = registry
            .get(&request.model)
            .ok_or_else(|| Error::UnknownModel(request.model.clone()))?;
        return Ok(vec![(model.clone(), 1.0)]);
    }
    let weights = request.ensemble.iter().map(|m| m.weight);
    Ok(check_ensemble(&request.ensemble, &request.stems, registry)?
        .into_iter()
        .zip(weights)
        .collect())
}

/// The note in [`Outcome::notes`] when [`SeparateRequest::reuse`] returned an earlier run.
pub const REUSED_NOTE: &str = "reused existing stems";

/// [`separate_file_with`] plus the [`RunInfo`] sidecar naming `models` (the first is the
/// main model). With [`SeparateRequest::reuse`] the stems of a matching earlier run are
/// returned instead, without calling `backend`; their [`Outcome::levels`] are measured
/// from the files.
pub fn separate_file_recorded(
    request: &SeparateRequest,
    models: &[(ModelInfo, f32)],
    backend: &mut Backend,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    let mut info = run_info(request, models)?;
    let paths = stem_paths(request, info.format)?;
    let commercial_use = Some(models.iter().all(|(model, _)| model.commercial_use));
    if request.reuse
        && let Some(outcome) = reusable(request, &info, &paths)?
    {
        let levels = outcome
            .outputs
            .iter()
            .filter_map(|out| paths.iter().find(|(_, path)| path == out))
            .map(|(stem, path)| StemLevel::of_file(stem.clone(), path))
            .collect::<Result<_>>()?;
        return Ok(Outcome {
            commercial_use,
            levels,
            ..outcome
        });
    }
    let needed = estimate_outputs(
        &request.input,
        &request.stems,
        request.combine,
        Some(info.format),
    )?;
    check_disk_space(needed.output_bytes, free_bytes(&request.out_dir))?;
    let mut outcome = separate_file_with(request, backend, cancel, progress)?;
    outcome.commercial_use = commercial_use;
    info.gain = outcome.gain;
    let dir = sidecar_dir(request, &paths);
    info.files = outcome
        .levels
        .iter()
        .zip(&outcome.outputs)
        .map(|(level, path)| {
            Ok(StemFile {
                stem: level.stem.clone(),
                sha256: file_sha256(path)?,
                path: Some(path.strip_prefix(dir).unwrap_or(path).to_owned()),
            })
        })
        .collect::<Result<_>>()?;
    let sidecar = info.write(&request.input, dir, request.overwrite)?;
    outcome.outputs.push(sidecar);
    Ok(outcome)
}

/// What [`separate_file`] would return right away for `request` with
/// [`SeparateRequest::reuse`], reading only the sidecar and the stem files.
pub fn find_reusable(request: &SeparateRequest, registry: &Registry) -> Result<Option<Outcome>> {
    let info = run_info(request, &request_models(request, registry)?)?;
    reusable(request, &info, &stem_paths(request, info.format)?)
}

/// Sidecar of the models and settings of `request`, without gain and files.
fn run_info(request: &SeparateRequest, models: &[(ModelInfo, f32)]) -> Result<RunInfo> {
    let format = match request.format {
        Some(format) => format,
        None => OutputFormat::matching(SourceReader::open(&request.input)?.bits_per_sample),
    };
    let mut info = RunInfo::new(&request.input, &models[0].0, &request.stems, format)?;
    info.stem_aliases = models
        .iter()
        .flat_map(|(model, _)| model.stem_aliases())
        .filter(|(stem, _)| request.stems.contains(stem))
        .collect();
    if request.stems.contains(&Stem::Residual) && !info.stem_aliases.is_empty() {
        return Err(Error::InvalidParameter(
            "instrumental is already the residual of this model (mix minus vocals); request one of them"
                .to_owned(),
        ));
    }
    info.shifts = request.shifts;
    info.wiener_iterations = request.wiener_iterations;
    info.overlap = request.overlap.unwrap_or(DEFAULT_OVERLAP);
    info.band_limits = request.band_limits.clone();
    info.skip_silent = request.skip_silent;
    info.target_lufs = request.target_lufs;
    if !request.ensemble.is_empty() {
        info.ensemble = models
            .iter()
            .map(|(model, weight)| EnsembleInfo::new(model, *weight))
            .collect();
    }
    Ok(info)
}

/// Stem name and file path of every file `request` writes in `format`, in output order.
fn stem_paths(request: &SeparateRequest, format: OutputFormat) -> Result<Vec<(String, PathBuf)>> {
    let naming = request.naming.as_deref().unwrap_or(DEFAULT_NAMING);
    stem_names(&request.stems, request.combine)
        .into_iter()
        .map(|stem| {
            let path = named_path(naming, &request.input, &stem, format, &request.out_dir)?;
            Ok((stem, path))
        })
        .collect()
}

/// Names of the stem files in writing order; `combine` sums them into one.
fn stem_names(stems: &[Stem], combine: bool) -> Vec<String> {
    let mut order = model_stems(stems);
    if stems.contains(&Stem::Residual) {
        order.push(Stem::Residual);
    }
    let names: Vec<&str> = order.iter().map(|s| s.as_str()).collect();
    if combine && !names.is_empty() {
        vec![names.join("+")]
    } else {
        names.into_iter().map(String::from).collect()
    }
}

/// Next to the stems, which a naming scheme may put into a sub-directory.
fn sidecar_dir<'a>(request: &'a SeparateRequest, paths: &'a [(String, PathBuf)]) -> &'a Path {
    paths
        .first()
        .and_then(|(_, path)| path.parent())
        .unwrap_or(&request.out_dir)
}

/// The outcome of the earlier run recorded next to `paths`, if it matches `info` and
/// the headroom of `request` and all its stem files are unchanged.
fn reusable(
    request: &SeparateRequest,
    info: &RunInfo,
    paths: &[(String, PathBuf)],
) -> Result<Option<Outcome>> {
    let sidecar = output_path(&request.input, sidecar_dir(request, paths), ".vsplit.json")?;
    let Some(old) = fs::read(&sidecar)
        .ok()
        .and_then(|json| serde_json::from_slice::<RunInfo>(&json).ok())
    else {
        return Ok(None);
    };
    // Only normalized runs record a gain.
    let normalized = request.headroom == Headroom::Normalize;
    // Older sidecars without files never match; skip_silent may have left stems out.
    let complete = if request.skip_silent {
        !old.files.is_empty()
    } else {
        old.files.len() == paths.len()
    };
    if !old.same_run(info) || old.gain.is_some() != normalized || !complete {
        return Ok(None);
    }
    let mut outputs = Vec::new();
    for file in &old.files {
        let Some((_, path)) = paths.iter().find(|(stem, _)| *stem == file.stem) else {
            return Ok(None);
        };
        if file_sha256(path).ok().as_ref() != Some(&file.sha256) {
            return Ok(None);
        }
        outputs.push(path.clone());
    }
    outputs.push(sidecar);
    Ok(Some(Outcome {
        outputs,
        notes: vec![REUSED_NOTE.to_owned()],
        gain: old.gain,
        ..Outcome::default()
    }))
}

/// [`separate_file`] with `backend` in place of the model and without the sidecar.
///
/// The input is read, separated and written block by block, so memory use depends on
/// `max_memory_mb`, not on the length of the input. Neighbouring blocks overlap and are
/// crossfaded. If the backend runs out of memory, the run starts over with half as long
/// blocks and says so in [`Outcome::notes`].
pub fn separate_file_with(
    request: &SeparateRequest,
    backend: &mut Backend,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    check_shifts(request.shifts)?;
    check_overlap(request.overlap.unwrap_or(DEFAULT_OVERLAP))?;
    check_target_lufs(request.target_lufs, request.headroom)?;
    let _priority = request.priority.lower_current_thread();
    let source = SourceReader::open(&request.input)?;
    let (mut block, bytes_per_frame) = block_size(source.channels, request.max_memory_mb)?;
    let seconds = |frames: usize| frames as f32 / source.sample_rate.get() as f32;
    let mut notes = Vec::new();
    // Progress may restart after a retry; report only new highs, and the high again when
    // the phase changed, so a caller sees every phase.
    let mut best = 0.0;
    let mut shown = None;
    let mut monotonic = |p: f32| {
        let phase = cancel.phase();
        if p > best || phase != shown {
            best = p.max(best);
            shown = phase;
            progress(best);
        }
    };
    cancel.set_phase(Phase::Decode);
    monotonic(0.0);
    loop {
        match separate_blocks(request, block, backend, cancel, &mut monotonic) {
            Err(Error::OutOfMemory) if block / 2 >= MIN_BLOCK_FRAMES => {
                notes.push(format!(
                    "out of memory with blocks of {:.1} s; retried with {:.1} s",
                    seconds(block),
                    seconds(block / 2)
                ));
                block /= 2;
            }
            result => {
                let mut outcome = result?;
                outcome.peak_memory_mb = Some(mib(block * bytes_per_frame));
                notes.append(&mut outcome.notes);
                outcome.notes = notes;
                return Ok(outcome);
            }
        }
    }
}

/// Block length in frames under the memory budget, and the bytes one frame needs.
fn block_size(channels: usize, max_memory_mb: Option<u64>) -> Result<(usize, usize)> {
    let bytes_per_frame = BUFFERS_PER_FRAME * 4 * channels.max(MODEL_CHANNELS);
    let budget = max_memory_mb.unwrap_or(DEFAULT_MEMORY_MB);
    let budget = usize::try_from(budget.saturating_mul(1 << 20)).unwrap_or(usize::MAX);
    let block = budget / bytes_per_frame;
    if block < MIN_BLOCK_FRAMES {
        return Err(Error::MemoryBudget {
            min_mb: mib(MIN_BLOCK_FRAMES * bytes_per_frame),
        });
    }
    Ok((block, bytes_per_frame))
}

/// Expected cost of a separation, worked out before it starts. Computing time and memory
/// are the only price of a run: there are no quotas on length, stems or number of files.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JobEstimate {
    /// Length from the file header; `None` if the header does not tell.
    pub audio_seconds: Option<f64>,
    /// Audio length times the model's real-time factor.
    pub compute_seconds: Estimate<f64>,
    /// Where that real-time factor comes from.
    pub compute_source: ComputeSource,
    /// Peak of the audio buffers, see [`Outcome::peak_memory_mb`].
    pub buffer_memory_mb: u64,
    /// RAM the model itself needs, from the registry.
    pub model_memory_mb: Estimate<u32>,
    pub note: String,
}

/// Origin of the real-time factor behind [`JobEstimate::compute_seconds`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ComputeSource {
    /// Benchmarked on this machine, see [`benchmark_model`](crate::benchmark_model).
    Measured,
    /// Measured on the reference hardware in docs/models.md.
    Reference,
}

const REFERENCE_NOTE: &str = concat!(
    "Rough estimate from the real-time factor measured on the reference hardware ",
    "in docs/models.md; this machine may be faster or slower. ",
    "benchmark_model measures it here.",
);

const MEASURED_NOTE: &str =
    "Rough estimate from the real-time factor benchmarked on this machine with benchmark_model.";

/// Estimates time and memory of separating `input` with `model` under `max_memory_mb`
/// (`None` means [`DEFAULT_MEMORY_MB`]) with `shifts` and `overlap`, reading only the file header.
/// A `measured` real-time factor (see [`measured_realtime_factor`](crate::measured_realtime_factor))
/// wins over the registry's reference value.
pub fn estimate_job(
    input: &Path,
    model: &ModelInfo,
    max_memory_mb: Option<u64>,
    shifts: u32,
    overlap: f32,
    measured: Option<f64>,
) -> Result<JobEstimate> {
    check_shifts(shifts)?;
    check_overlap(overlap)?;
    let source = SourceReader::open(input)?;
    let (block, bytes_per_frame) = block_size(source.channels, max_memory_mb)?;
    let frames = source.frames.map_or(block, |n| {
        usize::try_from(n).unwrap_or(usize::MAX).min(block)
    });
    let audio_seconds = source
        .frames
        .map(|n| n as f64 / f64::from(source.sample_rate.get()));
    let (rtf, compute_source, note) = match measured {
        Some(rtf) => (Estimate::Known(rtf), ComputeSource::Measured, MEASURED_NOTE),
        None => (
            model.realtime_factor,
            ComputeSource::Reference,
            REFERENCE_NOTE,
        ),
    };
    let compute_seconds = match (audio_seconds, rtf) {
        (Some(audio), Estimate::Known(rtf)) => {
            Estimate::Known(audio * rtf * f64::from(shifts + 1) * overlap_cost(overlap))
        }
        _ => Estimate::Unknown,
    };
    Ok(JobEstimate {
        audio_seconds,
        compute_seconds,
        compute_source,
        buffer_memory_mb: mib(frames * bytes_per_frame),
        model_memory_mb: model.memory_mb,
        note: note.to_owned(),
    })
}

/// [`estimate_job`] for an ensemble: every model runs every block, so compute time and
/// model memory add up; one unknown value makes the sum unknown and one reference value
/// makes the source `reference`. Each model comes with its measured real-time factor, if any.
pub fn estimate_ensemble(
    input: &Path,
    models: &[(&ModelInfo, Option<f64>)],
    max_memory_mb: Option<u64>,
    shifts: u32,
    overlap: f32,
) -> Result<JobEstimate> {
    let mut jobs = models.iter().map(|&(model, measured)| {
        estimate_job(input, model, max_memory_mb, shifts, overlap, measured)
    });
    let first = jobs
        .next()
        .ok_or_else(|| Error::InvalidParameter("an ensemble needs a model".into()))??;
    jobs.try_fold(first, |job, other| Ok(add_model(job, other?)))
}

/// `job` plus the compute time and model memory of one more model; the reference note wins
/// over the measured one.
fn add_model(job: JobEstimate, other: JobEstimate) -> JobEstimate {
    let reference = other.compute_source == ComputeSource::Reference;
    JobEstimate {
        compute_seconds: sum_estimates(job.compute_seconds, other.compute_seconds),
        model_memory_mb: sum_estimates(job.model_memory_mb, other.model_memory_mb),
        compute_source: if reference {
            other.compute_source
        } else {
            job.compute_source
        },
        note: if reference { other.note } else { job.note },
        ..job
    }
}

fn sum_estimates<T: Clone + std::ops::Add<Output = T>>(
    a: Estimate<T>,
    b: Estimate<T>,
) -> Estimate<T> {
    match (a, b) {
        (Estimate::Known(a), Estimate::Known(b)) => Estimate::Known(a + b),
        _ => Estimate::Unknown,
    }
}

/// Stem files a separation writes and the disk space they take.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutputEstimate {
    pub output_files: usize,
    /// PCM size of all files; FLAC compresses below it. Unknown if the header has no length.
    pub output_bytes: Estimate<u64>,
    /// Free bytes on the output drive, set by [`OutputEstimate::with_free_bytes`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free_bytes: Option<u64>,
    /// Why the separation would fail with `insufficient_disk_space`, if it would.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

impl OutputEstimate {
    /// This estimate checked against `free` bytes on the output drive (see [`free_bytes`]).
    pub fn with_free_bytes(self, free: Option<u64>) -> Self {
        let warning = check_disk_space(self.output_bytes, free)
            .err()
            .map(|e| format!("{e}; {}", e.hint()));
        Self {
            free_bytes: free,
            warning,
            ..self
        }
    }
}

/// Counts the files separating `input` into `stems` writes (one with `combine`) and their
/// size in `format` (`None` keeps the source bit depth, as in [`SeparateRequest`]), reading
/// only the file header.
pub fn estimate_outputs(
    input: &Path,
    stems: &[Stem],
    combine: bool,
    format: Option<OutputFormat>,
) -> Result<OutputEstimate> {
    let source = SourceReader::open(input)?;
    let files = stem_names(stems, combine).len();
    let format = format.unwrap_or_else(|| OutputFormat::matching(source.bits_per_sample));
    let bytes_per_frame = source.channels as u64 * u64::from(format.bits_per_sample() / 8);
    let output_bytes = match source.frames {
        // The length comes from an untrusted header.
        Some(frames) => Estimate::Known(
            frames
                .saturating_mul(bytes_per_frame)
                .saturating_mul(files as u64),
        ),
        None => Estimate::Unknown,
    };
    Ok(OutputEstimate {
        output_files: files,
        output_bytes,
        free_bytes: None,
        warning: None,
    })
}

/// Model runs per sample at `overlap`, relative to [`DEFAULT_OVERLAP`] that the real-time
/// factors are measured with.
fn overlap_cost(overlap: f32) -> f64 {
    f64::from(1.0 - DEFAULT_OVERLAP) / f64::from(1.0 - overlap)
}

impl JobEstimate {
    /// This estimate for a request whose stems [`find_reusable`] found: nothing to compute.
    pub fn reusing(self) -> Self {
        Self {
            compute_seconds: Estimate::Known(0.0),
            note:
                "reuse finds the stems of an earlier run with the same settings; nothing to compute"
                    .to_owned(),
            ..self
        }
    }
}

fn separate_blocks(
    request: &SeparateRequest,
    block: usize,
    backend: &mut Backend,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    let mut reader = SourceReader::open(&request.input)?;
    let normalize = request.headroom == Headroom::Normalize;
    let (rate, channels) = (reader.sample_rate, reader.channels);
    let format = request
        .format
        .unwrap_or_else(|| OutputFormat::matching(reader.bits_per_sample));
    let filters = band_filters(&request.band_limits, &request.stems, rate.get())?;
    let with_residual = request.stems.contains(&Stem::Residual);
    let (names, paths): (Vec<String>, Vec<PathBuf>) =
        stem_paths(request, format)?.into_iter().unzip();
    let mut writers = paths
        .into_iter()
        .map(|path| {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).map_err(|e| Error::Write {
                    path: dir.to_owned(),
                    reason: e.to_string(),
                })?;
            }
            let writer = StemWriter::create(
                path,
                format,
                rate,
                channels,
                &reader.tags,
                request.overwrite,
            )?;
            if normalize || request.target_lufs.is_some() {
                writer.spooled()
            } else {
                Ok(writer)
            }
        })
        .collect::<Result<Vec<_>>>()?;
    let seg = Segmentation {
        len: block,
        overlap: block / 4,
    };
    let total = reader.frames.filter(|&n| n > 0).map(|n| n as f32);
    let blocks = reader.frames.map(|n| {
        let n = usize::try_from(n).unwrap_or(usize::MAX);
        1 + n.saturating_sub(seg.len).div_ceil(seg.len - seg.overlap)
    });
    let mut start = 0;
    let mut block_nr = 0;
    let mut process = |window: Vec<Vec<f32>>| -> Result<Stems> {
        block_nr += 1;
        cancel.set_phase(Phase::Separate {
            block: block_nr,
            // A header may understate the length.
            blocks: blocks.map(|n| n.max(block_nr)),
        });
        let audio = AudioBuffer::new(rate, window)?;
        let len = audio.frames() as f32;
        let mut stems = shifted(backend, &audio, request.shifts, cancel, &mut |p| {
            if let Some(total) = total {
                progress(((start as f32 + p * len) / total).min(1.0));
            }
        })?
        .into_iter()
        .map(|(stem, audio)| Ok((stem, apply_band_filters(&filters, stem, audio)?)))
        .collect::<Result<Vec<_>>>()?;
        if with_residual {
            let parts: Vec<&AudioBuffer> = stems.iter().map(|(_, audio)| audio).collect();
            stems.push((Stem::Residual, residual(&audio, &parts)?));
        }
        start += seg.len - seg.overlap;
        let parts = stems.into_iter().map(|(_, audio)| audio.into_channels());
        Ok(if request.combine {
            parts.reduce(sum).into_iter().collect()
        } else {
            parts.collect()
        })
    };
    let mut write = |part: Stems| {
        for (writer, channels) in writers.iter_mut().zip(&part) {
            writer.write(channels)?;
        }
        Ok(())
    };
    overlap_add(
        seg,
        cancel,
        &mut || reader.next_chunk(),
        &mut process,
        &mut write,
    )?;
    cancel.set_phase(Phase::Write);
    progress(0.0);
    let gain = normalize.then(|| {
        let peak = writers
            .iter()
            .map(StemWriter::spooled_peak)
            .fold(0.0, f32::max);
        if peak > HEADROOM_CEILING {
            HEADROOM_CEILING / peak
        } else {
            1.0
        }
    });
    let mut outcome = Outcome {
        gain,
        ..Outcome::default()
    };
    if request.target_lufs.is_some() {
        outcome.notes.push(TARGET_NOTE.to_owned());
    }
    for (mut writer, stem) in writers.into_iter().zip(names) {
        let target = request
            .target_lufs
            .zip(writer.spooled_lufs())
            .map(|(target, lufs)| target_gain(target, lufs, writer.spooled_peak()));
        writer.encode_spool(target.map(|(g, _)| g).or(gain).unwrap_or(1.0))?;
        let mut level = StemLevel::new(stem, writer.level());
        level.gain_db = target.map(|(g, _)| 20.0 * f64::from(g).log10());
        if target.is_some_and(|(_, limited)| limited) {
            outcome.notes.push(format!(
                "{} reaches {:.1} LUFS; more gain would push its peak above -0.1 dBFS",
                level.stem,
                level.loudness_lufs.unwrap_or_default()
            ));
        }
        if level.is_silent() {
            if request.skip_silent {
                outcome.notes.push(level.silence_note() + "; not written");
                continue;
            }
            outcome.notes.push(level.silence_note());
        }
        outcome.outputs.push(writer.finish()?);
        outcome.notes.extend(level.clipping_note());
        outcome.notes.extend(level.true_peak_note());
        outcome.levels.push(level);
    }
    Ok(outcome)
}

/// Fails with [`Error::InvalidParameter`] for a target outside [`MIN_TARGET_LUFS`]..=0
/// or together with [`Headroom::Normalize`].
pub fn check_target_lufs(target_lufs: Option<f64>, headroom: Headroom) -> Result<()> {
    let Some(target) = target_lufs else {
        return Ok(());
    };
    if !(MIN_TARGET_LUFS..=0.0).contains(&target) {
        return Err(Error::InvalidParameter(format!(
            "target_lufs must be from {MIN_TARGET_LUFS} to 0, got {target}"
        )));
    }
    if headroom == Headroom::Normalize {
        return Err(Error::InvalidParameter(
            "target_lufs and headroom \"normalize\" exclude each other".to_owned(),
        ));
    }
    Ok(())
}

/// Gain that brings a stem of `lufs` to `target`, lowered to keep `peak` at or below
/// [`HEADROOM_CEILING`]; `true` if it was lowered.
fn target_gain(target: f64, lufs: f64, peak: f32) -> (f32, bool) {
    let gain = 10f64.powf((target - lufs) / 20.0) as f32;
    let limit = HEADROOM_CEILING / peak;
    if gain > limit {
        (limit, true)
    } else {
        (gain, false)
    }
}

/// Fails with [`Error::InvalidParameter`] above [`MAX_SHIFTS`].
pub fn check_shifts(shifts: u32) -> Result<()> {
    if shifts > MAX_SHIFTS {
        return Err(Error::InvalidParameter(format!(
            "shifts must be at most {MAX_SHIFTS}, got {shifts}"
        )));
    }
    Ok(())
}

/// Fails with [`Error::InvalidParameter`] above [`MAX_WIENER_ITERATIONS`] and for any
/// iterations on a waveform model, which has no mix spectrum to filter.
pub fn check_wiener_iterations(iterations: u32, model: &ModelInfo) -> Result<()> {
    if iterations > MAX_WIENER_ITERATIONS {
        return Err(Error::InvalidParameter(format!(
            "wiener_iterations must be at most {MAX_WIENER_ITERATIONS}, got {iterations}"
        )));
    }
    if iterations > 0 && model.stft.is_none() {
        return Err(Error::InvalidParameter(format!(
            "wiener_iterations only refines spectral mask models such as umx-hq or spleeter-2stems; {} separates waveforms, use 0",
            model.id
        )));
    }
    Ok(())
}

/// Fails with [`Error::InvalidParameter`] unless `overlap` is from 0 to [`MAX_OVERLAP`].
pub fn check_overlap(overlap: f32) -> Result<()> {
    if !(0.0..=MAX_OVERLAP).contains(&overlap) {
        return Err(Error::InvalidParameter(format!(
            "overlap must be from 0 to {MAX_OVERLAP}, got {overlap}"
        )));
    }
    Ok(())
}

/// Runs `backend` on `audio` as is and `shifts` more times behind evenly spaced lengths of
/// silence up to [`MAX_SHIFT_SECONDS`], and averages the stems after cutting the silence off.
fn shifted(
    backend: &mut Backend,
    audio: &AudioBuffer,
    shifts: u32,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<(Stem, AudioBuffer)>> {
    if shifts == 0 {
        return backend(audio, cancel, progress);
    }
    let (rate, len) = (audio.sample_rate(), audio.frames());
    let max_offset = (rate.get() as f32 * MAX_SHIFT_SECONDS) as usize;
    let runs = shifts as usize + 1;
    let mut total: Vec<(Stem, Vec<Vec<f32>>)> = Vec::new();
    for run in 0..runs {
        let offset = run * max_offset / shifts as usize;
        let delayed = audio
            .channels()
            .iter()
            .map(|c| {
                iter::repeat_n(0.0, offset)
                    .chain(c.iter().copied())
                    .collect()
            })
            .collect();
        let stems = backend(&AudioBuffer::new(rate, delayed)?, cancel, &mut |p| {
            progress((run as f32 + p) / runs as f32);
        })?;
        let stems = stems.into_iter().map(|(stem, audio)| {
            let mut channels = audio.into_channels();
            for c in &mut channels {
                c.drain(..offset.min(c.len()));
                c.truncate(len);
            }
            (stem, channels)
        });
        total = if total.is_empty() {
            stems.collect()
        } else {
            total
                .into_iter()
                .zip(stems)
                .map(|((stem, a), (_, b))| (stem, sum(a, b)))
                .collect()
        };
    }
    let scale = 1.0 / runs as f32;
    total
        .into_iter()
        .map(|(stem, channels)| {
            let channels = channels
                .into_iter()
                .map(|c| c.into_iter().map(|x| x * scale).collect())
                .collect();
            Ok((stem, AudioBuffer::new(rate, channels)?))
        })
        .collect()
}

fn model_stems(stems: &[Stem]) -> Vec<Stem> {
    stems
        .iter()
        .copied()
        .filter(|&s| s != Stem::Residual)
        .collect()
}

fn sum(mut a: Vec<Vec<f32>>, b: Vec<Vec<f32>>) -> Vec<Vec<f32>> {
    for (x, y) in a.iter_mut().zip(b) {
        for (x, y) in x.iter_mut().zip(y) {
            *x += y;
        }
    }
    a
}

fn mib(bytes: usize) -> u64 {
    bytes.div_ceil(1 << 20) as u64
}
