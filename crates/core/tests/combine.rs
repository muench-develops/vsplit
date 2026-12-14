use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, CancellationToken, ModelId, OutputFormat, Priority, SeparateRequest, Stem, decode,
    separate_file_with,
};

const RATE: u32 = 8_000;

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-combine").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_input(dir: &Path, frames: usize) -> PathBuf {
    let path = dir.join("song.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..frames {
        let t = i as f32 / RATE as f32;
        writer.write_sample((t * 440.0).sin() * 0.5).unwrap();
        writer.write_sample((t * 97.0).cos() * 0.3).unwrap();
    }
    writer.finalize().unwrap();
    path
}

fn request(input: PathBuf, dir: PathBuf, stems: Vec<Stem>) -> SeparateRequest {
    SeparateRequest {
        input,
        model: ModelId::new("fake").unwrap(),
        stems,
        format: Some(OutputFormat::Wav32Float),
        out_dir: dir,
        overwrite: true,
        max_memory_mb: Some(64),
        priority: Priority::default(),
        threads: None,
        naming: None,
        combine: true,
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
    }
}

fn scaled(block: &AudioBuffer, gain: f32) -> AudioBuffer {
    let channels = block
        .channels()
        .iter()
        .map(|c| c.iter().map(|x| x * gain).collect())
        .collect();
    AudioBuffer::new(block.sample_rate(), channels).unwrap()
}

/// Splits each block into vocals (a quarter) and instrumental (three quarters).
fn two_stems(
    block: &AudioBuffer,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> vsplit_core::Result<Vec<(Stem, AudioBuffer)>> {
    Ok(vec![
        (Stem::Vocals, scaled(block, 0.25)),
        (Stem::Instrumental, scaled(block, 0.75)),
    ])
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

#[test]
fn combining_all_stems_gives_back_the_original() {
    let dir = out_dir("all");
    let input = write_input(&dir, 600_000);

    let outcome = separate_file_with(
        &request(
            input.clone(),
            dir.clone(),
            vec![Stem::Vocals, Stem::Instrumental],
        ),
        &mut two_stems,
        &Default::default(),
        &mut |_| {},
    )
    .unwrap();

    assert_eq!(
        outcome.outputs,
        vec![dir.join("song_vocals+instrumental.wav")]
    );
    let (source, sum) = (
        decode(&input).unwrap(),
        decode(&outcome.outputs[0]).unwrap(),
    );
    assert_eq!(sum.frames(), source.frames());
    for (s, x) in sum.channels().iter().zip(source.channels()) {
        assert!(max_diff(s, x) < 1e-6);
    }
}

#[test]
fn combining_with_residual_adds_up_to_the_original() {
    let dir = out_dir("residual");
    let input = write_input(&dir, 50_000);

    let outcome = separate_file_with(
        &request(
            input.clone(),
            dir.clone(),
            vec![Stem::Vocals, Stem::Residual],
        ),
        &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
            Ok(vec![(Stem::Vocals, scaled(block, 0.25))])
        },
        &Default::default(),
        &mut |_| {},
    )
    .unwrap();

    assert_eq!(outcome.outputs, vec![dir.join("song_vocals+residual.wav")]);
    let (source, sum) = (
        decode(&input).unwrap(),
        decode(&outcome.outputs[0]).unwrap(),
    );
    for (s, x) in sum.channels().iter().zip(source.channels()) {
        assert!(max_diff(s, x) < 1e-6);
    }
}

#[test]
fn combining_no_stems_writes_nothing() {
    let dir = out_dir("none");
    let input = write_input(&dir, 1_000);

    let outcome = separate_file_with(
        &request(input, dir, vec![]),
        &mut |_: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| Ok(vec![]),
        &Default::default(),
        &mut |_| {},
    )
    .unwrap();

    assert!(outcome.outputs.is_empty());
}
