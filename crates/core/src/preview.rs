use std::fs;
use std::path::PathBuf;

use crate::audio::SourceReader;
use crate::device::Device;
use crate::domain::{ModelId, OutputFormat};
use crate::download::ModelCache;
use crate::encode::{StemWriter, output_path};
use crate::error::{Error, Result};
use crate::job::{Outcome, SeparateRequest, check_overlap, check_target_lufs, separate_file};
use crate::registry::{ModelInfo, Registry};
use crate::segment::CancellationToken;

/// Input of [`separate_preview`].
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewRequest {
    pub input: PathBuf,
    pub out_dir: PathBuf,
    /// Start of the excerpt in seconds from the beginning of the file.
    pub start_s: f64,
    /// Length of the excerpt; an excerpt past the end of the file stops there.
    pub duration_s: f64,
    /// Every model separates the same excerpt into `<out_dir>/<model id>/`.
    pub models: Vec<ModelId>,
    pub overwrite: bool,
    /// See [`SeparateRequest::overlap`].
    pub overlap: Option<f32>,
    /// See [`SeparateRequest::wiener_iterations`]; every model must accept it.
    pub wiener_iterations: u32,
    /// See [`SeparateRequest::device`]; a fallback to the CPU shows up in the notes.
    pub device: Device,
    /// See [`SeparateRequest::target_lufs`].
    pub target_lufs: Option<f64>,
}

/// Length of a preview when the caller does not choose one.
pub const DEFAULT_PREVIEW_SECONDS: f64 = 15.0;

/// Runs one separation, like [`separate_file`].
pub type Run<'a> =
    dyn FnMut(&SeparateRequest, &CancellationToken, &mut dyn FnMut(f32)) -> Result<Outcome> + 'a;

/// Separates only an excerpt of a file with each of several models, so they can be
/// compared before the whole file runs.
///
/// The excerpt is written once as `<out_dir>/<name>_preview.wav` in the bit depth of the
/// source; each model writes all its stems from it into `<out_dir>/<model id>/`, so the
/// stems of different models have the same file names. The outputs are the excerpt, then
/// every model's outputs in model order.
pub fn separate_preview(
    request: &PreviewRequest,
    registry: &Registry,
    cache: &ModelCache,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    separate_preview_with(
        request,
        registry,
        &mut |req, cancel, progress| separate_file(req, registry, cache, cancel, progress),
        cancel,
        progress,
    )
}

/// [`separate_preview`] with `run` in place of [`separate_file`].
pub fn separate_preview_with(
    request: &PreviewRequest,
    registry: &Registry,
    run: &mut Run,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    let models = preview_models(request, registry)?;
    let (excerpt, format) = write_excerpt(request)?;
    let mut outcome = Outcome::from(vec![excerpt.clone()]);
    outcome.commercial_use = Some(models.iter().all(|m| m.commercial_use));
    let count = models.len() as f32;
    for (i, model) in models.into_iter().enumerate() {
        let out_dir = request.out_dir.join(model.id.as_str());
        fs::create_dir_all(&out_dir).map_err(|e| Error::Write {
            path: out_dir.clone(),
            reason: e.to_string(),
        })?;
        let req = SeparateRequest {
            input: excerpt.clone(),
            model: model.id,
            stems: model.stems,
            format: Some(format),
            out_dir,
            overwrite: request.overwrite,
            max_memory_mb: None,
            priority: Default::default(),
            threads: None,
            naming: None,
            combine: false,
            device: request.device,
            headroom: Default::default(),
            shifts: 0,
            wiener_iterations: request.wiener_iterations,
            overlap: request.overlap,
            skip_silent: false,
            band_limits: Vec::new(),
            ensemble: Vec::new(),
            reuse: false,
            target_lufs: request.target_lufs,
        };
        let part = run(&req, cancel, &mut |p| progress((i as f32 + p) / count))?;
        outcome.outputs.extend(part.outputs);
        outcome.notes.extend(part.notes);
        outcome.peak_memory_mb = outcome.peak_memory_mb.max(part.peak_memory_mb);
    }
    Ok(outcome)
}

/// Checks the range and looks up the models before anything is written.
fn preview_models(request: &PreviewRequest, registry: &Registry) -> Result<Vec<ModelInfo>> {
    let invalid = |reason: &str| Err(Error::InvalidPreview(reason.to_owned()));
    if !(request.start_s.is_finite() && request.start_s >= 0.0) {
        return invalid("start_s must be a number of seconds, 0 or more");
    }
    if !(request.duration_s.is_finite() && request.duration_s > 0.0) {
        return invalid("duration_s must be a number of seconds greater than 0");
    }
    request.overlap.map(check_overlap).transpose()?;
    check_target_lufs(request.target_lufs, Default::default())?;
    if request.models.is_empty() {
        return invalid("name at least one model");
    }
    request
        .models
        .iter()
        .map(|id| {
            registry
                .get(id)
                .cloned()
                .ok_or_else(|| Error::UnknownModel(id.clone()))
        })
        .collect()
}

/// Copies the excerpt into `<out_dir>/<name>_preview.wav` and returns it with its format.
fn write_excerpt(request: &PreviewRequest) -> Result<(PathBuf, OutputFormat)> {
    let mut reader = SourceReader::open(&request.input)?;
    let rate = f64::from(reader.sample_rate.get());
    let frames = |seconds: f64| (seconds * rate).round() as usize;
    let (start, end) = (
        frames(request.start_s),
        frames(request.start_s + request.duration_s),
    );
    let format = OutputFormat::matching(reader.bits_per_sample);
    let suffix = format!("_preview.{}", format.extension());
    let path = output_path(&request.input, &request.out_dir, &suffix)?;
    let mut writer = StemWriter::create(
        path,
        format,
        reader.sample_rate,
        reader.channels,
        &reader.tags,
        request.overwrite,
    )?;
    let mut pos = 0;
    while pos < end
        && let Some(chunk) = reader.next_chunk()?
    {
        let len = chunk.first().map_or(0, Vec::len);
        let (from, to) = (start.clamp(pos, pos + len), end.min(pos + len));
        if from < to {
            let window: Vec<Vec<f32>> = chunk
                .iter()
                .map(|c| c[from - pos..to - pos].to_vec())
                .collect();
            writer.write(&window)?;
        }
        pos += len;
    }
    if pos <= start {
        return Err(Error::InvalidPreview(
            "start_s lies at or after the end of the audio".to_owned(),
        ));
    }
    Ok((writer.finish()?, format))
}
