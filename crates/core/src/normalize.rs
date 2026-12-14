//! Bring a whole file to a peak or loudness target.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::audio::SourceReader;
use crate::domain::{OutputFormat, Tags};
use crate::encode::{LevelMeter, StemWriter};
use crate::error::{Error, Result};
use crate::job::StemLevel;

/// Level [`normalize_file`] brings a file to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NormalizeTarget {
    /// Highest sample in dBFS, -60..=0.
    PeakDbfs(f64),
    /// Integrated loudness in LUFS after ITU-R BS.1770-4, -70..=0.
    Lufs(f64),
}

/// Result of [`normalize_file`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NormalizeOutcome {
    pub path: PathBuf,
    /// Gain applied to every sample in dB, to 0.01 dB.
    pub gain_db: f64,
    /// Levels of the output, stem name `normalized`.
    pub level: StemLevel,
    /// Hint when a loudness target drives samples above full scale.
    pub notes: Vec<String>,
}

/// Writes `input` scaled by one gain to `output`, so its highest sample or its integrated
/// loudness (measured like [`crate::measure_levels`]) meets `target`. Nothing is limited:
/// when a loudness target needs samples above 0 dBFS, `notes` says how far. Silence and
/// audio without a loudness value (under 400 ms) are `invalid_parameter`. Streamed in two
/// passes (measure, then write); `format` defaults to the bit depth of the input. An
/// existing `output` is only replaced when `overwrite` is set.
pub fn normalize_file(
    input: &Path,
    output: &Path,
    target: NormalizeTarget,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<NormalizeOutcome> {
    let (name, value, min) = match target {
        NormalizeTarget::PeakDbfs(x) => ("peak_dbfs", x, -60.0),
        NormalizeTarget::Lufs(x) => ("lufs", x, -70.0),
    };
    if !(min..=0.0).contains(&value) {
        return Err(Error::InvalidParameter(format!(
            "{name} must be {min}..=0, got {value}"
        )));
    }
    let mut reader = SourceReader::open(input)?;
    let mut meter = LevelMeter::new(reader.sample_rate.get(), reader.channels);
    while let Some(chunk) = reader.next_chunk()? {
        meter.push(&chunk, None);
    }
    let measured = meter.level();
    if measured.peak == 0.0 {
        return Err(Error::InvalidParameter(format!(
            "{} is silent",
            input.display()
        )));
    }
    let peak_db = 20.0 * f64::from(measured.peak).log10();
    let gain_db = match target {
        NormalizeTarget::PeakDbfs(x) => x - peak_db,
        NormalizeTarget::Lufs(x) => {
            let lufs = measured.lufs.ok_or_else(|| {
                Error::InvalidParameter(format!(
                    "{} has no measurable loudness (under 400 ms or below -70 LUFS)",
                    input.display()
                ))
            })?;
            x - lufs
        }
    };
    let notes = (peak_db + gain_db > 0.0)
        .then(|| {
            format!(
                "the gain of {gain_db:.2} dB puts the peak at {:.2} dBFS, above full scale: wav32f keeps it, integer formats clip it",
                peak_db + gain_db
            )
        })
        .into_iter()
        .collect();
    let gain = 10f64.powf(gain_db / 20.0) as f32;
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
        chunk.iter_mut().flatten().for_each(|x| *x *= gain);
        writer.write(&chunk)?;
    }
    let level = StemLevel::new("normalized".to_owned(), writer.level());
    Ok(NormalizeOutcome {
        path: writer.finish()?,
        gain_db: (gain_db * 100.0).round() / 100.0,
        level,
        notes,
    })
}
