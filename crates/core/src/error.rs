use std::path::PathBuf;

use serde::Serialize;
use thiserror::Error;

use crate::domain::{JobId, ModelId, Stem};
use crate::preset::Preset;

/// Central error type of `vsplit-core`.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("sample rate must be greater than 0")]
    InvalidSampleRate,
    #[error(
        "invalid model id {0:?}: use 1-64 chars of a-z, 0-9, '-', '_', '.', starting with a-z or 0-9"
    )]
    InvalidModelId(String),
    #[error("audio buffer needs at least one channel")]
    NoChannels,
    #[error("channel {channel} has {actual} samples, expected {expected}")]
    ChannelLengthMismatch {
        channel: usize,
        expected: usize,
        actual: usize,
    },
    #[error("cannot open {}: {reason}", .path.display())]
    Open { path: PathBuf, reason: String },
    #[error("unsupported or unrecognized audio format: {} ({reason})", .path.display())]
    UnsupportedFormat { path: PathBuf, reason: String },
    #[error("no decodable audio track in {}", .0.display())]
    NoAudioTrack(PathBuf),
    #[error("no audio samples in {}: the file is empty", .0.display())]
    EmptyAudio(PathBuf),
    #[error("corrupt audio in {}: {reason}", .path.display())]
    Decode { path: PathBuf, reason: String },
    #[error("resampling failed: {0}")]
    Resample(String),
    #[error("cannot remix {from} channels to {to}: only mono to/from multi-channel is supported")]
    UnsupportedRemix { from: usize, to: usize },
    #[error("output directory {} does not exist or is not a directory", .0.display())]
    InvalidOutputDir(PathBuf),
    #[error("input path {} has no file name", .0.display())]
    InvalidInputName(PathBuf),
    #[error("{} already exists; allow overwriting to replace it", .0.display())]
    OutputExists(PathBuf),
    #[error("the output needs {needed} bytes, but only {free} bytes are free on its drive")]
    InsufficientDiskSpace { needed: u64, free: u64 },
    #[error("encoding failed: {0}")]
    Encode(String),
    #[error("cannot write {}: {reason}", .path.display())]
    Write { path: PathBuf, reason: String },
    #[error("invalid model manifest: {0}")]
    Manifest(String),
    #[error("unknown model {0}")]
    UnknownModel(ModelId),
    #[error("no known model produces the stems of preset {0:?}; see list_models")]
    NoModelForPreset(Preset),
    #[error("download of {url} failed: {reason}")]
    Download { url: String, reason: String },
    #[error("checksum mismatch for model {model}: expected {expected}, got {actual}")]
    Checksum {
        model: ModelId,
        expected: String,
        actual: String,
    },
    #[error("model {0} has no download; export it locally and import it (import_model)")]
    ImportRequired(ModelId),
    #[error("model {0} has research-only or restricted weights; accept its license explicitly")]
    LicenseNotAccepted(ModelId),
    #[error("model {0} is not installed and offline mode is on")]
    Offline(ModelId),
    #[error("model {0} is not installed")]
    NotInstalled(ModelId),
    #[error("invalid STFT parameters: {0}")]
    InvalidStft(String),
    #[error("model {0} cannot be run for separation yet")]
    UnsupportedModel(ModelId),
    #[error("model {model} has no stem {stem:?}")]
    UnsupportedStem { model: ModelId, stem: Stem },
    #[error("inference failed: {0}")]
    Inference(String),
    #[error("cancelled")]
    Cancelled,
    #[error("no reference cases (sub-directories with mixture.wav) in {}", .0.display())]
    NoReferences(PathBuf),
    #[error("stem {0} differs from the original in sample rate, channels or length")]
    StemMismatch(usize),
    #[error("out of memory while separating; lower max_memory_mb or close other programs")]
    OutOfMemory,
    #[error("max_memory_mb must be at least {min_mb}")]
    MemoryBudget { min_mb: u64 },
    #[error("invalid preview: {0}")]
    InvalidPreview(String),
    #[error("invalid naming scheme {0}")]
    InvalidNaming(String),
    #[error("invalid parameter: {0}")]
    InvalidParameter(String),
    #[error("internal error: the job crashed")]
    Crashed,
    #[error("unknown batch {0}")]
    UnknownBatch(u64),
    #[error("unknown job {0}")]
    UnknownJob(JobId),
    #[error(
        "{} does not exist or is outside the allowed directories (VSPLIT_ALLOWED_DIRS)",
        .0.display()
    )]
    PathNotAllowed(PathBuf),
    #[error("invalid pipeline: {0}")]
    InvalidPipeline(String),
    #[error("pipeline step {step} ({kind}) failed: {source}")]
    PipelineStep {
        step: usize,
        kind: &'static str,
        source: Box<Error>,
    },
    #[error("pipeline step {0} has no model yet")]
    StepUnavailable(&'static str),
}

impl Error {
    /// Stable snake_case name of the variant, e.g. `out_of_memory`, for scripts and agents.
    pub fn code(&self) -> String {
        let debug = format!("{self:?}");
        let name = debug
            .split(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or_default();
        let mut code = String::new();
        for (i, c) in name.chars().enumerate() {
            if c.is_uppercase() && i > 0 {
                code.push('_');
            }
            code.push(c.to_ascii_lowercase());
        }
        code
    }

    /// What the user can do about the error.
    pub fn hint(&self) -> &'static str {
        match self {
            Self::Open { .. } => "check the path and that the file is not open in another program",
            Self::UnsupportedFormat { .. } => {
                "convert the file to WAV, FLAC or MP3; copy-protected (DRM) files cannot be read"
            }
            Self::NoAudioTrack(_) => "the file holds no audio track; extract the audio first",
            Self::EmptyAudio(_) => "the file has no audio; use a file with a length above zero",
            Self::Decode { .. } => "the file is damaged; export or download it again",
            Self::OutOfMemory => "lower max_memory_mb, close other programs or use a smaller model",
            Self::MemoryBudget { .. } => "raise max_memory_mb to at least the named minimum",
            Self::InvalidOutputDir(_) | Self::Write { .. } => {
                "use an existing folder you can write to; vsplit doctor checks write access"
            }
            Self::OutputExists(_) => "allow overwriting or choose another output folder",
            Self::InsufficientDiskSpace { .. } => {
                "choose another output folder or free up disk space"
            }
            Self::UnknownModel(_) | Self::InvalidModelId(_) | Self::NoModelForPreset(_) => {
                "list the known models with list_models (CLI: vsplit models list)"
            }
            Self::UnsupportedModel(_) | Self::UnsupportedStem { .. } => {
                "pick a model and stems from list_stems"
            }
            Self::Download { .. } => "check the internet connection and try again",
            Self::Checksum { .. } => "download the model again; the file was damaged or changed",
            Self::Offline(_) => "download the model once while online, or turn offline mode off",
            Self::NotInstalled(_) => {
                "download or import the model first (download_model, import_model)"
            }
            Self::ImportRequired(_) => {
                "export it with the script in tools/export, then run vsplit models import <model> <file> (docs/models.md)"
            }
            Self::LicenseNotAccepted(_) => {
                "read license_note in list_models, then repeat with accept_license (CLI: --accept-license)"
            }
            Self::Manifest(_) => "the model registry is broken; reinstall vsplit",
            Self::Inference(_) | Self::Crashed => {
                "run vsplit doctor and report the error with its output if it repeats"
            }
            Self::Cancelled => "start the job again if the cancellation was not intended",
            Self::PathNotAllowed(_) => "add the folder to VSPLIT_ALLOWED_DIRS",
            Self::PipelineStep { source, .. } => source.hint(),
            Self::StepUnavailable(_) => {
                "use only separate steps for now; lead_backing and dereverb wait for a model (docs/models.md)"
            }
            Self::UnknownBatch(_) | Self::UnknownJob(_) => "use an id returned by this server",
            Self::NoReferences(_) => {
                "put one folder per song with a mixture.wav into the directory"
            }
            Self::InvalidSampleRate
            | Self::NoChannels
            | Self::ChannelLengthMismatch { .. }
            | Self::Resample(_)
            | Self::UnsupportedRemix { .. }
            | Self::InvalidInputName(_)
            | Self::Encode(_)
            | Self::InvalidStft(_)
            | Self::StemMismatch(_)
            | Self::InvalidPreview(_)
            | Self::InvalidNaming(_)
            | Self::InvalidParameter(_) => "check the arguments against the tool description",
            Self::InvalidPipeline(_) => {
                "check the pipeline with pipeline_validate; see docs/architecture.md, Pipelines"
            }
        }
    }

    /// Code, message and hint, as MCP tools and `--json` output report errors.
    pub fn report(&self) -> ErrorReport {
        ErrorReport {
            code: self.code(),
            message: self.to_string(),
            hint: self.hint(),
        }
    }
}

/// An [`enum@Error`] as structured data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ErrorReport {
    pub code: String,
    pub message: String,
    pub hint: &'static str,
}

/// Result alias with the core [`enum@Error`].
pub type Result<T> = std::result::Result<T, Error>;
