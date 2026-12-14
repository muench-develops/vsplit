use std::f32::consts::TAU;

use vsplit_core::{Error, ModelId, Registry, StftParams, istft, stft};

fn spleeter_params() -> StftParams {
    Registry::builtin()
        .get(&ModelId::new("spleeter-2stems").unwrap())
        .unwrap()
        .stft
        .expect("spleeter is a spectral model")
}

/// Deterministic noise-like test signal in [-1, 1].
fn test_signal(len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| ((i as f32 * 0.618).fract() * 2.0 - 1.0) * (i as f32 * 0.001).sin())
        .collect()
}

#[test]
fn spleeter_stft_params_come_from_manifest() {
    assert_eq!(
        spleeter_params(),
        StftParams {
            n_fft: 4096,
            hop: 1024
        }
    );
}

#[test]
fn round_trip_reconstructs_signal() {
    // Documented threshold: max absolute error below 1e-4 for f32 signals in [-1, 1].
    let params = spleeter_params();
    for len in [1, 1000, 44_100, 44_100 + 333] {
        let signal = test_signal(len);
        let frames = stft(&signal, params).unwrap();
        assert!(frames.iter().all(|f| f.len() == params.n_fft / 2 + 1));
        let restored = istft(&frames, params, len).unwrap();
        assert_eq!(restored.len(), len);
        let max_err = signal
            .iter()
            .zip(&restored)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(max_err < 1e-4, "len {len}: max error {max_err}");
    }
}

#[test]
fn sine_energy_lands_in_expected_bin() {
    let params = StftParams {
        n_fft: 1024,
        hop: 256,
    };
    let bin = 37;
    let signal: Vec<f32> = (0..8192)
        .map(|i| (TAU * bin as f32 * i as f32 / params.n_fft as f32).sin())
        .collect();
    let frames = stft(&signal, params).unwrap();
    let middle = &frames[frames.len() / 2];
    let peak = (0..middle.len())
        .max_by(|&a, &b| middle[a].norm().total_cmp(&middle[b].norm()))
        .unwrap();
    assert_eq!(peak, bin);
}

#[test]
fn rejects_invalid_params() {
    for (n_fft, hop) in [(0, 1), (1024, 0), (1023, 256), (1024, 513)] {
        let params = StftParams { n_fft, hop };
        assert!(matches!(
            stft(&[0.0; 10], params),
            Err(Error::InvalidStft(_))
        ));
        assert!(matches!(istft(&[], params, 0), Err(Error::InvalidStft(_))));
    }
}

#[test]
fn istft_rejects_frames_with_wrong_bin_count() {
    let params = StftParams {
        n_fft: 1024,
        hop: 256,
    };
    let frames = stft(
        &[0.0; 100],
        StftParams {
            n_fft: 512,
            hop: 128,
        },
    )
    .unwrap();
    assert!(matches!(
        istft(&frames, params, 100),
        Err(Error::InvalidStft(_))
    ));
}

#[test]
fn manifest_with_invalid_stft_is_rejected() {
    let manifest = r#"
default = "a"

[[models]]
id = "a"
name = "A"
stems = ["vocals"]
sample_rate = 44100
bandwidth_hz = 22050
url = "https://example.org/a.onnx"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
license = "MIT"
commercial_use = true
strengths = "x"
weaknesses = "x"
sources = ["https://example.org/a"]
realtime_factor = "unknown"
memory_mb = "unknown"
vram_mb = "unknown"
stft = { n_fft = 1000, hop = 0 }
"#;
    assert!(matches!(
        Registry::from_toml(manifest),
        Err(Error::Manifest(_))
    ));
}
