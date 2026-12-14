use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

use vsplit_core::{
    Backend, ComputeSource, DEFAULT_OVERLAP, Device, Estimate, ModelCache, Registry, Stem,
    benchmark_with, estimate_job, measured_realtime_factor,
};

fn cache(name: &str) -> ModelCache {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("benchmark-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    ModelCache::new(dir)
}

/// Takes `delay` per call and returns the mix as every stem of `stems`.
fn slow_backend(delay: Duration, stems: Vec<Stem>) -> Box<Backend<'static>> {
    Box::new(move |block, _, _| {
        sleep(delay);
        Ok(stems.iter().map(|&s| (s, block.clone())).collect())
    })
}

/// WAV header announcing 100 s of 8 kHz mono 16-bit audio, without the samples.
fn wav_100_seconds() -> PathBuf {
    let data_len: u32 = 100 * 8_000 * 2;
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((36 + data_len).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(8_000u32.to_le_bytes());
    bytes.extend(16_000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data_len.to_le_bytes());
    bytes.resize(bytes.len() + 16_000, 0);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("benchmark-100s.wav");
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn slow_backend_is_measured_and_estimate_switches_to_measured() {
    let cache = cache("measured");
    let model = Registry::builtin().default_model().clone();
    let input = wav_100_seconds();
    let before = estimate_job(&input, &model, None, 0, DEFAULT_OVERLAP, None).unwrap();
    assert_eq!(before.compute_source, ComputeSource::Reference);

    let mut backend = slow_backend(Duration::from_millis(200), model.stems.clone());
    let result = benchmark_with(&model, Device::Cpu, 1.0, &mut backend).unwrap();
    result.save(&cache).unwrap();

    assert_eq!(result.model, model.id);
    assert_eq!(result.device, Device::Cpu);
    assert_eq!(result.audio_seconds, 1.0);
    assert!((0.2..0.6).contains(&result.realtime_factor), "{result:?}");
    let measured = measured_realtime_factor(&cache, &model.id, Device::Cpu);
    assert_eq!(measured, Some(result.realtime_factor));
    assert_eq!(
        measured_realtime_factor(&cache, &model.id, Device::Cuda),
        None
    );
    let after = estimate_job(&input, &model, None, 0, DEFAULT_OVERLAP, measured).unwrap();
    assert_eq!(after.compute_source, ComputeSource::Measured);
    assert_eq!(
        after.compute_seconds,
        Estimate::Known(100.0 * result.realtime_factor)
    );
}

#[test]
fn a_new_measurement_replaces_the_old_one_of_the_same_model_and_device() {
    let cache = cache("replace");
    let model = Registry::builtin().default_model().clone();
    let mut slow = slow_backend(Duration::from_millis(300), model.stems.clone());
    let mut fast = slow_backend(Duration::from_millis(1), model.stems.clone());

    benchmark_with(&model, Device::Cpu, 1.0, &mut slow)
        .unwrap()
        .save(&cache)
        .unwrap();
    let fast = benchmark_with(&model, Device::Cpu, 1.0, &mut fast).unwrap();
    fast.save(&cache).unwrap();

    assert_eq!(
        measured_realtime_factor(&cache, &model.id, Device::Cpu),
        Some(fast.realtime_factor)
    );
    let file = std::fs::read_to_string(cache.root().join("benchmarks.json")).unwrap();
    assert_eq!(file.matches("\"realtime_factor\"").count(), 1, "{file}");
}

#[test]
fn signal_length_must_be_positive_and_bounded() {
    let model = Registry::builtin().default_model().clone();
    let mut backend = slow_backend(Duration::ZERO, model.stems.clone());

    for seconds in [0.0, -1.0, f64::NAN, 61.0] {
        let error = benchmark_with(&model, Device::Cpu, seconds, &mut backend).unwrap_err();
        assert_eq!(error.code(), "invalid_parameter", "{seconds}");
    }
}

#[test]
fn unreadable_benchmark_file_counts_as_no_measurement() {
    let cache = cache("corrupt");
    std::fs::create_dir_all(cache.root()).unwrap();
    let model = Registry::builtin().default_model().clone();
    let negative = format!(
        r#"[{{"model":"{}","device":"cpu","audio_seconds":1,"elapsed_seconds":1,"realtime_factor":-1}}]"#,
        model.id
    );

    for content in ["not json", negative.as_str()] {
        std::fs::write(cache.root().join("benchmarks.json"), content).unwrap();
        assert_eq!(
            measured_realtime_factor(&cache, &model.id, Device::Cpu),
            None,
            "{content}"
        );
    }
}
