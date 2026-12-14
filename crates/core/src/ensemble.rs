//! Ensembles: several models separate the same block and their stems are averaged.

use serde::{Deserialize, Serialize};

use crate::domain::{AudioBuffer, ModelId, Stem};
use crate::error::{Error, Result};
use crate::job::Backend;
use crate::registry::{ModelInfo, Registry};

/// One model of an ensemble and its share of the average.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnsembleMember {
    pub model: ModelId,
    pub weight: f32,
}

/// Members for `models` with `weights` in the same order, or equal weights if `None`.
/// Fails with [`Error::InvalidParameter`] for fewer than two or more than
/// [`MAX_ENSEMBLE_MODELS`] models, or weights that are
/// not one per model, negative, or do not add up to 1.
pub fn ensemble_members(
    models: Vec<ModelId>,
    weights: Option<Vec<f32>>,
) -> Result<Vec<EnsembleMember>> {
    let weights = weights.unwrap_or_else(|| vec![1.0 / models.len() as f32; models.len()]);
    if weights.len() != models.len() {
        return invalid(format!(
            "give one weight per model: {} models, {} weights",
            models.len(),
            weights.len()
        ));
    }
    let members: Vec<_> = models
        .into_iter()
        .zip(weights)
        .map(|(model, weight)| EnsembleMember { model, weight })
        .collect();
    check_weights(&members)?;
    Ok(members)
}

/// Most models in one ensemble; each one stays loaded for the whole run.
pub const MAX_ENSEMBLE_MODELS: usize = 8;

fn check_weights(members: &[EnsembleMember]) -> Result<()> {
    if !(2..=MAX_ENSEMBLE_MODELS).contains(&members.len()) {
        return invalid(format!(
            "an ensemble needs 2 to {MAX_ENSEMBLE_MODELS} models, got {}",
            members.len()
        ));
    }
    if members
        .iter()
        .any(|m| !m.weight.is_finite() || m.weight < 0.0)
    {
        return invalid("ensemble weights must not be negative".into());
    }
    let sum: f32 = members.iter().map(|m| m.weight).sum();
    if (sum - 1.0).abs() > 1e-3 {
        return invalid(format!("ensemble weights must add up to 1, got {sum}"));
    }
    Ok(())
}

/// Stems every member produces, in the order of the first member.
pub fn common_stems(members: &[EnsembleMember], registry: &Registry) -> Result<Vec<Stem>> {
    check_weights(members)?;
    Ok(common(&lookup(members, registry)?))
}

/// Checks the weights and that every requested stem comes from every member (the
/// residual always does), and returns the members' models in order.
pub fn check_ensemble(
    members: &[EnsembleMember],
    stems: &[Stem],
    registry: &Registry,
) -> Result<Vec<ModelInfo>> {
    check_weights(members)?;
    let models = lookup(members, registry)?;
    let common = common(&models);
    if let Some(stem) = stems
        .iter()
        .find(|&s| *s != Stem::Residual && !common.contains(s))
    {
        let names: Vec<&str> = common.iter().map(|s| s.as_str()).collect();
        return invalid(format!(
            "not every ensemble model produces {}; common stems: {}",
            stem.as_str(),
            names.join(", ")
        ));
    }
    Ok(models)
}

fn lookup(members: &[EnsembleMember], registry: &Registry) -> Result<Vec<ModelInfo>> {
    members
        .iter()
        .map(|m| {
            registry
                .get(&m.model)
                .cloned()
                .ok_or_else(|| Error::UnknownModel(m.model.clone()))
        })
        .collect()
}

fn common(models: &[ModelInfo]) -> Vec<Stem> {
    models[0]
        .offered_stems()
        .into_iter()
        .filter(|s| models.iter().all(|m| m.offered_stems().contains(s)))
        .collect()
}

/// A backend that runs each of `members` on the block in turn, so only one model works on
/// a block at a time, and returns the stems weighted by the member's weight and summed.
pub fn average_backends<'a>(mut members: Vec<(Box<Backend<'a>>, f32)>) -> Box<Backend<'a>> {
    Box::new(move |block, cancel, progress| {
        let runs = members.len() as f32;
        let mut total: Vec<(Stem, Vec<Vec<f32>>)> = Vec::new();
        for (i, (backend, weight)) in members.iter_mut().enumerate() {
            let stems = backend(block, cancel, &mut |p| progress((i as f32 + p) / runs))?;
            for (n, (stem, audio)) in stems.into_iter().enumerate() {
                let channels = audio.into_channels();
                match total.get_mut(n) {
                    Some((_, sum)) => add_scaled(sum, &channels, *weight),
                    None => {
                        let mut sum = vec![vec![0.0; block.frames()]; channels.len()];
                        add_scaled(&mut sum, &channels, *weight);
                        total.push((stem, sum));
                    }
                }
            }
        }
        total
            .into_iter()
            .map(|(stem, channels)| Ok((stem, AudioBuffer::new(block.sample_rate(), channels)?)))
            .collect()
    })
}

fn add_scaled(sum: &mut [Vec<f32>], channels: &[Vec<f32>], weight: f32) {
    for (s, c) in sum.iter_mut().zip(channels) {
        for (s, x) in s.iter_mut().zip(c) {
            *s += x * weight;
        }
    }
}

fn invalid<T>(message: String) -> Result<T> {
    Err(Error::InvalidParameter(message))
}
