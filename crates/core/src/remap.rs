//! Copy, swap, sum or invert the channels of a file.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::audio::SourceReader;
use crate::domain::{OutputFormat, Tags};
use crate::encode::StemWriter;
use crate::error::{Error, Result};
use crate::job::StemLevel;

/// How [`remap_channels`] rearranges the channels of a stereo file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelMode {
    /// Left on both channels.
    LeftToBoth,
    /// Right on both channels.
    RightToBoth,
    /// Left and right exchanged.
    Swap,
    /// Mean of left and right as a mono file.
    MonoSum,
}

/// Result of [`remap_channels`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RemapOutcome {
    pub path: PathBuf,
    /// Levels of the output, stem name `remapped` (or `inverted` for [`invert_polarity`]).
    pub level: StemLevel,
}

/// Streams the stereo file `input` with its channels rearranged by `mode` to `output`;
/// length and sample rate stay. `format` defaults to the bit depth of the input. An
/// existing `output` is only replaced when `overwrite` is set.
pub fn remap_channels(
    input: &Path,
    mode: ChannelMode,
    output: &Path,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<RemapOutcome> {
    let mut reader = SourceReader::open(input)?;
    if reader.channels != 2 {
        return Err(Error::InvalidParameter(format!(
            "remapping channels needs a stereo file, {} has {} channel(s)",
            input.display(),
            reader.channels
        )));
    }
    let format = format.unwrap_or_else(|| OutputFormat::matching(reader.bits_per_sample));
    let channels = if mode == ChannelMode::MonoSum { 1 } else { 2 };
    let mut writer = StemWriter::create(
        output.to_owned(),
        format,
        reader.sample_rate,
        channels,
        &Tags::default(),
        overwrite,
    )?;
    while let Some(mut chunk) = reader.next_chunk()? {
        match mode {
            ChannelMode::LeftToBoth => chunk[1] = chunk[0].clone(),
            ChannelMode::RightToBoth => chunk[0] = chunk[1].clone(),
            ChannelMode::Swap => chunk.swap(0, 1),
            ChannelMode::MonoSum => {
                let (l, r) = (&chunk[0], &chunk[1]);
                chunk = vec![l.iter().zip(r).map(|(l, r)| 0.5 * (l + r)).collect()];
            }
        }
        writer.write(&chunk)?;
    }
    let level = StemLevel::new("remapped".to_owned(), writer.level());
    Ok(RemapOutcome {
        path: writer.finish()?,
        level,
    })
}

/// Streams `input` to `output` with the polarity of `channel` (all channels for `None`)
/// flipped; length and sample rate stay. `format` defaults to the bit depth of the input.
/// An existing `output` is only replaced when `overwrite` is set.
pub fn invert_polarity(
    input: &Path,
    channel: Option<usize>,
    output: &Path,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<RemapOutcome> {
    let mut reader = SourceReader::open(input)?;
    let channels = reader.channels;
    if let Some(c) = channel.filter(|&c| c >= channels) {
        return Err(Error::InvalidParameter(format!(
            "channel {c} does not exist, {} has {channels} channel(s)",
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
    while let Some(mut chunk) = reader.next_chunk()? {
        for (c, samples) in chunk.iter_mut().enumerate() {
            if channel.is_none_or(|i| i == c) {
                samples.iter_mut().for_each(|x| *x = -*x);
            }
        }
        writer.write(&chunk)?;
    }
    let level = StemLevel::new("inverted".to_owned(), writer.level());
    Ok(RemapOutcome {
        path: writer.finish()?,
        level,
    })
}
