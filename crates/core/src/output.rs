use realfft::RealFftPlanner;
use serde::Serialize;

use crate::domain::{AudioBuffer, OutputFormat};
use crate::registry::ModelInfo;
use crate::stft::hann;

const BLOCK: usize = 4096;
/// Hann main-lobe half width in bins; leakage inside it is not real content above the cutoff.
const MAIN_LOBE_BINS: usize = 2;
/// Energy share above the model bandwidth (-50 dB) from which the source counts as wider.
const WIDE_SHARE: f64 = 1e-5;

/// What a separation writes, reported alongside the stems.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutputInfo {
    pub sample_rate: u32,
    pub channels: usize,
    pub format: OutputFormat,
    /// Set when the source holds content above what `model` separates.
    pub bandwidth_warning: Option<String>,
}

/// Describes the stems written for `source` in `format`, warning if `model` is narrower than the source.
pub fn output_info(source: &AudioBuffer, format: OutputFormat, model: &ModelInfo) -> OutputInfo {
    let bandwidth_warning = (energy_share_above(source, model.bandwidth_hz) > WIDE_SHARE).then(|| {
        format!(
            "source has content above {} Hz, which model {} does not separate; it may be missing from the stems",
            model.bandwidth_hz, model.id
        )
    });
    OutputInfo {
        sample_rate: source.sample_rate().get(),
        channels: source.num_channels(),
        format,
        bandwidth_warning,
    }
}

/// Share of the signal energy above `cutoff_hz`, from Hann-windowed blocks; 0 for silence
/// or sources shorter than one block.
fn energy_share_above(source: &AudioBuffer, cutoff_hz: u32) -> f64 {
    let rate = source.sample_rate().get() as usize;
    let first_high = (cutoff_hz as usize * BLOCK).div_ceil(rate) + MAIN_LOBE_BINS;
    let window = hann(BLOCK);
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(BLOCK);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let (mut high, mut total) = (0.0_f64, 0.0_f64);
    for block in source
        .channels()
        .iter()
        .flat_map(|c| c.as_chunks::<BLOCK>().0)
    {
        for ((x, s), w) in input.iter_mut().zip(block).zip(&window) {
            *x = s * w;
        }
        fft.process(&mut input, &mut spectrum)
            .expect("buffer sizes match the plan");
        for (bin, c) in spectrum.iter().enumerate() {
            let power = f64::from(c.norm_sqr());
            total += power;
            if bin >= first_high {
                high += power;
            }
        }
    }
    if total > 0.0 { high / total } else { 0.0 }
}
