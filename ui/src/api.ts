import { Channel, invoke } from "@tauri-apps/api/core";
import type { Estimate } from "./estimate";
import type { Model, Recommendation } from "./selection";

/** `vsplit_core::ErrorReport`: what went wrong and what to do about it. */
export interface ErrorReport {
  code: string;
  message: string;
  hint: string;
}

export interface FileInfo {
  path: string;
  name: string;
  duration_s: number | null;
}

export const listModels = () => invoke<{ default: string; models: Model[]; offline: boolean }>("list_models");
export const recommendPreset = (goal: string) => invoke<Recommendation>("recommend_preset", { goal });
export const inspectFile = (path: string) => invoke<FileInfo>("inspect_file", { path });
/** Clipped peaks, where a band-limited source ends, mains hum and a noise floor loud enough to matter. */
export interface InputCheck {
  flat_peaks: number;
  cutoff_hz: number | null;
  hum_hz: number | null;
  noise_floor_dbfs: number | null;
}

export const checkInput = (path: string) => invoke<InputCheck>("check_input", { path });

/** `vsplit_core::Analysis`: tempo and key of a source, "unknown" where nothing was found. */
export interface Analysis {
  bpm: number | "unknown";
  bpm_confidence: number;
  key: string | "unknown";
  key_confidence: number;
}

export const analyzeSource = (path: string) => invoke<Analysis>("analyze_source", { path });

/** `core::mid_side` of a queued input: `<name>_mid` and `<name>_side`, both mono. */
export interface MidSide {
  files: string[];
  levels: StemLevel[];
  notes: string[];
}

export const sourceMidSide = (path: string, outDir: string) => invoke<MidSide>("source_mid_side", { path, outDir });
export const audioExtensions =() => invoke<string[]>("audio_extensions");

/** `vsplit_core::Device`: where a model runs. */
export type Device = "cpu" | "directml" | "cuda";

/** The CPU and every GPU this build can use, as `doctor` reports them. */
export const listDevices = () => invoke<Device[]>("devices");

/** `core::doctor` report, unchanged. */
export interface DoctorReport {
  vsplit_version: string;
  cpu: { arch: string; cores: number; features: string[] };
  memory_mb: number;
  providers: { name: string; available: boolean; enabled: boolean }[];
  models: { id: string; state: "installed" | "missing" | "checksum_mismatch" }[];
  dirs: { path: string; writable: boolean; problem?: string }[];
  advice: string[];
}

/** `core::doctor` for the model cache and the chosen output folder (`null`: only the cache). */
export const systemReport = (outDir: string | null) => invoke<DoctorReport>("system_report", { outDir });

/** `core::benchmark_model` of an installed model; `device` is where it actually ran. */
export interface Benchmark {
  model: string;
  device: Device;
  audio_seconds: number;
  elapsed_seconds: number;
  /** Seconds of computing per second of audio. */
  realtime_factor: number;
  note?: string;
}

export const benchmarkModel = (model: string, device: Device) => invoke<Benchmark>("benchmark_model", { model, device });

/** What happens to stem files an earlier run left in the output folder. */
export type Existing = "reuse" | "overwrite" | "abort";

/** What one "Trennen starten" asks for; `format: null` keeps the source bit depth. */
export interface SeparateArgs {
  input: string;
  model: string;
  stems: string[];
  format: string | null;
  out_dir: string;
  existing: Existing;
  device: Device;
  /** Integrated loudness in LUFS for every stem; `null` keeps the level of the model. */
  target_lufs: number | null;
  /** Fraction of each model segment shared with the next; `null` uses the core default. */
  overlap: number | null;
  /** Extra runs on time-shifted input, averaged; 0 turns them off. */
  shifts: number;
  /** Do not write stems core finds nearly silent. */
  skip_silent: boolean;
  /** High- and low-pass per model stem; what they cut goes to the residual. */
  band_limits: BandLimit[];
  /** Models whose stems are averaged in place of `model`; `[]` runs `model` alone. */
  ensemble: EnsembleMember[];
  /** Rounds of Wiener filtering on the stems of spectral models; 0 turns it off. */
  wiener_iterations: number;
  /** Stem file names below `out_dir`; `null` uses the core default. */
  naming: string | null;
}

/** `vsplit_core::EnsembleMember`; the Tauri command scales the weights to add up to 1. */
export interface EnsembleMember {
  model: string;
  weight: number;
}

/** `vsplit_core::BandLimit`: filters for one model stem. */
export interface BandLimit {
  stem: string;
  highpass_hz?: number;
  lowpass_hz?: number;
}

/** Core's check of the filters, the same `separate_file` applies; fails with `invalid_parameter`. */
export const checkBandLimits = (limits: BandLimit[], stems: string[]) => invoke<void>("check_band_limits", { limits, stems });
export const checkNaming = (naming: string) => invoke<void>("check_naming", { naming });

/** Time, files and disk space of separating `input` with this choice, from the file header. */
export const estimate = (args: Omit<SeparateArgs, "out_dir" | "existing" | "target_lufs" | "skip_silent" | "band_limits" | "wiener_iterations" | "naming">) => invoke<Estimate>("estimate", { args });

/** Files a finished separation wrote, plus what the user should know about the run. */
/** `vsplit_core::StemLevel`: level of one written stem; `null` values mean silence. */
export interface StemLevel {
  stem: string;
  peak_dbfs: number | null;
  true_peak_dbtp: number | null;
  loudness_lufs: number | null;
  clipped_samples: number;
}

export interface Separated {
  outputs: string[];
  notes: string[];
  /** In the order of the audio files among `outputs`. */
  levels: StemLevel[];
  /** The outputs come from an earlier run; nothing was computed. */
  reused: boolean;
  /** Whether every model of the run allows commercial use; `null` where core does not know. */
  commercial_use?: boolean | null;
  /** The chosen GPU was not usable and the run fell back to the CPU. */
  fallback?: string;
  /** The part of the source a preview separated, in seconds. */
  excerpt?: { start_s: number; end_s: number };
  /** Pipeline outputs a later step consumed; the other outputs are final. */
  intermediates?: string[];
}

/** `vsplit_core::Phase`: what a running separation is doing. */
export type Phase =
  | { phase: "decode" }
  | { phase: "load_model" }
  | { phase: "separate"; block: number; blocks: number | null }
  | { phase: "write" };

/** Whole percents and the phase, sent whenever one of them changes. */
export interface Progress {
  percent: number;
  phase?: Phase;
  /** Running step of a pipeline. */
  stage?: Stage;
}

/** Step `current` (from 1) of `total`. */
export interface Stage {
  current: number;
  total: number;
}

/** `vsplit_core::Step`; `model` and `stems` only for `separate`. */
export interface Step {
  kind: string;
  input: string;
  model?: string;
  stems?: string[];
}

/** `vsplit_core::Pipeline`, passed back unchanged to `runPipeline`. */
export interface Pipeline {
  steps: Step[];
  keep_intermediates: boolean;
}

/** `vsplit_core::PipelinePlan`: the checked pipeline with every separate step's stems filled in. */
export interface PipelinePlan {
  pipeline: Pipeline;
  finals: string[];
  intermediates: string[];
}

/** A ready-made pipeline; it can start only when both lists are empty. */
export interface PipelineEntry {
  id: string;
  name: string;
  pipeline: Pipeline;
  missing_models: string[];
  unavailable_steps: string[];
}

export const listPipelines = () => invoke<PipelineEntry[]>("list_pipelines");

/** Checks a pipeline TOML file like the MCP tool `pipeline_validate`; rejects with an `ErrorReport`. */
export const validatePipeline = (path: string) => invoke<PipelinePlan>("validate_pipeline", { path });

export interface PipelineArgs {
  input: string;
  pipeline: Pipeline;
  format: string | null;
  out_dir: string;
  overwrite: boolean;
}

/** Runs every step of `args.pipeline` and keeps the intermediate tracks; cancelled like `separate`. */
export function runPipeline(args: PipelineArgs, onProgress: (progress: Progress) => void) {
  const channel = new Channel<Progress>();
  channel.onmessage = onProgress;
  return invoke<Separated>("run_pipeline", { args, onProgress: channel });
}

export function separate(args: SeparateArgs, onProgress: (progress: Progress) => void) {
  const channel = new Channel<Progress>();
  channel.onmessage = onProgress;
  return invoke<Separated>("separate", { args, onProgress: channel });
}

/** The loudest 30 s with all stems of `model` on `device` into `<out_dir>/preview/`; cancelled like `separate`. */
export function preview(args: Pick<SeparateArgs, "input" | "model" | "out_dir" | "device" | "target_lufs" | "overlap" | "wiener_iterations">, onProgress: (progress: Progress) => void) {
  const channel = new Channel<Progress>();
  channel.onmessage = onProgress;
  return invoke<Separated>("preview", { args, onProgress: channel });
}

/** Downloads and verifies `model`; `onProgress` only fires if the server sends a size. */
export function downloadModel(model: string, acceptLicense: boolean, onProgress: (percent: number) => void) {
  const channel = new Channel<number>();
  channel.onmessage = onProgress;
  return invoke<void>("download_model", { model, acceptLicense, onProgress: channel });
}

/** Installs a registry model from a local file after the SHA-256 check (core `ModelCache::import`). */
export const importModel = (model: string, path: string, acceptLicense: boolean) =>
  invoke<{ id: string; installed: boolean }>("import_model", { model, path, acceptLicense });

/** `false` if no separation of `input` is running any more. */
export const cancelSeparation = (input: string) => invoke<boolean>("cancel_separation", { input });

/** Holds or continues the running separation of `input`; `unknown_job` if none runs. */
export const pauseJob = (input: string) => invoke<void>("pause_job", { input });
export const resumeJob = (input: string) => invoke<void>("resume_job", { input });

export const openFolder = (path: string) => invoke<void>("open_folder", { path });

/** One earlier run of an output folder, read from its `<title>.vsplit.json` sidecar. */
export interface PastRun {
  sidecar: string;
  source: string;
  source_sha256: string;
  /** The main model first, then the other ensemble members. */
  models: string[];
  format: string;
  /** Seconds since the Unix epoch. */
  modified: number;
  stems: { stem: string; path: string; missing: boolean }[];
}

/** Newest run first; `skipped` counts unreadable sidecars. */
export interface RunList {
  runs: PastRun[];
  skipped: number;
}

/** Same core function as the MCP tool `list_runs`; `open` if the folder cannot be read. */
export const listRuns = (dir: string) => invoke<RunList>("list_runs", { dir });

/** The existing audio files of one run in `dir`, made playable (ADR-0022). */
export const openRun = (dir: string, sidecar: string) => invoke<string[]>("open_run", { dir, sidecar });

/** What "Alle trennen" asks for: every ready file with the same selection into one folder. */
export interface SeparateAllArgs extends Omit<SeparateArgs, "input"> {
  inputs: string[];
}

/** One file of a batch, as `separate_all` reports it. */
export interface BatchItem {
  input: string;
  state: "pending" | "running" | "done" | "failed" | "cancelled";
  percent: number;
  phase?: Phase;
  result?: Separated;
  error?: ErrorReport;
}

/** Separates all `inputs` one after another; `onUpdate` gets every entry while it runs. */
export function separateAll(args: SeparateAllArgs, onUpdate: (items: BatchItem[]) => void) {
  const channel = new Channel<BatchItem[]>();
  channel.onmessage = onUpdate;
  return invoke<BatchItem[]>("separate_all", { args, onUpdate: channel });
}

/** Runs the failed files among `inputs` of the batch in `out_dir` again; empty when none ran. */
export function retryFailed(args: SeparateAllArgs, onUpdate: (items: BatchItem[]) => void) {
  const channel = new Channel<BatchItem[]>();
  channel.onmessage = onUpdate;
  return invoke<BatchItem[]>("retry_failed", { args, onUpdate: channel });
}

/** Peak level per time slice (0..1) of a stem this app wrote; other files are refused. */
export interface StemWaveform {
  duration_s: number;
  peaks: number[];
}

export const stemWaveform = (path: string) => invoke<StemWaveform>("stem_waveform", { path });

/** `core::stereo_report` of a stem this app wrote; `correlation: null` is a silent channel. */
export interface StereoReport {
  correlation: number | null;
  mono_loss_db: number | null;
  notes: string[];
}

export const stemPhase = (path: string) => invoke<StereoReport>("stem_phase", { path });

/** `vsplit_core::AlignReport`: offset of a stem against its source; positive if the stem starts later. */
export interface AlignReport {
  offset_s: number | null;
  offset_frames: number | null;
  correlation: number | null;
  notes: string[];
}

/** `core::align_offset` of a written stem against the source of its run, up to 0.5 s. */
export const stemOffset = (source: string, path: string) => invoke<AlignReport>("stem_offset", { source, path });

/** `vsplit_core::ShiftOutcome`; `offset_frames` is negative when the copy was moved forward. */
export interface ShiftOutcome {
  path: string;
  offset_frames: number;
  level: StemLevel;
}

/** `core::shift_audio` of a written stem by its measured offset into `<stem>_aligned.wav`; `null` if already sample-exact. */
export const stemAlign = (source: string, path: string) => invoke<ShiftOutcome | null>("stem_align", { source, path });

/** `core::detect_clicks` of a stem this app wrote; `clicks` holds at most the first 1000 of `count`. */
export interface ClickReport {
  clicks: { time_s: number; strength_db: number }[];
  count: number;
}

export const stemClicks = (path: string) => invoke<ClickReport>("stem_clicks", { path });

/** Files `core::export_regions` wrote for one stem into `out_dir`, a sub-folder next to it. */
export interface Regions {
  out_dir: string;
  files: { path: string; start_s: number; end_s: number }[];
}

export const stemRegions = (path: string) => invoke<Regions>("stem_regions", { path });

/** `core::trim_silence` of a written stem into `<stem>_trimmed.wav` next to it; seconds cut per edge. */
export interface Trimmed {
  path: string;
  removed_start_s: number;
  removed_end_s: number;
  level: StemLevel;
}

export const stemTrim = (path: string) => invoke<Trimmed>("stem_trim", { path });

/** `core::fade_edges` of a written stem into `<stem>_faded.wav` next to it, 10 ms per edge. */
export const stemFade = (path: string) => invoke<{ path: string; level: StemLevel }>("stem_fade", { path });

/** `core::invert_polarity` of all channels of a written stem into `<stem>_inverted.wav` next to it. */
export const stemInvert = (path: string) => invoke<{ path: string; level: StemLevel }>("stem_invert", { path });

/** `core::remap_channels` (mono sum) of a written stereo stem into `<stem>_mono.wav` next to it. */
export const stemMono = (path: string) => invoke<{ path: string; level: StemLevel }>("stem_mono", { path });

export type ChannelMode = "swap" | "left_to_both" | "right_to_both";

/** `core::remap_channels` of a written stereo stem into `<stem>_<mode>.wav` next to it. */
export const stemChannels = (path: string, mode: ChannelMode) =>
  invoke<{ path: string; level: StemLevel }>("stem_channels", { path, mode });

/** `core::loudness_timeline` point; `null` for silence (at or under −70 LUFS) or a window still filling. */
export interface LoudnessPoint {
  time_s: number;
  momentary_lufs: number | null;
  short_term_lufs: number | null;
}

/** `core::loudness_timeline` of a written stem, one point a second. */
export interface LoudnessTimeline {
  duration_s: number;
  points: LoudnessPoint[];
}

export const stemLoudness = (path: string) => invoke<LoudnessTimeline>("stem_loudness", { path });

/** `core::band_energy` octave band; `energy_db` is its share of the whole stem, `null` if silent. */
export interface OctaveBand {
  low_hz: number;
  high_hz: number;
  energy_db: number | null;
}

/** `core::band_energy` of a written stem. */
export const stemBands = (path: string) => invoke<{ bands: OctaveBand[] }>("stem_bands", { path });

/** `core::activity_regions` time range in seconds. */
export interface Region {
  start_s: number;
  end_s: number;
}

/** `core::activity_regions` of a written stem with default options. */
export const stemActivity = (path: string) => invoke<Region[]>("stem_activity", { path });

/** `core::remove_dc` of a written stem into `<stem>_dc.wav` next to it. */
export const stemDc = (path: string) => invoke<{ path: string; level: StemLevel }>("stem_dc", { path });

/** `core::normalize_file` result; `gain_db` is the gain applied to every sample. */
export interface NormalizeOutcome {
  path: string;
  gain_db: number;
  level: StemLevel;
  notes: string[];
}

/** Exactly one target of `core::normalize_file`. */
export type NormalizeChoice = { peakDbfs: number } | { lufs: number };

/** `core::normalize_file` of a written stem into `<stem>_norm.wav`. */
export const stemNormalize = (path: string, target: NormalizeChoice) =>
  invoke<NormalizeOutcome>("stem_normalize", { path, ...target });

/** `core::compare_to_reference` of a written stem against a reference file; dB rounded to 0.01. */
export interface ReferenceComparison {
  sdr_db: number;
  si_sdr_db: number;
  frames_compared: number;
  notes: string[];
}

export const stemReference = (path: string, reference: string) => invoke<ReferenceComparison>("stem_reference", { path, reference });

/** `core::bleed_report` of two stems this app wrote; `windows` strongest first. */
export interface BleedReport {
  correlation: number | null;
  windows: { start_s: number; correlation: number }[];
}

export const stemBleed = (a: string, b: string) => invoke<BleedReport>("stem_bleed", { a, b });

/** What "Exportieren als …" asks for; `out_dir: null` is a sub-folder next to the stems. */
export interface ExportArgs {
  files: string[];
  format: string;
  sample_rate: number | null;
  out_dir: string | null;
}

/** Files an export wrote into `out_dir`, plus hints such as lost bandwidth. */
export interface Exported {
  out_dir: string;
  outputs: string[];
  notes: string[];
}

/** Converts stems this app wrote; existing files are never overwritten. */
export const exportOutputs = (args: ExportArgs) => invoke<Exported>("export_outputs", { args });

/** What "Kombinieren …" asks for; `out_dir: null` is the folder of the first stem. */
export interface MixArgs {
  inputs: { path: string; gain_db: number }[];
  format: string;
  name: string;
  out_dir: string | null;
}

/** The written mix with its levels; `notes` come from the core in English. */
export interface Mixed {
  out_dir: string;
  path: string;
  level: { peak_dbfs: number | null; clipped_samples: number };
  notes: string[];
}

/** Mixes stems this app wrote into one file; an existing file is never overwritten. */
export const mixOutputs = (args: MixArgs) => invoke<Mixed>("mix_outputs", { args });

/** `core::null_test` result; `residual_db` is relative to the source, `null` if zero. */
export interface NullReport {
  residual_db: number | null;
  residual_peak_dbfs: number | null;
  notes: string[];
}

/** Measures stems this app wrote against the source of their run. */
export const nullTestOutputs = (args: { original: string; stems: string[] }) => invoke<NullReport>("null_test_outputs", { args });
