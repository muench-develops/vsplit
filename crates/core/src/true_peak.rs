//! True peak after ITU-R BS.1770-4 Annex 2: the peak of the signal oversampled four times.

/// Samples each value between two samples is interpolated from.
const TAPS: usize = 16;
/// Values computed between two samples; with the sample itself four times oversampling.
const PHASES: usize = 3;

/// Streams planar audio and reports its true peak, in memory that does not grow with the
/// length of the audio. Interpolates with a Hann-windowed sinc instead of the example
/// filter printed in the standard; the tests pin its error at a quarter of the rate.
#[derive(Debug, Clone)]
pub(crate) struct TruePeakMeter {
    /// Coefficients for the points 1/4, 2/4 and 3/4 of the way between the two middle
    /// samples of `history`.
    phases: [[f32; TAPS]; PHASES],
    /// The last [`TAPS`] samples of each channel.
    history: Vec<[f32; TAPS]>,
    peak: f32,
}

impl TruePeakMeter {
    pub(crate) fn new(channels: usize) -> Self {
        Self {
            phases: std::array::from_fn(|p| coefficients((p + 1) as f64 / 4.0)),
            history: vec![[0.0; TAPS]; channels],
            peak: 0.0,
        }
    }

    /// Adds planar `channels` of equal length.
    pub(crate) fn push(&mut self, channels: &[Vec<f32>]) {
        for (channel, history) in channels.iter().zip(&mut self.history) {
            for &x in channel {
                self.peak = self.peak.max(x.abs());
                history.copy_within(1.., 0);
                history[TAPS - 1] = x;
                for phase in &self.phases {
                    let y: f32 = phase.iter().zip(history.iter()).map(|(h, s)| h * s).sum();
                    self.peak = self.peak.max(y.abs());
                }
            }
        }
    }

    /// Highest absolute value of the oversampled signal pushed so far, including the
    /// values after the last sample, which need samples that never come.
    pub(crate) fn peak(&self) -> f32 {
        let mut tail = self.clone();
        tail.push(&vec![vec![0.0; TAPS / 2]; self.history.len()]);
        tail.peak
    }
}

/// Windowed-sinc coefficients for the point `fraction` of the way from sample
/// `TAPS / 2 - 1` to sample `TAPS / 2`, scaled to a gain of 1 at 0 Hz.
fn coefficients(fraction: f64) -> [f32; TAPS] {
    let half = (TAPS / 2) as f64;
    let at = |k: usize| {
        let d = half - 1.0 + fraction - k as f64;
        let x = std::f64::consts::PI * d;
        let hann = 0.5 * (1.0 + (x / half).cos());
        x.sin() / x * hann
    };
    let sum: f64 = (0..TAPS).map(at).sum();
    std::array::from_fn(|k| (at(k) / sum) as f32)
}

#[cfg(test)]
mod tests {
    use super::TruePeakMeter;

    /// Sine at a quarter of the sample rate, shifted by 45°: every sample is ±0.7071, the
    /// peaks of 1.0 fall halfway between two samples. Faded in and out over 1 000 samples,
    /// as an abrupt start or end overshoots in any band-limited reconstruction.
    fn quarter_rate_sine(frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                let fade = (i.min(frames - 1 - i) as f32 / 1_000.0).min(1.0);
                [1.0, 1.0, -1.0, -1.0][i % 4] * std::f32::consts::FRAC_1_SQRT_2 * fade
            })
            .collect()
    }

    fn dbtp(channels: &[Vec<f32>]) -> f64 {
        let mut meter = TruePeakMeter::new(channels.len());
        for start in (0..channels[0].len()).step_by(1_000) {
            let chunk: Vec<Vec<f32>> = channels
                .iter()
                .map(|c| c[start..(start + 1_000).min(c.len())].to_vec())
                .collect();
            meter.push(&chunk);
        }
        20.0 * f64::from(meter.peak()).log10()
    }

    #[test]
    fn finds_the_peak_between_two_samples() {
        // The rate does not change the samples of a quarter-rate sine; 48 kHz and 44.1 kHz
        // differ only in length here.
        for frames in [48_000, 44_100] {
            let tone = quarter_rate_sine(frames);
            let sample_peak =
                20.0 * f64::from(tone.iter().fold(0f32, |m, x| m.max(x.abs()))).log10();
            assert!((sample_peak + 3.01).abs() < 0.01, "{sample_peak}");
            let true_peak = dbtp(&[vec![0.0; frames], tone]);
            assert!(true_peak.abs() < 0.1, "{frames}: {true_peak}");
        }
    }

    #[test]
    fn never_reads_below_the_sample_peak() {
        let mut click = vec![0.0; 100];
        click[99] = -0.5; // last sample: no later samples to interpolate with
        assert!((dbtp(&[click]) + 6.02).abs() < 0.01);
        assert_eq!(TruePeakMeter::new(1).peak(), 0.0);
    }
}
