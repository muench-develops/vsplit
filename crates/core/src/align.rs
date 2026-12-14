//! Time offset between two files, found by cross-correlation without a model.

use std::path::Path;

use realfft::RealFftPlanner;
use serde::Serialize;

use crate::audio::SourceReader;
use crate::bleed::extend_mono;
use crate::error::{Error, Result};

/// Allowed search range in seconds.
pub const ALIGN_MAX_OFFSET_S: std::ops::RangeInclusive<f64> = 0.001..=2.0;

/// Only the start of each file is compared.
const ANALYSED_S: f64 = 30.0;

/// Below this absolute normalised correlation the peak is not trusted.
const RELIABLE: f64 = 0.5;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AlignReport {
    /// Offset of `other` against `reference` in seconds; positive if `other` starts later.
    pub offset_s: Option<f64>,
    /// The same offset in sample frames.
    pub offset_frames: Option<i64>,
    /// Normalised cross-correlation at the offset, -1..1 (negative: inverted polarity).
    pub correlation: Option<f64>,
    /// Why the result is missing or unreliable; empty if the offset can be trusted.
    pub notes: Vec<String>,
}

/// Cross-correlates the mono sums of the first 30 s of `reference` and `other` and
/// reports the lag within `max_offset_s` seconds where they match best.
pub fn align_offset(reference: &Path, other: &Path, max_offset_s: f64) -> Result<AlignReport> {
    if !ALIGN_MAX_OFFSET_S.contains(&max_offset_s) {
        return Err(Error::InvalidParameter(format!(
            "max_offset_s must be 0.001..=2, got {max_offset_s}"
        )));
    }
    let mut readers = [SourceReader::open(reference)?, SourceReader::open(other)?];
    let rate = readers[0].sample_rate.get();
    if readers[1].sample_rate.get() != rate {
        return Err(Error::InvalidParameter(format!(
            "{} has {rate} Hz, {} has {} Hz; compared files must match",
            reference.display(),
            other.display(),
            readers[1].sample_rate.get()
        )));
    }
    let rate = f64::from(rate);
    let limit = (ANALYSED_S * rate) as usize;
    let [x, y] = readers.each_mut().map(|r| read_mono(r, limit));
    let [x, y] = [x?, y?];
    let energy = |s: &[f32]| s.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>();
    let (ex, ey) = (energy(&x), energy(&y));
    if ex == 0.0 || ey == 0.0 {
        return Ok(AlignReport {
            offset_s: None,
            offset_frames: None,
            correlation: None,
            notes: vec!["a file is silent in the analysed range; no offset can be measured".into()],
        });
    }

    // Longer lags have no overlap; capping keeps the FFT sized by the samples, not by a header's rate.
    let max_lag = ((max_offset_s * rate).round() as usize).min(x.len().max(y.len()));
    let r = cross_correlation(&x, &y, max_lag);
    let n = r.len();
    let (lag, peak) = (-(max_lag as i64)..=max_lag as i64)
        .map(|k| (k, f64::from(r[k.rem_euclid(n as i64) as usize])))
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .expect("lag range is never empty");
    let correlation = ((peak / (ex * ey).sqrt()).clamp(-1.0, 1.0) * 1e4).round() / 1e4;
    let notes = if correlation.abs() < RELIABLE {
        vec![format!(
            "correlation {correlation} is below {RELIABLE}; no reliable offset within ±{max_offset_s} s"
        )]
    } else {
        Vec::new()
    };
    Ok(AlignReport {
        offset_s: Some((lag as f64 / rate * 1e6).round() / 1e6),
        offset_frames: Some(lag),
        correlation: Some(correlation),
        notes,
    })
}

/// Reads up to `limit` frames as the mean of the channels.
fn read_mono(reader: &mut SourceReader, limit: usize) -> Result<Vec<f32>> {
    let mut mono = Vec::new();
    while mono.len() < limit {
        let Some(chunk) = reader.next_chunk()? else {
            break;
        };
        extend_mono(&mut mono, &chunk);
    }
    mono.truncate(limit);
    Ok(mono)
}

/// Circular `r[k] = Σ x[i]·y[i+k]`; padded so that lags up to ±`max_lag` do not wrap.
/// Negative lags sit at the end of the result.
fn cross_correlation(x: &[f32], y: &[f32], max_lag: usize) -> Vec<f32> {
    let n = (x.len().max(y.len()) + max_lag + 1).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let [sx, sy] = [x, y].map(|s| {
        let mut padded = s.to_vec();
        padded.resize(n, 0.0);
        let mut spectrum = fft.make_output_vec();
        fft.process(&mut padded, &mut spectrum)
            .expect("buffer sizes come from the plan");
        spectrum
    });
    let mut product: Vec<_> = sx.iter().zip(&sy).map(|(a, b)| a.conj() * b).collect();
    // The DC and Nyquist bins of a real signal are real; drop rounding noise for the inverse.
    for bin in [0, product.len() - 1] {
        product[bin].im = 0.0;
    }
    let ifft = planner.plan_fft_inverse(n);
    let mut r = ifft.make_output_vec();
    ifft.process(&mut product, &mut r)
        .expect("buffer sizes come from the plan");
    let scale = 1.0 / n as f32;
    r.iter_mut().for_each(|v| *v *= scale);
    r
}
