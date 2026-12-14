use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, CancellationToken, Error, ModelId, OutputFormat, Priority, SeparateRequest, Stem,
    measure_levels, separate_file_with,
};

const RATE: u32 = 48_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("vsplit-measure-levels")
        .join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Two seconds of stereo float WAV with `amplitude` times a 997 Hz sine in both channels.
fn write_sine(path: &Path, amplitude: f32) {
    write_sine_with_dc(path, amplitude, 0.0);
}

/// Like [`write_sine`], shifted by `dc` in both channels.
fn write_sine_with_dc(path: &Path, amplitude: f32, dc: f32) {
    write_wave(path, |x| amplitude * x + dc);
}

/// Two seconds of stereo float WAV with `shape` of a 997 Hz unit sine in both channels.
fn write_wave(path: &Path, shape: impl Fn(f32) -> f32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..2 * RATE {
        let x = shape((std::f32::consts::TAU * 997.0 * i as f32 / RATE as f32).sin());
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn full_scale_997_hz_stereo_sine_measures_0_lufs() {
    let path = dir("full").join("sine.wav");
    write_sine(&path, 1.0);
    let levels = measure_levels(&path).unwrap();
    assert_eq!(levels.channels, 2);
    assert_eq!(levels.sample_rate, RATE);
    assert!((levels.duration_s - 2.0).abs() < 1e-9);
    assert!(levels.peak_dbfs.unwrap().abs() < 0.01);
    assert!((levels.rms_dbfs.unwrap() + 3.01).abs() < 0.01);
    let lufs = levels.loudness_lufs.unwrap();
    assert!(lufs.abs() < 0.1, "{lufs}");
}

#[test]
fn matches_the_levels_a_separation_reports_for_the_same_samples() {
    let dir = dir("same");
    let input = dir.join("song.wav");
    write_sine(&input, 0.5);
    let request = SeparateRequest {
        input: input.clone(),
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals],
        format: Some(OutputFormat::Wav32Float),
        out_dir: dir,
        overwrite: true,
        max_memory_mb: Some(64),
        priority: Priority::default(),
        threads: None,
        naming: None,
        combine: false,
        device: Default::default(),
        headroom: Default::default(),
        shifts: 0,
        wiener_iterations: 0,
        overlap: None,
        skip_silent: false,
        band_limits: Vec::new(),
        ensemble: Vec::new(),
        reuse: false,
        target_lufs: None,
    };
    let outcome = separate_file_with(
        &request,
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![(Stem::Vocals, block.clone())])
        },
        &Default::default(),
        &mut |_| {},
    )
    .unwrap();
    let stem = &outcome.levels[0];
    let file = measure_levels(&input).unwrap();
    // Chunk sizes differ, so sums may differ in the last bits.
    let same = |a: Option<f64>, b: Option<f64>| (a.unwrap() - b.unwrap()).abs() < 1e-9;
    assert!(same(file.peak_dbfs, stem.peak_dbfs));
    assert!(same(file.true_peak_dbtp, stem.true_peak_dbtp));
    assert!(same(file.rms_dbfs, stem.rms_dbfs));
    assert!(same(file.loudness_lufs, stem.loudness_lufs));
    assert_eq!(file.loudness_range_lu, stem.loudness_range_lu);
}

#[test]
fn silence_has_no_levels_instead_of_minus_infinity() {
    let path = dir("silence").join("silence.wav");
    write_sine(&path, 0.0);
    let levels = measure_levels(&path).unwrap();
    assert_eq!(levels.peak_dbfs, None);
    assert_eq!(levels.true_peak_dbtp, None);
    assert_eq!(levels.rms_dbfs, None);
    assert_eq!(levels.loudness_lufs, None);
    assert_eq!(levels.dc_offset_dbfs, None);
    let json = serde_json::to_value(&levels).unwrap();
    assert!(json["loudness_lufs"].is_null());
}

#[test]
fn unreadable_file_is_an_unsupported_format() {
    let path = dir("broken").join("broken.wav");
    std::fs::write(&path, b"not audio at all").unwrap();
    let err = measure_levels(&path).unwrap_err();
    assert!(matches!(err, Error::UnsupportedFormat { .. }), "{err:?}");
}

#[test]
fn dc_offset_of_a_shifted_sine_is_reported_in_dbfs() {
    let path = dir("dc").join("shifted.wav");
    write_sine_with_dc(&path, 0.5, 0.1);
    let dc = measure_levels(&path).unwrap().dc_offset_dbfs.unwrap();
    assert!((dc + 20.0).abs() <= 0.1, "{dc}");
}

#[test]
fn sine_over_whole_periods_has_no_dc_offset() {
    let path = dir("no-dc").join("sine.wav");
    write_sine(&path, 0.5);
    let dc = measure_levels(&path).unwrap().dc_offset_dbfs;
    assert!(dc.is_none_or(|db| db < -90.0), "{dc:?}");
}

#[test]
fn hard_clipped_sine_has_flat_peaks_and_a_note() {
    let path = dir("clipped").join("clipped.wav");
    write_wave(&path, |x| (1.5 * x).clamp(-1.0, 1.0));
    let levels = measure_levels(&path).unwrap();
    assert!(levels.flat_peaks > 0, "{levels:?}");
    assert_eq!(levels.notes.len(), 1, "{levels:?}");
    assert!(levels.notes[0].contains("clipped"), "{levels:?}");
}

#[test]
fn clean_sine_has_no_flat_peaks_and_no_note() {
    let path = dir("clean").join("clean.wav");
    write_sine(&path, 0.9);
    let levels = measure_levels(&path).unwrap();
    assert_eq!(levels.flat_peaks, 0);
    assert!(levels.notes.is_empty(), "{levels:?}");
}

#[test]
fn quiet_clipped_sine_below_minus_1_dbfs_has_no_flat_peaks() {
    let path = dir("quiet-clipped").join("quiet.wav");
    write_wave(&path, |x| (1.5 * x).clamp(-0.5, 0.5));
    assert_eq!(measure_levels(&path).unwrap().flat_peaks, 0);
}

/// Mono float WAV of `seconds` with a 997 Hz sine at `dbfs(t)` dBFS at second `t`.
fn write_levels(path: &Path, seconds: u32, dbfs: impl Fn(f32) -> f32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..seconds * RATE {
        let t = i as f32 / RATE as f32;
        let gain = 10f32.powf(dbfs(t) / 20.0);
        writer
            .write_sample(gain * (std::f32::consts::TAU * 997.0 * t).sin())
            .unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn ten_seconds_at_minus_20_then_ten_at_minus_30_have_a_range_of_10_lu() {
    let path = dir("lra-steps").join("steps.wav");
    write_levels(&path, 20, |t| if t < 10.0 { -20.0 } else { -30.0 });
    let lra = measure_levels(&path).unwrap().loudness_range_lu.unwrap();
    assert!((lra - 10.0).abs() <= 1.0, "{lra}");
}

#[test]
fn constant_sine_has_no_loudness_range() {
    let path = dir("lra-constant").join("constant.wav");
    write_levels(&path, 10, |_| -20.0);
    let lra = measure_levels(&path).unwrap().loudness_range_lu.unwrap();
    assert!(lra <= 0.1, "{lra}");
}

#[test]
fn silence_and_audio_under_3_seconds_have_no_loudness_range() {
    let path = dir("lra-silent").join("silent.wav");
    write_levels(&path, 5, |_| -200.0);
    assert_eq!(measure_levels(&path).unwrap().loudness_range_lu, None);
    let path = dir("lra-short").join("short.wav");
    write_sine(&path, 0.5);
    assert_eq!(measure_levels(&path).unwrap().loudness_range_lu, None);
}

/// Mono float WAV: `lead` seconds of silence, `body` seconds of a half-scale sine, `tail` of silence.
fn write_padded(path: &Path, lead: f32, body: f32, tail: f32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    let frames = |s: f32| (s * RATE as f32) as u32;
    for _ in 0..frames(lead) {
        writer.write_sample(0.0_f32).unwrap();
    }
    for i in 0..frames(body) {
        let x = 0.5 * (std::f32::consts::TAU * 997.0 * i as f32 / RATE as f32 + 1.0).sin();
        writer.write_sample(x).unwrap();
    }
    for _ in 0..frames(tail) {
        writer.write_sample(0.0_f32).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn silence_before_and_after_a_sine_is_measured_to_the_millisecond() {
    let path = dir("edge-silence").join("padded.wav");
    write_padded(&path, 0.5, 1.0, 0.25);
    let levels = measure_levels(&path).unwrap();
    assert!(
        (levels.leading_silence_s - 0.5).abs() <= 0.001,
        "{levels:?}"
    );
    assert!(
        (levels.trailing_silence_s - 0.25).abs() <= 0.001,
        "{levels:?}"
    );
}

#[test]
fn sine_without_padding_has_no_edge_silence() {
    let path = dir("edge-none").join("sine.wav");
    write_padded(&path, 0.0, 1.0, 0.0);
    let levels = measure_levels(&path).unwrap();
    assert_eq!(levels.leading_silence_s, 0.0);
    assert_eq!(levels.trailing_silence_s, 0.0);
}

#[test]
fn pure_silence_is_silent_from_both_edges() {
    let path = dir("edge-all").join("silence.wav");
    write_padded(&path, 1.5, 0.0, 0.0);
    let levels = measure_levels(&path).unwrap();
    assert_eq!(levels.leading_silence_s, levels.duration_s);
    assert_eq!(levels.trailing_silence_s, levels.duration_s);
}

/// One second of float WAV with a 997 Hz sine at `gains[c]` in channel `c`.
fn write_per_channel(path: &Path, gains: &[f32]) {
    let spec = hound::WavSpec {
        channels: gains.len() as u16,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..RATE {
        let x = (std::f32::consts::TAU * 997.0 * i as f32 / RATE as f32).sin();
        for gain in gains {
            writer.write_sample(gain * x).unwrap();
        }
    }
    writer.finalize().unwrap();
}

fn channel_levels(name: &str, gains: &[f32]) -> vsplit_core::FileLevels {
    let path = dir(name).join("channels.wav");
    write_per_channel(&path, gains);
    measure_levels(&path).unwrap()
}

#[test]
fn silent_right_channel_is_null_and_noted() {
    let levels = channel_levels("channel-silent", &[0.5, 0.0]);
    let rms = &levels.channel_rms_dbfs;
    assert_eq!(rms.len(), 2, "{levels:?}");
    assert!((rms[0].unwrap() + 9.0).abs() <= 0.1, "{levels:?}");
    assert_eq!(rms[1], None);
    assert!(
        levels
            .notes
            .iter()
            .any(|n| n.contains("channel 2 is silent")),
        "{levels:?}"
    );
}

#[test]
fn equal_channels_measure_equal_without_a_note() {
    let levels = channel_levels("channel-equal", &[0.5, 0.5]);
    let rms = &levels.channel_rms_dbfs;
    assert!(
        (rms[0].unwrap() - rms[1].unwrap()).abs() <= 0.1,
        "{levels:?}"
    );
    assert_eq!(levels.notes, Vec::<String>::new());
}

#[test]
fn right_channel_20_db_quieter_is_noted_as_imbalance() {
    let levels = channel_levels("channel-imbalance", &[0.5, 0.05]);
    let rms = &levels.channel_rms_dbfs;
    assert!(
        (rms[0].unwrap() - rms[1].unwrap() - 20.0).abs() <= 0.1,
        "{levels:?}"
    );
    assert!(
        levels.notes.iter().any(|n| n.contains("imbalance")),
        "{levels:?}"
    );
}

#[test]
fn mono_file_has_one_channel_level_and_no_note() {
    let levels = channel_levels("channel-mono", &[0.5]);
    assert_eq!(levels.channel_rms_dbfs.len(), 1, "{levels:?}");
    assert_eq!(levels.notes, Vec::<String>::new());
}

/// Mono float WAV alternating half-second parts: a sine at `amplitude`, then white noise
/// with an RMS of `noise_dbfs`, for `seconds`.
fn write_sine_and_noise(path: &Path, seconds: u32, amplitude: f32, noise_dbfs: f32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    // Uniform noise in [-a, a] has an RMS of a / sqrt(3).
    let a = 10f32.powf(noise_dbfs / 20.0) * 3f32.sqrt();
    let mut seed = 1_u32;
    for i in 0..seconds * RATE {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = a * (seed as f32 / u32::MAX as f32 * 2.0 - 1.0);
        let sine = amplitude * (std::f32::consts::TAU * 997.0 * i as f32 / RATE as f32).sin();
        let x = if (i / (RATE / 2)).is_multiple_of(2) {
            sine
        } else {
            noise
        };
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn noise_at_minus_50_in_the_pauses_is_the_noise_floor() {
    let path = dir("noise-floor").join("pauses.wav");
    write_sine_and_noise(&path, 4, 0.5, -50.0);
    let levels = measure_levels(&path).unwrap();
    let floor = levels.noise_floor_dbfs.unwrap();
    assert!((floor + 50.0).abs() <= 1.5, "{levels:?}");
}

#[test]
fn sine_without_pauses_has_its_own_level_as_floor_and_no_note() {
    let path = dir("noise-none").join("sine.wav");
    write_padded(&path, 0.0, 2.0, 0.0);
    let levels = measure_levels(&path).unwrap();
    let floor = levels.noise_floor_dbfs.unwrap();
    assert!(
        (floor - levels.rms_dbfs.unwrap()).abs() <= 0.5,
        "{levels:?}"
    );
    assert_eq!(levels.notes, Vec::<String>::new());
    assert_eq!(levels.noisy_floor_dbfs(), None);
}

#[test]
fn digital_silence_is_left_out_of_the_noise_floor() {
    let path = dir("noise-digital").join("padded.wav");
    write_padded(&path, 1.0, 1.0, 1.0);
    let levels = measure_levels(&path).unwrap();
    assert!(
        (levels.noise_floor_dbfs.unwrap() + 9.0).abs() <= 0.2,
        "{levels:?}"
    );
    let path = dir("noise-silent").join("silence.wav");
    write_padded(&path, 1.0, 0.0, 0.0);
    assert_eq!(measure_levels(&path).unwrap().noise_floor_dbfs, None);
}

#[test]
fn loud_noise_floor_far_below_the_music_is_noted() {
    let path = dir("noise-note").join("noisy.wav");
    write_sine_and_noise(&path, 4, 1.0, -40.0);
    let levels = measure_levels(&path).unwrap();
    assert!(
        levels.notes.iter().any(|n| n.contains("noise floor")),
        "{levels:?}"
    );
    assert_eq!(levels.noisy_floor_dbfs(), levels.noise_floor_dbfs);
}

/// Two seconds of stereo float WAV with `signal(t)` (t in seconds) in both channels.
fn write_signal(path: &Path, signal: impl Fn(f64) -> f64) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..2 * RATE {
        let x = signal(f64::from(i) / f64::from(RATE)) as f32;
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
}

/// Sine of `hz` with a peak of `dbfs`.
fn tone(hz: f64, dbfs: f64, t: f64) -> f64 {
    10_f64.powf(dbfs / 20.0) * (std::f64::consts::TAU * hz * t).sin()
}

#[test]
fn hum_at_50_hz_under_a_1_khz_sine_is_found_and_noted() {
    let path = dir("hum-50").join("hum.wav");
    write_signal(&path, |t| tone(1000.0, -10.0, t) + tone(50.0, -40.0, t));
    let levels = measure_levels(&path).unwrap();
    assert_eq!(levels.hum_hz, Some(50), "{levels:?}");
    assert!((levels.hum_dbfs.unwrap() + 40.0).abs() <= 1.0, "{levels:?}");
    assert!(
        levels.notes.iter().any(|n| n.contains("hum at 50 Hz")),
        "{levels:?}"
    );
}

#[test]
fn hum_at_60_hz_with_overtones_is_found() {
    let path = dir("hum-60").join("hum.wav");
    write_signal(&path, |t| {
        tone(1000.0, -10.0, t)
            + tone(60.0, -46.0, t)
            + tone(120.0, -46.0, t)
            + tone(180.0, -46.0, t)
    });
    let levels = measure_levels(&path).unwrap();
    assert_eq!(levels.hum_hz, Some(60), "{levels:?}");
    // Three lines at -46 dBFS add up to about -41.2 dBFS.
    assert!((levels.hum_dbfs.unwrap() + 41.2).abs() <= 1.0, "{levels:?}");
}

#[test]
fn sine_and_silence_have_no_hum() {
    let path = dir("hum-none").join("sine.wav");
    write_signal(&path, |t| tone(1000.0, -10.0, t));
    let levels = measure_levels(&path).unwrap();
    assert_eq!((levels.hum_hz, levels.hum_dbfs), (None, None), "{levels:?}");
    let path = dir("hum-silence").join("silence.wav");
    write_signal(&path, |_| 0.0);
    let levels = measure_levels(&path).unwrap();
    assert_eq!((levels.hum_hz, levels.hum_dbfs), (None, None), "{levels:?}");
}

#[test]
fn a_50_hz_tone_beside_an_equally_loud_55_hz_tone_is_no_hum() {
    let path = dir("hum-neighbour").join("bass.wav");
    write_signal(&path, |t| tone(50.0, -20.0, t) + tone(55.0, -20.0, t));
    let levels = measure_levels(&path).unwrap();
    assert_eq!((levels.hum_hz, levels.hum_dbfs), (None, None), "{levels:?}");
    assert!(
        !levels.notes.iter().any(|n| n.contains("hum")),
        "{levels:?}"
    );
}

#[test]
fn a_40_hz_bass_note_whose_3rd_harmonic_hits_120_hz_is_no_hum() {
    let path = dir("hum-overtone").join("bass.wav");
    write_signal(&path, |t| {
        tone(40.0, -20.0, t) + tone(80.0, -26.0, t) + tone(120.0, -30.0, t)
    });
    let levels = measure_levels(&path).unwrap();
    assert_eq!((levels.hum_hz, levels.hum_dbfs), (None, None), "{levels:?}");
}
