use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, CPU_FALLBACK_NOTE, CancellationToken, Device, Error, ModelCache, ModelId, Outcome,
    OutputFormat, PreviewRequest, Registry, Result, SampleRate, SeparateRequest, Stem, Tags,
    decode, separate_file_with, separate_preview, separate_preview_with, write_stem,
};

const RATE: usize = 8_000;

fn workspace(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("preview-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Four seconds of mono WAV 16 whose sample `i` encodes its own position, written as
/// `<dir>/song_vocals.wav`.
fn ramp(dir: &Path) -> PathBuf {
    let samples = (0..4 * RATE).map(|i| (i % 1000) as f32 / 2000.0).collect();
    let audio = AudioBuffer::new(SampleRate::new(RATE as u32).unwrap(), vec![samples]).unwrap();
    write_stem(
        &audio,
        &dir.join("song.wav"),
        Stem::Vocals,
        OutputFormat::Wav16,
        &Tags::default(),
        dir,
        true,
    )
    .unwrap()
}

fn request(input: &Path, out_dir: &Path, start_s: f64, duration_s: f64) -> PreviewRequest {
    PreviewRequest {
        input: input.to_owned(),
        out_dir: out_dir.to_owned(),
        start_s,
        duration_s,
        models: vec![ModelId::new("spleeter-2stems").unwrap()],
        overwrite: false,
        overlap: None,
        wiener_iterations: 0,
        device: Device::Cpu,
        target_lufs: None,
    }
}

/// Copies the mix into every stem and counts the frames that reach the "model".
fn counting_run(
    frames: &mut usize,
) -> impl FnMut(&SeparateRequest, &CancellationToken, &mut dyn FnMut(f32)) -> Result<Outcome> + '_ {
    move |req, cancel, progress| {
        separate_file_with(
            req,
            &mut |block, _, p| {
                *frames += block.frames();
                p(1.0);
                Ok(req.stems.iter().map(|&s| (s, block.clone())).collect())
            },
            cancel,
            progress,
        )
    }
}

#[test]
fn preview_separates_only_the_excerpt_into_one_folder_per_model() {
    let dir = workspace("excerpt");
    let input = ramp(&dir);
    let mut frames = 0;
    let mut seen = Vec::new();

    let outcome = separate_preview_with(
        &request(&input, &dir, 1.5, 1.0),
        &Registry::builtin(),
        &mut counting_run(&mut frames),
        &CancellationToken::new(),
        &mut |p| seen.push(p),
    )
    .unwrap();

    let model_dir = dir.join("spleeter-2stems");
    assert_eq!(
        outcome.outputs,
        [
            dir.join("song_vocals_preview.wav"),
            model_dir.join("song_vocals_preview_vocals.wav"),
            model_dir.join("song_vocals_preview_instrumental.wav"),
        ]
    );
    assert_eq!(frames, RATE);
    let excerpt = decode(&outcome.outputs[0]).unwrap();
    let source = decode(&input).unwrap();
    assert_eq!(
        excerpt.channels()[0],
        source.channels()[0][RATE * 3 / 2..][..RATE]
    );
    assert_eq!(seen.last(), Some(&1.0));
}

#[test]
fn preview_reports_whether_every_model_allows_commercial_use() {
    let dir = workspace("commercial");
    let input = ramp(&dir);
    let preview = |models: &[&str]| {
        let out = dir.join(models.join("+"));
        std::fs::create_dir_all(&out).unwrap();
        let req = PreviewRequest {
            models: models.iter().map(|m| ModelId::new(m).unwrap()).collect(),
            ..request(&input, &out, 0.0, 0.5)
        };
        separate_preview_with(
            &req,
            &Registry::builtin(),
            &mut counting_run(&mut 0),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap()
        .commercial_use
    };

    assert_eq!(preview(&["umx-hq"]), Some(true));
    assert_eq!(preview(&["umx-hq", "spleeter-2stems"]), Some(false));
}

#[test]
fn work_grows_with_the_excerpt_length_not_the_file_length() {
    let dir = workspace("proportional");
    let input = ramp(&dir);
    let run = |seconds: f64| {
        let out = dir.join(format!("out-{seconds}"));
        std::fs::create_dir_all(&out).unwrap();
        let mut frames = 0;
        separate_preview_with(
            &request(&input, &out, 0.5, seconds),
            &Registry::builtin(),
            &mut counting_run(&mut frames),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        frames
    };

    assert_eq!((run(1.0), run(2.0)), (RATE, 2 * RATE));
}

#[test]
fn an_excerpt_past_the_end_is_cut_at_the_end() {
    let dir = workspace("tail");
    let input = ramp(&dir);
    let mut frames = 0;

    separate_preview_with(
        &request(&input, &dir, 3.5, 15.0),
        &Registry::builtin(),
        &mut counting_run(&mut frames),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();

    assert_eq!(frames, RATE / 2);
}

#[test]
fn preview_runs_on_the_requested_device_and_keeps_the_fallback_note() {
    let dir = workspace("device");
    let input = ramp(&dir);
    let note = format!("cuda unavailable (not compiled in), {CPU_FALLBACK_NOTE}");

    let outcome = separate_preview_with(
        &PreviewRequest {
            device: Device::Cuda,
            ..request(&input, &dir, 0.0, 1.0)
        },
        &Registry::builtin(),
        &mut |req, _, _| {
            assert_eq!(req.device, Device::Cuda);
            Ok(Outcome {
                notes: vec![note.clone()],
                ..Outcome::default()
            })
        },
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();

    assert_eq!(outcome.notes, [note]);
}

#[test]
fn preview_brings_every_model_run_to_the_target_loudness() {
    let dir = workspace("target-lufs");
    let input = ramp(&dir);

    separate_preview_with(
        &PreviewRequest {
            target_lufs: Some(-16.0),
            ..request(&input, &dir, 0.0, 1.0)
        },
        &Registry::builtin(),
        &mut |req, _, _| {
            assert_eq!(req.target_lufs, Some(-16.0));
            Ok(Outcome::default())
        },
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
}

/// Real fallback: a device that is not compiled in runs the preview on the CPU and says so.
#[cfg(not(feature = "cuda"))]
#[test]
#[ignore = "needs network and the Spleeter model"]
fn spleeter_preview_on_a_missing_device_falls_back_to_the_cpu() {
    let dir = workspace("device-fallback");
    let input = ramp(&dir);
    let outcome = separate_preview(
        &PreviewRequest {
            device: Device::Cuda,
            ..request(&input, &dir, 0.0, 1.0)
        },
        &Registry::builtin(),
        &ModelCache::new(ModelCache::default_root().unwrap()),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();

    assert!(
        outcome.notes.iter().any(|n| n.ends_with(CPU_FALLBACK_NOTE)),
        "{:?}",
        outcome.notes
    );
}

#[test]
fn invalid_ranges_and_models_fail_before_any_file_is_written() {
    let dir = workspace("invalid");
    let input = ramp(&dir);
    let unknown = ModelId::new("nope").unwrap();
    let cases = [
        (request(&input, &dir, -1.0, 1.0), "start_s"),
        (request(&input, &dir, 0.0, 0.0), "duration_s"),
        (request(&input, &dir, f64::NAN, 1.0), "start_s"),
        (request(&input, &dir, 4.0, 1.0), "end of the audio"),
        (
            PreviewRequest {
                models: vec![],
                ..request(&input, &dir, 0.0, 1.0)
            },
            "at least one model",
        ),
        (
            PreviewRequest {
                models: vec![unknown.clone()],
                ..request(&input, &dir, 0.0, 1.0)
            },
            "unknown model",
        ),
        (
            PreviewRequest {
                overlap: Some(0.95),
                ..request(&input, &dir, 0.0, 1.0)
            },
            "overlap must be",
        ),
        (
            PreviewRequest {
                target_lufs: Some(-50.0),
                ..request(&input, &dir, 0.0, 1.0)
            },
            "target_lufs must be",
        ),
    ];

    for (req, expected) in cases {
        let err = separate_preview_with(
            &req,
            &Registry::builtin(),
            &mut counting_run(&mut 0),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains(expected), "{err} / {expected}");
    }
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["song_vocals.wav"]);
    assert!(matches!(
        separate_preview_with(
            &PreviewRequest {
                models: vec![unknown.clone()],
                ..request(&input, &dir, 0.0, 1.0)
            },
            &Registry::builtin(),
            &mut counting_run(&mut 0),
            &CancellationToken::new(),
            &mut |_| {},
        ),
        Err(Error::UnknownModel(id)) if id == unknown
    ));
}

/// Real Spleeter on a 60 s synthetic mix: a 30 s preview takes about twice as long as a
/// 15 s one (cost grows in whole model segments of about 12 s). A preview from 0 s matches
/// the full run up to its last segment. Prints the deviations documented in
/// docs/architecture.md.
#[test]
#[ignore = "needs network and the Spleeter model"]
fn spleeter_preview_scales_with_length_and_matches_the_full_run_on_its_grid() {
    use std::f32::consts::TAU;
    use std::time::Instant;

    let dir = workspace("spleeter");
    let rate = 44_100;
    let tone = |freq: f32, i: usize| (TAU * freq * i as f32 / rate as f32).sin();
    let mix: Vec<f32> = (0..60 * rate)
        .map(|i| {
            let vibrato = 220.0 + 5.0 * (TAU * 5.0 * i as f32 / rate as f32).sin();
            0.3 * (1..6)
                .map(|h| tone(vibrato * h as f32, i) / h as f32)
                .sum::<f32>()
                + 0.3 * tone(55.0, i)
        })
        .collect();
    let audio = AudioBuffer::new(SampleRate::new(rate as u32).unwrap(), vec![mix; 2]).unwrap();
    let input = dir.join("mix.wav");
    write_stem(
        &audio,
        &input,
        Stem::Vocals,
        OutputFormat::Wav32Float,
        &Tags::default(),
        &dir,
        true,
    )
    .unwrap();
    let input = dir.join("mix_vocals.wav");
    let registry = Registry::builtin();
    let cache = ModelCache::new(ModelCache::default_root().unwrap());
    let preview = |name: &str, start_s: f64, duration_s: f64| {
        let out = dir.join(name);
        std::fs::create_dir_all(&out).unwrap();
        let started = Instant::now();
        let outcome = separate_preview(
            &request(&input, &out, start_s, duration_s),
            &registry,
            &cache,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        (started.elapsed().as_secs_f64(), outcome.outputs[1].clone())
    };
    // Warm-up loads the model files into the OS cache.
    preview("warmup", 0.0, 1.0);

    // Fastest of three runs, so a busy machine does not decide the ratio.
    let fastest = |name: &str, duration_s: f64| {
        (0..3)
            .map(|i| preview(&format!("{name}{i}"), 15.0, duration_s))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap()
    };
    let (short, _) = fastest("short", 15.0);
    let (long, shifted) = fastest("long", 30.0);
    let (_, aligned) = preview("aligned", 0.0, 30.0);
    let (_, full) = preview("full", 0.0, 60.0);

    let ratio = long / short;
    println!("15 s: {short:.2} s, 30 s: {long:.2} s, ratio {ratio:.2}");
    assert!((1.3..3.0).contains(&ratio), "ratio {ratio}");
    let vocals = |path: &Path| decode(path).unwrap().channels()[0].clone();
    let (full, aligned, shifted) = (vocals(&full), vocals(&aligned), vocals(&shifted));
    let seconds = |from: usize, to: usize| from * rate..to * rate;
    assert!(deviation_db(&aligned[seconds(0, 15)], &full[seconds(0, 15)]) < -60.0);
    for s in 15..30 {
        let d = deviation_db(&aligned[seconds(s, s + 1)], &full[seconds(s, s + 1)]);
        println!("from 0 s, second {s}: {d:.1} dB");
    }
    for (from, to) in [(0, 1), (1, 29), (29, 30)] {
        let d = deviation_db(
            &shifted[seconds(from, to)],
            &full[seconds(15 + from, 15 + to)],
        );
        println!("from 15 s, seconds {from}..{to}: {d:.1} dB");
    }
}

/// Energy of `a - b` relative to `b`.
fn deviation_db(a: &[f32], b: &[f32]) -> f32 {
    let diff: f32 = a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum();
    let signal: f32 = b.iter().map(|y| y.powi(2)).sum();
    10.0 * (diff / signal).log10()
}
