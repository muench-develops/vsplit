use std::path::{Path, PathBuf};

use vsplit_core::{Error, OutputFormat, decode, mid_side};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-mid-side").join(name);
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

fn sine(hz: f32, amplitude: f32, i: u32) -> f32 {
    amplitude * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin()
}

/// L = a + b, R = a - b with two different sines a and b.
fn sum_and_difference(c: u16, i: u32) -> f32 {
    let (a, b) = (sine(440.0, 0.3, i), sine(997.0, 0.2, i));
    if c == 0 { a + b } else { a - b }
}

#[test]
fn mid_is_the_common_part_and_side_the_difference() {
    let dir = dir("split");
    let input = dir.join("song.wav");
    write_wav(&input, 2, RATE + 1_234, sum_and_difference);

    let out = mid_side(&input, &dir, Some(OutputFormat::Wav32Float), false).unwrap();

    assert_eq!(
        out.files,
        [dir.join("song_mid.wav"), dir.join("song_side.wav")]
    );
    let (mid, side) = (
        decode(&out.files[0]).unwrap(),
        decode(&out.files[1]).unwrap(),
    );
    assert_eq!((mid.channels().len(), side.channels().len()), (1, 1));
    assert_eq!(mid.frames(), (RATE + 1_234) as usize);
    for (i, (m, s)) in mid.channels()[0]
        .iter()
        .zip(&side.channels()[0])
        .enumerate()
    {
        assert!((m - sine(440.0, 0.3, i as u32)).abs() < 1e-6, "frame {i}");
        assert!((s - sine(997.0, 0.2, i as u32)).abs() < 1e-6, "frame {i}");
    }
    assert_eq!(out.levels.len(), 2);
    assert_eq!(
        (out.levels[0].stem.as_str(), out.levels[1].stem.as_str()),
        ("mid", "side")
    );
    assert!(
        out.levels
            .iter()
            .all(|l| l.loudness_lufs.is_some() && l.true_peak_dbtp.is_some())
    );
    assert!(out.notes.is_empty(), "{:?}", out.notes);
}

#[test]
fn mid_plus_side_gives_back_left_and_minus_gives_right() {
    let dir = dir("reconstruct");
    let input = dir.join("song.wav");
    write_wav(&input, 2, 20_000, |c, i| {
        sine(123.0 + 300.0 * f32::from(c), 0.5, i) + 0.01 * (i % 7) as f32
    });

    let out = mid_side(&input, &dir, Some(OutputFormat::Wav32Float), false).unwrap();

    let source = decode(&input).unwrap();
    let (mid, side) = (
        decode(&out.files[0]).unwrap(),
        decode(&out.files[1]).unwrap(),
    );
    let (l, r) = (&source.channels()[0], &source.channels()[1]);
    let (m, s) = (&mid.channels()[0], &side.channels()[0]);
    for i in 0..l.len() {
        // Exact up to f32 rounding of the halves.
        assert!((m[i] + s[i] - l[i]).abs() <= f32::EPSILON, "frame {i}");
        assert!((m[i] - s[i] - r[i]).abs() <= f32::EPSILON, "frame {i}");
    }
}

#[test]
fn identical_channels_leave_a_silent_side_with_a_note() {
    let dir = dir("identical");
    let input = dir.join("song.wav");
    write_wav(&input, 2, RATE, |_, i| sine(440.0, 0.3, i));

    let out = mid_side(&input, &dir, None, false).unwrap();

    assert_eq!(out.levels[1].peak_dbfs, None);
    assert!(
        out.notes.iter().any(|n| n.contains("identical")),
        "{:?}",
        out.notes
    );
}

#[test]
fn a_mono_file_is_refused_with_a_hint() {
    let dir = dir("mono");
    let input = dir.join("song.wav");
    write_wav(&input, 1, RATE, |_, i| sine(440.0, 0.3, i));

    let err = mid_side(&input, &dir, None, false).unwrap_err();

    assert!(
        matches!(&err, Error::InvalidParameter(m) if m.contains("stereo")),
        "{err}"
    );
    assert!(!dir.join("song_mid.wav").exists());
}

#[test]
fn only_the_first_two_of_more_channels_are_used_with_a_note() {
    let dir = dir("surround");
    let input = dir.join("song.wav");
    write_wav(&input, 4, RATE, |c, i| {
        sine(200.0 * f32::from(c + 1), 0.2, i)
    });

    let out = mid_side(&input, &dir, None, false).unwrap();

    assert!(
        out.notes.iter().any(|n| n.contains("first two of 4")),
        "{:?}",
        out.notes
    );
}

#[test]
fn existing_outputs_are_kept_without_overwrite() {
    let dir = dir("exists");
    let input = dir.join("song.wav");
    write_wav(&input, 2, RATE, sum_and_difference);
    mid_side(&input, &dir, None, false).unwrap();

    let err = mid_side(&input, &dir, None, false).unwrap_err();

    assert!(matches!(err, Error::OutputExists(_)), "{err}");
    mid_side(&input, &dir, None, true).unwrap();
}
