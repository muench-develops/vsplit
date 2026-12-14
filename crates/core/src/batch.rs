//! Batches: many files through the job queue. The queue is saved in the output directory
//! after every change, so a batch opened again resumes its unfinished entries.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::domain::JobId;
use crate::encode::validate_naming;
use crate::error::{Error, Result};
use crate::job::{JobManager, Outcome, SeparateRequest};
use crate::segment::CancellationToken;

/// Queue and report of a batch, inside its output directory.
pub const BATCH_FILE: &str = "vsplit-batch.json";

/// One sub-directory per input with one file per stem.
pub const DEFAULT_BATCH_NAMING: &str = "{title}/{stem}.{ext}";

/// File types a folder or pattern picks up: the ones the decoder reads, including the
/// audio track of video containers.
pub const AUDIO_EXTENSIONS: [&str; 11] = [
    "wav", "flac", "mp3", "aac", "m4a", "ogg", "mp4", "m4v", "mov", "mkv", "webm",
];

/// Runs one separation, like [`separate_file`](crate::separate_file).
pub type Runner = Arc<
    dyn Fn(&SeparateRequest, &CancellationToken, &mut dyn FnMut(f32)) -> Result<Outcome>
        + Send
        + Sync,
>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryState {
    Pending,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// One input of a batch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchEntry {
    pub input: PathBuf,
    pub state: EntryState,
    /// Written files of a done entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<PathBuf>,
    /// Error message of a failed entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Job of the entry in this process, for `job_status`; not read back after a restart.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<JobId>,
}

impl BatchEntry {
    fn pending(input: PathBuf) -> Self {
        Self {
            input,
            state: EntryState::Pending,
            outputs: Vec::new(),
            error: None,
            job_id: None,
        }
    }
}

/// State of every entry; also the content of [`BATCH_FILE`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BatchReport {
    /// Number of entries per state.
    #[serde(default)]
    pub counts: BTreeMap<EntryState, usize>,
    pub entries: Vec<BatchEntry>,
}

impl BatchReport {
    fn new(entries: Vec<BatchEntry>) -> Self {
        let mut counts = BTreeMap::new();
        for entry in &entries {
            *counts.entry(entry.state).or_default() += 1;
        }
        Self { counts, entries }
    }

    /// No entry is pending or running any more.
    pub fn is_finished(&self) -> bool {
        self.entries
            .iter()
            .all(|e| !matches!(e.state, EntryState::Pending | EntryState::Running))
    }
}

/// A queue of inputs that are separated with the same settings into one output directory.
pub struct Batch {
    file: PathBuf,
    request: SeparateRequest,
    runner: Runner,
    entries: Mutex<Vec<BatchEntry>>,
}

impl Batch {
    /// Opens the batch in `request.out_dir`. Entries saved there keep their state, except
    /// that running and cancelled ones are pending again; `inputs` not in it yet are added
    /// as pending. Stems are named by `request.naming` (default [`DEFAULT_BATCH_NAMING`]);
    /// existing files are never overwritten.
    pub fn open(
        mut request: SeparateRequest,
        inputs: &[PathBuf],
        runner: Runner,
    ) -> Result<Arc<Self>> {
        validate_naming(
            request
                .naming
                .get_or_insert_with(|| DEFAULT_BATCH_NAMING.to_owned()),
        )?;
        request.overwrite = false;
        if !request.out_dir.is_dir() {
            return Err(Error::InvalidOutputDir(request.out_dir));
        }
        let file = request.out_dir.join(BATCH_FILE);
        let mut entries = load(&file)?;
        for entry in &mut entries {
            if matches!(entry.state, EntryState::Running | EntryState::Cancelled) {
                entry.state = EntryState::Pending;
            }
        }
        for input in inputs {
            if !entries.iter().any(|e| &e.input == input) {
                entries.push(BatchEntry::pending(input.clone()));
            }
        }
        save(&file, &entries)?;
        Ok(Arc::new(Self {
            file,
            request,
            runner,
            entries: Mutex::new(entries),
        }))
    }

    pub fn out_dir(&self) -> &Path {
        &self.request.out_dir
    }

    /// Queues every pending entry that has no job yet, one job per entry, so a failing
    /// entry does not stop the others.
    pub fn submit(self: &Arc<Self>, jobs: &JobManager) {
        let mut entries = self.lock();
        for (i, entry) in entries.iter_mut().enumerate() {
            if entry.state == EntryState::Pending && entry.job_id.is_none() {
                let batch = self.clone();
                entry.job_id =
                    Some(jobs.submit(move |cancel, progress| batch.run(i, cancel, progress)));
            }
        }
    }

    /// Cancels every unfinished entry: queued ones never start, running ones stop at their
    /// next checkpoint.
    pub fn cancel(&self, jobs: &JobManager) {
        let mut entries = self.lock();
        for entry in entries.iter_mut() {
            if matches!(entry.state, EntryState::Pending | EntryState::Running)
                && let Some(id) = entry.job_id
            {
                // The job belongs to this batch, so it is known to the manager.
                let _ = jobs.cancel(id);
            }
            if entry.state == EntryState::Pending {
                entry.state = EntryState::Cancelled;
            }
        }
        self.save(&entries);
    }

    /// Queues the failed entries again.
    pub fn retry_failed(self: &Arc<Self>, jobs: &JobManager) {
        {
            let mut entries = self.lock();
            for entry in entries.iter_mut() {
                if entry.state == EntryState::Failed {
                    *entry = BatchEntry::pending(entry.input.clone());
                }
            }
            self.save(&entries);
        }
        self.submit(jobs);
    }

    pub fn report(&self) -> BatchReport {
        BatchReport::new(self.lock().clone())
    }

    fn run(
        &self,
        i: usize,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<Outcome> {
        let request = {
            let mut entries = self.lock();
            if entries[i].state != EntryState::Pending {
                return Err(Error::Cancelled);
            }
            entries[i].state = EntryState::Running;
            self.save(&entries);
            SeparateRequest {
                input: entries[i].input.clone(),
                ..self.request.clone()
            }
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            (self.runner)(&request, cancel, progress)
        }))
        .unwrap_or(Err(Error::Crashed));
        let mut entries = self.lock();
        let entry = &mut entries[i];
        match &result {
            Ok(outcome) => {
                entry.state = EntryState::Done;
                entry.outputs.clone_from(&outcome.outputs);
            }
            Err(Error::Cancelled) => entry.state = EntryState::Cancelled,
            Err(e) => {
                entry.state = EntryState::Failed;
                entry.error = Some(e.to_string());
            }
        }
        self.save(&entries);
        result
    }

    /// A failed save is caught up by the next change; the separations go on regardless.
    fn save(&self, entries: &[BatchEntry]) {
        let _ = save(&self.file, entries);
    }

    /// A panicking runner must not take the batch down with it, so poisoned locks are reused.
    fn lock(&self) -> MutexGuard<'_, Vec<BatchEntry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn load(file: &Path) -> Result<Vec<BatchEntry>> {
    let open_err = |reason: String| Error::Open {
        path: file.to_owned(),
        reason,
    };
    match fs::read(file) {
        Ok(bytes) => serde_json::from_slice::<BatchReport>(&bytes)
            .map(|report| report.entries)
            .map_err(|e| open_err(e.to_string())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(open_err(e.to_string())),
    }
}

/// Replaces the queue file through a temporary file, so a crash never leaves half of it.
fn save(file: &Path, entries: &[BatchEntry]) -> Result<()> {
    let report = BatchReport::new(entries.to_vec());
    let json = serde_json::to_vec_pretty(&report).expect("plain data always serializes");
    let part = file.with_extension("json.part");
    fs::write(&part, json)
        .and_then(|()| fs::rename(&part, file))
        .map_err(|e| Error::Write {
            path: file.to_owned(),
            reason: e.to_string(),
        })
}

/// Inputs of a batch source: the audio files directly in a folder, the audio files a
/// pattern with `*` or `?` in its last part matches (both sorted by name), the entries of
/// an M3U/M3U8 playlist (relative ones from the playlist's folder), or a single file.
pub fn collect_inputs(source: &Path) -> Result<Vec<PathBuf>> {
    let open_err = |reason: String| Error::Open {
        path: source.to_owned(),
        reason,
    };
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.contains(['*', '?']) {
        let dir = source
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut files = audio_files(dir)?;
        files.retain(|f| {
            f.file_name()
                .is_some_and(|n| wildcard(&name, &n.to_string_lossy()))
        });
        return Ok(files);
    }
    if source.is_dir() {
        return audio_files(source);
    }
    let is_playlist = source
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"));
    if is_playlist {
        let text = fs::read_to_string(source).map_err(|e| open_err(e.to_string()))?;
        let base = source.parent().unwrap_or(Path::new(""));
        return Ok(text
            .lines()
            .map(|l| l.trim_start_matches('\u{feff}').trim())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| base.join(l))
            .collect());
    }
    if source.is_file() {
        return Ok(vec![source.to_owned()]);
    }
    Err(open_err("no such file, folder or playlist".to_owned()))
}

fn audio_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| Error::Open {
            path: dir.to_owned(),
            reason: e.to_string(),
        })?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| AUDIO_EXTENSIONS.iter().any(|a| e.eq_ignore_ascii_case(a)))
        })
        .collect();
    files.sort();
    Ok(files)
}

/// `*` matches any run of characters and `?` one; letters match in either case, as on
/// Windows.
fn wildcard(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni) = (0, 0);
    // Last `*` and the name position it currently covers up to, for backtracking.
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((s, mark)) = star {
            pi = s + 1;
            ni = mark + 1;
            star = Some((s, mark + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}
