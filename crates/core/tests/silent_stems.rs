use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, CancellationToken, Headroom, ModelId, Outcome, OutputFormat, Priority,
    SeparateRequest, Stem, decode, separate_file_with,
};

const RATE: u32 = 8_000;

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-silent").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo sine with a peak of 0.5, an RMS of -9.03 dBFS.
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

/// The first model stem is `loud` times the mix, the second `1e-5` times the mix.
fn run(name: &str, stems: Vec<Stem>, loud: f32, combine: bool, skip_silent: bool) -> Outcome {
    let dir = out_dir(name);
    let model_stems: Vec<Stem> = stems
        .iter()
        .copied()
        .filter(|s| *s != Stem::Residual)
        .collect();
    let request = SeparateRequest {
        input: write_input(&dir),
        model: ModelId::new("fake").unwrap(),
        stems,
        format: Some(OutputFormat::Wav32Float),
        out_dir: dir,
        overwrite: false,
        max_memory_mb: Some(64),
        priority: Priority::default(),
        threads: None,
        naming: None,
        combine,
        device: Default::default(),
        headroom: Headroom::Off,
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        ensemble: Vec::new(),
        skip_silent,
        band_limits: Vec::new(),
        reuse: false,
        target_lufs: None,
    };
    separate_file_with(
        &request,
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![
                (model_stems[0], scaled(block, loud)),
                (model_stems[1], scaled(block, 1e-5)),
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

fn names(outcome: &Outcome) -> Vec<String> {
    outcome
        .outputs
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn nearly_silent_stem_is_measured_and_noted() {
    let outcome = run(
        "note",
        vec![Stem::Vocals, Stem::Instrumental],
        1.0,
        false,
        false,
    );

    let [vocals, instrumental] = &outcome.levels[..] else {
        panic!("one level per stem: {:?}", outcome.levels);
    };
    assert!((vocals.rms_dbfs.unwrap() + 9.03).abs() < 0.05, "{vocals:?}");
    assert!(
        (instrumental.rms_dbfs.unwrap() + 109.03).abs() < 0.05,
        "{instrumental:?}"
    );
    // Two channels at -9.03 dBFS RMS add up to about -6 LUFS; -109 dBFS is under the -70 LUFS gate.
    let lufs = vocals.loudness_lufs.unwrap();
    assert!((-7.0..-5.0).contains(&lufs), "{vocals:?}");
    assert_eq!(instrumental.loudness_lufs, None);
    assert_eq!(
        outcome.notes,
        vec!["instrumental is nearly silent (-109.0 dBFS RMS)"]
    );
    assert_eq!(
        names(&outcome),
        ["song_vocals.wav", "song_instrumental.wav"]
    );
}

#[test]
fn skip_silent_leaves_out_the_silent_stem_but_keeps_the_residual_right() {
    let outcome = run(
        "skip",
        vec![Stem::Vocals, Stem::Drums, Stem::Residual],
        0.5,
        false,
        true,
    );

    assert_eq!(names(&outcome), ["song_vocals.wav", "song_residual.wav"]);
    let dir = outcome.outputs[0].parent().unwrap();
    let mut left: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, ["song.wav", "song_residual.wav", "song_vocals.wav"]);
    assert_eq!(outcome.levels.len(), 2);
    assert_eq!(
        outcome.notes,
        vec!["drums is nearly silent (-109.0 dBFS RMS); not written"]
    );
    // mix - 0.5 mix - 1e-5 mix
    assert!((peak(&outcome.outputs[1]) - 0.25).abs() < 1e-4);
}

#[test]
fn skip_silent_keeps_a_combined_file_that_is_not_silent() {
    let outcome = run("combine", vec![Stem::Vocals, Stem::Drums], 1.0, true, true);

    assert_eq!(names(&outcome), ["song_vocals+drums.wav"]);
    assert!(outcome.notes.is_empty(), "{:?}", outcome.notes);
}
