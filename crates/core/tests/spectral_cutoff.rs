use std::path::PathBuf;

use realfft::RealFftPlanner;
use vsplit_core::spectral_cutoff;

const RATE: u32 = 44_100;
const LEN: usize = 2 * RATE as usize;

/// Two seconds of mono float WAV.
fn wav(name: &str, samples: &[f32]) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-spectral-cutoff");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.wav"));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for &s in samples {
        writer.write_sample(s).unwrap();
    }
    writer.finalize().unwrap();
    path
}

/// Deterministic white noise in -0.25..0.25.
fn noise() -> Vec<f32> {
    let mut state = 0x2545_f491_u32;
    (0..LEN)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1 << 24) as f32 * 0.5 - 0.25
        })
        .collect()
}

/// White noise with every bin above `cutoff_hz` removed (brick-wall low-pass).
fn lowpassed_noise(cutoff_hz: f32) -> Vec<f32> {
    let mut planner = RealFftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(LEN);
    let inverse = planner.plan_fft_inverse(LEN);
    let mut signal = noise();
    let mut spectrum = forward.make_output_vec();
    forward.process(&mut signal, &mut spectrum).unwrap();
    let bin_hz = RATE as f32 / LEN as f32;
    for (k, bin) in spectrum.iter_mut().enumerate() {
        if k as f32 * bin_hz > cutoff_hz {
            *bin = Default::default();
        }
    }
    inverse.process(&mut spectrum, &mut signal).unwrap();
    signal.iter().map(|s| s / LEN as f32).collect()
}

#[test]
fn noise_low_passed_at_16_khz_ends_near_16_khz_with_a_note() {
    let report = spectral_cutoff(&wav("lowpassed", &lowpassed_noise(16_000.0))).unwrap();
    let cutoff = report.cutoff_hz.unwrap();
    assert!((15_500.0..=16_500.0).contains(&cutoff), "{report:?}");
    assert_eq!(report.nyquist_hz, 22_050.0);
    assert!(
        report.notes.iter().any(|n| n.contains("band limited")),
        "{report:?}"
    );
}

#[test]
fn broadband_noise_reaches_20_khz_without_notes() {
    let report = spectral_cutoff(&wav("broadband", &noise())).unwrap();
    assert!(report.cutoff_hz.unwrap() >= 20_000.0, "{report:?}");
    assert!(report.notes.is_empty(), "{report:?}");
}

#[test]
fn silence_gives_a_null_cutoff_without_error() {
    let report = spectral_cutoff(&wav("silence", &vec![0.0; LEN])).unwrap();
    assert_eq!(report.cutoff_hz, None, "{report:?}");
    assert!(report.notes.is_empty(), "{report:?}");
}

#[test]
fn cutoff_is_rounded_to_10_hz() {
    let report = spectral_cutoff(&wav("rounded", &lowpassed_noise(12_345.0))).unwrap();
    let cutoff = report.cutoff_hz.unwrap();
    assert_eq!(cutoff % 10.0, 0.0, "{report:?}");
}
