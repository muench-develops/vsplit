use std::io::Write;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use vsplit_core::{
    ActivityOptions, BATCH_FILE, BandLimit, Batch, CancellationToken, ChannelMode, ClickOptions,
    DEFAULT_BATCH_NAMING, DEFAULT_BENCHMARK_SECONDS, DEFAULT_OVERLAP, Device, DoctorReport,
    EntryState, Error, Headroom, JobManager, MixInput, ModelCache, ModelId, ModelInfo, ModelState,
    NetworkPolicy, NormalizeTarget, OutputFormat, Phase, Priority, Registry, Runner,
    SeparateRequest, Stem, activity_regions, align_offset, analyze_audio, band_energy,
    benchmark_model, bleed_report, check_band_limits, check_ensemble, check_overlap, check_shifts,
    check_target_lufs, collect_inputs, common_stems, compare_to_reference, convert_audio,
    detect_clicks, doctor, ensemble_members, export_regions, fade_edges, invert_polarity,
    list_output_formats, list_runs, loudness_timeline, measure_levels, mid_side, mix_stems,
    normalize_file, null_test, remap_channels, remove_dc, separate_file, shift_audio,
    spectral_cutoff, stereo_report, trim_silence, waveform_peaks,
};

const AFTER_HELP: &str = concat!(
    "Exit codes: 0 success, 1 the command failed (see stderr), 2 invalid arguments.\n",
    "Environment: VSPLIT_CACHE_DIR (model cache), VSPLIT_OFFLINE=1 (no downloads)."
);

/// Splits audio files into stems (vocals, instrumental, drums, ...) with local models.
#[derive(Parser)]
#[command(
    name = "vsplit",
    version,
    after_help = AFTER_HELP
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Split an audio file (WAV, FLAC, MP3, AAC/M4A, OGG) into stems.
    Separate(SeparateArgs),
    /// Split many files: a folder, a pattern such as "songs/*.mp3" or an M3U playlist.
    Batch(BatchArgs),
    /// List or download models.
    #[command(subcommand)]
    Models(Models),
    /// List the output formats.
    Formats,
    /// List earlier separations in an output folder and its sub-folders, newest first.
    Runs { dir: PathBuf },
    /// Check CPU, RAM, ONNX Runtime providers, model cache and write access.
    Doctor(DoctorArgs),
    /// Detect tempo (BPM) and key of an audio file; prints JSON.
    Analyze { input: PathBuf },
    /// Check stereo phase correlation and mono compatibility of an audio file; prints JSON.
    Stereo { input: PathBuf },
    /// List time ranges with audible content (e.g. where a vocal stem is sung); prints JSON.
    Regions {
        input: PathBuf,
        /// Write each region to <dir>/<name>_region_<nnn> instead; prints the written files.
        #[arg(long, value_name = "DIR")]
        export: Option<PathBuf>,
        /// Replace existing files when exporting.
        #[arg(long)]
        overwrite: bool,
    },
    /// Measure peak, true peak, RMS and loudness (LUFS) of an audio file; prints JSON.
    Levels { input: PathBuf },
    /// Find short clicks and jumps in an audio file (e.g. a stem); prints JSON.
    Clicks { input: PathBuf },
    /// Energy per octave band of an audio file (e.g. bass rumble in a stem); prints JSON.
    Bands { input: PathBuf },
    /// Effective bandwidth of an audio file (e.g. a low bit rate MP3 source); prints JSON.
    Cutoff { input: PathBuf },
    /// Correlate two stems (mono sums) over the file and per window to measure bleed; prints JSON.
    Bleed {
        a: PathBuf,
        b: PathBuf,
        /// Window length in seconds (0.1 to 10).
        #[arg(long, default_value_t = 1.0)]
        window: f64,
    },
    /// Score a stem against a reference recording with SDR and SI-SDR; prints JSON.
    Compare { stem: PathBuf, reference: PathBuf },
    /// Null test: what is left of the original after subtracting the sum of the stems; prints JSON.
    Nulltest {
        original: PathBuf,
        /// 1 to 64 stem files.
        #[arg(required = true, num_args = 1..)]
        stems: Vec<PathBuf>,
    },
    /// Find the time offset of a file against a reference (cross-correlation); prints JSON.
    Align {
        reference: PathBuf,
        other: PathBuf,
        /// Largest offset to search in seconds (0.001 to 2).
        #[arg(long, default_value_t = 0.5)]
        max_offset: f64,
    },
    /// Min/max waveform overview of an audio file in equal time slices; prints JSON.
    Waveform {
        input: PathBuf,
        /// Number of time slices, 1 to 10000.
        #[arg(long, default_value_t = 1000)]
        buckets: usize,
    },
    /// Momentary and short-term loudness over time in LUFS; prints JSON.
    Loudness {
        input: PathBuf,
        /// Seconds between two points, 0.1 to 10.
        #[arg(long, default_value_t = 1.0)]
        step: f64,
    },
    /// Mix files (e.g. stems) into one, each with its own gain; prints the written file.
    Mix(MixArgs),
    /// Split a stereo file without a model into mono mid (L+R)/2 and side (L-R)/2; prints the written files.
    Midside(MidSideArgs),
    /// Remove the DC offset (mean of every channel); prints the written file.
    Dc(DcArgs),
    /// Shift a file in time by a fixed offset, keeping its length; prints the written file.
    Shift(ShiftArgs),
    /// Copy one channel to both sides, swap them or sum to mono; prints the written file.
    Channels(ChannelsArgs),
    /// Cut the silence at the start and end; prints the written file.
    Trim(TrimArgs),
    /// Invert the polarity of all channels or one; prints the written file.
    Invert(InvertArgs),
    /// Fade in at the start and out at the end; prints the written file.
    Fade(FadeArgs),
    /// Bring a file to a peak or loudness target; prints the written file and any notes.
    Normalize(NormalizeArgs),
    /// Convert a file to another sample rate and/or format; prints the written file and any notes.
    Convert(ConvertArgs),
}

#[derive(Args)]
struct ConvertArgs {
    input: PathBuf,
    /// Sample rate of the copy in Hz, 8000..=192000; default: the rate of the input.
    #[arg(long)]
    rate: Option<u32>,
    /// File to write.
    #[arg(short, long)]
    out: PathBuf,
    /// One of `vsplit formats`; default: the bit depth of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct NormalizeArgs {
    input: PathBuf,
    /// Target for the highest sample in dBFS, -60..=0.
    #[arg(
        long,
        allow_negative_numbers = true,
        required_unless_present = "lufs",
        conflicts_with = "lufs"
    )]
    peak: Option<f64>,
    /// Target for the integrated loudness in LUFS, -70..=0.
    #[arg(long, allow_negative_numbers = true)]
    lufs: Option<f64>,
    /// File to write.
    #[arg(short, long)]
    out: PathBuf,
    /// One of `vsplit formats`; default: the bit depth of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct FadeArgs {
    input: PathBuf,
    /// Milliseconds of the linear fade in, 0..=60000.
    #[arg(long = "in", default_value_t = 10.0)]
    fade_in_ms: f64,
    /// Milliseconds of the linear fade out, 0..=60000.
    #[arg(long = "out-ms", default_value_t = 10.0)]
    fade_out_ms: f64,
    /// File to write.
    #[arg(short, long)]
    out: PathBuf,
    /// One of `vsplit formats`; default: the bit depth of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct InvertArgs {
    input: PathBuf,
    /// Only this channel (0 = left, 1 = right); default: all.
    #[arg(long)]
    channel: Option<usize>,
    /// File to write.
    #[arg(short, long)]
    out: PathBuf,
    /// One of `vsplit formats`; default: the bit depth of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct TrimArgs {
    input: PathBuf,
    /// Samples at or below this level count as silence, -120..=0.
    #[arg(long, default_value_t = -60.0, allow_negative_numbers = true)]
    threshold_dbfs: f64,
    /// Milliseconds of the silent edge to keep on both sides, 0..=1000.
    #[arg(long, default_value_t = 10.0)]
    pad_ms: f64,
    /// File to write.
    #[arg(short, long)]
    out: PathBuf,
    /// One of `vsplit formats`; default: the bit depth of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct ChannelsArgs {
    input: PathBuf,
    /// left_to_both, right_to_both, swap or mono_sum.
    #[arg(value_parser = parse::<ChannelMode>)]
    mode: ChannelMode,
    /// File to write.
    #[arg(short, long)]
    out: PathBuf,
    /// One of `vsplit formats`; default: the bit depth of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct ShiftArgs {
    input: PathBuf,
    /// Offset in milliseconds, -10000..=10000; positive delays the audio.
    #[arg(allow_negative_numbers = true)]
    offset_ms: f64,
    /// File to write.
    #[arg(short, long)]
    out: PathBuf,
    /// One of `vsplit formats`; default: the bit depth of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct DcArgs {
    input: PathBuf,
    /// File to write.
    #[arg(short, long)]
    out: PathBuf,
    /// One of `vsplit formats`; default: the bit depth of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct MidSideArgs {
    input: PathBuf,
    /// Directory for <name>_mid and <name>_side; default: next to the input.
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// One of `vsplit formats`; default: the bit depth of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace existing files.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct MixArgs {
    /// Files as <file>:<gain dB> from -60 to 12, e.g. song_vocals.wav:-15; without a gain 0 dB.
    #[arg(required = true, value_parser = parse_mix_input)]
    inputs: Vec<MixInput>,
    /// File to write; same sample rate and channels as the inputs, shorter ones padded with silence.
    #[arg(short, long)]
    out: PathBuf,
    /// One of `vsplit formats`; default: the bit depth of the first input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Replace an existing file.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct DoctorArgs {
    /// Output directory whose write access to check.
    #[arg(long, default_value = ".")]
    out: PathBuf,
    /// Print the report as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct SeparateArgs {
    input: PathBuf,
    #[command(flatten)]
    settings: Settings,
    /// Replace existing stem files.
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
#[command(after_help = concat!(
    "The queue is saved as vsplit-batch.json in --out after every file; running the same ",
    "command again resumes only the unfinished files. Prints a JSON report to stdout ",
    "and exits with 1 if a file failed."
))]
struct BatchArgs {
    /// Folder (its audio files), pattern such as "songs/*.mp3", or M3U/M3U8 playlist.
    source: PathBuf,
    #[command(flatten)]
    settings: Settings,
    /// File names below --out with {title} (input file name), {stem} and {ext}; existing files are never overwritten.
    #[arg(long, default_value = DEFAULT_BATCH_NAMING)]
    naming: String,
    /// Files separated at the same time. Each holds its own model and up to 2 GiB of audio buffers in memory, so raise it only with plenty of RAM.
    #[arg(long, default_value = "1")]
    jobs: NonZeroUsize,
}

#[derive(Args)]
struct Settings {
    /// Model id from `vsplit models list`; default: the registry default. Give it more than once to average the stems of several models (ensemble).
    #[arg(long)]
    model: Vec<String>,
    /// Comma-separated weight per --model for an ensemble, adding up to 1; default: equal weights.
    #[arg(long, value_delimiter = ',')]
    weights: Option<Vec<f32>>,
    /// Comma-separated stems, e.g. vocals,instrumental or vocals,residual; default: every stem of the model.
    #[arg(long, value_delimiter = ',', value_parser = parse::<Stem>)]
    stems: Option<Vec<Stem>>,
    /// One of `vsplit formats`; default: the bit depth of the source.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    format: Option<OutputFormat>,
    /// Directory for the stems, created if missing.
    #[arg(long, default_value = ".")]
    out: PathBuf,
    /// Write the selected stems summed into one file, e.g. --stems drums,bass,other for everything but the vocals.
    #[arg(long)]
    combine: bool,
    /// cpu, directml or cuda; a GPU that is not compiled in or not usable falls back to the CPU.
    #[arg(long, value_parser = parse::<Device>, default_value = "cpu")]
    device: Device,
    /// off writes stems as they are and reports clipping; normalize lowers all stems by one factor so the loudest peak stays at -0.1 dBFS.
    #[arg(long, value_parser = parse::<Headroom>, default_value = "off")]
    headroom: Headroom,
    /// Extra model runs per block on the input delayed by up to 0.5 s, averaged for slightly cleaner stems; 0 to 8, each one adds the time of a full run.
    #[arg(long, default_value_t = 0)]
    shifts: u32,
    /// Rounds of multichannel Wiener filtering on the stems of spectral models (umx-hq, spleeter-2stems), 0 to 3; cleaner separation at some more compute.
    #[arg(long, default_value_t = 0)]
    wiener_iterations: u32,
    /// Fraction of each model segment shared with the next, 0 to 0.9; more smooths audible seams at more compute (0.5 takes about 1.5x, 0.9 about 7.5x the time).
    #[arg(long, default_value_t = DEFAULT_OVERLAP)]
    overlap: f32,
    /// Leave out stems with an RMS below -60 dBFS, e.g. drums of a song without drums.
    #[arg(long)]
    skip_silent: bool,
    /// Bring each stem on its own to this loudness in LUFS (-40 to 0, e.g. -14), without
    /// pushing a peak above -0.1 dBFS; the stems then no longer add up to the original.
    #[arg(long, allow_hyphen_values = true)]
    target_lufs: Option<f64>,
    /// Comma-separated stem=Hz, e.g. vocals=120: cut crosstalk below that frequency; what is cut goes to the residual.
    #[arg(long, value_delimiter = ',', value_parser = parse_cutoff)]
    highpass: Vec<(Stem, f32)>,
    /// Comma-separated stem=Hz, e.g. bass=300: cut crosstalk above that frequency; what is cut goes to the residual.
    #[arg(long, value_delimiter = ',', value_parser = parse_cutoff)]
    lowpass: Vec<(Stem, f32)>,
    /// Keep the stems of an earlier run with the same file, model and settings if none of them changed, instead of computing them again.
    #[arg(long)]
    reuse: bool,
}

impl Settings {
    /// Request for `input` with these settings or their defaults; creates the output directory.
    fn request(self, input: PathBuf, registry: &Registry) -> Result<SeparateRequest, String> {
        check_shifts(self.shifts).map_err(explain)?;
        check_overlap(self.overlap).map_err(explain)?;
        check_target_lufs(self.target_lufs, self.headroom).map_err(explain)?;
        let mut models = self
            .model
            .iter()
            .map(|id| ModelId::new(id))
            .collect::<Result<Vec<_>, _>>()
            .map_err(explain)?;
        if models.is_empty() {
            models.push(registry.default_model().id.clone());
        }
        let model = models[0].clone();
        let ensemble = if models.len() > 1 || self.weights.is_some() {
            ensemble_members(models, self.weights).map_err(explain)?
        } else {
            Vec::new()
        };
        let stems = match (self.stems, ensemble.is_empty()) {
            (Some(stems), _) => stems,
            (None, true) => find(registry, &model)?.stems.clone(),
            (None, false) => common_stems(&ensemble, registry).map_err(explain)?,
        };
        if !ensemble.is_empty() {
            check_ensemble(&ensemble, &stems, registry).map_err(explain)?;
        }
        let band_limits = band_limits(&self.highpass, &self.lowpass);
        check_band_limits(&band_limits, &stems).map_err(explain)?;
        std::fs::create_dir_all(&self.out)
            .map_err(|e| format!("cannot create {}: {e}", self.out.display()))?;
        Ok(SeparateRequest {
            input,
            model,
            stems,
            format: self.format,
            out_dir: self.out,
            overwrite: false,
            max_memory_mb: None,
            priority: Priority::default(),
            threads: None,
            naming: None,
            combine: self.combine,
            device: self.device,
            headroom: self.headroom,
            shifts: self.shifts,
            wiener_iterations: self.wiener_iterations,
            overlap: Some(self.overlap),
            ensemble,
            skip_silent: self.skip_silent,
            band_limits,
            reuse: self.reuse,
            target_lufs: self.target_lufs,
        })
    }
}

#[derive(Subcommand)]
enum Models {
    /// List all known models with stems, license and install state.
    List,
    /// Download a model into the cache and verify its SHA-256.
    Download {
        model: String,
        /// Accept the license of a model with research-only or restricted weights (see list --details).
        #[arg(long)]
        accept_license: bool,
    },
    /// Install a model from a local file (e.g. umx-hq exported with tools/export) after checking its SHA-256.
    Import {
        model: String,
        file: PathBuf,
        /// Accept the license of a model with research-only or restricted weights (see list --details).
        #[arg(long)]
        accept_license: bool,
    },
    /// Measure the model's real-time factor on this machine with a synthetic signal; estimates use it afterwards.
    Bench {
        model: String,
        /// cpu, directml or cuda; a GPU that is not usable falls back to the CPU.
        #[arg(long, value_parser = parse::<Device>, default_value = "cpu")]
        device: Device,
        /// Length of the test signal in seconds, at most 60.
        #[arg(long, default_value_t = DEFAULT_BENCHMARK_SECONDS)]
        seconds: f64,
    },
}

fn main() -> ExitCode {
    let Some(root) = ModelCache::default_root() else {
        eprintln!("vsplit: no cache directory found; set VSPLIT_CACHE_DIR");
        return ExitCode::FAILURE;
    };
    let cache = ModelCache::new(root).with_policy(&NetworkPolicy::from_env());
    let registry = Registry::builtin().prefer_installed(&cache);
    match run(Cli::parse().command, &registry, &cache) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vsplit: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command, registry: &Registry, cache: &ModelCache) -> Result<(), String> {
    match command {
        Command::Separate(args) => separate(args, registry, cache),
        Command::Batch(args) => batch(args, registry, cache),
        Command::Models(Models::List) => {
            list_models(registry, cache);
            Ok(())
        }
        Command::Models(Models::Download {
            model,
            accept_license,
        }) => download(&model, accept_license, registry, cache),
        Command::Models(Models::Import {
            model,
            file,
            accept_license,
        }) => {
            let id = ModelId::new(&model).map_err(explain)?;
            let info = find(registry, &id)?;
            info.check_license(accept_license).map_err(explain)?;
            let dir = cache.import(info, &file).map_err(explain)?;
            println!("{}", dir.display());
            Ok(())
        }
        Command::Models(Models::Bench {
            model,
            device,
            seconds,
        }) => {
            let id = ModelId::new(&model).map_err(explain)?;
            let result = benchmark_model(find(registry, &id)?, cache, device, seconds);
            println!("{}", to_json(&result.map_err(explain)?));
            Ok(())
        }
        Command::Doctor(args) => {
            let report = doctor(registry, cache, &[args.out]);
            if args.json {
                println!("{}", to_json(&report));
            } else {
                print_doctor(&report);
            }
            Ok(())
        }
        Command::Analyze { input } => {
            println!("{}", to_json(&analyze_audio(&input).map_err(explain)?));
            Ok(())
        }
        Command::Stereo { input } => {
            println!("{}", to_json(&stereo_report(&input).map_err(explain)?));
            Ok(())
        }
        Command::Levels { input } => {
            println!("{}", to_json(&measure_levels(&input).map_err(explain)?));
            Ok(())
        }
        Command::Bands { input } => {
            println!("{}", to_json(&band_energy(&input).map_err(explain)?));
            Ok(())
        }
        Command::Cutoff { input } => {
            println!("{}", to_json(&spectral_cutoff(&input).map_err(explain)?));
            Ok(())
        }
        Command::Clicks { input } => {
            let report = detect_clicks(&input, &ClickOptions::default()).map_err(explain)?;
            println!("{}", to_json(&report));
            Ok(())
        }
        Command::Bleed { a, b, window } => {
            println!(
                "{}",
                to_json(&bleed_report(&a, &b, window).map_err(explain)?)
            );
            Ok(())
        }
        Command::Compare { stem, reference } => {
            println!(
                "{}",
                to_json(&compare_to_reference(&stem, &reference).map_err(explain)?)
            );
            Ok(())
        }
        Command::Nulltest { original, stems } => {
            println!(
                "{}",
                to_json(&null_test(&original, &stems).map_err(explain)?)
            );
            Ok(())
        }
        Command::Align {
            reference,
            other,
            max_offset,
        } => {
            println!(
                "{}",
                to_json(&align_offset(&reference, &other, max_offset).map_err(explain)?)
            );
            Ok(())
        }
        Command::Waveform { input, buckets } => {
            println!(
                "{}",
                to_json(&waveform_peaks(&input, buckets).map_err(explain)?)
            );
            Ok(())
        }
        Command::Loudness { input, step } => {
            println!(
                "{}",
                to_json(&loudness_timeline(&input, step).map_err(explain)?)
            );
            Ok(())
        }
        Command::Mix(args) => {
            let mix =
                mix_stems(&args.inputs, &args.out, args.format, args.overwrite).map_err(explain)?;
            for note in &mix.notes {
                eprintln!("note: {note}");
            }
            println!("{}", mix.path.display());
            Ok(())
        }
        Command::Midside(args) => {
            let out = args
                .out
                .unwrap_or_else(|| args.input.parent().unwrap_or(Path::new("")).to_owned());
            let split =
                mid_side(&args.input, &out, args.format, args.overwrite).map_err(explain)?;
            for note in &split.notes {
                eprintln!("note: {note}");
            }
            for file in &split.files {
                println!("{}", file.display());
            }
            Ok(())
        }
        Command::Fade(args) => {
            let outcome = fade_edges(
                &args.input,
                args.fade_in_ms,
                args.fade_out_ms,
                &args.out,
                args.format,
                args.overwrite,
            )
            .map_err(explain)?;
            println!("{}", outcome.path.display());
            Ok(())
        }
        Command::Convert(args) => {
            let outcome = convert_audio(
                &args.input,
                &args.out,
                args.rate,
                args.format,
                args.overwrite,
            )
            .map_err(explain)?;
            println!("{}", outcome.path.display());
            for note in &outcome.notes {
                eprintln!("note: {note}");
            }
            Ok(())
        }
        Command::Normalize(args) => {
            let target = args
                .peak
                .map(NormalizeTarget::PeakDbfs)
                .or(args.lufs.map(NormalizeTarget::Lufs))
                .expect("clap requires --peak or --lufs");
            let outcome =
                normalize_file(&args.input, &args.out, target, args.format, args.overwrite)
                    .map_err(explain)?;
            println!("{}", outcome.path.display());
            for note in &outcome.notes {
                eprintln!("note: {note}");
            }
            Ok(())
        }
        Command::Invert(args) => {
            let outcome = invert_polarity(
                &args.input,
                args.channel,
                &args.out,
                args.format,
                args.overwrite,
            )
            .map_err(explain)?;
            println!("{}", outcome.path.display());
            Ok(())
        }
        Command::Channels(args) => {
            let outcome = remap_channels(
                &args.input,
                args.mode,
                &args.out,
                args.format,
                args.overwrite,
            )
            .map_err(explain)?;
            println!("{}", outcome.path.display());
            Ok(())
        }
        Command::Trim(args) => {
            let outcome = trim_silence(
                &args.input,
                args.threshold_dbfs,
                args.pad_ms,
                &args.out,
                args.format,
                args.overwrite,
            )
            .map_err(explain)?;
            println!("{}", outcome.path.display());
            Ok(())
        }
        Command::Shift(args) => {
            let outcome = shift_audio(
                &args.input,
                args.offset_ms,
                &args.out,
                args.format,
                args.overwrite,
            )
            .map_err(explain)?;
            println!("{}", outcome.path.display());
            Ok(())
        }
        Command::Dc(args) => {
            let outcome =
                remove_dc(&args.input, &args.out, args.format, args.overwrite).map_err(explain)?;
            for note in &outcome.notes {
                eprintln!("note: {note}");
            }
            println!("{}", outcome.path.display());
            Ok(())
        }
        Command::Regions {
            input,
            export: None,
            ..
        } => {
            let regions = activity_regions(&input, &ActivityOptions::default()).map_err(explain)?;
            println!("{}", to_json(&serde_json::json!({ "regions": regions })));
            Ok(())
        }
        Command::Regions {
            input,
            export: Some(out_dir),
            overwrite,
        } => {
            let options = ActivityOptions::default();
            let files = export_regions(&input, &out_dir, &options, 0.05, None, overwrite)
                .map_err(explain)?;
            for file in files {
                println!("{}", file.path.display());
            }
            Ok(())
        }
        Command::Formats => {
            for format in list_output_formats() {
                println!("{}", name(format));
            }
            Ok(())
        }
        Command::Runs { dir } => {
            for run in list_runs(&dir).map_err(explain)?.runs {
                let models: Vec<String> = run.models.iter().map(ToString::to_string).collect();
                let stems: Vec<String> = run
                    .stems
                    .iter()
                    .map(|s| match s.missing {
                        true => format!("{} (missing)", s.stem),
                        false => s.stem.clone(),
                    })
                    .collect();
                println!(
                    "{}	{}	{}	{}	{}	{}",
                    utc(run.modified),
                    run.source,
                    models.join(","),
                    name(&run.format),
                    stems.join(","),
                    run.sidecar.display()
                );
            }
            Ok(())
        }
    }
}

/// Prints one written file per line to stdout.
fn separate(args: SeparateArgs, registry: &Registry, cache: &ModelCache) -> Result<(), String> {
    let request = SeparateRequest {
        overwrite: args.overwrite,
        ..args.settings.request(args.input, registry)?
    };
    let cancel = CancellationToken::new();
    let outcome = separate_file(&request, registry, cache, &cancel, &mut |p| {
        eprint!("\r{}", progress_line(p * 100.0, cancel.phase()));
        let _ = std::io::stderr().flush();
    });
    eprintln!();
    let outcome = outcome.map_err(explain)?;
    for note in &outcome.notes {
        eprintln!("note: {note}");
    }
    for level in &outcome.levels {
        let values: Vec<String> = [
            level.loudness_lufs.map(|v| format!("{v:.1} LUFS")),
            level.true_peak_dbtp.map(|v| format!("{v:+.1} dBTP")),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !values.is_empty() {
            eprintln!("{}: {}", level.stem, values.join(", "));
        }
    }
    for path in outcome.outputs {
        println!("{}", path.display());
    }
    Ok(())
}

/// Prints the JSON report to stdout; fails if a file failed.
fn batch(args: BatchArgs, registry: &Registry, cache: &ModelCache) -> Result<(), String> {
    let inputs = collect_inputs(&args.source).map_err(explain)?;
    let request = SeparateRequest {
        naming: Some(args.naming),
        ..args.settings.request(PathBuf::new(), registry)?
    };
    let runner: Runner = {
        let (registry, cache) = (registry.clone(), cache.clone());
        Arc::new(move |req, cancel, progress| {
            separate_file(req, &registry, &cache, cancel, progress)
        })
    };
    let batch = Batch::open(request, &inputs, runner).map_err(explain)?;
    let jobs = JobManager::new(args.jobs.get());
    batch.submit(&jobs);
    let report = loop {
        let report = batch.report();
        let open = |state| report.counts.get(&state).copied().unwrap_or(0);
        let finished = report.entries.len() - open(EntryState::Pending) - open(EntryState::Running);
        show_progress(finished as f32 * 100.0 / report.entries.len().max(1) as f32);
        if report.is_finished() {
            break report;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    eprintln!();
    println!("{}", to_json(&report));
    match report.counts.get(&EntryState::Failed) {
        Some(failed) => Err(format!(
            "{failed} of {} files failed; see {BATCH_FILE}",
            report.entries.len()
        )),
        None => Ok(()),
    }
}

fn list_models(registry: &Registry, cache: &ModelCache) {
    let default = &registry.default_model().id;
    for model in registry.models() {
        let mut stems: Vec<_> = model.stems.iter().map(|s| s.as_str().to_owned()).collect();
        stems.extend(
            model
                .stem_aliases()
                .into_iter()
                .map(|(alias, stem)| format!("{}={}", alias.as_str(), stem.as_str())),
        );
        let installed = if cache.is_installed(model) {
            "installed"
        } else {
            "not installed"
        };
        let mark = if &model.id == default {
            " (default)"
        } else {
            ""
        };
        println!(
            "{}{mark}\t{}\t{}\t{installed}",
            model.id,
            stems.join(","),
            model.license
        );
    }
}

/// Prints the model directory to stdout.
fn download(
    model: &str,
    accept_license: bool,
    registry: &Registry,
    cache: &ModelCache,
) -> Result<(), String> {
    let id = ModelId::new(model).map_err(explain)?;
    let info = find(registry, &id)?;
    info.check_license(accept_license).map_err(explain)?;
    let dir = cache
        .install(info, |done, total| {
            if let Some(total) = total.filter(|&t| t > 0) {
                show_progress(done as f32 * 100.0 / total as f32);
            }
        })
        .map_err(explain)?;
    eprintln!();
    println!("{}", dir.display());
    Ok(())
}

fn print_doctor(report: &DoctorReport) {
    let cpu = &report.cpu;
    println!("vsplit {}", report.vsplit_version);
    println!(
        "cpu: {}, {} cores, {}",
        cpu.arch,
        cpu.cores,
        cpu.features.join(" ")
    );
    println!("memory: {} MB", report.memory_mb);
    for provider in &report.providers {
        let state = match (provider.enabled, provider.available) {
            (true, _) => "in use",
            (false, true) => "supported by ONNX Runtime, not used yet",
            (false, false) => "not available",
        };
        println!("provider {}: {state}", provider.name);
    }
    for model in &report.models {
        let state = match model.state {
            ModelState::Installed => "installed",
            ModelState::Missing => "not installed",
            ModelState::ChecksumMismatch => "checksum mismatch",
        };
        println!("model {}: {state}", model.id);
    }
    for dir in &report.dirs {
        match &dir.problem {
            None => println!("folder {}: writable", dir.path.display()),
            Some(problem) => println!("folder {}: not writable ({problem})", dir.path.display()),
        }
    }
    for advice in &report.advice {
        println!("advice: {advice}");
    }
}

/// The error with what to do about it, for stderr.
fn explain(e: Error) -> String {
    format!(
        "{e}
hint: {}",
        e.hint()
    )
}

fn to_json(value: &impl Serialize) -> String {
    serde_json::to_string_pretty(value).expect("plain data always serializes")
}

fn find<'a>(registry: &'a Registry, id: &ModelId) -> Result<&'a ModelInfo, String> {
    registry
        .get(id)
        .ok_or_else(|| explain(Error::UnknownModel(id.clone())))
}

/// Percentage and phase, padded so a shorter phase overwrites a longer one.
fn progress_line(percent: f32, phase: Option<Phase>) -> String {
    let phase = phase.map(|p| p.to_string()).unwrap_or_default();
    format!("{percent:5.1} %  {phase:<28}")
}

/// Overwrites one stderr line, so the percentage stays out of piped stdout.
fn show_progress(percent: f32) {
    eprint!("\r{percent:5.1} %");
    let _ = std::io::stderr().flush();
}

/// `<file>:<gain dB>`, or a plain file at 0 dB; the gain is split off at the last colon,
/// so drive letters stay part of the path.
fn parse_mix_input(s: &str) -> Result<MixInput, String> {
    let (path, gain_db) = match s.rsplit_once(':') {
        Some((path, gain)) => match gain.parse() {
            Ok(gain) => (path, gain),
            Err(_) => (s, 0.0),
        },
        None => (s, 0.0),
    };
    Ok(MixInput {
        path: path.into(),
        gain_db,
    })
}

/// Parses a value by its serde name, e.g. "vocals" or "flac".
fn parse_cutoff(s: &str) -> Result<(Stem, f32), String> {
    let (stem, hz) = s
        .split_once('=')
        .ok_or_else(|| format!("expected stem=Hz, got {s:?}"))?;
    let hz = hz.parse().map_err(|_| format!("not a frequency: {hz:?}"))?;
    Ok((parse(stem)?, hz))
}

/// One limit per stem named in `highpass` or `lowpass`; a stem given twice in one of them
/// yields two limits, which [`check_band_limits`] rejects.
fn band_limits(highpass: &[(Stem, f32)], lowpass: &[(Stem, f32)]) -> Vec<BandLimit> {
    let mut limits: Vec<BandLimit> = highpass
        .iter()
        .map(|&(stem, hz)| BandLimit {
            stem,
            highpass_hz: Some(hz),
            lowpass_hz: None,
        })
        .collect();
    for &(stem, hz) in lowpass {
        match limits
            .iter_mut()
            .find(|l| l.stem == stem && l.lowpass_hz.is_none())
        {
            Some(limit) => limit.lowpass_hz = Some(hz),
            None => limits.push(BandLimit {
                stem,
                highpass_hz: None,
                lowpass_hz: Some(hz),
            }),
        }
    }
    limits
}

fn parse<T: DeserializeOwned>(s: &str) -> Result<T, String> {
    serde_json::from_value(Value::String(s.to_owned())).map_err(|_| format!("unknown value {s:?}"))
}

/// `YYYY-MM-DD HH:MM UTC` for seconds since the Unix epoch (proleptic Gregorian).
fn utc(secs: u64) -> String {
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Days to civil date after Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (hour, minute) = (rest / 3_600, rest % 3_600 / 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

fn name(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(s)) => s,
        _ => unreachable!("unit enum variants serialize to strings"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_line_names_the_phase_and_pads_over_longer_ones() {
        let phase = Phase::Separate {
            block: 2,
            blocks: Some(5),
        };
        assert_eq!(
            progress_line(42.0, Some(phase)),
            " 42.0 %  separating block 2 of 5     "
        );
        assert_eq!(progress_line(0.0, None).trim_end(), "  0.0 %");
    }

    #[test]
    fn mix_inputs_split_the_gain_off_at_the_last_colon() {
        let input = |path: &str, gain_db| MixInput {
            path: path.into(),
            gain_db,
        };
        assert_eq!(
            parse_mix_input(r"C:\a.wav:-15"),
            Ok(input(r"C:\a.wav", -15.0))
        );
        assert_eq!(parse_mix_input(r"C:\a.wav"), Ok(input(r"C:\a.wav", 0.0)));
        assert_eq!(parse_mix_input("b.wav:6"), Ok(input("b.wav", 6.0)));
    }

    #[test]
    fn highpass_and_lowpass_of_one_stem_become_one_limit() {
        let limits = band_limits(
            &[parse_cutoff("vocals=120").unwrap()],
            &[(Stem::Bass, 300.0), (Stem::Vocals, 8_000.0)],
        );

        assert_eq!(
            limits,
            [
                BandLimit {
                    stem: Stem::Vocals,
                    highpass_hz: Some(120.0),
                    lowpass_hz: Some(8_000.0),
                },
                BandLimit {
                    stem: Stem::Bass,
                    highpass_hz: None,
                    lowpass_hz: Some(300.0),
                },
            ]
        );
        assert!(parse_cutoff("vocals").is_err());
        assert!(parse_cutoff("vocals=loud").is_err());
    }
}
