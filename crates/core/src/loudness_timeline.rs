//! Momentary and short-term loudness over time (EBU Tech 3341), to find loud and quiet passages.

use std::path::Path;

use serde::Serialize;

use crate::audio::{SourceReader, audio_duration};
use crate::error::{Error, Result};
use crate::loudness::LoudnessMeter;

const MIN_STEP_S: f64 = 0.1;
const MAX_STEP_S: f64 = 10.0;
const MAX_POINTS: usize = 10_000;

/// Loudness of the windows ending at `time_s`, in LUFS to 0.1 LU; `None` for a window that is
/// not yet full or at or under -70 LUFS.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LoudnessPoint {
    pub time_s: f64,
    /// 400 ms window.
    pub momentary_lufs: Option<f64>,
    /// 3 s window.
    pub short_term_lufs: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoudnessTimeline {
    pub duration_s: f64,
    /// One point every `step_s`; a final partial step gives none.
    pub points: Vec<LoudnessPoint>,
}

/// Streams `path` once with the K-weighting of [`crate::measure_levels`]. Fails with
/// [`Error::InvalidParameter`] for `step_s` outside 0.1..=10, audio under 400 ms or more than
/// 10 000 points.
pub fn loudness_timeline(path: &Path, step_s: f64) -> Result<LoudnessTimeline> {
    if !(MIN_STEP_S..=MAX_STEP_S).contains(&step_s) {
        return Err(Error::InvalidParameter(format!(
            "step_s must be {MIN_STEP_S}..={MAX_STEP_S}, got {step_s}"
        )));
    }
    let mut reader = SourceReader::open(path)?;
    let rate = reader.sample_rate.get();
    let mut meter = LoudnessMeter::new(rate, reader.channels);
    let mut points = Vec::new();
    let mut frames = 0_u64;
    let frame_of = |point: usize| (point as f64 * step_s * f64::from(rate)).round() as u64;
    while let Some(chunk) = reader.next_chunk()? {
        let len = chunk.first().map_or(0, Vec::len);
        let mut start = 0;
        while start < len {
            let due = frame_of(points.len() + 1);
            let end = len.min(start + (due - frames) as usize);
            meter.push(&chunk.iter().map(|c| &c[start..end]).collect::<Vec<_>>());
            frames += (end - start) as u64;
            start = end;
            if frames == due {
                if points.len() == MAX_POINTS {
                    return Err(Error::InvalidParameter(format!(
                        "more than {MAX_POINTS} points: choose a larger step_s than {step_s}"
                    )));
                }
                points.push(LoudnessPoint {
                    time_s: (due as f64 * 1000.0 / f64::from(rate)).round() / 1000.0,
                    momentary_lufs: meter.momentary_lufs().map(tenth),
                    short_term_lufs: meter.short_term_lufs().map(tenth),
                });
            }
        }
    }
    if frames * 5 < u64::from(rate) * 2 {
        return Err(Error::InvalidParameter(
            "the audio is shorter than one 400 ms window".into(),
        ));
    }
    Ok(LoudnessTimeline {
        duration_s: frames as f64 / f64::from(rate),
        points,
    })
}

fn tenth(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// An excerpt of a file in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Excerpt {
    pub start_s: f64,
    pub end_s: f64,
}

/// Short-term loudness window of [`LoudnessPoint`] in seconds.
const SHORT_TERM_S: f64 = 3.0;

/// The `duration_s` long excerpt of `path` with the highest mean short-term loudness (power
/// average), starting on a 1 s grid (coarser for files over 10 000 s); the earliest wins a tie.
/// A file no longer than `duration_s` gives the whole file from 0 s.
pub fn loudest_excerpt(path: &Path, duration_s: f64) -> Result<Excerpt> {
    if !(duration_s.is_finite() && duration_s > 0.0) {
        return Err(Error::InvalidParameter(format!(
            "the excerpt must be longer than 0 s, got {duration_s}"
        )));
    }
    let whole = |end_s: f64| Excerpt {
        start_s: 0.0,
        end_s,
    };
    let length = audio_duration(path)?.map(|d| d.as_secs_f64());
    if let Some(length) = length
        && length <= duration_s
    {
        return Ok(whole(length));
    }
    // 1 s steps, coarser only where a long file would exceed the point limit.
    let step = length.map_or(1.0, |l| {
        (l / MAX_POINTS as f64).ceil().clamp(1.0, MAX_STEP_S)
    });
    let timeline = loudness_timeline(path, step)?;
    if timeline.duration_s <= duration_s {
        return Ok(whole(timeline.duration_s));
    }
    let power: Vec<f64> = timeline
        .points
        .iter()
        .map(|p| p.short_term_lufs.map_or(0.0, |l| 10_f64.powf(l / 10.0)))
        .collect();
    // Point i ends at (i + 1) * step; it lies inside an excerpt when its 3 s window does.
    let lead = SHORT_TERM_S.min(duration_s);
    let mut best = (0.0, f64::MIN);
    for k in 0..=((timeline.duration_s - duration_s) / step).floor() as usize {
        let start_s = k as f64 * step;
        let first = ((start_s + lead) / step).ceil() as usize;
        let last = (((start_s + duration_s) / step).floor() as usize).min(power.len());
        let score: f64 = power[first.saturating_sub(1).min(last)..last].iter().sum();
        if score > best.1 {
            best = (start_s, score);
        }
    }
    Ok(Excerpt {
        start_s: best.0,
        end_s: best.0 + duration_s,
    })
}
