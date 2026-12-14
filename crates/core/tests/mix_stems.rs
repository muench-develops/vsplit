use std::path::{Path, PathBuf};

use vsplit_core::{Error, MixInput, OutputFormat, decode, mix_stems};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-mix-stems").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Float WAV whose sample `i` in every channel is `f(i)`.
fn write_wav(path: &Path, channels: u16, rate: u32, frames: u32, f: impl Fn(u32) -> f32) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        for _ in 0..channels {
            writer.write_sample(f(i)).unwrap();
        }
    }
    writer.finalize().unwrap();
}

fn sine(hz: f32, amplitude: f32) -> impl Fn(u32) -> f32 {
    move |i| amplitude * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin()
}

fn input(path: &Path, gain_db: f64) -> MixInput {
    MixInput {
        path: path.to_owned(),
        gain_db,
    }
}

fn two_sines(dir: &Path, frames: u32) -> (PathBuf, PathBuf) {
    let (a, b) = (dir.join("a.wav"), dir.join("b.wav"));
    write_wav(&a, 2, RATE, frames, sine(440.0, 0.3));
    write_wav(&b, 2, RATE, frames, sine(997.0, 0.4));
    (a, b)
}

#[test]
fn gains_of_0_db_add_the_files_sample_by_sample() {
    let dir = dir("sum");
    let (a, b) = two_sines(&dir, RATE + 12_345);
    let out = dir.join("mix.wav");

    let mix = mix_stems(
        &[input(&a, 0.0), input(&b, 0.0)],
        &out,
        Some(OutputFormat::Wav32Float),
        false,
    )
    .unwrap();

    assert_eq!(mix.path, out);
    let (a, b, mix) = (
        decode(&a).unwrap(),
        decode(&b).unwrap(),
        decode(&out).unwrap(),
    );
    assert_eq!(mix.frames(), a.frames());
    for c in 0..2 {
        for i in 0..mix.frames() {
            let sum = a.channels()[c][i] + b.channels()[c][i];
            assert_eq!(mix.channels()[c][i], sum, "channel {c} frame {i}");
        }
    }
}

#[test]
fn minus_6_02_db_halves_the_share_of_a_file() {
    let dir = dir("half");
    let (a, b) = two_sines(&dir, RATE);
    let out = dir.join("mix.wav");

    mix_stems(
        &[input(&a, 0.0), input(&b, -6.02)],
        &out,
        Some(OutputFormat::Wav32Float),
        false,
    )
    .unwrap();

    let (a, b, mix) = (
        decode(&a).unwrap(),
        decode(&b).unwrap(),
        decode(&out).unwrap(),
    );
    for i in 0..mix.frames() {
        let expected = a.channels()[0][i] + 0.5 * b.channels()[0][i];
        assert!((mix.channels()[0][i] - expected).abs() < 1e-4, "frame {i}");
    }
}

#[test]
fn a_shorter_file_is_padded_with_silence() {
    let dir = dir("pad");
    let (long, short) = (dir.join("long.wav"), dir.join("short.wav"));
    write_wav(&long, 1, RATE, RATE, |_| 0.25);
    write_wav(&short, 1, RATE, 1000, |_| 0.5);
    let out = dir.join("mix.wav");

    mix_stems(
        &[input(&short, 0.0), input(&long, 0.0)],
        &out,
        Some(OutputFormat::Wav32Float),
        false,
    )
    .unwrap();

    let mix = decode(&out).unwrap();
    let samples = &mix.channels()[0];
    assert_eq!(samples.len(), RATE as usize);
    assert_eq!(samples[999], 0.75);
    assert_eq!(samples[1000], 0.25);
}

#[test]
fn different_sample_rates_or_channel_counts_are_refused() {
    let dir = dir("mismatch");
    let (a, _) = two_sines(&dir, 1000);
    let (rate, mono) = (dir.join("rate.wav"), dir.join("mono.wav"));
    write_wav(&rate, 2, 44_100, 1000, |_| 0.1);
    write_wav(&mono, 1, RATE, 1000, |_| 0.1);

    for other in [rate, mono] {
        let out = dir.join("mix.wav");
        let err = mix_stems(&[input(&a, 0.0), input(&other, 0.0)], &out, None, false).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{err:?}");
        assert!(err.to_string().contains("rate.wav") || err.to_string().contains("mono.wav"));
        assert!(!out.exists());
    }
}

#[test]
fn gains_outside_minus_60_to_plus_12_db_are_refused() {
    let dir = dir("gain");
    let (a, _) = two_sines(&dir, 1000);
    for gain in [-60.5, 12.5, f64::NAN] {
        let err = mix_stems(&[input(&a, gain)], &dir.join("mix.wav"), None, false).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{gain}: {err:?}");
    }
    for count in [0, 65] {
        let inputs = vec![input(&a, 0.0); count];
        let err = mix_stems(&inputs, &dir.join("mix.wav"), None, false).unwrap_err();
        assert!(
            matches!(err, Error::InvalidParameter(_)),
            "{count}: {err:?}"
        );
    }
}

#[test]
fn reports_levels_and_notes_clipping_in_integer_formats() {
    let dir = dir("clip");
    let (a, b) = two_sines(&dir, RATE);
    let out = dir.join("mix.wav");

    let mix = mix_stems(
        &[input(&a, 6.0), input(&b, 6.0)],
        &out,
        Some(OutputFormat::Wav16),
        false,
    )
    .unwrap();

    assert!(mix.level.peak_dbfs.unwrap() > 0.0);
    assert!(mix.level.true_peak_dbtp.is_some());
    assert!(mix.level.loudness_lufs.is_some());
    assert!(mix.level.clipped_samples > 0);
    assert!(
        mix.notes.iter().any(|n| n.contains("clipped")),
        "{:?}",
        mix.notes
    );
}

#[test]
fn keeps_an_existing_file_unless_overwrite_is_set() {
    let dir = dir("exists");
    let (a, _) = two_sines(&dir, 1000);
    let out = dir.join("mix.wav");
    std::fs::write(&out, b"keep").unwrap();

    let err = mix_stems(&[input(&a, 0.0)], &out, None, false).unwrap_err();
    assert!(matches!(err, Error::OutputExists(_)), "{err:?}");
    assert_eq!(std::fs::read(&out).unwrap(), b"keep");

    mix_stems(&[input(&a, 0.0)], &out, None, true).unwrap();
    assert_eq!(decode(&out).unwrap().frames(), 1000);
}
