//! Mix stem files back into one file, each with its own gain.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::audio::SourceReader;
use crate::domain::{OutputFormat, SampleRate, Tags};
use crate::encode::StemWriter;
use crate::error::{Error, Result};
use crate::job::StemLevel;

/// Allowed gain per input in dB.
pub const MIX_GAIN_DB: std::ops::RangeInclusive<f64> = -60.0..=12.0;

/// Most files in one mix; each holds an open file and up to one block of samples.
pub const MAX_MIX_INPUTS: usize = 64;

/// Frames mixed and written at a time.
const BLOCK_FRAMES: usize = 1 << 16;

/// One file of a mix and the gain it is added with.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MixInput {
    pub path: PathBuf,
    /// From -60 to +12 dB; 0 keeps the file as it is.
    pub gain_db: f64,
}

/// Result of [`mix_stems`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MixOutcome {
    pub path: PathBuf,
    /// Levels of the mix, stem name `mix`.
    pub level: StemLevel,
    pub notes: Vec<String>,
}

/// Adds `inputs`, each times its gain, and writes the sum to `output`, streamed so memory
/// use does not grow with the length of the audio. All inputs need the same sample rate
/// and channel count; shorter ones are padded with silence to the longest. `format`
/// defaults to the bit depth of the first input. An existing `output` is only replaced
/// when `overwrite` is set.
pub fn mix_stems(
    inputs: &[MixInput],
    output: &Path,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<MixOutcome> {
    let gains = gains(inputs)?;
    let paths: Vec<&Path> = inputs.iter().map(|input| input.path.as_path()).collect();
    let mut files = Lockstep::open(&paths)?;
    let format = format.unwrap_or_else(|| OutputFormat::matching(files.bits_per_sample));
    let mut writer = StemWriter::create(
        output.to_owned(),
        format,
        files.sample_rate,
        files.channels,
        &Tags::default(),
        overwrite,
    )?;
    loop {
        let frames = files.fill(BLOCK_FRAMES)?;
        if frames == 0 {
            break;
        }
        let mut block = vec![vec![0.0_f32; frames]; files.channels];
        for (input, &gain) in gains.iter().enumerate() {
            for (out, plane) in block.iter_mut().zip(files.take(input, frames)) {
                out.iter_mut().zip(plane).for_each(|(o, x)| *o += gain * x);
            }
        }
        writer.write(&block)?;
    }
    let level = StemLevel::new("mix".to_owned(), writer.level());
    let path = writer.finish()?;
    let notes = (level.clipped_samples > 0)
        .then(|| {
            format!(
                "mix peaks at {:+.1} dBFS; {} samples were clipped (lower the gains or use wav32f)",
                level.peak_dbfs.unwrap_or_default(),
                level.clipped_samples
            )
        })
        .into_iter()
        .collect();
    Ok(MixOutcome { path, level, notes })
}

/// Files read side by side in blocks of equal length; shorter files are padded with silence.
pub(crate) struct Lockstep {
    readers: Vec<SourceReader>,
    /// Decoded but not yet taken frames, planar, per file.
    pending: Vec<Vec<Vec<f32>>>,
    pub sample_rate: SampleRate,
    pub channels: usize,
    /// Bit depth of the first file.
    pub bits_per_sample: Option<u32>,
}

impl Lockstep {
    /// Opens `paths`; all need the sample rate and channel count of the first one.
    pub(crate) fn open(paths: &[&Path]) -> Result<Self> {
        let readers = paths
            .iter()
            .map(|path| SourceReader::open(path))
            .collect::<Result<Vec<_>>>()?;
        let first = &readers[0];
        let (sample_rate, channels) = (first.sample_rate, first.channels);
        if channels == 0 {
            return Err(Error::NoChannels);
        }
        if let Some((path, reader)) = paths
            .iter()
            .zip(&readers)
            .find(|(_, r)| r.sample_rate != sample_rate || r.channels != channels)
        {
            return Err(Error::InvalidParameter(format!(
                "{} has {} Hz and {} channels, {} has {} Hz and {} channels; the files must match",
                path.display(),
                reader.sample_rate.get(),
                reader.channels,
                paths[0].display(),
                sample_rate.get(),
                channels
            )));
        }
        Ok(Self {
            bits_per_sample: first.bits_per_sample,
            pending: vec![vec![Vec::new(); channels]; readers.len()],
            readers,
            sample_rate,
            channels,
        })
    }

    /// Decodes up to `max` frames ahead in every file and returns the length of the next
    /// block, 0 once all files are done; then [`take`](Self::take) it from each file.
    pub(crate) fn fill(&mut self, max: usize) -> Result<usize> {
        for (reader, pending) in self.readers.iter_mut().zip(&mut self.pending) {
            while pending[0].len() < max {
                let Some(chunk) = reader.next_chunk()? else {
                    break;
                };
                pending.iter_mut().zip(chunk).for_each(|(p, c)| p.extend(c));
            }
        }
        Ok(self
            .pending
            .iter()
            .map(|p| p[0].len().min(max))
            .max()
            .unwrap_or(0))
    }

    /// Frames decoded and not yet taken in the file with the fewest of them.
    pub(crate) fn shortest(&self) -> usize {
        self.pending.iter().map(|p| p[0].len()).min().unwrap_or(0)
    }

    /// The next `frames` frames of file `index`, planar, padded with silence.
    pub(crate) fn take(&mut self, index: usize, frames: usize) -> Vec<Vec<f32>> {
        self.pending[index]
            .iter_mut()
            .map(|plane| {
                let mut block: Vec<f32> = plane.drain(..frames.min(plane.len())).collect();
                block.resize(frames, 0.0);
                block
            })
            .collect()
    }
}

/// Linear gain per input; refuses an empty mix, more than [`MAX_MIX_INPUTS`] files and
/// gains outside [`MIX_GAIN_DB`].
fn gains(inputs: &[MixInput]) -> Result<Vec<f32>> {
    if !(1..=MAX_MIX_INPUTS).contains(&inputs.len()) {
        return Err(Error::InvalidParameter(format!(
            "a mix needs 1 to {MAX_MIX_INPUTS} inputs, got {}",
            inputs.len()
        )));
    }
    inputs
        .iter()
        .map(|input| {
            if MIX_GAIN_DB.contains(&input.gain_db) {
                Ok(10_f64.powf(input.gain_db / 20.0) as f32)
            } else {
                Err(Error::InvalidParameter(format!(
                    "gain_db of {} must be from -60 to 12, got {}",
                    input.path.display(),
                    input.gain_db
                )))
            }
        })
        .collect()
}
