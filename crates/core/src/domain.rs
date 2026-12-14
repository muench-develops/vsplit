use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// A separable source of a mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stem {
    Vocals,
    Instrumental,
    Drums,
    Bass,
    Piano,
    Guitar,
    Other,
    /// The original minus all other written stems, so the stems add up to the source.
    /// Computed after separation, never produced by a model.
    Residual,
}

impl Stem {
    /// Lowercase name, equal to the serde name; used in output file names.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vocals => "vocals",
            Self::Instrumental => "instrumental",
            Self::Drums => "drums",
            Self::Bass => "bass",
            Self::Piano => "piano",
            Self::Guitar => "guitar",
            Self::Other => "other",
            Self::Residual => "residual",
        }
    }
}

/// Identifier of a model in the registry.
///
/// Restricted to a lowercase slug because it is used as a cache directory name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ModelId(String);

impl ModelId {
    const MAX_LEN: usize = 64;

    pub fn new(id: &str) -> Result<Self> {
        Self::try_from(id.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ModelId {
    type Error = Error;

    fn try_from(id: String) -> Result<Self> {
        let starts_ok = id
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        let chars_ok = id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c));
        if starts_ok && chars_ok && id.len() <= Self::MAX_LEN {
            Ok(Self(id))
        } else {
            Err(Error::InvalidModelId(id))
        }
    }
}

impl From<ModelId> for String {
    fn from(id: ModelId) -> Self {
        id.0
    }
}

impl fmt::Display for ModelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Sample rate in Hz, always greater than 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct SampleRate(u32);

impl SampleRate {
    pub fn new(hz: u32) -> Result<Self> {
        Self::try_from(hz)
    }

    pub fn get(self) -> u32 {
        self.0
    }
}

impl TryFrom<u32> for SampleRate {
    type Error = Error;

    fn try_from(hz: u32) -> Result<Self> {
        if hz == 0 {
            Err(Error::InvalidSampleRate)
        } else {
            Ok(Self(hz))
        }
    }
}

impl From<SampleRate> for u32 {
    fn from(rate: SampleRate) -> Self {
        rate.0
    }
}

/// Planar f32 audio: one sample vector per channel, all of equal length.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioBuffer {
    sample_rate: SampleRate,
    channels: Vec<Vec<f32>>,
}

impl AudioBuffer {
    pub fn new(sample_rate: SampleRate, channels: Vec<Vec<f32>>) -> Result<Self> {
        let expected = channels.first().ok_or(Error::NoChannels)?.len();
        if let Some((channel, samples)) = channels
            .iter()
            .enumerate()
            .find(|(_, c)| c.len() != expected)
        {
            return Err(Error::ChannelLengthMismatch {
                channel,
                expected,
                actual: samples.len(),
            });
        }
        Ok(Self {
            sample_rate,
            channels,
        })
    }

    pub fn sample_rate(&self) -> SampleRate {
        self.sample_rate
    }

    pub fn num_channels(&self) -> usize {
        self.channels.len()
    }

    /// Number of samples per channel.
    pub fn frames(&self) -> usize {
        self.channels[0].len()
    }

    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.frames() as f64 / f64::from(self.sample_rate.get()))
    }

    pub fn channel(&self, index: usize) -> Option<&[f32]> {
        self.channels.get(index).map(Vec::as_slice)
    }

    pub fn channels(&self) -> &[Vec<f32>] {
        &self.channels
    }

    pub fn into_channels(self) -> Vec<Vec<f32>> {
        self.channels
    }
}

/// Encoding of written stems.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OutputFormat {
    #[serde(rename = "wav16")]
    Wav16,
    #[serde(rename = "wav24")]
    Wav24,
    #[serde(rename = "wav32f")]
    Wav32Float,
    #[serde(rename = "flac")]
    Flac,
}

impl OutputFormat {
    /// File extension without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav16 | Self::Wav24 | Self::Wav32Float => "wav",
            Self::Flac => "flac",
        }
    }

    /// Bit depth of the written samples.
    pub const fn bits_per_sample(self) -> u16 {
        match self {
            Self::Wav16 => 16,
            Self::Wav24 | Self::Flac => 24,
            Self::Wav32Float => 32,
        }
    }

    /// Lossless format that keeps the source bit depth; lossy sources (no bit depth) get 24 bit.
    pub fn matching(source_bits: Option<u32>) -> Self {
        match source_bits {
            Some(..=16) => Self::Wav16,
            Some(17..=24) | None => Self::Wav24,
            Some(_) => Self::Wav32Float,
        }
    }
}

/// Descriptive tags carried over from the source file into the stems.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Release or recording date as written in the source, e.g. `1999` or `1999-05-01`.
    pub date: Option<String>,
    pub track: Option<String>,
    pub genre: Option<String>,
}

/// Identifier of a separation job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(u64);

impl JobId {
    pub fn new(id: u64) -> Self {
        Self(id)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for JobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
