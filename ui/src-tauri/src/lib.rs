//! Tauri shell of vsplit: thin commands over `vsplit-core` (ADR-0007).

pub mod commands;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use commands::{
    BatchItem, EstimateArgs, Estimated, ExportArgs, Exported, FileInfo, InputCheck, Jobs, MixArgs,
    Mixed, ModelList, NullTestArgs, PipelineArgs, PreviewArgs, Progress, Regions, SeparateAllArgs,
    SeparateArgs, Separated, StemWaveform,
};
use tauri::Manager;
use tauri::ipc::Channel;
use vsplit_core::{
    AUDIO_EXTENSIONS, AlignReport, Analysis, BandEnergy, BandLimit, Benchmark, BleedReport,
    CancellationToken, ChannelMode, ClickReport, DcOutcome, Device, DoctorReport, ErrorReport,
    FadeOutcome, LoudnessTimeline, MidSideOutcome, ModelCache, ModelId, NetworkPolicy,
    NormalizeOutcome, NullReport, PipelineEntry, PipelinePlan, Recommendation, ReferenceComparison,
    Region, Registry, RemapOutcome, RunList, Runner, ShiftOutcome, Stem, StereoReport, TrimOutcome,
    builtin_pipelines, doctor, run_step, separate_file,
};

struct AppState {
    registry: Registry,
    cache: ModelCache,
    jobs: Jobs,
    /// Inputs of finished full runs (no previews), the only sources "Summe prüfen" may read.
    sources: Mutex<HashSet<PathBuf>>,
    /// Inputs added to the queue (each passes `inspect_file`), the only ones `analyze_source` reads.
    queued: Mutex<HashSet<PathBuf>>,
}

#[tauri::command]
fn list_models(state: tauri::State<'_, AppState>) -> ModelList {
    commands::model_list(&state.registry, &state.cache)
}

/// Probes the execution providers, so it runs off the main thread.
#[tauri::command(async)]
fn devices(state: tauri::State<'_, AppState>) -> Vec<Device> {
    commands::devices(&doctor(&state.registry, &state.cache, &[]).providers)
}

/// Probes providers and write access, so it runs off the main thread.
#[tauri::command(async)]
fn system_report(state: tauri::State<'_, AppState>, out_dir: Option<PathBuf>) -> DoctorReport {
    commands::system_report(&state.registry, &state.cache, out_dir.as_deref())
}

/// Reads the RAM size, so it runs off the main thread.
#[tauri::command(async)]
fn recommend_preset(
    state: tauri::State<'_, AppState>,
    goal: String,
) -> Result<Recommendation, ErrorReport> {
    commands::recommend_preset(&goal, &state.registry, &state.cache)
}

#[tauri::command(async)]
fn inspect_file(state: tauri::State<'_, AppState>, path: PathBuf) -> Result<FileInfo, ErrorReport> {
    let info = commands::inspect_file(&path)?;
    state.queued.lock().unwrap().insert(path);
    Ok(info)
}

/// Tempo and key of a queued input; decodes the whole file, so async.
#[tauri::command(async)]
fn analyze_source(
    state: tauri::State<'_, AppState>,
    path: PathBuf,
) -> Result<Analysis, ErrorReport> {
    let queued = state.queued.lock().unwrap().contains(&path);
    commands::analyze_source(&path, &|_| queued)
}

/// Model-free mid and side of a queued input into `out_dir`, playable like the stems.
#[tauri::command(async)]
fn source_mid_side(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    path: PathBuf,
    out_dir: PathBuf,
) -> Result<MidSideOutcome, ErrorReport> {
    let queued = state.queued.lock().unwrap().contains(&path);
    let split = commands::source_mid_side(&path, &out_dir, &|_| queued)?;
    allow_preview(&app, &split.files);
    Ok(split)
}

/// Clipped peaks and band limit of an input; reads the whole file, so async.
#[tauri::command(async)]
fn check_input(path: PathBuf) -> Result<InputCheck, ErrorReport> {
    commands::check_input(&path)
}

#[tauri::command]
fn check_band_limits(limits: Vec<BandLimit>, stems: Vec<Stem>) -> Result<(), ErrorReport> {
    commands::check_band_limits(&limits, &stems)
}

#[tauri::command]
fn check_naming(naming: String) -> Result<(), ErrorReport> {
    commands::check_naming(&naming)
}

#[tauri::command]
fn audio_extensions() -> Vec<&'static str> {
    AUDIO_EXTENSIONS.to_vec()
}

/// Reads only the file header; runs off the main thread anyway, as the UI calls it on every change.
#[tauri::command(async)]
fn estimate(
    state: tauri::State<'_, AppState>,
    args: EstimateArgs,
) -> Result<Estimated, ErrorReport> {
    commands::estimate(args, &state.registry, &state.cache)
}

/// Runs off the main thread; `on_progress` gets whole percents and phase changes only, to
/// keep the IPC quiet.
/// The written audio files become playable through the asset protocol, nothing else does.
#[tauri::command(async)]
fn separate(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    args: SeparateArgs,
    on_progress: Channel<Progress>,
) -> Result<Separated, ErrorReport> {
    let input = args.input.clone();
    let done = tracked(&app, &state, &input, &on_progress, |cancel, progress| {
        commands::separate(args, &state.registry, &state.cache, cancel, progress)
    })?;
    state.sources.lock().unwrap().insert(input);
    Ok(done)
}

/// Like `separate`, for the loudest 30 s into the preview sub-folder; cancelled the same way.
#[tauri::command(async)]
fn preview(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    args: PreviewArgs,
    on_progress: Channel<Progress>,
) -> Result<Separated, ErrorReport> {
    let input = args.input.clone();
    tracked(&app, &state, &input, &on_progress, |cancel, progress| {
        commands::preview(args, &state.registry, &state.cache, cancel, progress)
    })
}

/// The ready-made pipelines with what they lack, like the MCP tool `list_pipelines`.
#[tauri::command]
fn list_pipelines(state: tauri::State<'_, AppState>) -> Vec<PipelineEntry> {
    builtin_pipelines(&state.registry, &|m| state.cache.is_installed(m))
}

/// Checks a pipeline file chosen in the native dialog, like the MCP tool `pipeline_validate`.
#[tauri::command]
fn validate_pipeline(
    state: tauri::State<'_, AppState>,
    path: PathBuf,
) -> Result<PipelinePlan, ErrorReport> {
    commands::validate_pipeline(&path, &state.registry)
}

/// Like `separate`, for a pipeline; `on_progress` gets each step as it starts.
#[tauri::command(async)]
fn run_pipeline(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    args: PipelineArgs,
    on_progress: Channel<Progress>,
) -> Result<Separated, ErrorReport> {
    let input = args.input.clone();
    let (registry, cache) = (&state.registry, &state.cache);
    let done = tracked(&app, &state, &input, &on_progress, |cancel, _| {
        commands::run_pipeline(
            args,
            registry,
            &mut |step, audio, cancel| run_step(step, audio, registry, cache, cancel),
            cancel,
            &mut |p| {
                let _ = on_progress.send(p);
            },
        )
    })?;
    state.sources.lock().unwrap().insert(input);
    Ok(done)
}

/// Runs `job` cancellable by `input`, sends its progress and makes its outputs playable.
fn tracked(
    app: &tauri::AppHandle,
    state: &AppState,
    input: &Path,
    on_progress: &Channel<Progress>,
    job: impl FnOnce(&CancellationToken, &mut dyn FnMut(f32)) -> Result<Separated, ErrorReport>,
) -> Result<Separated, ErrorReport> {
    let cancel = state.jobs.start(input);
    let mut sent = None;
    let result = job(&cancel, &mut |p| {
        let progress = Progress {
            percent: (p * 100.0) as u8,
            phase: cancel.phase(),
            stage: None,
        };
        if sent != Some(progress) {
            sent = Some(progress);
            // A closed window just stops listening; the job still finishes.
            let _ = on_progress.send(progress);
        }
    });
    state.jobs.finish(input);
    let done = result?;
    allow_preview(app, &done.outputs);
    Ok(done)
}

/// Separates every given file through the core batch; `on_update` gets all entries a few
/// times a second. `cancel_separation` with the output folder cancels the whole batch.
#[tauri::command(async)]
fn separate_all(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    args: SeparateAllArgs,
    on_update: Channel<Vec<BatchItem>>,
) -> Result<Vec<BatchItem>, ErrorReport> {
    run_batch(app, state, args, on_update, commands::separate_all)
}

/// Runs the failed files of the batch in the output folder again, like MCP
/// `batch_retry_failed`; an empty list means nothing was restarted.
#[tauri::command(async)]
fn retry_failed(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    args: SeparateAllArgs,
    on_update: Channel<Vec<BatchItem>>,
) -> Result<Vec<BatchItem>, ErrorReport> {
    run_batch(app, state, args, on_update, commands::retry_failed)
}

type BatchRun = fn(
    SeparateAllArgs,
    Runner,
    &CancellationToken,
    &mut dyn FnMut(Vec<BatchItem>),
) -> Result<Vec<BatchItem>, ErrorReport>;

fn run_batch(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    args: SeparateAllArgs,
    on_update: Channel<Vec<BatchItem>>,
    run: BatchRun,
) -> Result<Vec<BatchItem>, ErrorReport> {
    let (registry, cache) = (state.registry.clone(), state.cache.clone());
    let runner: Runner = Arc::new(move |request, cancel, progress| {
        separate_file(request, &registry, &cache, cancel, progress)
    });
    let out_dir = args.out_dir.clone();
    let cancel = state.jobs.start(&out_dir);
    let result = run(args, runner, &cancel, &mut |items| {
        let _ = on_update.send(items);
    });
    state.jobs.finish(&out_dir);
    let items = result?;
    for item in &items {
        if let Some(result) = &item.result {
            allow_preview(&app, &result.outputs);
            state.sources.lock().unwrap().insert(item.input.clone());
        }
    }
    Ok(items)
}

/// Without the scope entry the preview fails visibly; the files are written anyway.
fn allow_preview(app: &tauri::AppHandle, outputs: &[PathBuf]) {
    for path in commands::playable(outputs) {
        let _ = app.asset_protocol_scope().allow_file(path);
    }
}

/// Runs off the main thread; `on_progress` gets whole percents, only if the server sent a size.
#[tauri::command(async)]
fn download_model(
    state: tauri::State<'_, AppState>,
    model: ModelId,
    accept_license: bool,
    on_progress: Channel<u8>,
) -> Result<(), ErrorReport> {
    let mut sent = None;
    commands::download_model(
        &model,
        accept_license,
        &state.registry,
        &state.cache,
        &mut |done, total| {
            let Some(total) = total.filter(|&t| t > 0) else {
                return;
            };
            let percent = (done.min(total) * 100 / total) as u8;
            if sent != Some(percent) {
                sent = Some(percent);
                let _ = on_progress.send(percent);
            }
        },
    )
}

/// Runs off the main thread; copies or unpacks the file the user picked in the dialog.
#[tauri::command(async)]
fn import_model(
    state: tauri::State<'_, AppState>,
    model: ModelId,
    path: PathBuf,
    accept_license: bool,
) -> Result<commands::ModelEntry, ErrorReport> {
    commands::import_model(&model, &path, accept_license, &state.registry, &state.cache)
}

/// Runs off the main thread; a few seconds of synthetic audio, never a download.
#[tauri::command(async)]
fn benchmark_model(
    state: tauri::State<'_, AppState>,
    model: ModelId,
    device: Device,
) -> Result<Benchmark, ErrorReport> {
    commands::benchmark(&model, device, &state.registry, &state.cache)
}

/// Only files `separate` or `separate_all` wrote, i.e. those in the asset scope (ADR-0022).
#[tauri::command(async)]
fn stem_waveform(app: tauri::AppHandle, path: PathBuf) -> Result<StemWaveform, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_waveform(&path, written)
}

/// Phase check of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022).
#[tauri::command(async)]
fn stem_phase(app: tauri::AppHandle, path: PathBuf) -> Result<StereoReport, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_phase(&path, written)
}

/// Offset of a written stem against the source of its run (asset scope, ADR-0022).
#[tauri::command(async)]
fn stem_offset(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    source: PathBuf,
    path: PathBuf,
) -> Result<AlignReport, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    let sources = state.sources.lock().unwrap().clone();
    commands::stem_offset(&source, &path, &|p| sources.contains(p), written)
}

/// A copy of a written stem shifted onto the source of its run (asset scope, ADR-0022).
#[tauri::command(async)]
fn stem_align(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    source: PathBuf,
    path: PathBuf,
) -> Result<Option<ShiftOutcome>, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    let sources = state.sources.lock().unwrap().clone();
    commands::stem_align(&source, &path, &|p| sources.contains(p), written)
}
/// Clicks in a stem `separate` or `separate_all` wrote (asset scope, ADR-0022).
#[tauri::command(async)]
fn stem_clicks(app: tauri::AppHandle, path: PathBuf) -> Result<ClickReport, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_clicks(&path, written)
}

/// Active sections of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022) as files.
#[tauri::command(async)]
fn stem_regions(app: tauri::AppHandle, path: PathBuf) -> Result<Regions, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_regions(&path, written)
}

/// Silent edges of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022) cut into a copy.
#[tauri::command(async)]
fn stem_trim(app: tauri::AppHandle, path: PathBuf) -> Result<TrimOutcome, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_trim(&path, written)
}

/// A copy of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022) with faded edges.
#[tauri::command(async)]
fn stem_fade(app: tauri::AppHandle, path: PathBuf) -> Result<FadeOutcome, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_fade(&path, written)
}

/// A copy of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022) with inverted
/// polarity.
#[tauri::command(async)]
fn stem_invert(app: tauri::AppHandle, path: PathBuf) -> Result<RemapOutcome, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_invert(&path, written)
}

/// A mono copy (mean of left and right) of a stem `separate` or `separate_all` wrote (asset
/// scope, ADR-0022).
#[tauri::command(async)]
fn stem_mono(app: tauri::AppHandle, path: PathBuf) -> Result<RemapOutcome, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_mono(&path, written)
}

/// A copy of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022) with its
/// channels swapped or one channel on both.
#[tauri::command(async)]
fn stem_channels(
    app: tauri::AppHandle,
    path: PathBuf,
    mode: ChannelMode,
) -> Result<RemapOutcome, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_channels(&path, mode, written)
}

/// Loudness over time of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022).
#[tauri::command(async)]
fn stem_loudness(app: tauri::AppHandle, path: PathBuf) -> Result<LoudnessTimeline, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_loudness(&path, written)
}

/// Energy per octave band of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022).
#[tauri::command(async)]
fn stem_bands(app: tauri::AppHandle, path: PathBuf) -> Result<BandEnergy, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_bands(&path, written)
}

/// Audible time ranges of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022).
#[tauri::command(async)]
fn stem_activity(app: tauri::AppHandle, path: PathBuf) -> Result<Vec<Region>, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_activity(&path, written)
}

/// A copy without DC offset of a stem `separate` or `separate_all` wrote (asset scope,
/// ADR-0022).
#[tauri::command(async)]
fn stem_dc(app: tauri::AppHandle, path: PathBuf) -> Result<DcOutcome, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_dc(&path, written)
}

/// A copy at a peak or loudness target of a stem `separate` or `separate_all` wrote (asset
/// scope, ADR-0022).
#[tauri::command(async)]
fn stem_normalize(
    app: tauri::AppHandle,
    path: PathBuf,
    peak_dbfs: Option<f64>,
    lufs: Option<f64>,
) -> Result<NormalizeOutcome, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_normalize(&path, peak_dbfs, lufs, written)
}

/// SDR and SI-SDR of a stem `separate` or `separate_all` wrote (asset scope, ADR-0022) against
/// a reference file the user picked.
#[tauri::command(async)]
fn stem_reference(
    app: tauri::AppHandle,
    path: PathBuf,
    reference: PathBuf,
) -> Result<ReferenceComparison, ErrorReport> {
    let written = app.asset_protocol_scope().is_allowed(&path);
    commands::stem_reference(&path, &reference, written)
}

/// Bleed between two stems `separate` or `separate_all` wrote (asset scope, ADR-0022).
#[tauri::command(async)]
fn stem_bleed(app: tauri::AppHandle, a: PathBuf, b: PathBuf) -> Result<BleedReport, ErrorReport> {
    let scope = app.asset_protocol_scope();
    commands::stem_bleed(&a, &b, &|p| scope.is_allowed(p))
}

/// Converts stems `separate` or `separate_all` wrote (asset scope, ADR-0022) off the main thread.
#[tauri::command(async)]
fn export_outputs(app: tauri::AppHandle, args: ExportArgs) -> Result<Exported, ErrorReport> {
    let scope = app.asset_protocol_scope();
    commands::export_outputs(args, &|p| scope.is_allowed(p))
}

/// Mixes stems `separate` or `separate_all` wrote (asset scope, ADR-0022) off the main thread.
#[tauri::command(async)]
fn mix_outputs(app: tauri::AppHandle, args: MixArgs) -> Result<Mixed, ErrorReport> {
    let scope = app.asset_protocol_scope();
    commands::mix_outputs(args, &|p| scope.is_allowed(p))
}

/// Measures stems `separate` or `separate_all` wrote against the source of that run.
#[tauri::command(async)]
fn null_test_outputs(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    args: NullTestArgs,
) -> Result<NullReport, ErrorReport> {
    let scope = app.asset_protocol_scope();
    let sources = state.sources.lock().unwrap().clone();
    commands::null_test_outputs(args, &|p| sources.contains(p), &|p| scope.is_allowed(p))
}

/// `false` if no separation of `input` is running; `input` is the output folder for a batch.
#[tauri::command]
fn cancel_separation(state: tauri::State<'_, AppState>, input: PathBuf) -> bool {
    state.jobs.cancel(&input)
}

/// Holds the running separation of `input` without losing its progress.
#[tauri::command]
fn pause_job(state: tauri::State<'_, AppState>, input: PathBuf) -> Result<(), ErrorReport> {
    state.jobs.pause(&input)
}

#[tauri::command]
fn resume_job(state: tauri::State<'_, AppState>, input: PathBuf) -> Result<(), ErrorReport> {
    state.jobs.resume(&input)
}

/// Earlier runs of a folder chosen in the native dialog, like the MCP tool `list_runs`.
#[tauri::command(async)]
fn list_runs(dir: PathBuf) -> Result<RunList, ErrorReport> {
    commands::list_runs(&dir)
}

/// Makes the existing audio files of one earlier run in `dir` playable (ADR-0022).
#[tauri::command(async)]
fn open_run(
    app: tauri::AppHandle,
    dir: PathBuf,
    sidecar: PathBuf,
) -> Result<Vec<PathBuf>, ErrorReport> {
    let files = commands::run_files(&dir, &sidecar)?;
    allow_preview(&app, &files);
    Ok(files)
}

#[tauri::command]
fn open_folder(path: PathBuf) -> Result<(), String> {
    commands::open_folder(&path).map_err(|e| e.to_string())
}

pub fn run() {
    let root = ModelCache::default_root().expect("no cache directory found; set VSPLIT_CACHE_DIR");
    let cache = ModelCache::new(root).with_policy(&NetworkPolicy::from_env());
    let state = AppState {
        registry: Registry::builtin().prefer_installed(&cache),
        cache,
        jobs: Jobs::default(),
        sources: Mutex::default(),
        queued: Mutex::default(),
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            list_models,
            devices,
            benchmark_model,
            recommend_preset,
            inspect_file,
            check_input,
            check_band_limits,
            check_naming,
            analyze_source,
            source_mid_side,
            audio_extensions,
            estimate,
            separate,
            preview,
            separate_all,
            retry_failed,
            list_pipelines,
            validate_pipeline,
            run_pipeline,
            download_model,
            import_model,
            cancel_separation,
            pause_job,
            resume_job,
            stem_waveform,
            stem_phase,
            stem_offset,
            stem_align,
            stem_clicks,
            stem_regions,
            stem_trim,
            stem_fade,
            stem_invert,
            stem_mono,
            stem_channels,
            stem_dc,
            stem_normalize,
            system_report,
            stem_loudness,
            stem_bands,
            stem_activity,
            stem_reference,
            stem_bleed,
            export_outputs,
            mix_outputs,
            null_test_outputs,
            list_runs,
            open_run,
            open_folder
        ])
        .run(tauri::generate_context!())
        .expect("error while running vsplit");
}
