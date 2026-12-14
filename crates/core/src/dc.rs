//! Remove the DC offset (mean) of every channel of a file.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::audio::SourceReader;
use crate::domain::{OutputFormat, Tags};
use crate::encode::StemWriter;
use crate::error::Result;
use crate::job::{StemLevel, dbfs_tenth};

/// Result of [`remove_dc`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DcOutcome {
    pub path: PathBuf,
    /// Removed mean per channel in dBFS, rounded to 0.1 dB; `None` for a mean of 0.
    pub removed_dbfs: Vec<Option<f64>>,
    /// Levels of the output, stem name `dc_removed`.
    pub level: StemLevel,
    pub notes: Vec<String>,
}

/// Writes `input` minus the mean of each channel to `output` in two streamed passes (mean,
/// then write), so memory use does not grow with the length of the audio. `format`
/// defaults to the bit depth of the input. An existing `output` is only replaced when
/// `overwrite` is set.
pub fn remove_dc(
    input: &Path,
    output: &Path,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<DcOutcome> {
    let means = channel_means(input)?;
    let mut reader = SourceReader::open(input)?;
    let format = format.unwrap_or_else(|| OutputFormat::matching(reader.bits_per_sample));
    let mut writer = StemWriter::create(
        output.to_owned(),
        format,
        reader.sample_rate,
        reader.channels,
        &Tags::default(),
        overwrite,
    )?;
    while let Some(mut chunk) = reader.next_chunk()? {
        for (plane, &mean) in chunk.iter_mut().zip(&means) {
            plane.iter_mut().for_each(|x| *x -= mean as f32);
        }
        writer.write(&chunk)?;
    }
    let level = StemLevel::new("dc_removed".to_owned(), writer.level());
    let path = writer.finish()?;
    let removed_dbfs: Vec<_> = means.iter().map(|m| dbfs_tenth(m.abs())).collect();
    let notes = removed_dbfs
        .iter()
        .all(Option::is_none)
        .then(|| "no DC offset found; the samples were written unchanged".to_owned())
        .into_iter()
        .collect();
    Ok(DcOutcome {
        path,
        removed_dbfs,
        level,
        notes,
    })
}

/// Mean of every channel of `path`, 0 for an empty file.
fn channel_means(path: &Path) -> Result<Vec<f64>> {
    let mut reader = SourceReader::open(path)?;
    let mut sums = vec![0.0_f64; reader.channels];
    let mut frames = 0_u64;
    while let Some(chunk) = reader.next_chunk()? {
        frames += chunk.first().map_or(0, Vec::len) as u64;
        for (sum, plane) in sums.iter_mut().zip(&chunk) {
            *sum += plane.iter().map(|&x| f64::from(x)).sum::<f64>();
        }
    }
    Ok(sums.iter().map(|s| s / frames.max(1) as f64).collect())
}
