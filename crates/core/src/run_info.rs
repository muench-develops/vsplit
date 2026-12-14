//! Sidecar JSON next to the stems that records how they were made.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::VERSION;
use crate::band::BandLimit;
use crate::domain::{ModelId, OutputFormat, Stem};
use crate::download::hex;
use crate::encode::{output_path, write_file};
use crate::error::{Error, Result};
use crate::job::DEFAULT_OVERLAP;
use crate::registry::ModelInfo;

/// Model, version, parameters and source hash of one separation run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunInfo {
    pub vsplit_version: String,
    pub model: ModelId,
    /// Pins the exact model files.
    pub model_sha256: String,
    /// License of `model`, so stems passed on tell how they may be used.
    #[serde(flatten)]
    pub licensing: Licensing,
    pub stems: Vec<Stem>,
    pub format: OutputFormat,
    pub source_sha256: String,
    /// Factor all stems were scaled by with headroom `normalize`, see `Outcome::gain`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain: Option<f32>,
    /// Shifted runs averaged per block, see `SeparateRequest::shifts`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shifts: u32,
    /// See `SeparateRequest::wiener_iterations`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wiener_iterations: u32,
    /// See `SeparateRequest::overlap`; sidecars from before it was a setting read as the default.
    #[serde(default = "default_overlap")]
    pub overlap: f32,
    /// Models averaged per stem, see `SeparateRequest::ensemble`; `model` is the first of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ensemble: Vec<EnsembleInfo>,
    /// Filters per stem, see `SeparateRequest::band_limits`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub band_limits: Vec<BandLimit>,
    /// See `SeparateRequest::skip_silent`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip_silent: bool,
    /// See `SeparateRequest::target_lufs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_lufs: Option<f64>,
    /// Requested stems written under another name, see `ModelInfo::stem_aliases`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stem_aliases: BTreeMap<Stem, Stem>,
    /// Written stem files, so `SeparateRequest::reuse` can tell whether they are unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<StemFile>,
}

/// License terms of a model at the time of the run; empty in sidecars written before
/// vsplit recorded them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Licensing {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commercial_use: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_note: Option<String>,
}

impl From<&ModelInfo> for Licensing {
    fn from(model: &ModelInfo) -> Self {
        Self {
            license: model.license.clone(),
            commercial_use: Some(model.commercial_use),
            license_note: model.license_note.clone(),
        }
    }
}

/// One written stem file, named as in [`StemLevel::stem`](crate::StemLevel::stem).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StemFile {
    pub stem: String,
    pub sha256: String,
    /// Relative to the sidecar's folder (absolute when outside it); missing in sidecars
    /// written before it was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

/// One model of an ensemble run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnsembleInfo {
    pub model: ModelId,
    pub model_sha256: String,
    #[serde(flatten)]
    pub licensing: Licensing,
    pub weight: f32,
}

impl EnsembleInfo {
    pub fn new(model: &ModelInfo, weight: f32) -> Self {
        Self {
            model: model.id.clone(),
            model_sha256: model.sha256.clone(),
            licensing: model.into(),
            weight,
        }
    }
}

fn default_overlap() -> f32 {
    DEFAULT_OVERLAP
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !b
}

impl RunInfo {
    /// Describes a run of `model` on the file `input`, hashing the file.
    pub fn new(
        input: &Path,
        model: &ModelInfo,
        stems: &[Stem],
        format: OutputFormat,
    ) -> Result<Self> {
        Ok(Self {
            vsplit_version: VERSION.to_owned(),
            model: model.id.clone(),
            model_sha256: model.sha256.clone(),
            licensing: model.into(),
            stems: stems.to_vec(),
            format,
            source_sha256: file_sha256(input)?,
            gain: None,
            shifts: 0,
            wiener_iterations: 0,
            overlap: DEFAULT_OVERLAP,
            ensemble: Vec::new(),
            band_limits: Vec::new(),
            skip_silent: false,
            target_lufs: None,
            stem_aliases: BTreeMap::new(),
            files: Vec::new(),
        })
    }

    /// Same source, models and settings; version, gain, files and the recorded licenses
    /// (older sidecars lack them, the model hash pins the model anyway) may differ.
    pub(crate) fn same_run(&self, other: &Self) -> bool {
        let settings = |info: &Self| Self {
            vsplit_version: String::new(),
            licensing: Licensing::default(),
            gain: None,
            ensemble: info
                .ensemble
                .iter()
                .map(|member| EnsembleInfo {
                    licensing: Licensing::default(),
                    ..member.clone()
                })
                .collect(),
            files: Vec::new(),
            ..info.clone()
        };
        settings(self) == settings(other)
    }

    /// Writes `<out_dir>/<input file stem>.vsplit.json` and returns that path.
    pub fn write(&self, input: &Path, out_dir: &Path, overwrite: bool) -> Result<PathBuf> {
        let path = output_path(input, out_dir, ".vsplit.json")?;
        let json = serde_json::to_vec_pretty(self).expect("plain data always serializes");
        write_file(&path, &json, overwrite)?;
        Ok(path)
    }
}

/// Lowercase hex SHA-256 of the file at `path`.
pub(crate) fn file_sha256(path: &Path) -> Result<String> {
    let open_err = |e: std::io::Error| Error::Open {
        path: path.to_owned(),
        reason: e.to_string(),
    };
    let mut file = fs::File::open(path).map_err(open_err)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(open_err)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}
