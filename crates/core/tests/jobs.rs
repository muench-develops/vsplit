use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use vsplit_core::{
    CancellationToken, EnsembleMember, Error, JobId, JobManager, JobState, JobStatus, ModelCache,
    ModelId, Outcome, Priority, Registry, RunInfo, SeparateRequest, Stem, decode, ensemble_members,
    separate_file,
};

fn wait_for(manager: &JobManager, id: JobId, done: impl Fn(&JobStatus) -> bool) -> JobStatus {
    // Generous for the model test, which may download first.
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        let status = manager.status(id).unwrap();
        if done(&status) {
            return status;
        }
        assert!(Instant::now() < deadline, "timed out, last {status:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn finished(status: &JobStatus) -> bool {
    !matches!(
        status.state,
        JobState::Queued | JobState::Running | JobState::Paused
    )
}

/// Fake separation that blocks until `release` is set.
fn blocking_task(
    release: &Arc<AtomicBool>,
) -> impl FnOnce(&vsplit_core::CancellationToken, &mut dyn FnMut(f32)) -> vsplit_core::Result<Outcome>
+ Send
+ 'static {
    let release = release.clone();
    move |_, _| {
        while !release.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(Outcome::default())
    }
}

#[test]
fn job_goes_from_queued_to_running_to_done_with_progress_and_outputs() {
    let manager = JobManager::new(1);
    let release = Arc::new(AtomicBool::new(false));
    let first = manager.submit(blocking_task(&release));
    let gate = release.clone();
    let second = manager.submit(move |_, progress| {
        progress(0.5);
        while !gate.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(vec![PathBuf::from("song_vocals.wav")].into())
    });

    wait_for(&manager, first, |s| s.state == JobState::Running);
    assert_eq!(manager.status(second).unwrap().state, JobState::Queued);
    release.store(true, Ordering::SeqCst);

    let done = wait_for(&manager, second, finished);
    assert_eq!(done.state, JobState::Done);
    assert_eq!(done.progress, 1.0);
    assert_eq!(done.outputs, vec![PathBuf::from("song_vocals.wav")]);
    assert_eq!(done.error, None);
}

#[test]
fn running_job_reports_progress() {
    let manager = JobManager::new(1);
    let release = Arc::new(AtomicBool::new(false));
    let gate = release.clone();
    let id = manager.submit(move |_, progress| {
        progress(0.25);
        while !gate.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(Outcome::default())
    });

    let running = wait_for(&manager, id, |s| s.progress == 0.25);
    assert_eq!(running.state, JobState::Running);
    release.store(true, Ordering::SeqCst);
    wait_for(&manager, id, finished);
}

#[test]
fn failing_job_reports_the_error() {
    let manager = JobManager::new(1);

    let id = manager.submit(|_, _| Err(Error::Inference("boom".into())));

    let status = wait_for(&manager, id, finished);
    assert_eq!(status.state, JobState::Failed);
    assert_eq!(status.error, Some(Error::Inference("boom".into()).report()));
}

#[test]
fn panicking_job_fails_and_the_worker_keeps_running() {
    let manager = JobManager::new(1);

    let crashed = manager.submit(|_, _| panic!("bug in a model"));
    let next = manager.submit(|_, _| Ok(Outcome::default()));

    assert_eq!(
        wait_for(&manager, crashed, finished).state,
        JobState::Failed
    );
    assert_eq!(wait_for(&manager, next, finished).state, JobState::Done);
}

#[test]
fn cancelling_a_running_job_stops_it() {
    let manager = JobManager::new(1);
    let id = manager.submit(|cancel, _| {
        while !cancel.is_cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(Error::Cancelled)
    });
    wait_for(&manager, id, |s| s.state == JobState::Running);

    manager.cancel(id).unwrap();

    assert_eq!(wait_for(&manager, id, finished).state, JobState::Cancelled);
}

#[test]
fn cancelled_queued_job_never_runs() {
    let manager = JobManager::new(1);
    let release = Arc::new(AtomicBool::new(false));
    let first = manager.submit(blocking_task(&release));
    let ran = Arc::new(AtomicBool::new(false));
    let flag = ran.clone();
    let queued = manager.submit(move |_, _| {
        flag.store(true, Ordering::SeqCst);
        Ok(Outcome::default())
    });

    manager.cancel(queued).unwrap();
    release.store(true, Ordering::SeqCst);

    assert_eq!(wait_for(&manager, first, finished).state, JobState::Done);
    assert_eq!(
        wait_for(&manager, queued, finished).state,
        JobState::Cancelled
    );
    assert!(!ran.load(Ordering::SeqCst));
}

#[test]
fn parallel_jobs_are_limited() {
    let manager = JobManager::new(2);
    let release = Arc::new(AtomicBool::new(false));
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let ids: Vec<JobId> = (0..4)
        .map(|_| {
            let (release, running, peak) = (release.clone(), running.clone(), peak.clone());
            manager.submit(move |_, _| {
                peak.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                while !release.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                running.fetch_sub(1, Ordering::SeqCst);
                Ok(Outcome::default())
            })
        })
        .collect();

    wait_for(&manager, ids[1], |s| s.state == JobState::Running);
    std::thread::sleep(Duration::from_millis(50));
    let queued = ids
        .iter()
        .filter(|&&id| manager.status(id).unwrap().state == JobState::Queued)
        .count();
    assert_eq!(queued, 2);
    release.store(true, Ordering::SeqCst);

    for id in ids {
        assert_eq!(wait_for(&manager, id, finished).state, JobState::Done);
    }
    assert_eq!(peak.load(Ordering::SeqCst), 2);
}

#[test]
fn unknown_job_is_an_error() {
    let manager = JobManager::new(1);
    let id = JobId::new(999);

    assert_eq!(manager.status(id).err(), Some(Error::UnknownJob(id)));
    assert_eq!(manager.cancel(id).err(), Some(Error::UnknownJob(id)));
    assert_eq!(manager.pause(id).err(), Some(Error::UnknownJob(id)));
    assert_eq!(manager.resume(id).err(), Some(Error::UnknownJob(id)));
}

/// Fake inference over four segments; each waits for a step from the test, then passes a
/// checkpoint and reports progress.
fn stepped_task(
    steps: Receiver<()>,
) -> impl FnOnce(&CancellationToken, &mut dyn FnMut(f32)) -> vsplit_core::Result<Outcome> + Send + 'static
{
    move |cancel, progress| {
        for i in 1..=4 {
            steps.recv().unwrap();
            cancel.checkpoint()?;
            progress(i as f32 / 4.0);
        }
        Ok(Outcome::default())
    }
}

#[test]
fn paused_job_keeps_its_progress_and_finishes_after_resume() {
    let manager = JobManager::new(1);
    let (step, steps) = channel();
    let id = manager.submit(stepped_task(steps));
    step.send(()).unwrap();
    step.send(()).unwrap();
    wait_for(&manager, id, |s| s.progress == 0.5);

    manager.pause(id).unwrap();
    step.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(50));

    let paused = manager.status(id).unwrap();
    assert_eq!((paused.state, paused.progress), (JobState::Paused, 0.5));

    manager.resume(id).unwrap();
    wait_for(&manager, id, |s| s.progress == 0.75);
    assert_eq!(manager.status(id).unwrap().state, JobState::Running);
    step.send(()).unwrap();
    let done = wait_for(&manager, id, finished);
    assert_eq!((done.state, done.progress), (JobState::Done, 1.0));
}

#[test]
fn cancelling_a_paused_job_stops_it() {
    let manager = JobManager::new(1);
    let (step, steps) = channel();
    let id = manager.submit(stepped_task(steps));
    wait_for(&manager, id, |s| s.state == JobState::Running);
    manager.pause(id).unwrap();
    step.send(()).unwrap();

    manager.cancel(id).unwrap();

    assert_eq!(wait_for(&manager, id, finished).state, JobState::Cancelled);
}

#[test]
fn paused_queued_job_waits_for_resume_and_then_runs() {
    let manager = JobManager::new(1);
    let release = Arc::new(AtomicBool::new(false));
    let first = manager.submit(blocking_task(&release));
    let second = manager.submit(|cancel, _| {
        cancel.checkpoint()?;
        Ok(Outcome::default())
    });
    wait_for(&manager, first, |s| s.state == JobState::Running);

    manager.pause(second).unwrap();
    release.store(true, Ordering::SeqCst);
    wait_for(&manager, first, finished);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(manager.status(second).unwrap().state, JobState::Paused);

    manager.resume(second).unwrap();

    assert_eq!(wait_for(&manager, second, finished).state, JobState::Done);
}

#[test]
fn paused_checkpoint_waits_without_using_cpu() {
    let token = CancellationToken::new();
    token.pause();
    let waiter = {
        let token = token.clone();
        std::thread::spawn(move || {
            let cpu = cpu_time::ThreadTime::now();
            token.checkpoint().unwrap();
            cpu.elapsed()
        })
    };

    std::thread::sleep(Duration::from_millis(300));
    assert!(!waiter.is_finished());
    token.resume();

    let cpu = waiter.join().unwrap();
    assert!(cpu < Duration::from_millis(50), "busy waiting: {cpu:?} CPU");
}

#[test]
fn cancel_wakes_a_paused_checkpoint() {
    let token = CancellationToken::new();
    token.pause();
    let waiter = {
        let token = token.clone();
        std::thread::spawn(move || token.checkpoint())
    };

    token.cancel();

    assert_eq!(waiter.join().unwrap(), Err(Error::Cancelled));
}

#[test]
fn eta_follows_the_measured_real_time_factor() {
    let manager = JobManager::new(1);
    let (release, wait) = channel::<()>();
    let audio_s = 10.0;
    let id = manager.submit_timed(Some(audio_s), move |_, progress| {
        std::thread::sleep(Duration::from_millis(100));
        progress(0.25);
        wait.recv().unwrap();
        Ok(Outcome::default())
    });

    let status = wait_for(&manager, id, |s| s.progress == 0.25);

    let rtf = status.rtf.unwrap();
    assert!(rtf >= 0.1 / (0.25 * audio_s), "rtf {rtf}");
    let eta = status.eta_s.unwrap();
    assert!(
        (eta - rtf * 0.75 * audio_s).abs() < 1e-9,
        "eta {eta}, rtf {rtf}"
    );
    release.send(()).unwrap();
    let done = wait_for(&manager, id, finished);
    assert_eq!(done.eta_s, None);
    assert!(done.rtf.unwrap() >= 0.1 / audio_s);
}

#[test]
fn eta_stands_still_while_paused_and_needs_no_audio_length() {
    let manager = JobManager::new(1);
    let (step, steps) = channel();
    let id = manager.submit(stepped_task(steps));
    assert_eq!(manager.status(id).unwrap().eta_s, None);
    step.send(()).unwrap();
    wait_for(&manager, id, |s| s.progress == 0.25);

    manager.pause(id).unwrap();
    let before = manager.status(id).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let after = manager.status(id).unwrap();

    assert!(before.eta_s.is_some());
    assert_eq!(before.eta_s, after.eta_s);
    assert_eq!(after.rtf, None);
    manager.cancel(id).unwrap();
}

fn request(input: PathBuf, out_dir: PathBuf) -> SeparateRequest {
    SeparateRequest {
        input,
        model: ModelId::new("spleeter-2stems").unwrap(),
        stems: vec![Stem::Vocals, Stem::Instrumental],
        format: None,
        out_dir,
        overwrite: true,
        max_memory_mb: None,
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

fn offline_cache() -> ModelCache {
    ModelCache::new(std::env::temp_dir().join("vsplit-jobs-empty-cache")).offline()
}

#[test]
fn separate_file_rejects_a_missing_output_dir_before_any_work() {
    let req = request(PathBuf::from("missing.wav"), PathBuf::from("no/such/dir"));

    let err = separate_file(
        &req,
        &Registry::builtin(),
        &offline_cache(),
        &Default::default(),
        &mut |_| {},
    )
    .err();

    assert_eq!(err, Some(Error::InvalidOutputDir(req.out_dir)));
}

#[test]
fn separate_file_rejects_an_unknown_model() {
    let mut req = request(PathBuf::from("missing.wav"), std::env::temp_dir());
    req.model = ModelId::new("no-such-model").unwrap();

    let err = separate_file(
        &req,
        &Registry::builtin(),
        &offline_cache(),
        &Default::default(),
        &mut |_| {},
    )
    .err();

    assert_eq!(err, Some(Error::UnknownModel(req.model)));
}

#[test]
fn separate_file_job_with_a_missing_input_fails() {
    let manager = JobManager::new(1);
    let req = request(PathBuf::from("no-such-input.wav"), std::env::temp_dir());

    let id = manager.submit(move |cancel, progress| {
        separate_file(
            &req,
            &Registry::builtin(),
            &offline_cache(),
            cancel,
            progress,
        )
    });

    let status = wait_for(&manager, id, finished);
    assert_eq!(status.state, JobState::Failed);
    assert!(
        status
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("no-such-input.wav"),
        "{status:?}"
    );
}

/// Downloads the real model (about 40 MB) into the user cache.
#[test]
#[ignore = "needs network and the Spleeter model"]
fn separate_file_job_writes_stems_residual_and_sidecar() {
    let dir = std::env::temp_dir().join("vsplit-jobs-e2e");
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("tone.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&input, spec).unwrap();
    for i in 0..44_100 * 3 {
        let x = (std::f32::consts::TAU * 220.0 * i as f32 / 44_100.0).sin();
        writer.write_sample((x * 8000.0) as i16).unwrap();
        writer.write_sample((x * 8000.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
    let manager = JobManager::new(1);
    let mut req = request(input.clone(), dir.clone());
    req.stems = vec![Stem::Residual, Stem::Vocals];
    // Small enough for several blocks, so the block crossfades run through the real model.
    req.max_memory_mb = Some(8);
    req.threads = Some(2);
    let cache = ModelCache::new(ModelCache::default_root().unwrap());

    let id = manager.submit_timed(Some(3.0), move |cancel, progress| {
        separate_file(&req, &Registry::builtin(), &cache, cancel, progress)
    });

    let status = wait_for(&manager, id, finished);
    assert_eq!(status.state, JobState::Done, "{status:?}");
    assert!(status.rtf.is_some_and(|rtf| rtf > 0.0), "{status:?}");
    assert_eq!(
        status.outputs,
        vec![
            dir.join("tone_vocals.wav"),
            dir.join("tone_residual.wav"),
            dir.join("tone.vsplit.json"),
        ]
    );
    for path in &status.outputs[..2] {
        assert_eq!(vsplit_core::decode(path).unwrap().frames(), 44_100 * 3);
    }
    let level = vsplit_core::verify_stems(&input, &status.outputs[..2]).unwrap();
    assert!(level < -80.0, "residual at {level} dBFS");
}

#[test]
fn done_job_reports_peak_memory_and_notes() {
    let manager = JobManager::new(1);

    let id = manager.submit(|_, _| {
        Ok(Outcome {
            outputs: vec![PathBuf::from("a.wav")],
            peak_memory_mb: Some(42),
            notes: vec!["retried".into()],
            ..Outcome::default()
        })
    });

    let status = wait_for(&manager, id, finished);
    assert_eq!(status.state, JobState::Done);
    assert_eq!(status.outputs, vec![PathBuf::from("a.wav")]);
    assert_eq!(status.peak_memory_mb, Some(42));
    assert_eq!(status.notes, vec!["retried".to_owned()]);
}

#[test]
fn separate_file_rejects_an_ensemble_of_one_model_before_any_work() {
    let mut req = request(PathBuf::from("missing.wav"), std::env::temp_dir());
    req.ensemble = vec![EnsembleMember {
        model: req.model.clone(),
        weight: 1.0,
    }];

    let err = separate_file(
        &req,
        &Registry::builtin(),
        &offline_cache(),
        &Default::default(),
        &mut |_| {},
    )
    .unwrap_err();

    assert_eq!(err.code(), "invalid_parameter");
}

#[test]
#[ignore = "needs network and the Spleeter model"]
fn ensemble_of_one_model_twice_matches_the_single_run_and_lists_both_in_the_sidecar() {
    let dir = std::env::temp_dir().join("vsplit-jobs-ensemble");
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("tone.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 44_100,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&input, spec).unwrap();
    for i in 0..44_100 * 3 {
        let t = i as f32 / 44_100.0;
        writer
            .write_sample((std::f32::consts::TAU * 220.0 * t).sin() * 0.3)
            .unwrap();
        writer
            .write_sample((std::f32::consts::TAU * 330.0 * t).sin() * 0.3)
            .unwrap();
    }
    writer.finalize().unwrap();
    let cache = ModelCache::new(ModelCache::default_root().unwrap());
    let run = |sub: &str, ensemble: Vec<EnsembleMember>| {
        let out = dir.join(sub);
        std::fs::create_dir_all(&out).unwrap();
        let mut req = request(input.clone(), out);
        req.stems = vec![Stem::Vocals];
        req.ensemble = ensemble;
        separate_file(
            &req,
            &Registry::builtin(),
            &cache,
            &Default::default(),
            &mut |_| {},
        )
        .unwrap()
    };
    let spleeter = ModelId::new("spleeter-2stems").unwrap();
    let members =
        ensemble_members(vec![spleeter.clone(), spleeter], Some(vec![0.25, 0.75])).unwrap();

    let single = run("single", Vec::new());
    let ensemble = run("ensemble", members);

    let (a, b) = (
        decode(&single.outputs[0]).unwrap(),
        decode(&ensemble.outputs[0]).unwrap(),
    );
    for (x, y) in a.channels().iter().zip(b.channels()) {
        let diff = x
            .iter()
            .zip(y)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max);
        assert!(diff < 1e-4, "max difference {diff}");
    }
    let info: RunInfo =
        serde_json::from_slice(&std::fs::read(&ensemble.outputs[1]).unwrap()).unwrap();
    let weights: Vec<f32> = info.ensemble.iter().map(|m| m.weight).collect();
    assert_eq!(weights, [0.25, 0.75]);
    assert!(
        info.ensemble
            .iter()
            .all(|m| m.model_sha256 == info.model_sha256)
    );
}
