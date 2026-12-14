use std::path::{Path, PathBuf};

use vsplit_core::{Error, loudest_excerpt, loudness_timeline};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("vsplit-loudness-timeline")
        .join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo float WAV of 997 Hz sine parts, each `(seconds, amplitude)`, in both channels.
fn write_parts(path: &Path, parts: &[(f32, f32)]) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    let mut i = 0_u32;
    for &(seconds, amplitude) in parts {
        for _ in 0..(seconds * RATE as f32) as u32 {
            let x = amplitude * (std::f32::consts::TAU * 997.0 * i as f32 / RATE as f32).sin();
            writer.write_sample(x).unwrap();
            writer.write_sample(x).unwrap();
            i += 1;
        }
    }
    writer.finalize().unwrap();
}

#[test]
fn short_term_loudness_follows_a_10_db_step() {
    let path = dir("step").join("step.wav");
    write_parts(&path, &[(3.0, 0.1), (3.0, 0.031_622_8)]); // -20 dBFS, then -30 dBFS
    let timeline = loudness_timeline(&path, 1.0).unwrap();
    let times: Vec<f64> = timeline.points.iter().map(|p| p.time_s).collect();
    assert_eq!(times, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    let first = timeline.points[2].short_term_lufs.unwrap();
    let second = timeline.points[5].short_term_lufs.unwrap();
    assert!((first + 20.0).abs() < 0.2, "{first}");
    assert!((first - second - 10.0).abs() <= 0.2, "{first} {second}");
    let momentary = timeline.points[0].momentary_lufs.unwrap();
    assert!((momentary + 20.0).abs() < 0.2, "{momentary}");
    assert_eq!(
        timeline.points[1].short_term_lufs, None,
        "a 3 s window is not full before 3 s"
    );
}

#[test]
fn silent_windows_have_no_value() {
    let path = dir("silence").join("silence.wav");
    write_parts(&path, &[(1.0, 0.1), (4.0, 0.0)]);
    let timeline = loudness_timeline(&path, 0.5).unwrap();
    assert_eq!(timeline.points.len(), 10);
    assert!(timeline.points[1].momentary_lufs.is_some());
    let last = timeline.points.last().unwrap();
    assert_eq!((last.momentary_lufs, last.short_term_lufs), (None, None));
}

#[test]
fn step_outside_range_or_audio_under_400_ms_is_invalid() {
    let path = dir("invalid").join("sine.wav");
    write_parts(&path, &[(1.0, 0.1)]);
    for step in [0.09, 10.1, f64::NAN] {
        let err = loudness_timeline(&path, step).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{step}: {err}");
    }
    let short = dir("invalid").join("short.wav");
    write_parts(&short, &[(0.3, 0.1)]);
    let err = loudness_timeline(&short, 0.1).unwrap_err();
    assert!(matches!(err, Error::InvalidParameter(_)), "{err}");
}

#[test]
fn more_than_10000_points_is_invalid_with_a_hint() {
    let path = dir("long").join("long.wav");
    // 1001 s of mono 8 kHz silence keeps the file at 16 MB.
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for _ in 0..1_001 * 8_000 {
        writer.write_sample(0_i16).unwrap();
    }
    writer.finalize().unwrap();
    let err = loudness_timeline(&path, 0.1).unwrap_err();
    assert!(
        matches!(&err, Error::InvalidParameter(m) if m.contains("step_s")),
        "{err}"
    );
}

#[test]
fn a_hostile_5_hz_file_ends_instead_of_looping() {
    let path = dir("hostile").join("five.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 5,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for _ in 0..10 {
        writer.write_sample(1_000_i16).unwrap();
    }
    writer.finalize().unwrap();
    // Two points can fall on the same frame here; it must still end.
    assert!(!loudness_timeline(&path, 0.1).unwrap().points.is_empty());
}

#[test]
fn the_loudest_excerpt_holds_the_tone_after_the_silence() {
    let path = dir("loudest").join("late.wav");
    write_parts(&path, &[(40.0, 0.0), (10.0, 0.1)]);
    let excerpt = loudest_excerpt(&path, 30.0).unwrap();
    assert!(
        excerpt.start_s <= 40.0 && excerpt.end_s >= 50.0,
        "{excerpt:?}"
    );
    assert_eq!(excerpt.end_s - excerpt.start_s, 30.0);
}

#[test]
fn the_loudest_excerpt_finds_a_tone_in_the_middle() {
    let path = dir("loudest").join("middle.wav");
    write_parts(&path, &[(20.0, 0.0), (10.0, 0.1), (20.0, 0.0)]);
    let excerpt = loudest_excerpt(&path, 10.0).unwrap();
    assert!((18.0..=22.0).contains(&excerpt.start_s), "{excerpt:?}");
}

#[test]
fn a_file_shorter_than_the_excerpt_starts_at_0() {
    let path = dir("loudest").join("short.wav");
    write_parts(&path, &[(1.0, 0.0), (1.0, 0.1)]);
    let excerpt = loudest_excerpt(&path, 30.0).unwrap();
    assert_eq!((excerpt.start_s, excerpt.end_s), (0.0, 2.0));
    let tiny = dir("loudest").join("tiny.wav");
    write_parts(&tiny, &[(0.1, 0.1)]);
    assert_eq!(loudest_excerpt(&tiny, 30.0).unwrap().start_s, 0.0);
}

#[test]
fn the_loudest_excerpt_needs_a_positive_length() {
    let path = dir("loudest").join("any.wav");
    write_parts(&path, &[(1.0, 0.1)]);
    for bad in [0.0, -1.0, f64::NAN] {
        let err = loudest_excerpt(&path, bad).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{err}");
    }
}
