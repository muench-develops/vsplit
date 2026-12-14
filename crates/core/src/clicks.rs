//! Finds short clicks and jumps in a file (e.g. at block borders of a separated stem), without a model.

use std::path::Path;

use serde::Serialize;

use crate::audio::SourceReader;
use crate::error::{Error, Result};

const MAX_LISTED_CLICKS: usize = 1_000;
/// Hits closer than this to the first hit of a click belong to that click.
const MERGE_S: f64 = 0.02;
/// Lowest median step a sample is compared with, so the start of a sound after silence
/// only counts if it jumps by more than the threshold above about -60 dBFS.
const MEDIAN_FLOOR: f32 = 1e-3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClickOptions {
    /// A sample step this far above the median step of its window is a click (6 to 60, default 20 dB).
    pub threshold_db: f64,
    /// Length of the window the median step is taken over (1 to 100, default 10 ms).
    pub window_ms: f64,
}

impl Default for ClickOptions {
    fn default() -> Self {
        Self {
            threshold_db: 20.0,
            window_ms: 10.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Click {
    /// Time of the strongest step of the click, rounded to 0.1 ms.
    pub time_s: f64,
    /// How far that step lies above the median step of its window, rounded to 0.1 dB.
    pub strength_db: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClickReport {
    /// The first 1000 clicks in time order.
    pub clicks: Vec<Click>,
    /// Number of all clicks found.
    pub count: usize,
}

/// Streams `path` over all channels: each sample step (first difference) is compared with
/// the median step of its window; hits closer than 20 ms are merged into one click.
pub fn detect_clicks(path: &Path, options: &ClickOptions) -> Result<ClickReport> {
    if !(6.0..=60.0).contains(&options.threshold_db) {
        return Err(Error::InvalidParameter(format!(
            "threshold_db must be 6..=60, got {}",
            options.threshold_db
        )));
    }
    if !(1.0..=100.0).contains(&options.window_ms) {
        return Err(Error::InvalidParameter(format!(
            "window_ms must be 1..=100, got {}",
            options.window_ms
        )));
    }
    let mut reader = SourceReader::open(path)?;
    let rate = f64::from(reader.sample_rate.get());
    let window = ((options.window_ms * rate / 1000.0).round() as usize).max(1);
    let ratio = 10_f32.powf(options.threshold_db as f32 / 20.0);
    let mut clicks = Clicks::new(rate);
    let mut previous: Vec<f32> = Vec::new();
    let mut steps: Vec<Vec<f32>> = Vec::new();
    let mut start = 0_u64;
    while let Some(chunk) = reader.next_chunk()? {
        if previous.is_empty() {
            previous = chunk
                .iter()
                .map(|c| c.first().copied().unwrap_or(0.0))
                .collect();
            steps = vec![Vec::new(); chunk.len()];
        }
        for ((channel, last), steps) in chunk.iter().zip(&mut previous).zip(&mut steps) {
            for &x in channel {
                steps.push((x - *last).abs());
                *last = x;
            }
        }
        while steps.first().is_some_and(|s| s.len() >= window) {
            scan(&mut steps, window, start, ratio, &mut clicks);
            start += window as u64;
        }
    }
    let rest = steps.first().map_or(0, Vec::len);
    scan(&mut steps, rest, start, ratio, &mut clicks);
    Ok(clicks.finish())
}

/// Checks and removes the first `len` steps of every channel; `start` is the frame of the first step.
fn scan(steps: &mut [Vec<f32>], len: usize, start: u64, ratio: f32, clicks: &mut Clicks) {
    if len == 0 {
        return;
    }
    let mut hits = Vec::new();
    for channel in steps.iter_mut() {
        let mut sorted = channel[..len].to_vec();
        let (_, median, _) = sorted.select_nth_unstable_by(len / 2, f32::total_cmp);
        let reference = median.max(MEDIAN_FLOOR);
        hits.extend(
            channel[..len]
                .iter()
                .enumerate()
                .filter(|(_, step)| **step > reference * ratio)
                .map(|(i, step)| (start + i as u64, step / reference)),
        );
        channel.drain(..len);
    }
    hits.sort_by_key(|(frame, _)| *frame);
    for (frame, strength) in hits {
        clicks.add(frame, strength);
    }
}

/// Merges hits in time order into clicks.
struct Clicks {
    rate: f64,
    merge_frames: u64,
    /// First frame, strongest frame and its strength of the click still open.
    open: Option<(u64, u64, f32)>,
    report: ClickReport,
}

impl Clicks {
    fn new(rate: f64) -> Self {
        Self {
            rate,
            merge_frames: (MERGE_S * rate) as u64,
            open: None,
            report: ClickReport {
                clicks: Vec::new(),
                count: 0,
            },
        }
    }

    fn add(&mut self, frame: u64, strength: f32) {
        match &mut self.open {
            Some((first, at, strongest)) if frame - *first < self.merge_frames => {
                if strength > *strongest {
                    (*at, *strongest) = (frame, strength);
                }
            }
            _ => {
                self.close();
                self.open = Some((frame, frame, strength));
            }
        }
    }

    fn close(&mut self) {
        if let Some((_, at, strength)) = self.open.take() {
            self.report.count += 1;
            if self.report.clicks.len() < MAX_LISTED_CLICKS {
                self.report.clicks.push(Click {
                    time_s: (at as f64 / self.rate * 1e4).round() / 1e4,
                    strength_db: (20.0 * f64::from(strength).log10() * 10.0).round() / 10.0,
                });
            }
        }
    }

    fn finish(mut self) -> ClickReport {
        self.close();
        self.report
    }
}
