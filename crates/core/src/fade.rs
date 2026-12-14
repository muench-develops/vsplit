//! Fade a file in at its start and out at its end.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::audio::SourceReader;
use crate::domain::{OutputFormat, Tags};
use crate::encode::StemWriter;
use crate::error::{Error, Result};
use crate::job::StemLevel;
use crate::shift::frame_count;

/// Longest allowed fade in milliseconds, either side.
pub const FADE_MAX_MS: f64 = 60_000.0;

/// Result of [`fade_edges`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FadeOutcome {
    pub path: PathBuf,
    /// Levels of the output, stem name `faded`.
    pub level: StemLevel,
}

/// Writes `input` to `output` with a linear fade in over the first `fade_in_ms` and a
/// linear fade out over the last `fade_out_ms` (each 0..=60000, together not longer than
/// the file); the first and last sample become 0, everything between the fades is copied
/// sample-exact. Streamed in two passes (length, then write); `format` defaults to the bit
/// depth of the input. An existing `output` is only replaced when `overwrite` is set.
pub fn fade_edges(
    input: &Path,
    fade_in_ms: f64,
    fade_out_ms: f64,
    output: &Path,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<FadeOutcome> {
    for (name, ms) in [("fade_in_ms", fade_in_ms), ("fade_out_ms", fade_out_ms)] {
        if !(0.0..=FADE_MAX_MS).contains(&ms) {
            return Err(Error::InvalidParameter(format!(
                "{name} must be 0..=60000, got {ms}"
            )));
        }
    }
    let total = frame_count(input)?;
    let mut reader = SourceReader::open(input)?;
    let frames = |ms: f64| (ms * f64::from(reader.sample_rate.get()) / 1000.0).round() as u64;
    let (fade_in, fade_out) = (frames(fade_in_ms), frames(fade_out_ms));
    if fade_in + fade_out > total {
        return Err(Error::InvalidParameter(format!(
            "fades of {fade_in_ms} + {fade_out_ms} ms are longer than the {total} frames of {}",
            input.display()
        )));
    }
    let format = format.unwrap_or_else(|| OutputFormat::matching(reader.bits_per_sample));
    let mut writer = StemWriter::create(
        output.to_owned(),
        format,
        reader.sample_rate,
        reader.channels,
        &Tags::default(),
        overwrite,
    )?;
    let gain = |i: u64| {
        if i < fade_in {
            i as f32 / fade_in as f32
        } else if i >= total - fade_out {
            (total - 1 - i) as f32 / fade_out as f32
        } else {
            1.0
        }
    };
    let mut start = 0_u64;
    while let Some(mut chunk) = reader.next_chunk()? {
        let len = chunk.first().map_or(0, Vec::len) as u64;
        if start < fade_in || start + len > total - fade_out {
            for plane in &mut chunk {
                for (i, x) in (start..).zip(plane.iter_mut()) {
                    *x *= gain(i);
                }
            }
        }
        writer.write(&chunk)?;
        start += len;
    }
    let level = StemLevel::new("faded".to_owned(), writer.level());
    Ok(FadeOutcome {
        path: writer.finish()?,
        level,
    })
}
