use std::path::{Path, PathBuf};

use vsplit_core::{Error, bleed_report};

const RATE: u32 = 8_000;

fn path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-bleed-report");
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

#[test]
fn identical_files_correlate_fully() {
    let a = mono("same-a", noise(1, 4 * RATE));
    let b = mono("same-b", noise(1, 4 * RATE));
    let report = bleed_report(&a, &b, 1.0).unwrap();
    assert!(
        (report.correlation.unwrap() - 1.0).abs() < 0.001,
        "{report:?}"
    );
    assert_eq!(report.windows.len(), 4);
    assert!(report.windows.iter().all(|w| w.correlation > 0.999));
}

#[test]
fn independent_noise_correlates_near_zero() {
    let a = mono("noise-a", noise(1, 4 * RATE));
    let b = mono("noise-b", noise(7, 4 * RATE));
    let report = bleed_report(&a, &b, 1.0).unwrap();
    assert!(report.correlation.unwrap().abs() < 0.05, "{report:?}");
}

#[test]
fn inverted_file_correlates_negatively() {
    let a = mono("inv-a", noise(3, 2 * RATE));
    let b = mono("inv-b", noise(3, 2 * RATE).iter().map(|x| -x).collect());
    let report = bleed_report(&a, &b, 1.0).unwrap();
    assert!(
        (report.correlation.unwrap() + 1.0).abs() < 0.001,
        "{report:?}"
    );
}

#[test]
fn windows_are_the_ten_strongest_by_magnitude_descending() {
    // 20 one-second windows; b copies a only in seconds 5, 12 (inverted) and 17.
    let a = noise(1, 20 * RATE);
    let mut b = noise(9, 20 * RATE);
    for (second, sign) in [(5, 1.0), (12, -1.0), (17, 1.0)] {
        let range = second * RATE as usize..(second + 1) * RATE as usize;
        for i in range {
            b[i] = sign * a[i];
        }
    }
    let report = bleed_report(&mono("top-a", a), &mono("top-b", b), 1.0).unwrap();
    assert_eq!(report.windows.len(), 10);
    let mut strongest: Vec<f64> = report.windows[..3].iter().map(|w| w.start_s).collect();
    strongest.sort_by(f64::total_cmp);
    assert_eq!(strongest, [5.0, 12.0, 17.0], "{report:?}");
    assert!(
        report.windows[..3]
            .iter()
            .all(|w| w.correlation.abs() > 0.999)
    );
    assert!(
        report
            .windows
            .windows(2)
            .all(|p| p[0].correlation.abs() >= p[1].correlation.abs())
    );
}

#[test]
fn stereo_files_are_compared_as_mono_sums() {
    let (l, r) = (noise(1, 2 * RATE), noise(2, 2 * RATE));
    let a = path("stereo-a");
    write(&a, RATE, &[l.clone(), r.clone()]);
    let sum: Vec<f32> = l.iter().zip(&r).map(|(l, r)| (l + r) / 2.0).collect();
    let report = bleed_report(&a, &mono("stereo-b", sum), 1.0).unwrap();
    assert!(
        (report.correlation.unwrap() - 1.0).abs() < 0.001,
        "{report:?}"
    );
}

#[test]
fn silent_file_gives_no_correlation_instead_of_an_error() {
    let a = mono("silent-a", noise(1, RATE));
    let b = mono("silent-b", vec![0.0; RATE as usize]);
    let report = bleed_report(&a, &b, 1.0).unwrap();
    assert_eq!(report.correlation, None);
    assert!(report.windows.is_empty());
    let json = serde_json::to_value(&report).unwrap();
    assert!(json["correlation"].is_null());
}

#[test]
fn shorter_file_is_padded_with_silence() {
    let a = mono("long-a", noise(1, 4 * RATE));
    let b = mono("long-b", noise(1, 2 * RATE));
    let report = bleed_report(&a, &b, 1.0).unwrap();
    // Half the energy of a is matched, the rest meets silence: r = sqrt(1/2).
    assert!(
        (report.correlation.unwrap() - 0.5_f64.sqrt()).abs() < 0.02,
        "{report:?}"
    );
    assert_eq!(report.windows.len(), 2, "silent windows are skipped");
}

#[test]
fn different_sample_rates_are_invalid() {
    let a = mono("rate-a", noise(1, RATE));
    let b = path("rate-b");
    write(&b, 2 * RATE, &[noise(1, 2 * RATE)]);
    let err = bleed_report(&a, &b, 1.0).unwrap_err();
    assert!(matches!(err, Error::InvalidParameter(_)), "{err}");
}

#[test]
fn window_outside_range_is_invalid() {
    let a = mono("window-a", noise(1, RATE));
    for window_s in [0.09, 10.1] {
        let err = bleed_report(&a, &a, window_s).unwrap_err();
        assert!(matches!(err, Error::InvalidParameter(_)), "{err}");
    }
}
