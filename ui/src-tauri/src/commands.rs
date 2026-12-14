//! Logic behind the Tauri commands, kept free of Tauri types so it can be tested directly.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde::de::IntoDeserializer;
use serde::de::value::StrDeserializer;
use serde::{Deserialize, Serialize};
use vsplit_core::{
    AUDIO_EXTENSIONS, ActivityOptions, AlignReport, Analysis, BATCH_FILE, BandEnergy, BandLimit,
    Batch, BatchEntry, BatchReport, Benchmark, BleedReport, CPU_FALLBACK_NOTE, CancellationToken,
    ChannelMode, ClickOptions, ClickReport, DEFAULT_BENCHMARK_SECONDS, DEFAULT_OVERLAP, DcOutcome,
    Device, DoctorReport, EnsembleMember, EntryState, Error, ErrorReport, Excerpt, FadeOutcome,
    Hardware, Headroom, JobEstimate, JobManager, JobState, LoudnessTimeline, MidSideOutcome,
    MixInput, MixOutcome, ModelCache, ModelId, ModelInfo, NormalizeOutcome, NormalizeTarget,
    NullReport, Outcome, OutputEstimate, OutputFormat, Phase, Pipeline, PipelinePlan,
    PipelineRequest, Preset, PreviewRequest, Priority, Provider, REUSED_NOTE, Recommendation,
    ReferenceComparison, Region, RegionFile, Registry, RemapOutcome, RunList, Runner,
    SeparateRequest, ShiftOutcome, Stem, StemLevel, StepRunner, StereoReport, TrimOutcome,
    activity_regions, align_offset, analyze_audio, audio_duration, band_energy, benchmark_model,
    bleed_report, compare_to_reference, convert_audio, detect_clicks, doctor, estimate_ensemble,
    estimate_outputs, export_regions, fade_edges, invert_polarity, loudest_excerpt,
    loudness_timeline, measure_levels, measured_realtime_factor, mid_side, mix_stems,
    normalize_file, null_test, recommend, remap_channels, remove_dc, run_pipeline_with,
    separate_file, separate_preview, shift_audio, spectral_cutoff, stereo_report, trim_silence,
    waveform_peaks,
};

/// A registry model plus whether it is in the local cache; same shape as MCP `list_models`.
#[derive(Debug, Serialize)]
pub struct ModelEntry {
    #[serde(flatten)]
    pub info: ModelInfo,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub stem_aliases: BTreeMap<Stem, Stem>,
    pub installed: bool,
    /// How to install a model that has no download URL; `None` if it can be downloaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_hint: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct ModelList {
    pub default: ModelId,
    pub models: Vec<ModelEntry>,
    /// Offline mode (`VSPLIT_OFFLINE`): downloads are blocked.
    pub offline: bool,
}

/// An input file the queue can show.
#[derive(Debug, PartialEq, Serialize)]
pub struct FileInfo {
    pub path: PathBuf,
    pub name: String,
    pub duration_s: Option<f64>,
}

fn model_entry(info: &ModelInfo, cache: &ModelCache) -> ModelEntry {
    ModelEntry {
        installed: cache.is_installed(info),
        stem_aliases: info.stem_aliases(),
        import_hint: info
            .url
            .is_none()
            .then(|| Error::ImportRequired(info.id.clone()).hint()),
        info: info.clone(),
    }
}

pub fn model_list(registry: &Registry, cache: &ModelCache) -> ModelList {
    let models = registry
        .models()
        .iter()
        .map(|info| model_entry(info, cache))
        .collect();
    ModelList {
        default: registry.default_model().id.clone(),
        models,
        offline: cache.is_offline(),
    }
}

/// Model and stems for a purpose (`instrumental`, `acapella`, `drums_only`, `four_stems`)
/// through the same core function as the MCP tool `recommend_preset`.
pub fn recommend_preset(
    goal: &str,
    registry: &Registry,
    cache: &ModelCache,
) -> Result<Recommendation, ErrorReport> {
    let de: StrDeserializer<'_, serde::de::value::Error> = goal.into_deserializer();
    let preset = Preset::deserialize(de)
        .map_err(|_| Error::InvalidParameter(format!("unknown purpose {goal:?}")).report())?;
    let installed = |m: &ModelInfo| cache.is_installed(m);
    recommend(preset, registry, &installed, Hardware::detect()).map_err(|e| e.report())
}

/// Installs `model` through the same core function as the MCP tool `download_model`:
/// license check first, then HTTPS download with SHA-256 check.
pub fn download_model(
    model: &ModelId,
    accept_license: bool,
    registry: &Registry,
    cache: &ModelCache,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), ErrorReport> {
    let info = registry
        .get(model)
        .ok_or_else(|| Error::UnknownModel(model.clone()))
        .and_then(|m| m.check_license(accept_license).map(|()| m))
        .map_err(|e| e.report())?;
    cache
        .install(info, progress)
        .map(drop)
        .map_err(|e| e.report())
}

/// Installs `model` from a local `file` through the same core function as the MCP tool
/// `import_model`: license check first, then SHA-256 check against the manifest.
pub fn import_model(
    model: &ModelId,
    file: &Path,
    accept_license: bool,
    registry: &Registry,
    cache: &ModelCache,
) -> Result<ModelEntry, ErrorReport> {
    let info = registry
        .get(model)
        .ok_or_else(|| Error::UnknownModel(model.clone()))
        .and_then(|m| m.check_license(accept_license).map(|()| m))
        .and_then(|m| cache.import(m, file).map(|_| m))
        .map_err(|e| e.report())?;
    Ok(model_entry(info, cache))
}

/// Measures an installed `model` on `device` through the same core function as the MCP tool
/// `benchmark_model`, with its default length of synthetic audio. Unlike the tool it never
/// downloads: the UI offers the measurement only for installed models.
pub fn benchmark(
    model: &ModelId,
    device: Device,
    registry: &Registry,
    cache: &ModelCache,
) -> Result<Benchmark, ErrorReport> {
    let info = registry
        .get(model)
        .ok_or_else(|| Error::UnknownModel(model.clone()).report())?;
    if !cache.is_installed(info) {
        return Err(Error::NotInstalled(model.clone()).report());
    }
    benchmark_model(info, cache, device, DEFAULT_BENCHMARK_SECONDS).map_err(|e| e.report())
}

/// Reads the file header, so unreadable or unsupported files fail before a job starts.
pub fn inspect_file(path: &Path) -> Result<FileInfo, ErrorReport> {
    let duration = audio_duration(path).map_err(|e| e.report())?;
    Ok(FileInfo {
        path: path.to_owned(),
        name: path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        duration_s: duration.map(|d| d.as_secs_f64()),
    })
}

/// What in a source makes stems sound harsh or dull, found before a job starts.
#[derive(Debug, PartialEq, Serialize)]
pub struct InputCheck {
    /// See `FileLevels::flat_peaks`.
    pub flat_peaks: u64,
    /// Where content ends, only when `spectral_cutoff` calls the source band limited.
    pub cutoff_hz: Option<f64>,
    /// See `FileLevels::hum_hz`.
    pub hum_hz: Option<u32>,
    /// Only when `FileLevels::noisy_floor_dbfs` calls the source noisy.
    pub noise_floor_dbfs: Option<f64>,
}

/// Streams the whole file twice, so the UI calls it off the main thread after `inspect_file`.
pub fn check_input(path: &Path) -> Result<InputCheck, ErrorReport> {
    let levels = measure_levels(path).map_err(|e| e.report())?;
    let cutoff = spectral_cutoff(path).map_err(|e| e.report())?;
    Ok(InputCheck {
        flat_peaks: levels.flat_peaks,
        cutoff_hz: cutoff.cutoff_hz.filter(|_| !cutoff.notes.is_empty()),
        hum_hz: levels.hum_hz,
        noise_floor_dbfs: levels.noisy_floor_dbfs(),
    })
}

/// Tempo and key through the same core function as the MCP tool `analyze_audio`, only for a
/// file the user put in the queue.
pub fn analyze_source(
    path: &Path,
    queued: &dyn Fn(&Path) -> bool,
) -> Result<Analysis, ErrorReport> {
    if !queued(path) {
        return Err(not_queued(path));
    }
    analyze_audio(path).map_err(|e| e.report())
}

/// Model-free mid and side of a queued file through `core::mid_side`, the function behind
/// the MCP tool of the same name, into `out_dir`; never replaces a file.
pub fn source_mid_side(
    path: &Path,
    out_dir: &Path,
    queued: &dyn Fn(&Path) -> bool,
) -> Result<MidSideOutcome, ErrorReport> {
    if !queued(path) {
        return Err(not_queued(path));
    }
    mid_side(path, out_dir, None, false).map_err(|e| e.report())
}

fn not_queued(path: &Path) -> ErrorReport {
    ErrorReport {
        code: "path_not_allowed".to_owned(),
        message: format!("{} is not in the queue", path.display()),
        hint: "add the file to the queue first",
    }
}

/// What the UI chose for one file; everything else keeps the core defaults.
#[derive(Debug, Deserialize)]
pub struct SeparateArgs {
    pub input: PathBuf,
    pub model: ModelId,
    pub stems: Vec<Stem>,
    /// `None` keeps the source bit depth.
    pub format: Option<OutputFormat>,
    pub out_dir: PathBuf,
    pub existing: Existing,
    pub device: Device,
    /// See `SeparateRequest::target_lufs`; `None` keeps the level of the model.
    pub target_lufs: Option<f64>,
    /// See `SeparateRequest::overlap`; `None` uses the default.
    pub overlap: Option<f32>,
    /// See `SeparateRequest::shifts`.
    pub shifts: u32,
    /// See `SeparateRequest::skip_silent`.
    #[serde(default)]
    pub skip_silent: bool,
    /// See `SeparateRequest::band_limits`.
    #[serde(default)]
    pub band_limits: Vec<BandLimit>,
    /// Models averaged in place of `model`, weights in any scale; empty runs `model` alone.
    #[serde(default)]
    pub ensemble: Vec<EnsembleMember>,
    /// See `SeparateRequest::wiener_iterations`.
    #[serde(default)]
    pub wiener_iterations: u32,
    /// See `SeparateRequest::naming`; `None` uses `DEFAULT_NAMING`.
    #[serde(default)]
    pub naming: Option<String>,
}

/// What happens to stem files an earlier run left in the output folder.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Existing {
    /// Return them if the earlier run had the same source, models and settings.
    Reuse,
    Overwrite,
    /// Fail with `output_exists`.
    Abort,
}

/// What the UI chose before the start; the rest keeps the defaults of [`SeparateArgs`].
#[derive(Debug, Deserialize)]
pub struct EstimateArgs {
    pub input: PathBuf,
    pub model: ModelId,
    pub stems: Vec<Stem>,
    pub format: Option<OutputFormat>,
    pub device: Device,
    /// See `SeparateRequest::overlap`; `None` uses the default.
    pub overlap: Option<f32>,
    /// See `SeparateRequest::shifts`.
    pub shifts: u32,
    /// See [`SeparateArgs::ensemble`].
    #[serde(default)]
    pub ensemble: Vec<EnsembleMember>,
}

/// Same fields as the MCP tool `estimate_job`.
#[derive(Debug, Serialize)]
pub struct Estimated {
    #[serde(flatten)]
    pub job: JobEstimate,
    #[serde(flatten)]
    pub outputs: OutputEstimate,
}

/// Time, files and disk space of separating `args.input`, from the file header and the
/// real-time factor benchmarked on this machine, if any.
pub fn estimate(
    args: EstimateArgs,
    registry: &Registry,
    cache: &ModelCache,
) -> Result<Estimated, ErrorReport> {
    let ids = if args.ensemble.is_empty() {
        vec![args.model]
    } else {
        args.ensemble.into_iter().map(|m| m.model).collect()
    };
    let models = ids
        .iter()
        .map(|id| {
            let model = registry
                .get(id)
                .ok_or_else(|| Error::UnknownModel(id.clone()).report())?;
            Ok((
                model,
                measured_realtime_factor(cache, &model.id, args.device),
            ))
        })
        .collect::<Result<Vec<_>, ErrorReport>>()?;
    let job = estimate_ensemble(
        &args.input,
        &models,
        None,
        args.shifts,
        args.overlap.unwrap_or(DEFAULT_OVERLAP),
    )
    .map_err(|e| e.report())?;
    let outputs =
        estimate_outputs(&args.input, &args.stems, false, args.format).map_err(|e| e.report())?;
    Ok(Estimated { job, outputs })
}

/// What a finished separation wrote, for step 3.
#[derive(Debug, Serialize)]
pub struct Separated {
    pub outputs: Vec<PathBuf>,
    pub notes: Vec<String>,
    /// Level of each written stem, measured from the files for reused ones.
    pub levels: Vec<StemLevel>,
    /// The outputs come from an earlier run; nothing was computed.
    pub reused: bool,
    /// Whether every model of the run allows commercial use; `None` where core does not know.
    pub commercial_use: Option<bool>,
    /// The chosen GPU was not usable and the run fell back to the CPU; not among `notes`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    /// The part of the source a preview separated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<Excerpt>,
    /// Outputs of a pipeline that a later step consumed; the others are its final tracks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub intermediates: Vec<PathBuf>,
}

/// Cancellation tokens of the running separations, keyed by input file.
#[derive(Default)]
pub struct Jobs(Mutex<HashMap<PathBuf, CancellationToken>>);

impl Jobs {
    pub fn start(&self, input: &Path) -> CancellationToken {
        let token = CancellationToken::new();
        self.lock().insert(input.to_owned(), token.clone());
        token
    }

    /// `false` if no separation of `input` is running.
    pub fn cancel(&self, input: &Path) -> bool {
        self.lock().get(input).inspect(|t| t.cancel()).is_some()
    }

    pub fn finish(&self, input: &Path) {
        self.lock().remove(input);
    }

    /// Holds the separation of `input` at its next checkpoint, keeping its progress.
    pub fn pause(&self, input: &Path) -> Result<(), ErrorReport> {
        self.with_token(input, CancellationToken::pause)
    }

    pub fn resume(&self, input: &Path) -> Result<(), ErrorReport> {
        self.with_token(input, CancellationToken::resume)
    }

    fn with_token(&self, input: &Path, f: fn(&CancellationToken)) -> Result<(), ErrorReport> {
        let jobs = self.lock();
        let token = jobs.get(input).ok_or_else(|| ErrorReport {
            code: "unknown_job".to_owned(),
            message: format!("no separation of {} is running", input.display()),
            hint: "start a separation first",
        })?;
        f(token);
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, CancellationToken>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The audio files among `outputs`; only these may be previewed.
pub fn playable(outputs: &[PathBuf]) -> impl Iterator<Item = &PathBuf> {
    outputs.iter().filter(|p| {
        p.extension()
            .is_some_and(|e| AUDIO_EXTENSIONS.iter().any(|a| e.eq_ignore_ascii_case(a)))
    })
}

/// Width of the result-row waveform in points.
pub const WAVEFORM_POINTS: usize = 400;

/// Overview of one written stem for the result list.
#[derive(Debug, Serialize)]
pub struct StemWaveform {
    pub duration_s: f64,
    /// Peak level per equal time slice, 0..=1.
    pub peaks: Vec<f64>,
}

/// `written`: the file is one this app wrote and may preview (ADR-0022); others are refused.
pub fn stem_waveform(path: &Path, written: bool) -> Result<StemWaveform, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    let wave = waveform_peaks(path, WAVEFORM_POINTS).map_err(|e| e.report())?;
    Ok(StemWaveform {
        duration_s: wave.duration_s,
        peaks: wave
            .buckets
            .iter()
            .map(|p| p.min.abs().max(p.max.abs()).min(1.0))
            .collect(),
    })
}

/// Phase check of a stem; same `written` rule as [`stem_waveform`].
pub fn stem_phase(path: &Path, written: bool) -> Result<StereoReport, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    stereo_report(path).map_err(|e| e.report())
}

/// Clicks in a stem with the default thresholds; same `written` rule as [`stem_waveform`].
pub fn stem_clicks(path: &Path, written: bool) -> Result<ClickReport, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    detect_clicks(path, &ClickOptions::default()).map_err(|e| e.report())
}

/// SDR and SI-SDR of a stem against a reference the user picked; same `written` rule as
/// [`stem_waveform`] for the stem. The reference is only read.
pub fn stem_reference(
    path: &Path,
    reference: &Path,
    written: bool,
) -> Result<ReferenceComparison, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    compare_to_reference(path, reference).map_err(|e| e.report())
}

/// Files "Abschnitte exportieren" wrote into `out_dir`.
#[derive(Debug, Serialize)]
pub struct Regions {
    pub out_dir: PathBuf,
    pub files: Vec<RegionFile>,
}

/// Active sections of a stem as single files through `core::export_regions` with the MCP
/// tool's defaults, into `<stem>_regions` next to it; same `written` rule as [`stem_waveform`].
pub fn stem_regions(path: &Path, written: bool) -> Result<Regions, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let out_dir = path.with_file_name(format!("{name}_regions"));
    make_dir(&out_dir)?;
    let files = export_regions(
        path,
        &out_dir,
        &ActivityOptions::default(),
        0.05,
        None,
        false,
    )
    .map_err(|e| e.report())?;
    Ok(Regions { out_dir, files })
}

/// Silent edges of a stem cut through `core::trim_silence` with the MCP tool's defaults into
/// `<stem>_trimmed.wav` next to it, never replacing a file; same `written` rule as
/// [`stem_waveform`].
pub fn stem_trim(path: &Path, written: bool) -> Result<TrimOutcome, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let output = path.with_file_name(format!("{name}_trimmed.wav"));
    trim_silence(path, -60.0, 10.0, &output, None, false).map_err(|e| e.report())
}

/// A copy of a stem with 10 ms linear fades in and out (the MCP tool's defaults) through
/// `core::fade_edges` as `<stem>_faded.wav` next to it, never replacing a file; same `written`
/// rule as [`stem_waveform`].
pub fn stem_fade(path: &Path, written: bool) -> Result<FadeOutcome, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let output = path.with_file_name(format!("{name}_faded.wav"));
    fade_edges(path, 10.0, 10.0, &output, None, false).map_err(|e| e.report())
}

/// A copy of a stem with the polarity of all channels flipped through `core::invert_polarity`
/// as `<stem>_inverted.wav` next to it, never replacing a file; same `written` rule as
/// [`stem_waveform`].
pub fn stem_invert(path: &Path, written: bool) -> Result<RemapOutcome, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let output = path.with_file_name(format!("{name}_inverted.wav"));
    invert_polarity(path, None, &output, None, false).map_err(|e| e.report())
}

/// A mono copy of a stem, the mean of left and right through `core::remap_channels`, as
/// `<stem>_mono.wav` next to it, never replacing a file; same `written` rule as
/// [`stem_waveform`].
pub fn stem_mono(path: &Path, written: bool) -> Result<RemapOutcome, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let output = path.with_file_name(format!("{name}_mono.wav"));
    remap_channels(path, ChannelMode::MonoSum, &output, None, false).map_err(|e| e.report())
}

/// A copy of a stereo stem with its channels rearranged by `mode` through
/// `core::remap_channels`, as `<stem>_<mode>.wav` next to it (`swap`, `left_to_both`,
/// `right_to_both`), never replacing a file; same `written` rule as [`stem_waveform`].
pub fn stem_channels(
    path: &Path,
    mode: ChannelMode,
    written: bool,
) -> Result<RemapOutcome, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let suffix = serde_json::to_value(mode).unwrap_or_default();
    let output = path.with_file_name(format!(
        "{name}_{}.wav",
        suffix.as_str().unwrap_or("remapped")
    ));
    remap_channels(path, mode, &output, None, false).map_err(|e| e.report())
}

/// Loudness of a stem once per [`LOUDNESS_STEP_S`] through `core::loudness_timeline`; same
/// `written` rule as [`stem_waveform`].
pub fn stem_loudness(path: &Path, written: bool) -> Result<LoudnessTimeline, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    loudness_timeline(path, LOUDNESS_STEP_S).map_err(|e| e.report())
}

/// One point a second: fine enough to find a passage, few enough for a long song.
const LOUDNESS_STEP_S: f64 = 1.0;

/// Energy per octave band of a stem through `core::band_energy`; same `written` rule as
/// [`stem_waveform`].
pub fn stem_bands(path: &Path, written: bool) -> Result<BandEnergy, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    band_energy(path).map_err(|e| e.report())
}

/// Audible time ranges of a stem through `core::activity_regions` with default options; same
/// `written` rule as [`stem_waveform`].
pub fn stem_activity(path: &Path, written: bool) -> Result<Vec<Region>, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    activity_regions(path, &ActivityOptions::default()).map_err(|e| e.report())
}

/// A copy of a stem without its DC offset through `core::remove_dc` as `<stem>_dc.wav` next
/// to it, never replacing a file; same `written` rule as [`stem_waveform`].
pub fn stem_dc(path: &Path, written: bool) -> Result<DcOutcome, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let output = path.with_file_name(format!("{name}_dc.wav"));
    remove_dc(path, &output, None, false).map_err(|e| e.report())
}

/// A copy of a stem at one peak (dBFS) or loudness (LUFS) target through `core::normalize_file`
/// as `<stem>_norm.wav` next to it, never replacing a file; same `written` rule as
/// [`stem_waveform`].
pub fn stem_normalize(
    path: &Path,
    peak_dbfs: Option<f64>,
    lufs: Option<f64>,
    written: bool,
) -> Result<NormalizeOutcome, ErrorReport> {
    if !written {
        return Err(not_written(path));
    }
    let target = match (peak_dbfs, lufs) {
        (Some(x), None) => NormalizeTarget::PeakDbfs(x),
        (None, Some(x)) => NormalizeTarget::Lufs(x),
        _ => {
            return Err(Error::InvalidParameter(
                "give exactly one of peak_dbfs and lufs".to_owned(),
            )
            .report());
        }
    };
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let output = path.with_file_name(format!("{name}_norm.wav"));
    normalize_file(path, &output, target, None, false).map_err(|e| e.report())
}

/// Windows long enough to hear what leaks, short enough to find it again.
const BLEED_WINDOW_S: f64 = 3.0;

/// Bleed between two stems of a run; both must be files the app wrote (ADR-0022).
pub fn stem_bleed(
    a: &Path,
    b: &Path,
    written: &dyn Fn(&Path) -> bool,
) -> Result<BleedReport, ErrorReport> {
    if let Some(foreign) = [a, b].into_iter().find(|p| !written(p)) {
        return Err(not_written(foreign));
    }
    bleed_report(a, b, BLEED_WINDOW_S).map_err(|e| e.report())
}

fn not_written(path: &Path) -> ErrorReport {
    ErrorReport {
        code: "path_not_allowed".to_owned(),
        message: format!("{} was not written by this app", path.display()),
        hint: "use the stems of a separation from this session",
    }
}

/// What "Exportieren als …" asks for: written stems into another format and rate.
#[derive(Debug, Deserialize)]
pub struct ExportArgs {
    pub files: Vec<PathBuf>,
    pub format: OutputFormat,
    /// `None` keeps the rate of each file.
    pub sample_rate: Option<u32>,
    /// `None`: a sub-folder named after format and rate next to the first file.
    pub out_dir: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct Exported {
    pub out_dir: PathBuf,
    pub outputs: Vec<PathBuf>,
    pub notes: Vec<String>,
}

/// Converts written stems through `core::convert_audio`, the function behind the MCP tool.
/// `written` tells whether this app wrote a file (ADR-0022); any other file refuses the
/// whole export. Nothing is written if one target already exists.
pub fn export_outputs(
    args: ExportArgs,
    written: &dyn Fn(&Path) -> bool,
) -> Result<Exported, ErrorReport> {
    let first = args
        .files
        .first()
        .ok_or_else(|| Error::InvalidParameter("no files to export".to_owned()).report())?;
    if let Some(path) = args.files.iter().find(|p| !written(p)) {
        return Err(not_written(path));
    }
    let out_dir = args.out_dir.clone().unwrap_or_else(|| {
        let name = match args.sample_rate {
            Some(hz) => format!("export-{}-{hz}", format_name(args.format)),
            None => format!("export-{}", format_name(args.format)),
        };
        first.parent().unwrap_or(Path::new("")).join(name)
    });
    let targets: Vec<PathBuf> = args
        .files
        .iter()
        .map(|f| {
            out_dir
                .join(f.file_name().unwrap_or_default())
                .with_extension(args.format.extension())
        })
        .collect();
    if let Some(taken) = targets.iter().find(|t| t.exists()) {
        return Err(Error::OutputExists(taken.clone()).report());
    }
    make_dir(&out_dir)?;
    let mut notes = Vec::new();
    for (file, target) in args.files.iter().zip(&targets) {
        let done = convert_audio(file, target, args.sample_rate, Some(args.format), false)
            .map_err(|e| e.report())?;
        for note in done.notes {
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
    }
    Ok(Exported {
        out_dir,
        outputs: targets,
        notes,
    })
}

fn make_dir(dir: &Path) -> Result<(), ErrorReport> {
    std::fs::create_dir_all(dir).map_err(|e| {
        Error::Write {
            path: dir.to_owned(),
            reason: e.to_string(),
        }
        .report()
    })
}

fn format_name(format: OutputFormat) -> &'static str {
    match format {
        OutputFormat::Wav16 => "wav16",
        OutputFormat::Wav24 => "wav24",
        OutputFormat::Wav32Float => "wav32f",
        OutputFormat::Flac => "flac",
    }
}

/// What "Kombinieren …" asks for: written stems, each with its gain, into one file.
#[derive(Debug, Deserialize)]
pub struct MixArgs {
    pub inputs: Vec<MixInput>,
    pub format: OutputFormat,
    /// File name without extension; no folders.
    pub name: String,
    /// `None`: the folder of the first stem.
    pub out_dir: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct Mixed {
    pub out_dir: PathBuf,
    #[serde(flatten)]
    pub outcome: MixOutcome,
}

/// Mixes written stems through `core::mix_stems`, the function behind the MCP tool.
/// `written` tells whether this app wrote a file (ADR-0022); an existing target is kept.
pub fn mix_outputs(args: MixArgs, written: &dyn Fn(&Path) -> bool) -> Result<Mixed, ErrorReport> {
    // A colon would name an NTFS alternate data stream on Windows.
    if Path::new(&args.name).file_name() != Some(args.name.as_ref()) || args.name.contains(':') {
        return Err(
            Error::InvalidParameter(format!("{:?} is not a plain file name", args.name)).report(),
        );
    }
    let first = args
        .inputs
        .first()
        .ok_or_else(|| Error::InvalidParameter("no stems to mix".to_owned()).report())?;
    if let Some(input) = args.inputs.iter().find(|i| !written(&i.path)) {
        return Err(not_written(&input.path));
    }
    let out_dir = args
        .out_dir
        .clone()
        .unwrap_or_else(|| first.path.parent().unwrap_or(Path::new("")).to_owned());
    make_dir(&out_dir)?;
    let output = out_dir.join(format!("{}.{}", args.name, args.format.extension()));
    let outcome =
        mix_stems(&args.inputs, &output, Some(args.format), false).map_err(|e| e.report())?;
    Ok(Mixed { out_dir, outcome })
}

/// What "Summe prüfen" asks for: the source of a run and the stems it wrote.
#[derive(Debug, Deserialize)]
pub struct NullTestArgs {
    pub original: PathBuf,
    pub stems: Vec<PathBuf>,
}

/// Measures the stems against their source through `core::null_test`, the function behind
/// the MCP tool. `source` tells whether a run of this app read the file, `written` whether
/// this app wrote it (ADR-0022).
pub fn null_test_outputs(
    args: NullTestArgs,
    source: &dyn Fn(&Path) -> bool,
    written: &dyn Fn(&Path) -> bool,
) -> Result<NullReport, ErrorReport> {
    if !source(&args.original) {
        return Err(not_source(&args.original));
    }
    if let Some(stem) = args.stems.iter().find(|p| !written(p)) {
        return Err(not_written(stem));
    }
    null_test(&args.original, &args.stems).map_err(|e| e.report())
}

fn not_source(path: &Path) -> ErrorReport {
    ErrorReport {
        code: "path_not_allowed".to_owned(),
        message: format!("{} is not the source of a run", path.display()),
        hint: "separate the file in this session first",
    }
}

/// Largest offset "Versatz zur Quelle prüfen" looks for, in seconds.
const STEM_OFFSET_MAX_S: f64 = 0.5;

/// Offset of a written stem against the source of its run (`core::align_offset`).
pub fn stem_offset(
    source: &Path,
    stem: &Path,
    is_source: &dyn Fn(&Path) -> bool,
    written: bool,
) -> Result<AlignReport, ErrorReport> {
    if !is_source(source) {
        return Err(not_source(source));
    }
    if !written {
        return Err(not_written(stem));
    }
    align_offset(source, stem, STEM_OFFSET_MAX_S).map_err(|e| e.report())
}

/// Shifts a written stem by the negated [`stem_offset`] into `<stem>_aligned.wav` next to it
/// (`core::shift_audio`), never replacing a file; `None` when the stem is already sample-exact
/// or no offset is measurable.
pub fn stem_align(
    source: &Path,
    stem: &Path,
    is_source: &dyn Fn(&Path) -> bool,
    written: bool,
) -> Result<Option<ShiftOutcome>, ErrorReport> {
    let report = stem_offset(source, stem, is_source, written)?;
    let Some(offset_s) = report.offset_s.filter(|_| report.offset_frames != Some(0)) else {
        return Ok(None);
    };
    let name = stem.file_stem().unwrap_or_default().to_string_lossy();
    let output = stem.with_file_name(format!("{name}_aligned.wav"));
    shift_audio(stem, -offset_s * 1000.0, &output, None, false)
        .map(Some)
        .map_err(|e| e.report())
}

/// Separates one file through the same core function as the CLI and the MCP tool.
pub fn separate(
    args: SeparateArgs,
    registry: &Registry,
    cache: &ModelCache,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Separated, ErrorReport> {
    let outcome = separate_file(&separate_request(args), registry, cache, cancel, progress)
        .map_err(|e| e.report())?;
    Ok(separated(outcome))
}

/// Checks one stem's filters with the same rule `separate_file` applies, so the UI can
/// show an `invalid_parameter` at the field before a run starts.
pub fn check_band_limits(limits: &[BandLimit], stems: &[Stem]) -> Result<(), ErrorReport> {
    vsplit_core::check_band_limits(limits, stems).map_err(|e| e.report())
}

/// Checks a naming scheme with the rule `separate_file` applies, so the UI can show
/// `invalid_naming` at the field before a run starts.
pub fn check_naming(naming: &str) -> Result<(), ErrorReport> {
    vsplit_core::validate_naming(naming).map_err(|e| e.report())
}

fn separate_request(args: SeparateArgs) -> SeparateRequest {
    SeparateRequest {
        target_lufs: args.target_lufs,
        overlap: args.overlap,
        shifts: args.shifts,
        skip_silent: args.skip_silent,
        band_limits: args.band_limits,
        ensemble: scaled_to_one(args.ensemble),
        wiener_iterations: args.wiener_iterations,
        naming: args.naming,
        ..request(
            args.input,
            args.model,
            args.stems,
            args.format,
            args.out_dir,
            args.existing,
            args.device,
        )
    }
}

/// The UI weighs each model against the others; core wants weights that add up to 1.
/// A sum of 0 stays as it is, so core reports it.
fn scaled_to_one(mut members: Vec<EnsembleMember>) -> Vec<EnsembleMember> {
    let sum: f32 = members.iter().map(|m| m.weight).sum();
    if sum > 0.0 {
        members.iter_mut().for_each(|m| m.weight /= sum);
    }
    members
}

/// What "Vorschau 30 s" asks for.
#[derive(Debug, Deserialize)]
pub struct PreviewArgs {
    pub input: PathBuf,
    pub model: ModelId,
    pub out_dir: PathBuf,
    pub device: Device,
    /// See `SeparateRequest::target_lufs`; `None` keeps the level of the model.
    pub target_lufs: Option<f64>,
    /// See `SeparateRequest::overlap`; `None` uses the default.
    pub overlap: Option<f32>,
    /// See `SeparateRequest::wiener_iterations`.
    #[serde(default)]
    pub wiener_iterations: u32,
}

/// Length of the excerpt behind "Vorschau 30 s".
pub const PREVIEW_SECONDS: f64 = 30.0;

/// Sub-folder of the output folder that holds previews, so they never replace full results.
pub const PREVIEW_DIR: &str = "preview";

/// Separates the loudest [`PREVIEW_SECONDS`] of `args.input` with all stems of the model
/// through `core::separate_preview`, the function behind the MCP tool, into
/// `<out_dir>/preview/`; an earlier preview there is replaced.
pub fn preview(
    args: PreviewArgs,
    registry: &Registry,
    cache: &ModelCache,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Separated, ErrorReport> {
    let out_dir = args.out_dir.join(PREVIEW_DIR);
    // A missing output folder is not created; core reports it as invalid.
    if args.out_dir.is_dir() {
        make_dir(&out_dir)?;
    }
    let excerpt = loudest_excerpt(&args.input, PREVIEW_SECONDS).map_err(|e| e.report())?;
    let outcome = separate_preview(
        &preview_request(args, out_dir, excerpt.start_s),
        registry,
        cache,
        cancel,
        progress,
    )
    .map_err(|e| e.report())?;
    Ok(Separated {
        excerpt: Some(excerpt),
        ..separated(outcome)
    })
}

fn preview_request(args: PreviewArgs, out_dir: PathBuf, start_s: f64) -> PreviewRequest {
    PreviewRequest {
        input: args.input,
        out_dir,
        start_s,
        duration_s: PREVIEW_SECONDS,
        models: vec![args.model],
        overwrite: true,
        overlap: args.overlap,
        wiener_iterations: args.wiener_iterations,
        device: args.device,
        target_lufs: args.target_lufs,
    }
}

/// What the UI chose for every ready file of the queue.
#[derive(Debug, Deserialize)]
pub struct SeparateAllArgs {
    pub inputs: Vec<PathBuf>,
    pub model: ModelId,
    pub stems: Vec<Stem>,
    pub format: Option<OutputFormat>,
    pub out_dir: PathBuf,
    /// A batch never overwrites, so `Overwrite` acts like `Abort`.
    pub existing: Existing,
    pub device: Device,
    /// See `SeparateRequest::target_lufs`; `None` keeps the level of the model.
    pub target_lufs: Option<f64>,
    /// See `SeparateRequest::overlap`; `None` uses the default.
    pub overlap: Option<f32>,
    /// See `SeparateRequest::shifts`.
    pub shifts: u32,
    /// See `SeparateRequest::skip_silent`.
    #[serde(default)]
    pub skip_silent: bool,
    /// See `SeparateRequest::band_limits`.
    #[serde(default)]
    pub band_limits: Vec<BandLimit>,
    /// Models averaged in place of `model`, weights in any scale; empty runs `model` alone.
    #[serde(default)]
    pub ensemble: Vec<EnsembleMember>,
    /// See `SeparateRequest::wiener_iterations`.
    #[serde(default)]
    pub wiener_iterations: u32,
    /// See `SeparateRequest::naming`; `None` uses `DEFAULT_BATCH_NAMING`.
    #[serde(default)]
    pub naming: Option<String>,
}

/// What a running separation sends the window whenever one of the fields changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Progress {
    pub percent: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
    /// Running step of a pipeline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<Stage>,
}

/// Step `current` (from 1) of `total`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Stage {
    pub current: usize,
    pub total: usize,
}

/// What "Mehrstufig" starts for one file.
#[derive(Debug, Deserialize)]
pub struct PipelineArgs {
    pub input: PathBuf,
    pub pipeline: Pipeline,
    /// `None` keeps the source bit depth.
    pub format: Option<OutputFormat>,
    pub out_dir: PathBuf,
    pub overwrite: bool,
}

/// Reads a pipeline TOML file and checks it like the MCP tool `pipeline_validate`.
pub fn validate_pipeline(path: &Path, registry: &Registry) -> Result<PipelinePlan, ErrorReport> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        Error::Open {
            path: path.to_owned(),
            reason: e.to_string(),
        }
        .report()
    })?;
    Pipeline::from_toml(&text)
        .and_then(|p| p.validate(registry))
        .map_err(|e| e.report())
}

/// Runs a pipeline through the same core function as the MCP tool `pipeline_run`, keeping
/// the intermediate tracks so the result list can show them apart from the final ones.
/// `progress` gets each step as it starts.
pub fn run_pipeline(
    args: PipelineArgs,
    registry: &Registry,
    run_step: &mut StepRunner,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<Separated, ErrorReport> {
    let mut pipeline = args.pipeline;
    pipeline.keep_intermediates = true;
    let tracks = pipeline
        .validate(registry)
        .map_err(|e| e.report())?
        .intermediates;
    let total = pipeline.steps.len();
    let request = PipelineRequest {
        input: args.input,
        out_dir: args.out_dir,
        pipeline,
        format: args.format,
        overwrite: args.overwrite,
    };
    let mut current = 0;
    let outcome = run_pipeline_with(
        &request,
        registry,
        &mut |step, audio, cancel| {
            current += 1;
            progress(Progress {
                percent: ((current - 1) * 100 / total) as u8,
                phase: None,
                stage: Some(Stage { current, total }),
            });
            run_step(step, audio, cancel)
        },
        cancel,
        &mut |_| {},
    )
    .map_err(|e| e.report())?;
    // Every output is named `<title>_<track>.<ext>`.
    let intermediates = outcome
        .outputs
        .iter()
        .filter(|p| {
            let stem = p.file_stem().unwrap_or_default().to_string_lossy();
            tracks.iter().any(|t| stem.ends_with(&format!("_{t}")))
        })
        .cloned()
        .collect();
    Ok(Separated {
        intermediates,
        ..separated(outcome)
    })
}

/// One file of a batch as the queue shows it.
#[derive(Debug, Serialize)]
pub struct BatchItem {
    pub input: PathBuf,
    pub state: EntryState,
    pub percent: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Separated>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorReport>,
}

/// Separates `args.inputs` one after another through the core batch, like MCP
/// `batch_submit`: a failing file is marked and the others go on. Failed entries kept
/// from an earlier batch in `out_dir` are tried again. `on_update` gets every entry a
/// few times a second until all are finished; the finished entries are returned.
/// `cancel` stops the batch like MCP `batch_cancel`: done entries stay done.
pub fn separate_all(
    args: SeparateAllArgs,
    runner: Runner,
    cancel: &CancellationToken,
    on_update: &mut dyn FnMut(Vec<BatchItem>),
) -> Result<Vec<BatchItem>, ErrorReport> {
    let out_dir = args.out_dir.clone();
    let request = SeparateRequest {
        target_lufs: args.target_lufs,
        overlap: args.overlap,
        shifts: args.shifts,
        skip_silent: args.skip_silent,
        band_limits: args.band_limits,
        ensemble: scaled_to_one(args.ensemble),
        wiener_iterations: args.wiener_iterations,
        naming: args.naming,
        ..request(
            PathBuf::new(),
            args.model,
            args.stems,
            args.format,
            args.out_dir,
            args.existing,
            args.device,
        )
    };
    let batch = Batch::open(request, &args.inputs, runner).map_err(|e| e.report())?;
    let jobs = JobManager::new(1);
    batch.retry_failed(&jobs);
    let mut cancelled = false;
    loop {
        if !cancelled && cancel.is_cancelled() {
            cancelled = true;
            batch.cancel(&jobs);
        }
        let entries = batch.report().entries;
        let finished = entries.iter().all(|e| match e.job_id {
            // The job status is complete only once the job itself has ended.
            Some(id) => jobs.status(id).is_ok_and(|s| {
                matches!(
                    s.state,
                    JobState::Done | JobState::Failed | JobState::Cancelled
                )
            }),
            None => !matches!(e.state, EntryState::Pending | EntryState::Running),
        });
        // The batch file in out_dir may name other files; they are not the UI's to show.
        let items = entries
            .into_iter()
            .filter(|e| args.inputs.contains(&e.input))
            .map(|e| batch_item(e, &jobs, &out_dir))
            .collect();
        if finished {
            return Ok(items);
        }
        on_update(items);
        thread::sleep(Duration::from_millis(200));
    }
}

/// Runs the failed entries among `args.inputs` of the batch in `args.out_dir` again, like
/// MCP `batch_retry_failed`: done entries are not recomputed. Without a batch there or a
/// failed entry nothing runs and the list is empty.
pub fn retry_failed(
    mut args: SeparateAllArgs,
    runner: Runner,
    cancel: &CancellationToken,
    on_update: &mut dyn FnMut(Vec<BatchItem>),
) -> Result<Vec<BatchItem>, ErrorReport> {
    let file = args.out_dir.join(BATCH_FILE);
    let Ok(bytes) = std::fs::read(&file) else {
        return Ok(Vec::new());
    };
    let report: BatchReport = serde_json::from_slice(&bytes).map_err(|e| {
        Error::Open {
            path: file,
            reason: e.to_string(),
        }
        .report()
    })?;
    args.inputs.retain(|input| {
        report
            .entries
            .iter()
            .any(|e| &e.input == input && e.state == EntryState::Failed)
    });
    if args.inputs.is_empty() {
        return Ok(Vec::new());
    }
    separate_all(args, runner, cancel, on_update)
}

/// Outputs outside `out_dir` can only come from an edited batch file, so they are dropped
/// before they become previewable.
fn batch_item(mut entry: BatchEntry, jobs: &JobManager, out_dir: &Path) -> BatchItem {
    entry
        .outputs
        .retain(|p| p.starts_with(out_dir) && !p.components().any(|c| c == Component::ParentDir));
    let status = entry.job_id.and_then(|id| jobs.status(id).ok());
    let done = entry.state == EntryState::Done;
    let percent = if done {
        100
    } else {
        status.as_ref().map_or(0, |s| (s.progress * 100.0) as u8)
    };
    let phase = status.as_ref().and_then(|s| s.phase);
    let (notes, levels, job_error, commercial_use) = status.map_or_else(Default::default, |s| {
        (s.notes, s.levels, s.error, s.commercial_use)
    });
    let error = (entry.state == EntryState::Failed).then(|| {
        // An entry that failed in an earlier run has no job, only its message.
        job_error.unwrap_or_else(|| ErrorReport {
            code: "failed".to_owned(),
            message: entry.error.unwrap_or_default(),
            hint: "",
        })
    });
    BatchItem {
        input: entry.input,
        state: entry.state,
        percent,
        phase,
        result: done.then(|| {
            separated(Outcome {
                outputs: entry.outputs,
                notes,
                levels,
                commercial_use,
                ..Outcome::default()
            })
        }),
        error,
    }
}

fn separated(outcome: Outcome) -> Separated {
    let (fallback, notes): (Vec<_>, Vec<_>) = outcome
        .notes
        .into_iter()
        .partition(|n| n.ends_with(CPU_FALLBACK_NOTE));
    Separated {
        reused: notes.iter().any(|n| n == REUSED_NOTE),
        outputs: outcome.outputs,
        notes,
        levels: outcome.levels,
        commercial_use: outcome.commercial_use,
        fallback: fallback.into_iter().next(),
        excerpt: None,
        intermediates: Vec::new(),
    }
}

/// `core::doctor` (the same call as MCP `doctor`) for the model cache and, if chosen, the
/// output folder.
pub fn system_report(
    registry: &Registry,
    cache: &ModelCache,
    out_dir: Option<&Path>,
) -> DoctorReport {
    let dirs: Vec<PathBuf> = out_dir.map(Path::to_path_buf).into_iter().collect();
    doctor(registry, cache, &dirs)
}

/// The CPU and every GPU that `doctor` reports usable by this build, for the device choice.
pub fn devices(providers: &[Provider]) -> Vec<Device> {
    let gpus = providers
        .iter()
        .filter(|p| p.available && p.enabled)
        .filter_map(|p| match p.name {
            "directml" => Some(Device::Directml),
            "cuda" => Some(Device::Cuda),
            _ => None,
        });
    std::iter::once(Device::Cpu).chain(gpus).collect()
}

fn request(
    input: PathBuf,
    model: ModelId,
    stems: Vec<Stem>,
    format: Option<OutputFormat>,
    out_dir: PathBuf,
    existing: Existing,
    device: Device,
) -> SeparateRequest {
    SeparateRequest {
        input,
        model,
        stems,
        format,
        out_dir,
        overwrite: existing == Existing::Overwrite,
        max_memory_mb: None,
        priority: Priority::default(),
        threads: None,
        naming: None,
        combine: false,
        device,
        headroom: Headroom::default(),
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        ensemble: Vec::new(),
        skip_silent: false,
        band_limits: Vec::new(),
        reuse: existing == Existing::Reuse,
        target_lufs: None,
    }
}

/// Earlier runs of an output folder, like the MCP tool `list_runs`.
pub fn list_runs(dir: &Path) -> Result<RunList, ErrorReport> {
    vsplit_core::list_runs(dir).map_err(|e| e.report())
}

/// The audio files of the run behind `sidecar` that still exist inside `dir`: the only files
/// opening that run may add to the asset scope (ADR-0022).
pub fn run_files(dir: &Path, sidecar: &Path) -> Result<Vec<PathBuf>, ErrorReport> {
    let run = list_runs(dir)?
        .runs
        .into_iter()
        .find(|r| r.sidecar == sidecar)
        .ok_or_else(|| Error::PathNotAllowed(sidecar.to_owned()).report())?;
    let root = dir.canonicalize().map_err(|e| {
        Error::Open {
            path: dir.to_owned(),
            reason: e.to_string(),
        }
        .report()
    })?;
    // Compared canonically, so `..` or a link in a sidecar cannot reach outside the folder.
    let inside: Vec<PathBuf> = run
        .stems
        .into_iter()
        .map(|s| s.path)
        .filter(|p| p.canonicalize().is_ok_and(|c| c.starts_with(&root)))
        .collect();
    Ok(playable(&inside).cloned().collect())
}

/// Shows `dir` in the system file manager; folders only, so no file can be launched this way.
pub fn open_folder(dir: &Path) -> io::Result<()> {
    if !dir.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a folder"));
    }
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(program).arg(dir).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Arc;

    fn write_wav(path: &Path, seconds: u32) {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for _ in 0..spec.sample_rate * seconds * 2 {
            writer.write_sample(0i16).unwrap();
        }
        writer.finalize().unwrap();
    }

    const TWO_STAGES: &str = r#"
[[steps]]
kind = "separate"
model = "spleeter-2stems"

[[steps]]
kind = "dereverb"
input = "vocals"
"#;

    fn pipeline_args(name: &str) -> (tempfile::TempDir, PipelineArgs) {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join(format!("{name}.wav"));
        write_wav(&input, 1);
        let args = PipelineArgs {
            input,
            pipeline: Pipeline::from_toml(TWO_STAGES).unwrap(),
            format: None,
            out_dir: dir.path().to_owned(),
            overwrite: false,
        };
        (dir, args)
    }

    fn pipeline_file(text: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("own.toml");
        std::fs::write(&path, text).unwrap();
        (dir, path)
    }

    #[test]
    fn validate_pipeline_returns_the_resolved_steps_of_a_valid_file() {
        let (_dir, path) = pipeline_file(TWO_STAGES);
        let plan = validate_pipeline(&path, &Registry::builtin()).unwrap();
        let kinds: Vec<_> = plan.pipeline.steps.iter().map(|s| s.kind()).collect();
        assert_eq!(kinds, ["separate", "dereverb"]);
        assert_eq!(plan.finals, ["instrumental", "dry", "reverb"]);
        assert_eq!(plan.intermediates, ["vocals"]);
    }

    #[test]
    fn validate_pipeline_reports_an_unknown_model_with_the_mcp_code() {
        let (_dir, path) = pipeline_file("[[steps]]\nkind = \"separate\"\nmodel = \"no-such\"\n");
        let err = validate_pipeline(&path, &Registry::builtin()).unwrap_err();
        assert_eq!(err.code, "invalid_pipeline");
        assert!(
            err.message.contains("unknown model no-such"),
            "{}",
            err.message
        );
    }

    #[test]
    fn validate_pipeline_refuses_a_file_that_is_no_toml() {
        let (_dir, path) = pipeline_file("not = [toml");
        assert_eq!(
            validate_pipeline(&path, &Registry::builtin())
                .unwrap_err()
                .code,
            "invalid_pipeline"
        );
        let missing = path.with_file_name("missing.toml");
        assert_eq!(
            validate_pipeline(&missing, &Registry::builtin())
                .unwrap_err()
                .code,
            "open"
        );
    }

    #[test]
    fn run_pipeline_runs_both_stages_in_order_and_returns_finals_and_intermediates() {
        let (_dir, args) = pipeline_args("song");
        let mut kinds = Vec::new();
        let mut stages = Vec::new();
        let done = run_pipeline(
            args,
            &Registry::builtin(),
            &mut |step, audio, _| {
                kinds.push(step.kind());
                Ok(vec![audio.clone(); step.outputs().len()])
            },
            &CancellationToken::new(),
            &mut |p| stages.push(p.stage),
        )
        .unwrap();

        assert_eq!(kinds, ["separate", "dereverb"]);
        assert_eq!(
            stages,
            [
                Some(Stage {
                    current: 1,
                    total: 2
                }),
                Some(Stage {
                    current: 2,
                    total: 2
                })
            ]
        );
        let names: Vec<_> = done
            .outputs
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        for name in ["song_instrumental.wav", "song_dry.wav", "song_reverb.wav"] {
            assert!(names.contains(&name.to_owned()), "{names:?}");
        }
        assert_eq!(done.intermediates.len(), 1);
        assert!(done.intermediates[0].ends_with("song_vocals.wav"));
        assert!(done.outputs.contains(&done.intermediates[0]));
    }

    #[test]
    fn cancelling_during_stage_one_skips_stage_two() {
        let (dir, args) = pipeline_args("cancel");
        let cancel = CancellationToken::new();
        let mut kinds = Vec::new();
        let err = run_pipeline(
            args,
            &Registry::builtin(),
            &mut |step, audio, cancel| {
                kinds.push(step.kind());
                cancel.cancel();
                Ok(vec![audio.clone(); step.outputs().len()])
            },
            &cancel,
            &mut |_| {},
        )
        .unwrap_err();

        assert_eq!(err.code, "cancelled");
        assert_eq!(kinds, ["separate"]);
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            1,
            "only the source"
        );
    }

    #[test]
    fn system_report_checks_every_model_the_cache_and_the_output_folder() {
        let registry = Registry::builtin();
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(dir.path().join("cache")).offline();
        let missing = dir.path().join("not-yet").join("out");
        let report = system_report(&registry, &cache, Some(&missing));
        assert_eq!(report.models.len(), registry.models().len());
        assert_eq!(report.dirs.len(), 2);
        assert_eq!(report.dirs[0].path, cache.root());
        assert_eq!(report.dirs[1].path, missing);
        assert!(report.dirs[1].writable && report.dirs[1].problem.is_none());
        assert_eq!(system_report(&registry, &cache, None).dirs.len(), 1);
    }

    #[test]
    fn system_report_flags_an_output_folder_below_a_file_as_not_writable() {
        let registry = Registry::builtin();
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(dir.path().join("cache")).offline();
        let file = dir.path().join("file.txt");
        fs::write(&file, b"x").unwrap();
        let report = system_report(&registry, &cache, Some(&file.join("out")));
        assert!(!report.dirs[1].writable);
        assert!(report.dirs[1].problem.is_some());
        assert!(report.advice.iter().any(|a| a.contains("cannot write to")));
    }

    /// One import-only model whose file must hash to SHA-256("abc").
    const IMPORT_MANIFEST: &str = r#"
default = "imp"

[[models]]
id = "imp"
name = "Import only"
stems = ["vocals", "instrumental"]
sample_rate = 44100
bandwidth_hz = 22050
sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
license = "MIT"
commercial_use = true
strengths = "a"
weaknesses = "a"
sources = ["https://example.org/imp"]
realtime_factor = 0.05
memory_mb = 300
vram_mb = "unknown"
"#;

    #[test]
    fn import_model_installs_a_file_with_matching_checksum_and_rejects_others() {
        let registry = Registry::from_toml(IMPORT_MANIFEST).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(dir.path().join("cache")).offline();
        let wrong = dir.path().join("wrong.onnx");
        fs::write(&wrong, b"abd").unwrap();

        let report = import_model(&id("imp"), &wrong, false, &registry, &cache).unwrap_err();
        assert_eq!(report.code, "checksum");
        assert!(!cache.is_installed(&registry.models()[0]));

        let good = dir.path().join("imp.onnx");
        fs::write(&good, b"abc").unwrap();
        let entry = import_model(&id("imp"), &good, false, &registry, &cache).unwrap();
        assert!(entry.installed);
        assert_eq!(entry.info.id, id("imp"));
        assert!(cache.is_installed(&registry.models()[0]));
    }

    #[test]
    fn import_model_reports_unknown_models() {
        let registry = Registry::builtin();
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(dir.path().join("cache")).offline();
        let report =
            import_model(&id("nope"), &dir.path().join("x"), false, &registry, &cache).unwrap_err();
        assert_eq!(report.code, "unknown_model");
    }

    #[test]
    fn model_list_has_every_registry_model_and_the_default() {
        let registry = Registry::builtin();
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path()).offline();
        let list = model_list(&registry, &cache);
        assert_eq!(list.default, registry.default_model().id);
        assert_eq!(list.models.len(), registry.models().len());
        assert!(list.models.iter().all(|m| !m.installed));
    }

    #[test]
    fn purpose_picks_model_and_stems_like_recommend_preset() {
        let registry = Registry::builtin();
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path()).offline();
        for (goal, preset) in [
            ("instrumental", Preset::Instrumental),
            ("acapella", Preset::Acapella),
            ("drums_only", Preset::DrumsOnly),
            ("four_stems", Preset::FourStems),
        ] {
            let installed = |m: &ModelInfo| cache.is_installed(m);
            let expected = recommend(preset, &registry, &installed, Hardware::detect()).unwrap();
            assert_eq!(recommend_preset(goal, &registry, &cache).unwrap(), expected);
        }
    }

    #[test]
    fn unknown_purpose_is_an_invalid_parameter() {
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path()).offline();
        let err = recommend_preset("karaoke_deluxe", &Registry::builtin(), &cache).unwrap_err();
        assert_eq!(err.code, "invalid_parameter");
    }

    #[test]
    fn model_entries_serialize_flat_like_the_mcp_tool() {
        let registry = Registry::builtin();
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path()).offline();
        let json = serde_json::to_value(model_list(&registry, &cache)).unwrap();
        let first = &json["models"][0];
        for key in [
            "id",
            "name",
            "stems",
            "license",
            "commercial_use",
            "installed",
        ] {
            assert!(first.get(key).is_some(), "missing {key}");
        }
    }

    #[test]
    fn model_entries_name_stem_aliases_like_the_mcp_tool() {
        let registry = Registry::builtin();
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path()).offline();
        let json = serde_json::to_value(model_list(&registry, &cache)).unwrap();
        let models = json["models"].as_array().unwrap();
        let by_id = |id: &str| models.iter().find(|m| m["id"] == id).unwrap();
        assert_eq!(
            by_id("htdemucs")["stem_aliases"],
            serde_json::json!({ "instrumental": "residual" })
        );
        assert!(by_id("spleeter-2stems").get("stem_aliases").is_none());
    }

    fn id(s: &str) -> ModelId {
        ModelId::try_from(s.to_owned()).unwrap()
    }

    fn download(model: &str, accept: bool, cache: &ModelCache) -> Result<(), ErrorReport> {
        download_model(
            &id(model),
            accept,
            &Registry::builtin(),
            cache,
            &mut |_, _| {},
        )
    }

    #[test]
    fn model_list_reports_offline_mode() {
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path());
        assert!(!model_list(&Registry::builtin(), &cache).offline);
        assert!(model_list(&Registry::builtin(), &cache.offline()).offline);
    }

    #[test]
    fn model_entries_carry_the_import_hint_only_for_import_models() {
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path()).offline();
        let list = model_list(&Registry::builtin(), &cache);
        let by_id = |id: &str| {
            list.models
                .iter()
                .find(|m| m.info.id.as_str() == id)
                .unwrap()
        };
        let hint = Error::ImportRequired(id("umx-hq")).hint();
        assert_eq!(by_id("umx-hq").import_hint, Some(hint));
        assert_eq!(by_id("spleeter-2stems").import_hint, None);
    }

    #[test]
    fn download_model_needs_the_license_accepted() {
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path()).offline();
        let report = download("htdemucs", false, &cache).unwrap_err();
        assert_eq!(report.code, "license_not_accepted");
    }

    #[test]
    fn download_model_respects_offline_mode() {
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path()).offline();
        let report = download("spleeter-2stems", false, &cache).unwrap_err();
        assert_eq!(report.code, "offline");
        assert!(!report.hint.is_empty());
    }

    #[test]
    fn download_model_reports_import_only_models() {
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path());
        let report = download("umx-hq", true, &cache).unwrap_err();
        assert_eq!(report.code, "import_required");
    }

    #[test]
    fn download_model_reports_unknown_models() {
        let cache = ModelCache::new(tempfile::tempdir().unwrap().path()).offline();
        assert_eq!(
            download("nope", true, &cache).unwrap_err().code,
            "unknown_model"
        );
    }

    #[test]
    fn download_model_keeps_an_installed_model() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(dir.path()).offline();
        let registry = Registry::builtin();
        let model = registry.get(&id("spleeter-2stems")).unwrap();
        std::fs::create_dir_all(cache.model_dir(&model.id)).unwrap();
        std::fs::write(cache.model_dir(&model.id).join(".sha256"), &model.sha256).unwrap();
        download("spleeter-2stems", false, &cache).unwrap();
        assert!(cache.is_installed(model));
    }

    #[test]
    fn inspect_file_reads_name_and_duration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        write_wav(&path, 2);
        let info = inspect_file(&path).unwrap();
        assert_eq!(info.name, "song.wav");
        assert_eq!(info.duration_s, Some(2.0));
    }

    #[test]
    fn inspect_file_reports_unreadable_files_with_code_and_hint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.wav");
        std::fs::write(&path, "not audio").unwrap();
        let report = inspect_file(&path).unwrap_err();
        assert_eq!(report.code, "unsupported_format");
        assert!(!report.hint.is_empty());
    }

    /// Two seconds of mono 16-bit audio at 44.1 kHz, so the full band reaches 22 kHz.
    fn write_source(path: &Path, sample: &dyn Fn(usize) -> f32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..88_200 {
            let x = sample(i).clamp(-1.0, 1.0);
            writer
                .write_sample((x * f32::from(i16::MAX)) as i16)
                .unwrap();
        }
        writer.finalize().unwrap();
    }

    /// Uniform noise in -0.5..0.5 from a fixed LCG, so the test is repeatable.
    fn noise(i: usize) -> f32 {
        let x = (i as u64 + 1).wrapping_mul(6_364_136_223_846_793_005);
        let x = x.wrapping_add(1_442_695_040_888_963_407) >> 40;
        x as f32 / (1_u64 << 24) as f32 - 0.5
    }

    #[test]
    fn check_input_counts_the_clipped_peaks_of_an_overdriven_sine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("loud.wav");
        write_source(&path, &|i| {
            2.0 * f32::sin(i as f32 * 0.03) + 0.05 * noise(i)
        });
        let check = check_input(&path).unwrap();
        assert!(check.flat_peaks > 0);
    }

    #[test]
    fn check_input_reports_where_low_passed_content_ends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dull.wav");
        let t = |i: usize| i as f32 / 44_100.0;
        // Many sines up to 4 kHz with scattered phases: noise with nothing above 4 kHz.
        write_source(&path, &|i| {
            (1..=40)
                .map(|k| f32::sin(std::f32::consts::TAU * 100.0 * k as f32 * t(i) + k as f32 * 2.4))
                .sum::<f32>()
                / 40.0
        });
        let check = check_input(&path).unwrap();
        assert_eq!(check.flat_peaks, 0);
        assert!(check.cutoff_hz.is_some_and(|hz| hz < 8_000.0));
    }

    #[test]
    fn check_input_finds_nothing_in_a_clean_full_band_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clean.wav");
        write_source(&path, &noise);
        let check = check_input(&path).unwrap();
        assert_eq!(
            check,
            InputCheck {
                flat_peaks: 0,
                cutoff_hz: None,
                hum_hz: None,
                noise_floor_dbfs: None,
            }
        );
    }

    #[test]
    fn check_input_finds_50_hz_hum_before_silence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hum.wav");
        let hum = |i: usize| 0.01 * f32::sin(std::f32::consts::TAU * 50.0 * i as f32 / 44_100.0);
        write_source(&path, &|i| if i < 44_100 { hum(i) } else { 0.0 });
        assert_eq!(check_input(&path).unwrap().hum_hz, Some(50));
    }

    #[test]
    fn check_input_reports_noise_in_the_pauses_of_a_loud_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("noisy.wav");
        // Half seconds of a loud sine, then noise with an RMS near -40 dBFS.
        write_source(&path, &|i| {
            if (i / 22_050).is_multiple_of(2) {
                0.9 * f32::sin(i as f32 * 0.14)
            } else {
                0.035 * noise(i)
            }
        });
        let floor = check_input(&path).unwrap().noise_floor_dbfs.unwrap();
        assert!((floor + 40.0).abs() <= 1.5, "{floor}");
    }

    /// Eight seconds of short 1 kHz bursts every half second: 120 BPM.
    fn write_clicks(path: &Path) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..44_100 * 8 {
            let t = (i % 22_050) as f32 / 44_100.0;
            let x = if t < 0.01 {
                f32::sin(std::f32::consts::TAU * 1000.0 * t) * (1.0 - t / 0.01)
            } else {
                0.0
            };
            writer
                .write_sample((x * f32::from(i16::MAX)) as i16)
                .unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn analyze_source_finds_the_tempo_of_a_queued_click_track() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clicks.wav");
        write_clicks(&path);
        let analysis = analyze_source(&path, &|p| p == path).unwrap();
        let vsplit_core::Estimate::Known(bpm) = analysis.bpm else {
            panic!("{analysis:?}")
        };
        assert!((bpm - 120.0).abs() <= 1.0, "{bpm}");
    }

    #[test]
    fn analyze_source_rejects_a_file_not_in_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clicks.wav");
        write_clicks(&path);
        let err = analyze_source(&path, &|_| false).unwrap_err();
        assert_eq!(err.code, "path_not_allowed");
    }

    /// Stereo 16-bit file with the same 440 Hz tone on both channels.
    fn write_centered_tone(path: &Path) {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for n in 0..8000 {
            let s = (8000.0 * (std::f32::consts::TAU * 440.0 * n as f32 / 8000.0).sin()) as i16;
            writer.write_sample(s).unwrap();
            writer.write_sample(s).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn source_mid_side_writes_two_mono_files_into_the_output_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        write_centered_tone(&path);
        let out = dir.path().join("out");
        fs::create_dir(&out).unwrap();
        let split = source_mid_side(&path, &out, &|p| p == path).unwrap();
        assert_eq!(
            split.files,
            [out.join("song_mid.wav"), out.join("song_side.wav")]
        );
        for file in &split.files {
            assert_eq!(hound::WavReader::open(file).unwrap().spec().channels, 1);
        }
        assert!(
            split.notes.iter().any(|n| n.contains("identical")),
            "{:?}",
            split.notes
        );
    }

    #[test]
    fn source_mid_side_rejects_a_file_not_in_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        write_centered_tone(&path);
        let err = source_mid_side(&path, dir.path(), &|_| false).unwrap_err();
        assert_eq!(err.code, "path_not_allowed");
        assert!(!dir.path().join("song_mid.wav").exists());
    }

    #[test]
    fn source_mid_side_never_replaces_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        write_centered_tone(&path);
        let existing = dir.path().join("song_mid.wav");
        fs::write(&existing, b"keep").unwrap();
        assert!(source_mid_side(&path, dir.path(), &|p| p == path).is_err());
        assert_eq!(fs::read(&existing).unwrap(), b"keep");
    }

    fn estimate_args(input: PathBuf, model: &str) -> EstimateArgs {
        EstimateArgs {
            input,
            model: ModelId::new(model).unwrap(),
            stems: vec![Stem::Vocals, Stem::Instrumental],
            format: None,
            device: Device::Cpu,
            overlap: None,
            shifts: 0,
            ensemble: Vec::new(),
        }
    }

    #[test]
    fn estimate_grows_with_overlap_and_shifts() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("song.wav");
        write_wav(&input, 10);
        let cache = ModelCache::new(dir.path().join("cache")).offline();
        vsplit_core::Benchmark {
            model: id("htdemucs"),
            device: Device::Cpu,
            audio_seconds: 10.0,
            elapsed_seconds: 5.0,
            realtime_factor: 0.5,
            note: None,
        }
        .save(&cache)
        .unwrap();
        let seconds = |overlap, shifts| {
            let args = EstimateArgs {
                overlap,
                shifts,
                ..estimate_args(input.clone(), "htdemucs")
            };
            let json = serde_json::to_value(estimate(args, &Registry::builtin(), &cache).unwrap());
            json.unwrap()["compute_seconds"].as_f64().unwrap()
        };

        let standard = seconds(None, 0);
        assert_eq!(standard, 5.0);
        assert!(seconds(Some(0.75), 2) > seconds(Some(0.5), 1));
        assert!(seconds(Some(0.5), 1) > standard);
    }

    #[test]
    fn benchmark_rejects_a_model_that_is_not_installed_without_downloading_it() {
        let dir = tempfile::tempdir().unwrap();
        // Online on purpose: the command must not fall back to a download.
        let cache = ModelCache::new(dir.path().join("cache"));
        let registry = Registry::builtin();

        let report = benchmark(&id("htdemucs"), Device::Cpu, &registry, &cache).unwrap_err();

        assert_eq!(report.code, "not_installed");
        assert!(!report.hint.is_empty());
        assert!(!cache.model_dir(&id("htdemucs")).exists());
        let unknown = benchmark(&id("nope"), Device::Cpu, &registry, &cache).unwrap_err();
        assert_eq!(unknown.code, "unknown_model");
    }

    #[test]
    #[ignore = "needs the installed htdemucs model"]
    fn benchmark_feeds_the_next_estimate_with_htdemucs() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("song.wav");
        write_wav(&input, 10);
        let cache = ModelCache::new(ModelCache::default_root().unwrap()).offline();
        let registry = Registry::builtin();

        let measured = benchmark(&id("htdemucs"), Device::Cpu, &registry, &cache).unwrap();

        let next = estimate(estimate_args(input, "htdemucs"), &registry, &cache).unwrap();
        let json = serde_json::to_value(&next).unwrap();
        assert_eq!(json["compute_source"], "measured");
        let seconds = json["compute_seconds"].as_f64().unwrap();
        assert!((seconds - 10.0 * measured.realtime_factor).abs() < 1e-6);
    }

    #[test]
    fn estimate_counts_files_and_bytes_without_a_model_like_the_mcp_tool() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("song.wav");
        write_wav(&input, 1);
        let cache = ModelCache::new(dir.path().join("cache")).offline();

        let estimate = estimate(
            estimate_args(input, "htdemucs"),
            &Registry::builtin(),
            &cache,
        )
        .unwrap();

        let json = serde_json::to_value(&estimate).unwrap();
        assert_eq!(json["audio_seconds"], 1.0);
        assert_eq!(json["output_files"], 2);
        assert_eq!(json["output_bytes"], 2 * 8000 * 2 * 2);
        // No benchmark on this machine and no reference value in the registry.
        assert_eq!(json["compute_seconds"], "unknown");
    }

    #[test]
    fn estimate_reports_unknown_models_and_unreadable_files() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("song.wav");
        write_wav(&input, 1);
        let cache = ModelCache::new(dir.path().join("cache")).offline();
        let registry = Registry::builtin();

        let unknown = estimate(estimate_args(input, "nope"), &registry, &cache).unwrap_err();
        let missing = estimate(
            estimate_args(dir.path().join("missing.wav"), "htdemucs"),
            &registry,
            &cache,
        )
        .unwrap_err();

        assert_eq!(unknown.code, "unknown_model");
        assert!(!missing.code.is_empty());
    }

    #[test]
    fn open_folder_refuses_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        write_wav(&path, 1);
        assert!(open_folder(&path).is_err());
    }

    fn separate_args(dir: &Path) -> SeparateArgs {
        let input = dir.join("song.wav");
        write_wav(&input, 3);
        SeparateArgs {
            input,
            model: ModelId::try_from("htdemucs".to_owned()).unwrap(),
            stems: vec![Stem::Vocals, Stem::Instrumental],
            format: None,
            out_dir: dir.to_owned(),
            existing: Existing::Abort,
            device: Device::Cpu,
            target_lufs: None,
            overlap: None,
            shifts: 0,
            skip_silent: false,
            band_limits: Vec::new(),
            ensemble: Vec::new(),
            wiener_iterations: 0,
            naming: None,
        }
    }

    /// A finished earlier run of `args` with a fake model, so no model has to be installed.
    fn earlier_run(args: &SeparateArgs) {
        let model = Registry::builtin().get(&args.model).unwrap().clone();
        let request = SeparateRequest {
            input: args.input.clone(),
            model: args.model.clone(),
            stems: args.stems.clone(),
            format: Some(OutputFormat::Wav16),
            out_dir: args.out_dir.clone(),
            overwrite: false,
            max_memory_mb: None,
            priority: Priority::default(),
            threads: None,
            naming: None,
            combine: false,
            device: Device::default(),
            headroom: Headroom::default(),
            shifts: 0,
            wiener_iterations: 0,
            overlap: None,
            ensemble: Vec::new(),
            skip_silent: false,
            band_limits: Vec::new(),
            reuse: false,
            target_lufs: None,
        };
        vsplit_core::separate_file_recorded(
            &request,
            &[(model, 1.0)],
            &mut |block, _, _| {
                Ok(vec![
                    (Stem::Vocals, block.clone()),
                    (Stem::Instrumental, block.clone()),
                ])
            },
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
    }

    fn separate_again(args: SeparateArgs) -> Result<Separated, ErrorReport> {
        let cache = ModelCache::new(args.out_dir.join("cache")).offline();
        separate(
            args,
            &Registry::builtin(),
            &cache,
            &CancellationToken::new(),
            &mut |_| {},
        )
    }

    #[test]
    fn existing_choices_deserialize_from_the_ui_values() {
        for (value, existing) in [
            ("reuse", Existing::Reuse),
            ("overwrite", Existing::Overwrite),
            ("abort", Existing::Abort),
        ] {
            assert_eq!(
                serde_json::from_value::<Existing>(value.into()).unwrap(),
                existing
            );
        }
    }

    #[test]
    fn devices_offer_the_cpu_always_and_gpus_only_if_this_build_can_use_them() {
        let provider = |name, available, enabled| Provider {
            name,
            available,
            enabled,
        };

        let offered = devices(&[
            provider("cpu", false, true),
            provider("directml", true, true),
            provider("cuda", true, false),
        ]);

        assert_eq!(offered, [Device::Cpu, Device::Directml]);
        assert_eq!(
            serde_json::to_value(offered).unwrap(),
            serde_json::json!(["cpu", "directml"])
        );
    }

    #[test]
    fn separate_args_carry_the_device_from_the_ui_values_into_the_request() {
        for (value, device) in [
            ("cpu", Device::Cpu),
            ("directml", Device::Directml),
            ("cuda", Device::Cuda),
        ] {
            let args: SeparateArgs = serde_json::from_value(serde_json::json!({
                "input": "song.wav", "model": "htdemucs", "stems": ["vocals"], "format": null,
                "out_dir": "out", "existing": "abort", "device": value, "shifts": 0
            }))
            .unwrap();

            let request = request(
                args.input,
                args.model,
                args.stems,
                args.format,
                args.out_dir,
                args.existing,
                args.device,
            );
            assert_eq!(request.device, device);
        }
    }

    #[test]
    fn separate_args_carry_overlap_and_shifts_from_the_ui_values_into_the_request() {
        let args: SeparateArgs = serde_json::from_value(serde_json::json!({
            "input": "song.wav", "model": "htdemucs", "stems": ["vocals"], "format": null,
            "out_dir": "out", "existing": "abort", "device": "cpu", "target_lufs": null,
            "overlap": 0.5, "shifts": 1
        }))
        .unwrap();

        let request = separate_request(args);
        assert_eq!(request.overlap, Some(0.5));
        assert_eq!(request.shifts, 1);
    }

    #[test]
    fn separate_args_carry_wiener_iterations_into_the_request_and_default_to_off() {
        let json = serde_json::json!({
            "input": "song.wav", "model": "umx-hq", "stems": ["vocals"], "format": null,
            "out_dir": "out", "existing": "abort", "device": "cpu", "target_lufs": null,
            "overlap": null, "shifts": 0
        });
        let off: SeparateArgs = serde_json::from_value(json.clone()).unwrap();
        let mut with_two = json;
        with_two["wiener_iterations"] = 2.into();
        let two: SeparateArgs = serde_json::from_value(with_two).unwrap();

        assert_eq!(separate_request(off).wiener_iterations, 0);
        assert_eq!(separate_request(two).wiener_iterations, 2);
    }

    #[test]
    fn separate_reports_too_many_wiener_iterations_through_the_core_error() {
        let dir = tempfile::tempdir().unwrap();
        let args = SeparateArgs {
            model: id("umx-hq"),
            wiener_iterations: 4,
            ..separate_args(dir.path())
        };
        let cache = ModelCache::new(dir.path().join("cache")).offline();

        let error = separate(
            args,
            &Registry::builtin(),
            &cache,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err();

        assert_eq!(error.code, "invalid_parameter");
        assert!(
            error.message.contains("wiener_iterations"),
            "{}",
            error.message
        );
    }

    #[test]
    fn separate_args_carry_band_limits_from_the_ui_values_into_the_request() {
        let args: SeparateArgs = serde_json::from_value(serde_json::json!({
            "input": "song.wav", "model": "htdemucs", "stems": ["vocals"], "format": null,
            "out_dir": "out", "existing": "abort", "device": "cpu", "target_lufs": null,
            "overlap": null, "shifts": 0,
            "band_limits": [{ "stem": "vocals", "highpass_hz": 120.0 }]
        }))
        .unwrap();

        assert_eq!(separate_request(args).band_limits, [vocals_highpass()]);
    }

    fn member(model: &str, weight: f32) -> EnsembleMember {
        EnsembleMember {
            model: id(model),
            weight,
        }
    }

    #[test]
    fn separate_args_carry_the_ensemble_with_weights_scaled_to_one() {
        let args: SeparateArgs = serde_json::from_value(serde_json::json!({
            "input": "song.wav", "model": "htdemucs", "stems": ["vocals"], "format": null,
            "out_dir": "out", "existing": "abort", "device": "cpu", "target_lufs": null,
            "overlap": null, "shifts": 0,
            "ensemble": [{ "model": "htdemucs", "weight": 1.0 }, { "model": "umx-hq", "weight": 3.0 }]
        }))
        .unwrap();

        assert_eq!(
            separate_request(args).ensemble,
            [member("htdemucs", 0.25), member("umx-hq", 0.75)]
        );
    }

    #[test]
    fn estimate_with_an_ensemble_adds_up_every_model() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("song.wav");
        write_wav(&input, 10);
        let cache = ModelCache::new(dir.path().join("cache")).offline();
        for model in ["htdemucs", "umx-hq"] {
            vsplit_core::Benchmark {
                model: id(model),
                device: Device::Cpu,
                audio_seconds: 10.0,
                elapsed_seconds: 5.0,
                realtime_factor: 0.5,
                note: None,
            }
            .save(&cache)
            .unwrap();
        }
        let seconds = |ensemble| {
            let args = EstimateArgs {
                ensemble,
                ..estimate_args(input.clone(), "htdemucs")
            };
            let json = serde_json::to_value(estimate(args, &Registry::builtin(), &cache).unwrap());
            json.unwrap()["compute_seconds"].as_f64().unwrap()
        };

        assert_eq!(seconds(Vec::new()), 5.0);
        let both = vec![member("htdemucs", 1.0), member("umx-hq", 1.0)];
        assert_eq!(seconds(both), 10.0);
    }

    fn vocals_highpass() -> BandLimit {
        BandLimit {
            stem: Stem::Vocals,
            highpass_hz: Some(120.0),
            lowpass_hz: None,
        }
    }

    #[test]
    fn band_limit_errors_come_from_the_core_check() {
        assert!(check_band_limits(&[vocals_highpass()], &[Stem::Vocals]).is_ok());
        let crossed = BandLimit {
            lowpass_hz: Some(80.0),
            ..vocals_highpass()
        };

        let error = check_band_limits(&[crossed], &[Stem::Vocals]).unwrap_err();

        assert_eq!(error.code, "invalid_parameter");
        assert!(error.message.contains("highpass_hz"), "{}", error.message);
    }

    #[test]
    fn separate_all_hands_quality_filters_ensemble_and_wiener_to_every_file() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        let second = dir.path().join("second.wav");
        write_wav(&second, 3);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = seen.clone();
        let fake = fake_runner();
        let runner: Runner = Arc::new(move |request, cancel, progress| {
            record.lock().unwrap().push((
                request.overlap,
                request.shifts,
                request.band_limits.clone(),
                request.ensemble.clone(),
                request.wiener_iterations,
            ));
            fake(request, cancel, progress)
        });

        separate_all(
            SeparateAllArgs {
                inputs: vec![args.input, second],
                model: args.model,
                stems: vec![Stem::Vocals],
                format: None,
                out_dir: args.out_dir,
                existing: Existing::Abort,
                device: Device::Cpu,
                target_lufs: None,
                overlap: Some(0.75),
                shifts: 2,
                skip_silent: false,
                band_limits: vec![vocals_highpass()],
                ensemble: vec![member("htdemucs", 1.0), member("umx-hq", 1.0)],
                wiener_iterations: 1,
                naming: None,
            },
            runner,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();

        let halves = vec![member("htdemucs", 0.5), member("umx-hq", 0.5)];
        let file = (Some(0.75), 2, vec![vocals_highpass()], halves, 1);
        assert_eq!(*seen.lock().unwrap(), [file.clone(), file]);
    }

    #[test]
    fn separate_args_carry_skip_silent_from_the_ui_values_into_the_request() {
        let args: SeparateArgs = serde_json::from_value(serde_json::json!({
            "input": "song.wav", "model": "htdemucs", "stems": ["vocals"], "format": null,
            "out_dir": "out", "existing": "abort", "device": "cpu", "target_lufs": null,
            "overlap": null, "shifts": 0, "skip_silent": true
        }))
        .unwrap();

        assert!(separate_request(args).skip_silent);
    }

    #[test]
    fn check_naming_refuses_what_core_refuses_and_accepts_relative_schemes() {
        for bad in [
            "{stem}.{ext}",
            "/abs/{title}_{stem}.{ext}",
            "../{title}_{stem}.{ext}",
            "{title}_{stem}_{album}.{ext}",
        ] {
            let error = check_naming(bad).unwrap_err();
            assert_eq!(error.code, "invalid_naming", "{bad}");
            assert!(error.message.contains(bad), "{}", error.message);
        }
        for good in [vsplit_core::DEFAULT_NAMING, "{title}/{stem}.{ext}"] {
            check_naming(good).unwrap();
        }
    }

    #[test]
    fn separate_args_carry_the_naming_scheme_into_the_request_and_default_to_none() {
        let json = serde_json::json!({
            "input": "song.wav", "model": "htdemucs", "stems": ["vocals"], "format": null,
            "out_dir": "out", "existing": "abort", "device": "cpu", "target_lufs": null,
            "overlap": null, "shifts": 0
        });
        let plain: SeparateArgs = serde_json::from_value(json.clone()).unwrap();
        let mut with_folder = json;
        with_folder["naming"] = "{title}/{stem}.{ext}".into();
        let folder: SeparateArgs = serde_json::from_value(with_folder).unwrap();

        assert_eq!(separate_request(plain).naming, None);
        assert_eq!(
            separate_request(folder).naming.as_deref(),
            Some("{title}/{stem}.{ext}")
        );
    }

    #[test]
    fn separate_all_puts_each_stem_where_the_naming_scheme_says() {
        for (naming, expected) in [
            (
                "{title}/{stem}.{ext}",
                ["song", "vocals.wav"].iter().collect::<PathBuf>(),
            ),
            ("{title}_{stem}.{ext}", PathBuf::from("song_vocals.wav")),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let args = separate_args(dir.path());
            let items = separate_all(
                SeparateAllArgs {
                    naming: Some(naming.to_owned()),
                    ..batch_args(vec![args.input], args.out_dir)
                },
                fake_runner(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap();

            let outputs = &items[0].result.as_ref().expect("done").outputs;
            assert!(
                outputs.contains(&dir.path().join(&expected)),
                "{naming}: {outputs:?}"
            );
            assert!(dir.path().join(expected).is_file(), "{naming}");
        }
    }

    #[test]
    fn separate_all_with_skip_silent_writes_only_the_audible_stem() {
        // Silent vocals; the instrumental is built from the drums, which carry the input.
        let runner: Runner = Arc::new(|request, cancel, progress| {
            let model = Registry::builtin().get(&request.model).unwrap().clone();
            vsplit_core::separate_file_recorded(
                request,
                &[(model, 1.0)],
                &mut |block, _, _| {
                    let silent = vec![vec![0.0; block.frames()]; block.channels().len()];
                    Ok(vec![
                        (
                            Stem::Vocals,
                            vsplit_core::AudioBuffer::new(block.sample_rate(), silent)?,
                        ),
                        (Stem::Drums, block.clone()),
                    ])
                },
                cancel,
                progress,
            )
        });
        for skip_silent in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let args = separate_args(dir.path());
            let spec = hound::WavSpec {
                channels: 2,
                sample_rate: 8000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::create(&args.input, spec).unwrap();
            for i in 0..8000 * 2 {
                writer.write_sample(((i % 40) * 400) as i16).unwrap();
            }
            writer.finalize().unwrap();
            let items = separate_all(
                SeparateAllArgs {
                    inputs: vec![args.input],
                    model: args.model,
                    stems: args.stems,
                    format: None,
                    out_dir: args.out_dir,
                    existing: Existing::Abort,
                    device: Device::Cpu,
                    target_lufs: None,
                    overlap: None,
                    shifts: 0,
                    skip_silent,
                    band_limits: Vec::new(),
                    ensemble: Vec::new(),
                    wiener_iterations: 0,
                    naming: None,
                },
                runner.clone(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap();

            let result = items[0].result.as_ref().unwrap();
            let audio: Vec<_> = result
                .outputs
                .iter()
                .filter(|p| p.extension().is_some_and(|e| e == "wav"))
                .collect();
            let noted = result.notes.iter().any(|n| n.contains("vocals"));
            assert_eq!(
                result.commercial_use,
                Some(false),
                "htdemucs is non-commercial"
            );
            if skip_silent {
                assert_eq!(audio.len(), 1, "{audio:?}");
                assert!(noted, "{:?}", result.notes);
            } else {
                assert_eq!(audio.len(), 2, "{audio:?}");
            }
        }
    }

    #[test]
    fn preview_args_carry_device_and_target_lufs_from_the_ui_values_into_the_request() {
        for (value, device) in [
            ("cpu", Device::Cpu),
            ("directml", Device::Directml),
            ("cuda", Device::Cuda),
        ] {
            let args: PreviewArgs = serde_json::from_value(serde_json::json!({
                "input": "song.wav", "model": "htdemucs", "out_dir": "out", "device": value,
                "target_lufs": -14.0, "overlap": 0.5, "wiener_iterations": 3
            }))
            .unwrap();

            let request = preview_request(args, PathBuf::from("out"), 0.0);
            assert_eq!(request.device, device);
            assert_eq!(request.target_lufs, Some(-14.0));
            assert_eq!(request.overlap, Some(0.5));
            assert_eq!(request.wiener_iterations, 3);
        }
    }

    #[test]
    fn separated_takes_the_cpu_fallback_out_of_the_notes() {
        let note = format!("cuda unavailable (not compiled in), {CPU_FALLBACK_NOTE}");

        let done = separated(Outcome {
            notes: vec![REUSED_NOTE.to_owned(), note.clone()],
            ..Outcome::default()
        });

        assert_eq!(done.fallback, Some(note));
        assert_eq!(done.notes, [REUSED_NOTE]);
        assert_eq!(separated(Outcome::default()).fallback, None);
    }

    #[test]
    fn separate_reuses_an_earlier_run_without_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        earlier_run(&args);
        let done = separate_again(SeparateArgs {
            existing: Existing::Reuse,
            ..args
        })
        .unwrap();
        assert!(done.reused);
        assert_eq!(
            done.commercial_use,
            Some(false),
            "htdemucs is non-commercial"
        );
        assert_eq!(done.outputs.len(), 3, "{:?}", done.outputs);
        let stems: Vec<_> = done.levels.iter().map(|l| l.stem.as_str()).collect();
        assert_eq!(stems, ["vocals", "instrumental"]);
        // write_wav writes silence.
        assert_eq!(done.levels[0].peak_dbfs, None);
    }

    #[test]
    fn separate_with_abort_reports_existing_stems() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        earlier_run(&args);
        let report = separate_again(args).unwrap_err();
        assert_eq!(report.code, "output_exists");
        assert!(!report.hint.is_empty());
    }

    #[test]
    fn separate_with_overwrite_does_not_stop_at_existing_stems() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        earlier_run(&args);
        let report = separate_again(SeparateArgs {
            existing: Existing::Overwrite,
            ..args
        })
        .unwrap_err();
        // Gets past the existing files and only stops at the missing model.
        assert_eq!(report.code, "import_required");
    }

    #[test]
    fn separate_reports_a_missing_output_folder() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(dir.path()).offline();
        let args = SeparateArgs {
            out_dir: dir.path().join("missing"),
            ..separate_args(dir.path())
        };
        let report = separate(
            args,
            &Registry::builtin(),
            &cache,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(report.code, "invalid_output_dir");
    }

    #[test]
    fn separate_reports_a_model_that_is_not_installed() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(dir.path().join("cache")).offline();
        let report = separate(
            separate_args(dir.path()),
            &Registry::builtin(),
            &cache,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(report.code, "import_required");
        assert!(!report.hint.is_empty());
    }

    fn preview_args(dir: &Path) -> PreviewArgs {
        let input = dir.join("song.wav");
        write_wav(&input, 3);
        PreviewArgs {
            input,
            model: ModelId::try_from("htdemucs".to_owned()).unwrap(),
            out_dir: dir.to_owned(),
            device: Device::Cpu,
            target_lufs: None,
            overlap: None,
            wiener_iterations: 0,
        }
    }

    fn preview_offline(args: PreviewArgs, cache: &Path) -> Result<Separated, ErrorReport> {
        preview(
            args,
            &Registry::builtin(),
            &ModelCache::new(cache).offline(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    }

    #[test]
    fn preview_reports_a_model_that_is_not_installed() {
        let dir = tempfile::tempdir().unwrap();
        let report =
            preview_offline(preview_args(dir.path()), &dir.path().join("cache")).unwrap_err();
        assert_eq!(report.code, "import_required");
        assert!(!report.hint.is_empty());
    }

    #[test]
    fn preview_reports_a_missing_output_folder() {
        let dir = tempfile::tempdir().unwrap();
        let args = PreviewArgs {
            out_dir: dir.path().join("missing"),
            ..preview_args(dir.path())
        };
        let report = preview_offline(args, &dir.path().join("cache")).unwrap_err();
        assert_eq!(report.code, "invalid_output_dir");
        assert!(!dir.path().join("missing").exists());
    }

    #[test]
    fn preview_writes_into_its_own_folder_and_replaces_earlier_previews() {
        let dir = tempfile::tempdir().unwrap();
        let excerpt = dir.path().join(PREVIEW_DIR).join("song_preview.wav");
        for _ in 0..2 {
            // Stops at the missing model, after the excerpt is written.
            let report =
                preview_offline(preview_args(dir.path()), &dir.path().join("cache")).unwrap_err();
            assert_eq!(report.code, "import_required");
            assert!(excerpt.is_file());
        }
    }

    #[test]
    #[ignore = "needs the htdemucs model in the local cache"]
    fn preview_separates_an_excerpt_with_an_installed_model() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(ModelCache::default_root().unwrap());
        let done = preview(
            preview_args(dir.path()),
            &Registry::builtin(),
            &cache,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(done.outputs.len() > 1, "{:?}", done.outputs);
        assert_eq!(done.excerpt.map(|e| (e.start_s, e.end_s)), Some((0.0, 3.0)));
        assert!(
            done.outputs
                .iter()
                .all(|p| p.starts_with(dir.path().join(PREVIEW_DIR)))
        );
    }

    #[test]
    fn jobs_cancel_only_running_inputs() {
        let jobs = Jobs::default();
        let song = Path::new("song.wav");
        assert!(!jobs.cancel(song));
        let token = jobs.start(song);
        assert!(jobs.cancel(song));
        assert!(token.is_cancelled());
        jobs.finish(song);
        assert!(!jobs.cancel(song));
    }

    #[test]
    fn jobs_pause_and_resume_only_running_inputs() {
        let jobs = Jobs::default();
        let song = Path::new("song.wav");
        assert_eq!(jobs.pause(song).unwrap_err().code, "unknown_job");
        assert_eq!(jobs.resume(song).unwrap_err().code, "unknown_job");
        let token = jobs.start(song);
        jobs.pause(song).unwrap();
        assert!(token.is_paused());
        jobs.resume(song).unwrap();
        assert!(!token.is_paused());
        jobs.finish(song);
        assert_eq!(jobs.pause(song).unwrap_err().code, "unknown_job");
    }

    #[test]
    fn paused_separation_waits_and_after_resuming_writes_the_same_stems() {
        let plain = tempfile::tempdir().unwrap();
        let runner = fake_runner();
        let expected = runner(
            &separate_request(separate_args(plain.path())),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        let jobs = Jobs::default();
        let token = jobs.start(&args.input);
        jobs.pause(&args.input).unwrap();
        let run = {
            let token = token.clone();
            std::thread::spawn(move || runner(&separate_request(args), &token, &mut |_| {}))
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!run.is_finished(), "a paused separation must wait");

        jobs.resume(&dir.path().join("song.wav")).unwrap();
        let outcome = run.join().unwrap().unwrap();

        let names = |o: &Outcome| -> Vec<_> {
            o.outputs
                .iter()
                .map(|p| p.file_name().unwrap().to_owned())
                .collect()
        };
        assert_eq!(names(&outcome), names(&expected));
        for (a, b) in outcome.outputs.iter().zip(&expected.outputs) {
            assert_eq!(std::fs::read(a).unwrap(), std::fs::read(b).unwrap());
        }
    }

    #[test]
    fn playable_keeps_only_audio_outputs() {
        let outputs = [
            PathBuf::from("out/song_vocals.wav"),
            PathBuf::from("out/song_bass.FLAC"),
            PathBuf::from("out/song.run_info.json"),
        ];
        let playable: Vec<_> = playable(&outputs).collect();
        assert_eq!(playable, [&outputs[0], &outputs[1]]);
    }

    #[test]
    fn progress_carries_the_phase_as_the_frontend_reads_it() {
        let progress = Progress {
            percent: 40,
            phase: Some(Phase::Separate {
                block: 2,
                blocks: Some(3),
            }),
            stage: None,
        };
        assert_eq!(
            serde_json::to_value(progress).unwrap(),
            serde_json::json!({ "percent": 40, "phase": { "phase": "separate", "block": 2, "blocks": 3 } })
        );
        let none = Progress {
            percent: 0,
            phase: None,
            stage: None,
        };
        assert_eq!(
            serde_json::to_value(none).unwrap(),
            serde_json::json!({ "percent": 0 })
        );
        let stage = Progress {
            percent: 50,
            phase: None,
            stage: Some(Stage {
                current: 2,
                total: 3,
            }),
        };
        assert_eq!(
            serde_json::to_value(stage).unwrap(),
            serde_json::json!({ "percent": 50, "stage": { "current": 2, "total": 3 } })
        );
    }

    /// Separates with a fake model that returns the input as every stem.
    fn fake_runner() -> Runner {
        Arc::new(|request, cancel, progress| {
            let model = Registry::builtin().get(&request.model).unwrap().clone();
            vsplit_core::separate_file_recorded(
                request,
                &[(model, 1.0)],
                &mut |block, _, _| Ok(vec![(Stem::Vocals, block.clone())]),
                cancel,
                progress,
            )
        })
    }

    #[test]
    fn separate_all_goes_on_after_an_unreadable_file() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        let second = dir.path().join("other.wav");
        write_wav(&second, 1);
        let broken = dir.path().join("broken.wav");
        std::fs::write(&broken, "not audio").unwrap();
        let mut updates = 0;
        let items = separate_all(
            SeparateAllArgs {
                inputs: vec![args.input.clone(), broken.clone(), second.clone()],
                model: args.model,
                stems: vec![Stem::Vocals],
                format: None,
                out_dir: args.out_dir,
                existing: Existing::Abort,
                device: Device::Cpu,
                target_lufs: None,
                overlap: None,
                shifts: 0,
                skip_silent: false,
                band_limits: Vec::new(),
                ensemble: Vec::new(),
                wiener_iterations: 0,
                naming: None,
            },
            fake_runner(),
            &CancellationToken::new(),
            &mut |_| updates += 1,
        )
        .unwrap();
        let state = |input: &Path| items.iter().find(|i| i.input == input).unwrap();
        assert_eq!(state(&broken).state, EntryState::Failed);
        assert_eq!(
            state(&broken).error.as_ref().unwrap().code,
            "unsupported_format"
        );
        for input in [&args.input, &second] {
            let item = state(input);
            assert_eq!(item.state, EntryState::Done, "{item:?}");
            assert_eq!(item.percent, 100);
            assert!(!item.result.as_ref().unwrap().outputs.is_empty());
        }
        assert!(updates > 0);
    }

    #[test]
    fn separate_all_brings_each_stem_to_the_target_loudness() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("tone.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&input, spec).unwrap();
        for i in 0..8000 * 3 {
            let sample =
                (f32::sin(i as f32 * 440.0 * std::f32::consts::TAU / 8000.0) * 3000.0) as i16;
            writer.write_sample(sample).unwrap();
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();

        let items = separate_all(
            SeparateAllArgs {
                inputs: vec![input],
                model: ModelId::try_from("htdemucs".to_owned()).unwrap(),
                stems: vec![Stem::Vocals],
                format: None,
                out_dir: dir.path().to_owned(),
                existing: Existing::Abort,
                device: Device::Cpu,
                target_lufs: Some(-16.0),
                overlap: None,
                shifts: 0,
                skip_silent: false,
                band_limits: Vec::new(),
                ensemble: Vec::new(),
                wiener_iterations: 0,
                naming: None,
            },
            fake_runner(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();

        let result = items[0].result.as_ref().unwrap();
        let stem = result
            .outputs
            .iter()
            .find(|o| o.ends_with("vocals.wav"))
            .unwrap_or_else(|| panic!("{result:?}"));
        let lufs = vsplit_core::measure_levels(stem)
            .unwrap()
            .loudness_lufs
            .unwrap();
        assert!((lufs + 16.0).abs() <= 0.5, "{lufs} LUFS");
        assert!(
            result.notes.iter().any(|n| n.contains("target_lufs")),
            "{:?}",
            result.notes
        );
    }

    #[test]
    fn separate_all_cancel_keeps_done_and_stops_running_and_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        let [second, third] = ["b.wav", "c.wav"].map(|n| dir.path().join(n));
        write_wav(&second, 1);
        write_wav(&third, 1);
        let inputs = vec![args.input.clone(), second.clone(), third.clone()];
        let all_args = || SeparateAllArgs {
            inputs: inputs.clone(),
            model: args.model.clone(),
            stems: vec![Stem::Vocals],
            format: None,
            out_dir: args.out_dir.clone(),
            existing: Existing::Abort,
            device: Device::Cpu,
            target_lufs: None,
            overlap: None,
            shifts: 0,
            skip_silent: false,
            band_limits: Vec::new(),
            ensemble: Vec::new(),
            wiener_iterations: 0,
            naming: None,
        };
        let fake = fake_runner();
        let waiting = second.clone();
        // The second file runs until it is cancelled.
        let runner: Runner = Arc::new(move |request, cancel, progress| {
            if request.input != waiting {
                return fake(request, cancel, progress);
            }
            while !cancel.is_cancelled() {
                thread::sleep(Duration::from_millis(5));
            }
            Err(Error::Cancelled)
        });
        let stop = CancellationToken::new();
        let items = separate_all(all_args(), runner, &stop, &mut |items| {
            if items
                .iter()
                .any(|i| i.input == second && i.state == EntryState::Running)
            {
                stop.cancel();
            }
        })
        .unwrap();
        let state = |input: &Path| items.iter().find(|i| i.input == input).unwrap().state;
        assert_eq!(state(&args.input), EntryState::Done);
        assert_eq!(state(&second), EntryState::Cancelled);
        assert_eq!(state(&third), EntryState::Cancelled);

        let again = separate_all(
            all_args(),
            fake_runner(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(
            again.iter().all(|i| i.state == EntryState::Done),
            "{again:?}"
        );
    }

    fn batch_args(inputs: Vec<PathBuf>, out_dir: PathBuf) -> SeparateAllArgs {
        SeparateAllArgs {
            inputs,
            model: ModelId::try_from("htdemucs".to_owned()).unwrap(),
            stems: vec![Stem::Vocals],
            format: None,
            out_dir,
            existing: Existing::Abort,
            device: Device::Cpu,
            target_lufs: None,
            overlap: None,
            shifts: 0,
            skip_silent: false,
            band_limits: Vec::new(),
            ensemble: Vec::new(),
            wiener_iterations: 0,
            naming: None,
        }
    }

    #[test]
    fn retry_failed_runs_only_the_failed_file_again() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        let second = dir.path().join("b.wav");
        write_wav(&second, 1);
        let inputs = vec![args.input.clone(), second.clone()];
        let runs = Arc::new(Mutex::new(Vec::new()));
        let record = runs.clone();
        let fake = fake_runner();
        let flaky = second.clone();
        // The second file fails on its first try only.
        let runner: Runner = Arc::new(move |request, cancel, progress| {
            let mut runs = record.lock().unwrap();
            runs.push(request.input.clone());
            let first_try = runs.iter().filter(|i| **i == flaky).count() == 1;
            drop(runs);
            if request.input == flaky && first_try {
                return Err(Error::Open {
                    path: flaky.clone(),
                    reason: "locked".to_owned(),
                });
            }
            fake(request, cancel, progress)
        });
        let none = CancellationToken::new();
        let first = separate_all(
            batch_args(inputs.clone(), args.out_dir.clone()),
            runner.clone(),
            &none,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            first.iter().find(|i| i.input == second).unwrap().state,
            EntryState::Failed
        );

        let retried =
            retry_failed(batch_args(inputs, args.out_dir), runner, &none, &mut |_| {}).unwrap();

        assert_eq!(retried.len(), 1);
        assert_eq!(retried[0].input, second);
        assert_eq!(retried[0].state, EntryState::Done);
        assert_eq!(*runs.lock().unwrap(), [args.input, second.clone(), second]);
    }

    #[test]
    fn retry_failed_without_a_batch_or_a_failed_file_runs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        let inputs = vec![args.input.clone()];
        let none = CancellationToken::new();
        let args = || batch_args(inputs.clone(), dir.path().to_owned());

        assert!(
            retry_failed(args(), fake_runner(), &none, &mut |_| {})
                .unwrap()
                .is_empty()
        );
        assert!(!dir.path().join(BATCH_FILE).exists());

        separate_all(args(), fake_runner(), &none, &mut |_| {}).unwrap();
        let panics: Runner = Arc::new(|_, _, _| panic!("a done file must not run again"));
        assert!(
            retry_failed(args(), panics, &none, &mut |_| {})
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn separate_all_keeps_only_requested_files_and_outputs_inside_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        let outside = dir.path().parent().unwrap().join("secret.wav");
        let inside = dir.path().join("song/vocals.wav");
        let escaping = dir.path().join("..").join("x.wav");
        let saved = serde_json::json!({ "entries": [
            { "input": args.input, "state": "done", "outputs": [outside, escaping, inside] },
            { "input": dir.path().join("foreign.wav"), "state": "done", "outputs": [] },
        ]});
        std::fs::write(dir.path().join(vsplit_core::BATCH_FILE), saved.to_string()).unwrap();
        let items = separate_all(
            SeparateAllArgs {
                inputs: vec![args.input.clone()],
                model: args.model,
                stems: args.stems,
                format: None,
                out_dir: args.out_dir,
                existing: Existing::Abort,
                device: Device::Cpu,
                target_lufs: None,
                overlap: None,
                shifts: 0,
                skip_silent: false,
                band_limits: Vec::new(),
                ensemble: Vec::new(),
                wiener_iterations: 0,
                naming: None,
            },
            fake_runner(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].result.as_ref().unwrap().outputs,
            [dir.path().join("song/vocals.wav")]
        );
    }

    #[test]
    fn separate_all_reports_a_missing_output_folder() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        let report = separate_all(
            SeparateAllArgs {
                inputs: vec![args.input],
                model: args.model,
                stems: args.stems,
                format: None,
                out_dir: dir.path().join("missing"),
                existing: Existing::Abort,
                device: Device::Cpu,
                target_lufs: None,
                overlap: None,
                shifts: 0,
                skip_silent: false,
                band_limits: Vec::new(),
                ensemble: Vec::new(),
                wiener_iterations: 0,
                naming: None,
            },
            fake_runner(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(report.code, "invalid_output_dir");
    }

    #[test]
    #[ignore = "needs the installed htdemucs model"]
    fn separate_all_writes_stems_of_every_file_with_htdemucs() {
        let dir = tempfile::tempdir().unwrap();
        let args = separate_args(dir.path());
        let second = dir.path().join("other.wav");
        write_wav(&second, 1);
        let cache = ModelCache::new(ModelCache::default_root().unwrap()).offline();
        let registry = Registry::builtin();
        let runner: Runner = Arc::new(move |request, cancel, progress| {
            separate_file(request, &registry, &cache, cancel, progress)
        });
        let items = separate_all(
            SeparateAllArgs {
                inputs: vec![args.input, second],
                model: args.model,
                stems: args.stems,
                format: None,
                out_dir: args.out_dir,
                existing: Existing::Abort,
                device: Device::Cpu,
                target_lufs: None,
                overlap: None,
                shifts: 0,
                skip_silent: false,
                band_limits: Vec::new(),
                ensemble: Vec::new(),
                wiener_iterations: 0,
                naming: None,
            },
            runner,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(
            items.iter().all(|i| i.state == EntryState::Done),
            "{items:?}"
        );
    }

    #[test]
    #[ignore = "needs the installed htdemucs model"]
    fn separate_reports_a_cancelled_job() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(ModelCache::default_root().unwrap()).offline();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let report = separate(
            separate_args(dir.path()),
            &Registry::builtin(),
            &cache,
            &cancel,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(report.code, "cancelled");
    }

    #[test]
    #[ignore = "needs the installed htdemucs model"]
    fn separate_writes_vocals_and_instrumental_with_htdemucs() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ModelCache::new(ModelCache::default_root().unwrap()).offline();
        let mut last = 0.0;
        let done = separate(
            separate_args(dir.path()),
            &Registry::builtin(),
            &cache,
            &CancellationToken::new(),
            &mut |p| last = p,
        )
        .unwrap();
        let stems: Vec<_> = done
            .outputs
            .iter()
            .filter(|p| p.extension().is_some_and(|e| e == "wav"))
            .collect();
        assert_eq!(stems.len(), 2, "{:?}", done.outputs);
        assert!(last > 0.99);
    }

    fn write_loud_wav(path: &Path) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..8000 {
            writer
                .write_sample(if i % 2 == 0 { i16::MIN } else { 0 })
                .unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn stem_waveform_has_fixed_points_in_unit_range() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_loud_wav(&path);
        let wave = stem_waveform(&path, true).unwrap();
        assert_eq!(wave.peaks.len(), WAVEFORM_POINTS);
        assert!(wave.peaks.iter().all(|p| (0.0..=1.0).contains(p)));
        assert!(wave.peaks.contains(&1.0));
        assert!((wave.duration_s - 1.0).abs() < 1e-6);
    }

    #[test]
    fn stem_waveform_rejects_files_the_run_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_loud_wav(&path);
        assert_eq!(
            stem_waveform(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
    }

    #[test]
    fn stem_waveform_reports_unreadable_files() {
        let dir = tempfile::tempdir().unwrap();
        let err = stem_waveform(&dir.path().join("gone.wav"), true).unwrap_err();
        assert_ne!(err.code, "path_not_allowed");
    }

    #[test]
    fn stem_phase_finds_an_out_of_phase_stem() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..8000 {
            let sample = (f32::sin(i as f32 * 0.3) * 3000.0) as i16;
            writer.write_sample(sample).unwrap();
            writer.write_sample(-sample).unwrap();
        }
        writer.finalize().unwrap();

        let report = stem_phase(&path, true).unwrap();
        assert_eq!(report.correlation, Some(-1.0));
        assert!(!report.notes.is_empty());
    }

    #[test]
    fn stem_phase_rejects_files_the_run_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_loud_wav(&path);
        assert_eq!(
            stem_phase(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
    }

    #[test]
    fn stem_clicks_finds_a_jump_in_a_sine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..24_000 {
            let jump = if i == 12_000 { 20_000.0 } else { 0.0 };
            let sample = f32::sin(i as f32 * 0.05) * 3000.0 + jump;
            writer.write_sample(sample as i16).unwrap();
        }
        writer.finalize().unwrap();

        let report = stem_clicks(&path, true).unwrap();
        assert_eq!(report.count, 1);
        assert!((report.clicks[0].time_s - 1.5).abs() < 0.01);
    }

    #[test]
    fn stem_clicks_rejects_files_the_run_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_loud_wav(&path);
        assert_eq!(
            stem_clicks(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
    }

    /// 0.5 s silence, 1 s tone, 0.5 s silence at 8 kHz mono.
    fn write_padded_tone(path: &Path) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..16_000 {
            let tone = (4000..12_000).contains(&i);
            let sample = if tone {
                f32::sin(i as f32 * 0.05) * 10_000.0
            } else {
                0.0
            };
            writer.write_sample(sample as i16).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn stem_trim_writes_a_shorter_copy_next_to_the_stem() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_padded_tone(&path);
        let trimmed = stem_trim(&path, true).unwrap();
        assert_eq!(trimmed.path, dir.path().join("vocals_trimmed.wav"));
        assert!((trimmed.removed_start_s - 0.49).abs() < 0.01);
        assert!((trimmed.removed_end_s - 0.49).abs() < 0.01);
        assert!(audio_duration(&trimmed.path).unwrap() < audio_duration(&path).unwrap());
    }

    #[test]
    fn stem_trim_never_replaces_an_existing_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_padded_tone(&path);
        let existing = dir.path().join("vocals_trimmed.wav");
        std::fs::write(&existing, b"keep").unwrap();
        assert!(stem_trim(&path, true).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    }

    #[test]
    fn stem_trim_refuses_foreign_files_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_padded_tone(&path);
        assert_eq!(
            stem_trim(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
        assert!(!dir.path().join("other_trimmed.wav").exists());
    }

    /// 1 s at constant full-scale level, 8 kHz mono: starts and ends mid-sound.
    fn write_loud_edges(path: &Path) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for _ in 0..8000 {
            writer.write_sample(i16::MAX).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn stem_fade_writes_a_copy_that_starts_and_ends_at_zero() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_loud_edges(&path);
        let faded = stem_fade(&path, true).unwrap();
        assert_eq!(faded.path, dir.path().join("vocals_faded.wav"));
        let samples: Vec<i16> = hound::WavReader::open(&faded.path)
            .unwrap()
            .into_samples()
            .map(Result::unwrap)
            .collect();
        assert_eq!(samples.len(), 8000);
        assert_eq!((samples[0], samples[7999]), (0, 0));
        assert_eq!(samples[4000], i16::MAX);
    }

    #[test]
    fn stem_fade_never_replaces_an_existing_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_loud_edges(&path);
        let existing = dir.path().join("vocals_faded.wav");
        std::fs::write(&existing, b"keep").unwrap();
        assert!(stem_fade(&path, true).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    }

    #[test]
    fn stem_fade_refuses_foreign_files_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_loud_edges(&path);
        assert_eq!(
            stem_fade(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
        assert!(!dir.path().join("other_faded.wav").exists());
    }

    fn read_i16(path: &Path) -> Vec<i16> {
        hound::WavReader::open(path)
            .unwrap()
            .into_samples()
            .map(Result::unwrap)
            .collect()
    }

    /// Stereo, 8 kHz, known samples of both signs on both channels.
    fn write_known_stereo(path: &Path) -> Vec<i16> {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let samples: Vec<i16> = (0..800).map(|i| (i % 50 - 25) * 100).collect();
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        samples
            .iter()
            .for_each(|&s| writer.write_sample(s).unwrap());
        writer.finalize().unwrap();
        samples
    }

    #[test]
    fn stem_invert_negates_every_sample_of_every_channel() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let original = write_known_stereo(&path);
        let inverted = stem_invert(&path, true).unwrap();
        assert_eq!(inverted.path, dir.path().join("vocals_inverted.wav"));
        let negated: Vec<i16> = original.iter().map(|s| -s).collect();
        assert_eq!(read_i16(&inverted.path), negated);
        assert_eq!(read_i16(&path), original);
    }

    #[test]
    fn stem_invert_never_replaces_an_existing_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_known_stereo(&path);
        let existing = dir.path().join("vocals_inverted.wav");
        std::fs::write(&existing, b"keep").unwrap();
        assert!(stem_invert(&path, true).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    }

    #[test]
    fn stem_invert_refuses_foreign_files_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_known_stereo(&path);
        assert_eq!(
            stem_invert(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
        assert!(!dir.path().join("other_inverted.wav").exists());
    }

    #[test]
    fn stem_mono_writes_one_channel_with_the_mean_of_left_and_right() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let original = write_known_stereo(&path);
        let mono = stem_mono(&path, true).unwrap();
        assert_eq!(mono.path, dir.path().join("vocals_mono.wav"));
        assert_eq!(
            hound::WavReader::open(&mono.path).unwrap().spec().channels,
            1
        );
        let mean: Vec<i16> = original
            .chunks(2)
            .map(|lr| ((i32::from(lr[0]) + i32::from(lr[1])) / 2) as i16)
            .collect();
        assert_eq!(read_i16(&mono.path), mean);
        assert_eq!(read_i16(&path), original);
    }

    #[test]
    fn stem_mono_never_replaces_an_existing_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_known_stereo(&path);
        let existing = dir.path().join("vocals_mono.wav");
        std::fs::write(&existing, b"keep").unwrap();
        assert!(stem_mono(&path, true).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    }

    #[test]
    fn stem_mono_refuses_foreign_files_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_known_stereo(&path);
        assert_eq!(
            stem_mono(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
        assert!(!dir.path().join("other_mono.wav").exists());
    }

    #[test]
    fn stem_channels_swap_exchanges_left_and_right() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let original = write_known_stereo(&path);
        let swapped = stem_channels(&path, ChannelMode::Swap, true).unwrap();
        assert_eq!(swapped.path, dir.path().join("vocals_swap.wav"));
        let expected: Vec<i16> = original.chunks(2).flat_map(|lr| [lr[1], lr[0]]).collect();
        assert_eq!(read_i16(&swapped.path), expected);
        assert_eq!(read_i16(&path), original);
    }

    #[test]
    fn stem_channels_left_to_both_puts_left_on_both_sides() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let original = write_known_stereo(&path);
        let left = stem_channels(&path, ChannelMode::LeftToBoth, true).unwrap();
        assert_eq!(left.path, dir.path().join("vocals_left_to_both.wav"));
        let expected: Vec<i16> = original.chunks(2).flat_map(|lr| [lr[0], lr[0]]).collect();
        assert_eq!(read_i16(&left.path), expected);
    }

    #[test]
    fn stem_channels_never_replaces_an_existing_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_known_stereo(&path);
        let existing = dir.path().join("vocals_right_to_both.wav");
        std::fs::write(&existing, b"keep").unwrap();
        assert!(stem_channels(&path, ChannelMode::RightToBoth, true).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    }

    #[test]
    fn stem_channels_refuses_foreign_files_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_known_stereo(&path);
        assert_eq!(
            stem_channels(&path, ChannelMode::Swap, false)
                .unwrap_err()
                .code,
            "path_not_allowed"
        );
        assert!(!dir.path().join("other_swap.wav").exists());
    }

    #[test]
    fn stem_channels_of_a_mono_stem_names_the_stereo_requirement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bass.wav");
        write_sine_with_offset(&path);
        let error = stem_channels(&path, ChannelMode::Swap, true).unwrap_err();
        assert_eq!(error.code, "invalid_parameter");
        assert!(error.message.contains("stereo"), "{}", error.message);
        assert!(!dir.path().join("bass_swap.wav").exists());
    }

    /// Mono, 8 kHz, ten whole periods of a 100 Hz sine riding on a constant offset of 2000.
    fn write_sine_with_offset(path: &Path) -> Vec<i16> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let samples: Vec<i16> = (0..800)
            .map(|i| (2000.0 + 8000.0 * (std::f64::consts::TAU * f64::from(i) / 80.0).sin()) as i16)
            .collect();
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        samples
            .iter()
            .for_each(|&s| writer.write_sample(s).unwrap());
        writer.finalize().unwrap();
        samples
    }

    #[test]
    fn stem_dc_removes_the_offset_and_keeps_the_sine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let original = write_sine_with_offset(&path);
        let cleaned = stem_dc(&path, true).unwrap();
        assert_eq!(cleaned.path, dir.path().join("vocals_dc.wav"));
        let copy = read_i16(&cleaned.path);
        let mean = copy.iter().map(|&s| f64::from(s)).sum::<f64>() / copy.len() as f64;
        assert!(mean.abs() < 1.0, "mean {mean}");
        let mean_in = original.iter().map(|&s| f64::from(s)).sum::<f64>() / original.len() as f64;
        original.iter().zip(&copy).for_each(|(&o, &c)| {
            assert!((f64::from(o) - mean_in - f64::from(c)).abs() <= 1.0);
        });
        assert_eq!(read_i16(&path), original);
    }

    #[test]
    fn stem_dc_never_replaces_an_existing_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_sine_with_offset(&path);
        let existing = dir.path().join("vocals_dc.wav");
        std::fs::write(&existing, b"keep").unwrap();
        assert!(stem_dc(&path, true).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    }

    #[test]
    fn stem_dc_refuses_foreign_files_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_sine_with_offset(&path);
        assert_eq!(stem_dc(&path, false).unwrap_err().code, "path_not_allowed");
        assert!(!dir.path().join("other_dc.wav").exists());
    }

    /// Mono 16-bit, 8 kHz, 1 s of a 100 Hz sine peaking at -20 dBFS.
    fn write_quiet_sine(path: &Path) -> Vec<i16> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let samples: Vec<i16> = (0..8000)
            .map(|i| (3277.0 * (std::f64::consts::TAU * f64::from(i) / 80.0).sin()) as i16)
            .collect();
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        samples
            .iter()
            .for_each(|&s| writer.write_sample(s).unwrap());
        writer.finalize().unwrap();
        samples
    }

    #[test]
    fn stem_normalize_brings_the_peak_to_the_target_in_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let original = write_quiet_sine(&path);
        let normalized = stem_normalize(&path, Some(-1.0), None, true).unwrap();
        assert_eq!(normalized.path, dir.path().join("vocals_norm.wav"));
        let peak = read_i16(&normalized.path)
            .iter()
            .map(|&s| f64::from(s).abs())
            .fold(0.0, f64::max);
        let peak_dbfs = 20.0 * (peak / 32768.0).log10();
        assert!((peak_dbfs + 1.0).abs() <= 0.1, "peak {peak_dbfs}");
        assert!(
            (normalized.gain_db - 19.0).abs() <= 0.1,
            "gain {}",
            normalized.gain_db
        );
        assert_eq!(read_i16(&path), original);
    }

    #[test]
    fn stem_normalize_never_replaces_an_existing_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_quiet_sine(&path);
        let existing = dir.path().join("vocals_norm.wav");
        std::fs::write(&existing, b"keep").unwrap();
        assert!(stem_normalize(&path, None, Some(-14.0), true).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    }

    #[test]
    fn stem_normalize_rejects_invalid_targets_and_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_quiet_sine(&path);
        let code =
            |peak, lufs, written| stem_normalize(&path, peak, lufs, written).unwrap_err().code;
        assert_eq!(code(Some(3.0), None, true), "invalid_parameter");
        assert_eq!(code(None, None, true), "invalid_parameter");
        assert_eq!(code(Some(-1.0), Some(-14.0), true), "invalid_parameter");
        assert_eq!(code(Some(-1.0), None, false), "path_not_allowed");
        assert!(!dir.path().join("vocals_norm.wav").exists());
    }

    /// Mono, 8 kHz, 3 s of a quiet 100 Hz sine followed by 3 s of a loud one.
    fn write_quiet_then_loud(path: &Path) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..48_000 {
            let amplitude = if i < 24_000 { 100.0 } else { 16_000.0 };
            let x = amplitude * (std::f64::consts::TAU * f64::from(i) / 80.0).sin();
            writer.write_sample(x as i16).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn stem_loudness_rises_from_the_quiet_to_the_loud_half() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_quiet_then_loud(&path);
        let timeline = stem_loudness(&path, true).unwrap();
        let times: Vec<f64> = timeline.points.iter().map(|p| p.time_s).collect();
        assert_eq!(times, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let quiet = timeline.points[2].short_term_lufs.unwrap();
        let loud = timeline.points[5].short_term_lufs.unwrap();
        assert!(loud - quiet > 30.0, "quiet {quiet}, loud {loud}");
    }

    #[test]
    fn stem_loudness_refuses_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_quiet_then_loud(&path);
        assert_eq!(
            stem_loudness(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
    }

    #[test]
    fn stem_bands_puts_a_100_hz_sine_into_the_125_hz_octave() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bass.wav");
        write_sine(&path, &|i| (std::f32::consts::TAU * i as f32 / 80.0).sin());
        let bands = stem_bands(&path, true).unwrap().bands;
        let strongest = bands
            .iter()
            .max_by(|a, b| a.energy_db.partial_cmp(&b.energy_db).unwrap())
            .unwrap();
        assert!(
            strongest.low_hz < 125.0 && 125.0 < strongest.high_hz,
            "{strongest:?}"
        );
    }

    #[test]
    fn stem_bands_of_a_silent_file_have_no_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_wav(&path, 1);
        let bands = stem_bands(&path, true).unwrap().bands;
        assert!(!bands.is_empty());
        assert!(bands.iter().all(|b| b.energy_db.is_none()));
    }

    #[test]
    fn stem_bands_refuses_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_wav(&path, 1);
        assert_eq!(
            stem_bands(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
    }

    #[test]
    fn stem_regions_writes_one_file_per_tone_into_a_sub_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        // 1 s tone, 1 s silence, 1 s tone.
        for i in 0..24_000 {
            let tone = !(8000..16_000).contains(&i);
            let sample = if tone {
                f32::sin(i as f32 * 0.05) * 10_000.0
            } else {
                0.0
            };
            writer.write_sample(sample as i16).unwrap();
        }
        writer.finalize().unwrap();

        let done = stem_regions(&path, true).unwrap();
        assert_eq!(done.out_dir, dir.path().join("vocals_regions"));
        assert_eq!(done.files.len(), 2);
        assert!(
            done.files
                .iter()
                .all(|f| f.path.starts_with(&done.out_dir) && f.path.exists())
        );
    }

    #[test]
    fn stem_regions_rejects_files_the_run_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_loud_wav(&path);
        assert_eq!(
            stem_regions(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
        assert!(!dir.path().join("other_regions").exists());
    }

    #[test]
    fn stem_reference_scores_a_file_against_itself_high() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_loud_wav(&path);
        let scores = stem_reference(&path, &path, true).unwrap();
        assert!(scores.sdr_db > 60.0 && scores.si_sdr_db > 60.0);
    }

    #[test]
    fn stem_reference_rejects_files_the_run_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_loud_wav(&path);
        assert_eq!(
            stem_reference(&path, &path, false).unwrap_err().code,
            "path_not_allowed"
        );
    }

    fn write_sine(path: &Path, bleed: &dyn Fn(usize) -> f32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..96_000 {
            writer.write_sample((bleed(i) * 3000.0) as i16).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn stem_activity_finds_the_tone_between_two_seconds_of_silence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..24_000 {
            let tone = (8_000..16_000).contains(&i);
            let sample = if tone { f32::sin(i as f32 * 0.05) } else { 0.0 };
            writer.write_sample((sample * 3000.0) as i16).unwrap();
        }
        writer.finalize().unwrap();
        let regions = stem_activity(&path, true).unwrap();
        assert_eq!(regions.len(), 1, "{regions:?}");
        assert!((regions[0].start_s - 1.0).abs() < 0.1, "{regions:?}");
        assert!((regions[0].end_s - 2.0).abs() < 0.1, "{regions:?}");
    }

    #[test]
    fn stem_activity_of_a_silent_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocals.wav");
        write_wav(&path, 1);
        assert!(stem_activity(&path, true).unwrap().is_empty());
    }

    #[test]
    fn stem_activity_refuses_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.wav");
        write_wav(&path, 1);
        assert_eq!(
            stem_activity(&path, false).unwrap_err().code,
            "path_not_allowed"
        );
    }

    #[test]
    fn stem_bleed_finds_the_section_where_one_stem_leaks_into_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let (vocals, drums) = (dir.path().join("vocals.wav"), dir.path().join("drums.wav"));
        let voice = |i: usize| f32::sin(i as f32 * 0.05);
        write_sine(&vocals, &voice);
        write_sine(&drums, &|i| {
            let leak = if (48_000..72_000).contains(&i) {
                0.5 * voice(i)
            } else {
                0.0
            };
            f32::sin(i as f32 * 0.031) * 0.5 + leak
        });

        let report = stem_bleed(&vocals, &drums, &|_| true).unwrap();
        assert_eq!(report.windows[0].start_s, 6.0);
        assert!(report.windows[0].correlation > 0.5);
    }

    #[test]
    fn stem_bleed_rejects_a_file_the_run_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let (vocals, other) = (dir.path().join("vocals.wav"), dir.path().join("other.wav"));
        write_loud_wav(&vocals);
        write_loud_wav(&other);
        let error = stem_bleed(&vocals, &other, &|p| p == vocals).unwrap_err();
        assert_eq!(error.code, "path_not_allowed");
    }

    fn stems(dir: &Path) -> Vec<PathBuf> {
        let files = vec![dir.join("song_vocals.wav"), dir.join("song_drums.wav")];
        for file in &files {
            write_wav(file, 1);
        }
        files
    }

    fn export_args(files: Vec<PathBuf>, out_dir: Option<PathBuf>) -> ExportArgs {
        ExportArgs {
            files,
            format: OutputFormat::Flac,
            sample_rate: Some(16_000),
            out_dir,
        }
    }

    #[test]
    fn export_outputs_converts_every_file_into_a_sub_folder_next_to_the_stems() {
        let dir = tempfile::tempdir().unwrap();
        let done = export_outputs(export_args(stems(dir.path()), None), &|_| true).unwrap();
        let out_dir = dir.path().join("export-flac-16000");
        assert_eq!(done.out_dir, out_dir);
        assert_eq!(
            done.outputs,
            [
                out_dir.join("song_vocals.flac"),
                out_dir.join("song_drums.flac")
            ]
        );
        let audio = vsplit_core::decode(&done.outputs[0]).unwrap();
        assert_eq!(audio.sample_rate().get(), 16_000);
    }

    #[test]
    fn export_outputs_keeps_the_rate_unless_one_is_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let mut args = export_args(stems(dir.path()), None);
        args.format = OutputFormat::Wav24;
        args.sample_rate = None;
        let done = export_outputs(args, &|_| true).unwrap();
        assert_eq!(done.out_dir, dir.path().join("export-wav24"));
        let spec = hound::WavReader::open(&done.outputs[1]).unwrap().spec();
        assert_eq!((spec.sample_rate, spec.bits_per_sample), (8000, 24));
    }

    #[test]
    fn export_outputs_refuses_files_this_app_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let files = stems(dir.path());
        let foreign = files[1].clone();
        let err = export_outputs(export_args(files, None), &|p| p != foreign).unwrap_err();
        assert_eq!(err.code, "path_not_allowed");
        assert!(!dir.path().join("export-flac-16000").exists());
    }

    #[test]
    fn export_outputs_never_overwrites_and_writes_nothing_then() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        fs::create_dir(&out).unwrap();
        fs::write(out.join("song_drums.flac"), b"keep").unwrap();
        let err = export_outputs(export_args(stems(dir.path()), Some(out.clone())), &|_| true)
            .unwrap_err();
        assert_eq!(err.code, "output_exists");
        assert!(!err.hint.is_empty());
        assert!(!out.join("song_vocals.flac").exists());
        assert_eq!(fs::read(out.join("song_drums.flac")).unwrap(), b"keep");
    }

    #[test]
    fn export_outputs_needs_at_least_one_file() {
        let err = export_outputs(export_args(Vec::new(), None), &|_| true).unwrap_err();
        assert_eq!(err.code, "invalid_parameter");
    }

    fn write_level(path: &Path, value: i16) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for _ in 0..800 {
            writer.write_sample(value).unwrap();
        }
        writer.finalize().unwrap();
    }

    fn mix_args(dir: &Path, value: i16, gain_db: f64) -> MixArgs {
        let inputs = ["song_vocals.wav", "song_drums.wav"].map(|name| {
            let path = dir.join(name);
            write_level(&path, value);
            MixInput { path, gain_db }
        });
        MixArgs {
            inputs: inputs.to_vec(),
            format: OutputFormat::Wav16,
            name: "song_mix".to_owned(),
            out_dir: None,
        }
    }

    #[test]
    fn mix_outputs_adds_the_stems_with_their_gain_next_to_the_first_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut args = mix_args(dir.path(), 8192, 0.0);
        args.inputs[1].gain_db = -6.020_6;
        let done = mix_outputs(args, &|_| true).unwrap();
        assert_eq!(done.out_dir, dir.path());
        assert_eq!(done.outcome.path, dir.path().join("song_mix.wav"));
        let samples: Vec<i16> = hound::WavReader::open(&done.outcome.path)
            .unwrap()
            .samples()
            .map(Result::unwrap)
            .collect();
        assert_eq!(samples.len(), 800);
        assert!((samples[0] - 12288).abs() <= 2, "{}", samples[0]);
        assert_eq!(done.outcome.level.clipped_samples, 0);
    }

    #[test]
    fn mix_outputs_reports_clipping_from_the_core_level() {
        let dir = tempfile::tempdir().unwrap();
        let done = mix_outputs(mix_args(dir.path(), 24_000, 0.0), &|_| true).unwrap();
        assert!(done.outcome.level.clipped_samples > 0);
        assert!(done.outcome.level.peak_dbfs.unwrap() > 0.0);
    }

    #[test]
    fn mix_outputs_refuses_files_this_app_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let args = mix_args(dir.path(), 8192, 0.0);
        let foreign = args.inputs[1].path.clone();
        let err = mix_outputs(args, &|p| p != foreign).unwrap_err();
        assert_eq!(err.code, "path_not_allowed");
        assert!(!dir.path().join("song_mix.wav").exists());
    }

    #[test]
    fn mix_outputs_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("song_mix.wav");
        fs::write(&target, b"keep").unwrap();
        let err = mix_outputs(mix_args(dir.path(), 8192, 0.0), &|_| true).unwrap_err();
        assert_eq!(err.code, "output_exists");
        assert!(!err.hint.is_empty());
        assert_eq!(fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    fn mix_outputs_takes_a_plain_file_name_only() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["", "../song_mix", "sub/song_mix", "..", "song:mix"] {
            let mut args = mix_args(dir.path(), 8192, 0.0);
            args.name = name.to_owned();
            let err = mix_outputs(args, &|_| true).unwrap_err();
            assert_eq!(err.code, "invalid_parameter", "{name}");
        }
    }

    #[test]
    fn mix_outputs_writes_into_a_chosen_folder() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("mixes");
        let mut args = mix_args(dir.path(), 8192, 0.0);
        args.format = OutputFormat::Flac;
        args.out_dir = Some(out.clone());
        let done = mix_outputs(args, &|_| true).unwrap();
        assert_eq!(done.outcome.path, out.join("song_mix.flac"));
    }

    /// A source of level 8192 and two stems of 4096 each that add up to it.
    fn null_args(dir: &Path) -> NullTestArgs {
        let original = dir.join("song.wav");
        write_level(&original, 8192);
        let stems = ["song_vocals.wav", "song_instrumental.wav"].map(|name| {
            let path = dir.join(name);
            write_level(&path, 4096);
            path
        });
        NullTestArgs {
            original,
            stems: stems.to_vec(),
        }
    }

    #[test]
    fn null_test_outputs_finds_stems_that_add_up_to_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let report = null_test_outputs(null_args(dir.path()), &|_| true, &|_| true).unwrap();
        assert!(report.residual_db.is_none_or(|db| db < -90.0), "{report:?}");
    }

    #[test]
    fn null_test_outputs_shows_a_missing_stem() {
        let dir = tempfile::tempdir().unwrap();
        let mut args = null_args(dir.path());
        args.stems.pop();
        let report = null_test_outputs(args, &|_| true, &|_| true).unwrap();
        let db = report.residual_db.unwrap();
        assert!((db + 6.02).abs() < 0.1, "{db}");
    }

    #[test]
    fn null_test_outputs_takes_only_the_source_of_a_run() {
        let dir = tempfile::tempdir().unwrap();
        let err = null_test_outputs(null_args(dir.path()), &|_| false, &|_| true).unwrap_err();
        assert_eq!(err.code, "path_not_allowed");
        assert!(!err.hint.is_empty());
    }

    #[test]
    fn null_test_outputs_refuses_stems_this_app_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let args = null_args(dir.path());
        let foreign = args.stems[1].clone();
        let err = null_test_outputs(args, &|_| true, &|p| p != foreign).unwrap_err();
        assert_eq!(err.code, "path_not_allowed");
        assert!(!err.hint.is_empty());
    }

    fn source_and_late_stem(dir: &Path) -> (PathBuf, PathBuf) {
        let (source, stem) = (dir.join("song.wav"), dir.join("song_vocals.wav"));
        write_source(&source, &noise);
        write_source(&stem, &|i| if i < 100 { 0.0 } else { noise(i - 100) });
        (source, stem)
    }

    #[test]
    fn stem_offset_finds_a_stem_that_starts_100_frames_late() {
        let dir = tempfile::tempdir().unwrap();
        let (source, stem) = source_and_late_stem(dir.path());
        let report = stem_offset(&source, &stem, &|_| true, true).unwrap();
        assert_eq!(report.offset_frames, Some(100), "{report:?}");
    }

    #[test]
    fn stem_offset_takes_only_the_source_of_a_run() {
        let dir = tempfile::tempdir().unwrap();
        let (source, stem) = source_and_late_stem(dir.path());
        let err = stem_offset(&source, &stem, &|_| false, true).unwrap_err();
        assert_eq!(err.code, "path_not_allowed");
    }

    #[test]
    fn stem_offset_refuses_stems_this_app_did_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let (source, stem) = source_and_late_stem(dir.path());
        let err = stem_offset(&source, &stem, &|_| true, false).unwrap_err();
        assert_eq!(err.code, "path_not_allowed");
    }

    fn frames(path: &Path) -> u32 {
        hound::WavReader::open(path).unwrap().duration()
    }

    #[test]
    fn stem_align_makes_a_late_stem_sample_exact() {
        let dir = tempfile::tempdir().unwrap();
        let (source, stem) = source_and_late_stem(dir.path());
        let aligned = stem_align(&source, &stem, &|_| true, true)
            .unwrap()
            .expect("a copy");
        assert_eq!(aligned.path, dir.path().join("song_vocals_aligned.wav"));
        assert_eq!(aligned.offset_frames, -100);
        let check = align_offset(&source, &aligned.path, STEM_OFFSET_MAX_S).unwrap();
        assert_eq!(check.offset_frames, Some(0), "{check:?}");
        assert_eq!(frames(&aligned.path), frames(&stem));
    }

    #[test]
    fn stem_align_writes_nothing_for_a_sample_exact_stem() {
        let dir = tempfile::tempdir().unwrap();
        let (source, stem) = (dir.path().join("song.wav"), dir.path().join("vocals.wav"));
        write_source(&source, &noise);
        write_source(&stem, &noise);
        assert!(
            stem_align(&source, &stem, &|_| true, true)
                .unwrap()
                .is_none()
        );
        assert!(!dir.path().join("vocals_aligned.wav").exists());
    }

    #[test]
    fn stem_align_never_replaces_an_existing_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (source, stem) = source_and_late_stem(dir.path());
        let existing = dir.path().join("song_vocals_aligned.wav");
        std::fs::write(&existing, b"keep").unwrap();
        assert!(stem_align(&source, &stem, &|_| true, true).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    }

    #[test]
    fn stem_align_refuses_foreign_files_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (source, stem) = source_and_late_stem(dir.path());
        let foreign_stem = stem_align(&source, &stem, &|_| true, false).unwrap_err();
        assert_eq!(foreign_stem.code, "path_not_allowed");
        let foreign_source = stem_align(&source, &stem, &|_| false, true).unwrap_err();
        assert_eq!(foreign_source.code, "path_not_allowed");
        assert!(!dir.path().join("song_vocals_aligned.wav").exists());
    }

    /// A sidecar for `song` listing `files` (relative to `dir` or absolute).
    fn sidecar(dir: &Path, files: &[&str]) -> PathBuf {
        let files: Vec<_> = files
            .iter()
            .map(|f| serde_json::json!({ "stem": "vocals", "sha256": "0", "path": f }))
            .collect();
        let info = serde_json::json!({
            "vsplit_version": "0", "model": "spleeter-2stems", "model_sha256": "0",
            "stems": ["vocals"], "format": "wav16", "source_sha256": "0", "files": files,
        });
        let path = dir.join("song.vsplit.json");
        fs::write(&path, info.to_string()).unwrap();
        path
    }

    #[test]
    fn list_runs_returns_the_runs_of_a_folder_and_refuses_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        write_wav(&dir.path().join("song_vocals.wav"), 1);
        let sidecar = sidecar(dir.path(), &["song_vocals.wav"]);
        let list = list_runs(dir.path()).unwrap();
        assert_eq!(list.runs.len(), 1);
        assert_eq!(list.runs[0].sidecar, sidecar);
        assert_eq!(list.runs[0].source, "song");
        assert!(!list.runs[0].stems[0].missing);
        let missing = list_runs(&dir.path().join("gone")).unwrap_err();
        assert_eq!(missing.code, "open");
    }

    #[test]
    fn run_files_returns_only_existing_audio_of_that_run_inside_the_folder() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("out");
        fs::create_dir(&dir).unwrap();
        write_wav(&dir.join("song_vocals.wav"), 1);
        write_wav(&root.path().join("outside.wav"), 1);
        fs::write(dir.join("notes.txt"), b"x").unwrap();
        let outside = root.path().join("outside.wav");
        let sidecar = sidecar(
            &dir,
            &[
                "song_vocals.wav",
                "song_gone.wav",
                "notes.txt",
                "../outside.wav",
                outside.to_str().unwrap(),
            ],
        );
        assert_eq!(
            run_files(&dir, &sidecar).unwrap(),
            [dir.join("song_vocals.wav")]
        );
    }

    #[test]
    fn run_files_refuses_a_sidecar_that_is_no_run_of_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let foreign = sidecar(other.path(), &[]);
        assert_eq!(
            run_files(dir.path(), &foreign).unwrap_err().code,
            "path_not_allowed"
        );
    }
}
