//! Integrated loudness after ITU-R BS.1770-4 and loudness range after EBU Tech 3342.

/// Width of a histogram bin in LU; blocks are gated per bin, so the result is exact up to
/// blocks within one bin of the relative gate.
const BIN_LU: f64 = 0.1;
/// Bins from the -70 LUFS absolute gate up to +30 LUFS; louder blocks share the last bin.
const BINS: usize = 1_000;
/// 100 ms steps in a 3 s short-term window (EBU Tech 3342).
const SHORT_STEPS: usize = 30;

/// Streams planar audio and reports its integrated loudness in LUFS and its loudness range
/// in LU, in memory that does not grow with the length of the audio.
///
/// shortcut: every channel is weighted 1.0, which is right for mono and stereo only;
/// surround stems would need the 1.41 weights of the standard.
#[derive(Debug, Clone)]
pub(crate) struct LoudnessMeter {
    filters: Vec<[Biquad; 2]>,
    /// Frames per 100 ms step; a 400 ms gating block is four steps (75 % overlap).
    step: usize,
    filled: usize,
    sum: f64,
    /// Mean square of the last steps, summed over the channels; a ring indexed by `steps`.
    recent: [f64; SHORT_STEPS],
    steps: usize,
    /// Number and summed power of the 400 ms blocks above the absolute gate, by loudness.
    bins: Vec<(u64, f64)>,
    /// The same for the 3 s short-term windows.
    short_bins: Vec<(u64, f64)>,
}

impl LoudnessMeter {
    pub(crate) fn new(rate: u32, channels: usize) -> Self {
        let rate = f64::from(rate);
        Self {
            filters: vec![[Biquad::high_shelf(rate), Biquad::high_pass(rate)]; channels],
            step: (rate / 10.0).round().max(1.0) as usize,
            filled: 0,
            sum: 0.0,
            recent: [0.0; SHORT_STEPS],
            steps: 0,
            bins: vec![(0, 0.0); BINS],
            short_bins: vec![(0, 0.0); BINS],
        }
    }

    /// Adds planar `channels` of equal length.
    pub(crate) fn push<C: AsRef<[f32]>>(&mut self, channels: &[C]) {
        for frame in 0..channels.first().map_or(0, |c| c.as_ref().len()) {
            for (channel, [shelf, pass]) in channels.iter().zip(&mut self.filters) {
                let y = pass.run(shelf.run(f64::from(channel.as_ref()[frame])));
                self.sum += y * y;
            }
            self.filled += 1;
            if self.filled == self.step {
                self.end_step();
            }
        }
    }

    fn end_step(&mut self) {
        self.recent[self.steps % SHORT_STEPS] = self.sum / self.step as f64;
        self.steps += 1;
        self.filled = 0;
        self.sum = 0.0;
        if self.steps >= 4 {
            let block = self.mean_of_last(4);
            add(&mut self.bins, block);
        }
        if self.steps >= SHORT_STEPS {
            let window = self.mean_of_last(SHORT_STEPS);
            add(&mut self.short_bins, window);
        }
    }

    fn mean_of_last(&self, steps: usize) -> f64 {
        (self.steps - steps..self.steps)
            .map(|step| self.recent[step % SHORT_STEPS])
            .sum::<f64>()
            / steps as f64
    }

    /// Loudness of the last full 400 ms block in LUFS (EBU Tech 3341 momentary loudness);
    /// `None` before 400 ms and at or under -70 LUFS.
    pub(crate) fn momentary_lufs(&self) -> Option<f64> {
        self.recent_lufs(4)
    }

    /// Loudness of the last full 3 s window in LUFS (short-term loudness); `None` before 3 s
    /// and at or under -70 LUFS.
    pub(crate) fn short_term_lufs(&self) -> Option<f64> {
        self.recent_lufs(SHORT_STEPS)
    }

    fn recent_lufs(&self, steps: usize) -> Option<f64> {
        let mean = (self.steps >= steps).then(|| self.mean_of_last(steps))?;
        (mean > power(-70.0) && mean.is_finite()).then(|| lufs(mean))
    }

    /// Gated loudness of everything pushed; `None` without a single block above -70 LUFS.
    pub(crate) fn integrated_lufs(&self) -> Option<f64> {
        let mean = |bins: &mut dyn Iterator<Item = &(u64, f64)>| {
            let (count, sum) = bins.fold((0, 0.0), |(c, s), &(n, p)| (c + n, s + p));
            (count > 0).then(|| sum / count as f64)
        };
        // Relative gate: 10 LU below the loudness of the blocks above the absolute gate.
        let relative = mean(&mut self.bins.iter())? / 10.0;
        mean(
            &mut self
                .bins
                .iter()
                .filter(|(n, p)| *n > 0 && p / *n as f64 > relative),
        )
        .map(lufs)
    }

    /// Loudness range in LU rounded to 0.1 LU: spread between the 10th and the 95th
    /// percentile of the short-term loudness, gated at -70 LUFS and 20 LU below the mean
    /// (EBU Tech 3342). `None` under 3 s and without a window above -70 LUFS.
    pub(crate) fn loudness_range_lu(&self) -> Option<f64> {
        let (count, sum) = self
            .short_bins
            .iter()
            .fold((0, 0.0), |(c, s), &(n, p)| (c + n, s + p));
        if count == 0 {
            return None;
        }
        let relative = sum / count as f64 / 100.0; // -20 LU
        let gated: Vec<(usize, u64)> = self
            .short_bins
            .iter()
            .enumerate()
            .filter(|(_, (n, p))| *n > 0 && p / *n as f64 > relative)
            .map(|(bin, &(n, _))| (bin, n))
            .collect();
        let total: u64 = gated.iter().map(|&(_, n)| n).sum();
        let percentile = |q: f64| {
            let rank = ((total - 1) as f64 * q).round() as u64;
            let mut below = 0;
            gated
                .iter()
                .find(|&&(_, n)| {
                    below += n;
                    below > rank
                })
                .map(|&(bin, _)| bin)
        };
        let bins = percentile(0.95)? - percentile(0.10)?;
        Some((bins as f64 * BIN_LU * 10.0).round() / 10.0)
    }
}

/// Counts a block or window of mean square `block` in its loudness bin, if above -70 LUFS.
fn add(bins: &mut [(u64, f64)], block: f64) {
    if block > power(-70.0) {
        let bin = (((lufs(block) + 70.0) / BIN_LU) as usize).min(BINS - 1);
        bins[bin].0 += 1;
        bins[bin].1 += block;
    }
}

fn lufs(power: f64) -> f64 {
    -0.691 + 10.0 * power.log10()
}

fn power(lufs: f64) -> f64 {
    10f64.powf((lufs + 0.691) / 10.0)
}

/// Second-order filter in transposed direct form II; the K-weighting coefficients are
/// derived for any sample rate from the analog prototypes, as libebur128 does.
#[derive(Debug, Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    /// Stage 1: +4 dB shelf modelling the acoustic effect of the head.
    fn high_shelf(rate: f64) -> Self {
        let (f0, gain_db, q) = (
            1_681.974_450_955_533,
            3.999_843_853_973_347,
            0.707_175_236_955_419_6,
        );
        let k = (std::f64::consts::PI * f0 / rate).tan();
        let vh = 10f64.powf(gain_db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [
                (vh + vb * k / q + k * k) / a0,
                2.0 * (k * k - vh) / a0,
                (vh - vb * k / q + k * k) / a0,
            ],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            z: [0.0; 2],
        }
    }

    /// Stage 2: RLB high-pass at about 38 Hz.
    fn high_pass(rate: f64) -> Self {
        let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
        let k = (std::f64::consts::PI * f0 / rate).tan();
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [1.0, -2.0, 1.0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            z: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::LoudnessMeter;

    fn sine(rate: u32, seconds: f32) -> Vec<f32> {
        let frames = (rate as f32 * seconds) as usize;
        (0..frames)
            .map(|i| (std::f32::consts::TAU * 997.0 * i as f32 / rate as f32).sin())
            .collect()
    }

    fn measure(rate: u32, channels: &[Vec<f32>]) -> Option<f64> {
        let mut meter = LoudnessMeter::new(rate, channels.len());
        // Uneven pushes, as the writer gets them chunk by chunk.
        let frames = channels[0].len();
        let mut start = 0;
        while start < frames {
            let end = (start + 4_321).min(frames);
            let chunk: Vec<Vec<f32>> = channels.iter().map(|c| c[start..end].to_vec()).collect();
            meter.push(&chunk);
            start = end;
        }
        meter.integrated_lufs()
    }

    #[test]
    fn full_scale_997_hz_sine_reads_0_lufs_in_both_channels_and_minus_3_in_one() {
        for rate in [48_000, 44_100] {
            let tone = sine(rate, 5.0);
            let both = measure(rate, &[tone.clone(), tone.clone()]).unwrap();
            assert!(both.abs() < 0.1, "{rate} Hz: {both}");
            let one = measure(rate, &[tone.clone(), vec![0.0; tone.len()]]).unwrap();
            assert!((one + 3.01).abs() < 0.1, "{rate} Hz: {one}");
        }
    }

    #[test]
    fn quiet_part_below_the_relative_gate_does_not_lower_the_reading() {
        let rate = 48_000;
        let mut tone = sine(rate, 20.0);
        tone.extend(sine(rate, 5.0).iter().map(|x| x * 0.01)); // -40 dB
        let lufs = measure(rate, &[tone.clone(), tone]).unwrap();
        assert!(lufs.abs() < 0.1, "{lufs}");
    }

    #[test]
    fn infinite_samples_of_a_hostile_float_file_give_no_range_instead_of_a_panic() {
        let rate = 48_000;
        let mut meter = LoudnessMeter::new(rate, 1);
        meter.push(&[vec![f32::INFINITY; 4 * rate as usize]]);
        assert_eq!(meter.loudness_range_lu(), None);
    }

    #[test]
    fn silence_and_audio_under_the_absolute_gate_have_no_loudness() {
        let rate = 48_000;
        assert_eq!(measure(rate, &[vec![0.0; 96_000]]), None);
        let faint: Vec<f32> = sine(rate, 2.0).iter().map(|x| x * 1e-4).collect(); // -80 dB
        assert_eq!(measure(rate, &[faint]), None);
        assert_eq!(
            measure(rate, &[sine(rate, 0.3)]),
            None,
            "shorter than one block"
        );
    }
}
