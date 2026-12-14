//! Convert a finished file to another sample rate and format.

use std::path::{Path, PathBuf};

use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Resampler};
use serde::Serialize;

use crate::audio::SourceReader;
use crate::band_energy::spectral_cutoff;
use crate::domain::{OutputFormat, SampleRate};
use crate::encode::StemWriter;
use crate::error::{Error, Result};
use crate::job::StemLevel;

/// Lowest sample rate [`convert_audio`] writes, in Hz.
pub const MIN_CONVERT_RATE: u32 = 8_000;
/// Highest sample rate [`convert_audio`] writes, in Hz.
pub const MAX_CONVERT_RATE: u32 = 192_000;

const CHUNK_FRAMES: usize = 1024;

/// Result of [`convert_audio`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConvertOutcome {
    pub path: PathBuf,
    pub sample_rate: u32,
    /// Levels of the output, stem name `converted`.
    pub level: StemLevel,
    /// Hint when downsampling removes content the source has.
    pub notes: Vec<String>,
}

/// Writes `input` to `output` at `sample_rate` (8000..=192000, default the input's) in
/// `format` (default the bit depth of the input), without separating again. The same rate
/// copies the samples unchanged; another rate goes through rubato's FFT resampler, streamed
/// chunk by chunk, with its delay trimmed so the length stays the duration times the new
/// rate. Downsampling below the measured bandwidth of the source (see [`spectral_cutoff`])
/// leaves a note. An existing `output` is only replaced when `overwrite` is set.
pub fn convert_audio(
    input: &Path,
    output: &Path,
    sample_rate: Option<u32>,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<ConvertOutcome> {
    if let Some(hz) = sample_rate.filter(|hz| !(MIN_CONVERT_RATE..=MAX_CONVERT_RATE).contains(hz)) {
        return Err(Error::InvalidParameter(format!(
            "sample_rate must be {MIN_CONVERT_RATE}..={MAX_CONVERT_RATE}, got {hz}"
        )));
    }
    let mut reader = SourceReader::open(input)?;
    let from = reader.sample_rate;
    let to = sample_rate.map_or(Ok(from), SampleRate::new)?;
    let notes = if to.get() < from.get() {
        bandwidth_notes(input, to)?
    } else {
        Vec::new()
    };
    let format = format.unwrap_or_else(|| OutputFormat::matching(reader.bits_per_sample));
    let tags = reader.tags.clone();
    let mut writer = StemWriter::create(
        output.to_owned(),
        format,
        to,
        reader.channels,
        &tags,
        overwrite,
    )?;
    let mut resampler = (from != to)
        .then(|| StreamResampler::new(from, to, reader.channels))
        .transpose()?;
    while let Some(chunk) = reader.next_chunk()? {
        match &mut resampler {
            Some(resampler) => writer.write(&resampler.push(&chunk)?)?,
            None => writer.write(&chunk)?,
        }
    }
    if let Some(resampler) = resampler {
        writer.write(&resampler.finish()?)?;
    }
    let level = StemLevel::new("converted".to_owned(), writer.level());
    Ok(ConvertOutcome {
        path: writer.finish()?,
        sample_rate: to.get(),
        level,
        notes,
    })
}

fn bandwidth_notes(input: &Path, to: SampleRate) -> Result<Vec<String>> {
    let nyquist = f64::from(to.get()) / 2.0;
    Ok(spectral_cutoff(input)?
        .cutoff_hz
        .filter(|&hz| hz > nyquist)
        .map(|hz| {
            format!(
                "the source has content up to {hz} Hz; {} Hz keeps only up to {nyquist} Hz, the rest is removed",
                to.get()
            )
        })
        .into_iter()
        .collect())
}

/// rubato's FFT resampler fed chunks of any length, with its startup delay trimmed.
struct StreamResampler {
    resampler: Fft<f32>,
    pending: Vec<Vec<f32>>,
    scratch: Vec<Vec<f32>>,
    /// Output frames still to drop at the start.
    delay: usize,
    frames_in: u64,
    frames_out: u64,
}

impl StreamResampler {
    fn new(from: SampleRate, to: SampleRate, channels: usize) -> Result<Self> {
        let resampler = Fft::<f32>::new(
            from.get() as usize,
            to.get() as usize,
            CHUNK_FRAMES,
            channels,
            FixedSync::Input,
        )
        .map_err(failed)?;
        Ok(Self {
            delay: resampler.output_delay(),
            scratch: vec![vec![0.0; resampler.output_frames_max()]; channels],
            pending: vec![Vec::new(); channels],
            resampler,
            frames_in: 0,
            frames_out: 0,
        })
    }

    fn push(&mut self, chunk: &[Vec<f32>]) -> Result<Vec<Vec<f32>>> {
        for (pending, plane) in self.pending.iter_mut().zip(chunk) {
            pending.extend_from_slice(plane);
        }
        self.frames_in += chunk.first().map_or(0, Vec::len) as u64;
        let mut done = vec![Vec::new(); self.pending.len()];
        while self.pending[0].len() >= self.resampler.input_frames_next() {
            self.process(&mut done)?;
        }
        Ok(done)
    }

    /// Pads the rest with silence until the output reaches the input length times the ratio.
    fn finish(mut self) -> Result<Vec<Vec<f32>>> {
        let expected = (self.frames_in as f64 * self.resampler.resample_ratio()).round() as u64;
        let mut done = vec![Vec::new(); self.pending.len()];
        while self.frames_out < expected {
            let needed = self.resampler.input_frames_next();
            for pending in &mut self.pending {
                pending.resize(needed.max(pending.len()), 0.0);
            }
            self.process(&mut done)?;
        }
        let surplus = (self.frames_out - expected) as usize;
        for plane in &mut done {
            plane.truncate(plane.len().saturating_sub(surplus));
        }
        Ok(done)
    }

    fn process(&mut self, done: &mut [Vec<f32>]) -> Result<()> {
        let channels = self.pending.len();
        let needed = self.resampler.input_frames_next();
        let input = SequentialSliceOfVecs::new(&self.pending, channels, needed).map_err(failed)?;
        let capacity = self.scratch[0].len();
        let mut output = SequentialSliceOfVecs::new_mut(&mut self.scratch, channels, capacity)
            .map_err(failed)?;
        let (used, produced) = self
            .resampler
            .process_into_buffer(&input, &mut output, None)
            .map_err(failed)?;
        for pending in &mut self.pending {
            pending.drain(..used);
        }
        let skip = self.delay.min(produced);
        self.delay -= skip;
        for (plane, out) in done.iter_mut().zip(&self.scratch) {
            plane.extend_from_slice(&out[skip..produced]);
        }
        self.frames_out += (produced - skip) as u64;
        Ok(())
    }
}

fn failed(e: impl std::fmt::Display) -> Error {
    Error::Resample(e.to_string())
}
