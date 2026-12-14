use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use vsplit_core::{
    Batch, BatchReport, EntryState, Error, JobManager, ModelId, Outcome, Runner, SeparateRequest,
    Stem, collect_inputs, separate_file_with,
};

fn workspace(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("batch-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("out")).unwrap();
    dir
}

/// A quarter second of stereo 16-bit noise.
fn tone(path: &Path) -> PathBuf {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 8_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..4_000 {
        writer.write_sample(((i * 7919) % 2000) as i16).unwrap();
    }
    writer.finalize().unwrap();
    path.to_owned()
}

fn request(out_dir: &Path) -> SeparateRequest {
    SeparateRequest {
        input: PathBuf::new(),
        model: ModelId::new("fake").unwrap(),
        stems: vec![Stem::Vocals, Stem::Instrumental],
        format: None,
        out_dir: out_dir.to_owned(),
        overwrite: false,
        max_memory_mb: None,
        priority: Default::default(),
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

type Calls = Arc<Mutex<Vec<PathBuf>>>;

/// Stands in for the model: every stem is a copy of the mix; records each input.
fn copy_runner(calls: &Calls) -> Runner {
    let calls = calls.clone();
    Arc::new(move |req, cancel, progress| {
        calls.lock().unwrap().push(req.input.clone());
        separate_file_with(
            req,
            &mut |block, _, p| {
                p(1.0);
                Ok(req.stems.iter().map(|&s| (s, block.clone())).collect())
            },
            cancel,
            progress,
        )
    })
}

fn wait(batch: &Batch) -> BatchReport {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let report = batch.report();
        if report.is_finished() {
            return report;
        }
        assert!(
            Instant::now() < deadline,
            "batch did not finish: {report:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn states(report: &BatchReport) -> Vec<EntryState> {
    report.entries.iter().map(|e| e.state).collect()
}

#[test]
fn collect_inputs_reads_folders_globs_and_playlists() {
    let dir = workspace("collect");
    let songs = dir.join("songs");
    std::fs::create_dir_all(songs.join("sub")).unwrap();
    for name in ["b.mp3", "a.wav", "notes.txt", "sub/c.flac"] {
        std::fs::write(songs.join(name), b"").unwrap();
    }
    let playlist = songs.join("list.m3u8");
    std::fs::write(&playlist, "#EXTM3U\n# comment\nsub/c.flac\n\na.wav\n").unwrap();

    assert_eq!(
        collect_inputs(&songs).unwrap(),
        [songs.join("a.wav"), songs.join("b.mp3")]
    );
    assert_eq!(
        collect_inputs(&songs.join("*.wav")).unwrap(),
        [songs.join("a.wav")]
    );
    assert_eq!(
        collect_inputs(&playlist).unwrap(),
        [songs.join("sub/c.flac"), songs.join("a.wav")]
    );
    assert!(collect_inputs(&songs.join("missing")).is_err());
}

#[test]
fn batch_writes_stems_by_naming_scheme_and_saves_a_json_report() {
    let dir = workspace("naming");
    let inputs = [tone(&dir.join("a.wav")), tone(&dir.join("b.wav"))];
    let out = dir.join("out");
    let calls = Calls::default();
    let batch = Batch::open(request(&out), &inputs, copy_runner(&calls)).unwrap();
    batch.submit(&JobManager::new(1));

    let report = wait(&batch);
    assert_eq!(states(&report), [EntryState::Done, EntryState::Done]);
    assert_eq!(
        report.entries[0].outputs[..2],
        [out.join("a/vocals.wav"), out.join("a/instrumental.wav")]
    );
    assert!(out.join("b/vocals.wav").is_file());
    let saved: BatchReport =
        serde_json::from_slice(&std::fs::read(out.join("vsplit-batch.json")).unwrap()).unwrap();
    assert_eq!(states(&saved), states(&report));
    assert_eq!(saved.counts[&EntryState::Done], 2);
}

#[test]
fn a_failing_entry_does_not_stop_the_others() {
    let dir = workspace("failure");
    let broken = dir.join("broken.wav");
    std::fs::write(&broken, b"not audio").unwrap();
    let inputs = [broken, tone(&dir.join("good.wav"))];
    let batch = Batch::open(
        request(&dir.join("out")),
        &inputs,
        copy_runner(&Calls::default()),
    )
    .unwrap();
    batch.submit(&JobManager::new(1));

    let report = wait(&batch);
    assert_eq!(states(&report), [EntryState::Failed, EntryState::Done]);
    assert!(report.entries[0].error.is_some());
}

#[test]
fn reopening_resumes_only_unfinished_entries() {
    let dir = workspace("resume");
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|n| tone(&dir.join(format!("{n}.wav"))));
    let out = dir.join("out");
    let queue = json!({ "entries": [
        { "input": a, "state": "done", "outputs": [out.join("a/vocals.wav")] },
        { "input": b, "state": "running" },
        { "input": c, "state": "cancelled" },
        { "input": d, "state": "failed", "error": "boom" },
    ]});
    std::fs::write(out.join("vsplit-batch.json"), queue.to_string()).unwrap();
    let e = tone(&dir.join("e.wav"));

    let calls = Calls::default();
    let inputs = [a, b.clone(), c.clone(), d, e.clone()];
    let batch = Batch::open(request(&out), &inputs, copy_runner(&calls)).unwrap();
    batch.submit(&JobManager::new(1));

    let report = wait(&batch);
    assert_eq!(*calls.lock().unwrap(), [b, c, e]);
    assert_eq!(
        states(&report),
        [
            EntryState::Done,
            EntryState::Done,
            EntryState::Done,
            EntryState::Failed,
            EntryState::Done
        ]
    );
}

#[test]
fn existing_files_are_never_overwritten() {
    let dir = workspace("no-overwrite");
    let input = tone(&dir.join("a.wav"));
    let out = dir.join("out");
    std::fs::create_dir_all(out.join("a")).unwrap();
    std::fs::write(out.join("a/vocals.wav"), b"keep").unwrap();
    let mut req = request(&out);
    req.overwrite = true;
    let batch = Batch::open(req, &[input], copy_runner(&Calls::default())).unwrap();
    batch.submit(&JobManager::new(1));

    let report = wait(&batch);
    assert_eq!(states(&report), [EntryState::Failed]);
    assert!(
        report.entries[0]
            .error
            .as_ref()
            .unwrap()
            .contains("already exists")
    );
    assert_eq!(std::fs::read(out.join("a/vocals.wav")).unwrap(), b"keep");
}

#[test]
fn a_title_cannot_lead_out_of_the_output_directory() {
    let dir = workspace("dot-title");
    // The file stem of "...wav" is "..".
    let input = tone(&dir.join("...wav"));
    let out = dir.join("out");
    let batch = Batch::open(request(&out), &[input], copy_runner(&Calls::default())).unwrap();
    batch.submit(&JobManager::new(1));

    assert_eq!(states(&wait(&batch)), [EntryState::Failed]);
    assert!(!dir.join("vocals.wav").exists());
}

#[test]
fn invalid_naming_schemes_are_rejected() {
    let dir = workspace("bad-naming");
    for naming in [
        "../{title}/{stem}.{ext}",
        "{title}.{ext}",
        "{title}/{unknown}/{stem}.{ext}",
        "/abs/{stem}.{ext}",
    ] {
        let mut req = request(&dir.join("out"));
        req.naming = Some(naming.to_owned());
        let result = Batch::open(req, &[], copy_runner(&Calls::default()));
        assert!(
            matches!(result, Err(Error::InvalidNaming(_))),
            "{naming} accepted"
        );
    }
}

#[test]
fn cancel_stops_the_batch_and_retry_failed_reruns_only_failed_entries() {
    let dir = workspace("cancel-retry");
    let inputs = ["a", "b", "c"].map(|n| tone(&dir.join(format!("{n}.wav"))));
    let slow: Runner = Arc::new(|_, cancel, _| {
        for _ in 0..50 {
            cancel.checkpoint()?;
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(Outcome::default())
    });
    let jobs = JobManager::new(1);
    let batch = Batch::open(request(&dir.join("out")), &inputs, slow).unwrap();
    batch.submit(&jobs);
    batch.cancel(&jobs);
    assert_eq!(states(&wait(&batch)), [EntryState::Cancelled; 3]);

    let failed_once = Arc::new(AtomicBool::new(false));
    let calls = Calls::default();
    let flaky: Runner = {
        let (failed_once, calls) = (failed_once.clone(), calls.clone());
        Arc::new(move |req, _, _| {
            calls.lock().unwrap().push(req.input.clone());
            if req.input.ends_with("a.wav") && !failed_once.swap(true, Ordering::SeqCst) {
                return Err(Error::Inference("flaky".into()));
            }
            Ok(Outcome::default())
        })
    };
    let out = dir.join("out2");
    std::fs::create_dir_all(&out).unwrap();
    let batch = Batch::open(request(&out), &inputs, flaky).unwrap();
    batch.submit(&jobs);
    assert_eq!(
        states(&wait(&batch)),
        [EntryState::Failed, EntryState::Done, EntryState::Done]
    );
    batch.retry_failed(&jobs);
    assert_eq!(states(&wait(&batch)), [EntryState::Done; 3]);
    assert_eq!(calls.lock().unwrap().len(), 4);
}
