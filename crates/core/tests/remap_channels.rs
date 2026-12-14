use std::path::{Path, PathBuf};

use vsplit_core::{ChannelMode, Error, measure_levels, remap_channels};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("vsplit-remap-channels")
        .join(name);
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

fn tone(c: u16, i: u32) -> f32 {
    let hz = if c == 0 { 440.0 } else { 660.0 };
    0.5 * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin()
}

fn read(path: &Path) -> (hound::WavSpec, Vec<f32>) {
    let mut reader = hound::WavReader::open(path).unwrap();
    let samples = reader.samples::<f32>().map(Result::unwrap).collect();
    (reader.spec(), samples)
}

#[test]
fn left_to_both_fills_a_silent_right_channel() {
    let dir = dir("left-to-both");
    let (input, output) = (dir.join("song.wav"), dir.join("song_left_to_both.wav"));
    write_wav(
        &input,
        2,
        RATE,
        |c, i| if c == 0 { tone(0, i) } else { 0.0 },
    );

    let out = remap_channels(&input, ChannelMode::LeftToBoth, &output, None, false).unwrap();

    assert_eq!(out.path, output);
    assert!(out.level.peak_dbfs.is_some(), "{out:?}");
    let (spec, samples) = read(&output);
    assert_eq!((spec.channels, spec.sample_rate), (2, RATE));
    assert_eq!(samples.len(), 2 * RATE as usize);
    for frame in samples.chunks(2) {
        assert_eq!(frame[0], frame[1]);
    }
    assert_eq!(samples[200], tone(0, 100));
    let levels = measure_levels(&output).unwrap();
    assert!(
        !levels.notes.iter().any(|n| n.contains("silent")),
        "{levels:?}"
    );
}

#[test]
fn right_to_both_copies_the_right_channel() {
    let dir = dir("right-to-both");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write_wav(&input, 2, 1000, tone);

    remap_channels(&input, ChannelMode::RightToBoth, &output, None, false).unwrap();

    let (_, samples) = read(&output);
    for (i, frame) in samples.chunks(2).enumerate() {
        assert_eq!(frame, [tone(1, i as u32); 2]);
    }
}

#[test]
fn swapping_twice_restores_the_original_bit_for_bit() {
    let dir = dir("swap");
    let (input, once, twice) = (
        dir.join("song.wav"),
        dir.join("once.wav"),
        dir.join("twice.wav"),
    );
    write_wav(&input, 2, RATE, tone);

    remap_channels(&input, ChannelMode::Swap, &once, None, false).unwrap();
    remap_channels(&once, ChannelMode::Swap, &twice, None, false).unwrap();

    let (_, original) = read(&input);
    let (_, swapped) = read(&once);
    assert_eq!((swapped[0], swapped[1]), (original[1], original[0]));
    assert_eq!(read(&twice).1, original);
}

#[test]
fn mono_sum_writes_the_mean_of_both_channels_as_one_channel() {
    let dir = dir("mono-sum");
    let (input, output) = (dir.join("song.wav"), dir.join("mono.wav"));
    write_wav(&input, 2, 1000, |c, _| if c == 0 { 0.5 } else { 0.25 });

    remap_channels(&input, ChannelMode::MonoSum, &output, None, false).unwrap();

    let (spec, samples) = read(&output);
    assert_eq!(spec.channels, 1);
    assert_eq!(samples, vec![0.375; 1000]);
}

#[test]
fn only_stereo_files_are_accepted() {
    let dir = dir("not-stereo");
    for channels in [1, 3] {
        let input = dir.join(format!("{channels}ch.wav"));
        write_wav(&input, channels, 100, |_, _| 0.1);

        let err = remap_channels(&input, ChannelMode::Swap, &dir.join("out.wav"), None, false)
            .unwrap_err();

        assert!(
            matches!(&err, Error::InvalidParameter(m) if m.contains("stereo") && m.contains(&format!("{channels} channel"))),
            "{err:?}"
        );
    }
}
