//! Null test: do the stems add up to the original?

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::audio::decode;
use crate::domain::AudioBuffer;
use crate::error::{Error, Result};
use crate::mix::{Lockstep, MAX_MIX_INPUTS};

/// `original` minus the sum of `stems`; adding it as one more stem makes the stems sum
/// to the original. Every stem must match the original in sample rate, channels and
/// length, otherwise [`Error::StemMismatch`] names the first one that does not.
pub fn residual(original: &AudioBuffer, stems: &[&AudioBuffer]) -> Result<AudioBuffer> {
    let mut rest = original.channels().to_vec();
    for (index, stem) in stems.iter().enumerate() {
        let lines_up = stem.sample_rate() == original.sample_rate()
            && stem.num_channels() == original.num_channels()
            && stem.frames() == original.frames();
        if !lines_up {
            return Err(Error::StemMismatch(index));
        }
        for (rest, part) in rest.iter_mut().zip(stem.channels()) {
            rest.iter_mut().zip(part).for_each(|(r, p)| *r -= p);
        }
    }
    AudioBuffer::new(original.sample_rate(), rest)
}

/// Peak level in dBFS; negative infinity for digital silence.
pub fn peak_dbfs(buffer: &AudioBuffer) -> f64 {
    let peak = buffer
        .channels()
        .iter()
        .flatten()
        .fold(0.0_f32, |peak, x| peak.max(x.abs()));
    20.0 * f64::from(peak).log10()
}

/// Decodes the original and its stem files and returns the peak level of their residual
/// in dBFS: the lower, the closer the stems add up to the original.
pub fn verify_stems(original: &Path, stems: &[PathBuf]) -> Result<f64> {
    let original = decode(original)?;
    let stems = stems
        .iter()
        .map(|path| decode(path))
        .collect::<Result<Vec<_>>>()?;
    let stems: Vec<&AudioBuffer> = stems.iter().collect();
    Ok(peak_dbfs(&residual(&original, &stems)?))
}

/// One second of the residual.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct NullWindow {
    pub start_s: f64,
    /// RMS of the residual in this second, dBFS.
    pub residual_db: f64,
}

/// Result of [`null_test`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NullReport {
    /// Energy of the residual (original minus the sum of the stems) relative to the energy
    /// of the original, in dB; `None` if the original is silent or the residual is zero.
    pub residual_db: Option<f64>,
    /// Peak of the residual in dBFS; `None` if it is zero.
    pub residual_peak_dbfs: Option<f64>,
    /// The 10 loudest seconds of the residual, loudest first; silent seconds are left out.
    pub windows: Vec<NullWindow>,
    pub notes: Vec<String>,
}

const LISTED_WINDOWS: usize = 10;

const MAX_WINDOW_FRAMES: u32 = 384_000;

/// Streams `original` and 1 to [`MAX_MIX_INPUTS`] `stems` in step and measures what is
/// left of the original after subtracting the sum of the stems. All files need the same
/// sample rate and channel count; shorter ones are padded with silence.
pub fn null_test(original: &Path, stems: &[PathBuf]) -> Result<NullReport> {
    if !(1..=MAX_MIX_INPUTS).contains(&stems.len()) {
        return Err(Error::InvalidParameter(format!(
            "a null test needs 1 to {MAX_MIX_INPUTS} stems, got {}",
            stems.len()
        )));
    }
    let paths: Vec<&Path> = std::iter::once(original)
        .chain(stems.iter().map(PathBuf::as_path))
        .collect();
    let mut files = Lockstep::open(&paths)?;
    let rate = f64::from(files.sample_rate.get());
    // The rate comes from the file header; a capped window keeps a forged one from
    // buffering whole files (real rates stay at most 384 kHz, so windows stay 1 s).
    let second = files.sample_rate.get().min(MAX_WINDOW_FRAMES) as usize;
    let (mut original_energy, mut residual_energy, mut peak) = (0.0, 0.0, 0.0_f32);
    let mut windows = Vec::new();
    let mut start = 0;
    loop {
        let frames = files.fill(second)?;
        if frames == 0 {
            break;
        }
        let mut rest = files.take(0, frames);
        original_energy += energy(&rest);
        for stem in 1..paths.len() {
            for (rest, part) in rest.iter_mut().zip(files.take(stem, frames)) {
                rest.iter_mut().zip(part).for_each(|(r, p)| *r -= p);
            }
        }
        let window_energy = energy(&rest);
        residual_energy += window_energy;
        peak = rest
            .iter()
            .flatten()
            .fold(peak, |peak, x| peak.max(x.abs()));
        if window_energy > 0.0 {
            let mean_square = window_energy / (frames * files.channels) as f64;
            windows.push(NullWindow {
                start_s: start as f64 / rate,
                residual_db: round(10.0 * mean_square.log10()),
            });
        }
        start += frames;
    }
    windows.sort_by(|a, b| b.residual_db.total_cmp(&a.residual_db));
    windows.truncate(LISTED_WINDOWS);
    let residual_db = (original_energy > 0.0 && residual_energy > 0.0)
        .then(|| round(10.0 * (residual_energy / original_energy).log10()));
    const LOUDER: &str = "the residual is louder than the original: a stem probably has \
        inverted polarity or is shifted in time (check with align_offset)";
    let notes = residual_db
        .filter(|&db| db > 0.0)
        .map(|_| LOUDER.to_owned())
        .into_iter()
        .collect();
    Ok(NullReport {
        residual_db,
        residual_peak_dbfs: (peak > 0.0).then(|| round(20.0 * f64::from(peak).log10())),
        windows,
        notes,
    })
}

/// Sum of squares over all channels.
fn energy(planes: &[Vec<f32>]) -> f64 {
    planes.iter().flatten().map(|&x| f64::from(x).powi(2)).sum()
}

/// Two decimals are enough for levels in dB.
pub(crate) fn round(db: f64) -> f64 {
    (db * 100.0).round() / 100.0
}
