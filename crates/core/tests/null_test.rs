use std::path::{Path, PathBuf};

use vsplit_core::{Error, null_test};

const RATE: u32 = 8_000;

fn path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-null-test");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{name}.wav"))
}

/// Float WAV with the given channels at `rate`.
fn write(path: &Path, rate: u32, channels: &[Vec<f32>]) {
    let spec = hound::WavSpec {
        channels: channels.len() as u16,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..channels[0].len() {
        for channel in channels {
            writer.write_sample(channel[i]).unwrap();
        }
    }
    writer.finalize().unwrap();
}

/// Deterministic white noise in -0.25..0.25 (xorshift).
fn noise(mut state: u32, frames: u32) -> Vec<f32> {
    (0..frames)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state as f32 / u32::MAX as f32 - 0.5) * 0.5
        })
        .collect()
}

fn sine(frames: u32) -> Vec<f32> {
    (0..frames)
        .map(|i| 0.5 * (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin())
        .collect()
}

fn mono(name: &str, samples: Vec<f32>) -> PathBuf {
    let path = path(name);
    write(&path, RATE, &[samples]);
    path
}

/// Original = sine + noise, stems = sine and noise as separate files.
fn song(prefix: &str, seconds: u32) -> (PathBuf, PathBuf, PathBuf) {
    let (tone, hiss) = (sine(seconds * RATE), noise(7, seconds * RATE));
    let mix = tone.iter().zip(&hiss).map(|(a, b)| a + b).collect();
    (
        mono(&format!("{prefix}-original"), mix),
        mono(&format!("{prefix}-sine"), tone),
        mono(&format!("{prefix}-noise"), hiss),
    )
}

#[test]
fn stems_that_add_up_leave_almost_no_residual() {
    let (original, tone, hiss) = song("exact", 3);
    let report = null_test(&original, &[tone, hiss]).unwrap();
    assert!(
        report.residual_db.is_none_or(|db| db <= -90.0),
        "{report:?}"
    );
    assert!(report.notes.is_empty(), "{report:?}");
}

#[test]
fn a_missing_stem_leaves_a_loud_residual_in_the_loudest_windows() {
    let (original, tone, _) = song("missing", 3);
    let report = null_test(&original, &[tone]).unwrap();
    assert!(report.residual_db.unwrap() > -20.0, "{report:?}");
    assert!(report.residual_peak_dbfs.unwrap() > -20.0, "{report:?}");
    assert_eq!(report.windows.len(), 3, "{report:?}");
    assert!(
        report
            .windows
            .windows(2)
            .all(|w| w[0].residual_db >= w[1].residual_db),
        "{report:?}"
    );
    assert_eq!(report.windows[0].start_s.fract(), 0.0);
}

#[test]
fn an_inverted_stem_is_noted() {
    let (original, _, hiss) = song("inverted", 1);
    let flipped = mono("inverted-flipped", sine(RATE).iter().map(|x| -x).collect());
    let report = null_test(&original, &[flipped, hiss]).unwrap();
    assert!(report.residual_db.unwrap() > 0.0, "{report:?}");
    assert!(report.notes[0].contains("polarity"), "{report:?}");
}

#[test]
fn shorter_files_are_padded_with_silence() {
    let original = mono("short-original", sine(2 * RATE));
    let half = mono("short-half", sine(RATE));
    let report = null_test(&original, &[half]).unwrap();
    assert_eq!(report.windows.len(), 1, "{report:?}");
    assert_eq!(report.windows[0].start_s, 1.0, "{report:?}");
}

#[test]
fn a_silent_original_gives_no_residual_db() {
    let original = mono("silent-original", vec![0.0; RATE as usize]);
    let stem = mono("silent-stem", sine(RATE));
    let report = null_test(&original, &[stem]).unwrap();
    assert_eq!(report.residual_db, None);
    assert!(report.residual_peak_dbfs.is_some());
}

#[test]
fn stem_count_must_be_1_to_64() {
    let (original, tone, _) = song("count", 1);
    for stems in [vec![], vec![tone; 65]] {
        let err = null_test(&original, &stems).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{err:?}");
    }
}

#[test]
fn differing_rate_or_channels_are_invalid() {
    let (original, ..) = song("mismatch", 1);
    let other_rate = path("mismatch-rate");
    write(&other_rate, RATE * 2, &[sine(RATE)]);
    let stereo = path("mismatch-stereo");
    write(&stereo, RATE, &[sine(RATE), sine(RATE)]);
    for stem in [other_rate, stereo] {
        let err = null_test(&original, &[stem]).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{err:?}");
    }
}
