use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, Backend, CancellationToken, EnsembleMember, ModelId, OutputFormat, Priority,
    Registry, SeparateRequest, Stem, average_backends, check_ensemble, common_stems, decode,
    ensemble_members, separate_file_with,
};

const RATE: u32 = 8_000;
const FRAMES: usize = 400_000;

fn id(s: &str) -> ModelId {
    ModelId::new(s).unwrap()
}

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-ensemble").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_input(dir: &Path) -> PathBuf {
    let path = dir.join("song.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..FRAMES {
        let t = i as f32 / RATE as f32;
        writer.write_sample((t * 440.0).sin() * 0.5).unwrap();
        writer.write_sample((t * 97.0).cos() * 0.3).unwrap();
    }
    writer.finalize().unwrap();
    path
}

fn request(input: PathBuf, dir: PathBuf, stems: Vec<Stem>) -> SeparateRequest {
    SeparateRequest {
        input,
        model: id("a"),
        stems,
        format: Some(OutputFormat::Wav32Float),
        out_dir: dir,
        overwrite: true,
        max_memory_mb: Some(64),
        priority: Priority::default(),
        threads: None,
        naming: None,
        combine: false,
        device: Default::default(),
        headroom: Default::default(),
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        skip_silent: false,
        band_limits: Vec::new(),
        ensemble: Vec::new(),
        reuse: false,
        target_lufs: None,
    }
}

/// Vocals are `factor` times the block; records the length of every block it sees.
fn scaled<'a>(factor: f32, blocks: &'a mut Vec<usize>) -> Box<Backend<'a>> {
    Box::new(move |block, _, progress| {
        blocks.push(block.frames());
        progress(1.0);
        let channels = block
            .channels()
            .iter()
            .map(|c| c.iter().map(|x| x * factor).collect())
            .collect();
        Ok(vec![(
            Stem::Vocals,
            AudioBuffer::new(block.sample_rate(), channels).unwrap(),
        )])
    })
}

/// Runs two scaled backends with `weights` and returns the largest deviation of each
/// written stem from `expected` times the input, plus the progress values.
fn run(name: &str, stems: Vec<Stem>, weights: [f32; 2], expected: &[f32]) -> Vec<f32> {
    let dir = out_dir(name);
    let input = write_input(&dir);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let mut progress = Vec::new();
    let outcome = separate_file_with(
        &request(input.clone(), dir, stems),
        &mut average_backends(vec![
            (scaled(0.2, &mut a), weights[0]),
            (scaled(0.4, &mut b), weights[1]),
        ]),
        &CancellationToken::new(),
        &mut |p| progress.push(p),
    )
    .unwrap();
    assert_eq!(a, b, "both models see the same blocks");
    assert!(a.len() > 1, "input must span several blocks");
    assert!(outcome.peak_memory_mb.unwrap() <= 64);
    let source = decode(&input).unwrap();
    for (path, factor) in outcome.outputs.iter().zip(expected) {
        let stem = decode(path).unwrap();
        assert_eq!(stem.frames(), source.frames());
        let error = stem
            .channels()
            .iter()
            .zip(source.channels())
            .flat_map(|(s, x)| s.iter().zip(x).map(|(s, x)| (s - x * factor).abs()))
            .fold(0.0, f32::max);
        assert!(error < 1e-6, "{path:?}: max error {error}");
    }
    progress
}

#[test]
fn equal_weights_average_the_stems() {
    let progress = run("equal", vec![Stem::Vocals], [0.5, 0.5], &[0.3]);

    assert!(progress.windows(2).all(|w| w[0] <= w[1]), "{progress:?}");
    assert!((progress.last().unwrap() - 1.0).abs() < 1e-3);
}

#[test]
fn weights_shift_the_average() {
    run("weighted", vec![Stem::Vocals], [0.75, 0.25], &[0.25]);
}

#[test]
fn residual_is_the_mix_minus_the_averaged_stems() {
    run(
        "residual",
        vec![Stem::Vocals, Stem::Residual],
        [0.5, 0.5],
        &[0.3, 0.7],
    );
}

#[test]
fn members_default_to_equal_weights() {
    let members = ensemble_members(vec![id("a"), id("b"), id("c")], None).unwrap();

    let weights: Vec<f32> = members.iter().map(|m| m.weight).collect();
    assert_eq!(weights, [1.0 / 3.0; 3]);
    assert_eq!(members[1].model, id("b"));
}

#[test]
fn invalid_members_are_rejected() {
    for (models, weights) in [
        (vec![id("a")], None),
        (vec![id("a"); 9], None),
        (vec![id("a"), id("b")], Some(vec![0.5])),
        (vec![id("a"), id("b")], Some(vec![0.5, 0.4])),
        (vec![id("a"), id("b")], Some(vec![1.5, -0.5])),
        (vec![id("a"), id("b")], Some(vec![f32::NAN, 0.5])),
    ] {
        let error = ensemble_members(models.clone(), weights.clone()).unwrap_err();
        assert_eq!(error.code(), "invalid_parameter", "{models:?} {weights:?}");
    }
}

const MANIFEST: &str = r#"
default = "a"

[[models]]
id = "a"
name = "Model A"
stems = ["vocals", "drums", "bass"]
sample_rate = 44100
bandwidth_hz = 22050
url = "https://example.org/a.onnx"
sha256 = "d54561979bd2e08a51e7dbd99ac36bb47564e089eefd403636dbca93e811bba2"
license = "MIT"
commercial_use = true
strengths = "a"
weaknesses = "a"
sources = ["https://example.org/a"]
realtime_factor = 0.05
memory_mb = 300
vram_mb = "unknown"

[[models]]
id = "b"
name = "Model B"
stems = ["bass", "vocals", "other"]
sample_rate = 22050
bandwidth_hz = 11025
url = "https://example.org/b.onnx"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
license = "MIT"
commercial_use = true
strengths = "b"
weaknesses = "b"
sources = ["https://example.org/b"]
realtime_factor = 0.1
memory_mb = 500
vram_mb = "unknown"
"#;

fn members() -> Vec<EnsembleMember> {
    ensemble_members(vec![id("a"), id("b")], None).unwrap()
}

#[test]
fn common_stems_are_those_every_model_produces() {
    let registry = Registry::from_toml(MANIFEST).unwrap();

    assert_eq!(
        common_stems(&members(), &registry).unwrap(),
        [Stem::Vocals, Stem::Bass, Stem::Instrumental]
    );
}

#[test]
fn stems_outside_the_common_set_are_rejected_with_the_common_stems() {
    let registry = Registry::from_toml(MANIFEST).unwrap();

    let models = check_ensemble(&members(), &[Stem::Vocals, Stem::Residual], &registry).unwrap();
    let error = check_ensemble(&members(), &[Stem::Vocals, Stem::Drums], &registry).unwrap_err();

    assert_eq!(models.len(), 2);
    assert_eq!(error.code(), "invalid_parameter");
    let message = error.to_string();
    assert!(
        message.contains("drums") && message.contains("vocals, bass"),
        "{message}"
    );
}

#[test]
fn unknown_ensemble_models_are_rejected() {
    let registry = Registry::from_toml(MANIFEST).unwrap();
    let members = ensemble_members(vec![id("a"), id("zzz")], None).unwrap();

    let error = check_ensemble(&members, &[Stem::Vocals], &registry).unwrap_err();

    assert_eq!(error.code(), "unknown_model");
}
