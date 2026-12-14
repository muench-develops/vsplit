use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, CancellationToken, Error, Headroom, ModelId, Outcome, OutputFormat, Priority,
    Result, SeparateRequest, Stem, StemLevel, decode, separate_file_with,
};

const RATE: u32 = 8_000;

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-target-lufs").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo sine with a peak of 0.5 (about -6.7 LUFS) and one full-scale click in the middle.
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
        let x = if i == 20_000 {
            1.0
        } else {
            (i as f32 * 0.25).sin() * 0.5
        };
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
    path
}

fn mapped(block: &AudioBuffer, f: impl Fn(f32) -> f32) -> AudioBuffer {
    let channels = block
        .channels()
        .iter()
        .map(|c| c.iter().map(|&x| f(x)).collect())
        .collect();
    AudioBuffer::new(block.sample_rate(), channels).unwrap()
}

fn request(name: &str, headroom: Headroom, target_lufs: Option<f64>) -> SeparateRequest {
    let dir = out_dir(name);
    SeparateRequest {
        input: write_input(&dir),
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals, Stem::Instrumental],
        format: Some(OutputFormat::Wav32Float),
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
        target_lufs,
    }
}

/// Vocals: the sine without the click at half its level (about -12.7 LUFS, peak 0.25).
/// Instrumental: the input as is (about -6.7 LUFS, peak 1.0 from the click).
fn run(name: &str, target_lufs: Option<f64>, vocals: fn(f32) -> f32) -> Result<Outcome> {
    separate_file_with(
        &request(name, Headroom::Off, target_lufs),
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![
                (Stem::Vocals, mapped(block, vocals)),
                (Stem::Instrumental, mapped(block, |x| x)),
            ])
        },
        &Default::default(),
        &mut |_| {},
    )
}

fn half_without_click(x: f32) -> f32 {
    x.clamp(-0.5, 0.5) * 0.5
}

fn levels(outcome: &Outcome) -> [&StemLevel; 2] {
    let [vocals, instrumental] = &outcome.levels[..] else {
        panic!("one level per stem: {:?}", outcome.levels);
    };
    [vocals, instrumental]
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
fn every_stem_is_brought_to_the_target_loudness() {
    let plain = run("plain", None, half_without_click).unwrap();
    let [v0, i0] = levels(&plain);
    assert!((i0.loudness_lufs.unwrap() - v0.loudness_lufs.unwrap() - 6.0).abs() < 0.1);
    assert_eq!((v0.gain_db, i0.gain_db), (None, None));

    let outcome = run("target", Some(-20.0), half_without_click).unwrap();

    for (level, before) in levels(&outcome).into_iter().zip([v0, i0]) {
        let lufs = level.loudness_lufs.unwrap();
        assert!((lufs + 20.0).abs() <= 0.2, "{}: {lufs}", level.stem);
        let gain_db = level.gain_db.unwrap();
        assert!((-20.0 - before.loudness_lufs.unwrap() - gain_db).abs() <= 0.2);
    }
    assert_eq!(outcome.gain, None);
    assert!(
        outcome.notes.iter().any(|n| n.contains("no longer add up")),
        "{:?}",
        outcome.notes
    );
}

#[test]
fn the_gain_stops_at_minus_0_1_dbfs_and_says_so() {
    let outcome = run("limited", Some(-3.0), half_without_click).unwrap();

    let [vocals, instrumental] = levels(&outcome);
    assert!((vocals.loudness_lufs.unwrap() + 3.0).abs() <= 0.2);
    let reached = instrumental.loudness_lufs.unwrap();
    assert!(reached < -6.0, "{reached}");
    assert!(peak(&outcome.outputs[1]) <= 0.988_6);
    let note = format!("instrumental reaches {reached:.1} LUFS");
    assert!(
        outcome.notes.iter().any(|n| n.starts_with(&note)),
        "{note} in {:?}",
        outcome.notes
    );
    assert!(
        !outcome
            .notes
            .iter()
            .any(|n| n.starts_with("vocals reaches"))
    );
}

#[test]
fn silent_stems_stay_unchanged() {
    let outcome = run("silent", Some(-20.0), |_| 0.0).unwrap();

    let [vocals, instrumental] = levels(&outcome);
    assert_eq!((vocals.loudness_lufs, vocals.gain_db), (None, None));
    assert!((instrumental.loudness_lufs.unwrap() + 20.0).abs() <= 0.2);
}

#[test]
fn targets_outside_minus_40_to_0_lufs_are_rejected() {
    for target in [-40.5, 0.5, f64::NAN] {
        let err = run("range", Some(target), half_without_click).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{target}: {err}");
    }
}

#[test]
fn target_lufs_and_headroom_normalize_exclude_each_other() {
    let err = separate_file_with(
        &request("both", Headroom::Normalize, Some(-14.0)),
        &mut |_: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| unreachable!(),
        &Default::default(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(err, Error::InvalidParameter(_)), "{err}");
}
