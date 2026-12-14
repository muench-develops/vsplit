use std::path::{Path, PathBuf};

use vsplit_core::{Error, invert_polarity};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("vsplit-invert-polarity")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo float WAV with a 440 Hz sine left and a 660 Hz sine right.
fn write_tone(path: &Path, frames: u32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        for hz in [440.0, 660.0] {
            let x = 0.5 * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin();
            writer.write_sample(x).unwrap();
        }
    }
    writer.finalize().unwrap();
}

fn read(path: &Path) -> (hound::WavSpec, Vec<f32>) {
    let mut reader = hound::WavReader::open(path).unwrap();
    let samples = reader.samples::<f32>().map(Result::unwrap).collect();
    (reader.spec(), samples)
}

#[test]
fn inverting_twice_restores_the_original_bit_for_bit() {
    let dir = dir("twice");
    let (input, once, twice) = (
        dir.join("song.wav"),
        dir.join("once.wav"),
        dir.join("twice.wav"),
    );
    write_tone(&input, RATE);

    let out = invert_polarity(&input, None, &once, None, false).unwrap();
    invert_polarity(&once, None, &twice, None, false).unwrap();

    assert_eq!(out.path, once);
    assert!(out.level.peak_dbfs.is_some(), "{out:?}");
    let (spec, original) = read(&input);
    let (inverted_spec, inverted) = read(&once);
    assert_eq!(inverted_spec, spec);
    assert_eq!(inverted, original.iter().map(|x| -x).collect::<Vec<_>>());
    assert_eq!(read(&twice).1, original);
}

#[test]
fn a_single_channel_is_inverted_and_the_other_kept() {
    let dir = dir("right");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write_tone(&input, 1000);

    invert_polarity(&input, Some(1), &output, None, false).unwrap();

    let (_, original) = read(&input);
    let (_, inverted) = read(&output);
    for (a, b) in original.chunks(2).zip(inverted.chunks(2)) {
        assert_eq!(b, [a[0], -a[1]]);
    }
}

#[test]
fn a_channel_outside_the_file_is_rejected_without_writing() {
    let dir = dir("bad-channel");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write_tone(&input, 100);

    let err = invert_polarity(&input, Some(2), &output, None, false).unwrap_err();

    assert!(
        matches!(&err, Error::InvalidParameter(m) if m.contains("channel 2") && m.contains("2 channel")),
        "{err:?}"
    );
    assert!(!output.exists());
}
