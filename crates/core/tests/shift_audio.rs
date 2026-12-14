use std::path::{Path, PathBuf};

use vsplit_core::{Error, align_offset, decode, measure_levels, shift_audio};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-shift-audio").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Float WAV whose sample `i` in channel `c` is `f(c, i)`.
fn write_wav(path: &Path, channels: u16, frames: u32, f: impl Fn(u16, u32) -> f32) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        for c in 0..channels {
            writer.write_sample(f(c, i)).unwrap();
        }
    }
    writer.finalize().unwrap();
}

/// Sine sweep, so the cross-correlation has a single clear peak.
fn sweep(i: u32) -> f32 {
    let t = i as f32 / RATE as f32;
    0.5 * (std::f32::consts::TAU * (200.0 + 400.0 * t) * t).sin()
}

fn samples(path: &Path) -> Vec<f32> {
    hound::WavReader::open(path)
        .unwrap()
        .into_samples::<f32>()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_positive_offset_delays_the_audio_and_keeps_the_length() {
    let dir = dir("positive");
    let (input, output) = (dir.join("song.wav"), dir.join("song_shifted.wav"));
    write_wav(&input, 2, RATE * 2, |_, i| sweep(i));

    let out = shift_audio(&input, 10.0, &output, None, false).unwrap();

    assert_eq!(out.path, output);
    assert_eq!(out.offset_frames, 480);
    assert_eq!(decode(&output).unwrap().frames(), (RATE * 2) as usize);
    let report = align_offset(&input, &output, 0.1).unwrap();
    assert!(
        report.offset_frames.unwrap().abs_diff(480) <= 1,
        "{report:?}"
    );
    let shifted = samples(&output);
    assert!(shifted[..2 * 480].iter().all(|&x| x == 0.0));
    assert_eq!(
        out.level.peak_dbfs,
        measure_levels(&output).unwrap().peak_dbfs
    );
}

#[test]
fn a_negative_offset_cuts_the_start_and_pads_the_end() {
    let dir = dir("negative");
    let (input, output) = (dir.join("song.wav"), dir.join("song_shifted.wav"));
    write_wav(&input, 1, RATE * 2, |_, i| sweep(i));

    let out = shift_audio(&input, -10.0, &output, None, false).unwrap();

    assert_eq!(out.offset_frames, -480);
    let report = align_offset(&input, &output, 0.1).unwrap();
    assert!(
        report.offset_frames.unwrap().abs_diff(-480) <= 1,
        "{report:?}"
    );
    let (original, shifted) = (samples(&input), samples(&output));
    assert_eq!(shifted.len(), original.len());
    assert_eq!(shifted[..shifted.len() - 480], original[480..]);
    assert!(shifted[shifted.len() - 480..].iter().all(|&x| x == 0.0));
}

#[test]
fn a_zero_offset_copies_the_samples_bit_exact() {
    let dir = dir("zero");
    let (input, output) = (dir.join("song.wav"), dir.join("song_shifted.wav"));
    write_wav(&input, 2, RATE, |c, i| {
        sweep(i) * if c == 0 { 1.0 } else { -0.3 }
    });

    let out = shift_audio(&input, 0.0, &output, None, false).unwrap();

    assert_eq!(out.offset_frames, 0);
    assert_eq!(samples(&output), samples(&input));
}

#[test]
fn offsets_beyond_ten_seconds_or_the_file_are_rejected() {
    let dir = dir("limits");
    let (input, output) = (dir.join("song.wav"), dir.join("song_shifted.wav"));
    write_wav(&input, 1, RATE, |_, i| sweep(i));

    for offset_ms in [10_001.0, -10_001.0, f64::NAN, 1_000.0, -2_000.0] {
        let err = shift_audio(&input, offset_ms, &output, None, false).unwrap_err();
        assert!(
            matches!(err, Error::InvalidParameter(_)),
            "{offset_ms}: {err}"
        );
    }
    assert!(!output.exists());
}
