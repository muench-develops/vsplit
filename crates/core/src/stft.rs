//! Short-time Fourier transform with a periodic Hann window.
//!
//! The signal is zero-padded by `n_fft / 2` on both sides so frame `t` is centred on
//! sample `t * hop`. The inverse uses weighted overlap-add normalised by the summed
//! squared window, which reconstructs the input exactly up to float rounding.

use std::f32::consts::TAU;

use realfft::RealFftPlanner;
use realfft::num_complex::Complex32;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// STFT frame size and hop, read from the model manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StftParams {
    pub n_fft: usize,
    pub hop: usize,
}

impl StftParams {
    pub(crate) fn check(self) -> Result<()> {
        if self.n_fft == 0 || !self.n_fft.is_multiple_of(2) {
            return Err(Error::InvalidStft("n_fft must be even and > 0".into()));
        }
        // Larger hops leave samples where the squared window sums to ~0.
        if self.hop == 0 || self.hop > self.n_fft / 2 {
            return Err(Error::InvalidStft("hop must be in 1..=n_fft/2".into()));
        }
        Ok(())
    }

    fn bins(self) -> usize {
        self.n_fft / 2 + 1
    }
}

/// Spectrogram frames, each with `n_fft / 2 + 1` complex bins.
pub fn stft(signal: &[f32], params: StftParams) -> Result<Vec<Vec<Complex32>>> {
    params.check()?;
    let (n_fft, hop) = (params.n_fft, params.hop);
    let frame_count = 1 + signal.len().div_ceil(hop);
    let mut padded = vec![0.0; (frame_count - 1) * hop + n_fft];
    padded[n_fft / 2..n_fft / 2 + signal.len()].copy_from_slice(signal);

    let window = hann(n_fft);
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n_fft);
    let mut input = fft.make_input_vec();
    Ok((0..frame_count)
        .map(|t| {
            for ((x, s), w) in input.iter_mut().zip(&padded[t * hop..]).zip(&window) {
                *x = s * w;
            }
            let mut spectrum = fft.make_output_vec();
            fft.process(&mut input, &mut spectrum)
                .expect("buffer sizes match the plan");
            spectrum
        })
        .collect())
}

/// Inverse of [`stft`]; returns exactly `len` samples.
pub fn istft(frames: &[Vec<Complex32>], params: StftParams, len: usize) -> Result<Vec<f32>> {
    params.check()?;
    if frames.iter().any(|f| f.len() != params.bins()) {
        return Err(Error::InvalidStft(format!(
            "every frame needs {} bins",
            params.bins()
        )));
    }
    let (n_fft, hop) = (params.n_fft, params.hop);
    let total = (frames.len().saturating_sub(1) * hop + n_fft).max(len + n_fft);
    let mut out = vec![0.0; total];
    let mut weight = vec![0.0; total];

    let window = hann(n_fft);
    let ifft = RealFftPlanner::<f32>::new().plan_fft_inverse(n_fft);
    let mut spectrum = ifft.make_input_vec();
    let mut time = ifft.make_output_vec();
    let scale = 1.0 / n_fft as f32;
    for (t, frame) in frames.iter().enumerate() {
        spectrum.copy_from_slice(frame);
        // realfft requires purely real DC and Nyquist bins.
        spectrum[0].im = 0.0;
        spectrum[n_fft / 2].im = 0.0;
        ifft.process(&mut spectrum, &mut time)
            .expect("buffer sizes match the plan");
        let start = t * hop;
        for (i, (x, w)) in time.iter().zip(&window).enumerate() {
            out[start + i] += x * scale * w;
            weight[start + i] += w * w;
        }
    }

    Ok(out[n_fft / 2..n_fft / 2 + len]
        .iter()
        .zip(&weight[n_fft / 2..])
        .map(|(x, w)| if *w > 1e-8 { x / w } else { 0.0 })
        .collect())
}

pub(crate) fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos())
        .collect()
}
