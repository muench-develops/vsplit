use std::path::{Path, PathBuf};

use vsplit_core::{Error, compare_to_reference};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("vsplit-compare-to-reference")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 440 Hz sine of `amplitude` over `frames`.
fn sine(frames: u32, amplitude: f32) -> Vec<f32> {
    (0..frames)
        .map(|i| amplitude * (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin())
        .collect()
}

/// Deterministic uniform noise in -amplitude..amplitude.
fn noise(frames: u32, amplitude: f32) -> Vec<f32> {
    let mut state = 0x1234_5678_u32;
    (0..frames)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            amplitude * ((state >> 8) as f32 / (1u32 << 23) as f32 - 1.0)
        })
        .collect()
}

/// Float WAV at `rate` with one plane per channel.
fn write_at(path: &Path, rate: u32, planes: &[&[f32]]) {
    let spec = hound::WavSpec {
        channels: planes.len() as u16,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..planes[0].len() {
        for plane in planes {
            writer.write_sample(plane[i]).unwrap();
        }
    }
    writer.finalize().unwrap();
}

fn write(path: &Path, left: &[f32], right: &[f32]) {
    write_at(path, RATE, &[left, right]);
}

fn scaled(samples: &[f32], gain: f32) -> Vec<f32> {
    samples.iter().map(|x| x * gain).collect()
}

#[test]
fn identical_files_score_very_high_and_half_amplitude_only_loses_sdr() {
    let dir = dir("identical");
    let tone = sine(RATE, 0.5);
    let (reference, same, half) = (
        dir.join("ref.wav"),
        dir.join("same.wav"),
        dir.join("half.wav"),
    );
    write(&reference, &tone, &tone);
    write(&same, &tone, &tone);
    write(&half, &scaled(&tone, 0.5), &scaled(&tone, 0.5));

    let identical = compare_to_reference(&same, &reference).unwrap();
    assert!(identical.sdr_db >= 100.0, "{identical:?}");
    assert!(identical.si_sdr_db >= 100.0, "{identical:?}");
    assert_eq!(identical.frames_compared, u64::from(RATE));
    assert_eq!(identical.channels.len(), 2);
    assert!(identical.notes.is_empty(), "{identical:?}");

    let halved = compare_to_reference(&half, &reference).unwrap();
    assert!(halved.si_sdr_db >= 100.0, "{halved:?}");
    assert!((halved.sdr_db - 6.02).abs() <= 0.05, "{halved:?}");
}

#[test]
fn noise_at_a_known_distance_gives_that_sdr_in_its_channel() {
    let dir = dir("noise");
    let tone = sine(RATE, 0.5);
    // Sine power 0.125, uniform noise power a²/3: a = sqrt(0.00375) puts it 20 dB below.
    let noisy: Vec<f32> = tone
        .iter()
        .zip(noise(RATE, 0.00375_f32.sqrt()))
        .map(|(s, n)| s + n)
        .collect();
    let (reference, estimate) = (dir.join("ref.wav"), dir.join("noisy.wav"));
    write(&reference, &tone, &tone);
    write(&estimate, &tone, &noisy);

    let report = compare_to_reference(&estimate, &reference).unwrap();

    assert_eq!(report.channels[0].channel, 0);
    assert!(report.channels[0].sdr_db >= 100.0, "{report:?}");
    assert!(
        (report.channels[1].sdr_db - 20.0).abs() <= 0.5,
        "{report:?}"
    );
    // Same error energy over twice the reference energy: 3 dB above the noisy channel.
    assert!((report.sdr_db - 23.0).abs() <= 0.5, "{report:?}");
    assert_eq!(report.sdr_db, (report.sdr_db * 100.0).round() / 100.0);
}

#[test]
fn different_lengths_compare_the_shorter_one_and_say_so() {
    let dir = dir("length");
    let (reference, estimate) = (dir.join("ref.wav"), dir.join("short.wav"));
    let tone = sine(RATE, 0.5);
    write(&reference, &tone, &tone);
    let short = &tone[..1000];
    write(&estimate, short, short);

    let report = compare_to_reference(&estimate, &reference).unwrap();

    assert_eq!(report.frames_compared, 1000);
    assert!(report.sdr_db >= 100.0, "{report:?}");
    assert_eq!(report.notes.len(), 1, "{report:?}");
}

#[test]
fn other_sample_rate_or_channel_count_is_invalid() {
    let dir = dir("format");
    let tone = sine(RATE, 0.5);
    let reference = dir.join("ref.wav");
    write(&reference, &tone, &tone);
    let (other_rate, mono) = (dir.join("44k.wav"), dir.join("mono.wav"));
    write_at(&other_rate, 44_100, &[&tone, &tone]);
    write_at(&mono, RATE, &[&tone]);

    for estimate in [other_rate, mono] {
        let err = compare_to_reference(&estimate, &reference).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{err:?}");
    }
}

#[test]
fn silent_reference_is_invalid() {
    let dir = dir("silent");
    let tone = sine(RATE, 0.5);
    let silence = vec![0.0; RATE as usize];
    let (reference, estimate) = (dir.join("silent.wav"), dir.join("tone.wav"));
    write(&reference, &silence, &silence);
    write(&estimate, &tone, &tone);

    let err = compare_to_reference(&estimate, &reference).unwrap_err();

    assert!(matches!(err, Error::InvalidParameter(_)), "{err:?}");
}
