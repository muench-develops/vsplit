use std::path::{Path, PathBuf};

use vsplit_core::{Error, OutputFormat, decode, measure_levels, remove_dc};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-remove-dc").join(name);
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

fn sine(i: u32) -> f32 {
    0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin()
}

#[test]
fn the_mean_of_every_channel_is_removed() {
    let dir = dir("offset");
    let (input, output) = (dir.join("song.wav"), dir.join("song_dc.wav"));
    write_wav(&input, 2, RATE * 2, |c, i| {
        sine(i) + if c == 0 { 0.1 } else { -0.05 }
    });

    let out = remove_dc(&input, &output, None, false).unwrap();

    assert_eq!(out.path, output);
    assert_eq!(out.removed_dbfs, [Some(-20.0), Some(-26.0)]);
    let levels = measure_levels(&output).unwrap();
    assert!(
        levels.dc_offset_dbfs.is_none_or(|dc| dc < -90.0),
        "{levels:?}"
    );
    let peak = levels.peak_dbfs.unwrap();
    assert!((peak + 6.0).abs() <= 0.1, "{peak}");
    assert_eq!(out.level.peak_dbfs, levels.peak_dbfs);
    assert_eq!(decode(&output).unwrap().frames(), (RATE * 2) as usize);
    assert!(out.notes.is_empty(), "{:?}", out.notes);
}

#[test]
fn format_defaults_to_the_input_and_can_be_flac() {
    let dir = dir("format");
    let input = dir.join("song.wav");
    write_wav(&input, 1, RATE, |_, i| sine(i) + 0.1);

    let out = remove_dc(
        &input,
        &dir.join("song_dc.flac"),
        Some(OutputFormat::Flac),
        false,
    )
    .unwrap();

    assert_eq!(out.path, dir.join("song_dc.flac"));
    assert!(decode(&out.path).is_ok());
    let wav = remove_dc(&input, &dir.join("song_dc.wav"), None, false).unwrap();
    let spec = hound::WavReader::open(&wav.path).unwrap().spec();
    assert_eq!(
        (spec.bits_per_sample, spec.sample_format),
        (32, hound::SampleFormat::Float)
    );
}

#[test]
fn silence_is_copied_unchanged_with_a_note() {
    let dir = dir("silence");
    let (input, output) = (dir.join("song.wav"), dir.join("song_dc.wav"));
    write_wav(&input, 2, RATE, |_, _| 0.0);

    let out = remove_dc(&input, &output, None, false).unwrap();

    assert_eq!(out.removed_dbfs, [None, None]);
    assert!(
        out.notes.iter().any(|n| n.contains("no DC offset")),
        "{:?}",
        out.notes
    );
    assert_eq!(decode(&output).unwrap().frames(), RATE as usize);
}

#[test]
fn an_existing_output_is_kept_without_overwrite() {
    let dir = dir("exists");
    let (input, output) = (dir.join("song.wav"), dir.join("song_dc.wav"));
    write_wav(&input, 1, RATE, |_, i| sine(i) + 0.1);
    remove_dc(&input, &output, None, false).unwrap();

    let err = remove_dc(&input, &output, None, false).unwrap_err();

    assert!(matches!(err, Error::OutputExists(_)), "{err}");
    remove_dc(&input, &output, None, true).unwrap();
}
