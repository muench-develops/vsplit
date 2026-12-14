//! Stereo phase check: L/R correlation and mono compatibility of a file.

use std::path::Path;

use serde::Serialize;

use crate::audio::SourceReader;
use crate::error::Result;

/// Mono sum below -100 dB of the channel energy counts as full cancellation.
const CANCELLED: f64 = 1e-10;

/// Phase correlation of the left and right channel and the level of their mono sum.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StereoReport {
    /// -1..1 over the whole file; `None` if a channel is silent.
    pub correlation: Option<f64>,
    /// Energy of (L+R)/2 relative to the mean energy of L and R in dB: 0 for identical
    /// channels, about -3 for uncorrelated ones; `None` for silence or full cancellation.
    pub mono_loss_db: Option<f64>,
    pub notes: Vec<String>,
}

/// Streams `path` and compares its first two channels; a mono file counts as two
/// identical channels.
pub fn stereo_report(path: &Path) -> Result<StereoReport> {
    let mut reader = SourceReader::open(path)?;
    let mut notes = Vec::new();
    if reader.channels > 2 {
        notes.push(format!(
            "only the first two of {} channels were compared",
            reader.channels
        ));
    }
    let (mut ll, mut rr, mut lr) = (0.0_f64, 0.0_f64, 0.0_f64);
    while let Some(chunk) = reader.next_chunk()? {
        let Some(left) = chunk.first() else { break };
        let right = chunk.get(1).unwrap_or(left);
        for (&l, &r) in left.iter().zip(right) {
            let (l, r) = (f64::from(l), f64::from(r));
            ll += l * l;
            rr += r * r;
            lr += l * r;
        }
    }
    let correlation = (ll > 0.0 && rr > 0.0).then(|| (lr / (ll * rr).sqrt()).clamp(-1.0, 1.0));
    if correlation.is_some_and(|c| c < 0.0) {
        notes.push("negative correlation: parts are out of phase and get quieter in mono".into());
    }
    let energy = ll + rr;
    let ratio = (energy + 2.0 * lr) / (2.0 * energy);
    let mono_loss_db = (energy > 0.0 && ratio > CANCELLED).then(|| 10.0 * ratio.log10());
    if energy > 0.0 && mono_loss_db.is_none() {
        notes.push("the mono sum cancels completely".into());
    }
    Ok(StereoReport {
        // Four decimals hide rounding noise such as 0.9999999999999999 for mono.
        correlation: correlation.map(|c| (c * 1e4).round() / 1e4),
        mono_loss_db,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const RATE: u32 = 8_000;

    fn wav(name: &str, channels: &[Vec<f32>]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("vsplit-stereo-{name}.wav"));
        let spec = hound::WavSpec {
            channels: channels.len() as u16,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..channels[0].len() {
            for channel in channels {
                writer.write_sample(channel[i]).unwrap();
            }
        }
        writer.finalize().unwrap();
        path
    }

    fn sine() -> Vec<f32> {
        (0..RATE)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin() * 0.5)
            .collect()
    }

    /// Deterministic white noise in -0.5..0.5 (xorshift).
    fn noise(mut state: u32) -> Vec<f32> {
        (0..RATE * 4)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as f32 / u32::MAX as f32 - 0.5
            })
            .collect()
    }

    #[test]
    fn identical_channels_correlate_fully_without_loss() {
        let report = stereo_report(&wav("same", &[sine(), sine()])).unwrap();
        assert!((report.correlation.unwrap() - 1.0).abs() < 1e-6);
        assert!(report.mono_loss_db.unwrap().abs() < 1e-6);
        assert!(report.notes.is_empty(), "{:?}", report.notes);
    }

    #[test]
    fn inverted_channels_cancel_in_mono_and_are_flagged() {
        let inverted = sine().iter().map(|x| -x).collect();
        let report = stereo_report(&wav("inverted", &[sine(), inverted])).unwrap();
        assert!((report.correlation.unwrap() + 1.0).abs() < 1e-6);
        assert_eq!(report.mono_loss_db, None);
        assert!(report.notes.iter().any(|n| n.contains("out of phase")));
        assert!(report.notes.iter().any(|n| n.contains("cancels")));
    }

    #[test]
    fn uncorrelated_noise_correlates_near_zero_and_loses_three_db() {
        let report = stereo_report(&wav("noise", &[noise(1), noise(7)])).unwrap();
        assert!(report.correlation.unwrap().abs() < 0.05);
        assert!((report.mono_loss_db.unwrap() + 3.0).abs() < 0.3);
    }

    #[test]
    fn mono_file_counts_as_identical_channels() {
        let report = stereo_report(&wav("mono", &[sine()])).unwrap();
        assert_eq!(report.correlation, Some(1.0));
        assert_eq!(report.mono_loss_db, Some(0.0));
    }

    #[test]
    fn silence_has_no_correlation_instead_of_nan() {
        let silence = vec![0.0; RATE as usize];
        let report = stereo_report(&wav("silence", &[silence.clone(), silence])).unwrap();
        assert_eq!(report.correlation, None);
        assert_eq!(report.mono_loss_db, None);
        let json = serde_json::to_value(&report).unwrap();
        assert!(json["correlation"].is_null());
    }
}
