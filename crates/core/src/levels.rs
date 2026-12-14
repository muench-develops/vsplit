//! Peak and loudness of any audio file, without a separation.

use std::path::Path;

use serde::Serialize;

use crate::audio::SourceReader;
use crate::encode::LevelMeter;
use crate::error::Result;
use crate::job::{StemLevel, dbfs_tenth};

/// Levels of a whole file, measured like [`StemLevel`] of a written stem.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileLevels {
    pub duration_s: f64,
    pub channels: usize,
    pub sample_rate: u32,
    /// See [`StemLevel::peak_dbfs`]; `None` for silence.
    pub peak_dbfs: Option<f64>,
    /// See [`StemLevel::true_peak_dbtp`]; `None` for silence.
    pub true_peak_dbtp: Option<f64>,
    /// See [`StemLevel::rms_dbfs`]; `None` for silence.
    pub rms_dbfs: Option<f64>,
    /// See [`StemLevel::loudness_lufs`]; `None` for silence and audio under 400 ms.
    pub loudness_lufs: Option<f64>,
    /// See [`StemLevel::loudness_range_lu`]; `None` for silence and audio under 3 s.
    pub loudness_range_lu: Option<f64>,
    /// See [`StemLevel::dc_offset_dbfs`]; `None` for silence.
    pub dc_offset_dbfs: Option<f64>,
    /// See [`StemLevel::flat_peaks`].
    pub flat_peaks: u64,
    /// Seconds before the first sample above -60 dBFS in any channel, to 1 ms;
    /// `duration_s` for silence.
    pub leading_silence_s: f64,
    /// Seconds after the last sample above -60 dBFS in any channel, to 1 ms;
    /// `duration_s` for silence.
    pub trailing_silence_s: f64,
    /// RMS of each channel in dBFS, to 0.1 dB; `None` for a silent channel.
    pub channel_rms_dbfs: Vec<Option<f64>>,
    /// 10th percentile of the RMS of all 50 ms blocks over all channels, to 0.1 dB, leaving
    /// out digital silence; `None` for silence.
    pub noise_floor_dbfs: Option<f64>,
    /// Mains hum frequency, 50 or 60 Hz; `None` without hum and for audio under 1 s.
    pub hum_hz: Option<u32>,
    /// Combined level of the hum at its fundamental, 2nd and 3rd harmonic, to 0.1 dB, as the
    /// peak of one sine with their power (a full-scale sine reads 0 dBFS); `None` without hum.
    pub hum_dbfs: Option<f64>,
    /// Hints when the input looks clipped, is noisy or hums, a channel is silent or the channels
    /// are unbalanced.
    pub notes: Vec<String>,
}

impl FileLevels {
    /// The noise floor, only when it is loud enough to stay audible in the stems.
    pub fn noisy_floor_dbfs(&self) -> Option<f64> {
        noisy_floor(self.noise_floor_dbfs, self.rms_dbfs)
    }
}

fn noisy_floor(floor: Option<f64>, rms: Option<f64>) -> Option<f64> {
    floor.filter(|&f| f > NOISY_DBFS && rms.is_some_and(|r| r - f >= NOISE_GAP_DB))
}

impl StemLevel {
    /// Level of a stem file already on disk through [`measure_levels`]; samples clipped
    /// when it was written are no longer known, so `clipped_samples` is 0.
    pub(crate) fn of_file(stem: String, path: &Path) -> Result<Self> {
        let level = measure_levels(path)?;
        Ok(Self {
            stem,
            peak_dbfs: level.peak_dbfs,
            true_peak_dbtp: level.true_peak_dbtp,
            clipped_samples: 0,
            rms_dbfs: level.rms_dbfs,
            loudness_lufs: level.loudness_lufs,
            loudness_range_lu: level.loudness_range_lu,
            dc_offset_dbfs: level.dc_offset_dbfs,
            flat_peaks: level.flat_peaks,
            gain_db: None,
        })
    }
}

/// Magnitude a sample needs to end edge silence: -60 dBFS.
const SILENCE: f32 = 0.001;

/// Channel level difference from which a file counts as unbalanced.
const IMBALANCE_DB: f64 = 10.0;

/// Noise floor above which, at least [`NOISE_GAP_DB`] below the RMS, the input counts as noisy:
/// clean recordings sit well below -60 dBFS in their pauses, so hiss above -50 dBFS is audible
/// once a stem is soloed.
const NOISY_DBFS: f64 = -50.0;
/// A dense mix without pauses has a floor close to its RMS; only a wide gap means real pauses.
const NOISE_GAP_DB: f64 = 30.0;

/// Quietest noise floor told apart, in tenths of a dB; quieter blocks share the first bin.
const FLOOR_MIN_TENTHS: i32 = -1_600;
/// Bins from -160 dBFS up to +10 dBFS in 0.1 dB steps; louder blocks share the last bin.
const FLOOR_BINS: usize = 1_701;

/// Mains frequencies told apart.
const MAINS_HZ: [u32; 2] = [50, 60];
/// Harmonics measured per mains frequency.
const HUM_HARMONICS: u32 = 3;
/// Distance of the neighbour lines a hum line is compared with.
const HUM_NEIGHBOUR_HZ: u32 = 5;
/// Margin of the fundamental over its neighbour lines from which it counts as hum.
const HUM_MARGIN_DB: f64 = 20.0;
/// Quietest hum reported; below it rounding noise can look like a line.
const HUM_MIN_DBFS: f64 = -90.0;

/// Streams `path` once, so memory use does not grow with the length of the audio.
pub fn measure_levels(path: &Path) -> Result<FileLevels> {
    let mut reader = SourceReader::open(path)?;
    let rate = reader.sample_rate.get();
    let mut meter = LevelMeter::new(rate, reader.channels);
    let mut frames = 0_u64;
    // First and last frame above SILENCE.
    let mut loud: Option<(u64, u64)> = None;
    let mut sum_squares = vec![0.0_f64; reader.channels];
    let mut floor = NoiseFloor::new(rate, reader.channels);
    let mut hum = Hum::new(rate, reader.channels);
    while let Some(chunk) = reader.next_chunk()? {
        let above = |x: &f32| x.abs() > SILENCE;
        let first = chunk.iter().filter_map(|c| c.iter().position(above)).min();
        let last = chunk.iter().filter_map(|c| c.iter().rposition(above)).max();
        if let (Some(first), Some(last)) = (first, last) {
            loud = Some((
                loud.map_or(frames + first as u64, |(f, _)| f),
                frames + last as u64,
            ));
        }
        for (sum, channel) in sum_squares.iter_mut().zip(&chunk) {
            *sum += channel.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>();
        }
        frames += chunk.first().map_or(0, Vec::len) as u64;
        floor.push(&chunk);
        hum.push(&chunk);
        meter.push(&chunk, None);
    }
    let noise_floor_dbfs = floor.dbfs();
    let (hum_hz, hum_dbfs) = hum.found().unzip();
    let level = StemLevel::new(String::new(), meter.level());
    let duration_s = frames as f64 / f64::from(rate);
    let seconds = |n: u64| (n as f64 * 1000.0 / f64::from(rate)).round() / 1000.0;
    let (leading_silence_s, trailing_silence_s) = loud
        .map_or((duration_s, duration_s), |(f, l)| {
            (seconds(f), seconds(frames.saturating_sub(l + 1)))
        });
    let channel_rms_dbfs: Vec<Option<f64>> = sum_squares
        .iter()
        .map(|&sum| dbfs_tenth((sum / frames.max(1) as f64).sqrt()))
        .collect();
    let mut notes: Vec<String> = (level.flat_peaks > 0)
        .then(|| {
            format!(
                "{} flat peaks: the input looks clipped, so the separation can show artifacts",
                level.flat_peaks
            )
        })
        .into_iter()
        .collect();
    if let Some(floor) = noisy_floor(noise_floor_dbfs, level.rms_dbfs) {
        notes.push(format!(
            "noise floor at {floor:.1} dBFS: hiss or hum in the input can remain in the stems"
        ));
    }
    if let (Some(hz), Some(db)) = (hum_hz, hum_dbfs) {
        notes.push(format!(
            "hum at {hz} Hz ({db:.1} dBFS): it can remain as a steady tone in the bass or other stem"
        ));
    }
    notes.extend(channel_notes(&channel_rms_dbfs));
    Ok(FileLevels {
        duration_s,
        channels: reader.channels,
        sample_rate: rate,
        peak_dbfs: level.peak_dbfs,
        true_peak_dbtp: level.true_peak_dbtp,
        rms_dbfs: level.rms_dbfs,
        loudness_lufs: level.loudness_lufs,
        loudness_range_lu: level.loudness_range_lu,
        dc_offset_dbfs: level.dc_offset_dbfs,
        flat_peaks: level.flat_peaks,
        leading_silence_s,
        trailing_silence_s,
        channel_rms_dbfs,
        noise_floor_dbfs,
        hum_hz,
        hum_dbfs,
        notes,
    })
}

/// Histogram of the RMS of 50 ms blocks in 0.1 dB bins, so memory stays fixed.
struct NoiseFloor {
    channels: usize,
    block: usize,
    filled: usize,
    sum: f64,
    peak: f32,
    bins: Vec<u64>,
}

impl NoiseFloor {
    fn new(rate: u32, channels: usize) -> Self {
        Self {
            channels,
            block: (rate as usize / 20).max(1),
            filled: 0,
            sum: 0.0,
            peak: 0.0,
            bins: vec![0; FLOOR_BINS],
        }
    }

    fn push(&mut self, chunk: &[Vec<f32>]) {
        for frame in 0..chunk.first().map_or(0, Vec::len) {
            for channel in chunk {
                let x = channel[frame];
                self.sum += f64::from(x).powi(2);
                self.peak = self.peak.max(x.abs());
            }
            self.filled += 1;
            if self.filled == self.block {
                self.end_block();
            }
        }
    }

    /// Counts the block unless it is digital silence.
    fn end_block(&mut self) {
        if self.peak > 0.0 {
            let db = 10.0 * (self.sum / (self.filled * self.channels) as f64).log10();
            let max = FLOOR_MIN_TENTHS + FLOOR_BINS as i32 - 1;
            let tenths = ((db * 10.0).round() as i32).clamp(FLOOR_MIN_TENTHS, max);
            self.bins[(tenths - FLOOR_MIN_TENTHS) as usize] += 1;
        }
        self.filled = 0;
        self.sum = 0.0;
        self.peak = 0.0;
    }

    /// 10th percentile of the counted blocks, including a final partial block.
    fn dbfs(mut self) -> Option<f64> {
        if self.filled > 0 {
            self.end_block();
        }
        let total: u64 = self.bins.iter().sum();
        let rank = (total.checked_sub(1)? as f64 * 0.1).round() as u64;
        let mut below = 0;
        let bin = self.bins.iter().position(|&n| {
            below += n;
            below > rank
        })?;
        Some(f64::from(FLOOR_MIN_TENTHS + bin as i32) / 10.0)
    }
}

/// Goertzel filters over Hann-windowed 1 s blocks, so the lines are 1 Hz apart and memory stays
/// fixed; a final partial block is left out.
struct Hum {
    block: usize,
    filled: usize,
    blocks: u64,
    /// Goertzel coefficient per line: for each mains frequency and harmonic the line, then the
    /// neighbours 5 Hz below and above.
    coefficients: Vec<f64>,
    /// Goertzel state (s1, s2) per channel and line.
    state: Vec<Vec<(f64, f64)>>,
    /// Sum over blocks and channels of the squared sine amplitude per line.
    power: Vec<f64>,
}

impl Hum {
    fn new(rate: u32, channels: usize) -> Self {
        let block = rate as usize;
        let coefficients: Vec<f64> = MAINS_HZ
            .iter()
            .flat_map(|&hz| (1..=HUM_HARMONICS).map(move |k| k * hz))
            .flat_map(|hz| [hz, hz - HUM_NEIGHBOUR_HZ, hz + HUM_NEIGHBOUR_HZ])
            .map(|hz| 2.0 * (std::f64::consts::TAU * f64::from(hz) / block as f64).cos())
            .collect();
        Self {
            block,
            filled: 0,
            blocks: 0,
            state: vec![vec![(0.0, 0.0); coefficients.len()]; channels],
            power: vec![0.0; coefficients.len()],
            coefficients,
        }
    }

    fn push(&mut self, chunk: &[Vec<f32>]) {
        for frame in 0..chunk.first().map_or(0, Vec::len) {
            let phase = std::f64::consts::TAU * self.filled as f64 / self.block as f64;
            let window = 0.5 - 0.5 * phase.cos();
            for (channel, state) in chunk.iter().zip(&mut self.state) {
                let x = f64::from(channel[frame]) * window;
                for ((s1, s2), c) in state.iter_mut().zip(&self.coefficients) {
                    (*s1, *s2) = (x + c * *s1 - *s2, *s1);
                }
            }
            self.filled += 1;
            if self.filled == self.block {
                self.end_block();
            }
        }
    }

    fn end_block(&mut self) {
        // A Hann window sums to half the block, so a sine of amplitude A gives |X| = A * N / 4.
        let scale = (4.0 / self.block as f64).powi(2);
        for state in &mut self.state {
            for (((s1, s2), power), c) in state
                .iter_mut()
                .zip(&mut self.power)
                .zip(&self.coefficients)
            {
                *power += (*s1 * *s1 + *s2 * *s2 - c * *s1 * *s2) * scale;
                (*s1, *s2) = (0.0, 0.0);
            }
        }
        self.filled = 0;
        self.blocks += 1;
    }

    /// The louder mains frequency whose fundamental stands [`HUM_MARGIN_DB`] above its
    /// neighbours, with the level of its lines in dBFS.
    fn found(self) -> Option<(u32, f64)> {
        let count = self.blocks * self.state.len() as u64;
        if count == 0 {
            return None;
        }
        MAINS_HZ
            .iter()
            .zip(self.power.chunks(3 * HUM_HARMONICS as usize))
            .filter_map(|(&hz, power)| {
                // Only the fundamental is tested, as overtones of a bass note can hit the other lines.
                let margin = 10.0 * (2.0 * power[0] / (power[1] + power[2])).log10();
                let line: f64 = power.iter().step_by(3).sum();
                let db = 10.0 * (line / count as f64).log10();
                (db >= HUM_MIN_DBFS && margin >= HUM_MARGIN_DB).then_some((hz, db))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(hz, db)| (hz, (db * 10.0).round() / 10.0))
    }
}

/// Hints for silent channels and for audible channels at least [`IMBALANCE_DB`] apart.
fn channel_notes(rms: &[Option<f64>]) -> Vec<String> {
    if rms.len() < 2 || rms.iter().all(Option::is_none) {
        return Vec::new();
    }
    let mut notes: Vec<String> = rms
        .iter()
        .enumerate()
        .filter(|(_, db)| db.is_none())
        .map(|(c, _)| {
            format!(
                "channel {} is silent: the stems will be one-sided, check the routing",
                c + 1
            )
        })
        .collect();
    let audible = rms.iter().flatten();
    let spread =
        audible.clone().fold(f64::MIN, |m, &x| m.max(x)) - audible.fold(f64::MAX, |m, &x| m.min(x));
    if spread >= IMBALANCE_DB {
        notes.push(format!(
            "channel levels differ by {spread:.1} dB: the stereo imbalance carries over into the stems"
        ));
    }
    notes
}
