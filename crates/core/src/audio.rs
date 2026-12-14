use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTag};

use crate::domain::{AudioBuffer, SampleRate, Tags};
use crate::error::{Error, Result};

/// Decoded audio plus the source properties stems should keep.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    pub audio: AudioBuffer,
    /// Bit depth of lossless sources; `None` for lossy codecs.
    pub bits_per_sample: Option<u32>,
    pub tags: Tags,
}

/// Decodes the first audio track of a file (WAV, FLAC, MP3, AAC/M4A/MP4/MOV, OGG/Vorbis,
/// MKV/WebM) into planar f32 at its original sample rate and channel count.
pub fn decode(path: &Path) -> Result<AudioBuffer> {
    decode_source(path).map(|d| d.audio)
}

/// Like [`decode`], but also returns the source bit depth and descriptive tags.
pub fn decode_source(path: &Path) -> Result<Decoded> {
    let mut reader = SourceReader::open(path)?;
    let mut channels = vec![Vec::new(); reader.channels];
    while let Some(chunk) = reader.next_chunk()? {
        for (out, plane) in channels.iter_mut().zip(chunk) {
            out.extend(plane);
        }
    }
    Ok(Decoded {
        audio: AudioBuffer::new(reader.sample_rate, channels)?,
        bits_per_sample: reader.bits_per_sample,
        tags: reader.tags,
    })
}

/// Length of the first audio track from the file header, without decoding it; `None`
/// if the header does not tell.
pub fn audio_duration(path: &Path) -> Result<Option<Duration>> {
    let reader = SourceReader::open(path)?;
    let rate = f64::from(reader.sample_rate.get());
    Ok(reader
        .frames
        .map(|frames| Duration::from_secs_f64(frames as f64 / rate)))
}

/// Decodes the first audio track of a file packet by packet, so long files never need to
/// fit into memory at once.
pub(crate) struct SourceReader {
    packets: Packets,
    /// Decoded ahead in [`open`](Self::open) to learn rate and channels.
    first: Option<Vec<Vec<f32>>>,
    pub sample_rate: SampleRate,
    pub channels: usize,
    /// Frame count from the container, if it states one.
    pub frames: Option<u64>,
    /// Bit depth of lossless sources; `None` for lossy codecs.
    pub bits_per_sample: Option<u32>,
    pub tags: Tags,
}

impl SourceReader {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| Error::Open {
            path: path.to_owned(),
            reason: e.to_string(),
        })?;
        if file.metadata().is_ok_and(|m| m.len() == 0) {
            return Err(Error::EmptyAudio(path.to_owned()));
        }
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| unsupported(path, &e))?;

        let no_track = || Error::NoAudioTrack(path.to_owned());
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(no_track)?;
        let (track_id, frames) = (track.id, track.num_frames);
        if frames == Some(0) {
            return Err(Error::EmptyAudio(path.to_owned()));
        }
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(no_track)?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| unsupported(path, &e))?;
        let (bits_per_sample, rate) = (params.bits_per_sample, params.sample_rate);
        let channels = params.channels.as_ref().map_or(0, |c| c.count());
        // shortcut: symphonia 0.6.1 drops WAV INFO lists, so WAV sources yield no tags; parse them ourselves if users need it.
        let tags = format
            .metadata()
            .skip_to_latest()
            .map(read_tags)
            .unwrap_or_default();
        let mut packets = Packets {
            path: path.to_owned(),
            format,
            decoder,
            track_id,
        };
        let first = packets.next()?;
        let rate = first.as_ref().map(|(_, rate)| *rate).or(rate);
        let rate = rate.ok_or_else(|| corrupt(path, &"unknown sample rate"))?;
        Ok(Self {
            channels: first.as_ref().map_or(channels, |(planes, _)| planes.len()),
            first: first.map(|(planes, _)| planes),
            packets,
            sample_rate: SampleRate::new(rate)?,
            frames,
            bits_per_sample,
            tags,
        })
    }

    /// Next decoded chunk as planar channels, `None` at the end of the track.
    ///
    /// Every chunk has [`channels`](Self::channels) channels; a stream that changes its
    /// channel count is reported as corrupt.
    pub(crate) fn next_chunk(&mut self) -> Result<Option<Vec<Vec<f32>>>> {
        let chunk = match self.first.take() {
            Some(first) => Some(first),
            None => self.packets.next()?.map(|(planes, _)| planes),
        };
        match chunk {
            Some(planes) if planes.len() != self.channels => Err(corrupt(
                &self.packets.path,
                &format!(
                    "channel count changed from {} to {}",
                    self.channels,
                    planes.len()
                ),
            )),
            chunk => Ok(chunk),
        }
    }
}

struct Packets {
    path: PathBuf,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
}

impl Packets {
    /// Decodes the next packet of the track into planar channels and their sample rate.
    fn next(&mut self) -> Result<Option<(Vec<Vec<f32>>, u32)>> {
        while let Some(packet) = self
            .format
            .next_packet()
            .map_err(|e| corrupt(&self.path, &e))?
        {
            if packet.track_id != self.track_id {
                continue;
            }
            // shortcut: one corrupt packet fails the whole file; skip DecodeError packets once lossy test fixtures exist.
            let decoded = self
                .decoder
                .decode(&packet)
                .map_err(|e| corrupt(&self.path, &e))?;
            let mut planes = Vec::new();
            decoded.copy_to_vecs_planar(&mut planes);
            return Ok(Some((planes, decoded.spec().rate())));
        }
        Ok(None)
    }
}

fn corrupt(path: &Path, reason: &dyn std::fmt::Display) -> Error {
    Error::Decode {
        path: path.to_owned(),
        reason: reason.to_string(),
    }
}

fn unsupported(path: &Path, reason: &dyn std::fmt::Display) -> Error {
    Error::UnsupportedFormat {
        path: path.to_owned(),
        reason: reason.to_string(),
    }
}

fn read_tags(revision: &MetadataRevision) -> Tags {
    let mut tags = Tags::default();
    for tag in &revision.media.tags {
        match &tag.std {
            Some(StandardTag::TrackTitle(title)) => tags.title = Some(title.to_string()),
            Some(StandardTag::Artist(artist)) => tags.artist = Some(artist.to_string()),
            Some(StandardTag::Album(album)) => tags.album = Some(album.to_string()),
            Some(StandardTag::RecordingDate(date) | StandardTag::ReleaseDate(date)) => {
                tags.date = Some(date.to_string())
            }
            Some(StandardTag::TrackNumber(track)) => tags.track = Some(track.to_string()),
            Some(StandardTag::Genre(genre)) => tags.genre = Some(genre.to_string()),
            _ => {}
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_with_another_channel_count_is_corrupt() {
        let path = std::env::temp_dir().join("vsplit-reader-channels.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 8_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..200 {
            writer.write_sample(0_i16).unwrap();
        }
        writer.finalize().unwrap();
        let mut reader = SourceReader::open(&path).unwrap();
        reader.first = Some(vec![vec![0.0; 10]]);

        let err = reader.next_chunk().err();

        assert!(matches!(err, Some(Error::Decode { .. })), "{err:?}");
    }
}
