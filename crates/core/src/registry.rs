use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::domain::{ModelId, SampleRate, Stem};
use crate::download::ModelCache;
use crate::error::{Error, Result};
use crate::stft::StftParams;

const BUILTIN_MANIFEST: &str = include_str!("../models.toml");

/// A manifest value that is either measured/documented or explicitly `"unknown"`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "EstimateRepr<T>", into = "EstimateRepr<T>")]
pub enum Estimate<T: Clone> {
    Known(T),
    Unknown,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum EstimateRepr<T> {
    Known(T),
    Unknown(UnknownMarker),
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum UnknownMarker {
    Unknown,
}

impl<T: Clone> From<EstimateRepr<T>> for Estimate<T> {
    fn from(repr: EstimateRepr<T>) -> Self {
        match repr {
            EstimateRepr::Known(v) => Self::Known(v),
            EstimateRepr::Unknown(_) => Self::Unknown,
        }
    }
}

impl<T: Clone> From<Estimate<T>> for EstimateRepr<T> {
    fn from(estimate: Estimate<T>) -> Self {
        match estimate {
            Estimate::Known(v) => Self::Known(v),
            Estimate::Unknown => Self::Unknown(UnknownMarker::Unknown),
        }
    }
}

/// One downloadable model as described in `models.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelInfo {
    pub id: ModelId,
    pub name: String,
    pub stems: Vec<Stem>,
    pub sample_rate: SampleRate,
    /// Highest frequency the model separates; content above it is not handled.
    pub bandwidth_hz: u32,
    /// HTTPS download URL of the model file or archive; `None` for models that are exported
    /// locally (tools/export) and installed with [`ModelCache::import`](crate::ModelCache::import).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Lowercase hex SHA-256 of the file behind `url`, or of the exported file.
    pub sha256: String,
    pub license: String,
    pub commercial_use: bool,
    /// Import and download need an explicit `accept_license` (ADR-0020).
    #[serde(default)]
    pub requires_license_acceptance: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_note: Option<String>,
    /// Short model card text; claims are backed by `sources` or own measurements.
    pub strengths: String,
    pub weaknesses: String,
    /// HTTPS links to the model's origin and to the sources of the card text.
    pub sources: Vec<String>,
    /// Processing time divided by audio duration on the reference hardware in docs/models.md.
    pub realtime_factor: Estimate<f64>,
    /// Peak RAM during separation.
    pub memory_mb: Estimate<u32>,
    /// Peak VRAM with a GPU provider.
    pub vram_mb: Estimate<u32>,
    /// Present for spectral models that run on an STFT.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stft: Option<StftParams>,
}

impl ModelInfo {
    /// Fails with [`Error::LicenseNotAccepted`] if the model requires an accepted license
    /// and `accepted` is false.
    pub fn check_license(&self, accepted: bool) -> Result<()> {
        if self.requires_license_acceptance && !accepted {
            return Err(Error::LicenseNotAccepted(self.id.clone()));
        }
        Ok(())
    }

    /// Stems written under another name: a model with vocals but no instrumental stem
    /// writes `instrumental` as the mix minus the vocals, the residual of a vocals run.
    pub fn stem_aliases(&self) -> BTreeMap<Stem, Stem> {
        let has = |stem| self.stems.contains(&stem);
        if has(Stem::Vocals) && !has(Stem::Instrumental) {
            BTreeMap::from([(Stem::Instrumental, Stem::Residual)])
        } else {
            BTreeMap::new()
        }
    }

    /// The model's own stems, then those of [`Self::stem_aliases`].
    pub fn offered_stems(&self) -> Vec<Stem> {
        let mut stems = self.stems.clone();
        stems.extend(self.stem_aliases().into_keys());
        stems
    }
}

/// Criteria for [`Registry::find`]; empty fields match every model.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelFilter {
    /// The model must produce all of these stems.
    pub stems: Vec<Stem>,
    /// Case-insensitive license name, e.g. `MIT`.
    pub license: Option<String>,
    pub commercial_use: Option<bool>,
    /// Models with unknown memory need are excluded.
    pub max_memory_mb: Option<u32>,
}

impl ModelFilter {
    fn matches(&self, model: &ModelInfo) -> bool {
        self.stems.iter().all(|s| model.offered_stems().contains(s))
            && self
                .license
                .as_ref()
                .is_none_or(|l| l.eq_ignore_ascii_case(&model.license))
            && self
                .commercial_use
                .is_none_or(|c| c == model.commercial_use)
            && self
                .max_memory_mb
                .is_none_or(|max| matches!(model.memory_mb, Estimate::Known(mb) if mb <= max))
    }
}

/// Validated set of known models plus the selected default.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    #[serde(rename = "default")]
    default_model: ModelId,
    /// Replaces `default` once it is installed, see [`Registry::prefer_installed`] (ADR-0021).
    #[serde(default)]
    preferred: Option<ModelId>,
    models: Vec<ModelInfo>,
}

impl Registry {
    /// Parses and validates a manifest in the `models.toml` format.
    pub fn from_toml(manifest: &str) -> Result<Self> {
        let registry: Self =
            toml::from_str(manifest).map_err(|e| Error::Manifest(e.message().to_owned()))?;
        registry.validate()?;
        Ok(registry)
    }

    /// The manifest shipped with this crate.
    pub fn builtin() -> Self {
        Self::from_toml(BUILTIN_MANIFEST).expect("built-in models.toml is valid")
    }

    pub fn models(&self) -> &[ModelInfo] {
        &self.models
    }

    pub fn get(&self, id: &ModelId) -> Option<&ModelInfo> {
        self.models.iter().find(|m| &m.id == id)
    }

    pub fn find<'a>(&'a self, filter: &'a ModelFilter) -> impl Iterator<Item = &'a ModelInfo> {
        self.models.iter().filter(|m| filter.matches(m))
    }

    pub fn default_model(&self) -> &ModelInfo {
        self.get(&self.default_model)
            .expect("default model is validated to exist")
    }

    pub fn set_default(&mut self, id: &ModelId) -> Result<()> {
        if self.get(id).is_none() {
            return Err(Error::UnknownModel(id.clone()));
        }
        self.default_model = id.clone();
        Ok(())
    }

    /// Makes the manifest's `preferred` model the default if it is installed in `cache`;
    /// never downloads and never asks for a license.
    pub fn prefer_installed(mut self, cache: &ModelCache) -> Self {
        if let Some(id) = &self.preferred
            && self.get(id).is_some_and(|m| cache.is_installed(m))
        {
            self.default_model = id.clone();
        }
        self
    }

    fn validate(&self) -> Result<()> {
        let mut seen = HashSet::new();
        for model in &self.models {
            let invalid = |reason: &str| Err(Error::Manifest(format!("{}: {reason}", model.id)));
            if !seen.insert(&model.id) {
                return invalid("duplicate id");
            }
            if model.stems.is_empty() {
                return invalid("no stems");
            }
            if model.bandwidth_hz == 0 || model.bandwidth_hz > model.sample_rate.get() / 2 {
                return invalid("bandwidth_hz must be in 1..=sample_rate/2");
            }
            if model
                .url
                .as_ref()
                .is_some_and(|url| !url.starts_with("https://"))
            {
                return invalid("url must use https");
            }
            if model.strengths.trim().is_empty() || model.weaknesses.trim().is_empty() {
                return invalid("strengths and weaknesses must not be empty (use \"unknown\")");
            }
            if model.sources.is_empty() || !model.sources.iter().all(|s| s.starts_with("https://"))
            {
                return invalid("sources must be a non-empty list of https links");
            }
            if let Estimate::Known(rtf) = model.realtime_factor
                && !(rtf.is_finite() && rtf > 0.0)
            {
                return invalid("realtime_factor must be positive");
            }
            if !is_sha256_hex(&model.sha256) {
                return invalid("sha256 must be 64 lowercase hex chars");
            }
            if let Some(Err(e)) = model.stft.map(StftParams::check) {
                return invalid(&e.to_string());
            }
        }
        if self.get(&self.default_model).is_none() {
            return Err(Error::Manifest(format!(
                "default model {} is not listed",
                self.default_model
            )));
        }
        if let Some(id) = self.preferred.as_ref().filter(|id| self.get(id).is_none()) {
            return Err(Error::Manifest(format!(
                "preferred model {id} is not listed"
            )));
        }
        Ok(())
    }
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// All models of the built-in registry, with license and `commercial_use`.
pub fn list_models() -> Vec<ModelInfo> {
    Registry::builtin().models().to_vec()
}

/// Built-in models matching `filter`.
pub fn find_models(filter: &ModelFilter) -> Vec<ModelInfo> {
    Registry::builtin().find(filter).cloned().collect()
}

/// Model card of one built-in model.
pub fn model_info(id: &ModelId) -> Result<ModelInfo> {
    Registry::builtin()
        .get(id)
        .cloned()
        .ok_or_else(|| Error::UnknownModel(id.clone()))
}
