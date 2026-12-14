//! Tempo and key detection without a model.
//!
//! Tempo: autocorrelation of a spectral-flux onset envelope. Key: chroma vector correlated
//! with the Krumhansl-Kessler key profiles (Krumhansl 1990, Cognitive Foundations of
//! Musical Pitch).

use std::path::Path;

use realfft::RealFftPlanner;
use serde::Serialize;

use crate::audio::decode;
use crate::convert::{remix, resample};
use crate::domain::{AudioBuffer, SampleRate};
use crate::error::Result;
use crate::registry::Estimate;
use crate::stft::hann;

const RATE: u32 = 22_050;
const MIN_SECONDS: usize = 5;
/// -60 dBFS RMS; quieter input counts as silence.
const SILENT_RMS: f32 = 1e-3;
const ONSET_FFT: usize = 1024;
const ONSET_HOP: usize = 128;
/// Log compression of magnitudes before the flux, so quiet onsets count too.
const ONSET_GAIN: f32 = 100.0;
const BPM_RANGE: (f32, f32) = (60.0, 200.0);
/// Share of the highest autocorrelation from which a shorter lag wins.
const NEAR_MAX: f32 = 0.85;
const CHROMA_FFT: usize = 8192;
const CHROMA_HZ: (f32, f32) = (65.0, 5000.0);
const MAJOR: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];
const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Tempo and key of a track, each with a confidence in 0..1.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Analysis {
    pub bpm: Estimate<f32>,
    pub bpm_confidence: f32,
    pub key: Estimate<String>,
    pub key_confidence: f32,
}

impl Analysis {
    const UNKNOWN: Self = Self {
        bpm: Estimate::Unknown,
        bpm_confidence: 0.0,
        key: Estimate::Unknown,
        key_confidence: 0.0,
    };
}

/// Decodes `path` and analyses it, see [`analyze`].
pub fn analyze_audio(path: &Path) -> Result<Analysis> {
    analyze(&decode(path)?)
}

/// Estimates tempo (60-200 BPM) and key of `audio`; both are unknown for silence or
/// less than five seconds.
pub fn analyze(audio: &AudioBuffer) -> Result<Analysis> {
    let mono = resample(&remix(audio, 1)?, SampleRate::new(RATE)?)?;
    let signal = &mono.channels()[0];
    let rms = (signal.iter().map(|s| s * s).sum::<f32>() / signal.len().max(1) as f32).sqrt();
    if signal.len() < MIN_SECONDS * RATE as usize || rms < SILENT_RMS {
        return Ok(Analysis::UNKNOWN);
    }
    let (bpm, bpm_confidence) = tempo(signal).unzip();
    let (key, key_confidence) = key(signal).unzip();
    Ok(Analysis {
        bpm: bpm.map_or(Estimate::Unknown, Estimate::Known),
        bpm_confidence: bpm_confidence.unwrap_or(0.0),
        key: key.map_or(Estimate::Unknown, Estimate::Known),
        key_confidence: key_confidence.unwrap_or(0.0),
    })
}

/// Tempo and confidence from the strongest autocorrelation lag of the onset envelope.
fn tempo(signal: &[f32]) -> Option<(f32, f32)> {
    let mut envelope = Vec::new();
    let mut previous: Option<Vec<f32>> = None;
    magnitudes(signal, ONSET_FFT, ONSET_HOP, |mags| {
        let current: Vec<f32> = mags.iter().map(|m| (1.0 + ONSET_GAIN * m).ln()).collect();
        if let Some(previous) = &previous {
            let flux = current.iter().zip(previous).map(|(c, p)| (c - p).max(0.0));
            envelope.push(flux.sum::<f32>());
        }
        previous = Some(current);
    });
    let mean = envelope.iter().sum::<f32>() / envelope.len() as f32;
    envelope.iter_mut().for_each(|e| *e -= mean);

    let frame_rate = RATE as f32 / ONSET_HOP as f32;
    let lag_of = |bpm: f32| 60.0 * frame_rate / bpm;
    let (first, last) = (
        lag_of(BPM_RANGE.1).ceil() as usize,
        lag_of(BPM_RANGE.0) as usize,
    );
    // Biased autocorrelation: multiples of the beat lag overlap less and score lower.
    let acf: Vec<f32> = (0..=last + 1)
        .map(|lag| {
            envelope
                .iter()
                .zip(&envelope[lag..])
                .map(|(a, b)| a * b)
                .sum()
        })
        .collect();
    let max = (first..=last).map(|l| acf[l]).fold(f32::MIN, f32::max);
    if acf[0] <= 0.0 || max <= 0.0 {
        return None;
    }
    // Multiples of the beat lag can peak almost as high, so take the shortest near-maximal peak.
    let mut peak = (first..=last).find(|&l| acf[l] >= NEAR_MAX * max)?;
    while peak < last && acf[peak + 1] > acf[peak] {
        peak += 1;
    }
    let (left, mid, right) = (acf[peak - 1], acf[peak], acf[peak + 1]);
    let curve = left - 2.0 * mid + right;
    let offset = if curve < 0.0 {
        0.5 * (left - right) / curve
    } else {
        0.0
    };
    let bpm = 60.0 * frame_rate / (peak as f32 + offset);
    Some((bpm, (mid / acf[0]).clamp(0.0, 1.0)))
}

/// Best-matching major or minor key and its profile correlation.
fn key(signal: &[f32]) -> Option<(String, f32)> {
    let bin_hz = RATE as f32 / CHROMA_FFT as f32;
    let classes: Vec<Option<usize>> = (0..=CHROMA_FFT / 2)
        .map(|bin| {
            let hz = bin as f32 * bin_hz;
            (CHROMA_HZ.0..=CHROMA_HZ.1).contains(&hz).then(|| {
                let midi = 69.0 + 12.0 * (hz / 440.0).log2();
                midi.round() as usize % 12
            })
        })
        .collect();
    let mut chroma = [0.0_f32; 12];
    magnitudes(signal, CHROMA_FFT, CHROMA_FFT / 2, |mags| {
        for (m, class) in mags.iter().zip(&classes) {
            if let Some(c) = class {
                chroma[*c] += m;
            }
        }
    });
    if chroma.iter().all(|&c| c == 0.0) {
        return None;
    }
    let candidates = [(MAJOR, "major"), (MINOR, "minor")];
    let (tonic, mode, r) = candidates
        .iter()
        .flat_map(|(profile, mode)| {
            (0..12).map(move |tonic| {
                let rotated: Vec<f32> = (0..12).map(|p| profile[(p + 12 - tonic) % 12]).collect();
                (tonic, *mode, correlation(&chroma, &rotated))
            })
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))?;
    Some((format!("{} {mode}", NOTES[tonic]), r.clamp(0.0, 1.0)))
}

/// Pearson correlation of two equally long series.
fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let mean = |x: &[f32]| x.iter().sum::<f32>() / x.len() as f32;
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - ma, y - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    ab / (aa * bb).sqrt().max(f32::MIN_POSITIVE)
}

/// Calls `each` with the magnitude spectrum of every full Hann-windowed frame of `n` samples, `hop` apart.
fn magnitudes(signal: &[f32], n: usize, hop: usize, mut each: impl FnMut(&[f32])) {
    let window = hann(n);
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut mags = vec![0.0; spectrum.len()];
    for frame in signal.windows(n).step_by(hop) {
        for ((x, s), w) in input.iter_mut().zip(frame).zip(&window) {
            *x = s * w;
        }
        fft.process(&mut input, &mut spectrum)
            .expect("buffer sizes match the plan");
        for (m, c) in mags.iter_mut().zip(&spectrum) {
            *m = c.norm();
        }
        each(&mags);
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;
    use crate::domain::SampleRate;

    const RATE: usize = 44_100;

    fn buffer(samples: Vec<f32>) -> AudioBuffer {
        AudioBuffer::new(SampleRate::new(RATE as u32).unwrap(), vec![samples; 2]).unwrap()
    }

    /// 10 ms decaying 1 kHz bursts at `bpm` for `seconds`.
    fn clicks(bpm: f32, seconds: usize) -> AudioBuffer {
        let period = (RATE as f32 * 60.0 / bpm) as usize;
        let samples = (0..RATE * seconds)
            .map(|i| {
                let t = (i % period) as f32 / RATE as f32;
                if t < 0.01 {
                    (TAU * 1000.0 * t).sin() * (1.0 - t / 0.01)
                } else {
                    0.0
                }
            })
            .collect();
        buffer(samples)
    }

    /// Triads given as MIDI notes, two seconds each, as sums of sines.
    fn chords(chords: &[[u8; 3]]) -> AudioBuffer {
        let samples = chords
            .iter()
            .flat_map(|chord| {
                (0..2 * RATE).map(move |i| {
                    let t = i as f32 / RATE as f32;
                    chord
                        .iter()
                        .map(|&n| {
                            let hz = 440.0 * 2f32.powf((f32::from(n) - 69.0) / 12.0);
                            0.2 * (TAU * hz * t).sin()
                        })
                        .sum::<f32>()
                })
            })
            .collect();
        buffer(samples)
    }

    fn known<T: Clone>(estimate: &Estimate<T>) -> T {
        match estimate {
            Estimate::Known(v) => v.clone(),
            Estimate::Unknown => panic!("expected a known value"),
        }
    }

    #[test]
    fn click_track_at_120_bpm_gives_120() {
        let analysis = analyze(&clicks(120.0, 10)).unwrap();
        let bpm = known(&analysis.bpm);
        assert!((bpm - 120.0).abs() <= 1.0, "{bpm}");
        assert!(analysis.bpm_confidence > 0.5, "{analysis:?}");
    }

    #[test]
    fn other_tempos_are_found_too() {
        for target in [75.0, 96.0, 140.0, 174.0] {
            let bpm = known(&analyze(&clicks(target, 12)).unwrap().bpm);
            assert!((bpm - target).abs() <= 1.0, "{target}: {bpm}");
        }
    }

    #[test]
    fn c_major_progression_gives_c_major() {
        // C - F - G - C
        let audio = chords(&[[60, 64, 67], [65, 69, 72], [67, 71, 74], [60, 64, 67]]);
        let analysis = analyze(&audio).unwrap();
        assert_eq!(known(&analysis.key), "C major");
        assert!(analysis.key_confidence > 0.5, "{analysis:?}");
    }

    #[test]
    fn a_minor_progression_gives_a_minor() {
        // Am - Dm - E - Am
        let audio = chords(&[[57, 60, 64], [62, 65, 69], [64, 68, 71], [57, 60, 64]]);
        assert_eq!(known(&analyze(&audio).unwrap().key), "A minor");
    }

    #[test]
    fn silence_and_short_files_are_unknown() {
        for audio in [buffer(vec![0.0; RATE * 10]), clicks(120.0, 3)] {
            let analysis = analyze(&audio).unwrap();
            assert_eq!(analysis.bpm, Estimate::Unknown);
            assert_eq!(analysis.key, Estimate::Unknown);
            assert_eq!(
                (analysis.bpm_confidence, analysis.key_confidence),
                (0.0, 0.0)
            );
        }
    }

    #[test]
    fn unknown_values_serialize_as_unknown() {
        let json = serde_json::to_value(analyze(&buffer(vec![0.0; RATE])).unwrap()).unwrap();
        assert_eq!(json["bpm"], "unknown");
        assert_eq!(json["key"], "unknown");
    }
}
