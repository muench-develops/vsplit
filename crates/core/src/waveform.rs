//! Min/max overview of a file's waveform, to compare stems without playing them.

use std::path::Path;

use serde::Serialize;

use crate::audio::SourceReader;
use crate::error::{Error, Result};

const MAX_WAVEFORM_BUCKETS: usize = 10_000;

/// Lowest and highest sample of one time slice over all channels, rounded to 4 decimals.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Peak {
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Waveform {
    pub duration_s: f64,
    /// Equal time slices in order; fewer than requested if the file has fewer frames.
    pub buckets: Vec<Peak>,
}

/// Streams `path`, so memory use does not grow with the length of the audio.
/// Decodes twice if the container does not state its frame count.
pub fn waveform_peaks(path: &Path, buckets: usize) -> Result<Waveform> {
    if !(1..=MAX_WAVEFORM_BUCKETS).contains(&buckets) {
        return Err(Error::InvalidParameter(format!(
            "buckets must be 1..={MAX_WAVEFORM_BUCKETS}, got {buckets}"
        )));
    }
    let mut reader = SourceReader::open(path)?;
    let frames = match reader.frames {
        Some(frames) => frames,
        None => {
            let frames = count_frames(&mut reader)?;
            reader = SourceReader::open(path)?;
            frames
        }
    };
    let slices = (buckets as u64).min(frames);
    let mut peaks = vec![(f32::INFINITY, f32::NEG_INFINITY); slices as usize];
    let mut read = 0_u64;
    while slices > 0
        && let Some(chunk) = reader.next_chunk()?
    {
        for channel in &chunk {
            for (i, &x) in channel.iter().enumerate() {
                let slice = ((read + i as u64) * slices / frames).min(slices - 1);
                let (min, max) = &mut peaks[slice as usize];
                *min = min.min(x);
                *max = max.max(x);
            }
        }
        read += chunk.first().map_or(0, Vec::len) as u64;
    }
    Ok(Waveform {
        duration_s: read as f64 / f64::from(reader.sample_rate.get()),
        buckets: peaks
            .into_iter()
            .filter(|(min, max)| min <= max)
            .map(|(min, max)| Peak {
                min: round4(min),
                max: round4(max),
            })
            .collect(),
    })
}

fn count_frames(reader: &mut SourceReader) -> Result<u64> {
    let mut frames = 0_u64;
    while let Some(chunk) = reader.next_chunk()? {
        frames += chunk.first().map_or(0, Vec::len) as u64;
    }
    Ok(frames)
}

fn round4(x: f32) -> f64 {
    (f64::from(x) * 1e4).round() / 1e4
}
