//! Earlier runs found through the sidecars they left in an output folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::domain::{ModelId, OutputFormat};
use crate::encode::{DEFAULT_NAMING, render};
use crate::error::{Error, Result};
use crate::run_info::RunInfo;

const SIDECAR: &str = ".vsplit.json";

/// Runs recorded in a folder, see [`list_runs`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunList {
    /// Newest first.
    pub runs: Vec<PastRun>,
    /// Sidecars that could not be read or parsed.
    pub skipped: usize,
}

/// One earlier run, read from its sidecar.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PastRun {
    pub sidecar: PathBuf,
    /// File name of the input without extension.
    pub source: String,
    pub source_sha256: String,
    /// The main model first, then the other ensemble members.
    pub models: Vec<ModelId>,
    pub format: OutputFormat,
    /// Modification time of the sidecar in seconds since the Unix epoch.
    pub modified: u64,
    /// Empty for sidecars written before vsplit recorded the files.
    pub stems: Vec<RunStem>,
}

/// One stem file of a [`PastRun`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunStem {
    pub stem: String,
    pub path: PathBuf,
    /// The file was moved or deleted since the run.
    pub missing: bool,
}

/// Runs whose `<title>.vsplit.json` sidecar lies in `dir` or one of its direct
/// sub-folders (links are skipped), newest first. Unreadable sidecars are counted in
/// [`RunList::skipped`].
pub fn list_runs(dir: &Path) -> Result<RunList> {
    let kind = |p: &Path| fs::symlink_metadata(p).map(|m| m.file_type()).ok();
    let mut sidecars = Vec::new();
    for entry in read_dir(dir)? {
        if kind(&entry).is_some_and(|k| k.is_dir()) {
            sidecars.extend(read_dir(&entry).unwrap_or_default());
        } else {
            sidecars.push(entry);
        }
    }
    sidecars.retain(|p| kind(p).is_some_and(|k| k.is_file()) && title(p).is_some());
    let mut list = RunList {
        runs: Vec::new(),
        skipped: 0,
    };
    for sidecar in sidecars {
        match read_run(&sidecar) {
            Some(run) => list.runs.push(run),
            None => list.skipped += 1,
        }
    }
    list.runs.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.sidecar.cmp(&b.sidecar))
    });
    Ok(list)
}

fn read_dir(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(dir).map_err(|e| Error::Open {
        path: dir.to_owned(),
        reason: e.to_string(),
    })?;
    Ok(entries.flatten().map(|e| e.path()).collect())
}

/// `song` for `song.vsplit.json`.
fn title(sidecar: &Path) -> Option<&str> {
    sidecar
        .file_name()?
        .to_str()?
        .strip_suffix(SIDECAR)
        .filter(|t| !t.is_empty())
}

fn read_run(sidecar: &Path) -> Option<PastRun> {
    let info: RunInfo = serde_json::from_slice(&fs::read(sidecar).ok()?).ok()?;
    let modified = fs::metadata(sidecar).ok()?.modified().ok()?;
    let dir = sidecar.parent()?;
    let source = title(sidecar)?.to_owned();
    let ext = info.format.extension();
    let stems = info
        .files
        .iter()
        .map(|file| {
            let path = match &file.path {
                Some(path) => dir.join(path),
                None => dir.join(render(DEFAULT_NAMING, &source, &file.stem, ext)),
            };
            RunStem {
                stem: file.stem.clone(),
                missing: !path.is_file(),
                path,
            }
        })
        .collect();
    let mut models = vec![info.model.clone()];
    models.extend(
        info.ensemble
            .iter()
            .map(|m| m.model.clone())
            .filter(|m| *m != info.model),
    );
    Some(PastRun {
        sidecar: sidecar.to_owned(),
        source,
        source_sha256: info.source_sha256,
        models,
        format: info.format,
        modified: modified
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        stems,
    })
}
