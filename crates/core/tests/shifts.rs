use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, Backend, CancellationToken, ModelId, OutputFormat, Priority, SeparateRequest,
    Stem, decode, separate_file_with,
};

const RATE: u32 = 8_000;
const FRAMES: usize = 600_000;

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("vsplit-shifts").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_input(dir: &Path) -> PathBuf {
    let path = dir.join("song.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..FRAMES {
        let t = i as f32 / RATE as f32;
        writer.write_sample((t * 440.0).sin() * 0.5).unwrap();
        writer.write_sample((t * 97.0).cos() * 0.3).unwrap();
    }
    writer.finalize().unwrap();
    path
}

fn request(input: PathBuf, dir: PathBuf, shifts: u32) -> SeparateRequest {
    SeparateRequest {
        input,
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
        shifts,
        wiener_iterations: 0,
        overlap: None,
        skip_silent: false,
        band_limits: Vec::new(),
        ensemble: Vec::new(),
        reuse: false,
        target_lufs: None,
    }
}

/// Returns the block plus `noise` times a pseudo-random signal that differs per call.
fn noisy_backend(noise: f32, calls: &mut usize) -> Box<Backend<'_>> {
    Box::new(move |block, _, progress| {
        *calls += 1;
        let mut state = (*calls as u32).wrapping_mul(2_654_435_761);
        let channels = block
            .channels()
            .iter()
            .map(|c| {
                c.iter()
                    .map(|x| {
                        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        x + noise * (state as f32 / u32::MAX as f32 - 0.5)
                    })
                    .collect()
            })
            .collect();
        progress(0.5);
        progress(1.0);
        Ok(vec![(
            Stem::Vocals,
            AudioBuffer::new(block.sample_rate(), channels).unwrap(),
        )])
    })
}

/// Runs the separation and returns the backend calls, the progress values and the
/// root-mean-square error of the vocals against the input.
fn run(name: &str, shifts: u32, noise: f32) -> (usize, Vec<f32>, f32) {
    let dir = out_dir(name);
    let input = write_input(&dir);
    let mut calls = 0;
    let mut progress = Vec::new();
    let outcome = separate_file_with(
        &request(input.clone(), dir, shifts),
        &mut noisy_backend(noise, &mut calls),
        &CancellationToken::new(),
        &mut |p| progress.push(p),
    )
    .unwrap();
    let source = decode(&input).unwrap();
    let vocals = decode(&outcome.outputs[0]).unwrap();
    assert_eq!(vocals.frames(), source.frames());
    let (mut sum, mut n) = (0.0, 0);
    for (a, b) in vocals.channels().iter().zip(source.channels()) {
        for (x, y) in a.iter().zip(b) {
            sum += (x - y).powi(2);
            n += 1;
        }
    }
    (calls, progress, (sum / n as f32).sqrt())
}

#[test]
fn two_shifts_call_the_backend_three_times_per_block() {
    let (single, _, _) = run("calls-0", 0, 0.0);
    let (shifted, progress, _) = run("calls-2", 2, 0.0);

    assert!(single > 1, "input must span several blocks");
    assert_eq!(shifted, 3 * single);
    assert!(progress.windows(2).all(|w| w[0] <= w[1]), "{progress:?}");
    assert!(progress.iter().all(|p| (0.0..=1.0).contains(p)));
    assert!((progress.last().unwrap() - 1.0).abs() < 1e-3);
}

#[test]
fn shifted_runs_stay_sample_aligned() {
    let (_, _, error) = run("aligned", 3, 0.0);

    assert!(error < 1e-6, "rms error {error}");
}

#[test]
fn averaging_shifted_runs_lowers_the_noise() {
    let (_, _, single) = run("noise-0", 0, 0.2);
    let (_, _, shifted) = run("noise-4", 4, 0.2);

    assert!(shifted < single * 0.6, "single {single}, shifted {shifted}");
}

#[test]
fn overlap_outside_zero_to_nine_tenths_is_rejected() {
    for overlap in [-0.1, 0.95, f32::NAN] {
        let dir = out_dir("bad-overlap");
        let input = write_input(&dir);
        let request = SeparateRequest {
            overlap: Some(overlap),
            ..request(input, dir, 0)
        };

        let error = separate_file_with(
            &request,
            &mut noisy_backend(0.0, &mut 0),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err();

        assert_eq!(error.code(), "invalid_parameter", "{overlap}");
    }
}

#[test]
fn more_than_eight_shifts_are_rejected() {
    let dir = out_dir("too-many");
    let input = write_input(&dir);

    let error = separate_file_with(
        &request(input, dir, 9),
        &mut noisy_backend(0.0, &mut 0),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();

    assert_eq!(error.code(), "invalid_parameter");
}
