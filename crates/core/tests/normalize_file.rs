use std::path::{Path, PathBuf};

use vsplit_core::{Error, NormalizeTarget, measure_levels, normalize_file};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("vsplit-normalize-file")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 1 kHz sine of `amplitude` over `frames`.
fn sine(frames: u32, amplitude: f32) -> Vec<f32> {
    (0..frames)
        .map(|i| amplitude * (std::f32::consts::TAU * 1000.0 * i as f32 / RATE as f32).sin())
        .collect()
}

/// Stereo float WAV with `samples` in both channels.
fn write(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for &x in samples {
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
}

fn amplitude(dbfs: f32) -> f32 {
    10f32.powf(dbfs / 20.0)
}

#[test]
fn a_peak_target_brings_the_highest_sample_to_it() {
    let dir = dir("peak");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write(&input, &sine(RATE, amplitude(-12.0)));

    let out = normalize_file(
        &input,
        &output,
        NormalizeTarget::PeakDbfs(-1.0),
        None,
        false,
    )
    .unwrap();

    assert_eq!(out.path, output);
    assert!((out.gain_db - 11.0).abs() < 0.05, "{out:?}");
    let peak = measure_levels(&output).unwrap().peak_dbfs.unwrap();
    assert!((peak + 1.0).abs() <= 0.05, "{peak}");
    assert!(out.notes.is_empty(), "{out:?}");
}

#[test]
fn a_loudness_target_is_met_as_measure_levels_reads_it() {
    let dir = dir("lufs");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write(&input, &sine(RATE * 2, amplitude(-20.0)));

    let out = normalize_file(&input, &output, NormalizeTarget::Lufs(-23.0), None, false).unwrap();

    let lufs = measure_levels(&output).unwrap().loudness_lufs.unwrap();
    assert!((lufs + 23.0).abs() <= 0.1, "{lufs}");
    assert!(out.notes.is_empty(), "{out:?}");
}

#[test]
fn a_loudness_target_beyond_full_scale_is_noted_not_limited() {
    let dir = dir("over");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    let mut samples = sine(RATE * 2, amplitude(-30.0));
    samples[100] = 0.5;
    write(&input, &samples);

    let out = normalize_file(&input, &output, NormalizeTarget::Lufs(-10.0), None, false).unwrap();

    let peak = measure_levels(&output).unwrap().peak_dbfs.unwrap();
    assert!(peak > 0.0, "{peak}");
    assert_eq!(out.notes.len(), 1, "{out:?}");
    assert!(out.notes[0].contains("dBFS"), "{out:?}");
}

#[test]
fn silence_short_audio_and_bad_targets_are_rejected_without_writing() {
    let dir = dir("invalid");
    let output = dir.join("out.wav");
    let (silent, short, song) = (
        dir.join("silent.wav"),
        dir.join("short.wav"),
        dir.join("song.wav"),
    );
    write(&silent, &sine(RATE, 0.0));
    write(&short, &sine(RATE / 4, 0.5));
    write(&song, &sine(RATE, 0.5));

    for (input, target, needle) in [
        (&silent, NormalizeTarget::PeakDbfs(-1.0), "silent"),
        (&short, NormalizeTarget::Lufs(-23.0), "loudness"),
        (&song, NormalizeTarget::PeakDbfs(0.5), "peak_dbfs"),
        (&song, NormalizeTarget::PeakDbfs(-61.0), "peak_dbfs"),
        (&song, NormalizeTarget::Lufs(-71.0), "lufs"),
        (&song, NormalizeTarget::Lufs(f64::NAN), "lufs"),
    ] {
        let err = normalize_file(input, &output, target, None, false).unwrap_err();
        assert!(
            matches!(&err, Error::InvalidParameter(m) if m.contains(needle)),
            "{target:?}: {err:?}"
        );
        assert!(!output.exists());
    }
}
