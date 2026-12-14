//! Energy per octave band of a file, to spot bleed such as bass rumble in a vocal stem.

use std::path::Path;

use realfft::RealFftPlanner;
use serde::Serialize;

use crate::audio::SourceReader;
use crate::bleed::extend_mono;
use crate::error::Result;
use crate::stft::hann;

/// ~5 Hz bins at 44.1 kHz, fine enough for the 22-44 Hz band.
const N_FFT: usize = 8192;
const HOP: usize = N_FFT / 2;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Band {
    pub low_hz: f64,
    /// Upper edge, clamped to the Nyquist frequency.
    pub high_hz: f64,
    /// Share of the summed band energy in dB (all bands add up to 0 dB);
    /// `None` if the band (or the whole file) is silent.
    pub energy_db: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BandEnergy {
    pub bands: Vec<Band>,
}

/// Streams `path`, sums its channels to mono and adds up the Hann-windowed power
/// spectrum per octave band (centres 1 kHz * 2^n, 31.25 Hz to 16 kHz); bands starting
/// at or above Nyquist are left out.
pub fn band_energy(path: &Path) -> Result<BandEnergy> {
    let (power, rate) = power_spectrum(path)?;
    Ok(BandEnergy {
        bands: octave_bands(&power, rate),
    })
}

/// Below this, content is missing that a full-band source has (MP3 at low bit rates
/// cuts at 16 kHz).
const FULL_BAND_HZ: f64 = 19_000.0;
/// Bins more than this far below the loudest bin count as empty.
const CUTOFF_RANGE_DB: f64 = 60.0;
const BAND_LIMITED: &str = "the source is band limited (e.g. lossy coded or resampled from a low sample rate), so stems cannot recover anything above";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cutoff {
    /// Highest frequency whose summed power is at most 60 dB below the loudest bin,
    /// rounded to 10 Hz; `None` if the file is silent.
    pub cutoff_hz: Option<f64>,
    pub nyquist_hz: f64,
    pub notes: Vec<String>,
}

/// Streams `path` with the same mono Hann FFT as [`band_energy`] and finds the
/// highest frequency that still carries content (the effective bandwidth).
pub fn spectral_cutoff(path: &Path) -> Result<Cutoff> {
    let (power, rate) = power_spectrum(path)?;
    let nyquist_hz = rate / 2.0;
    let loudest = power.iter().copied().fold(0.0, f64::max);
    let floor = loudest * 10f64.powf(-CUTOFF_RANGE_DB / 10.0);
    let cutoff_hz = power
        .iter()
        .rposition(|&p| p >= floor)
        .filter(|_| loudest > 0.0)
        .map(|k| (k as f64 * rate / N_FFT as f64 / 10.0).round() * 10.0);
    let notes = cutoff_hz
        .filter(|&hz| hz < FULL_BAND_HZ)
        .map(|hz| format!("content ends at {hz} Hz: {BAND_LIMITED}"))
        .into_iter()
        .collect();
    Ok(Cutoff {
        cutoff_hz,
        nyquist_hz,
        notes,
    })
}

/// Hann-windowed power per FFT bin of the mono sum, added up over all frames, and the
/// sample rate.
fn power_spectrum(path: &Path) -> Result<(Vec<f64>, f64)> {
    let mut reader = SourceReader::open(path)?;
    let rate = f64::from(reader.sample_rate.get());
    let window = hann(N_FFT);
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N_FFT);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut power = vec![0.0_f64; spectrum.len()];
    let mut add_frame = |frame: &[f32]| {
        for ((x, s), w) in input.iter_mut().zip(frame).zip(&window) {
            *x = s * w;
        }
        fft.process(&mut input, &mut spectrum)
            .expect("buffer sizes match the plan");
        for (p, bin) in power.iter_mut().zip(&spectrum) {
            *p += f64::from(bin.norm_sqr());
        }
    };
    let mut mono = Vec::new();
    let mut frames = 0;
    while let Some(chunk) = reader.next_chunk()? {
        extend_mono(&mut mono, &chunk);
        while mono.len() >= N_FFT {
            add_frame(&mono[..N_FFT]);
            mono.drain(..HOP);
            frames += 1;
        }
    }
    // Zero padding cuts the signal hard, so only files shorter than a frame get it.
    if frames == 0 && !mono.is_empty() {
        mono.resize(N_FFT, 0.0);
        add_frame(&mono);
    }
    Ok((power, rate))
}

fn octave_bands(power: &[f64], rate: f64) -> Vec<Band> {
    let nyquist = rate / 2.0;
    let bin_hz = rate / N_FFT as f64;
    let edges: Vec<(f64, f64)> = (-5..=4)
        .map(|n| 1000.0 * 2f64.powi(n))
        .map(|centre| (centre / 2f64.sqrt(), centre * 2f64.sqrt()))
        .filter(|&(low, _)| low < nyquist)
        .collect();
    let energies: Vec<f64> = edges
        .iter()
        .map(|&(low, high)| {
            power
                .iter()
                .enumerate()
                .filter(|&(k, _)| (low..high).contains(&(k as f64 * bin_hz)))
                .map(|(_, p)| p)
                .sum()
        })
        .collect();
    let total: f64 = energies.iter().sum();
    edges
        .iter()
        .zip(energies)
        .map(|(&(low, high), energy)| Band {
            low_hz: round(low, 10.0),
            high_hz: round(high.min(nyquist), 10.0),
            energy_db: (energy > 0.0).then(|| round(10.0 * (energy / total).log10(), 100.0)),
        })
        .collect()
}

fn round(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale
}
