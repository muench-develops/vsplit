use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rmcp::model::{
    CallToolRequestParams, CallToolResult, NumberOrString, ProgressNotificationParam,
    ProgressToken, RequestMetaObject,
};
use rmcp::service::{NotificationContext, RoleClient, RunningService};
use rmcp::{ClientHandler, ServiceExt};
use serde_json::{Value, json};
use vsplit_core::{
    AudioBuffer, CancellationToken, Device, Estimate, ModelCache, Outcome, OutputFormat, Phase,
    Registry, Result, SampleRate, SeparateRequest, Stem, Step, Tags, benchmark_with,
    check_disk_space, decode_source, separate_file_recorded, separate_file_with, write_stem,
};
use vsplit_mcp::{AllowedDirs, Server};

/// Collects the progress values the server sends.
#[derive(Clone, Default)]
struct Client {
    progress: Arc<Mutex<Vec<f64>>>,
}

impl ClientHandler for Client {
    async fn on_progress(
        &self,
        params: ProgressNotificationParam,
        _: NotificationContext<RoleClient>,
    ) {
        self.progress.lock().unwrap().push(params.progress);
    }
}

type Session = RunningService<RoleClient, Client>;

/// Fresh directory with `allowed/` and `outside/` sub-directories.
fn workspace(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("mcp-jobs-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("allowed")).unwrap();
    std::fs::create_dir_all(dir.join("outside")).unwrap();
    dir
}

/// One second of quiet stereo noise as `<dir>/song_vocals.wav`.
fn song(dir: &Path) -> PathBuf {
    let rate = 8_000;
    let channel: Vec<f32> = (0..rate)
        .map(|i| ((i * 7919) % 200) as f32 / 1000.0)
        .collect();
    let audio = AudioBuffer::new(SampleRate::new(rate as u32).unwrap(), vec![channel; 2]).unwrap();
    let tags = Tags::default();
    let song = dir.join("song.wav");
    write_stem(
        &audio,
        &song,
        Stem::Vocals,
        OutputFormat::Wav16,
        &tags,
        dir,
        true,
    )
    .unwrap()
}

type Runner = fn(&SeparateRequest, &CancellationToken, &mut dyn FnMut(f32)) -> Result<Outcome>;

/// Stands in for the model: every requested stem is a copy of the mix.
fn copy_runner(
    req: &SeparateRequest,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    let stems: Vec<Stem> = req
        .stems
        .iter()
        .copied()
        .filter(|&s| s != Stem::Residual)
        .collect();
    separate_file_with(
        req,
        &mut |block, _, p| {
            p(1.0);
            Ok(stems.iter().map(|&s| (s, block.clone())).collect())
        },
        cancel,
        progress,
    )
}

/// Four blocks of 100 ms, each with a checkpoint, its phase and a progress report.
fn slow_runner(
    _: &SeparateRequest,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    for step in 1..=4 {
        cancel.checkpoint()?;
        cancel.set_phase(Phase::Separate {
            block: step,
            blocks: Some(4),
        });
        std::thread::sleep(Duration::from_millis(100));
        progress(step as f32 / 4.0);
    }
    Ok(Outcome::default())
}

async fn start(dir: &Path, runner: Runner) -> (Session, Client) {
    serve(server(dir).with_runner(Arc::new(runner))).await
}

fn server(dir: &Path) -> Server {
    Server::new(
        ModelCache::new(dir.join("cache")),
        AllowedDirs::new([dir.join("allowed")]),
    )
}

async fn serve(server: Server) -> (Session, Client) {
    let (server_io, client_io) = tokio::io::duplex(1 << 16);
    tokio::spawn(async move { server.serve(server_io).await.unwrap().waiting().await });
    let client = Client::default();
    (client.clone().serve(client_io).await.unwrap(), client)
}

async fn call(session: &Session, tool: &'static str, args: Value) -> CallToolResult {
    call_with(session, CallToolRequestParams::new(tool), args).await
}

async fn call_with(
    session: &Session,
    params: CallToolRequestParams,
    args: Value,
) -> CallToolResult {
    let Value::Object(args) = args else {
        panic!("arguments must be an object")
    };
    session
        .call_tool(params.with_arguments(args))
        .await
        .unwrap()
}

fn ok(result: CallToolResult) -> Value {
    assert_ne!(result.is_error, Some(true), "{:?}", result.content);
    result.structured_content.unwrap()
}

fn error_text(result: &CallToolResult) -> String {
    assert_eq!(
        result.is_error,
        Some(true),
        "{:?}",
        result.structured_content
    );
    serde_json::to_string(&result.content).unwrap()
}

async fn submit(session: &Session, input: &Path, out_dir: &Path) -> Value {
    let args = json!({ "input": input, "out_dir": out_dir, "model": "spleeter-2stems" });
    ok(call(session, "separate_file", args).await)["job_id"].clone()
}

async fn wait_until(session: &Session, job_id: &Value, state: &str) -> Value {
    for _ in 0..200 {
        let status = ok(call(session, "job_status", json!({ "job_id": job_id })).await);
        if status["state"] == state {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("job {job_id} never reached {state}");
}

#[tokio::test]
async fn separate_file_runs_a_job_that_writes_every_stem() {
    let dir = workspace("separate");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, copy_runner).await;

    let job_id = submit(&session, &input, &allowed).await;
    let done = wait_until(&session, &job_id, "done").await;

    assert_eq!(done["progress"], 1.0);
    let outputs: Vec<PathBuf> = serde_json::from_value(done["outputs"].clone()).unwrap();
    let names: Vec<_> = outputs
        .iter()
        .map(|p| p.file_name().unwrap().to_owned())
        .collect();
    assert_eq!(
        names,
        ["song_vocals_vocals.wav", "song_vocals_instrumental.wav"]
    );
    assert!(outputs.iter().all(|p| p.is_file()));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn separate_file_carries_the_source_tags_into_the_stems() {
    let dir = workspace("tags");
    let allowed = dir.join("allowed");
    let source = decode_source(&song(&allowed)).unwrap().audio;
    let tags = Tags {
        title: Some("Song".into()),
        artist: Some("Band".into()),
        album: Some("Album".into()),
        date: Some("2001".into()),
        track: Some("3".into()),
        genre: Some("Jazz".into()),
    };
    let input = write_stem(
        &source,
        &allowed.join("tagged.wav"),
        Stem::Vocals,
        OutputFormat::Flac,
        &tags,
        &allowed,
        true,
    )
    .unwrap();
    let (session, _) = start(&dir, copy_runner).await;
    let args = json!({
        "input": input, "out_dir": allowed, "model": "spleeter-2stems", "format": "flac",
    });

    let job_id = ok(call(&session, "separate_file", args).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;

    let outputs: Vec<PathBuf> = serde_json::from_value(done["outputs"].clone()).unwrap();
    assert!(!outputs.is_empty());
    for output in outputs {
        assert_eq!(decode_source(&output).unwrap().tags, tags);
    }
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn separate_file_with_combine_writes_one_sum_of_the_stems() {
    let dir = workspace("combine");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, copy_runner).await;
    let args = json!({
        "input": input, "out_dir": allowed, "model": "spleeter-2stems",
        "stems": ["vocals", "instrumental"], "combine": true,
    });

    let job_id = ok(call(&session, "separate_file", args).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;

    let outputs: Vec<PathBuf> = serde_json::from_value(done["outputs"].clone()).unwrap();
    assert_eq!(
        outputs[0].file_name().unwrap(),
        "song_vocals_vocals+instrumental.wav"
    );
    assert_eq!(outputs.len(), 1);
    session.cancel().await.unwrap();
}

/// Stands in for a model whose stems are ten times as loud as the mix.
fn loud_runner(
    req: &SeparateRequest,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    separate_file_with(
        req,
        &mut |block, _, _| {
            let loud = block
                .channels()
                .iter()
                .map(|c| c.iter().map(|x| x * 10.0).collect())
                .collect();
            Ok(vec![(
                Stem::Vocals,
                AudioBuffer::new(block.sample_rate(), loud)?,
            )])
        },
        cancel,
        progress,
    )
}

#[tokio::test]
async fn separate_file_reports_clipping_per_stem_and_normalize_avoids_it() {
    let dir = workspace("headroom");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, loud_runner).await;
    let args = |headroom: &str| {
        json!({
            "input": input, "out_dir": allowed, "model": "spleeter-2stems",
            "stems": ["vocals"], "overwrite": true, "headroom": headroom,
        })
    };

    let job_id = ok(call(&session, "separate_file", args("off")).await)["job_id"].clone();
    let off = wait_until(&session, &job_id, "done").await;
    let job_id = ok(call(&session, "separate_file", args("normalize")).await)["job_id"].clone();
    let normalized = wait_until(&session, &job_id, "done").await;

    assert_eq!(off["levels"][0]["stem"], "vocals");
    assert!(off["levels"][0]["peak_dbfs"].as_f64().unwrap() > 0.0);
    assert!(off["levels"][0]["clipped_samples"].as_u64().unwrap() > 0);
    let true_peak = off["levels"][0]["true_peak_dbtp"].as_f64().unwrap();
    assert!(true_peak >= off["levels"][0]["peak_dbfs"].as_f64().unwrap());
    assert!(off["levels"][0].get("dc_offset_dbfs").is_some());
    assert!(off["levels"][0].get("loudness_range_lu").is_some());
    assert!(off["levels"][0]["flat_peaks"].as_u64().is_some());
    assert!(off["notes"][0].as_str().unwrap().contains("clipped"));
    assert!(normalized["levels"][0]["peak_dbfs"].as_f64().unwrap() <= -0.099);
    assert_eq!(normalized["levels"][0]["clipped_samples"], 0);
    session.cancel().await.unwrap();
}

/// Stands in for a model whose drums are only a faint copy of the mix.
fn faint_drums_runner(
    req: &SeparateRequest,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    separate_file_with(
        req,
        &mut |block, _, _| {
            let faint = block
                .channels()
                .iter()
                .map(|c| c.iter().map(|x| x * 1e-5).collect())
                .collect();
            Ok(vec![
                (Stem::Vocals, block.clone()),
                (Stem::Drums, AudioBuffer::new(block.sample_rate(), faint)?),
            ])
        },
        cancel,
        progress,
    )
}

#[tokio::test]
async fn separate_file_skips_nearly_silent_stems_on_request() {
    let dir = workspace("skip-silent");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, faint_drums_runner).await;

    let args = json!({
        "input": input, "out_dir": allowed, "model": "spleeter-2stems",
        "stems": ["vocals", "drums"], "overwrite": true, "skip_silent": true,
    });
    let job_id = ok(call(&session, "separate_file", args).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;

    let outputs: Vec<PathBuf> = serde_json::from_value(done["outputs"].clone()).unwrap();
    assert!(
        outputs
            .iter()
            .all(|p| !p.to_string_lossy().contains("drums"))
    );
    assert_eq!(done["levels"].as_array().unwrap().len(), 1);
    assert!(done["levels"][0]["rms_dbfs"].as_f64().unwrap() > -60.0);
    assert!(done["levels"][0]["loudness_lufs"].as_f64().unwrap() > -70.0);
    let notes = done["notes"].to_string();
    assert!(notes.contains("drums is nearly silent"), "{notes}");
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn separate_file_brings_stems_to_target_lufs() {
    let dir = workspace("target-lufs");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, faint_drums_runner).await;
    let args = |target: f64| {
        json!({
            "input": input, "out_dir": allowed, "model": "spleeter-2stems",
            "stems": ["vocals", "drums"], "overwrite": true, "target_lufs": target,
        })
    };

    let rejected = call(&session, "separate_file", args(1.0)).await;
    let job_id = ok(call(&session, "separate_file", args(-20.0)).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;

    assert!(error_text(&rejected).contains("invalid_parameter"));
    let vocals = &done["levels"][0];
    assert!((vocals["loudness_lufs"].as_f64().unwrap() + 20.0).abs() <= 0.2);
    assert!(vocals["gain_db"].is_number());
    assert!(done["levels"][1].get("gain_db").is_none());
    let notes = done["notes"].to_string();
    assert!(notes.contains("no longer add up"), "{notes}");
    session.cancel().await.unwrap();
}

/// Reports the requested device as the only note.
fn device_runner(
    req: &SeparateRequest,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    Ok(Outcome {
        notes: vec![format!("{:?}", req.device)],
        ..Outcome::default()
    })
}

#[tokio::test]
async fn separate_file_passes_the_requested_device_to_the_runner() {
    let dir = workspace("device");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, device_runner).await;
    let args = |device: Option<&str>| {
        let mut args = json!({ "input": input, "out_dir": allowed, "model": "spleeter-2stems" });
        if let Some(device) = device {
            args["device"] = device.into();
        }
        args
    };

    for (device, expected) in [(Some("directml"), "Directml"), (None, "Cpu")] {
        let job_id = ok(call(&session, "separate_file", args(device)).await)["job_id"].clone();
        let done = wait_until(&session, &job_id, "done").await;
        assert_eq!(done["notes"], json!([expected]));
    }
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn separate_preview_passes_the_requested_device_to_the_runner() {
    let dir = workspace("preview-device");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, device_runner).await;
    let args = |device: &str| {
        json!({
            "input": input, "out_dir": allowed, "duration_s": 0.5,
            "models": ["spleeter-2stems"], "overwrite": true, "device": device,
        })
    };

    let job_id = ok(call(&session, "separate_preview", args("directml")).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;
    let unknown = session
        .call_tool(
            CallToolRequestParams::new("separate_preview")
                .with_arguments(args("gpu").as_object().unwrap().clone()),
        )
        .await;

    assert_eq!(done["notes"], json!(["Directml"]));
    assert!(
        unknown.as_ref().map_or(true, |r| r.is_error == Some(true)),
        "{unknown:?}"
    );
    assert!(format!("{unknown:?}").contains("gpu"), "{unknown:?}");
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn separate_preview_runs_each_model_on_the_excerpt_into_its_own_folder() {
    let dir = workspace("preview");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, copy_runner).await;
    let args = |out_dir: &Path, model: &str| {
        json!({
            "input": input, "out_dir": out_dir, "start_s": 0.25, "duration_s": 0.5,
            "models": [model],
        })
    };

    let started = ok(call(
        &session,
        "separate_preview",
        args(&allowed, "spleeter-2stems"),
    )
    .await);
    let done = wait_until(&session, &started["job_id"], "done").await;

    let out_dir = allowed.canonicalize().unwrap();
    let model_dir = out_dir.join("spleeter-2stems");
    let outputs: Vec<PathBuf> = serde_json::from_value(done["outputs"].clone()).unwrap();
    assert_eq!(
        outputs,
        [
            out_dir.join("song_vocals_preview.wav"),
            model_dir.join("song_vocals_preview_vocals.wav"),
            model_dir.join("song_vocals_preview_instrumental.wav"),
        ]
    );
    let outside = call(
        &session,
        "separate_preview",
        args(&dir.join("outside"), "spleeter-2stems"),
    )
    .await;
    assert!(error_text(&outside).contains("allowed directories"));
    let unknown = call(&session, "separate_preview", args(&allowed, "nope")).await;
    assert!(error_text(&unknown).contains("unknown model"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn separate_preview_brings_the_stems_to_target_lufs() {
    let dir = workspace("preview-lufs");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, copy_runner).await;
    let args = |target: f64| {
        json!({
            "input": input, "out_dir": allowed, "duration_s": 0.5,
            "models": ["spleeter-2stems"], "target_lufs": target,
        })
    };

    let started = ok(call(&session, "separate_preview", args(-16.0)).await);
    let done = wait_until(&session, &started["job_id"], "done").await;

    assert!(
        format!("{}", done["notes"]).contains("target_lufs"),
        "{done}"
    );
    let invalid = call(&session, "separate_preview", args(-50.0)).await;
    assert!(error_text(&invalid).contains("target_lufs must be"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn cancel_job_stops_a_running_job() {
    let dir = workspace("cancel");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, slow_runner).await;

    let job_id = submit(&session, &input, &allowed).await;
    wait_until(&session, &job_id, "running").await;
    ok(call(&session, "cancel_job", json!({ "job_id": job_id })).await);
    let cancelled = wait_until(&session, &job_id, "cancelled").await;

    assert!(cancelled["progress"].as_f64().unwrap() < 1.0);
    let unknown = call(&session, "cancel_job", json!({ "job_id": 999 })).await;
    assert!(error_text(&unknown).contains("unknown job"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn job_status_reports_the_phase_of_a_running_job_only() {
    let dir = workspace("phase");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, slow_runner).await;

    let job_id = submit(&session, &input, &allowed).await;
    wait_until(&session, &job_id, "running").await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let running = ok(call(&session, "job_status", json!({ "job_id": job_id })).await);
    let done = wait_until(&session, &job_id, "done").await;

    assert_eq!(running["phase"], "separate", "{running}");
    assert_eq!(running["blocks"], 4);
    assert!((1..=4).contains(&running["block"].as_u64().unwrap()));
    assert!(done.get("phase").is_none(), "{done}");
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn pause_and_resume_job_keep_the_progress() {
    let dir = workspace("pause");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, slow_runner).await;

    let job_id = submit(&session, &input, &allowed).await;
    ok(call(&session, "pause_job", json!({ "job_id": job_id })).await);
    let paused = wait_until(&session, &job_id, "paused").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let still = ok(call(&session, "job_status", json!({ "job_id": job_id })).await);
    assert_eq!(still["state"], "paused");
    assert!(still["progress"].as_f64() <= Some(0.25), "{paused} {still}");

    ok(call(&session, "resume_job", json!({ "job_id": job_id })).await);
    wait_until(&session, &job_id, "done").await;
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn analyze_audio_reports_tempo_and_key_of_files_in_allowed_directories() {
    let dir = workspace("analyze");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let analysis = ok(call(&session, "analyze_audio", json!({ "input": inside })).await);
    // One second is too short to analyse.
    assert_eq!(analysis["bpm"], "unknown");
    assert_eq!(analysis["key"], "unknown");
    assert_eq!(analysis["bpm_confidence"], 0.0);
    assert_eq!(analysis["key_confidence"], 0.0);

    let result = call(&session, "analyze_audio", json!({ "input": foreign })).await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}
#[tokio::test]
async fn stereo_report_checks_the_phase_of_files_in_allowed_directories() {
    let dir = workspace("stereo");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let report = ok(call(&session, "stereo_report", json!({ "input": inside })).await);
    // Both channels of the test song are identical.
    assert_eq!(report["correlation"], 1.0);
    assert_eq!(report["mono_loss_db"], 0.0);
    assert_eq!(report["notes"], json!([]));

    let result = call(&session, "stereo_report", json!({ "input": foreign })).await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn measure_levels_reports_levels_of_files_in_allowed_directories() {
    let dir = workspace("levels");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let levels = ok(call(&session, "measure_levels", json!({ "input": inside })).await);
    assert_eq!(levels["channels"], 2);
    assert_eq!(levels["duration_s"], 1.0);
    for key in ["peak_dbfs", "true_peak_dbtp", "rms_dbfs", "loudness_lufs"] {
        assert!(
            levels[key].as_f64().is_some_and(|v| v < 0.0),
            "{key}: {levels}"
        );
    }
    assert!(levels.get("dc_offset_dbfs").is_some(), "{levels}");
    // One second is shorter than a 3 s short-term window.
    assert_eq!(
        levels.get("loudness_range_lu"),
        Some(&json!(null)),
        "{levels}"
    );
    assert_eq!(levels["flat_peaks"], 0, "{levels}");
    assert_eq!(levels["leading_silence_s"], 0.0, "{levels}");
    assert_eq!(levels["trailing_silence_s"], 0.0, "{levels}");
    let channel_rms = levels["channel_rms_dbfs"].as_array().unwrap();
    assert_eq!(channel_rms.len(), 2, "{levels}");
    assert!(channel_rms.iter().all(|v| v.as_f64().is_some()), "{levels}");
    assert!(
        levels["noise_floor_dbfs"].as_f64().is_some_and(|v| v < 0.0),
        "{levels}"
    );
    for key in ["hum_hz", "hum_dbfs"] {
        assert_eq!(levels.get(key), Some(&json!(null)), "{key}: {levels}");
    }
    assert_eq!(levels["notes"], json!([]), "{levels}");

    let result = call(&session, "measure_levels", json!({ "input": foreign })).await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn detect_clicks_checks_files_in_allowed_directories() {
    let dir = workspace("clicks");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let report = ok(call(&session, "detect_clicks", json!({ "input": inside })).await);
    assert!(report["count"].is_u64(), "{report}");
    assert!(report["clicks"].is_array(), "{report}");

    let result = call(
        &session,
        "detect_clicks",
        json!({ "input": inside, "threshold_db": 5 }),
    )
    .await;
    assert!(
        error_text(&result).contains("threshold_db"),
        "{}",
        error_text(&result)
    );
    let result = call(&session, "detect_clicks", json!({ "input": foreign })).await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn band_energy_checks_files_in_allowed_directories() {
    let dir = workspace("bands");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let report = ok(call(&session, "band_energy", json!({ "input": inside })).await);
    assert!(!report["bands"].as_array().unwrap().is_empty(), "{report}");

    let result = call(&session, "band_energy", json!({ "input": foreign })).await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn spectral_cutoff_checks_files_in_allowed_directories() {
    let dir = workspace("cutoff");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let report = ok(call(&session, "spectral_cutoff", json!({ "input": inside })).await);
    assert!(report["nyquist_hz"].as_f64().unwrap() > 0.0, "{report}");

    let result = call(&session, "spectral_cutoff", json!({ "input": foreign })).await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn bleed_report_compares_two_files_in_allowed_directories() {
    let dir = workspace("bleed");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let report = ok(call(
        &session,
        "bleed_report",
        json!({ "a": inside, "b": inside, "window_s": 0.5 }),
    )
    .await);
    assert_eq!(report["correlation"], 1.0, "{report}");
    assert_eq!(
        report["windows"].as_array().map(Vec::len),
        Some(2),
        "{report}"
    );

    let result = call(
        &session,
        "bleed_report",
        json!({ "a": inside, "b": foreign }),
    )
    .await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn align_offset_compares_two_files_in_allowed_directories() {
    let dir = workspace("align");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let report = ok(call(
        &session,
        "align_offset",
        json!({ "reference": inside, "other": inside, "max_offset_s": 0.1 }),
    )
    .await);
    assert_eq!(report["offset_frames"], 0, "{report}");

    let result = call(
        &session,
        "align_offset",
        json!({ "reference": foreign, "other": inside }),
    )
    .await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn null_test_measures_the_residual_of_files_in_allowed_directories() {
    let dir = workspace("null-test");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let report = ok(call(
        &session,
        "null_test",
        json!({ "original": inside, "stems": [inside] }),
    )
    .await);
    assert_eq!(report["residual_db"], Value::Null, "{report}");
    assert_eq!(report["windows"], json!([]), "{report}");

    let result = call(
        &session,
        "null_test",
        json!({ "original": inside, "stems": [inside, foreign] }),
    )
    .await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn compare_to_reference_scores_files_in_allowed_directories() {
    let dir = workspace("compare-to-reference");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let report = ok(call(
        &session,
        "compare_to_reference",
        json!({ "estimate": inside, "reference": inside }),
    )
    .await);
    assert!(report["sdr_db"].as_f64().unwrap() >= 100.0, "{report}");
    assert!(report["frames_compared"].as_u64().unwrap() > 0, "{report}");

    for (estimate, reference) in [(&foreign, &inside), (&inside, &foreign)] {
        let result = call(
            &session,
            "compare_to_reference",
            json!({ "estimate": estimate, "reference": reference }),
        )
        .await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn waveform_peaks_summarizes_files_in_allowed_directories() {
    let dir = workspace("waveform");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let waveform = ok(call(
        &session,
        "waveform_peaks",
        json!({ "input": inside, "buckets": 8 }),
    )
    .await);
    assert_eq!(waveform["duration_s"], 1.0);
    let buckets = waveform["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 8, "{waveform}");
    assert!(buckets[0]["min"].as_f64().unwrap() <= buckets[0]["max"].as_f64().unwrap());

    let result = call(
        &session,
        "waveform_peaks",
        json!({ "input": inside, "buckets": 0 }),
    )
    .await;
    assert!(
        error_text(&result).contains("buckets"),
        "{}",
        error_text(&result)
    );
    let result = call(
        &session,
        "waveform_peaks",
        json!({ "input": foreign, "buckets": 8 }),
    )
    .await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn loudness_timeline_reports_points_for_files_in_allowed_directories() {
    let dir = workspace("loudness-timeline");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let timeline = ok(call(
        &session,
        "loudness_timeline",
        json!({ "input": inside, "step_s": 0.5 }),
    )
    .await);
    let points = timeline["points"].as_array().unwrap();
    assert_eq!(points.len(), 2, "{timeline}");
    assert_eq!(points[1]["time_s"], 1.0);
    assert!(points[1]["momentary_lufs"].is_number(), "{timeline}");
    assert!(points[1]["short_term_lufs"].is_null(), "{timeline}");
    let default = ok(call(&session, "loudness_timeline", json!({ "input": inside })).await);
    assert_eq!(default["points"].as_array().unwrap().len(), 1, "{default}");

    let result = call(
        &session,
        "loudness_timeline",
        json!({ "input": inside, "step_s": 20 }),
    )
    .await;
    assert!(
        error_text(&result).contains("step_s"),
        "{}",
        error_text(&result)
    );
    let result = call(&session, "loudness_timeline", json!({ "input": foreign })).await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn mix_stems_writes_the_mix_into_an_allowed_directory() {
    let dir = workspace("mix");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let mix = |input: &Path, name: &str| {
        json!({
            "inputs": [{ "path": inside, "gain_db": 0.0 }, { "path": input, "gain_db": -15.0 }],
            "out_dir": allowed,
            "name": name,
            "format": "wav32f",
        })
    };

    let done = ok(call(&session, "mix_stems", mix(&inside, "karaoke")).await);
    assert!(
        done["path"].as_str().unwrap().ends_with("karaoke.wav"),
        "{done}"
    );
    assert!(done["level"]["loudness_lufs"].is_f64(), "{done}");
    assert!(allowed.join("karaoke.wav").is_file());

    let result = call(&session, "mix_stems", mix(&foreign, "other")).await;
    assert!(error_text(&result).contains("allowed directories"));
    for name in ["../escape", "song:stream", ""] {
        let result = call(&session, "mix_stems", mix(&inside, name)).await;
        assert!(error_text(&result).contains("plain file name"), "{name}");
    }
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn remove_dc_writes_the_copy_into_an_allowed_directory() {
    let dir = workspace("remove-dc");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let fix = |input: &Path, out_dir: &Path, name: &str| json!({ "input": input, "out_dir": out_dir, "name": name, "format": "flac" });

    let done = ok(call(&session, "remove_dc", fix(&inside, &allowed, "song_dc")).await);
    assert!(
        done["path"].as_str().unwrap().ends_with("song_dc.flac"),
        "{done}"
    );
    assert!(done["removed_dbfs"].is_array(), "{done}");
    assert!(done["level"]["peak_dbfs"].is_f64(), "{done}");
    assert!(allowed.join("song_dc.flac").is_file());

    for (input, out_dir) in [(&foreign, &allowed), (&inside, &dir.join("outside"))] {
        let result = call(&session, "remove_dc", fix(input, out_dir, "other")).await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    let result = call(&session, "remove_dc", fix(&inside, &allowed, "../escape")).await;
    assert!(error_text(&result).contains("plain file name"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn shift_audio_writes_the_shifted_copy_into_an_allowed_directory() {
    let dir = workspace("shift-audio");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let shift = |input: &Path, out_dir: &Path, offset_ms: f64| json!({ "input": input, "out_dir": out_dir, "offset_ms": offset_ms });

    let done = ok(call(&session, "shift_audio", shift(&inside, &allowed, 10.0)).await);
    assert!(
        done["path"]
            .as_str()
            .unwrap()
            .ends_with("song_vocals_shifted.wav"),
        "{done}"
    );
    assert_eq!(done["offset_frames"], 80, "{done}");
    assert!(done["level"]["peak_dbfs"].is_f64(), "{done}");
    assert!(allowed.join("song_vocals_shifted.wav").is_file());

    for (input, out_dir) in [(&foreign, &allowed), (&inside, &dir.join("outside"))] {
        let result = call(&session, "shift_audio", shift(input, out_dir, 10.0)).await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    let result = call(&session, "shift_audio", shift(&inside, &allowed, 20_000.0)).await;
    assert!(error_text(&result).contains("offset_ms"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn trim_silence_writes_the_trimmed_copy_into_an_allowed_directory() {
    let dir = workspace("trim-silence");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let trim = |input: &Path, out_dir: &Path| json!({ "input": input, "out_dir": out_dir });

    let done = ok(call(&session, "trim_silence", trim(&inside, &allowed)).await);
    assert!(
        done["path"]
            .as_str()
            .unwrap()
            .ends_with("song_vocals_trimmed.wav"),
        "{done}"
    );
    assert!(done["removed_start_s"].is_f64(), "{done}");
    assert!(done["removed_end_s"].is_f64(), "{done}");
    assert!(done["level"]["peak_dbfs"].is_f64(), "{done}");
    assert!(allowed.join("song_vocals_trimmed.wav").is_file());

    for (input, out_dir) in [(&foreign, &allowed), (&inside, &dir.join("outside"))] {
        let result = call(&session, "trim_silence", trim(input, out_dir)).await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    let params =
        json!({ "input": inside, "out_dir": allowed, "threshold_dbfs": 0.0, "overwrite": true });
    let result = call(&session, "trim_silence", params).await;
    assert!(error_text(&result).contains("nothing above the threshold"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn fade_edges_writes_the_faded_copy_into_an_allowed_directory() {
    let dir = workspace("fade-edges");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let fade = |input: &Path, out_dir: &Path| json!({ "input": input, "out_dir": out_dir });

    let done = ok(call(&session, "fade_edges", fade(&inside, &allowed)).await);
    assert!(
        done["path"]
            .as_str()
            .unwrap()
            .ends_with("song_vocals_faded.wav"),
        "{done}"
    );
    assert!(done["level"]["peak_dbfs"].is_f64(), "{done}");
    assert!(allowed.join("song_vocals_faded.wav").is_file());

    for (input, out_dir) in [(&foreign, &allowed), (&inside, &dir.join("outside"))] {
        let result = call(&session, "fade_edges", fade(input, out_dir)).await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    let mut too_long = fade(&inside, &allowed);
    too_long["fade_in_ms"] = json!(60_001);
    let result = call(&session, "fade_edges", too_long).await;
    assert!(error_text(&result).contains("fade_in_ms"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn normalize_file_writes_the_normalized_copy_into_an_allowed_directory() {
    let dir = workspace("normalize-file");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let normalize = |input: &Path, out_dir: &Path| json!({ "input": input, "out_dir": out_dir, "peak_dbfs": -1.0 });

    let done = ok(call(&session, "normalize_file", normalize(&inside, &allowed)).await);
    assert!(
        done["path"]
            .as_str()
            .unwrap()
            .ends_with("song_vocals_normalized.wav"),
        "{done}"
    );
    assert!(done["gain_db"].is_f64(), "{done}");
    assert!(allowed.join("song_vocals_normalized.wav").is_file());

    for (input, out_dir) in [(&foreign, &allowed), (&inside, &dir.join("outside"))] {
        let result = call(&session, "normalize_file", normalize(input, out_dir)).await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    let mut both = normalize(&inside, &allowed);
    both["lufs"] = json!(-23.0);
    let mut neither = normalize(&inside, &allowed);
    neither.as_object_mut().unwrap().remove("peak_dbfs");
    for params in [both, neither] {
        let result = call(&session, "normalize_file", params).await;
        assert!(error_text(&result).contains("exactly one"), "{result:?}");
    }
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn convert_audio_writes_the_resampled_copy_into_an_allowed_directory() {
    let dir = workspace("convert-audio");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let convert = |input: &Path, out_dir: &Path| json!({ "input": input, "out_dir": out_dir, "sample_rate": 16_000 });

    let done = ok(call(&session, "convert_audio", convert(&inside, &allowed)).await);
    assert!(
        done["path"]
            .as_str()
            .unwrap()
            .ends_with("song_vocals_16000.wav"),
        "{done}"
    );
    assert_eq!(done["sample_rate"], 16_000, "{done}");
    assert!(allowed.join("song_vocals_16000.wav").is_file());

    for (input, out_dir) in [(&foreign, &allowed), (&inside, &dir.join("outside"))] {
        let result = call(&session, "convert_audio", convert(input, out_dir)).await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    let mut too_high = convert(&inside, &allowed);
    too_high["sample_rate"] = json!(192_001);
    let result = call(&session, "convert_audio", too_high).await;
    assert!(error_text(&result).contains("sample_rate"), "{result:?}");
    session.cancel().await.unwrap();
}
#[tokio::test]
async fn invert_polarity_writes_the_copy_into_an_allowed_directory() {
    let dir = workspace("invert-polarity");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let invert = |input: &Path, out_dir: &Path| json!({ "input": input, "out_dir": out_dir });

    let done = ok(call(&session, "invert_polarity", invert(&inside, &allowed)).await);
    assert!(
        done["path"]
            .as_str()
            .unwrap()
            .ends_with("song_vocals_inverted.wav"),
        "{done}"
    );
    assert!(done["level"]["peak_dbfs"].is_f64(), "{done}");
    assert!(allowed.join("song_vocals_inverted.wav").is_file());

    for (input, out_dir) in [(&foreign, &allowed), (&inside, &dir.join("outside"))] {
        let result = call(&session, "invert_polarity", invert(input, out_dir)).await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    let mut bad_channel = invert(&inside, &allowed);
    bad_channel["channel"] = json!(7);
    let result = call(&session, "invert_polarity", bad_channel).await;
    assert!(error_text(&result).contains("channel 7"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn remap_channels_writes_the_copy_into_an_allowed_directory() {
    let dir = workspace("remap-channels");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let remap = |input: &Path, out_dir: &Path, mode: &str| json!({ "input": input, "out_dir": out_dir, "mode": mode });

    let done = ok(call(
        &session,
        "remap_channels",
        remap(&inside, &allowed, "mono_sum"),
    )
    .await);
    assert!(
        done["path"]
            .as_str()
            .unwrap()
            .ends_with("song_vocals_mono_sum.wav"),
        "{done}"
    );
    assert!(done["level"]["peak_dbfs"].is_f64(), "{done}");
    assert!(allowed.join("song_vocals_mono_sum.wav").is_file());

    for (input, out_dir) in [(&foreign, &allowed), (&inside, &dir.join("outside"))] {
        let result = call(&session, "remap_channels", remap(input, out_dir, "swap")).await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    let mono = allowed.join("song_vocals_mono_sum.wav");
    let result = call(&session, "remap_channels", remap(&mono, &allowed, "swap")).await;
    assert!(error_text(&result).contains("stereo"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn mid_side_writes_both_parts_into_an_allowed_directory() {
    let dir = workspace("mid-side");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;
    let split = |input: &Path, output_dir: &Path| json!({ "input": input, "output_dir": output_dir, "format": "wav32f" });

    let done = ok(call(&session, "mid_side", split(&inside, &allowed)).await);
    let files: Vec<PathBuf> = serde_json::from_value(done["files"].clone()).unwrap();
    assert_eq!(files.len(), 2, "{done}");
    assert!(
        files[0].ends_with("song_vocals_mid.wav") && files[0].is_file(),
        "{done}"
    );
    assert!(
        files[1].ends_with("song_vocals_side.wav") && files[1].is_file(),
        "{done}"
    );
    assert_eq!(done["levels"][1]["stem"], "side", "{done}");
    // The test song has two identical channels.
    assert!(
        done["notes"][0].as_str().unwrap().contains("identical"),
        "{done}"
    );

    for (input, output_dir) in [(&foreign, &allowed), (&inside, &dir.join("outside"))] {
        let result = call(&session, "mid_side", split(input, output_dir)).await;
        assert!(error_text(&result).contains("allowed directories"));
    }
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn activity_regions_lists_audible_ranges_of_files_in_allowed_directories() {
    let dir = workspace("regions");
    let inside = song(&dir.join("allowed"));
    let foreign = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    // The test song is one second of loud signal.
    let found = ok(call(&session, "activity_regions", json!({ "input": inside })).await);
    assert_eq!(found["regions"], json!([{ "start_s": 0.0, "end_s": 1.0 }]));

    let args = json!({ "input": inside, "threshold_dbfs": 0.0 });
    let found = ok(call(&session, "activity_regions", args).await);
    assert_eq!(found["regions"], json!([]));

    let args = json!({ "input": inside, "window_s": 0.0 });
    let result = call(&session, "activity_regions", args).await;
    assert!(error_text(&result).contains("window_s"));

    let result = call(&session, "activity_regions", json!({ "input": foreign })).await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn export_regions_writes_one_file_per_region_into_an_allowed_directory() {
    let dir = workspace("export-regions");
    let allowed = dir.join("allowed");
    let inside = song(&allowed);
    let (session, _) = start(&dir, copy_runner).await;
    let export = |out_dir: &Path| json!({ "input": inside, "out_dir": out_dir, "pad_s": 0.0 });

    // The test song is one second of loud signal.
    let done = ok(call(&session, "export_regions", export(&allowed)).await);
    assert_eq!(done["files"].as_array().map(Vec::len), Some(1), "{done}");
    let file = PathBuf::from(done["files"][0]["path"].as_str().unwrap());
    assert!(file.ends_with("song_vocals_region_001.wav") && file.is_file());
    assert_eq!(
        (
            done["files"][0]["start_s"].as_f64(),
            done["files"][0]["end_s"].as_f64()
        ),
        (Some(0.0), Some(1.0))
    );

    let result = call(&session, "export_regions", export(&allowed)).await;
    assert!(error_text(&result).contains("exists"), "{result:?}");

    let result = call(&session, "export_regions", export(&dir.join("outside"))).await;
    assert!(error_text(&result).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn paths_outside_the_allowed_directories_are_rejected() {
    let dir = workspace("paths");
    let (allowed, outside) = (dir.join("allowed"), dir.join("outside"));
    let inside = song(&allowed);
    let foreign = song(&outside);
    let (session, _) = start(&dir, copy_runner).await;

    let traversal = allowed.join("..").join("outside").join("song_vocals.wav");
    let missing = allowed.join("missing.wav");
    for (input, out_dir) in [
        (&foreign, &allowed),
        (&traversal, &allowed),
        (&inside, &outside),
        (&inside, &allowed.join("..").join("outside")),
        (&missing, &allowed),
    ] {
        let args = json!({ "input": input, "out_dir": out_dir });
        let result = call(&session, "separate_file", args).await;
        assert!(
            error_text(&result).contains("allowed directories"),
            "{input:?} -> {out_dir:?}"
        );
    }
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn wait_job_sends_progress_notifications_until_the_job_ends() {
    let dir = workspace("progress");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, client) = start(&dir, slow_runner).await;

    let job_id = submit(&session, &input, &allowed).await;
    let mut meta = RequestMetaObject::default();
    meta.set_progress_token(ProgressToken(NumberOrString::Number(7)));
    let mut params = CallToolRequestParams::new("wait_job");
    params.meta = Some(meta);
    let done = ok(call_with(&session, params, json!({ "job_id": job_id })).await);

    assert_eq!(done["state"], "done");
    let progress = client.progress.lock().unwrap().clone();
    assert!(progress.len() >= 2, "{progress:?}");
    assert!(progress.windows(2).all(|w| w[0] < w[1]), "{progress:?}");
    assert_eq!(progress.last(), Some(&1.0));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn job_status_of_an_unknown_job_is_an_error() {
    let dir = workspace("unknown");
    let (session, _) = start(&dir, copy_runner).await;
    let result = call(&session, "job_status", json!({ "job_id": 42 })).await;
    assert!(error_text(&result).contains("unknown job 42"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn list_output_formats_names_every_format() {
    let dir = workspace("formats");
    let (session, _) = start(&dir, copy_runner).await;
    let out = ok(call(&session, "list_output_formats", json!({})).await);
    assert_eq!(out["formats"], json!(["wav16", "wav24", "wav32f", "flac"]));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn recommend_preset_names_model_stems_and_reason() {
    let dir = workspace("recommend");
    let (session, _) = start(&dir, copy_runner).await;

    let r = ok(call(
        &session,
        "recommend_preset",
        json!({ "goal": "instrumental" }),
    )
    .await);
    assert_eq!(r["model"], "spleeter-2stems");
    assert_eq!(r["stems"], json!(["instrumental"]));
    assert_eq!(r["installed"], false);
    assert!(r["reason"].as_str().unwrap().ends_with('.'));

    let r = ok(call(
        &session,
        "recommend_preset",
        json!({ "goal": "drums_only" }),
    )
    .await);
    assert_eq!(r["model"], "umx-hq");
    assert_eq!(r["stems"], json!(["drums"]));
    assert!(r["reason"].as_str().unwrap().contains("local export"));
}

#[tokio::test]
async fn separate_file_with_preset_needs_no_other_settings() {
    let dir = workspace("preset");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, copy_runner).await;

    let args = json!({ "input": input, "out_dir": allowed, "preset": "acapella" });
    let job_id = ok(call(&session, "separate_file", args).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;

    let outputs: Vec<PathBuf> = serde_json::from_value(done["outputs"].clone()).unwrap();
    assert_eq!(outputs.len(), 1, "{outputs:?}");
    assert!(
        outputs[0].ends_with("song_vocals_vocals.wav"),
        "{outputs:?}"
    );
}

#[tokio::test]
async fn estimate_job_reports_length_time_and_memory_before_the_start() {
    let dir = workspace("estimate");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, copy_runner).await;

    let args = json!({ "input": input, "preset": "instrumental" });
    let estimate = ok(call(&session, "estimate_job", args).await);

    assert_eq!(estimate["model"], "spleeter-2stems");
    assert_eq!(estimate["audio_seconds"], 1.0);
    // Spleeter has no measured real-time factor yet.
    assert_eq!(estimate["compute_seconds"], "unknown");
    assert!(estimate["buffer_memory_mb"].as_u64().unwrap() >= 1);
    assert!(estimate["note"].as_str().unwrap().contains("estimate"));
    // One second of 8 kHz stereo, 16 bit like the source.
    assert_eq!(estimate["output_files"], 1);
    assert_eq!(estimate["output_bytes"], 32_000);

    let args = json!({ "input": input, "stems": ["vocals", "instrumental"], "format": "wav24" });
    let estimate = ok(call(&session, "estimate_job", args).await);
    assert_eq!(estimate["output_files"], 2);
    assert_eq!(estimate["output_bytes"], 96_000);

    let outside = song(&dir.join("outside"));
    let rejected = call(&session, "estimate_job", json!({ "input": outside })).await;
    assert!(error_text(&rejected).contains("VSPLIT_ALLOWED_DIRS"));
}

#[tokio::test]
async fn estimate_job_reports_the_free_bytes_of_the_output_drive() {
    let dir = workspace("estimate-space");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, copy_runner).await;

    let without = ok(call(&session, "estimate_job", json!({ "input": input })).await);
    let args = json!({ "input": input, "out_dir": allowed });
    let with = ok(call(&session, "estimate_job", args).await);

    assert!(without.get("free_bytes").is_none());
    assert!(with["free_bytes"].as_u64().unwrap() > 32_000);
    // The second of audio fits on any drive the tests run on.
    assert!(with.get("warning").is_none());
}

/// Fails as separate_file does when the output does not fit on the drive.
fn full_disk_runner(
    _: &SeparateRequest,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    check_disk_space(Estimate::Known(2), Some(1))?;
    Ok(Outcome::default())
}

#[tokio::test]
async fn separate_file_reports_a_full_drive_with_its_code() {
    let dir = workspace("full-disk");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, full_disk_runner).await;

    let args = json!({ "input": input, "out_dir": allowed });
    let job_id = ok(call(&session, "separate_file", args).await)["job_id"].clone();
    let failed = wait_until(&session, &job_id, "failed").await;

    assert_eq!(failed["error"]["code"], "insufficient_disk_space");
    assert!(
        failed["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("another output folder")
    );
    session.cancel().await.unwrap();
}

/// Reports whether the request asked for reuse as the only note.
fn reuse_runner(
    req: &SeparateRequest,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    Ok(Outcome {
        notes: vec![format!("reuse={}", req.reuse)],
        ..Outcome::default()
    })
}

#[tokio::test]
async fn separate_file_passes_reuse_to_the_runner() {
    let dir = workspace("reuse");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, reuse_runner).await;

    for (reuse, expected) in [(true, "reuse=true"), (false, "reuse=false")] {
        let args = json!({ "input": input, "out_dir": allowed, "reuse": reuse });
        let job_id = ok(call(&session, "separate_file", args).await)["job_id"].clone();
        let done = wait_until(&session, &job_id, "done").await;
        assert_eq!(done["notes"], json!([expected]));
    }
    session.cancel().await.unwrap();
}

fn restricted_runner(
    _: &SeparateRequest,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    Ok(Outcome {
        commercial_use: Some(false),
        ..Outcome::default()
    })
}

#[tokio::test]
async fn job_status_tells_whether_the_stems_may_be_used_commercially() {
    let dir = workspace("commercial-use");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, restricted_runner).await;

    let args = json!({ "input": input, "out_dir": allowed });
    let job_id = ok(call(&session, "separate_file", args).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;

    assert_eq!(done["commercial_use"], false);
    session.cancel().await.unwrap();
}

/// Separates `input` into `out_dir` with a fake model, writing the sidecar.
fn record_run(input: &Path, out_dir: &Path) {
    let model = Registry::builtin().default_model().clone();
    let request = SeparateRequest {
        input: input.to_owned(),
        model: model.id.clone(),
        stems: model.stems.clone(),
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
        ensemble: Vec::new(),
        skip_silent: false,
        band_limits: Vec::new(),
        reuse: false,
        target_lufs: None,
    };
    let stems = model.stems.clone();
    let mut fake = |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
        Ok(stems.iter().map(|&s| (s, block.clone())).collect())
    };
    separate_file_recorded(
        &request,
        &[(model, 1.0)],
        &mut fake,
        &Default::default(),
        &mut |_| {},
    )
    .unwrap();
}

#[tokio::test]
async fn estimate_job_costs_nothing_when_reuse_finds_the_stems() {
    let dir = workspace("estimate-reuse");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    record_run(&input, &allowed);
    let (session, _) = start(&dir, copy_runner).await;
    let estimate = |extra: Value| {
        let mut args = json!({ "input": input, "out_dir": allowed });
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        call(&session, "estimate_job", args)
    };

    let reused = ok(estimate(json!({ "reuse": true })).await);
    let off = ok(estimate(json!({})).await);
    let other = ok(estimate(json!({ "reuse": true, "shifts": 1 })).await);
    let no_dir = call(
        &session,
        "estimate_job",
        json!({ "input": input, "reuse": true }),
    )
    .await;

    assert_eq!(reused["compute_seconds"], 0.0);
    assert!(reused["note"].as_str().unwrap().contains("reuse"));
    assert_eq!(off["compute_seconds"], "unknown");
    assert_eq!(other["compute_seconds"], "unknown");
    assert!(error_text(&no_dir).contains("out_dir"));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn estimate_job_prefers_the_benchmark_of_the_device() {
    let dir = workspace("estimate-measured");
    let input = song(&dir.join("allowed"));
    let model = Registry::builtin().default_model().clone();
    let stems = model.stems.clone();
    let mut fake = |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
        Ok(stems.iter().map(|&s| (s, block.clone())).collect())
    };
    let measured = benchmark_with(&model, Device::Cpu, 1.0, &mut fake).unwrap();
    measured.save(&ModelCache::new(dir.join("cache"))).unwrap();
    let (session, _) = start(&dir, copy_runner).await;

    let cpu = ok(call(&session, "estimate_job", json!({ "input": input })).await);
    let cuda = json!({ "input": input, "device": "cuda" });
    let cuda = ok(call(&session, "estimate_job", cuda).await);

    assert_eq!(cpu["compute_source"], "measured");
    assert_eq!(cpu["compute_seconds"], measured.realtime_factor);
    assert_eq!(cuda["compute_source"], "reference");
}

#[tokio::test]
async fn estimate_job_adds_up_the_models_of_an_ensemble() {
    let dir = workspace("estimate-ensemble");
    let input = song(&dir.join("allowed"));
    let model = Registry::builtin().default_model().clone();
    let stems = model.stems.clone();
    let mut fake = |block: &AudioBuffer, _: &CancellationToken, _: &mut dyn FnMut(f32)| {
        Ok(stems.iter().map(|&s| (s, block.clone())).collect())
    };
    let measured = benchmark_with(&model, Device::Cpu, 1.0, &mut fake).unwrap();
    measured.save(&ModelCache::new(dir.join("cache"))).unwrap();
    let (session, _) = start(&dir, copy_runner).await;
    let id = model.id.as_str();

    let both = json!({ "input": input, "models": [id, id] });
    let both = ok(call(&session, "estimate_job", both).await);
    let one = call(
        &session,
        "estimate_job",
        json!({ "input": input, "models": [id] }),
    )
    .await;
    let unknown = json!({ "input": input, "models": [id, "nope"] });
    let unknown = call(&session, "estimate_job", unknown).await;

    assert_eq!(both["compute_source"], "measured");
    assert_eq!(both["compute_seconds"], 2.0 * measured.realtime_factor);
    assert_eq!(both["models"], json!([id, id]));
    assert!(error_text(&one).contains("invalid_parameter"));
    assert!(error_text(&unknown).contains("unknown_model"));
}

#[tokio::test]
async fn benchmark_model_checks_its_arguments_before_any_download() {
    let dir = workspace("benchmark-args");
    let (session, _) = start(&dir, copy_runner).await;

    let too_long = call(&session, "benchmark_model", json!({ "seconds": 61 })).await;
    let unknown = call(&session, "benchmark_model", json!({ "model": "nope" })).await;

    assert!(error_text(&too_long).contains("invalid_parameter"));
    assert!(error_text(&unknown).contains("unknown_model"));
    assert!(!dir.join("cache").exists());
}

fn shifts_runner(
    req: &SeparateRequest,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    Ok(Outcome {
        notes: vec![format!("shifts {}", req.shifts)],
        ..Outcome::default()
    })
}

#[tokio::test]
async fn shifts_reach_the_runner_and_more_than_eight_are_rejected() {
    let dir = workspace("shifts");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, shifts_runner).await;
    let args = |shifts: u32| json!({ "input": input, "out_dir": allowed, "shifts": shifts });

    let job_id = ok(call(&session, "separate_file", args(2)).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;
    assert_eq!(done["notes"], json!(["shifts 2"]));

    for tool in ["separate_file", "estimate_job"] {
        let rejected = call(&session, tool, args(9)).await;
        assert!(
            error_text(&rejected).contains("invalid_parameter"),
            "{tool}"
        );
    }
    let batch = json!({ "paths": [input], "out_dir": allowed, "shifts": 9 });
    let rejected = call(&session, "batch_submit", batch).await;
    assert!(error_text(&rejected).contains("invalid_parameter"));
    session.cancel().await.unwrap();
}

fn overlap_runner(
    req: &SeparateRequest,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    Ok(Outcome {
        notes: vec![format!("overlap {:?}", req.overlap)],
        ..Outcome::default()
    })
}

#[tokio::test]
async fn overlap_reaches_the_runner_and_values_above_nine_tenths_are_rejected() {
    let dir = workspace("overlap");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, overlap_runner).await;
    let args = |overlap: f32| json!({ "input": input, "out_dir": allowed, "overlap": overlap });

    for tool in ["separate_file", "separate_preview"] {
        let job_id = ok(call(&session, tool, args(0.5)).await)["job_id"].clone();
        let done = wait_until(&session, &job_id, "done").await;
        assert_eq!(done["notes"], json!(["overlap Some(0.5)"]), "{tool}");
    }
    for tool in ["separate_file", "separate_preview", "estimate_job"] {
        let rejected = call(&session, tool, args(0.95)).await;
        assert!(
            error_text(&rejected).contains("invalid_parameter"),
            "{tool}"
        );
    }
    let batch = json!({ "paths": [input], "out_dir": allowed, "overlap": -0.1 });
    let rejected = call(&session, "batch_submit", batch).await;
    assert!(error_text(&rejected).contains("invalid_parameter"));
    session.cancel().await.unwrap();
}

fn wiener_runner(
    req: &SeparateRequest,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    Ok(Outcome {
        notes: vec![format!("{} wiener {}", req.model, req.wiener_iterations)],
        ..Outcome::default()
    })
}

#[tokio::test]
async fn wiener_iterations_reach_spectral_models_and_waveform_models_reject_them() {
    let dir = workspace("wiener");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, wiener_runner).await;
    let separate = |model: &str, n: u32| json!({ "input": input, "out_dir": allowed, "model": model, "wiener_iterations": n });
    let preview = |model: &str, n: u32| json!({ "input": input, "out_dir": allowed, "models": [model], "wiener_iterations": n });

    for (tool, args) in [
        ("separate_file", separate("umx-hq", 2)),
        ("separate_preview", preview("umx-hq", 2)),
    ] {
        let job_id = ok(call(&session, tool, args).await)["job_id"].clone();
        let done = wait_until(&session, &job_id, "done").await;
        assert_eq!(done["notes"], json!(["umx-hq wiener 2"]), "{tool}");
    }
    for (tool, args) in [
        ("separate_file", separate("htdemucs", 1)),
        ("separate_file", separate("umx-hq", 4)),
        ("separate_preview", preview("htdemucs", 1)),
    ] {
        let rejected = error_text(&call(&session, tool, args).await);
        assert!(rejected.contains("invalid_parameter"), "{tool}: {rejected}");
    }
    session.cancel().await.unwrap();
}

fn ensemble_runner(
    req: &SeparateRequest,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    let members: Vec<String> = req
        .ensemble
        .iter()
        .map(|m| format!("{}:{}", m.model, m.weight))
        .collect();
    let stems: Vec<&str> = req.stems.iter().map(|s| s.as_str()).collect();
    Ok(Outcome {
        notes: vec![members.join(","), stems.join(",")],
        ..Outcome::default()
    })
}

#[tokio::test]
async fn separate_ensemble_runs_a_job_with_every_model_and_its_weight() {
    let dir = workspace("ensemble");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, ensemble_runner).await;
    let models = json!(["spleeter-2stems", "spleeter-2stems"]);

    let args =
        json!({ "input": input, "out_dir": allowed, "models": models, "weights": [0.25, 0.75] });
    let job_id = ok(call(&session, "separate_ensemble", args).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;
    assert_eq!(
        done["notes"],
        json!([
            "spleeter-2stems:0.25,spleeter-2stems:0.75",
            "vocals,instrumental"
        ])
    );

    for (args, expected) in [
        (
            json!({ "input": input, "out_dir": allowed, "models": ["spleeter-2stems"] }),
            "invalid_parameter",
        ),
        (
            json!({ "input": input, "out_dir": allowed, "models": models, "stems": ["drums"] }),
            "common stems: vocals, instrumental",
        ),
        (
            json!({ "input": input, "out_dir": allowed, "models": models, "weights": [0.5, 0.6] }),
            "invalid_parameter",
        ),
        (
            json!({ "input": song(&dir.join("outside")), "out_dir": allowed, "models": models }),
            "VSPLIT_ALLOWED_DIRS",
        ),
    ] {
        let rejected = call(&session, "separate_ensemble", args).await;
        assert!(error_text(&rejected).contains(expected), "{expected}");
    }
    session.cancel().await.unwrap();
}

fn band_runner(
    req: &SeparateRequest,
    _: &CancellationToken,
    _: &mut dyn FnMut(f32),
) -> Result<Outcome> {
    Ok(Outcome {
        notes: vec![serde_json::to_string(&req.band_limits).unwrap()],
        ..Outcome::default()
    })
}

#[tokio::test]
async fn band_limits_reach_the_runner_and_invalid_ones_are_rejected() {
    let dir = workspace("band-limits");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, band_runner).await;
    let models = json!(["spleeter-2stems", "spleeter-2stems"]);
    let limits = json!([{ "stem": "vocals", "highpass_hz": 120.0 }]);

    for (tool, mut args) in [
        ("separate_file", json!({ "input": input })),
        (
            "separate_ensemble",
            json!({ "input": input, "models": models }),
        ),
    ] {
        args["out_dir"] = json!(allowed);
        args["band_limits"] = limits.clone();
        let job_id = ok(call(&session, tool, args.clone()).await)["job_id"].clone();
        let done = wait_until(&session, &job_id, "done").await;
        let notes: Value = serde_json::from_str(done["notes"][0].as_str().unwrap()).unwrap();
        assert_eq!(notes, limits, "{tool}");

        args["band_limits"] = json!([{ "stem": "vocals", "highpass_hz": 500, "lowpass_hz": 300 }]);
        let rejected = call(&session, tool, args).await;
        assert!(
            error_text(&rejected).contains("invalid_parameter"),
            "{tool}"
        );
    }
    let batch = json!({
        "paths": [input],
        "out_dir": allowed,
        "band_limits": [{ "stem": "drums", "lowpass_hz": 300 }],
    });
    let rejected = call(&session, "batch_submit", batch).await;
    assert!(error_text(&rejected).contains("invalid_parameter"));
    session.cancel().await.unwrap();
}

async fn wait_batch(session: &Session, batch_id: &Value) -> Value {
    for _ in 0..200 {
        let report = ok(call(session, "batch_status", json!({ "batch_id": batch_id })).await);
        let busy = report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["state"] == "pending" || e["state"] == "running");
        if !busy {
            return report;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("batch {batch_id} never finished");
}

#[tokio::test]
async fn batch_tools_split_a_folder_report_failures_cancel_and_retry() {
    let dir = workspace("batch");
    let songs = dir.join("allowed/songs");
    std::fs::create_dir_all(&songs).unwrap();
    song(&songs);
    std::fs::write(songs.join("broken.wav"), b"not audio").unwrap();
    let out = dir.join("allowed/out");
    std::fs::create_dir_all(&out).unwrap();
    let (session, _) = start(&dir, copy_runner).await;

    let started = ok(call(
        &session,
        "batch_submit",
        json!({ "paths": [songs], "out_dir": out }),
    )
    .await);
    let report = wait_batch(&session, &started["batch_id"]).await;

    assert_eq!(report["counts"], json!({ "done": 1, "failed": 1 }));
    assert!(out.join("song_vocals/vocals.wav").is_file());
    assert!(out.join("vsplit-batch.json").is_file());
    let args = json!({ "batch_id": started["batch_id"] });
    ok(call(&session, "batch_retry_failed", args.clone()).await);
    let report = wait_batch(&session, &started["batch_id"]).await;
    assert_eq!(report["counts"], json!({ "done": 1, "failed": 1 }));
    let cancelled = ok(call(&session, "batch_cancel", args).await);
    assert_eq!(cancelled["counts"], report["counts"]);
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn batch_submit_refuses_playlist_entries_outside_the_allowed_dirs() {
    let dir = workspace("batch-outside");
    let secret = song(&dir.join("outside"));
    let playlist = dir.join("allowed/list.m3u");
    std::fs::write(&playlist, format!("{}\n", secret.display())).unwrap();
    let (session, _) = start(&dir, copy_runner).await;

    let args = json!({ "paths": [playlist], "out_dir": dir.join("allowed") });
    let error = error_text(&call(&session, "batch_submit", args).await);

    assert!(error.contains("allowed directories"), "{error}");
    assert!(!dir.join("allowed/vsplit-batch.json").exists());

    let out = dir.join("allowed/out");
    std::fs::create_dir_all(&out).unwrap();
    let queue = json!({ "entries": [{ "input": secret, "state": "pending" }] });
    std::fs::write(out.join("vsplit-batch.json"), queue.to_string()).unwrap();
    let args = json!({ "paths": [], "out_dir": out });
    let error = error_text(&call(&session, "batch_submit", args).await);
    assert!(error.contains("allowed directories"), "{error}");
    session.cancel().await.unwrap();
}

const PIPELINE: &str = r#"
[[steps]]
kind = "separate"
model = "spleeter-2stems"

[[steps]]
kind = "dereverb"
input = "vocals"
"#;

#[tokio::test]
async fn pipeline_validate_lists_tracks_and_names_the_broken_step() {
    let dir = workspace("pipeline-validate");
    let (session, _) = start(&dir, copy_runner).await;

    let plan = ok(call(
        &session,
        "pipeline_validate",
        json!({ "pipeline": PIPELINE }),
    )
    .await);
    assert_eq!(plan["finals"], json!(["instrumental", "dry", "reverb"]));
    assert_eq!(plan["intermediates"], json!(["vocals"]));

    let broken = json!({ "steps": [{ "kind": "dereverb", "input": "vocals" }] });
    let error =
        error_text(&call(&session, "pipeline_validate", json!({ "pipeline": broken })).await);
    assert!(error.contains("step 1 (dereverb)"), "{error}");
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn pipeline_run_writes_the_final_tracks_and_the_sidecar() {
    let dir = workspace("pipeline-run");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let copy_step = |step: &Step, audio: &AudioBuffer, _: &CancellationToken| {
        Ok(vec![audio.clone(); step.outputs().len()])
    };
    let (session, _) = serve(server(&dir).with_steps(Arc::new(copy_step))).await;

    let args = json!({ "input": input, "out_dir": allowed, "pipeline": PIPELINE });
    let job_id = ok(call(&session, "pipeline_run", args).await)["job_id"].clone();
    let done = wait_until(&session, &job_id, "done").await;

    let outputs: Vec<PathBuf> = serde_json::from_value(done["outputs"].clone()).unwrap();
    assert_eq!(outputs.len(), 4);
    assert!(outputs.iter().all(|p| p.is_file()));
    assert!(allowed.join("song_vocals_dry.wav").is_file());
    assert!(allowed.join("song_vocals.vsplit-pipeline.json").is_file());
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn pipeline_run_fails_on_a_step_without_model_and_names_it() {
    let dir = workspace("pipeline-unavailable");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    let (session, _) = start(&dir, copy_runner).await;

    let pipeline = json!({ "steps": [{ "kind": "lead_backing" }] });
    let args = json!({ "input": input, "out_dir": allowed, "pipeline": pipeline });
    let job_id = ok(call(&session, "pipeline_run", args).await)["job_id"].clone();
    let failed = wait_until(&session, &job_id, "failed").await;

    assert_eq!(failed["error"]["code"], "pipeline_step");
    let message = failed["error"]["message"].as_str().unwrap();
    assert!(message.contains("step 1 (lead_backing)"), "{message}");
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn pipeline_run_refuses_paths_outside_the_allowed_dirs() {
    let dir = workspace("pipeline-outside");
    let secret = song(&dir.join("outside"));
    let (session, _) = start(&dir, copy_runner).await;

    let args = json!({ "input": secret, "out_dir": dir.join("allowed"), "pipeline": PIPELINE });
    let error = error_text(&call(&session, "pipeline_run", args).await);
    assert!(error.contains("allowed directories"), "{error}");
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn list_runs_finds_the_sidecar_and_refuses_folders_outside_the_allowed_dirs() {
    let dir = workspace("list-runs");
    let allowed = dir.join("allowed");
    let input = song(&allowed);
    record_run(&input, &allowed);
    std::fs::remove_file(allowed.join("song_vocals_vocals.wav")).unwrap();
    let (session, _) = start(&dir, copy_runner).await;

    let list = ok(call(&session, "list_runs", json!({ "dir": allowed })).await);
    let outside = call(&session, "list_runs", json!({ "dir": dir.join("outside") })).await;

    assert_eq!(list["skipped"], 0);
    let run = &list["runs"][0];
    assert_eq!(run["source"], "song_vocals");
    let stems = run["stems"].as_array().unwrap();
    assert!(
        stems
            .iter()
            .any(|s| s["stem"] == "vocals" && s["missing"] == true)
    );
    assert!(stems.iter().any(|s| s["missing"] == false));
    assert!(error_text(&outside).contains("allowed directories"));
    session.cancel().await.unwrap();
}

#[path = "../../core/tests/support/mkv.rs"]
mod mkv;

#[tokio::test]
async fn separate_file_reads_the_audio_track_of_a_video_container() {
    let dir = workspace("video");
    let allowed = dir.join("allowed");
    let input = allowed.join("clip.mkv");
    let samples: Vec<i16> = (0..1_600).map(|i| ((i * 7919) % 2000) as i16).collect();
    let track = mkv::Track::Pcm16 {
        rate: 8_000,
        channels: 2,
        samples: &samples,
    };
    mkv::write(&input, "matroska", track);
    let (session, _) = start(&dir, copy_runner).await;

    let job_id = submit(&session, &input, &allowed).await;
    let done = wait_until(&session, &job_id, "done").await;

    let outputs: Vec<PathBuf> = serde_json::from_value(done["outputs"].clone()).unwrap();
    let names: Vec<_> = outputs.iter().map(|p| p.file_name().unwrap()).collect();
    assert_eq!(names, ["clip_vocals.wav", "clip_instrumental.wav"]);
    assert!(outputs.iter().all(|p| p.is_file()));
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn separate_preview_starts_at_the_loudest_passage_on_request() {
    let dir = workspace("preview-loudest");
    let allowed = dir.join("allowed");
    let rate = 8_000;
    // 3 s of silence, then 2 s of noise.
    let channel: Vec<f32> = (0..5 * rate)
        .map(|i| {
            if i < 3 * rate {
                0.0
            } else {
                ((i * 7919) % 200) as f32 / 1000.0 - 0.1
            }
        })
        .collect();
    let audio = AudioBuffer::new(SampleRate::new(rate as u32).unwrap(), vec![channel; 2]).unwrap();
    let input = write_stem(
        &audio,
        &allowed.join("late.wav"),
        Stem::Vocals,
        OutputFormat::Wav16,
        &Tags::default(),
        &allowed,
        true,
    )
    .unwrap();
    let (session, _) = start(&dir, copy_runner).await;
    let args = |start: &str| {
        json!({
            "input": input, "out_dir": allowed, "duration_s": 1.0, "start": start,
            "models": ["spleeter-2stems"], "overwrite": true,
        })
    };

    let started = ok(call(&session, "separate_preview", args("loudest")).await);
    wait_until(&session, &started["job_id"], "done").await;
    let unknown = session
        .call_tool(
            CallToolRequestParams::new("separate_preview")
                .with_arguments(args("middle").as_object().unwrap().clone()),
        )
        .await;

    assert_eq!(started["start_s"], json!(4.0));
    assert!(
        unknown.as_ref().map_or(true, |r| r.is_error == Some(true)),
        "{unknown:?}"
    );
    session.cancel().await.unwrap();
}
