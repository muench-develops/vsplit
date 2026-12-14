//! Shift a file in time by a fixed offset while keeping its length.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::audio::SourceReader;
use crate::domain::{OutputFormat, Tags};
use crate::encode::StemWriter;
use crate::error::{Error, Result};
use crate::job::StemLevel;

/// Largest allowed offset in milliseconds, either direction.
pub const SHIFT_MAX_OFFSET_MS: f64 = 10_000.0;

/// Result of [`shift_audio`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShiftOutcome {
    pub path: PathBuf,
    /// Applied offset in sample frames; positive delays the audio.
    pub offset_frames: i64,
    /// Levels of the output, stem name `shifted`.
    pub level: StemLevel,
}

/// Writes `input` shifted by `offset_ms` to `output`: a positive offset puts silence in
/// front and drops the same span at the end, a negative one cuts the start and pads the
/// end with silence, so the length stays the same. Streamed in two passes (length, then
/// write); `format` defaults to the bit depth of the input. An existing `output` is only
/// replaced when `overwrite` is set.
pub fn shift_audio(
    input: &Path,
    offset_ms: f64,
    output: &Path,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<ShiftOutcome> {
    if !(-SHIFT_MAX_OFFSET_MS..=SHIFT_MAX_OFFSET_MS).contains(&offset_ms) {
        return Err(Error::InvalidParameter(format!(
            "offset_ms must be -10000..=10000, got {offset_ms}"
        )));
    }
    let total = frame_count(input)?;
    let mut reader = SourceReader::open(input)?;
    let offset_frames = (offset_ms * f64::from(reader.sample_rate.get()) / 1000.0).round() as i64;
    let shift = offset_frames.unsigned_abs();
    if offset_frames != 0 && shift >= total {
        return Err(Error::InvalidParameter(format!(
            "offset of {offset_ms} ms ({offset_frames} frames) is not shorter than the {total} frames of {}",
            input.display()
        )));
    }
    let (pad_front, skip) = if offset_frames > 0 {
        (shift, 0)
    } else {
        (0, shift)
    };
    let pad_back = skip;
    let keep = total - shift;
    let format = format.unwrap_or_else(|| OutputFormat::matching(reader.bits_per_sample));
    let channels = reader.channels;
    let mut writer = StemWriter::create(
        output.to_owned(),
        format,
        reader.sample_rate,
        channels,
        &Tags::default(),
        overwrite,
    )?;
    let silence = |frames: u64| vec![vec![0.0_f32; frames as usize]; channels];
    if pad_front > 0 {
        writer.write(&silence(pad_front))?;
    }
    copy_frames(&mut reader, &mut writer, skip, keep)?;
    if pad_back > 0 {
        writer.write(&silence(pad_back))?;
    }
    let level = StemLevel::new("shifted".to_owned(), writer.level());
    Ok(ShiftOutcome {
        path: writer.finish()?,
        offset_frames,
        level,
    })
}

/// Writes `keep` frames of `reader` to `writer` after skipping the first `skip`.
pub(crate) fn copy_frames(
    reader: &mut SourceReader,
    writer: &mut StemWriter,
    mut skip: u64,
    mut keep: u64,
) -> Result<()> {
    while keep > 0
        && let Some(mut chunk) = reader.next_chunk()?
    {
        let len = chunk.first().map_or(0, Vec::len) as u64;
        let start = skip.min(len);
        let end = (start + keep).min(len);
        skip -= start;
        keep -= end - start;
        if end > start {
            for plane in &mut chunk {
                plane.truncate(end as usize);
                plane.drain(..start as usize);
            }
            writer.write(&chunk)?;
        }
    }
    Ok(())
}

/// Number of frames of `path`, counted by decoding it.
pub(crate) fn frame_count(path: &Path) -> Result<u64> {
    let mut reader = SourceReader::open(path)?;
    let mut frames = 0;
    while let Some(chunk) = reader.next_chunk()? {
        frames += chunk.first().map_or(0, Vec::len) as u64;
    }
    Ok(frames)
}
