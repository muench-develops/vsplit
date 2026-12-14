use std::path::{Path, PathBuf};

use vsplit_core::{Error, OutputFormat, convert_audio};

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-convert-audio").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo float WAV at `rate` with `sample(i)` in both channels of frame `i`.
fn write(path: &Path, rate: u32, frames: u32, sample: impl Fn(u32) -> f32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        writer.write_sample(sample(i)).unwrap();
        writer.write_sample(sample(i)).unwrap();
    }
    writer.finalize().unwrap();
}

fn sine(rate: u32) -> impl Fn(u32) -> f32 {
    move |i| 0.5 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / rate as f32).sin()
}

fn read(path: &Path) -> (hound::WavSpec, Vec<f32>) {
    let mut reader = hound::WavReader::open(path).unwrap();
    let samples = reader.samples::<f32>().map(Result::unwrap).collect();
    (reader.spec(), samples)
}

#[test]
fn a_sine_keeps_length_peak_and_pitch_from_48_to_44_1_khz() {
    let dir = dir("downsample");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write(&input, 48_000, 96_000, sine(48_000));

    let out = convert_audio(&input, &output, Some(44_100), None, false).unwrap();

    assert_eq!(out.path, output);
    assert_eq!(out.sample_rate, 44_100);
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    let (spec, samples) = read(&output);
    assert_eq!(spec.sample_rate, 44_100);
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    assert!(left.len().abs_diff(88_200) <= 1, "{}", left.len());
    let steady = &left[441..left.len() - 441];
    let peak = steady.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
    let peak_db = 20.0 * (peak / 0.5).log10();
    assert!(peak_db.abs() <= 0.1, "{peak_db} dB");
    let rising = steady
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    let hz = rising as f64 * 44_100.0 / steady.len() as f64;
    assert!((hz - 1000.0).abs() <= 1.0, "{hz} Hz");
}

#[test]
fn the_same_rate_only_changes_the_format() {
    let dir = dir("same-rate");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write(&input, 48_000, 10_000, sine(48_000));

    let out = convert_audio(
        &input,
        &output,
        Some(48_000),
        Some(OutputFormat::Wav32Float),
        false,
    )
    .unwrap();

    assert_eq!(out.sample_rate, 48_000);
    assert_eq!(read(&output), read(&input));
}

#[test]
fn downsampling_below_the_bandwidth_of_the_source_leaves_a_note() {
    let dir = dir("bandwidth");
    let (input, output) = (dir.join("noise.wav"), dir.join("out.wav"));
    let noise = |i: u32| {
        let mut x = i.wrapping_mul(0x9E37_79B9);
        x ^= x >> 16;
        x = x.wrapping_mul(0x85EB_CA6B);
        x ^= x >> 13;
        (x >> 8) as f32 / (1 << 24) as f32 - 0.5
    };
    write(&input, 48_000, 48_000, noise);

    let out = convert_audio(&input, &output, Some(16_000), None, false).unwrap();

    assert!(
        out.notes.iter().any(|n| n.contains("8000 Hz")),
        "{:?}",
        out.notes
    );
}

#[test]
fn a_sample_rate_out_of_range_is_invalid_and_writes_nothing() {
    let dir = dir("invalid");
    let (input, output) = (dir.join("song.wav"), dir.join("out.wav"));
    write(&input, 48_000, 1_000, sine(48_000));

    for rate in [7_999, 192_001] {
        let err = convert_audio(&input, &output, Some(rate), None, false).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{err}");
        assert!(!output.exists());
    }
}
