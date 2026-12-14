//! Cut the silence at the start and end of a file.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::audio::SourceReader;
use crate::domain::{OutputFormat, Tags};
use crate::encode::StemWriter;
use crate::error::{Error, Result};
use crate::job::StemLevel;
use crate::shift::copy_frames;

/// Result of [`trim_silence`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrimOutcome {
    pub path: PathBuf,
    /// Seconds cut at the start; `shift_audio` with `1000 *` this many ms restores the alignment.
    pub removed_start_s: f64,
    /// Seconds cut at the end.
    pub removed_end_s: f64,
    /// Levels of the output, stem name `trimmed`.
    pub level: StemLevel,
}

/// Writes `input` to `output` without the frames before the first and after the last
/// sample above `threshold_dbfs` (-120..=0, any channel), keeping `pad_ms` (0..=1000)
/// of the edge where there is one. Streamed in two passes (find the edges, then write);
/// `format` defaults to the bit depth of the input. Silence alone is an error and writes
/// nothing. An existing `output` is only replaced when `overwrite` is set.
pub fn trim_silence(
    input: &Path,
    threshold_dbfs: f64,
    pad_ms: f64,
    output: &Path,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<TrimOutcome> {
    if !(-120.0..=0.0).contains(&threshold_dbfs) {
        return Err(Error::InvalidParameter(format!(
            "threshold_dbfs must be -120..=0, got {threshold_dbfs}"
        )));
    }
    if !(0.0..=1000.0).contains(&pad_ms) {
        return Err(Error::InvalidParameter(format!(
            "pad_ms must be 0..=1000, got {pad_ms}"
        )));
    }
    let threshold = 10_f64.powf(threshold_dbfs / 20.0) as f32;
    let (total, loud) = loud_span(input, threshold)?;
    let Some((first, last)) = loud else {
        return Err(Error::InvalidParameter(format!(
            "nothing above the threshold of {threshold_dbfs} dBFS in {}",
            input.display()
        )));
    };
    let mut reader = SourceReader::open(input)?;
    let rate = reader.sample_rate.get();
    let pad = (pad_ms * f64::from(rate) / 1000.0).round() as u64;
    let start = first.saturating_sub(pad);
    let end = (last + 1 + pad).min(total);
    let format = format.unwrap_or_else(|| OutputFormat::matching(reader.bits_per_sample));
    let mut writer = StemWriter::create(
        output.to_owned(),
        format,
        reader.sample_rate,
        reader.channels,
        &Tags::default(),
        overwrite,
    )?;
    copy_frames(&mut reader, &mut writer, start, end - start)?;
    let level = StemLevel::new("trimmed".to_owned(), writer.level());
    let seconds = |frames: u64| frames as f64 / f64::from(rate);
    Ok(TrimOutcome {
        path: writer.finish()?,
        removed_start_s: seconds(start),
        removed_end_s: seconds(total - end),
        level,
    })
}

/// Frame count of `path` and its first and last frame with a sample above `threshold`.
fn loud_span(path: &Path, threshold: f32) -> Result<(u64, Option<(u64, u64)>)> {
    let mut reader = SourceReader::open(path)?;
    let (mut frames, mut loud) = (0_u64, None);
    while let Some(chunk) = reader.next_chunk()? {
        let above = |x: &f32| x.abs() > threshold;
        let first = chunk.iter().filter_map(|c| c.iter().position(above)).min();
        let last = chunk.iter().filter_map(|c| c.iter().rposition(above)).max();
        if let (Some(first), Some(last)) = (first, last) {
            let start = loud.map_or(frames + first as u64, |(f, _)| f);
            loud = Some((start, frames + last as u64));
        }
        frames += chunk.first().map_or(0, Vec::len) as u64;
    }
    Ok((frames, loud))
}
