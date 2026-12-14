use std::path::{Path, PathBuf};

use vsplit_core::{Error, waveform_peaks};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("vsplit-waveform-peaks")
        .join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo float WAV with `frames` frames of `amplitude` times a 997 Hz sine in both channels.
fn write_sine(path: &Path, frames: u32, amplitude: f32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        let x = amplitude * (std::f32::consts::TAU * 997.0 * i as f32 / RATE as f32).sin();
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn half_amplitude_sine_fills_every_bucket_from_minus_to_plus_half() {
    let path = dir("sine").join("sine.wav");
    write_sine(&path, 2 * RATE, 0.5);
    let waveform = waveform_peaks(&path, 10).unwrap();
    assert_eq!(waveform.duration_s, 2.0);
    assert_eq!(waveform.buckets.len(), 10);
    for bucket in &waveform.buckets {
        assert!((bucket.min + 0.5).abs() < 1e-3, "{bucket:?}");
        assert!((bucket.max - 0.5).abs() < 1e-3, "{bucket:?}");
    }
}

#[test]
fn silence_gives_zero_buckets() {
    let path = dir("silence").join("silence.wav");
    write_sine(&path, RATE, 0.0);
    let waveform = waveform_peaks(&path, 4).unwrap();
    assert_eq!(waveform.buckets.len(), 4);
    for bucket in &waveform.buckets {
        assert_eq!((bucket.min, bucket.max), (0.0, 0.0));
    }
}

#[test]
fn file_shorter_than_buckets_gives_one_bucket_per_frame() {
    let path = dir("short").join("short.wav");
    write_sine(&path, 5, 0.5);
    assert_eq!(waveform_peaks(&path, 10).unwrap().buckets.len(), 5);
}

#[test]
fn bucket_count_outside_1_to_10000_is_invalid() {
    let path = dir("invalid").join("sine.wav");
    write_sine(&path, RATE, 0.5);
    for buckets in [0, 10_001] {
        let err = waveform_peaks(&path, buckets).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{err}");
    }
}

#[test]
fn thousand_buckets_serialize_under_40_kb() {
    let path = dir("size").join("sine.wav");
    write_sine(&path, 2 * RATE, 0.3);
    let json = serde_json::to_string(&waveform_peaks(&path, 1000).unwrap()).unwrap();
    assert!(json.len() < 40_000, "{} bytes", json.len());
    assert!(
        !json.contains("0.30000"),
        "values are rounded to 4 decimals"
    );
}
