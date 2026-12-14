use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use vsplit_core::{
    AudioBuffer, CancellationToken, JobManager, JobState, ModelId, Outcome, OutputFormat, Phase,
    Priority, SeparateRequest, Stem, separate_file_with,
};

const RATE: u32 = 8_000;

fn input(name: &str, frames: usize) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join("vsplit-phase").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("song.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..frames * 2 {
        writer.write_sample((i % 300) as i16).unwrap();
    }
    writer.finalize().unwrap();
    (path, dir)
}

fn request(input: PathBuf, out_dir: PathBuf) -> SeparateRequest {
    SeparateRequest {
        input,
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals],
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
    }
}

#[test]
fn a_run_reports_decode_load_model_every_block_and_write_in_order() {
    let (input, dir) = input("order", 1_000_000);
    let cancel = CancellationToken::new();
    let mut calls = 0;
    let mut backend =
        |block: &AudioBuffer, cancel: &CancellationToken, progress: &mut dyn FnMut(f32)| {
            if calls == 0 {
                cancel.in_phase(Phase::LoadModel, || progress(0.0));
            }
            calls += 1;
            progress(1.0);
            Ok(vec![(Stem::Vocals, block.clone())])
        };
    let mut seen: Vec<Option<Phase>> = Vec::new();
    let mut percent = Vec::new();

    separate_file_with(&request(input, dir), &mut backend, &cancel, &mut |p| {
        percent.push(p);
        if seen.last() != Some(&cancel.phase()) {
            seen.push(cancel.phase());
        }
    })
    .unwrap();

    let blocks = calls;
    assert!(blocks > 2, "{blocks}");
    let mut expected = vec![Some(Phase::Decode), Some(Phase::LoadModel)];
    expected.extend((1..=blocks).map(|block| {
        Some(Phase::Separate {
            block,
            blocks: Some(blocks),
        })
    }));
    expected.push(Some(Phase::Write));
    assert_eq!(seen, expected);
    assert!(percent.windows(2).all(|w| w[0] <= w[1]), "{percent:?}");
}

#[test]
fn phase_labels_read_as_one_line() {
    let separate = Phase::Separate {
        block: 3,
        blocks: Some(12),
    };
    assert_eq!(separate.to_string(), "separating block 3 of 12");
    assert_eq!(Phase::LoadModel.to_string(), "loading model");
}

#[test]
fn job_status_has_the_phase_only_while_the_job_runs() {
    let jobs = JobManager::new(1);
    let (go, wait) = mpsc::channel::<()>();
    let id = jobs.submit(move |cancel, _| {
        cancel.in_phase(Phase::Write, || wait.recv().unwrap());
        Ok(Outcome::default())
    });

    let running = poll(&jobs, id, |s| s.phase.is_some());
    assert_eq!(running.phase, Some(Phase::Write));
    let json = serde_json::to_value(&running).unwrap();
    assert_eq!(json["phase"], "write");

    go.send(()).unwrap();
    let done = poll(&jobs, id, |s| s.state == JobState::Done);
    assert_eq!(done.phase, None);
    assert!(serde_json::to_value(&done).unwrap().get("phase").is_none());
}

fn poll(
    jobs: &JobManager,
    id: vsplit_core::JobId,
    until: impl Fn(&vsplit_core::JobStatus) -> bool,
) -> vsplit_core::JobStatus {
    let start = Instant::now();
    loop {
        let status = jobs.status(id).unwrap();
        if until(&status) || start.elapsed() > Duration::from_secs(5) {
            return status;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
