use std::path::{Path, PathBuf};

use vsplit_core::{Error, decode, trim_silence};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-trim-silence").join(name);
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
    0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin() + 0.1
}

fn samples(path: &Path) -> Vec<f32> {
    hound::WavReader::open(path)
        .unwrap()
        .into_samples::<f32>()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn silent_edges_are_cut_down_to_the_pad() {
    let dir = dir("edges");
    let (input, output) = (dir.join("song.wav"), dir.join("song_trimmed.wav"));
    let (lead, tone, tail) = (RATE / 2, RATE, RATE / 4);
    write_wav(&input, 2, lead + tone + tail, |c, i| {
        let loud = (lead..lead + tone).contains(&i);
        if loud && (c == 0 || i > lead) {
            sine(i)
        } else {
            0.0
        }
    });

    let out = trim_silence(&input, -60.0, 10.0, &output, None, false).unwrap();

    assert_eq!(out.path, output);
    let pad = RATE / 100;
    assert_eq!(decode(&output).unwrap().frames(), (tone + 2 * pad) as usize);
    assert!((out.removed_start_s - 0.49).abs() <= 0.001, "{out:?}");
    assert!((out.removed_end_s - 0.24).abs() <= 0.001, "{out:?}");
    let (original, trimmed) = (samples(&input), samples(&output));
    let skip = 2 * (lead - pad) as usize;
    assert_eq!(trimmed, original[skip..skip + trimmed.len()]);
}

#[test]
fn a_file_without_silence_is_copied_sample_exact() {
    let dir = dir("none");
    let (input, output) = (dir.join("song.wav"), dir.join("song_trimmed.wav"));
    write_wav(&input, 1, RATE, |_, i| sine(i));

    let out = trim_silence(&input, -60.0, 10.0, &output, None, false).unwrap();

    assert_eq!(samples(&output), samples(&input));
    assert_eq!((out.removed_start_s, out.removed_end_s), (0.0, 0.0));
}

#[test]
fn the_threshold_decides_what_counts_as_silence() {
    let dir = dir("threshold");
    let (input, output) = (dir.join("song.wav"), dir.join("song_trimmed.wav"));
    // -40 dBFS hiss before the tone survives -60 dBFS but not -30 dBFS.
    write_wav(
        &input,
        1,
        2 * RATE,
        |_, i| {
            if i < RATE { 0.01 } else { sine(i) }
        },
    );

    let kept = trim_silence(&input, -60.0, 0.0, &output, None, false).unwrap();
    let cut = trim_silence(&input, -30.0, 0.0, &output, None, true).unwrap();

    assert_eq!(kept.removed_start_s, 0.0);
    assert_eq!(cut.removed_start_s, 1.0);
    assert_eq!(decode(&output).unwrap().frames(), RATE as usize);
}

#[test]
fn pure_silence_is_rejected_without_writing_a_file() {
    let dir = dir("silence");
    let (input, output) = (dir.join("song.wav"), dir.join("song_trimmed.wav"));
    write_wav(&input, 2, RATE, |_, _| 0.0005);

    let err = trim_silence(&input, -60.0, 10.0, &output, None, false).unwrap_err();

    assert!(
        matches!(&err, Error::InvalidParameter(m) if m.contains("nothing above the threshold")),
        "{err}"
    );
    assert!(!output.exists());
}

#[test]
fn out_of_range_parameters_are_rejected() {
    let dir = dir("limits");
    let (input, output) = (dir.join("song.wav"), dir.join("song_trimmed.wav"));
    write_wav(&input, 1, RATE, |_, i| sine(i));

    for (threshold, pad) in [
        (0.5, 10.0),
        (-121.0, 10.0),
        (f64::NAN, 10.0),
        (-60.0, -1.0),
        (-60.0, 1_001.0),
    ] {
        let err = trim_silence(&input, threshold, pad, &output, None, false).unwrap_err();
        assert!(
            matches!(err, Error::InvalidParameter(_)),
            "{threshold} {pad}: {err}"
        );
    }
    assert!(!output.exists());
}
