use std::path::{Path, PathBuf};

use vsplit_core::{ClickOptions, Error, detect_clicks};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-detect-clicks").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo float WAV of a 440 Hz sine; `spikes` (frame, value), sorted by frame, replace samples in both channels.
fn write_sine(path: &Path, frames: u32, amplitude: f32, spikes: &[(u32, f32)]) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        let x = spikes.binary_search_by_key(&i, |s| s.0).map_or_else(
            |_| amplitude * (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin(),
            |k| spikes[k].1,
        );
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn three_single_sample_spikes_give_three_clicks_at_their_times() {
    let path = dir("spikes").join("sine.wav");
    let spikes = [
        (RATE / 2, 0.8),
        (RATE * 12 / 10, -0.8),
        (RATE * 19 / 10, 0.8),
    ];
    write_sine(&path, 2 * RATE, 0.3, &spikes);
    let report = detect_clicks(&path, &ClickOptions::default()).unwrap();
    assert_eq!(report.count, 3, "{report:?}");
    for (click, expected) in report.clicks.iter().zip([0.5, 1.2, 1.9]) {
        assert!((click.time_s - expected).abs() <= 0.001, "{click:?}");
        assert!(click.strength_db >= 20.0, "{click:?}");
    }
}

#[test]
fn clean_sine_gives_no_clicks() {
    let path = dir("clean").join("sine.wav");
    write_sine(&path, 2 * RATE, 0.3, &[]);
    let report = detect_clicks(&path, &ClickOptions::default()).unwrap();
    assert_eq!(report.count, 0, "{report:?}");
    assert!(report.clicks.is_empty());
}

#[test]
fn silence_gives_no_clicks() {
    let path = dir("silence").join("silence.wav");
    write_sine(&path, RATE, 0.0, &[]);
    assert_eq!(
        detect_clicks(&path, &ClickOptions::default())
            .unwrap()
            .count,
        0
    );
}

#[test]
fn output_is_capped_at_1000_clicks_but_count_is_complete() {
    let path = dir("many").join("sine.wav");
    // One spike every 25 ms for 30 s gives 1200 clicks.
    let spikes: Vec<(u32, f32)> = (1..=1200).map(|k| (k * RATE / 40, 0.8)).collect();
    write_sine(&path, 30 * RATE + RATE / 10, 0.3, &spikes);
    let report = detect_clicks(&path, &ClickOptions::default()).unwrap();
    assert_eq!(report.count, 1200);
    assert_eq!(report.clicks.len(), 1000);
}

#[test]
fn threshold_or_window_out_of_range_is_invalid() {
    let path = dir("invalid").join("sine.wav");
    write_sine(&path, RATE, 0.3, &[]);
    let options = [
        ClickOptions {
            threshold_db: 5.9,
            ..ClickOptions::default()
        },
        ClickOptions {
            threshold_db: 60.1,
            ..ClickOptions::default()
        },
        ClickOptions {
            window_ms: 0.5,
            ..ClickOptions::default()
        },
        ClickOptions {
            window_ms: 101.0,
            ..ClickOptions::default()
        },
    ];
    for options in options {
        let err = detect_clicks(&path, &options).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{err}");
    }
}
