//! Presets: a goal such as "remove the vocals" picks model and stems, so beginners need no
//! settings. Output format and overlap stay at their defaults (source bit depth, a quarter
//! of each segment); explicit request parameters override a preset.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

use crate::domain::{ModelId, Stem};
use crate::error::{Error, Result};
use crate::registry::{Estimate, ModelInfo, Registry};

/// What the user wants to get out of a song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// Everything but the vocals (karaoke).
    Instrumental,
    /// Only the vocals.
    Acapella,
    /// Only the drums.
    DrumsOnly,
    /// Vocals, drums, bass and the rest.
    FourStems,
}

impl Preset {
    fn stems(self) -> &'static [Stem] {
        match self {
            Self::Instrumental => &[Stem::Instrumental],
            Self::Acapella => &[Stem::Vocals],
            Self::DrumsOnly => &[Stem::Drums],
            Self::FourStems => &[Stem::Vocals, Stem::Drums, Stem::Bass, Stem::Other],
        }
    }
}

/// The parts of the machine that matter for the model choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hardware {
    /// Total RAM.
    pub memory_mb: u64,
}

impl Hardware {
    /// If the RAM cannot be read, every model counts as fitting.
    pub fn detect() -> Self {
        let memory_mb = sysinfo::System::new().map_or(u64::MAX, |mut system| {
            system.refresh_memory();
            system.total_memory() / (1024 * 1024)
        });
        Self { memory_mb }
    }
}

/// Model and stems a preset resolves to, with a one-sentence reason.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recommendation {
    pub preset: Preset,
    pub model: ModelId,
    pub stems: Vec<Stem>,
    pub installed: bool,
    pub reason: String,
}

/// Picks the model for `preset`: among the models that produce its stems, one that fits
/// into RAM (unknown need counts as fitting), then an installed one, the registry default,
/// a commercially usable one, and finally the lowest id, so the choice is deterministic.
pub fn recommend(
    preset: Preset,
    registry: &Registry,
    is_installed: &dyn Fn(&ModelInfo) -> bool,
    hardware: Hardware,
) -> Result<Recommendation> {
    let fits = |m: &ModelInfo| match m.memory_mb {
        Estimate::Known(mb) => u64::from(mb) <= hardware.memory_mb,
        Estimate::Unknown => true,
    };
    let default = &registry.default_model().id;
    let model = registry
        .models()
        .iter()
        .filter(|m| preset.stems().iter().all(|s| m.offered_stems().contains(s)))
        .min_by_key(|m| {
            (
                Reverse(fits(m)),
                Reverse(is_installed(m)),
                Reverse(&m.id == default),
                Reverse(m.commercial_use),
                m.id.as_str(),
            )
        })
        .ok_or(Error::NoModelForPreset(preset))?;
    let installed = is_installed(model);
    let reason = format!(
        "{} produces {}, {} and {}{}.",
        model.name,
        stem_list(preset.stems()),
        if installed {
            "is installed"
        } else if model.url.is_none() {
            "needs a one-time local export (tools/export)"
        } else {
            "needs a one-time download"
        },
        if model.commercial_use {
            "may be used commercially"
        } else {
            "is not cleared for commercial use"
        },
        if fits(model) {
            ""
        } else {
            ", but may need more RAM than this machine has"
        },
    );
    Ok(Recommendation {
        preset,
        model: model.id.clone(),
        stems: preset.stems().to_vec(),
        installed,
        reason,
    })
}

fn stem_list(stems: &[Stem]) -> String {
    stems
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
