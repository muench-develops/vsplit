use std::path::{Path, PathBuf};

use vsplit_core::{Error, fade_edges};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-fade-edges").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo float WAV holding `value` in every sample.
fn write_constant(path: &Path, frames: u32, value: f32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for _ in 0..frames * 2 {
        writer.write_sample(value).unwrap();
    }
    writer.finalize().unwrap();
}

fn read(path: &Path) -> (hound::WavSpec, Vec<f32>) {
    let mut reader = hound::WavReader::open(path).unwrap();
    let samples = reader.samples::<f32>().map(Result::unwrap).collect();
    (reader.spec(), samples)
}

#[test]
fn a_constant_signal_rises_from_zero_and_falls_back_to_zero() {
    let dir = dir("constant");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write_constant(&input, RATE, 0.5);

    let out = fade_edges(&input, 10.0, 10.0, &output, None, false).unwrap();

    assert_eq!(out.path, output);
    assert!(out.level.peak_dbfs.is_some(), "{out:?}");
    let (spec, faded) = read(&output);
    assert_eq!(spec, read(&input).0);
    let left: Vec<f32> = faded.iter().step_by(2).copied().collect();
    let fade = (RATE / 100) as usize;
    assert_eq!(left.len(), RATE as usize);
    assert_eq!(left[0], 0.0);
    assert!(
        left[fade / 2] > 0.2 && left[fade / 2] < 0.3,
        "{}",
        left[fade / 2]
    );
    assert_eq!(left[fade], 0.5);
    assert_eq!(left[left.len() / 2], 0.5);
    assert_eq!(left[left.len() - 1 - fade], 0.5);
    assert_eq!(left[left.len() - 1], 0.0);
    assert_eq!(faded.chunks(2).filter(|f| f[0] != f[1]).count(), 0);
}

#[test]
fn zero_lengths_copy_the_file_sample_exact() {
    let dir = dir("zero");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write_constant(&input, 1000, 0.25);

    fade_edges(&input, 0.0, 0.0, &output, None, false).unwrap();

    assert_eq!(read(&output), read(&input));
}

#[test]
fn invalid_lengths_are_rejected_without_writing() {
    let dir = dir("invalid");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write_constant(&input, RATE / 10, 0.5);

    for (fade_in, fade_out, needle) in [
        (-1.0, 0.0, "fade_in_ms"),
        (0.0, -1.0, "fade_out_ms"),
        (60_001.0, 0.0, "fade_in_ms"),
        (0.0, f64::NAN, "fade_out_ms"),
        (60.0, 50.0, "longer than"),
    ] {
        let err = fade_edges(&input, fade_in, fade_out, &output, None, false).unwrap_err();
        assert!(
            matches!(&err, Error::InvalidParameter(m) if m.contains(needle)),
            "{fade_in} {fade_out}: {err:?}"
        );
        assert!(!output.exists());
    }
}
