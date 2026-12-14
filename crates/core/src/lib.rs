//! Core library of the vocal splitter: audio IO, models, separation and jobs.

mod activity;
mod align;
mod analyze;
mod audio;
mod band;
mod band_energy;
mod batch;
mod benchmark;
mod bleed;
mod clicks;
mod convert;
mod convert_audio;
mod dc;
mod device;
mod disk_space;
mod doctor;
mod domain;
mod download;
mod encode;
mod ensemble;
mod error;
mod fade;
mod flat_peaks;
mod job;
mod levels;
mod loudness;
mod loudness_timeline;
mod mid_side;
mod mix;
mod network;
mod normalize;
mod output;
mod pipeline;
mod preset;
mod preview;
mod priority;
mod quality;
mod registry;
mod remap;
mod run_info;
mod runs;
mod segment;
mod separate;
mod shift;
mod stereo;
mod stft;
mod trim;
mod true_peak;
mod verify;
mod waveform;

pub use activity::{ActivityOptions, Region, RegionFile, activity_regions, export_regions};
pub use align::{ALIGN_MAX_OFFSET_S, AlignReport, align_offset};
pub use analyze::{Analysis, analyze, analyze_audio};
pub use audio::{Decoded, audio_duration, decode, decode_source};
pub use band::{BandLimit, check_band_limits};
pub use band_energy::{Band, BandEnergy, Cutoff, band_energy, spectral_cutoff};
pub use batch::{
    AUDIO_EXTENSIONS, BATCH_FILE, Batch, BatchEntry, BatchReport, DEFAULT_BATCH_NAMING, EntryState,
    Runner, collect_inputs,
};
pub use benchmark::{
    Benchmark, DEFAULT_BENCHMARK_SECONDS, MAX_BENCHMARK_SECONDS, benchmark_model, benchmark_with,
    measured_realtime_factor,
};
pub use bleed::{BleedReport, BleedWindow, bleed_report};
pub use clicks::{Click, ClickOptions, ClickReport, detect_clicks};
pub use convert::{match_source, remix, resample};
pub use convert_audio::{ConvertOutcome, MAX_CONVERT_RATE, MIN_CONVERT_RATE, convert_audio};
pub use dc::{DcOutcome, remove_dc};
pub use device::{CPU_FALLBACK_NOTE, Device};
pub use disk_space::{check_disk_space, free_bytes};
pub use doctor::{Cpu, DirCheck, DoctorReport, ModelCheck, Provider, doctor};
pub use domain::{AudioBuffer, JobId, ModelId, OutputFormat, SampleRate, Stem, Tags};
pub use download::{CACHE_DIR_ENV, ModelCache, ModelState};
pub use encode::{DEFAULT_NAMING, list_output_formats, validate_naming, write_stem};
pub use ensemble::{
    EnsembleMember, average_backends, check_ensemble, common_stems, ensemble_members,
};
pub use error::{Error, ErrorReport, Result};
pub use fade::{FADE_MAX_MS, FadeOutcome, fade_edges};
pub use job::{
    Backend, ComputeSource, DEFAULT_MEMORY_MB, DEFAULT_OVERLAP, Headroom, JobEstimate, JobManager,
    JobState, JobStatus, MAX_OVERLAP, MAX_SHIFT_SECONDS, MAX_SHIFTS, MAX_WIENER_ITERATIONS,
    MIN_TARGET_LUFS, Outcome, OutputEstimate, REUSED_NOTE, SILENT_RMS_DBFS, SeparateRequest,
    StemLevel, check_overlap, check_shifts, check_target_lufs, check_wiener_iterations,
    estimate_ensemble, estimate_job, estimate_outputs, find_reusable, separate_file,
    separate_file_recorded, separate_file_with,
};
pub use levels::{FileLevels, measure_levels};
pub use loudness_timeline::{
    Excerpt, LoudnessPoint, LoudnessTimeline, loudest_excerpt, loudness_timeline,
};
pub use mid_side::{MidSideOutcome, mid_side};
pub use mix::{MAX_MIX_INPUTS, MIX_GAIN_DB, MixInput, MixOutcome, mix_stems};
pub use network::{NetworkPolicy, OFFLINE_ENV};
pub use normalize::{NormalizeOutcome, NormalizeTarget, normalize_file};
pub use output::{OutputInfo, output_info};
pub use pipeline::{
    MIX, Pipeline, PipelineEntry, PipelinePlan, PipelineRequest, PipelineRunInfo, Step, StepRunner,
    builtin_pipelines, run_pipeline, run_pipeline_with, run_step,
};
pub use preset::{Hardware, Preset, Recommendation, recommend};
pub use preview::{
    DEFAULT_PREVIEW_SECONDS, PreviewRequest, Run, separate_preview, separate_preview_with,
};
pub use priority::Priority;
pub use quality::{
    CaseReport, ChannelComparison, QualityReport, ReferenceComparison, StemScore,
    compare_to_reference, evaluate_separation, sdr, si_sdr, write_test_mixes,
};
pub use registry::{
    Estimate, ModelFilter, ModelInfo, Registry, find_models, list_models, model_info,
};
pub use remap::{ChannelMode, RemapOutcome, invert_polarity, remap_channels};
pub use run_info::{EnsembleInfo, Licensing, RunInfo, StemFile};
pub use runs::{PastRun, RunList, RunStem, list_runs};
pub use segment::{CancellationToken, Phase};
pub use separate::{Separator, separate};
pub use shift::{SHIFT_MAX_OFFSET_MS, ShiftOutcome, shift_audio};
pub use stereo::{StereoReport, stereo_report};
pub use stft::{StftParams, istft, stft};
pub use trim::{TrimOutcome, trim_silence};
pub use verify::{NullReport, NullWindow, null_test, peak_dbfs, residual, verify_stems};
pub use waveform::{Peak, Waveform, waveform_peaks};

/// Version of the vsplit crates.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
