//! Clipped peaks: runs of equal samples at the top of the waveform.

use std::collections::BTreeMap;

/// Equal samples in a row that make a flat peak.
const RUN: u32 = 3;
/// Magnitude a flat peak needs at least: -1 dBFS.
const FLOOR: f32 = 0.891_250_9;
/// Share of the file peak a flat peak needs at least.
const NEAR_PEAK: f32 = 0.99;

/// Streams planar audio and counts flat peaks; the peak of the file is only known at the
/// end, so runs are kept per magnitude until then. Runs below [`NEAR_PEAK`] of the peak so
/// far are dropped after each chunk, so memory stays bounded even for crafted float files.
#[derive(Debug, Clone)]
pub(crate) struct FlatPeakMeter {
    /// Last sample and its run length per channel.
    runs: Vec<(f32, u32)>,
    /// Runs of [`RUN`] equal samples at or above [`FLOOR`], keyed by the bits of their
    /// magnitude, which sort like the magnitude for positive floats.
    counts: BTreeMap<u32, u64>,
    peak: f32,
}

impl FlatPeakMeter {
    pub(crate) fn new(channels: usize) -> Self {
        Self {
            runs: vec![(f32::NAN, 0); channels],
            counts: BTreeMap::new(),
            peak: 0.0,
        }
    }

    pub(crate) fn push(&mut self, channels: &[Vec<f32>]) {
        for (run, channel) in self.runs.iter_mut().zip(channels) {
            for &x in channel {
                self.peak = self.peak.max(x.abs());
                *run = if x == run.0 { (x, run.1 + 1) } else { (x, 1) };
                if run.1 == RUN && x.abs() >= FLOOR {
                    *self.counts.entry(x.abs().to_bits()).or_default() += 1;
                }
            }
        }
        self.counts = self.counts.split_off(&(NEAR_PEAK * self.peak).to_bits());
    }

    /// Flat peaks within [`NEAR_PEAK`] of the highest magnitude so far.
    pub(crate) fn count(&self) -> u64 {
        self.counts.values().sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plateau_below_a_later_peak_is_not_a_flat_peak() {
        let mut meter = FlatPeakMeter::new(1);
        meter.push(&[vec![0.95; 4]]);
        assert_eq!(meter.count(), 1);
        meter.push(&[vec![0.0, 1.0, 0.0]]);
        assert_eq!(meter.count(), 0);
        assert!(meter.counts.is_empty());
    }

    #[test]
    fn plateau_split_across_chunks_counts_once() {
        let mut meter = FlatPeakMeter::new(1);
        meter.push(&[vec![0.0, -1.0, -1.0]]);
        meter.push(&[vec![-1.0, -1.0, 0.0]]);
        assert_eq!(meter.count(), 1);
    }
}
