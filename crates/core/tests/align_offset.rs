use std::path::{Path, PathBuf};

use vsplit_core::{Error, align_offset};

const RATE: u32 = 44_100;

fn path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-align-offset");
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

/// Deterministic white noise in -0.5..0.5 (xorshift).
fn noise(mut state: u32, frames: u32) -> Vec<f32> {
    (0..frames)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32 - 0.5
        })
        .collect()
}

fn mono(name: &str, samples: Vec<f32>) -> PathBuf {
    let path = path(name);
    write(&path, RATE, &[samples]);
    path
}

fn delayed(samples: &[f32], frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    out.extend_from_slice(samples);
    out
}

#[test]
fn finds_a_delay_of_441_frames_with_positive_sign() {
    let signal = noise(1, 2 * RATE);
    let reference = mono("ref", signal.clone());
    let later = mono("later", delayed(&signal, 441));

    let report = align_offset(&reference, &later, 0.5).unwrap();
    let frames = report.offset_frames.unwrap();
    assert!((440..=442).contains(&frames), "{report:?}");
    assert!(
        (report.offset_s.unwrap() - 0.01).abs() < 0.0001,
        "{report:?}"
    );
    assert!(report.correlation.unwrap() > 0.9, "{report:?}");
    assert!(report.notes.is_empty(), "{report:?}");

    let earlier = align_offset(&later, &reference, 0.5).unwrap();
    assert!((-442..=-440).contains(&earlier.offset_frames.unwrap()));
}

#[test]
fn stereo_files_are_summed_to_mono() {
    let signal = noise(2, RATE);
    let reference = path("stereo-ref");
    write(&reference, RATE, &[signal.clone(), signal.clone()]);
    let later = path("stereo-later");
    let shifted = delayed(&signal, 100);
    write(&later, RATE, &[shifted.clone(), shifted]);

    let report = align_offset(&reference, &later, 0.5).unwrap();
    assert_eq!(report.offset_frames, Some(100), "{report:?}");
}

#[test]
fn identical_files_have_no_offset() {
    let a = mono("same-a", noise(3, RATE));
    let b = mono("same-b", noise(3, RATE));
    let report = align_offset(&a, &b, 0.5).unwrap();
    assert_eq!(report.offset_frames, Some(0));
    assert!(report.correlation.unwrap() > 0.999, "{report:?}");
}

#[test]
fn independent_noise_is_flagged_as_unreliable() {
    let a = mono("noise-a", noise(4, RATE));
    let b = mono("noise-b", noise(5, RATE));
    let report = align_offset(&a, &b, 0.5).unwrap();
    assert!(report.correlation.unwrap().abs() < 0.2, "{report:?}");
    assert_eq!(report.notes.len(), 1, "{report:?}");
}

#[test]
fn a_delay_beyond_max_offset_is_not_found() {
    let signal = noise(6, RATE);
    let reference = mono("far-ref", signal.clone());
    let later = mono("far-later", delayed(&signal, 4_410));
    let report = align_offset(&reference, &later, 0.05).unwrap();
    assert!(report.offset_frames.unwrap().abs() <= 2_205, "{report:?}");
    assert_eq!(report.notes.len(), 1, "{report:?}");
}

#[test]
fn a_silent_file_gives_null_without_error() {
    let a = mono("silent-a", noise(7, RATE));
    let b = mono("silent-b", vec![0.0; RATE as usize]);
    let report = align_offset(&a, &b, 0.5).unwrap();
    assert_eq!(report.offset_s, None);
    assert_eq!(report.offset_frames, None);
    assert_eq!(report.correlation, None);
    assert_eq!(report.notes.len(), 1, "{report:?}");
}

#[test]
fn a_huge_sample_rate_does_not_size_the_fft_by_the_search_range() {
    let path = path("huge-rate");
    write(&path, 500_000_000, &[noise(10, 1_000)]);
    let report = align_offset(&path, &path, 2.0).unwrap();
    assert_eq!(report.offset_frames, Some(0), "{report:?}");
}

#[test]
fn rejects_differing_sample_rates() {
    let a = mono("rate-a", noise(8, RATE));
    let b = path("rate-b");
    write(&b, 48_000, &[noise(8, 48_000)]);
    assert!(matches!(
        align_offset(&a, &b, 0.5),
        Err(Error::InvalidParameter(_))
    ));
}

#[test]
fn rejects_max_offset_out_of_range() {
    let a = mono("range", noise(9, RATE));
    for max in [0.0, 0.0009, 2.1, f64::NAN] {
        assert!(
            matches!(align_offset(&a, &a, max), Err(Error::InvalidParameter(_))),
            "{max}"
        );
    }
}
