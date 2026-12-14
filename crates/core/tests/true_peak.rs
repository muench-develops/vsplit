use std::path::PathBuf;

use vsplit_core::{
    AudioBuffer, CancellationToken, ModelId, Outcome, OutputFormat, Priority, SeparateRequest,
    Stem, separate_file_with,
};

/// Stereo sine at a quarter of `rate`, shifted by 45° and faded in and out: every sample of
/// the steady part is ±0.7071, its peaks of 1.0 fall between two samples.
fn write_input(rate: u32) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir()
        .join("vsplit-true-peak")
        .join(rate.to_string());
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("song.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    let frames = rate as usize;
    for i in 0..frames {
        let fade = (i.min(frames - 1 - i) as f32 / 1_000.0).min(1.0);
        let x = [1.0, 1.0, -1.0, -1.0][i % 4] * std::f32::consts::FRAC_1_SQRT_2 * fade;
        writer.write_sample(x).unwrap();
        writer.write_sample(x).unwrap();
    }
    writer.finalize().unwrap();
    (dir, path)
}

fn scaled(block: &AudioBuffer, gain: f32) -> AudioBuffer {
    let channels = block
        .channels()
        .iter()
        .map(|c| c.iter().map(|&x| x * gain).collect())
        .collect();
    AudioBuffer::new(block.sample_rate(), channels).unwrap()
}

/// Vocals: the input times 1.2 (samples at -1.4 dBFS, true peak +1.6 dBTP).
/// Instrumental: the input at half level (true peak -6.0 dBTP).
fn run(rate: u32) -> Outcome {
    let (out_dir, input) = write_input(rate);
    let request = SeparateRequest {
        input,
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals, Stem::Instrumental],
        format: Some(OutputFormat::Wav16),
        out_dir,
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
    separate_file_with(
        &request,
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![
                (Stem::Vocals, scaled(block, 1.2)),
                (Stem::Instrumental, scaled(block, 0.5)),
            ])
        },
        &Default::default(),
        &mut |_| {},
    )
    .unwrap()
}

#[test]
fn levels_report_the_true_peak_and_notes_name_stems_above_0_dbtp() {
    for rate in [48_000, 44_100] {
        let outcome = run(rate);
        let [vocals, instrumental] = [&outcome.levels[0], &outcome.levels[1]];
        assert!((vocals.peak_dbfs.unwrap() + 1.43).abs() < 0.01, "{rate} Hz");
        assert_eq!(vocals.clipped_samples, 0);
        let tp = vocals.true_peak_dbtp.unwrap();
        assert!((tp - 1.58).abs() < 0.1, "{rate} Hz: {tp}");
        let tp = instrumental.true_peak_dbtp.unwrap();
        assert!((tp + 6.02).abs() < 0.1, "{rate} Hz: {tp}");

        let notes: Vec<_> = outcome
            .notes
            .iter()
            .filter(|n| n.contains("dBTP"))
            .collect();
        assert_eq!(notes.len(), 1, "{:?}", outcome.notes);
        assert!(notes[0].starts_with("vocals "), "{}", notes[0]);
    }
}
