//! Bleed between two stems: how similar they are over time, without a model.

use std::path::Path;

use serde::Serialize;

use crate::audio::SourceReader;
use crate::error::{Error, Result};

/// Allowed window length in seconds.
pub const BLEED_WINDOW_S: std::ops::RangeInclusive<f64> = 0.1..=10.0;

const LISTED_WINDOWS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BleedWindow {
    /// Start of the window in seconds, rounded to 1 ms.
    pub start_s: f64,
    /// Pearson correlation of the two mono sums in this window, -1..1.
    pub correlation: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BleedReport {
    /// Pearson correlation over the whole file, -1..1; `None` if a file is silent.
    pub correlation: Option<f64>,
    /// The 10 windows with the highest absolute correlation, strongest first;
    /// windows where a file is silent are left out.
    pub windows: Vec<BleedWindow>,
}

/// Streams `a` and `b` in step and correlates the mono sums of their channels, over the
/// whole file and per window of `window_s` seconds; the shorter file is padded with silence.
pub fn bleed_report(a: &Path, b: &Path, window_s: f64) -> Result<BleedReport> {
    if !BLEED_WINDOW_S.contains(&window_s) {
        return Err(Error::InvalidParameter(format!(
            "window_s must be 0.1..=10, got {window_s}"
        )));
    }
    let mut readers = [SourceReader::open(a)?, SourceReader::open(b)?];
    let rate = readers[0].sample_rate;
    if readers[1].sample_rate != rate {
        return Err(Error::InvalidParameter(format!(
            "{} has {} Hz, {} has {} Hz; compared files must match",
            a.display(),
            rate.get(),
            b.display(),
            readers[1].sample_rate.get()
        )));
    }
    let rate = f64::from(rate.get());
    let window = ((window_s * rate).round() as usize).max(1);
    let mut pending: [Vec<f32>; 2] = Default::default();
    let mut total = Pearson::default();
    let mut windows = Vec::new();
    let mut start = 0_u64;
    loop {
        for (reader, pending) in readers.iter_mut().zip(&mut pending) {
            while pending.len() < window {
                let Some(chunk) = reader.next_chunk()? else {
                    break;
                };
                extend_mono(pending, &chunk);
            }
        }
        let frames = pending.iter().map(Vec::len).max().unwrap_or(0).min(window);
        if frames == 0 {
            break;
        }
        let mut current = Pearson::default();
        let [x, y] = pending.each_mut().map(|p| {
            let mut taken: Vec<f32> = p.drain(..frames.min(p.len())).collect();
            taken.resize(frames, 0.0);
            taken
        });
        for (&x, &y) in x.iter().zip(&y) {
            current.add(f64::from(x), f64::from(y));
        }
        total.merge(&current);
        if let Some(correlation) = current.correlation() {
            windows.push(BleedWindow {
                start_s: (start as f64 / rate * 1e3).round() / 1e3,
                correlation: round(correlation),
            });
        }
        start += frames as u64;
    }
    windows.sort_by(|p, q| q.correlation.abs().total_cmp(&p.correlation.abs()));
    windows.truncate(LISTED_WINDOWS);
    Ok(BleedReport {
        correlation: total.correlation().map(round),
        windows,
    })
}

/// Appends the mean of the channels of a planar `chunk` to `mono`.
pub(crate) fn extend_mono(mono: &mut Vec<f32>, chunk: &[Vec<f32>]) {
    let Some(first) = chunk.first() else { return };
    let scale = 1.0 / chunk.len() as f32;
    mono.extend((0..first.len()).map(|i| chunk.iter().map(|c| c[i]).sum::<f32>() * scale));
}

/// Four decimals hide rounding noise such as 0.9999999999999999.
fn round(correlation: f64) -> f64 {
    (correlation * 1e4).round() / 1e4
}

/// Running sums for a Pearson correlation.
#[derive(Default)]
struct Pearson {
    n: f64,
    x: f64,
    y: f64,
    xx: f64,
    yy: f64,
    xy: f64,
}

impl Pearson {
    fn add(&mut self, x: f64, y: f64) {
        self.n += 1.0;
        self.x += x;
        self.y += y;
        self.xx += x * x;
        self.yy += y * y;
        self.xy += x * y;
    }

    fn merge(&mut self, other: &Self) {
        self.n += other.n;
        self.x += other.x;
        self.y += other.y;
        self.xx += other.xx;
        self.yy += other.yy;
        self.xy += other.xy;
    }

    /// `None` if either side has no variance (silence or a constant offset).
    fn correlation(&self) -> Option<f64> {
        if self.n == 0.0 {
            return None;
        }
        let vx = self.xx - self.x * self.x / self.n;
        let vy = self.yy - self.y * self.y / self.n;
        let cov = self.xy - self.x * self.y / self.n;
        (vx > 0.0 && vy > 0.0).then(|| (cov / (vx * vy).sqrt()).clamp(-1.0, 1.0))
    }
}
