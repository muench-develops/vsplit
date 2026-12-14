use std::f32::consts::TAU;
use std::path::PathBuf;

use vsplit_core::{BandEnergy, band_energy};

const RATE: u32 = 44_100;

/// Two seconds of a stereo float WAV with the same samples in both channels.
fn wav(name: &str, samples: impl Fn(f32) -> f32) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-band-energy");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.wav"));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..2 * RATE {
        let s = samples(i as f32 / RATE as f32);
        writer.write_sample(s).unwrap();
        writer.write_sample(s).unwrap();
    }
    writer.finalize().unwrap();
    path
}

fn sine(name: &str, hz: f32) -> BandEnergy {
    band_energy(&wav(name, |t| 0.5 * (TAU * hz * t).sin())).unwrap()
}

/// Index of the band with the most energy.
fn loudest(report: &BandEnergy) -> usize {
    (0..report.bands.len())
        .max_by(|&a, &b| {
            let db = |i: usize| report.bands[i].energy_db.unwrap_or(f64::NEG_INFINITY);
            db(a).total_cmp(&db(b))
        })
        .unwrap()
}

#[test]
fn lists_ten_octave_bands_up_to_16_khz() {
    let report = sine("octaves", 100.0);
    assert_eq!(report.bands.len(), 10, "{report:?}");
    assert_eq!(report.bands[0].low_hz, 22.1, "{report:?}");
    assert_eq!(report.bands[5].low_hz, 707.1, "{report:?}");
    assert_eq!(report.bands[5].high_hz, 1414.2, "{report:?}");
    assert_eq!(report.bands[9].high_hz, 22_050.0, "clamped to Nyquist");
}

#[test]
fn a_100_hz_sine_dominates_its_band_by_30_db_over_1_khz_and_up() {
    let report = sine("low", 100.0);
    let peak = loudest(&report);
    let band = &report.bands[peak];
    assert!(band.low_hz <= 100.0 && 100.0 < band.high_hz, "{report:?}");
    let peak_db = band.energy_db.unwrap();
    assert!(peak_db > -1.0, "{report:?}");
    for high in report.bands.iter().filter(|b| b.low_hz >= 700.0) {
        let db = high.energy_db.unwrap_or(f64::NEG_INFINITY);
        assert!(peak_db - db >= 30.0, "{report:?}");
    }
}

#[test]
fn a_5_khz_sine_dominates_the_4_khz_band() {
    let report = sine("high", 5_000.0);
    let band = &report.bands[loudest(&report)];
    assert!(
        band.low_hz < 4_000.0 && 4_000.0 < band.high_hz,
        "{report:?}"
    );
}

#[test]
fn band_energies_add_up_to_0_db() {
    let report = band_energy(&wav("mix", |t| {
        0.3 * (TAU * 100.0 * t).sin() + 0.3 * (TAU * 5_000.0 * t).sin()
    }))
    .unwrap();
    let total: f64 = report
        .bands
        .iter()
        .filter_map(|b| b.energy_db)
        .map(|db| 10f64.powf(db / 10.0))
        .sum();
    assert!((10.0 * total.log10()).abs() < 0.1, "{report:?}");
}

#[test]
fn silence_gives_null_energies_without_error() {
    let report = band_energy(&wav("silence", |_| 0.0)).unwrap();
    assert_eq!(report.bands.len(), 10);
    assert!(
        report.bands.iter().all(|b| b.energy_db.is_none()),
        "{report:?}"
    );
}
