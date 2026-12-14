//! Multi-step pipelines: separate, then post-process single tracks, e.g. lead/backing
//! vocals or reverb removal, keeping intermediate tracks on request.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::VERSION;
use crate::audio::decode_source;
use crate::domain::{AudioBuffer, ModelId, OutputFormat, Stem};
use crate::download::ModelCache;
use crate::encode::{DEFAULT_NAMING, StemWriter, named_path, output_path, write_file};
use crate::error::{Error, Result};
use crate::job::{DEFAULT_OVERLAP, Outcome};
use crate::registry::{ModelInfo, Registry};
use crate::run_info::file_sha256;
use crate::segment::CancellationToken;
use crate::separate::{Separator, separate};

/// Name of the input track every pipeline starts from.
pub const MIX: &str = "mix";

/// Steps run in order; each reads one named track and adds its output tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pipeline {
    pub steps: Vec<Step>,
    /// Also write tracks that a later step consumes.
    #[serde(default)]
    pub keep_intermediates: bool,
}

/// One pipeline step; `input` is [`MIX`] or an output track of an earlier step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// Model separation; outputs are the stem names. No `stems` means every model stem.
    Separate {
        #[serde(default = "mix")]
        input: String,
        model: ModelId,
        #[serde(default)]
        stems: Vec<Stem>,
    },
    /// Splits vocals into `lead` and `backing`.
    LeadBacking {
        #[serde(default = "mix")]
        input: String,
    },
    /// Splits a track into `dry` and `reverb`.
    Dereverb {
        #[serde(default = "mix")]
        input: String,
    },
}

fn mix() -> String {
    MIX.to_owned()
}

impl Step {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Separate { .. } => "separate",
            Self::LeadBacking { .. } => "lead_backing",
            Self::Dereverb { .. } => "dereverb",
        }
    }

    pub fn input(&self) -> &str {
        match self {
            Self::Separate { input, .. }
            | Self::LeadBacking { input }
            | Self::Dereverb { input } => input,
        }
    }

    /// Names of the tracks the step produces, in order.
    pub fn outputs(&self) -> Vec<String> {
        let names: Vec<&str> = match self {
            Self::Separate { stems, .. } => stems.iter().map(|s| s.as_str()).collect(),
            Self::LeadBacking { .. } => vec!["lead", "backing"],
            Self::Dereverb { .. } => vec!["dry", "reverb"],
        };
        names.into_iter().map(String::from).collect()
    }
}

/// A validated pipeline with its tracks.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PipelinePlan {
    /// The pipeline with the stems of every separate step filled in.
    pub pipeline: Pipeline,
    /// Tracks no later step consumes; always written.
    pub finals: Vec<String>,
    /// Tracks a later step consumes; written with `keep_intermediates`.
    pub intermediates: Vec<String>,
}

impl Pipeline {
    pub fn from_toml(text: &str) -> Result<Self> {
        toml::from_str(text).map_err(|e| Error::InvalidPipeline(e.message().to_owned()))
    }

    /// Checks inputs, models, stems and track names against `registry`.
    pub fn validate(&self, registry: &Registry) -> Result<PipelinePlan> {
        if self.steps.is_empty() {
            return Err(Error::InvalidPipeline("no steps".into()));
        }
        let mut pipeline = self.clone();
        let mut tracks = vec![MIX.to_owned()];
        let mut consumed = vec![false];
        for (i, step) in pipeline.steps.iter_mut().enumerate() {
            let kind = step.kind();
            let invalid = |why: String| {
                Err(Error::InvalidPipeline(format!(
                    "step {} ({kind}): {why}",
                    i + 1
                )))
            };
            let Some(input) = tracks.iter().position(|t| t == step.input()) else {
                return invalid(format!("unknown input track {:?}", step.input()));
            };
            consumed[input] = true;
            if let Step::Separate { model, stems, .. } = step {
                let Some(info) = registry.get(model) else {
                    return invalid(format!("unknown model {model}"));
                };
                if stems.is_empty() {
                    stems.clone_from(&info.stems);
                }
                if let Some(stem) = stems.iter().find(|s| !info.offered_stems().contains(s)) {
                    return invalid(format!("model {model} has no stem {}", stem.as_str()));
                }
            }
            for name in step.outputs() {
                if tracks.contains(&name) {
                    return invalid(format!("track {name:?} exists already"));
                }
                tracks.push(name);
                consumed.push(false);
            }
        }
        let split = |used: bool| -> Vec<String> {
            tracks
                .iter()
                .zip(&consumed)
                .skip(1)
                .filter(|&(_, &c)| c == used)
                .map(|(t, _)| t.clone())
                .collect()
        };
        Ok(PipelinePlan {
            finals: split(false),
            intermediates: split(true),
            pipeline,
        })
    }
}

/// Ready-made pipelines as (id, name, TOML).
const BUILTIN: [(&str, &str, &str); 3] = [
    (
        "lead_backing",
        "Lead and backing vocals",
        r#"
[[steps]]
kind = "separate"
model = "spleeter-2stems"

[[steps]]
kind = "lead_backing"
input = "vocals"
"#,
    ),
    (
        "dereverb_vocals",
        "Vocals without reverb",
        r#"
[[steps]]
kind = "separate"
model = "spleeter-2stems"

[[steps]]
kind = "dereverb"
input = "vocals"
"#,
    ),
    (
        "vocals_then_instruments",
        "Vocals first, then drums, bass and other from the instrumental",
        r#"
[[steps]]
kind = "separate"
model = "spleeter-2stems"

[[steps]]
kind = "separate"
input = "instrumental"
model = "umx-hq"
stems = ["drums", "bass", "other"]
"#,
    ),
];

/// A ready-made pipeline and what this machine lacks to run it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PipelineEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub pipeline: Pipeline,
    /// Models of `separate` steps that are not installed, each once.
    pub missing_models: Vec<ModelId>,
    /// Kinds of steps that have no model yet, see [`run_step`].
    pub unavailable_steps: Vec<&'static str>,
}

impl PipelineEntry {
    pub fn is_ready(&self) -> bool {
        self.missing_models.is_empty() && self.unavailable_steps.is_empty()
    }
}

/// The ready-made pipelines; `installed` tells which models are in the cache.
pub fn builtin_pipelines(
    registry: &Registry,
    installed: &dyn Fn(&ModelInfo) -> bool,
) -> Vec<PipelineEntry> {
    BUILTIN
        .iter()
        .map(|&(id, name, toml)| {
            let pipeline = Pipeline::from_toml(toml).expect("builtin pipelines parse");
            let mut entry = PipelineEntry {
                id,
                name,
                pipeline,
                missing_models: Vec::new(),
                unavailable_steps: Vec::new(),
            };
            for step in &entry.pipeline.steps {
                match step {
                    Step::Separate { model, .. } => {
                        let ready = registry.get(model).is_some_and(installed);
                        if !ready && !entry.missing_models.contains(model) {
                            entry.missing_models.push(model.clone());
                        }
                    }
                    other => entry.unavailable_steps.push(other.kind()),
                }
            }
            entry
        })
        .collect()
}

/// Input of [`run_pipeline`].
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineRequest {
    pub input: PathBuf,
    pub out_dir: PathBuf,
    pub pipeline: Pipeline,
    /// `None` keeps the source bit depth.
    pub format: Option<OutputFormat>,
    pub overwrite: bool,
}

/// Sidecar `<title>.vsplit-pipeline.json`: everything needed to repeat a pipeline run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineRunInfo {
    pub vsplit_version: String,
    pub source_sha256: String,
    /// Resolved pipeline, see [`PipelinePlan::pipeline`].
    pub pipeline: Pipeline,
    /// Model id to the SHA-256 pinning its files.
    pub model_sha256: BTreeMap<String, String>,
    pub format: OutputFormat,
}

/// Runs one step on `audio` and returns its tracks in the order of [`Step::outputs`].
pub type StepRunner<'a> =
    dyn FnMut(&Step, &AudioBuffer, &CancellationToken) -> Result<Vec<AudioBuffer>> + 'a;

/// Runs a step with the real models; `lead_backing` and `dereverb` have none yet.
pub fn run_step(
    step: &Step,
    audio: &AudioBuffer,
    registry: &Registry,
    cache: &ModelCache,
    cancel: &CancellationToken,
) -> Result<Vec<AudioBuffer>> {
    let Step::Separate { model, stems, .. } = step else {
        return Err(Error::StepUnavailable(step.kind()));
    };
    let info = registry
        .get(model)
        .ok_or_else(|| Error::UnknownModel(model.clone()))?;
    let dir = cache.install(info, |_, _| {})?;
    let mut separator = Separator::load(info, &dir)?;
    let tracks = separate(
        audio,
        &mut separator,
        stems,
        DEFAULT_OVERLAP,
        cancel,
        |_| {},
    )?;
    Ok(tracks.into_iter().map(|(_, buf)| buf).collect())
}

/// [`run_pipeline_with`] using [`run_step`].
pub fn run_pipeline(
    request: &PipelineRequest,
    registry: &Registry,
    cache: &ModelCache,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    run_pipeline_with(
        request,
        registry,
        &mut |step, audio, cancel| run_step(step, audio, registry, cache, cancel),
        cancel,
        progress,
    )
}

/// Validates and runs the pipeline with `run_step`, then writes the final tracks (all
/// tracks with `keep_intermediates`) and the [`PipelineRunInfo`] sidecar. A failing step
/// stops the run with [`Error::PipelineStep`] before anything is written.
///
/// shortcut: holds the whole song and every track in memory; stream blocks like
/// `separate_file` once real post-processing models exist.
pub fn run_pipeline_with(
    request: &PipelineRequest,
    registry: &Registry,
    run_step: &mut StepRunner,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    if !request.out_dir.is_dir() {
        return Err(Error::InvalidOutputDir(request.out_dir.clone()));
    }
    let plan = request.pipeline.validate(registry)?;
    let source = decode_source(&request.input)?;
    let format = request
        .format
        .unwrap_or_else(|| OutputFormat::matching(source.bits_per_sample));
    let steps = &plan.pipeline.steps;
    let mut tracks: HashMap<String, AudioBuffer> = HashMap::from([(MIX.to_owned(), source.audio)]);
    for (i, step) in steps.iter().enumerate() {
        cancel.checkpoint()?;
        let names = step.outputs();
        let outputs = run_step(step, &tracks[step.input()], cancel)
            .and_then(|out| match out.len() == names.len() {
                true => Ok(out),
                false => Err(Error::Inference(format!(
                    "step returned {} tracks, expected {}",
                    out.len(),
                    names.len()
                ))),
            })
            .map_err(|e| match e {
                Error::Cancelled => e,
                e => Error::PipelineStep {
                    step: i + 1,
                    kind: step.kind(),
                    source: Box::new(e),
                },
            })?;
        tracks.extend(names.into_iter().zip(outputs));
        progress((i + 1) as f32 / steps.len() as f32);
    }
    let written: Vec<(String, &AudioBuffer)> = steps
        .iter()
        .flat_map(Step::outputs)
        .filter(|t| plan.pipeline.keep_intermediates || plan.finals.contains(t))
        .map(|t| (t.clone(), &tracks[&t]))
        .collect();
    // All files are opened first, so an existing one stops the run before any is written.
    let writers = written
        .iter()
        .map(|(name, audio)| {
            let path = named_path(
                DEFAULT_NAMING,
                &request.input,
                name,
                format,
                &request.out_dir,
            )?;
            let (rate, channels) = (audio.sample_rate(), audio.num_channels());
            StemWriter::create(
                path,
                format,
                rate,
                channels,
                &source.tags,
                request.overwrite,
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let mut outputs = Vec::new();
    for (mut writer, (_, audio)) in writers.into_iter().zip(&written) {
        writer.write(audio.channels())?;
        outputs.push(writer.finish()?);
    }
    outputs.push(write_sidecar(request, registry, plan.pipeline, format)?);
    Ok(outputs.into())
}

fn write_sidecar(
    request: &PipelineRequest,
    registry: &Registry,
    pipeline: Pipeline,
    format: OutputFormat,
) -> Result<PathBuf> {
    let model_sha256 = pipeline
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Separate { model, .. } => registry.get(model),
            _ => None,
        })
        .map(|m| (m.id.to_string(), m.sha256.clone()))
        .collect();
    let info = PipelineRunInfo {
        vsplit_version: VERSION.to_owned(),
        source_sha256: file_sha256(&request.input)?,
        pipeline,
        model_sha256,
        format,
    };
    let path = output_path(&request.input, &request.out_dir, ".vsplit-pipeline.json")?;
    let json = serde_json::to_vec_pretty(&info).expect("plain data always serializes");
    write_file(&path, &json, request.overwrite)?;
    Ok(path)
}
