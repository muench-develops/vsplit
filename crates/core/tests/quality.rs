use std::path::PathBuf;

use vsplit_core::{
    ModelCache, ModelId, Registry, Stem, decode, evaluate_separation, sdr, si_sdr, write_test_mixes,
};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn sdr_of_an_estimate_with_a_tenth_of_error_amplitude_is_20_db() {
    let reference = [1.0, -1.0, 1.0, -1.0];
    let estimate = [1.1, -0.9, 1.1, -0.9];

    assert!((sdr(&reference, &estimate) - 20.0).abs() < 1e-4);
}

#[test]
fn sdr_penalises_gain_but_si_sdr_does_not() {
    let reference = [0.5, -0.25, 1.0, 0.0];
    let doubled = reference.map(|x| 2.0 * x);

    assert!(
        sdr(&reference, &doubled).abs() < 1e-6,
        "error equals reference"
    );
    assert!(si_sdr(&reference, &doubled) > 100.0);
}

#[test]
fn si_sdr_equals_sdr_for_noise_orthogonal_to_the_reference() {
    let reference = [1.0, 0.0, 1.0, 0.0];
    let estimate = [1.0, 0.1, 1.0, -0.1];

    let expected = 10.0 * (2.0f64 / 0.02).log10();
    assert!((si_sdr(&reference, &estimate) - expected).abs() < 1e-4);
    assert!((sdr(&reference, &estimate) - expected).abs() < 1e-4);
}

#[test]
fn silence_against_silence_scores_0_db() {
    assert_eq!(sdr(&[0.0; 8], &[0.0; 8]), 0.0);
    assert_eq!(si_sdr(&[0.0; 8], &[0.0; 8]), 0.0);
}

#[test]
fn test_mixes_hold_stems_that_add_up_to_the_mixture() {
    let dir = temp_dir("vsplit-quality-mixes");

    let cases = write_test_mixes(&dir).unwrap();

    assert!(cases.len() >= 2);
    for case in cases {
        let mix = decode(&case.join("mixture.wav")).unwrap();
        let vocals = decode(&case.join("vocals.wav")).unwrap();
        let instrumental = decode(&case.join("instrumental.wav")).unwrap();
        assert_eq!(mix.num_channels(), 2);
        assert_eq!(vocals.frames(), mix.frames());
        for ch in 0..2 {
            let worst = (0..mix.frames())
                .map(|i| {
                    (vocals.channels()[ch][i] + instrumental.channels()[ch][i]
                        - mix.channels()[ch][i])
                        .abs()
                })
                .fold(0.0, f32::max);
            assert!(worst < 1e-6, "{}: off by {worst}", case.display());
        }
        let energy = |c: &[f32]| c.iter().map(|x| x * x).sum::<f32>();
        assert!(energy(&vocals.channels()[0]) > 1.0);
        assert!(energy(&instrumental.channels()[0]) > 1.0);
    }
}

#[test]
fn test_mixes_are_deterministic() {
    let (a, b) = (
        temp_dir("vsplit-quality-det-a"),
        temp_dir("vsplit-quality-det-b"),
    );

    let (first, second) = (write_test_mixes(&a).unwrap(), write_test_mixes(&b).unwrap());

    for (x, y) in first.iter().zip(&second) {
        let read = |p: &PathBuf| std::fs::read(p.join("mixture.wav")).unwrap();
        assert_eq!(read(x), read(y));
    }
}

#[test]
fn evaluating_an_empty_reference_dir_fails() {
    let dir = temp_dir("vsplit-quality-empty");
    let model = ModelId::new("spleeter-2stems").unwrap();
    let cache = ModelCache::new(temp_dir("vsplit-quality-empty-cache")).offline();

    let err = evaluate_separation(&dir, &model, &Registry::builtin(), &cache).unwrap_err();

    assert_eq!(err, vsplit_core::Error::NoReferences(dir));
}

/// Writes the synthetic test mixes, separates them with Spleeter and stores the report as
/// JSON in `target/quality-report.json`. `VSPLIT_MIN_SDR` (dB, default -6) is the regression
/// threshold; CI runs this as a non-blocking job. Baseline 2026-12-12: SDR -4.3 to 2.9 dB.
#[test]
#[ignore = "needs network and the Spleeter model"]
fn quality_report_for_spleeter() {
    let refs = temp_dir("vsplit-quality-report");
    write_test_mixes(&refs).unwrap();
    let model = ModelId::new("spleeter-2stems").unwrap();
    let cache = ModelCache::new(ModelCache::default_root().unwrap());

    let report = evaluate_separation(&refs, &model, &Registry::builtin(), &cache).unwrap();

    let json = serde_json::to_string_pretty(&report).unwrap();
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/quality-report.json");
    std::fs::write(&out, &json).unwrap();
    println!("{json}");
    assert!(report.cases.iter().all(|c| c.real_time_factor > 0.0));
    assert!(report.cases[0].stems.iter().any(|s| s.stem == Stem::Vocals));
    let min_sdr = std::env::var("VSPLIT_MIN_SDR").map_or(-6.0, |v| v.parse().unwrap());
    let below = report.below(min_sdr);
    assert!(below.is_empty(), "below {min_sdr} dB SDR: {below:?}");
}
