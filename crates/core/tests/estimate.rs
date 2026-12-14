use std::path::PathBuf;

use vsplit_core::{
    ComputeSource, DEFAULT_MEMORY_MB, DEFAULT_OVERLAP, Estimate, ModelInfo, OutputFormat, Registry,
    Stem, check_disk_space, estimate_ensemble, estimate_job, estimate_outputs, free_bytes,
};

const RATE: u32 = 8_000;

/// WAV whose header announces `seconds` of 8 kHz mono 16-bit audio, followed by only one
/// second of it, so long inputs cost no disk space.
fn wav(name: &str, seconds: u32) -> PathBuf {
    let data_len = seconds * RATE * 2;
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((36 + data_len).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes()); // PCM
    bytes.extend(1u16.to_le_bytes()); // mono
    bytes.extend(RATE.to_le_bytes());
    bytes.extend((RATE * 2).to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data_len.to_le_bytes());
    bytes.resize(bytes.len() + (RATE * 2) as usize, 0);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("estimate-{name}.wav"));
    std::fs::write(&path, bytes).unwrap();
    path
}

fn model_with_rtf(rtf: Estimate<f64>) -> ModelInfo {
    ModelInfo {
        realtime_factor: rtf,
        ..Registry::builtin().default_model().clone()
    }
}

#[test]
fn three_hour_file_is_accepted_and_costs_audio_length_times_rtf() {
    let input = wav("three-hours", 3 * 3600);

    let estimate = estimate_job(
        &input,
        &model_with_rtf(Estimate::Known(0.25)),
        None,
        0,
        DEFAULT_OVERLAP,
        None,
    )
    .unwrap();

    assert_eq!(estimate.audio_seconds, Some(10_800.0));
    assert_eq!(estimate.compute_seconds, Estimate::Known(2_700.0));
    assert!(estimate.buffer_memory_mb <= DEFAULT_MEMORY_MB);
    assert!(estimate.buffer_memory_mb > DEFAULT_MEMORY_MB / 2);
    assert!(estimate.note.contains("estimate"));
}

#[test]
fn unmeasured_model_gives_unknown_compute_time() {
    let input = wav("unmeasured", 1);

    let estimate = estimate_job(
        &input,
        &model_with_rtf(Estimate::Unknown),
        None,
        0,
        DEFAULT_OVERLAP,
        None,
    )
    .unwrap();

    assert_eq!(estimate.compute_seconds, Estimate::Unknown);
}

#[test]
fn buffer_memory_follows_input_length_and_budget() {
    let model = model_with_rtf(Estimate::Unknown);

    let short = estimate_job(&wav("short", 1), &model, None, 0, DEFAULT_OVERLAP, None).unwrap();
    let capped = estimate_job(
        &wav("capped", 3600),
        &model,
        Some(64),
        0,
        DEFAULT_OVERLAP,
        None,
    )
    .unwrap();

    assert!(short.buffer_memory_mb < 8, "{short:?}");
    assert!(capped.buffer_memory_mb <= 64, "{capped:?}");
    assert_eq!(capped.model_memory_mb, model.memory_mb);
}

#[test]
fn shifts_multiply_the_compute_time() {
    let input = wav("shifts", 100);
    let model = model_with_rtf(Estimate::Known(0.5));

    let estimate = estimate_job(&input, &model, None, 2, DEFAULT_OVERLAP, None).unwrap();
    let too_many = estimate_job(&input, &model, None, 9, DEFAULT_OVERLAP, None).unwrap_err();

    assert_eq!(estimate.compute_seconds, Estimate::Known(150.0));
    assert_eq!(too_many.code(), "invalid_parameter");
}

#[test]
fn overlap_scales_the_compute_time_relative_to_a_quarter() {
    let input = wav("overlap", 100);
    let model = model_with_rtf(Estimate::Known(0.5));

    let quarter = estimate_job(&input, &model, None, 0, DEFAULT_OVERLAP, None).unwrap();
    let more = estimate_job(&input, &model, None, 0, 0.625, None).unwrap();
    let too_much = estimate_job(&input, &model, None, 0, 0.95, None).unwrap_err();

    assert_eq!(quarter.compute_seconds, Estimate::Known(50.0));
    assert_eq!(more.compute_seconds, Estimate::Known(100.0));
    assert_eq!(too_much.code(), "invalid_parameter");
}

#[test]
fn outputs_count_one_file_per_stem_with_the_pcm_size_of_the_format() {
    let input = wav("outputs", 3 * 3600);
    let frames = 3 * 3600 * u64::from(RATE);
    let stems = [Stem::Vocals, Stem::Instrumental, Stem::Residual];

    let source_depth = estimate_outputs(&input, &stems, false, None).unwrap();
    let wav24 = estimate_outputs(&input, &stems, false, Some(OutputFormat::Wav24)).unwrap();
    let combined = estimate_outputs(&input, &stems, true, Some(OutputFormat::Flac)).unwrap();

    assert_eq!(source_depth.output_files, 3);
    assert_eq!(source_depth.output_bytes, Estimate::Known(3 * frames * 2));
    assert_eq!(wav24.output_bytes, Estimate::Known(3 * frames * 3));
    assert_eq!(combined.output_files, 1);
    // FLAC is written at 24 bit; compression keeps the file below this.
    assert_eq!(combined.output_bytes, Estimate::Known(frames * 3));
}

#[test]
fn an_ensemble_costs_the_sum_of_its_models() {
    let input = wav("ensemble", 10);
    let first = ModelInfo {
        memory_mb: Estimate::Known(300),
        ..model_with_rtf(Estimate::Unknown)
    };
    let second = first.clone();
    let estimate = |models: &[(&ModelInfo, Option<f64>)]| {
        estimate_ensemble(&input, models, None, 0, DEFAULT_OVERLAP).unwrap()
    };

    let one = estimate(&[(&first, Some(0.5))]);
    let both = estimate(&[(&first, Some(0.5)), (&second, Some(0.5))]);
    let missing = estimate(&[(&first, Some(0.5)), (&second, None)]);

    assert_eq!(one.compute_seconds, Estimate::Known(5.0));
    assert_eq!(both.compute_seconds, Estimate::Known(10.0));
    assert_eq!(both.compute_source, ComputeSource::Measured);
    assert_eq!(both.model_memory_mb, Estimate::Known(600));
    assert_eq!(missing.compute_seconds, Estimate::Unknown);
    assert_eq!(missing.compute_source, ComputeSource::Reference);
}

#[test]
fn disk_space_blocks_only_a_known_size_above_the_free_bytes() {
    assert_eq!(check_disk_space(Estimate::Known(100), Some(100)), Ok(()));
    assert_eq!(check_disk_space(Estimate::Unknown, Some(0)), Ok(()));
    assert_eq!(check_disk_space(Estimate::Known(u64::MAX), None), Ok(()));

    let full = check_disk_space(Estimate::Known(101), Some(100)).unwrap_err();

    assert_eq!(full.code(), "insufficient_disk_space");
    assert!(full.to_string().contains("101"));
    assert!(full.hint().contains("another output folder"));
}

#[test]
fn the_output_estimate_warns_when_the_free_bytes_are_too_few() {
    let input = wav("space", 10);
    let outputs = estimate_outputs(&input, &[Stem::Vocals], false, None).unwrap();
    let Estimate::Known(needed) = outputs.output_bytes else {
        panic!("the header names the length");
    };

    let fits = outputs.clone().with_free_bytes(Some(needed));
    let full = outputs.clone().with_free_bytes(Some(needed - 1));
    let unknown = outputs.with_free_bytes(None);

    assert_eq!(fits.free_bytes, Some(needed));
    assert_eq!(fits.warning, None);
    assert!(full.warning.unwrap().contains("another output folder"));
    assert_eq!(unknown.free_bytes, None);
    assert_eq!(unknown.warning, None);
}

#[test]
fn free_bytes_measures_the_drive_of_a_folder_not_created_yet() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("not-yet/deeper");

    let canonical = std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap();

    assert!(free_bytes(&dir).is_some_and(|bytes| bytes > 0));
    assert!(free_bytes(&canonical).is_some_and(|bytes| bytes > 0));
}
