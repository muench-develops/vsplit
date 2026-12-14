use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, Implementation, ProgressNotificationParam, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use vsplit_core::{
    ActivityOptions, AudioBuffer, BandLimit, Batch, CancellationToken, ChannelMode, ClickOptions,
    DEFAULT_BENCHMARK_SECONDS, DEFAULT_OVERLAP, DEFAULT_PREVIEW_SECONDS, Device, EntryState, Error,
    Hardware, Headroom, JobId, JobManager, JobState, MixInput, MixOutcome, ModelCache, ModelId,
    ModelInfo, NormalizeTarget, OutputFormat, Pipeline, PipelineRequest, Preset, PreviewRequest,
    Priority, Recommendation, Registry, SeparateRequest, Stem, Step, VERSION, activity_regions,
    align_offset, analyze_audio, audio_duration, band_energy, benchmark_model, bleed_report,
    builtin_pipelines, check_band_limits, check_ensemble, check_overlap, check_shifts,
    check_target_lufs, check_wiener_iterations, collect_inputs, common_stems, compare_to_reference,
    convert_audio, detect_clicks, doctor, ensemble_members, estimate_ensemble, estimate_outputs,
    export_regions, fade_edges, find_reusable, free_bytes, invert_polarity, list_output_formats,
    loudest_excerpt, loudness_timeline, measure_levels, measured_realtime_factor, mid_side,
    mix_stems, normalize_file, null_test, recommend, remap_channels, remove_dc, run_pipeline_with,
    run_step, separate_file, separate_preview_with, shift_audio, spectral_cutoff, stereo_report,
    trim_silence, waveform_peaks,
};

use crate::paths::AllowedDirs;

/// Runs one separation job; [`Server::new`] uses [`separate_file`] with the real models.
pub use vsplit_core::Runner;

/// Runs one pipeline step, see [`vsplit_core::StepRunner`]; [`Server::new`] uses
/// [`run_step`] with the real models.
pub type Steps = Arc<
    dyn Fn(&Step, &AudioBuffer, &CancellationToken) -> vsplit_core::Result<Vec<AudioBuffer>>
        + Send
        + Sync,
>;

/// How often `wait_job` looks at the job.
const POLL: Duration = Duration::from_millis(50);

#[derive(Deserialize, JsonSchema)]
pub struct ModelParam {
    /// Model id from `list_models`, e.g. "spleeter-2stems".
    model: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct DownloadModelParams {
    /// Model id from `list_models`, e.g. "spleeter-2stems".
    model: String,
    /// Accepts the license of a model with `requires_license_acceptance`; read its `license_note` first.
    #[serde(default)]
    accept_license: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct ImportModelParams {
    /// Model id from `list_models`, e.g. "umx-hq".
    model: String,
    /// Model file, e.g. exported with tools/export; must lie in VSPLIT_ALLOWED_DIRS.
    path: PathBuf,
    /// Accepts the license of a model with `requires_license_acceptance`; read its `license_note` first.
    #[serde(default)]
    accept_license: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct OptionalModelParam {
    /// Model id from `list_models`; omit it to get every model.
    model: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct SeparateParams {
    /// Audio file to split (WAV, FLAC, MP3, AAC/M4A, OGG); must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Existing directory for the stems; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// Goal that picks model and stems, see `recommend_preset`; explicit `model` and `stems` win.
    #[schemars(with = "Option<String>")]
    preset: Option<Preset>,
    /// Model id from `list_models`; omit it for the preset's model or the session default.
    model: Option<String>,
    /// Stems to write, e.g. ["vocals", "instrumental"] (instrumental works with every model that has vocals, see list_stems) or ["vocals", "residual"]; omit it for the preset's stems or every stem of the model.
    #[schemars(with = "Option<Vec<String>>")]
    stems: Option<Vec<Stem>>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the source.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace existing stem files.
    #[serde(default)]
    overwrite: bool,
    /// Upper bound for the audio buffers in MiB (default 2048).
    max_memory_mb: Option<u64>,
    /// "below_normal" (default) keeps the machine usable, "normal" finishes sooner.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    priority: Priority,
    /// Upper bound for the inference threads; omit it to let the runtime pick.
    threads: Option<usize>,
    /// Write the selected stems summed into one file, e.g. drums+bass+other (everything but the vocals).
    #[serde(default)]
    combine: bool,
    /// "cpu" (default), "directml" or "cuda"; a GPU that is not available falls back to the CPU and says so in notes.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    device: Device,
    /// "off" (default) writes stems as they are and reports clipped samples in notes and levels; "normalize" lowers all stems by one factor so the loudest peak stays at -0.1 dBFS.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    headroom: Headroom,
    /// Extra model runs per block on the input delayed by up to 0.5 s, averaged for slightly cleaner stems; 0 (default) to 8, each one adds the time of a full run.
    #[serde(default)]
    shifts: u32,
    /// Rounds of multichannel Wiener filtering on the stems of spectral models such as umx-hq or spleeter-2stems, 0 (default) to 3; refines the separation using the stereo image at some more compute. Waveform models (htdemucs) reject it.
    #[serde(default)]
    wiener_iterations: u32,
    /// Fraction of each model segment shared with the next, 0 to 0.9 (default 0.25); more smooths audible seams between segments at more compute (0.5 takes about 1.5x, 0.9 about 7.5x the time).
    overlap: Option<f32>,
    /// Leave out stems with an RMS below -60 dBFS, e.g. drums of a song without drums; false (default) writes them. Either way notes name them and levels report rms_dbfs.
    #[serde(default)]
    skip_silent: bool,
    /// Bring each stem on its own to this integrated loudness in LUFS, from -40 to 0 (e.g. -14); the gain stops where a peak would exceed -0.1 dBFS (notes say so), silent stems stay as they are, levels report gain_db. The stems then no longer add up to the original; excludes headroom "normalize". Default off.
    #[serde(default)]
    target_lufs: Option<f64>,
    /// High- and low-pass filters per model stem against crosstalk, e.g. [{"stem": "vocals", "highpass_hz": 120}, {"stem": "bass", "lowpass_hz": 300}]; what they remove goes to the residual stem.
    #[serde(default)]
    band_limits: Vec<BandLimitParam>,
    /// Return the stems of an earlier run in out_dir instead of computing them again, if its sidecar names the same source file, model files and settings and every stem file is unchanged; notes then say "reused existing stems". false (default) always computes.
    #[serde(default)]
    reuse: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct EnsembleParams {
    /// Audio file to split; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Existing directory for the stems; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// 2 to 8 model ids from `list_models`; each separates the file and their stems are averaged.
    models: Vec<String>,
    /// One weight per model, not negative, adding up to 1; omit it for equal weights.
    weights: Option<Vec<f32>>,
    /// Stems every model produces, plus "residual"; omit it for all common stems.
    #[schemars(with = "Option<Vec<String>>")]
    stems: Option<Vec<Stem>>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the source.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace existing stem files.
    #[serde(default)]
    overwrite: bool,
    /// Upper bound for the audio buffers in MiB (default 2048), for the whole ensemble.
    max_memory_mb: Option<u64>,
    /// "below_normal" (default) or "normal", as for separate_file.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    priority: Priority,
    /// Upper bound for the inference threads; omit it to let the runtime pick.
    threads: Option<usize>,
    /// Write the selected stems summed into one file.
    #[serde(default)]
    combine: bool,
    /// "cpu" (default), "directml" or "cuda", as for separate_file.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    device: Device,
    /// "off" (default) or "normalize", as for separate_file.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    headroom: Headroom,
    /// Extra runs per block and model on the shifted input, 0 (default) to 8, as for separate_file.
    #[serde(default)]
    shifts: u32,
    /// Fraction of each model segment shared with the next, 0 to 0.9 (default 0.25); more smooths audible seams between segments at more compute (0.5 takes about 1.5x, 0.9 about 7.5x the time).
    overlap: Option<f32>,
    /// Leave out stems with an RMS below -60 dBFS, e.g. drums of a song without drums; false (default) writes them. Either way notes name them and levels report rms_dbfs.
    #[serde(default)]
    skip_silent: bool,
    /// Bring each stem on its own to this integrated loudness in LUFS, from -40 to 0 (e.g. -14); the gain stops where a peak would exceed -0.1 dBFS (notes say so), silent stems stay as they are, levels report gain_db. The stems then no longer add up to the original; excludes headroom "normalize". Default off.
    #[serde(default)]
    target_lufs: Option<f64>,
    /// High- and low-pass filters per model stem against crosstalk, e.g. [{"stem": "vocals", "highpass_hz": 120}, {"stem": "bass", "lowpass_hz": 300}]; what they remove goes to the residual stem.
    #[serde(default)]
    band_limits: Vec<BandLimitParam>,
    /// Return the stems of an earlier run in out_dir instead of computing them again, if its sidecar names the same source file, model files and settings and every stem file is unchanged; notes then say "reused existing stems". false (default) always computes.
    #[serde(default)]
    reuse: bool,
}

/// Zero-phase second-order Butterworth filters for one stem, -6 dB at each frequency.
#[derive(Deserialize, JsonSchema)]
pub struct BandLimitParam {
    /// Model stem to filter, one of the requested stems but not "residual".
    #[schemars(with = "String")]
    stem: Stem,
    /// Cut below this frequency in Hz, e.g. 120 for vocals.
    highpass_hz: Option<f32>,
    /// Cut above this frequency in Hz, below half the sample rate, e.g. 300 for bass.
    lowpass_hz: Option<f32>,
}

fn band_limits(params: Vec<BandLimitParam>) -> Vec<BandLimit> {
    params
        .into_iter()
        .map(|p| BandLimit {
            stem: p.stem,
            highpass_hz: p.highpass_hz,
            lowpass_hz: p.lowpass_hz,
        })
        .collect()
}

#[derive(Deserialize, JsonSchema)]
pub struct PreviewParams {
    /// Audio file to preview; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Existing directory for the excerpt and one sub-directory per model; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// Start of the excerpt in seconds (default 0); ignored with `start`.
    #[serde(default)]
    start_s: f64,
    /// "loudest" starts the excerpt at the passage with the highest short-term loudness instead of start_s.
    start: Option<PreviewStart>,
    /// Length of the excerpt in seconds (default 15).
    duration_s: Option<f64>,
    /// Model ids from `list_models` to compare; omit it for the session default.
    models: Option<Vec<String>>,
    /// Replace existing excerpt and stem files.
    #[serde(default)]
    overwrite: bool,
    /// Fraction of each model segment shared with the next, 0 to 0.9 (default 0.25), as for separate_file; more smooths audible seams between segments at more compute (0.5 takes about 1.5x, 0.9 about 7.5x the time).
    overlap: Option<f32>,
    /// Rounds of multichannel Wiener filtering, 0 (default) to 3, as for separate_file; every model must be a spectral one.
    #[serde(default)]
    wiener_iterations: u32,
    /// "cpu" (default), "directml" or "cuda", as for separate_file; a GPU that is not available falls back to the CPU and says so in notes.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    device: Device,
    /// Bring each stem on its own to this integrated loudness in LUFS, from -40 to 0, as for separate_file. Default off.
    target_lufs: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PreviewStart {
    Loudest,
}

#[derive(Deserialize, JsonSchema)]
pub struct EstimateParams {
    /// Audio file as for `separate_file`; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Goal that picks the model, see `recommend_preset`; an explicit `model` wins.
    #[schemars(with = "Option<String>")]
    preset: Option<Preset>,
    /// Model id from `list_models`; omit it for the preset's model or the session default.
    model: Option<String>,
    /// 2 to 8 model ids as for `separate_ensemble`, instead of `model` and `preset`: compute_seconds and model_memory_mb are then the sum of the models, and stems default to their common stems.
    models: Option<Vec<String>>,
    /// Upper bound for the audio buffers in MiB (default 2048).
    max_memory_mb: Option<u64>,
    /// Extra model runs per block on the input delayed by up to 0.5 s, averaged for slightly cleaner stems; 0 (default) to 8, each one adds the time of a full run.
    #[serde(default)]
    shifts: u32,
    /// Fraction of each model segment shared with the next, 0 to 0.9 (default 0.25); more smooths audible seams between segments at more compute (0.5 takes about 1.5x, 0.9 about 7.5x the time).
    overlap: Option<f32>,
    /// "cpu" (default), "directml" or "cuda": picks the real-time factor benchmark_model measured on that device.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    device: Device,
    /// Stems, format and combine as for separate_file give output_files and output_bytes. With reuse: directory, those and headroom, skip_silent and band_limits as for separate_file; compute_seconds is 0 if separate_file would reuse earlier stems there. free_bytes of its drive, and a warning if output_bytes exceed them.
    out_dir: Option<PathBuf>,
    #[schemars(with = "Option<Vec<String>>")]
    stems: Option<Vec<Stem>>,
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    #[serde(default)]
    combine: bool,
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    headroom: Headroom,
    #[serde(default)]
    skip_silent: bool,
    #[serde(default)]
    band_limits: Vec<BandLimitParam>,
    /// Check whether separate_file with reuse would find matching stems in out_dir (required then).
    #[serde(default)]
    reuse: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct InputParam {
    /// Audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
pub struct ListRunsParams {
    /// Output folder; must lie in VSPLIT_ALLOWED_DIRS.
    dir: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
pub struct WaveformParams {
    /// Audio file (e.g. a stem); must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Number of equal time slices, 1 to 10000.
    buckets: usize,
}

#[derive(Deserialize, JsonSchema)]
pub struct LoudnessTimelineParams {
    /// Audio file (e.g. a stem); must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Seconds between two points, 0.1 to 10 (default 1).
    step_s: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
pub struct ClickParams {
    /// Audio file (e.g. a stem); must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// A sample step this many dB above the median step of its window is a click (6 to 60, default 20).
    threshold_db: Option<f64>,
    /// Window for the median step in milliseconds (1 to 100, default 10).
    window_ms: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
pub struct BleedParams {
    /// First audio file (e.g. the vocal stem); must lie in VSPLIT_ALLOWED_DIRS.
    a: PathBuf,
    /// Second audio file (e.g. the instrumental stem); must lie in VSPLIT_ALLOWED_DIRS.
    b: PathBuf,
    /// Window length in seconds for the per-window correlation (0.1 to 10, default 1).
    window_s: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
pub struct AlignParams {
    /// Reference audio file (e.g. the original mix); must lie in VSPLIT_ALLOWED_DIRS.
    reference: PathBuf,
    /// File to compare (e.g. a stem); must lie in VSPLIT_ALLOWED_DIRS.
    other: PathBuf,
    /// Largest offset to search in seconds (0.001 to 2, default 0.5).
    max_offset_s: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
pub struct NullTestParams {
    /// Original audio file; must lie in VSPLIT_ALLOWED_DIRS.
    original: PathBuf,
    /// 1 to 64 stem files that should add up to the original; each must lie in VSPLIT_ALLOWED_DIRS.
    stems: Vec<PathBuf>,
}

#[derive(Deserialize, JsonSchema)]
pub struct CompareToReferenceParams {
    /// Audio file to score, e.g. a separated stem; must lie in VSPLIT_ALLOWED_DIRS.
    estimate: PathBuf,
    /// Clean recording of the same source; must lie in VSPLIT_ALLOWED_DIRS.
    reference: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
pub struct MixParams {
    /// Files to mix with their gain, e.g. [{"path": ".../song_vocals.wav", "gain_db": -15}, {"path": ".../song_instrumental.wav", "gain_db": 0}]; each must lie in VSPLIT_ALLOWED_DIRS.
    inputs: Vec<MixInputParam>,
    /// Existing directory for the mix; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// File name of the mix without extension, e.g. "song_karaoke".
    name: String,
    /// One of `list_output_formats`; omit it to keep the bit depth of the first input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct MixInputParam {
    /// Audio file; must lie in VSPLIT_ALLOWED_DIRS.
    path: PathBuf,
    /// Gain in dB from -60 to 12; 0 keeps the file as it is.
    gain_db: f64,
}

#[derive(Deserialize, JsonSchema)]
pub struct RemoveDcParams {
    /// Audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Existing directory for the copy; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// File name of the copy without extension, e.g. "song_dc".
    name: String,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct FadeEdgesParams {
    /// Audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Milliseconds of the linear fade in at the start, 0..=60000; default 10.
    fade_in_ms: Option<f64>,
    /// Milliseconds of the linear fade out at the end, 0..=60000; default 10.
    fade_out_ms: Option<f64>,
    /// Existing directory for the copy; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// File name of the copy without extension; default "<input name>_faded".
    name: Option<String>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct NormalizeFileParams {
    /// Audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Target for the highest sample in dBFS, -60..=0; give exactly one of peak_dbfs and lufs.
    peak_dbfs: Option<f64>,
    /// Target for the integrated loudness in LUFS, -70..=0; give exactly one of peak_dbfs and lufs.
    lufs: Option<f64>,
    /// Existing directory for the copy; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// File name of the copy without extension; default "<input name>_normalized".
    name: Option<String>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct ConvertAudioParams {
    /// Audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Sample rate of the copy in Hz, 8000..=192000; omit it to keep the rate of the input.
    sample_rate: Option<u32>,
    /// Existing directory for the copy; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// File name of the copy without extension; default "<input name>_<sample_rate>" ("<input name>_converted" without sample_rate).
    name: Option<String>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct InvertPolarityParams {
    /// Audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Index of the only channel to invert (0 = left, 1 = right); omit it to invert all.
    channel: Option<usize>,
    /// Existing directory for the copy; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// File name of the copy without extension; default "<input name>_inverted".
    name: Option<String>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct RemapChannelsParams {
    /// Stereo audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// "left_to_both", "right_to_both", "swap" or "mono_sum" (mean of both, written as mono).
    #[schemars(with = "String")]
    mode: ChannelMode,
    /// Existing directory for the copy; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// File name of the copy without extension; default "<input name>_<mode>".
    name: Option<String>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct TrimSilenceParams {
    /// Audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Samples at or below this level count as silence, -120..=0; default -60 (as leading_silence_s in measure_levels).
    threshold_dbfs: Option<f64>,
    /// Milliseconds of the silent edge to keep before the first and after the last loud sample, 0..=1000; default 10.
    pad_ms: Option<f64>,
    /// Existing directory for the copy; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// File name of the copy without extension; default "<input name>_trimmed".
    name: Option<String>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct ShiftAudioParams {
    /// Audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Offset in milliseconds, -10000..=10000; positive delays the audio (e.g. align_offset.offset_s * -1000 to undo a measured delay).
    offset_ms: f64,
    /// Existing directory for the copy; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// File name of the copy without extension; default "<input name>_shifted".
    name: Option<String>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct MidSideParams {
    /// Stereo audio file; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Existing directory for <name>_mid and <name>_side; must lie in VSPLIT_ALLOWED_DIRS.
    output_dir: PathBuf,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace existing files.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct RegionsParams {
    /// Audio file (typically a vocal stem); must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Length of one RMS window in seconds (default 0.05, at most 10).
    window_s: Option<f64>,
    /// A window is active if its RMS reaches this level in dBFS (default -40).
    threshold_dbfs: Option<f64>,
    /// Drop regions shorter than this many seconds after merging (default 0.25).
    min_region_s: Option<f64>,
    /// Merge regions separated by a pause shorter than this many seconds (default 0.5).
    min_gap_s: Option<f64>,
}

impl RegionsParams {
    fn options(&self) -> ActivityOptions {
        let defaults = ActivityOptions::default();
        ActivityOptions {
            window_s: self.window_s.unwrap_or(defaults.window_s),
            threshold_dbfs: self.threshold_dbfs.unwrap_or(defaults.threshold_dbfs),
            min_region_s: self.min_region_s.unwrap_or(defaults.min_region_s),
            min_gap_s: self.min_gap_s.unwrap_or(defaults.min_gap_s),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ExportRegionsParams {
    #[serde(flatten)]
    regions: RegionsParams,
    /// Existing directory for <name>_region_<nnn>; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// Seconds added before and after each region, 0 to 2 (default 0.05).
    pad_s: Option<f64>,
    /// One of `list_output_formats`; omit it to keep the bit depth of the input.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace existing files.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct BenchmarkParams {
    /// Model id from `list_models`; omit it for the session default.
    model: Option<String>,
    /// "cpu" (default), "directml" or "cuda"; a GPU that is not available falls back to the CPU and the result says so.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    device: Device,
    /// Length of the synthetic test signal in seconds (default 10, at most 60).
    seconds: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
pub struct GoalParam {
    /// "instrumental" (karaoke), "acapella" (vocals only), "drums_only" or "four_stems"
    /// (vocals, drums, bass, other).
    #[schemars(with = "String")]
    goal: Preset,
}

#[derive(Deserialize, JsonSchema)]
pub struct BatchParams {
    /// Audio files, folders (their audio files), patterns such as "songs/*.mp3" or M3U/M3U8
    /// playlists; every file must lie in VSPLIT_ALLOWED_DIRS.
    paths: Vec<PathBuf>,
    /// Existing directory for the stems and the queue file vsplit-batch.json; must lie in
    /// VSPLIT_ALLOWED_DIRS. Submitting to it again resumes the unfinished entries.
    out_dir: PathBuf,
    /// Goal that picks model and stems, see `recommend_preset`; explicit `model` and `stems` win.
    #[schemars(with = "Option<String>")]
    preset: Option<Preset>,
    /// Model id from `list_models`; omit it for the preset's model or the session default.
    model: Option<String>,
    /// Stems to write; omit it for the preset's stems or every stem of the model.
    #[schemars(with = "Option<Vec<String>>")]
    stems: Option<Vec<Stem>>,
    /// One of `list_output_formats`; omit it to keep the bit depth of each source.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// File names below out_dir with {title} (input file name), {stem} and {ext}; default
    /// "{title}/{stem}.{ext}". Existing files are never overwritten.
    naming: Option<String>,
    /// Write the selected stems of each file summed into one file, e.g. drums+bass+other.
    #[serde(default)]
    combine: bool,
    /// "cpu" (default), "directml" or "cuda"; a GPU that is not available falls back to the CPU and says so in notes.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    device: Device,
    /// "off" (default) writes stems as they are and reports clipped samples in notes and levels; "normalize" lowers all stems by one factor so the loudest peak stays at -0.1 dBFS.
    #[schemars(with = "Option<String>")]
    #[serde(default)]
    headroom: Headroom,
    /// Extra model runs per block on the input delayed by up to 0.5 s, averaged for slightly cleaner stems; 0 (default) to 8, each one adds the time of a full run.
    #[serde(default)]
    shifts: u32,
    /// Fraction of each model segment shared with the next, 0 to 0.9 (default 0.25); more smooths audible seams between segments at more compute (0.5 takes about 1.5x, 0.9 about 7.5x the time).
    overlap: Option<f32>,
    /// Leave out stems with an RMS below -60 dBFS, e.g. drums of a song without drums; false (default) writes them. Either way notes name them and levels report rms_dbfs.
    #[serde(default)]
    skip_silent: bool,
    /// Bring each stem on its own to this integrated loudness in LUFS, from -40 to 0 (e.g. -14); the gain stops where a peak would exceed -0.1 dBFS (notes say so), silent stems stay as they are, levels report gain_db. The stems then no longer add up to the original; excludes headroom "normalize". Default off.
    #[serde(default)]
    target_lufs: Option<f64>,
    /// High- and low-pass filters per model stem against crosstalk, e.g. [{"stem": "vocals", "highpass_hz": 120}, {"stem": "bass", "lowpass_hz": 300}]; what they remove goes to the residual stem.
    #[serde(default)]
    band_limits: Vec<BandLimitParam>,
    /// Return the stems of an earlier run in out_dir instead of computing them again, if its sidecar names the same source file, model files and settings and every stem file is unchanged; notes then say "reused existing stems". false (default) always computes.
    #[serde(default)]
    reuse: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct PipelineParam {
    /// Pipeline as JSON object or TOML text: `steps` (each with `kind` "separate",
    /// "lead_backing" or "dereverb", `input` track, default "mix"; separate also takes `model`
    /// and optional `stems`) and `keep_intermediates` (default false).
    pipeline: Value,
}

#[derive(Deserialize, JsonSchema)]
pub struct PipelineRunParams {
    /// Audio file to process; must lie in VSPLIT_ALLOWED_DIRS.
    input: PathBuf,
    /// Existing directory for the tracks and the sidecar; must lie in VSPLIT_ALLOWED_DIRS.
    out_dir: PathBuf,
    /// Pipeline as for `pipeline_validate`.
    pipeline: Value,
    /// One of `list_output_formats`; omit it to keep the bit depth of the source.
    #[schemars(with = "Option<String>")]
    format: Option<OutputFormat>,
    /// Replace existing files.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct BatchParam {
    /// Batch id from `batch_submit`.
    batch_id: u64,
}

#[derive(Deserialize, JsonSchema)]
pub struct JobParam {
    /// Job id from `separate_file`.
    job_id: u64,
}

/// MCP server exposing the `vsplit-core` functions as tools.
#[derive(Clone)]
pub struct Server {
    registry: Arc<Mutex<Registry>>,
    cache: ModelCache,
    allowed: AllowedDirs,
    hardware: Hardware,
    jobs: Arc<JobManager>,
    batches: Arc<Mutex<Vec<Arc<Batch>>>>,
    runner: Runner,
    steps: Steps,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl Server {
    /// Server whose `separate_file` reads and writes only inside `allowed`.
    pub fn new(cache: ModelCache, allowed: AllowedDirs) -> Self {
        let registry = Arc::new(Mutex::new(Registry::builtin().prefer_installed(&cache)));
        let runner: Runner = {
            let (registry, cache) = (registry.clone(), cache.clone());
            Arc::new(move |request, cancel, progress| {
                // A snapshot, so a long job does not block the other tools.
                let registry = lock(&registry).clone();
                separate_file(request, &registry, &cache, cancel, progress)
            })
        };
        let steps: Steps = {
            let (registry, cache) = (registry.clone(), cache.clone());
            Arc::new(move |step, audio, cancel| {
                let registry = lock(&registry).clone();
                run_step(step, audio, &registry, &cache, cancel)
            })
        };
        Self {
            registry,
            cache,
            allowed,
            hardware: Hardware::detect(),
            // Separation already uses every core, so jobs run one after another.
            jobs: Arc::new(JobManager::new(1)),
            batches: Arc::default(),
            runner,
            steps,
            tool_router: Self::tool_router(),
        }
    }

    /// Runs jobs with `runner` instead of the real models.
    pub fn with_runner(mut self, runner: Runner) -> Self {
        self.runner = runner;
        self
    }

    /// Runs pipeline steps with `steps` instead of the real models.
    pub fn with_steps(mut self, steps: Steps) -> Self {
        self.steps = steps;
        self
    }

    #[tool(
        description = "List all known separation models with stems, license, commercial_use, whether they are installed locally, and the default model."
    )]
    fn list_models(&self) -> CallToolResult {
        let registry = self.registry();
        let models: Vec<Value> = registry
            .models()
            .iter()
            .map(|model| {
                let mut entry = with_aliases(json!(model), model);
                entry["installed"] = json!(self.cache.is_installed(model));
                entry
            })
            .collect();
        CallToolResult::structured(
            json!({ "default": registry.default_model().id, "models": models }),
        )
    }

    #[tool(
        description = "List the stems each model can produce (one model, or all if omitted). stem_aliases names extra stems a model writes as another, e.g. instrumental as the residual (mix minus vocals) for models without an instrumental stem."
    )]
    fn list_stems(&self, Parameters(p): Parameters<OptionalModelParam>) -> CallToolResult {
        let models = match p.model {
            Some(id) => self.find(&id).map(|model| vec![model]),
            None => Ok(self.registry().models().to_vec()),
        };
        reply(models.map(|models| {
            let models: Vec<Value> = models
                .iter()
                .map(|m| with_aliases(json!({ "id": m.id, "stems": m.stems }), m))
                .collect();
            json!({ "models": models })
        }))
    }

    #[tool(
        description = "Download a model over HTTPS into the local cache and verify its SHA-256; does nothing if it is already installed. Fails in offline mode (VSPLIT_OFFLINE). Models with requires_license_acceptance need accept_license=true (license_not_accepted otherwise)."
    )]
    async fn download_model(
        &self,
        Parameters(p): Parameters<DownloadModelParams>,
    ) -> CallToolResult {
        let result = match self
            .find(&p.model)
            .and_then(|m| m.check_license(p.accept_license).map(|()| m))
        {
            Ok(model) => {
                let cache = self.cache.clone();
                tokio::task::spawn_blocking(move || cache.install(&model, |_, _| {}))
                    .await
                    .expect("download task panicked")
            }
            Err(e) => Err(e),
        };
        reply(result.map(|path| json!({ "model": p.model, "installed": true, "path": path })))
    }

    #[tool(
        description = "Install a model from a local file instead of downloading it, e.g. umx-hq after exporting it with tools/export (download_model answers import_required for such models). The file must match the SHA-256 of the manifest and lie in VSPLIT_ALLOWED_DIRS; it is copied, archives are unpacked. Works offline. Models with requires_license_acceptance (e.g. htdemucs, research-only weights) need accept_license=true."
    )]
    async fn import_model(&self, Parameters(p): Parameters<ImportModelParams>) -> CallToolResult {
        let result = match self
            .find(&p.model)
            .and_then(|m| m.check_license(p.accept_license).map(|()| m))
            .and_then(|m| Ok((m, self.allowed.check(&p.path)?)))
        {
            Ok((model, path)) => {
                let cache = self.cache.clone();
                tokio::task::spawn_blocking(move || cache.import(&model, &path))
                    .await
                    .expect("import task panicked")
            }
            Err(e) => Err(e),
        };
        reply(result.map(|path| json!({ "model": p.model, "installed": true, "path": path })))
    }

    #[tool(
        description = "Measure a model's real-time factor (computing seconds per audio second) on this machine with a synthetic test signal, no user file needed; installs the model if needed. Returns model, device actually used (with a note if it fell back to the CPU), audio_seconds, elapsed_seconds and realtime_factor, and stores it so estimate_job uses it (compute_source \"measured\")."
    )]
    async fn benchmark_model(&self, Parameters(p): Parameters<BenchmarkParams>) -> CallToolResult {
        let result = match self.resolve(p.model, None) {
            Ok((model, _)) => {
                let cache = self.cache.clone();
                let seconds = p.seconds.unwrap_or(DEFAULT_BENCHMARK_SECONDS);
                tokio::task::spawn_blocking(move || {
                    benchmark_model(&model, &cache, p.device, seconds)
                })
                .await
                .expect("benchmark task panicked")
            }
            Err(e) => Err(e),
        };
        reply(result.map(|b| json!(b)))
    }

    #[tool(description = "Set the default model for this server session.")]
    fn select_model(&self, Parameters(p): Parameters<ModelParam>) -> CallToolResult {
        let result = ModelId::new(&p.model).and_then(|id| {
            let mut registry = self.registry();
            registry.set_default(&id)?;
            Ok(json!({ "default": id }))
        });
        reply(result)
    }

    #[tool(
        description = "Check this machine and installation: CPU features, RAM, ONNX Runtime providers (cpu, directml, cuda), model cache checksums and write access to the cache and allowed directories, with advice for each problem."
    )]
    fn doctor(&self) -> CallToolResult {
        let report = doctor(&self.registry(), &self.cache, self.allowed.dirs());
        CallToolResult::structured(json!(report))
    }

    #[tool(description = "List the output formats separate_file can write.")]
    fn list_output_formats(&self) -> CallToolResult {
        CallToolResult::structured(json!({ "formats": list_output_formats() }))
    }

    #[tool(
        description = "Recommend model and stems for a goal (instrumental, acapella, drums_only, four_stems), chosen from the known models by installed models and RAM, with a one-sentence reason. Pass the goal as preset to separate_file."
    )]
    fn recommend_preset(&self, Parameters(p): Parameters<GoalParam>) -> CallToolResult {
        reply(self.recommend(p.goal).map(|r| json!(r)))
    }

    #[tool(
        description = "Start splitting an audio file into stems in the background and return its job_id right away. Input and output directory must lie in VSPLIT_ALLOWED_DIRS. Installs the model if needed. Follow the job with job_status or wait_job."
    )]
    fn separate_file(&self, Parameters(p): Parameters<SeparateParams>) -> CallToolResult {
        reply(self.submit(p).map(|id| json!({ "job_id": id })))
    }

    #[tool(
        description = "Start splitting an audio file with several models at once (ensemble) and return its job_id; follow it like separate_file. Every model separates each block in turn and the stems are averaged with the weights; only stems all models produce can be chosen. Takes about the time of all models together; the sidecar lists every model with its SHA-256 and weight."
    )]
    fn separate_ensemble(&self, Parameters(p): Parameters<EnsembleParams>) -> CallToolResult {
        reply(self.submit_ensemble(p).map(|id| json!({ "job_id": id })))
    }

    #[tool(
        description = "Start separating only an excerpt (start_s, duration_s, default 15 s; start \"loudest\" picks the loudest passage) with one or more models, to compare them before the whole file runs; returns a job_id like separate_file and the start_s used. Writes the excerpt as <name>_preview.wav into out_dir and each model's stems into out_dir/<model id>/ with the same file names. Compute time grows with the excerpt, not the file. The stems are meant for comparing models with each other: they can differ from the same span of a full run, because the model sees no audio beyond the cut (see docs/architecture.md)."
    )]
    fn separate_preview(&self, Parameters(p): Parameters<PreviewParams>) -> CallToolResult {
        reply(
            self.preview(p)
                .map(|(id, start_s)| json!({ "job_id": id, "start_s": start_s })),
        )
    }

    #[tool(
        description = "Estimate a separation before starting it: audio_seconds, compute_seconds (audio length times the real-time factor benchmark_model measured on this machine for the device, else the reference value from docs/models.md, or \"unknown\"), compute_source (\"measured\" or \"reference\"), buffer_memory_mb, model_memory_mb, output_files (stem files written; 1 with combine) and output_bytes (their PCM size in the chosen format or the source bit depth; FLAC stays below it; \"unknown\" without a length in the header). Takes the same input, preset, model and max_memory_mb as separate_file, or models (2 to 8) as separate_ensemble to sum the time and model memory of every model; with reuse and out_dir (plus the other separate_file settings) compute_seconds is 0 if separate_file would reuse earlier stems. There are no limits on length, stems or number of files; computing time is the only cost."
    )]
    fn estimate_job(&self, Parameters(p): Parameters<EstimateParams>) -> CallToolResult {
        reply(self.estimate(p))
    }

    #[tool(
        description = "Detect tempo and key of an audio file locally, without a model or network: bpm (60-200, from onset autocorrelation), key (e.g. \"A minor\", from a chroma profile) and bpm_confidence/key_confidence in 0..1. Both are \"unknown\" with confidence 0 for silence or files shorter than 5 s. The input must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn analyze_audio(&self, Parameters(p): Parameters<InputParam>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.input)
                .and_then(|input| analyze_audio(&input))
                .map(|analysis| json!(analysis)),
        )
    }

    #[tool(
        description = "Check the stereo phase of an audio file (e.g. a stem), streamed without a model: correlation of left and right (-1..1 over the whole file, null if a channel is silent), mono_loss_db (energy of the mono sum relative to the channel average: 0 for identical channels, about -3 for uncorrelated ones, null for silence or full cancellation) and notes for negative correlation or cancellation. A mono file counts as two identical channels. The input must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn stereo_report(&self, Parameters(p): Parameters<InputParam>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.input)
                .and_then(|input| stereo_report(&input))
                .map(|report| json!(report)),
        )
    }

    #[tool(
        description = "Measure the levels of an audio file (e.g. an input or a finished mix), streamed without a model and without a separation, exactly as job_status.levels measures stems: peak_dbfs, true_peak_dbtp (ITU-R BS.1770-4, four times oversampled), rms_dbfs, loudness_lufs (integrated, ITU-R BS.1770-4; null under 400 ms), loudness_range_lu (LRA after EBU Tech 3342, 0.1 LU: spread of the 3 s short-term loudness, low for heavily compressed audio; null under 3 s; also in job_status.levels), dc_offset_dbfs (largest absolute channel mean, 0.1 dB; null for a mean of exactly 0), flat_peaks (clipped peaks: runs of at least 3 equal samples in a channel at or above -1 dBFS and within 1 % of the highest sample; also in job_status.levels), notes (hint when flat_peaks > 0: the input looks clipped and the separation can show artifacts), leading_silence_s and trailing_silence_s (seconds before the first and after the last sample above -60 dBFS in any channel, 1 ms; equal to duration_s for silence; hints at shifted stems, align_offset gives the exact offset), channel_rms_dbfs (RMS per channel, 0.1 dB, null for a silent channel; notes name a silent channel and channels at least 10 dB apart, which make one-sided stems), noise_floor_dbfs (10th percentile of the RMS of all 50 ms blocks over all channels, 0.1 dB, digital silence left out, null for silence; notes warn when it is above -50 dBFS and at least 30 dB below rms_dbfs, as hiss or hum can remain in the stems), hum_hz and hum_dbfs (mains hum: 50 or 60 Hz when the fundamental stands at least 20 dB above the lines 5 Hz beside it, measured with Goertzel filters over 1 s Hann blocks; hum_dbfs is the combined level of the fundamental, 2nd and 3rd harmonic as the peak of one sine, 0.1 dB; both null without hum and under 1 s; notes name the hum, which can remain as a steady tone in the bass or other stem), plus duration_s, channels and sample_rate. Levels are null for silence. The input must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn measure_levels(&self, Parameters(p): Parameters<InputParam>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.input)
                .and_then(|input| measure_levels(&input))
                .map(|levels| json!(levels)),
        )
    }

    #[tool(
        description = "Energy per octave band of an audio file (typically a stem, e.g. to spot bass rumble bleeding into vocals or drums before suggesting band_limits, or to compare models), streamed without a model: the channels are summed to mono and the Hann-windowed power spectrum is added up per octave band (centres 31.25 Hz to 16 kHz; bands starting at or above Nyquist are left out). Returns bands [{low_hz, high_hz, energy_db}]; energy_db is the band's share of the summed band energy (all bands add up to 0 dB), null if the band or the file is silent. The input must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn band_energy(&self, Parameters(p): Parameters<InputParam>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.input)
                .and_then(|input| band_energy(&input))
                .map(|report| json!(report)),
        )
    }

    #[tool(
        description = "Effective bandwidth of an audio file (typically the source before separating), streamed without a model with the same mono Hann FFT as band_energy: cutoff_hz is the highest frequency whose summed power is at most 60 dB below the loudest bin, rounded to 10 Hz, null if the file is silent; nyquist_hz is half the sample rate. notes is filled when cutoff_hz is below 19 kHz: the source is band limited (e.g. an MP3 at a low bit rate or a file resampled from 32 kHz), so the stems cannot recover anything above it and a better source may help. The input must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn spectral_cutoff(&self, Parameters(p): Parameters<InputParam>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.input)
                .and_then(|input| spectral_cutoff(&input))
                .map(|report| json!(report)),
        )
    }

    #[tool(
        description = "Find short clicks and jumps in an audio file (typically a stem, e.g. from block borders or model glitches), streamed without a model: every sample step (first difference) over all channels is compared with the median step of its window (window_ms, default 10); a step threshold_db above it (6 to 60, default 20) is a hit, hits closer than 20 ms are one click. Returns count (all clicks) and clicks [{time_s, strength_db}] (at most the first 1000) to listen to or to retry with more overlap or shifts. The input must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn detect_clicks(&self, Parameters(p): Parameters<ClickParams>) -> CallToolResult {
        let defaults = ClickOptions::default();
        let options = ClickOptions {
            threshold_db: p.threshold_db.unwrap_or(defaults.threshold_db),
            window_ms: p.window_ms.unwrap_or(defaults.window_ms),
        };
        reply(
            self.allowed
                .check(&p.input)
                .and_then(|input| detect_clicks(&input, &options))
                .map(|report| json!(report)),
        )
    }

    #[tool(
        description = "Measure bleed between two stems (e.g. vocals and instrumental of one separation), streamed without a model: the channels of each file are summed to mono and correlated (Pearson). Returns correlation over the whole file (-1..1, null if a file is silent) and windows [{start_s, correlation}]: the 10 windows of window_s seconds (0.1 to 10, default 1) with the highest absolute correlation, strongest first, to listen where one stem leaks into the other. Both files need the same sample rate; the shorter is padded with silence. Both inputs must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn bleed_report(&self, Parameters(p): Parameters<BleedParams>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.a)
                .and_then(|a| Ok((a, self.allowed.check(&p.b)?)))
                .and_then(|(a, b)| bleed_report(&a, &b, p.window_s.unwrap_or(1.0)))
                .map(|report| json!(report)),
        )
    }

    #[tool(
        description = "Score a stem against a reference recording of the same source (e.g. separately recorded vocals or a track of an open test set), to compare models or presets. Streamed without a model. Returns sdr_db (signal-to-distortion ratio; gain errors count, so half the amplitude gives about 6 dB), si_sdr_db (scale-invariant SDR, ignores a pure gain error), both over all channels and per channel in channels [{channel, sdr_db, si_sdr_db}], rounded to 0.01 dB, plus frames_compared and notes. Higher is better; identical files score above 100. Both files need the same sample rate and channel count, otherwise invalid_parameter; of different lengths only the shorter length is compared and notes says so. A silent reference is invalid_parameter. Both files must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn compare_to_reference(
        &self,
        Parameters(p): Parameters<CompareToReferenceParams>,
    ) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.estimate)
                .and_then(|estimate| Ok((estimate, self.allowed.check(&p.reference)?)))
                .and_then(|(estimate, reference)| compare_to_reference(&estimate, &reference))
                .map(|report| json!(report)),
        )
    }

    #[tool(
        description = "Null test, streamed without a model: subtracts the sum of the stems from the original and measures what is left, to check edited, mixed or foreign stems without listening. Returns residual_db (energy of the residual relative to the original in dB, e.g. below -90 when the stems add up; null if the original is silent or the residual is exactly zero), residual_peak_dbfs (null if zero), windows [{start_s, residual_db}] (the 10 loudest seconds of the residual as RMS in dBFS, loudest first) and notes (non-empty if the residual is louder than the original, e.g. a stem with inverted polarity). 1 to 64 stems; all files need the same sample rate and channel count, shorter ones are padded with silence. All inputs must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn null_test(&self, Parameters(p): Parameters<NullTestParams>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.original)
                .and_then(|original| {
                    let stems = p
                        .stems
                        .iter()
                        .map(|stem| self.allowed.check(stem))
                        .collect::<vsplit_core::Result<Vec<_>>>()?;
                    null_test(&original, &stems)
                })
                .map(|report| json!(report)),
        )
    }

    #[tool(
        description = "Find the time offset between two files (e.g. a stem against the original mix) without a model: the first 30 s of each file are summed to mono and cross-correlated (FFT). Returns offset_s and offset_frames (positive if other starts later than reference), correlation (normalised, -1..1, negative means inverted polarity) and notes (non-empty if the offset is unreliable, e.g. correlation below 0.5). A silent file gives null values. Searches lags up to max_offset_s seconds (0.001 to 2, default 0.5). Both files need the same sample rate. Both inputs must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn align_offset(&self, Parameters(p): Parameters<AlignParams>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.reference)
                .and_then(|r| Ok((r, self.allowed.check(&p.other)?)))
                .and_then(|(r, o)| align_offset(&r, &o, p.max_offset_s.unwrap_or(0.5)))
                .map(|report| json!(report)),
        )
    }

    #[tool(
        description = "Waveform overview of an audio file (e.g. to compare stems or see where the vocal is loud without playing them), streamed without a model: the file is cut into `buckets` equal time slices (1 to 10000) and each gives the lowest and highest sample over all channels, rounded to 4 decimals. Returns duration_s and buckets [{min, max}]; a file with fewer frames than buckets gives one entry per frame. The input must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn waveform_peaks(&self, Parameters(p): Parameters<WaveformParams>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.input)
                .and_then(|input| waveform_peaks(&input, p.buckets))
                .map(|waveform| json!(waveform)),
        )
    }

    #[tool(
        description = "Loudness over time of an audio file (e.g. to find where the vocal comes in or where a stem gets louder), streamed without a model with the K-weighting of measure_levels (ITU-R BS.1770): one point every `step_s` seconds (0.1 to 10, default 1) with the momentary (400 ms window) and short-term (3 s window) loudness ending there, in LUFS to 0.1 LU; null for a window that is not yet full or silent (at or under -70 LUFS). Returns duration_s and points [{time_s, momentary_lufs, short_term_lufs}]. Audio under 400 ms or more than 10000 points (choose a larger step_s) is an invalid_parameter error. The input must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn loudness_timeline(
        &self,
        Parameters(p): Parameters<LoudnessTimelineParams>,
    ) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.input)
                .and_then(|input| loudness_timeline(&input, p.step_s.unwrap_or(1.0)))
                .map(|timeline| json!(timeline)),
        )
    }

    #[tool(
        description = "Mix audio files (typically stems of one separation) into one file, each with its own gain_db from -60 to +12 (e.g. vocals at -15 for karaoke with a quiet guide vocal), streamed; 1 to 64 inputs. All inputs need the same sample rate and channel count; shorter ones are padded with silence. Writes <out_dir>/<name>.<wav|flac>; format defaults to the bit depth of the first input. Returns path, level (peak_dbfs, true_peak_dbtp, clipped_samples, rms_dbfs, loudness_lufs) and notes on clipping. Inputs and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn mix_stems(&self, Parameters(p): Parameters<MixParams>) -> CallToolResult {
        reply(self.mix(p).map(|mix| json!(mix)))
    }

    fn mix(&self, p: MixParams) -> vsplit_core::Result<MixOutcome> {
        let inputs = p
            .inputs
            .into_iter()
            .map(|input| {
                Ok(MixInput {
                    path: self.allowed.check(&input.path)?,
                    gain_db: input.gain_db,
                })
            })
            .collect::<vsplit_core::Result<Vec<_>>>()?;
        let output = self.output_file(&p.out_dir, &p.name, p.format)?;
        mix_stems(&inputs, &output, p.format, p.overwrite)
    }

    /// `<out_dir>/<name>.<ext>` with `out_dir` in the allowed directories and `name` a
    /// plain file name.
    fn output_file(
        &self,
        out_dir: &Path,
        name: &str,
        format: Option<OutputFormat>,
    ) -> vsplit_core::Result<PathBuf> {
        let out_dir = self.allowed.check(out_dir)?;
        // ":" would address an NTFS alternate data stream.
        if name.contains(':') || Path::new(name).file_name() != Some(name.as_ref()) {
            return Err(Error::InvalidParameter(format!(
                "name must be a plain file name, got {name:?}"
            )));
        }
        // Every default format is a WAV format.
        let ext = format.map_or("wav", OutputFormat::extension);
        Ok(out_dir.join(format!("{name}.{ext}")))
    }

    #[tool(
        description = "Remove the DC offset of an audio file: subtracts the mean of every channel (see measure_levels.dc_offset_dbfs) in two streamed passes, so the waveform is centered on zero again and compressors and clipping act symmetrically. Writes <out_dir>/<name>.<wav|flac>; format defaults to the bit depth of the input. Returns path, removed_dbfs (removed mean per channel in dBFS, 0.1 dB; null for a mean of 0), level of the copy (like job_status.levels) and notes (no offset found: samples written unchanged). input and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn remove_dc(&self, Parameters(p): Parameters<RemoveDcParams>) -> CallToolResult {
        let fix = || {
            let input = self.allowed.check(&p.input)?;
            let output = self.output_file(&p.out_dir, &p.name, p.format)?;
            remove_dc(&input, &output, p.format, p.overwrite)
        };
        reply(fix().map(|outcome| json!(outcome)))
    }

    #[tool(
        description = "Fade an audio file in at its start and out at its end so it does not begin or end with a click, e.g. after trim_silence or export_regions cut it inside a sound. Linear gain from 0 to 1 over the first fade_in_ms and from 1 to 0 over the last fade_out_ms (each 0..=60000, default 10); the first and last sample become 0, everything between the fades is copied sample-exact, 0 for both copies the file unchanged. Fades longer than the file together are invalid_parameter and write nothing. Streamed in two passes; writes <out_dir>/<name>.<wav|flac> with name defaulting to <input name>_faded and format to the bit depth of the input. Returns path and level of the copy (like job_status.levels). input and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn fade_edges(&self, Parameters(p): Parameters<FadeEdgesParams>) -> CallToolResult {
        let fade = || {
            let input = self.allowed.check(&p.input)?;
            let name = p.name.clone().unwrap_or_else(|| {
                let stem = input.file_stem().unwrap_or_default().to_string_lossy();
                format!("{stem}_faded")
            });
            let output = self.output_file(&p.out_dir, &name, p.format)?;
            fade_edges(
                &input,
                p.fade_in_ms.unwrap_or(10.0),
                p.fade_out_ms.unwrap_or(10.0),
                &output,
                p.format,
                p.overwrite,
            )
        };
        reply(fade().map(|outcome| json!(outcome)))
    }

    #[tool(
        description = "Bring an audio file to a peak or loudness target with one gain, without a new separation, e.g. a stem export or a mix_stems result. Give exactly one of peak_dbfs (highest sample, -60..=0) or lufs (integrated loudness after ITU-R BS.1770-4 as measure_levels reads it, -70..=0). Nothing is limited: when the lufs target drives samples above 0 dBFS, notes names the resulting peak (wav32f keeps it, integer formats clip it). Silence and audio without a loudness value (under 400 ms) are invalid_parameter and write nothing. Streamed in two passes (measure, then write); writes <out_dir>/<name>.<wav|flac> with name defaulting to <input name>_normalized and format to the bit depth of the input. Returns path, gain_db, level of the copy (like job_status.levels) and notes. input and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn normalize_file(&self, Parameters(p): Parameters<NormalizeFileParams>) -> CallToolResult {
        let normalize = || {
            let target = match (p.peak_dbfs, p.lufs) {
                (Some(x), None) => NormalizeTarget::PeakDbfs(x),
                (None, Some(x)) => NormalizeTarget::Lufs(x),
                _ => {
                    return Err(Error::InvalidParameter(
                        "give exactly one of peak_dbfs and lufs".to_owned(),
                    ));
                }
            };
            let input = self.allowed.check(&p.input)?;
            let name = p.name.clone().unwrap_or_else(|| {
                let stem = input.file_stem().unwrap_or_default().to_string_lossy();
                format!("{stem}_normalized")
            });
            let output = self.output_file(&p.out_dir, &name, p.format)?;
            normalize_file(&input, &output, target, p.format, p.overwrite)
        };
        reply(normalize().map(|outcome| json!(outcome)))
    }

    #[tool(
        description = "Convert an audio file to another sample rate and/or output format without a new separation, e.g. 44100 Hz wav16 for CD, 48000 Hz wav24 for video or a DAW session (stems keep the rate and bit depth of the source). sample_rate 8000..=192000 (omit it to keep the input's rate); the same rate copies the samples unchanged and only changes the format, another rate uses an FFT resampler, streamed, with the length kept at duration times the new rate. Downsampling below the measured bandwidth of the source (spectral_cutoff) leaves a note that content above the new Nyquist frequency is removed. A sample_rate out of range is invalid_parameter and writes nothing. Writes <out_dir>/<name>.<wav|flac> with name defaulting to <input name>_<sample_rate> and format to the bit depth of the input. Returns path, sample_rate, level of the copy (like job_status.levels) and notes. input and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn convert_audio(&self, Parameters(p): Parameters<ConvertAudioParams>) -> CallToolResult {
        let convert = || {
            let input = self.allowed.check(&p.input)?;
            let name = p.name.clone().unwrap_or_else(|| {
                let stem = input.file_stem().unwrap_or_default().to_string_lossy();
                let suffix = p
                    .sample_rate
                    .map_or("converted".to_owned(), |hz| hz.to_string());
                format!("{stem}_{suffix}")
            });
            let output = self.output_file(&p.out_dir, &name, p.format)?;
            convert_audio(&input, &output, p.sample_rate, p.format, p.overwrite)
        };
        reply(convert().map(|outcome| json!(outcome)))
    }

    #[tool(
        description = "Invert the polarity of a file (every sample becomes -x), e.g. when a stem cancels against the original: align_offset then reports a negative correlation, stereo_report a negative channel correlation. channel inverts only that channel (0 = left, 1 = right); omit it to invert all. Streamed; length and sample rate stay. Writes <out_dir>/<name>.<wav|flac> with name defaulting to <input name>_inverted and format to the bit depth of the input. Returns path and level of the copy (like job_status.levels). A channel the file does not have is invalid_parameter. input and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn invert_polarity(&self, Parameters(p): Parameters<InvertPolarityParams>) -> CallToolResult {
        let invert = || {
            let input = self.allowed.check(&p.input)?;
            let name = p.name.clone().unwrap_or_else(|| {
                let stem = input.file_stem().unwrap_or_default().to_string_lossy();
                format!("{stem}_inverted")
            });
            let output = self.output_file(&p.out_dir, &name, p.format)?;
            invert_polarity(&input, p.channel, &output, p.format, p.overwrite)
        };
        reply(invert().map(|outcome| json!(outcome)))
    }

    #[tool(
        description = "Rearrange the two channels of a stereo file, e.g. after measure_levels reported a silent channel: left_to_both or right_to_both copies one channel to both sides, swap exchanges left and right, mono_sum writes the mean of both as a mono file. Streamed; length and sample rate stay. Writes <out_dir>/<name>.<wav|flac> with name defaulting to <input name>_<mode> and format to the bit depth of the input. Returns path and level of the copy (like job_status.levels). A mono file or more than two channels is invalid_parameter. input and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn remap_channels(&self, Parameters(p): Parameters<RemapChannelsParams>) -> CallToolResult {
        let remap = || {
            let input = self.allowed.check(&p.input)?;
            let name = p.name.clone().unwrap_or_else(|| {
                let stem = input.file_stem().unwrap_or_default().to_string_lossy();
                let mode = json!(p.mode);
                format!("{stem}_{}", mode.as_str().unwrap_or_default())
            });
            let output = self.output_file(&p.out_dir, &name, p.format)?;
            remap_channels(&input, p.mode, &output, p.format, p.overwrite)
        };
        reply(remap().map(|outcome| json!(outcome)))
    }

    #[tool(
        description = "Shift an audio file in time while keeping its length, e.g. to put a stem back in sync with the original after align_offset measured a delay (pass offset_ms = -1000 * align_offset.offset_s). A positive offset_ms puts silence in front and drops the same span at the end, a negative one cuts the start and pads the end with silence; offset 0 copies the samples unchanged. offset_ms must be -10000..=10000 and shorter than the file. Streamed; writes <out_dir>/<name>.<wav|flac> with name defaulting to <input name>_shifted and format to the bit depth of the input. Returns path, offset_frames (applied offset in sample frames) and level of the copy (like job_status.levels). input and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn shift_audio(&self, Parameters(p): Parameters<ShiftAudioParams>) -> CallToolResult {
        let shift = || {
            let input = self.allowed.check(&p.input)?;
            let name = p.name.clone().unwrap_or_else(|| {
                let stem = input.file_stem().unwrap_or_default().to_string_lossy();
                format!("{stem}_shifted")
            });
            let output = self.output_file(&p.out_dir, &name, p.format)?;
            shift_audio(&input, p.offset_ms, &output, p.format, p.overwrite)
        };
        reply(shift().map(|outcome| json!(outcome)))
    }

    #[tool(
        description = "Cut the silence at the start and end of an audio file, e.g. for an a cappella export or a sample (measure_levels.leading_silence_s and trailing_silence_s show how much there is). Keeps everything from the first to the last sample above threshold_dbfs (default -60, any channel) plus pad_ms (default 10) of the silent edge on both sides; a file without silent edges is copied sample-exact. Silence alone is an error and writes nothing. Streamed in two passes; writes <out_dir>/<name>.<wav|flac> with name defaulting to <input name>_trimmed and format to the bit depth of the input. Returns path, removed_start_s and removed_end_s (cut seconds) and level of the copy (like job_status.levels). The trimmed file is no longer sample-aligned with the original: shift_audio with offset_ms = 1000 * removed_start_s restores it. input and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn trim_silence(&self, Parameters(p): Parameters<TrimSilenceParams>) -> CallToolResult {
        let trim = || {
            let input = self.allowed.check(&p.input)?;
            let name = p.name.clone().unwrap_or_else(|| {
                let stem = input.file_stem().unwrap_or_default().to_string_lossy();
                format!("{stem}_trimmed")
            });
            let output = self.output_file(&p.out_dir, &name, p.format)?;
            trim_silence(
                &input,
                p.threshold_dbfs.unwrap_or(-60.0),
                p.pad_ms.unwrap_or(10.0),
                &output,
                p.format,
                p.overwrite,
            )
        };
        reply(trim().map(|outcome| json!(outcome)))
    }

    #[tool(
        description = "Split a stereo file without a model into mid (L+R)/2 and side (L-R)/2, streamed and instant, e.g. as a quick comparison to a model separation or to check whether the vocal sits in the center. Everything centered lands in mid, including bass and kick; side holds reverb and wide parts. Writes mono <output_dir>/<name>_mid and <name>_side; L = mid + side, R = mid - side. format defaults to the bit depth of the input. Returns files, levels (peak_dbfs, true_peak_dbtp, clipped_samples, rms_dbfs, loudness_lufs per file) and notes (identical channels, more than two channels). A mono input is an error. input and output_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn mid_side(&self, Parameters(p): Parameters<MidSideParams>) -> CallToolResult {
        let split = || {
            let input = self.allowed.check(&p.input)?;
            mid_side(
                &input,
                &self.allowed.check(&p.output_dir)?,
                p.format,
                p.overwrite,
            )
        };
        reply(split().map(|split| json!(split)))
    }

    #[tool(
        description = "List the time ranges with audible content of an audio file (typically a vocal stem, to find where is sung), streamed without a model: RMS over all channels in short windows against a threshold; regions closer than min_gap_s are merged, regions shorter than min_region_s dropped. Returns regions [{start_s, end_s}] in seconds (empty for silence). The input must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn activity_regions(&self, Parameters(p): Parameters<RegionsParams>) -> CallToolResult {
        reply(
            self.allowed
                .check(&p.input)
                .and_then(|input| activity_regions(&input, &p.options()))
                .map(|regions| json!({ "regions": regions })),
        )
    }

    #[tool(
        description = "Cut an audio file (typically a vocal stem) into one file per audible region, e.g. vocal phrases as samples: finds the regions like activity_regions (same gate options), widens each by pad_s (0 to 2 s, default 0.05) within the file and fades 5 ms in and out against clicks, streamed. Writes <out_dir>/<name>_region_001.<wav|flac>, _002 ...; format defaults to the bit depth of the input. Returns files [{path, start_s, end_s}] (empty for silence). More than 500 regions is an error (raise min_region_s, min_gap_s or threshold_dbfs); without overwrite an existing target is an error and nothing is written. input and out_dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn export_regions(&self, Parameters(p): Parameters<ExportRegionsParams>) -> CallToolResult {
        let export = || {
            let input = self.allowed.check(&p.regions.input)?;
            export_regions(
                &input,
                &self.allowed.check(&p.out_dir)?,
                &p.regions.options(),
                p.pad_s.unwrap_or(0.05),
                p.format,
                p.overwrite,
            )
        };
        reply(export().map(|files| json!({ "files": files })))
    }

    #[tool(
        description = "Check a pipeline without running it: every step's input track must exist (\"mix\" or an earlier output), models and stems must be known, track names unique. Returns the resolved pipeline, finals (tracks always written) and intermediates (written with keep_intermediates). Output tracks: separate = its stems, lead_backing = lead and backing, dereverb = dry and reverb."
    )]
    fn pipeline_validate(&self, Parameters(p): Parameters<PipelineParam>) -> CallToolResult {
        reply(
            parse_pipeline(p.pipeline)
                .and_then(|pipeline| Ok(json!(pipeline.validate(&self.registry())?))),
        )
    }

    #[tool(
        description = "Start a pipeline (see pipeline_validate) on an audio file in the background and return its job_id. Writes <name>_<track>.<ext> per final track (every track with keep_intermediates) and <name>.vsplit-pipeline.json with the resolved pipeline, model and source checksums to repeat the run. A failing step fails the job with code pipeline_step naming the step; nothing is written then. lead_backing and dereverb have no model yet and fail with step_unavailable."
    )]
    fn pipeline_run(&self, Parameters(p): Parameters<PipelineRunParams>) -> CallToolResult {
        reply(self.submit_pipeline(p).map(|id| json!({ "job_id": id })))
    }

    #[tool(
        description = "List the ready-made pipelines (id, name, pipeline for pipeline_run) with missing_models (models of separate steps not installed, see download_model) and unavailable_steps (step kinds without a model yet). A pipeline runs only when both are empty."
    )]
    fn list_pipelines(&self) -> CallToolResult {
        let pipelines = builtin_pipelines(&self.registry(), &|m| self.cache.is_installed(m));
        CallToolResult::structured(json!({ "pipelines": pipelines }))
    }

    #[tool(
        description = "List earlier separations recorded in an output folder: reads the <name>.vsplit.json sidecars in dir and its direct sub-folders. Returns runs (newest first; sidecar, source = input file name without extension, source_sha256, models, format, modified in Unix seconds, stems with stem, path and missing = file moved, deleted or outside VSPLIT_ALLOWED_DIRS) and skipped (sidecars that could not be read). dir must lie in VSPLIT_ALLOWED_DIRS."
    )]
    fn list_runs(&self, Parameters(p): Parameters<ListRunsParams>) -> CallToolResult {
        let list = self
            .allowed
            .check(&p.dir)
            .and_then(|dir| vsplit_core::list_runs(&dir));
        reply(list.map(|mut list| {
            // A sidecar may name any path; do not reveal files outside.
            for stem in list.runs.iter_mut().flat_map(|run| &mut run.stems) {
                stem.missing = self.allowed.check(&stem.path).is_err();
            }
            json!(list)
        }))
    }

    #[tool(
        description = "Status of a job: state (queued, running, paused, done, failed, cancelled), progress 0..1, eta_s, rtf, phase while running or paused (decode, load_model, separate with block and blocks, write), outputs, peak_memory_mb, notes, commercial_use (false: a model of the run allows no commercial use of the stems, see list_models), error."
    )]
    fn job_status(&self, Parameters(p): Parameters<JobParam>) -> CallToolResult {
        reply(self.status(p.job_id))
    }

    #[tool(
        description = "Wait until a job is done, failed or cancelled and return its status; sends progress notifications (0..1) if the request has a progress token."
    )]
    async fn wait_job(
        &self,
        Parameters(p): Parameters<JobParam>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let token = context.meta.get_progress_token();
        let mut reported = 0.0;
        loop {
            let status = match self.jobs.status(JobId::new(p.job_id)) {
                Ok(status) => status,
                Err(e) => return reply(Err(e)),
            };
            if let Some(token) = &token
                && status.progress > reported
            {
                reported = status.progress;
                let mut note = ProgressNotificationParam::new(token.clone(), reported.into());
                note.total = Some(1.0);
                // A client that went away does not stop the job; the next poll ends the call.
                let _ = context.peer.notify_progress(note).await;
            }
            if matches!(
                status.state,
                JobState::Done | JobState::Failed | JobState::Cancelled
            ) {
                return reply(self.status(p.job_id));
            }
            tokio::time::sleep(POLL).await;
        }
    }

    #[tool(
        description = "Cancel a job: a queued job never starts, a running one stops at its next checkpoint and keeps no partial stems."
    )]
    fn cancel_job(&self, Parameters(p): Parameters<JobParam>) -> CallToolResult {
        reply(self.control(p.job_id, JobManager::cancel))
    }

    #[tool(description = "Pause a queued or running job; it keeps its progress until resume_job.")]
    fn pause_job(&self, Parameters(p): Parameters<JobParam>) -> CallToolResult {
        reply(self.control(p.job_id, JobManager::pause))
    }

    #[tool(description = "Resume a paused job.")]
    fn resume_job(&self, Parameters(p): Parameters<JobParam>) -> CallToolResult {
        reply(self.control(p.job_id, JobManager::resume))
    }

    #[tool(
        description = "Queue many audio files at once: files, folders, patterns such as songs/*.mp3 or M3U playlists, all separated with the same preset/model/stems/format into out_dir. Returns batch_id and the report. The queue is saved as out_dir/vsplit-batch.json after every change; submitting to the same out_dir again (e.g. after a restart) resumes only unfinished entries. A failing file does not stop the others; existing files are never overwritten. Files run one after another."
    )]
    fn batch_submit(&self, Parameters(p): Parameters<BatchParams>) -> CallToolResult {
        reply(self.submit_batch(p))
    }

    #[tool(
        description = "Report of a batch: counts per state and one entry per file with state (pending, running, done, failed, cancelled), outputs, error and job_id for job_status/wait_job."
    )]
    fn batch_status(&self, Parameters(p): Parameters<BatchParam>) -> CallToolResult {
        reply(self.batch(p.batch_id).map(|b| batch_report(p.batch_id, &b)))
    }

    #[tool(
        description = "Cancel every unfinished entry of a batch and return its report; submit it again to resume."
    )]
    fn batch_cancel(&self, Parameters(p): Parameters<BatchParam>) -> CallToolResult {
        reply(self.batch(p.batch_id).map(|b| {
            b.cancel(&self.jobs);
            batch_report(p.batch_id, &b)
        }))
    }

    #[tool(description = "Queue the failed entries of a batch again and return its report.")]
    fn batch_retry_failed(&self, Parameters(p): Parameters<BatchParam>) -> CallToolResult {
        reply(self.batch(p.batch_id).map(|b| {
            b.retry_failed(&self.jobs);
            batch_report(p.batch_id, &b)
        }))
    }

    /// Validates every path and the model, then queues the batch.
    fn submit_batch(&self, p: BatchParams) -> vsplit_core::Result<Value> {
        let out_dir = self.allowed.check(&p.out_dir)?;
        let mut inputs = Vec::new();
        for source in &p.paths {
            // A pattern does not exist itself, so its folder is checked before it is read.
            let base = if source.exists() {
                source.as_path()
            } else {
                source.parent().unwrap_or(source)
            };
            self.allowed.check(base)?;
            for input in collect_inputs(source)? {
                inputs.push(self.allowed.check(&input)?);
            }
        }
        check_shifts(p.shifts)?;
        p.overlap.map(check_overlap).transpose()?;
        check_target_lufs(p.target_lufs, p.headroom)?;
        let (model, preset_stems) = self.resolve(p.model, p.preset)?;
        let request = SeparateRequest {
            input: PathBuf::new(),
            stems: p.stems.or(preset_stems).unwrap_or(model.stems),
            model: model.id,
            format: p.format,
            out_dir,
            overwrite: false,
            max_memory_mb: None,
            priority: Priority::default(),
            threads: None,
            naming: p.naming,
            combine: p.combine,
            device: p.device,
            headroom: p.headroom,
            shifts: p.shifts,
            wiener_iterations: 0,
            overlap: p.overlap,
            skip_silent: p.skip_silent,
            band_limits: band_limits(p.band_limits),
            ensemble: Vec::new(),
            reuse: p.reuse,
            target_lufs: p.target_lufs,
        };
        check_band_limits(&request.band_limits, &request.stems)?;
        let batch = Batch::open(request, &inputs, self.runner.clone())?;
        // A queue file found in out_dir may name files the client could not submit.
        for entry in batch.report().entries {
            if entry.state == EntryState::Pending {
                self.allowed.check(&entry.input)?;
            }
        }
        batch.submit(&self.jobs);
        let mut batches = lock(&self.batches);
        batches.push(batch.clone());
        Ok(batch_report(batches.len() as u64, &batch))
    }

    fn batch(&self, batch_id: u64) -> vsplit_core::Result<Arc<Batch>> {
        let index = usize::try_from(batch_id)
            .ok()
            .and_then(|id| id.checked_sub(1));
        index
            .and_then(|i| lock(&self.batches).get(i).cloned())
            .ok_or(Error::UnknownBatch(batch_id))
    }

    /// Validates the paths and the model, then queues the job.
    fn submit(&self, p: SeparateParams) -> vsplit_core::Result<JobId> {
        let input = self.allowed.check(&p.input)?;
        let out_dir = self.allowed.check(&p.out_dir)?;
        check_shifts(p.shifts)?;
        p.overlap.map(check_overlap).transpose()?;
        check_target_lufs(p.target_lufs, p.headroom)?;
        let (model, preset_stems) = self.resolve(p.model, p.preset)?;
        check_wiener_iterations(p.wiener_iterations, &model)?;
        let stems = p.stems.or(preset_stems);
        let request = SeparateRequest {
            stems: stems.unwrap_or_else(|| model.stems.clone()),
            model: model.id,
            input,
            format: p.format,
            out_dir,
            overwrite: p.overwrite,
            max_memory_mb: p.max_memory_mb,
            priority: p.priority,
            threads: p.threads,
            naming: None,
            combine: p.combine,
            device: p.device,
            headroom: p.headroom,
            shifts: p.shifts,
            wiener_iterations: p.wiener_iterations,
            overlap: p.overlap,
            skip_silent: p.skip_silent,
            band_limits: band_limits(p.band_limits),
            ensemble: Vec::new(),
            reuse: p.reuse,
            target_lufs: p.target_lufs,
        };
        check_band_limits(&request.band_limits, &request.stems)?;
        self.queue(request)
    }

    /// Validates the paths, models, weights and stems, then queues the job.
    fn submit_ensemble(&self, p: EnsembleParams) -> vsplit_core::Result<JobId> {
        let input = self.allowed.check(&p.input)?;
        let out_dir = self.allowed.check(&p.out_dir)?;
        check_shifts(p.shifts)?;
        p.overlap.map(check_overlap).transpose()?;
        check_target_lufs(p.target_lufs, p.headroom)?;
        let models = p
            .models
            .iter()
            .map(|id| ModelId::new(id))
            .collect::<vsplit_core::Result<_>>()?;
        let members = ensemble_members(models, p.weights)?;
        let registry = self.registry().clone();
        let stems = match p.stems {
            Some(stems) => stems,
            None => common_stems(&members, &registry)?,
        };
        check_ensemble(&members, &stems, &registry)?;
        let request = SeparateRequest {
            input,
            model: members[0].model.clone(),
            stems,
            format: p.format,
            out_dir,
            overwrite: p.overwrite,
            max_memory_mb: p.max_memory_mb,
            priority: p.priority,
            threads: p.threads,
            naming: None,
            combine: p.combine,
            device: p.device,
            headroom: p.headroom,
            shifts: p.shifts,
            wiener_iterations: 0,
            overlap: p.overlap,
            skip_silent: p.skip_silent,
            band_limits: band_limits(p.band_limits),
            ensemble: members,
            reuse: p.reuse,
            target_lufs: p.target_lufs,
        };
        check_band_limits(&request.band_limits, &request.stems)?;
        self.queue(request)
    }

    fn queue(&self, request: SeparateRequest) -> vsplit_core::Result<JobId> {
        let audio_s = audio_duration(&request.input)?.map(|d| d.as_secs_f64());
        let runner = self.runner.clone();
        Ok(self.jobs.submit_timed(audio_s, move |cancel, progress| {
            runner(&request, cancel, progress)
        }))
    }

    /// Validates the paths and the pipeline, then queues the run.
    fn submit_pipeline(&self, p: PipelineRunParams) -> vsplit_core::Result<JobId> {
        let request = PipelineRequest {
            input: self.allowed.check(&p.input)?,
            out_dir: self.allowed.check(&p.out_dir)?,
            pipeline: parse_pipeline(p.pipeline)?,
            format: p.format,
            overwrite: p.overwrite,
        };
        let registry = self.registry().clone();
        request.pipeline.validate(&registry)?;
        let audio_s = audio_duration(&request.input)?.map(|d| d.as_secs_f64());
        let steps = self.steps.clone();
        Ok(self.jobs.submit_timed(audio_s, move |cancel, progress| {
            run_pipeline_with(
                &request,
                &registry,
                &mut |s, a, c| steps(s, a, c),
                cancel,
                progress,
            )
        }))
    }

    /// Validates the paths and the models, then queues the preview; returns the job and its start.
    fn preview(&self, p: PreviewParams) -> vsplit_core::Result<(JobId, f64)> {
        p.overlap.map(check_overlap).transpose()?;
        check_target_lufs(p.target_lufs, Headroom::default())?;
        let models: Vec<ModelInfo> = match p.models {
            Some(ids) => ids
                .iter()
                .map(|id| self.find(id))
                .collect::<vsplit_core::Result<_>>()?,
            None => vec![self.registry().default_model().clone()],
        };
        for model in &models {
            check_wiener_iterations(p.wiener_iterations, model)?;
        }
        let input = self.allowed.check(&p.input)?;
        let duration_s = p.duration_s.unwrap_or(DEFAULT_PREVIEW_SECONDS);
        let start_s = match p.start {
            Some(PreviewStart::Loudest) => loudest_excerpt(&input, duration_s)?.start_s,
            None => p.start_s,
        };
        let request = PreviewRequest {
            input,
            out_dir: self.allowed.check(&p.out_dir)?,
            start_s,
            duration_s,
            models: models.into_iter().map(|m| m.id).collect(),
            overwrite: p.overwrite,
            overlap: p.overlap,
            wiener_iterations: p.wiener_iterations,
            device: p.device,
            target_lufs: p.target_lufs,
        };
        let audio_s = request.duration_s * request.models.len() as f64;
        let registry = self.registry().clone();
        let runner = self.runner.clone();
        let job = self
            .jobs
            .submit_timed(Some(audio_s), move |cancel, progress| {
                separate_preview_with(
                    &request,
                    &registry,
                    &mut |r, c, p| runner(r, c, p),
                    cancel,
                    progress,
                )
            });
        Ok((job, start_s))
    }

    fn estimate(&self, p: EstimateParams) -> vsplit_core::Result<Value> {
        let input = self.allowed.check(&p.input)?;
        let (models, stems, members) = match p.models {
            Some(ids) => {
                let ids = ids
                    .iter()
                    .map(|id| ModelId::new(id))
                    .collect::<vsplit_core::Result<_>>()?;
                let members = ensemble_members(ids, None)?;
                let registry = self.registry().clone();
                let stems = match p.stems {
                    Some(stems) => stems,
                    None => common_stems(&members, &registry)?,
                };
                (check_ensemble(&members, &stems, &registry)?, stems, members)
            }
            None => {
                let (model, preset_stems) = self.resolve(p.model, p.preset)?;
                let stems = p.stems.or(preset_stems).unwrap_or(model.stems.clone());
                (vec![model], stems, Vec::new())
            }
        };
        let measured: Vec<_> = models
            .iter()
            .map(|m| (m, measured_realtime_factor(&self.cache, &m.id, p.device)))
            .collect();
        let mut estimate = estimate_ensemble(
            &input,
            &measured,
            p.max_memory_mb,
            p.shifts,
            p.overlap.unwrap_or(DEFAULT_OVERLAP),
        )?;
        let model = &models[0];
        let out_dir = p.out_dir.map(|dir| self.allowed.check(&dir)).transpose()?;
        let mut outputs = estimate_outputs(&input, &stems, p.combine, p.format)?;
        if let Some(dir) = &out_dir {
            outputs = outputs.with_free_bytes(free_bytes(dir));
        }
        if p.reuse {
            let out_dir =
                out_dir.ok_or_else(|| Error::InvalidParameter("reuse needs out_dir".into()))?;
            let request = SeparateRequest {
                stems,
                model: model.id.clone(),
                input,
                format: p.format,
                out_dir,
                overwrite: false,
                max_memory_mb: p.max_memory_mb,
                priority: Priority::default(),
                threads: None,
                naming: None,
                combine: p.combine,
                device: p.device,
                headroom: p.headroom,
                shifts: p.shifts,
                wiener_iterations: 0,
                overlap: p.overlap,
                skip_silent: p.skip_silent,
                band_limits: band_limits(p.band_limits),
                ensemble: members.clone(),
                reuse: true,
                target_lufs: None,
            };
            if find_reusable(&request, &self.registry().clone())?.is_some() {
                estimate = estimate.reusing();
            }
        }
        let mut value = json!(estimate);
        if members.is_empty() {
            value["model"] = json!(model.id);
        } else {
            value["models"] = json!(members.iter().map(|m| &m.model).collect::<Vec<_>>());
        }
        value["output_files"] = json!(outputs.output_files);
        value["output_bytes"] = json!(outputs.output_bytes);
        if let Some(free) = outputs.free_bytes {
            value["free_bytes"] = json!(free);
        }
        if let Some(warning) = outputs.warning {
            value["warning"] = json!(warning);
        }
        Ok(value)
    }

    /// Applies `action` to the job and returns its new status.
    fn control(
        &self,
        job_id: u64,
        action: fn(&JobManager, JobId) -> vsplit_core::Result<()>,
    ) -> vsplit_core::Result<Value> {
        action(&self.jobs, JobId::new(job_id))?;
        self.status(job_id)
    }

    fn status(&self, job_id: u64) -> vsplit_core::Result<Value> {
        let status = self.jobs.status(JobId::new(job_id))?;
        let mut value = json!(status);
        value["job_id"] = json!(job_id);
        Ok(value)
    }

    /// Explicit model, else the preset's model, else the session default; with the preset's
    /// stems.
    fn resolve(
        &self,
        model: Option<String>,
        preset: Option<Preset>,
    ) -> vsplit_core::Result<(ModelInfo, Option<Vec<Stem>>)> {
        let preset = preset.map(|goal| self.recommend(goal)).transpose()?;
        let model = match (model, &preset) {
            (Some(id), _) => self.find(&id)?,
            (None, Some(r)) => self.find(r.model.as_str())?,
            (None, None) => self.registry().default_model().clone(),
        };
        Ok((model, preset.map(|r| r.stems)))
    }

    fn recommend(&self, goal: Preset) -> vsplit_core::Result<Recommendation> {
        let installed = |m: &ModelInfo| self.cache.is_installed(m);
        recommend(goal, &self.registry(), &installed, self.hardware)
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        lock(&self.registry)
    }

    fn find(&self, id: &str) -> vsplit_core::Result<ModelInfo> {
        let id = ModelId::new(id)?;
        self.registry()
            .get(&id)
            .cloned()
            .ok_or(Error::UnknownModel(id))
    }
}

/// Adds `stem_aliases` to a model's `entry` if it has any.
fn with_aliases(mut entry: Value, model: &ModelInfo) -> Value {
    let aliases = model.stem_aliases();
    if !aliases.is_empty() {
        entry["stem_aliases"] = json!(aliases);
    }
    entry
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("server lock poisoned")
}

/// A pipeline given as TOML text or as JSON object.
fn parse_pipeline(value: Value) -> vsplit_core::Result<Pipeline> {
    match value {
        Value::String(text) => Pipeline::from_toml(&text),
        value => serde_json::from_value(value).map_err(|e| Error::InvalidPipeline(e.to_string())),
    }
}

fn batch_report(batch_id: u64, batch: &Batch) -> Value {
    let mut value = json!(batch.report());
    value["batch_id"] = json!(batch_id);
    value
}

/// Core errors become tool errors so the calling agent can read and react to them.
fn reply(result: vsplit_core::Result<Value>) -> CallToolResult {
    match result {
        Ok(value) => CallToolResult::structured(value),
        Err(e) => CallToolResult::structured_error(json!(e.report())),
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("vsplit-mcp", VERSION))
            .with_instructions(
                "Local stem splitter. Use list_models to pick a model, separate_file to start a job on a file in VSPLIT_ALLOWED_DIRS, then job_status or wait_job.",
            )
    }
}
