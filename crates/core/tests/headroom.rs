use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, CancellationToken, Headroom, ModelId, Outcome, OutputFormat, Priority,
    SeparateRequest, Stem, decode, separate_file_with,
};

const RATE: u32 = 8_000;
/// -0.1 dBFS.
const CEILING: f32 = 0.988_553;

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-headroom").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo sine with a peak of 0.5.
fn write_input(dir: &Path) -> PathBuf {
    let path = dir.join("song.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..40_000 {
        let x = (i as f32 * 0.25).sin() * 0.5;
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
    path
}

fn scaled(block: &AudioBuffer, gain: f32) -> AudioBuffer {
    let channels = block
        .channels()
        .iter()
        .map(|c| c.iter().map(|x| x * gain).collect())
        .collect();
    AudioBuffer::new(block.sample_rate(), channels).unwrap()
}

/// Vocals peak at 1.5 (+3.5 dBFS), the instrumental at 0.5.
fn run(name: &str, format: OutputFormat, headroom: Headroom) -> Outcome {
    let dir = out_dir(name);
    let request = SeparateRequest {
        input: write_input(&dir),
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals, Stem::Instrumental],
        format: Some(format),
        out_dir: dir,
        overwrite: true,
        max_memory_mb: Some(64),
        priority: Priority::default(),
        threads: None,
        naming: None,
        combine: false,
        device: Default::default(),
        headroom,
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        skip_silent: false,
        band_limits: Vec::new(),
        ensemble: Vec::new(),
        reuse: false,
        target_lufs: None,
    };
    separate_file_with(
        &request,
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![
                (Stem::Vocals, scaled(block, 3.0)),
                (Stem::Instrumental, scaled(block, 1.0)),
            ])
        },
        &Default::default(),
        &mut |_| {},
    )
    .unwrap()
}

fn peak(path: &Path) -> f32 {
    decode(path)
        .unwrap()
        .channels()
        .iter()
        .flatten()
        .fold(0.0, |p, x| p.max(x.abs()))
}

#[test]
fn clipping_without_headroom_is_reported_per_stem() {
    let outcome = run("off", OutputFormat::Wav16, Headroom::Off);

    let [vocals, instrumental] = &outcome.levels[..] else {
        panic!("one level per stem: {:?}", outcome.levels);
    };
    assert_eq!(vocals.stem, "vocals");
    assert!((vocals.peak_dbfs.unwrap() - 3.52).abs() < 0.01);
    assert!(vocals.clipped_samples > 0);
    assert!((instrumental.peak_dbfs.unwrap() + 6.02).abs() < 0.01);
    assert_eq!(instrumental.clipped_samples, 0);
    assert_eq!(outcome.gain, None);
    assert!(
        outcome
            .notes
            .iter()
            .any(|n| n.contains("vocals") && n.contains("+3.5 dBFS")),
        "{:?}",
        outcome.notes
    );
    assert!(!outcome.notes.iter().any(|n| n.contains("instrumental")));
}

#[test]
fn normalize_lowers_all_stems_by_the_same_factor_without_clipping() {
    let outcome = run("normalize", OutputFormat::Wav16, Headroom::Normalize);

    let gain = outcome.gain.unwrap();
    assert!((gain - CEILING / 1.5).abs() < 1e-4);
    assert!(outcome.levels.iter().all(|l| l.clipped_samples == 0));
    assert!(outcome.notes.is_empty(), "{:?}", outcome.notes);
    let (vocals, instrumental) = (peak(&outcome.outputs[0]), peak(&outcome.outputs[1]));
    assert!(
        vocals <= CEILING + 1e-4 && vocals > CEILING - 1e-3,
        "{vocals}"
    );
    assert!((instrumental - 0.5 * gain).abs() < 1e-3, "{instrumental}");
}

#[test]
fn normalize_leaves_quiet_stems_alone() {
    let dir = out_dir("quiet");
    let request = SeparateRequest {
        input: write_input(&dir),
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals],
        format: Some(OutputFormat::Wav24),
        out_dir: dir,
        overwrite: true,
        max_memory_mb: Some(64),
        priority: Priority::default(),
        threads: None,
        naming: None,
        combine: false,
        device: Default::default(),
        headroom: Headroom::Normalize,
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        skip_silent: false,
        band_limits: Vec::new(),
        ensemble: Vec::new(),
        reuse: false,
        target_lufs: None,
    };
    let outcome = separate_file_with(
        &request,
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![(Stem::Vocals, block.clone())])
        },
        &Default::default(),
        &mut |_| {},
    )
    .unwrap();

    assert_eq!(outcome.gain, Some(1.0));
    assert!((peak(&outcome.outputs[0]) - 0.5).abs() < 1e-4);
}

#[test]
fn normalize_never_touches_an_existing_spool_file() {
    let dir = out_dir("spool-exists");
    let spool = dir.join("song_vocals.wav.spool");
    std::fs::write(&spool, b"keep").unwrap();
    let request = SeparateRequest {
        input: write_input(&dir),
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals],
        format: Some(OutputFormat::Wav16),
        out_dir: dir,
        overwrite: true,
        max_memory_mb: Some(64),
        priority: Priority::default(),
        threads: None,
        naming: None,
        combine: false,
        device: Default::default(),
        headroom: Headroom::Normalize,
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        skip_silent: false,
        band_limits: Vec::new(),
        ensemble: Vec::new(),
        reuse: false,
        target_lufs: None,
    };

    let result = separate_file_with(
        &request,
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![(Stem::Vocals, block.clone())])
        },
        &Default::default(),
        &mut |_| {},
    );

    assert!(result.is_err());
    assert_eq!(std::fs::read(&spool).unwrap(), b"keep");
}

#[test]
fn float_output_is_never_clipped_but_still_measured() {
    let outcome = run("float", OutputFormat::Wav32Float, Headroom::Off);

    assert!((outcome.levels[0].peak_dbfs.unwrap() - 3.52).abs() < 0.01);
    assert_eq!(outcome.levels[0].clipped_samples, 0);
    // Nothing clipped in the file, but it will once converted to a fixed-point format.
    let [note] = &outcome.notes[..] else {
        panic!("{:?}", outcome.notes);
    };
    assert!(
        note.starts_with("vocals has a true peak of +3.5 dBTP"),
        "{note}"
    );
    assert!((peak(&outcome.outputs[0]) - 1.5).abs() < 1e-4);
}
