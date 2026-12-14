use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, Backend, CancellationToken, Error, ModelId, OutputFormat, Priority,
    SeparateRequest, Stem, decode, separate_file_with,
};

const RATE: u32 = 8_000;

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-memory-budget").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stereo 32-bit float input, so stems can be compared without quantization.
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

fn request(input: PathBuf, dir: PathBuf, max_memory_mb: u64) -> SeparateRequest {
    SeparateRequest {
        input,
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals, Stem::Residual],
        format: Some(OutputFormat::Wav32Float),
        out_dir: dir,
        overwrite: true,
        max_memory_mb: Some(max_memory_mb),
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
    }
}

/// Vocals are a quarter of the block; fails like a real backend on blocks above `limit`.
fn quarter_up_to(limit: usize, blocks: &mut Vec<usize>) -> Box<Backend<'_>> {
    Box::new(
        move |block: &AudioBuffer, _: &CancellationToken, progress: &mut dyn FnMut(f32)| {
            blocks.push(block.frames());
            if block.frames() > limit {
                return Err(Error::OutOfMemory);
            }
            progress(1.0);
            let quarter = block
                .channels()
                .iter()
                .map(|c| c.iter().map(|x| x * 0.25).collect())
                .collect();
            Ok(vec![(
                Stem::Vocals,
                AudioBuffer::new(block.sample_rate(), quarter)?,
            )])
        },
    )
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

#[test]
fn stems_line_up_with_the_source_across_block_seams() {
    let dir = out_dir("seams");
    let frames = 1_000_000;
    let input = write_input(&dir, frames);
    let mut blocks = Vec::new();
    let mut progress = Vec::new();

    let outcome = separate_file_with(
        &request(input.clone(), dir.clone(), 64),
        &mut quarter_up_to(usize::MAX, &mut blocks),
        &Default::default(),
        &mut |p| progress.push(p),
    )
    .unwrap();

    assert!(blocks.len() > 3, "{blocks:?}");
    assert_eq!(
        outcome.outputs,
        vec![dir.join("song_vocals.wav"), dir.join("song_residual.wav")]
    );
    let source = decode(&input).unwrap();
    for (path, gain) in outcome.outputs.iter().zip([0.25, 0.75]) {
        let stem = decode(path).unwrap();
        assert_eq!(stem.frames(), frames);
        for (s, x) in stem.channels().iter().zip(source.channels()) {
            let expected: Vec<f32> = x.iter().map(|x| x * gain).collect();
            assert!(max_diff(s, &expected) < 1e-6, "{}", path.display());
        }
    }
    assert!(progress.windows(2).all(|w| w[0] <= w[1]), "{progress:?}");
    assert!(progress.last().unwrap() > &0.99);
    assert!(outcome.notes.is_empty());
}

#[test]
fn out_of_memory_retries_with_smaller_blocks_and_says_so() {
    let dir = out_dir("oom");
    let input = write_input(&dir, 600_000);
    let mut blocks = Vec::new();

    let outcome = separate_file_with(
        &request(input, dir.clone(), 64),
        &mut quarter_up_to(200_000, &mut blocks),
        &Default::default(),
        &mut |_| {},
    )
    .unwrap();

    assert!(blocks[0] > 200_000);
    assert!(blocks.last().unwrap() <= &200_000);
    assert_eq!(outcome.notes.len(), 1, "{:?}", outcome.notes);
    assert!(
        outcome.notes[0].contains("out of memory"),
        "{:?}",
        outcome.notes
    );
    assert!(outcome.peak_memory_mb.unwrap() < 64);
    assert_eq!(decode(&outcome.outputs[0]).unwrap().frames(), 600_000);
}

#[test]
fn out_of_memory_on_the_smallest_block_fails_clearly() {
    let dir = out_dir("oom-always");
    let input = write_input(&dir, 100_000);
    let mut blocks = Vec::new();

    let err = separate_file_with(
        &request(input, dir.clone(), 64),
        &mut quarter_up_to(0, &mut blocks),
        &Default::default(),
        &mut |_| {},
    )
    .err();

    assert_eq!(err, Some(Error::OutOfMemory));
    assert!(
        !dir.join("song_vocals.wav").exists(),
        "no partial file is left behind"
    );
}

#[test]
fn a_budget_below_the_minimum_block_is_rejected() {
    let dir = out_dir("tiny");
    let input = write_input(&dir, 1_000);
    let mut blocks = Vec::new();

    let err = separate_file_with(
        &request(input, dir, 1),
        &mut quarter_up_to(usize::MAX, &mut blocks),
        &Default::default(),
        &mut |_| {},
    )
    .err();

    assert!(matches!(err, Some(Error::MemoryBudget { .. })), "{err:?}");
    assert!(blocks.is_empty());
}

#[test]
fn a_huge_budget_does_not_overflow() {
    let dir = out_dir("huge");
    let input = write_input(&dir, 1_000);
    let mut blocks = Vec::new();

    separate_file_with(
        &request(input, dir, u64::MAX),
        &mut quarter_up_to(usize::MAX, &mut blocks),
        &Default::default(),
        &mut |_| {},
    )
    .unwrap();

    assert_eq!(blocks, vec![1_000]);
}

#[test]
fn backend_runs_below_normal_priority_by_default_and_normal_on_request() {
    let dir = out_dir("priority");
    let input = write_input(&dir, RATE as usize);
    let normal = thread_priority::get_current_thread_priority().unwrap();
    let seen = |priority| {
        let mut seen = None;
        let request = SeparateRequest {
            priority,
            ..request(input.clone(), dir.clone(), 64)
        };
        separate_file_with(
            &request,
            &mut |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
                seen = Some(thread_priority::get_current_thread_priority().unwrap());
                Ok(vec![(Stem::Vocals, block.clone())])
            },
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        seen.unwrap()
    };

    assert_eq!(Priority::default(), Priority::BelowNormal);
    assert_ne!(seen(Priority::BelowNormal), normal);
    assert_eq!(seen(Priority::Normal), normal);
    assert_eq!(
        thread_priority::get_current_thread_priority().unwrap(),
        normal
    );
}
