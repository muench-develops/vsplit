use std::fs;
use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, CancellationToken, Error, ModelCache, ModelId, OutputFormat, Pipeline,
    PipelineRequest, PipelineRunInfo, Registry, Result, SampleRate, Stem, Step, Tags,
    builtin_pipelines, decode, run_pipeline, run_pipeline_with, run_step, write_stem,
};

const TOML: &str = r#"
keep_intermediates = false

[[steps]]
kind = "separate"
model = "spleeter-2stems"

[[steps]]
kind = "lead_backing"
input = "vocals"

[[steps]]
kind = "dereverb"
input = "lead"
"#;

fn pipeline() -> Pipeline {
    Pipeline::from_toml(TOML).unwrap()
}

fn workspace(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("pipeline-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Half a second of stereo noise as `<dir>/song_vocals.wav`.
fn song(dir: &Path) -> PathBuf {
    let channel: Vec<f32> = (0..4_000)
        .map(|i| ((i * 7919) % 200) as f32 / 1000.0)
        .collect();
    let audio = AudioBuffer::new(SampleRate::new(8_000).unwrap(), vec![channel; 2]).unwrap();
    let song = dir.join("song.wav");
    let tags = Tags::default();
    write_stem(
        &audio,
        &song,
        Stem::Vocals,
        OutputFormat::Wav16,
        &tags,
        dir,
        true,
    )
    .unwrap()
}

fn request(dir: &Path, pipeline: Pipeline) -> PipelineRequest {
    PipelineRequest {
        input: song(dir),
        out_dir: dir.to_owned(),
        pipeline,
        format: Some(OutputFormat::Wav32Float),
        overwrite: false,
    }
}

/// Test double for every step type: track `i` of a step is the input times `0.5 / (i + 1)`.
fn scale(step: &Step, audio: &AudioBuffer, _: &CancellationToken) -> Result<Vec<AudioBuffer>> {
    (0..step.outputs().len())
        .map(|i| {
            let gain = 0.5 / (i + 1) as f32;
            let channels = audio
                .channels()
                .iter()
                .map(|c| c.iter().map(|s| s * gain).collect())
                .collect();
            AudioBuffer::new(audio.sample_rate(), channels)
        })
        .collect()
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn builtin_pipelines_are_valid_and_name_what_this_machine_lacks() {
    let registry = Registry::builtin();
    let spleeter = ModelId::new("spleeter-2stems").unwrap();

    let nothing = builtin_pipelines(&registry, &|_| false);
    for entry in &nothing {
        assert!(entry.pipeline.validate(&registry).is_ok(), "{}", entry.id);
    }
    let lead = nothing.iter().find(|e| e.id == "lead_backing").unwrap();
    assert_eq!(lead.missing_models, std::slice::from_ref(&spleeter));
    assert_eq!(lead.unavailable_steps, ["lead_backing"]);

    let only_spleeter = builtin_pipelines(&registry, &|m| m.id == spleeter);
    let split = only_spleeter
        .iter()
        .find(|e| e.id == "vocals_then_instruments")
        .unwrap();
    assert_eq!(split.missing_models, [ModelId::new("umx-hq").unwrap()]);
    assert!(split.unavailable_steps.is_empty());
    let everything = builtin_pipelines(&registry, &|_| true);
    assert!(everything.iter().any(|e| e.is_ready()));
}

#[test]
fn toml_and_json_describe_the_same_pipeline() {
    let json = r#"{"keep_intermediates": false, "steps": [
        {"kind": "separate", "model": "spleeter-2stems"},
        {"kind": "lead_backing", "input": "vocals"},
        {"kind": "dereverb", "input": "lead"}]}"#;
    assert_eq!(serde_json::from_str::<Pipeline>(json).unwrap(), pipeline());
}

#[test]
fn unknown_fields_and_step_kinds_are_rejected() {
    let typo = TOML.replace("input = \"lead\"", "inptu = \"lead\"");
    assert!(matches!(
        Pipeline::from_toml(&typo),
        Err(Error::InvalidPipeline(_))
    ));
    let kind = TOML.replace("dereverb", "denoise");
    assert!(matches!(
        Pipeline::from_toml(&kind),
        Err(Error::InvalidPipeline(_))
    ));
}

#[test]
fn validate_resolves_stems_and_splits_final_from_intermediate_tracks() {
    let plan = pipeline().validate(&Registry::builtin()).unwrap();

    assert_eq!(plan.finals, ["instrumental", "backing", "dry", "reverb"]);
    assert_eq!(plan.intermediates, ["vocals", "lead"]);
    let Step::Separate { stems, .. } = &plan.pipeline.steps[0] else {
        panic!("first step separates")
    };
    assert_eq!(stems, &[Stem::Vocals, Stem::Instrumental]);
}

#[test]
fn validate_names_the_step_with_a_broken_input_model_stem_or_track() {
    let registry = Registry::builtin();
    let broken = [
        TOML.replace("input = \"lead\"", "input = \"drums\""),
        TOML.replace("spleeter-2stems", "no-such-model"),
        TOML.replace(
            "model = \"spleeter-2stems\"",
            "model = \"spleeter-2stems\"\nstems = [\"drums\"]",
        ),
        format!("{TOML}\n[[steps]]\nkind = \"dereverb\"\ninput = \"backing\"\n"),
        "steps = []".to_owned(),
    ];
    for text in &broken {
        let err = Pipeline::from_toml(text)
            .unwrap()
            .validate(&registry)
            .unwrap_err();
        assert!(matches!(err, Error::InvalidPipeline(_)), "{text}: {err}");
    }
    let err = Pipeline::from_toml(&broken[0])
        .unwrap()
        .validate(&registry)
        .unwrap_err();
    assert!(err.to_string().contains("step 3 (dereverb)"), "{err}");
}

#[test]
fn run_writes_only_final_tracks_and_a_sidecar_that_reproduces_the_run() {
    let dir = workspace("finals");
    let request = request(&dir, pipeline());

    let outcome = run_pipeline_with(
        &request,
        &Registry::builtin(),
        &mut scale,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();

    assert_eq!(
        names(&outcome.outputs),
        [
            "song_vocals_instrumental.wav",
            "song_vocals_backing.wav",
            "song_vocals_dry.wav",
            "song_vocals_reverb.wav",
            "song_vocals.vsplit-pipeline.json",
        ]
    );
    // instrumental = mix * 0.25, dry = (vocals = mix * 0.5) * (lead = 0.5) * 0.5.
    let mix = decode(&request.input).unwrap();
    let dry = decode(&outcome.outputs[2]).unwrap();
    let expected = mix.channels()[0][100] * 0.125;
    assert!((dry.channels()[0][100] - expected).abs() < 1e-4);

    let sidecar = fs::read(outcome.outputs.last().unwrap()).unwrap();
    let info: PipelineRunInfo = serde_json::from_slice(&sidecar).unwrap();
    let plan = request.pipeline.validate(&Registry::builtin()).unwrap();
    assert_eq!(info.pipeline, plan.pipeline);
    assert_eq!(info.format, OutputFormat::Wav32Float);
    assert_eq!(info.source_sha256.len(), 64);
    let registry = Registry::builtin();
    let spleeter = &registry.models()[0];
    assert_eq!(info.model_sha256[spleeter.id.as_str()], spleeter.sha256);
}

#[test]
fn keep_intermediates_writes_every_track() {
    let dir = workspace("intermediates");
    let mut pipeline = pipeline();
    pipeline.keep_intermediates = true;

    let outcome = run_pipeline_with(
        &request(&dir, pipeline),
        &Registry::builtin(),
        &mut scale,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();

    assert_eq!(outcome.outputs.len(), 7);
    assert!(names(&outcome.outputs).contains(&"song_vocals_lead.wav".to_owned()));
}

#[test]
fn a_failing_step_stops_the_run_names_the_step_and_writes_nothing() {
    let dir = workspace("failure");
    let request = request(&dir, pipeline());
    let mut fail_lead_backing = |step: &Step, audio: &AudioBuffer, c: &CancellationToken| match step
    {
        Step::LeadBacking { .. } => Err(Error::Inference("boom".into())),
        _ => scale(step, audio, c),
    };

    let err = run_pipeline_with(
        &request,
        &Registry::builtin(),
        &mut fail_lead_backing,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();

    assert_eq!(err.code(), "pipeline_step");
    assert!(err.to_string().contains("step 2 (lead_backing)"), "{err}");
    assert!(err.to_string().contains("boom"), "{err}");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    files.retain(|f| f != "song_vocals.wav");
    assert!(files.is_empty(), "{files:?}");
}

#[test]
fn lead_backing_and_dereverb_have_no_model_yet() {
    let audio = decode(&song(&workspace("unavailable"))).unwrap();
    let cache = ModelCache::new(workspace("unavailable-cache"));
    for step in &pipeline().steps[1..] {
        let err = run_step(
            step,
            &audio,
            &Registry::builtin(),
            &cache,
            &CancellationToken::new(),
        )
        .unwrap_err();
        assert_eq!(err.code(), "step_unavailable");
    }
}

#[test]
fn a_cancelled_run_reports_cancelled() {
    let dir = workspace("cancel");
    let cancel = CancellationToken::new();
    cancel.cancel();

    let err = run_pipeline_with(
        &request(&dir, pipeline()),
        &Registry::builtin(),
        &mut scale,
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();

    assert_eq!(err, Error::Cancelled);
}

/// Downloads the real Spleeter model (about 40 MB) into the user cache.
#[test]
#[ignore = "needs network and the Spleeter model"]
fn run_pipeline_separates_with_the_real_model() {
    let dir = workspace("real-model");
    let separate_only =
        Pipeline::from_toml("[[steps]]\nkind = \"separate\"\nmodel = \"spleeter-2stems\"\n")
            .unwrap();
    let tone: Vec<f32> = (0..44_100)
        .map(|i| 0.3 * (i as f32 * 440.0 * std::f32::consts::TAU / 44_100.0).sin())
        .collect();
    let audio = AudioBuffer::new(SampleRate::new(44_100).unwrap(), vec![tone; 2]).unwrap();
    let input = write_stem(
        &audio,
        &dir.join("tone.wav"),
        Stem::Vocals,
        OutputFormat::Wav32Float,
        &Tags::default(),
        &dir,
        true,
    )
    .unwrap();
    let request = PipelineRequest {
        input,
        ..request(&dir, separate_only)
    };
    let cache = ModelCache::new(ModelCache::default_root().unwrap());

    let outcome = run_pipeline(
        &request,
        &Registry::builtin(),
        &cache,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();

    let mix = decode(&request.input).unwrap();
    let vocals = decode(&outcome.outputs[0]).unwrap();
    let instrumental = decode(&outcome.outputs[1]).unwrap();
    let worst = (0..mix.frames())
        .map(|i| {
            (vocals.channels()[0][i] + instrumental.channels()[0][i] - mix.channels()[0][i]).abs()
        })
        .fold(0.0, f32::max);
    assert!(worst < 1e-2, "stems differ from the mix by {worst}");
}

#[test]
fn an_existing_output_stops_the_run_before_any_track_is_written() {
    let dir = workspace("exists");
    let request = request(&dir, pipeline());
    fs::write(dir.join("song_vocals_reverb.wav"), b"keep me").unwrap();

    let err = run_pipeline_with(
        &request,
        &Registry::builtin(),
        &mut scale,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();

    assert!(matches!(err, Error::OutputExists(_)), "{err}");
    assert!(!dir.join("song_vocals_instrumental.wav").exists());
    assert_eq!(
        fs::read(dir.join("song_vocals_reverb.wav")).unwrap(),
        b"keep me"
    );
}
