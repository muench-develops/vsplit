//! Band limits: high- and low-pass filters that cut crosstalk outside a stem's range.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use serde::{Deserialize, Serialize};

use crate::domain::{AudioBuffer, Stem};
use crate::error::{Error, Result};

/// Filters for one model stem. Each is a second-order Butterworth run forwards and
/// backwards over every block, so it shifts no phase and is -6 dB at its frequency.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BandLimit {
    pub stem: Stem,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highpass_hz: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowpass_hz: Option<f32>,
}

/// Fails with [`Error::InvalidParameter`] unless every limit names a different one of
/// `stems` (not [`Stem::Residual`]) and has a high- or low-pass above 0 Hz, the high-pass
/// below the low-pass. The upper bound, the Nyquist frequency, is checked when the run starts.
pub fn check_band_limits(limits: &[BandLimit], stems: &[Stem]) -> Result<()> {
    for (i, limit) in limits.iter().enumerate() {
        let stem = limit.stem.as_str();
        if limit.stem == Stem::Residual || !stems.contains(&limit.stem) {
            return invalid(format!(
                "band limit for {stem}, which is not a requested model stem"
            ));
        }
        if limits[..i].iter().any(|l| l.stem == limit.stem) {
            return invalid(format!("more than one band limit for {stem}"));
        }
        let cutoffs = [limit.highpass_hz, limit.lowpass_hz];
        if cutoffs.iter().all(Option::is_none) {
            return invalid(format!(
                "band limit for {stem} needs highpass_hz or lowpass_hz"
            ));
        }
        if let Some(hz) = cutoffs
            .into_iter()
            .flatten()
            .find(|hz| hz.is_nan() || *hz <= 0.0)
        {
            return invalid(format!(
                "band limit for {stem} must be above 0 Hz, got {hz}"
            ));
        }
        if let (Some(hp), Some(lp)) = (limit.highpass_hz, limit.lowpass_hz)
            && hp >= lp
        {
            return invalid(format!(
                "highpass_hz of {stem} must be below its lowpass_hz, got {hp} and {lp}"
            ));
        }
    }
    Ok(())
}

/// Filters of each limited stem at `sample_rate`, after [`check_band_limits`] and a check
/// that every frequency is below the Nyquist frequency.
pub(crate) fn band_filters(
    limits: &[BandLimit],
    stems: &[Stem],
    sample_rate: u32,
) -> Result<Vec<(Stem, Vec<Biquad>)>> {
    check_band_limits(limits, stems)?;
    let nyquist = sample_rate as f32 / 2.0;
    limits
        .iter()
        .map(|limit| {
            let highpass = limit.highpass_hz.map(|hz| (Pass::High, hz));
            let lowpass = limit.lowpass_hz.map(|hz| (Pass::Low, hz));
            let filters = highpass
                .into_iter()
                .chain(lowpass)
                .map(|(pass, hz)| {
                    if hz >= nyquist {
                        return invalid(format!(
                            "band limit for {} must be below {nyquist} Hz, got {hz}",
                            limit.stem.as_str()
                        ));
                    }
                    Ok(Biquad::new(pass, hz, sample_rate))
                })
                .collect::<Result<_>>()?;
            Ok((limit.stem, filters))
        })
        .collect()
}

/// Runs the filters of `stem` forwards and backwards over every channel of `audio`.
pub(crate) fn apply_band_filters(
    filters: &[(Stem, Vec<Biquad>)],
    stem: Stem,
    audio: AudioBuffer,
) -> Result<AudioBuffer> {
    let Some((_, biquads)) = filters.iter().find(|(s, _)| *s == stem) else {
        return Ok(audio);
    };
    let rate = audio.sample_rate();
    let mut channels = audio.into_channels();
    for channel in &mut channels {
        for biquad in biquads {
            biquad.run(channel);
            channel.reverse();
            biquad.run(channel);
            channel.reverse();
        }
    }
    AudioBuffer::new(rate, channels)
}

#[derive(Clone, Copy)]
enum Pass {
    High,
    Low,
}

/// Second-order section from the bilinear transform, coefficients normalized by a0.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
}

impl Biquad {
    /// Butterworth (Q = 1/sqrt 2) high- or low-pass at `hz`, from R. Bristow-Johnson's
    /// "Audio EQ Cookbook".
    fn new(pass: Pass, hz: f32, sample_rate: u32) -> Self {
        let (sin, cos) = (TAU * f64::from(hz) / f64::from(sample_rate)).sin_cos();
        let alpha = sin * FRAC_1_SQRT_2;
        let a0 = 1.0 + alpha;
        let b = match pass {
            Pass::High => [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
            Pass::Low => [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
        };
        Self {
            b: b.map(|x| x / a0),
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
        }
    }

    /// Filters `samples` in place, starting at rest (transposed direct form II).
    fn run(&self, samples: &mut [f32]) {
        let ([b0, b1, b2], [a1, a2]) = (self.b, self.a);
        let (mut z1, mut z2) = (0.0, 0.0);
        for sample in samples {
            let x = f64::from(*sample);
            let y = b0 * x + z1;
            z1 = b1 * x - a1 * y + z2;
            z2 = b2 * x - a2 * y;
            *sample = y as f32;
        }
    }
}

fn invalid<T>(message: String) -> Result<T> {
    Err(Error::InvalidParameter(message))
}
