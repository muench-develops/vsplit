use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Resampler};

use crate::domain::{AudioBuffer, SampleRate};
use crate::error::{Error, Result};

const CHUNK_FRAMES: usize = 1024;

/// Resamples every channel to `to` with rubato's FFT resampler, trimming its startup delay.
pub fn resample(buffer: &AudioBuffer, to: SampleRate) -> Result<AudioBuffer> {
    let from = buffer.sample_rate();
    if from == to {
        return Ok(buffer.clone());
    }
    let failed = |e: &dyn std::fmt::Display| Error::Resample(e.to_string());
    let channels = buffer.num_channels();
    let frames = buffer.frames();
    let mut resampler = Fft::<f32>::new(
        from.get() as usize,
        to.get() as usize,
        CHUNK_FRAMES,
        channels,
        FixedSync::Input,
    )
    .map_err(|e| failed(&e))?;

    let input =
        SequentialSliceOfVecs::new(buffer.channels(), channels, frames).map_err(|e| failed(&e))?;
    let capacity = resampler.process_all_needed_output_len(frames);
    let mut out = vec![vec![0.0; capacity]; channels];
    let mut output =
        SequentialSliceOfVecs::new_mut(&mut out, channels, capacity).map_err(|e| failed(&e))?;
    let (_, produced) = resampler
        .process_all_into_buffer(&input, &mut output, frames, None)
        .map_err(|e| failed(&e))?;
    for ch in &mut out {
        ch.truncate(produced);
    }
    AudioBuffer::new(to, out)
}

/// Converts between mono and multi-channel: mono is duplicated, downmix to mono averages.
pub fn remix(buffer: &AudioBuffer, channels: usize) -> Result<AudioBuffer> {
    let from = buffer.num_channels();
    let mixed = match (from, channels) {
        (_, 0) => return Err(Error::NoChannels),
        (a, b) if a == b => return Ok(buffer.clone()),
        (1, n) => vec![buffer.channels()[0].clone(); n],
        (n, 1) => vec![
            (0..buffer.frames())
                .map(|i| buffer.channels().iter().map(|c| c[i]).sum::<f32>() / n as f32)
                .collect(),
        ],
        (from, to) => return Err(Error::UnsupportedRemix { from, to }),
    };
    AudioBuffer::new(buffer.sample_rate(), mixed)
}

/// Brings model output back to the source's sample rate, channel count and exact length,
/// so stems line up sample by sample with the original.
pub fn match_source(buffer: &AudioBuffer, source: &AudioBuffer) -> Result<AudioBuffer> {
    let resampled = resample(buffer, source.sample_rate())?;
    let mut channels = remix(&resampled, source.num_channels())?
        .channels()
        .to_vec();
    for channel in &mut channels {
        channel.resize(source.frames(), 0.0);
    }
    AudioBuffer::new(source.sample_rate(), channels)
}
