# Architecture

## Goal

Local, fast stem splitter. AI agents use all functions natively over MCP. CLI and desktop UI are thin layers over the same library.

## Overview

```text
+-----------+   +-------------+   +--------------+
|  vsplit   |   |  MCP stdio  |   |  UI Tauri 2  |
|  (cli)    |   |  / HTTP     |   |  (ui/)       |
+-----+-----+   +------+------+   +------+-------+
      |                |                 |
      +----------------+-----------------+
                      |
            +---------v------------+
            |   vsplit-core        |
            | audio | dsp | models |
            | separate | jobs      |
            +---------+------------+
                      |
  ONNX Runtime (ort): CPU, opt. DirectML/CUDA
```

## Crates (Cargo workspace)

| Crate | Responsibility |
| --- | --- |
| `crates/core` (`vsplit-core`) | Domain types (Stem, ModelId, AudioBuffer, JobId), audio decode (symphonia), resampling (rubato), encode (WAV via hound, FLAC), STFT/iSTFT (realfft), model registry and download with SHA-256, inference (ort), chunking with overlap-add, job manager with progress, cancel, pause/resume, ETA and thread priority |
| `crates/mcp` (`vsplit-mcp`) | native MCP server (rmcp), stdio transport, optional Streamable HTTP on 127.0.0.1 |
| `crates/cli` (`vsplit`) | command line (clap) |
| `ui/` (`vsplit-ui`) | Tauri 2 app (React, Vite, Tailwind), frontend following the design system from ui-ux-pro-max; separate Cargo package outside the workspace (ADR-0018). Current state: file drop and file picker, queue with file header check, model and stem selection, separation with progress, remaining time and cancel (`Esc`), result list with stem preview over the asset protocol (ADR-0022) and "Ordner öffnen" |
| `tools/export` | Python scripts (uv) for ONNX exports of open models, not part of the runtime build |

## MCP tools (target picture)

| Tool | Purpose |
| --- | --- |
| `list_models` | models with stems, license, `commercial_use`, installed yes/no |
| `download_model` | download a model and verify its checksum |
| `import_model` | install a model from a local file (e.g. UMX-HQ after `tools/export`), checksum as for a download (ADR-0019) |
| `select_model` | set the default model |
| `list_stems` | available stems per model |
| `list_output_formats` | WAV (16/24/32f), FLAC, later MP3 |
| `recommend_preset` | goal (`instrumental`, `acapella`, `drums_only`, `four_stems`) to model, stems and a one-sentence reason (ADR-0014) |
| `estimate_job` | before the start: audio duration, estimated compute time (duration times the model's real-time factor, otherwise `unknown`), buffer and model RAM; same inputs as `separate_file`, compute time times `shifts + 1` and times 0.75/(1 − `overlap`); `compute_source` = `measured` (value from `benchmark_model` for `device`) or `reference` (value from `docs/models.md`); `output_files` and `output_bytes` (PCM size of the stems in the chosen format, an upper bound for FLAC); with `out_dir` also `free_bytes` of its drive and a `warning` if `output_bytes` exceed them; `separate_file` and `separate_all` fail with `insufficient_disk_space` before any compute when a known output size exceeds the free bytes (an unknown size never blocks); with `models` (2 to 8, as `separate_ensemble`) compute time and model RAM are the sum over the models, `unknown` if one is unknown, `reference` if one has no measured value |
| `benchmark_model` | measure a model's real-time factor on this machine: synthetic test signal (`seconds`, default 10, at most 60), optional `device`; returns `realtime_factor`, `elapsed_seconds`, the device actually used (with `note` on CPU fallback) and stores it per model and device in `benchmarks.json` in the model cache; CLI `vsplit models bench <id>` |
| `analyze_audio` | determine tempo (BPM 60–200) and key of a file locally without a model, each with `*_confidence` 0..1; silence or < 5 s → `unknown`; input in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit analyze <file>` |
| `stereo_report` | check the stereo phase of a file (e.g. a stem), streamed: `correlation` L/R (−1…1 over the whole file, `null` for a silent channel), `mono_loss_db` (energy of the mono sum relative to the channel mean: 0 for identical channels, ≈ −3 for uncorrelated ones, `null` for silence or cancellation), hints in `notes` for negative correlation or cancellation; mono file = two identical channels; input in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit stereo <file>` |
| `activity_regions` | time ranges with audible content of a file (typically a vocal stem: where singing happens), streamed without a model: RMS over all channels in windows (`window_s`, default 0.05 s) against `threshold_dbfs` (default −40), gaps under `min_gap_s` (default 0.5 s) merged, regions under `min_region_s` (default 0.25 s) discarded; returns `regions` `[{start_s, end_s}]` (empty for silence); input in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit regions <file>` |
| `export_regions` | write each region of `activity_regions` (same gate options), streamed, as its own file `<out_dir>/<name>_region_<nnn>` (e.g. vocal phrases as samples); margin `pad_s` (0–2 s, default 0.05) within the file, 5 ms fade in/out against clicks; format by default like the input; returns `files` `[{path, start_s, end_s}]` (empty for silence); more than 500 regions → `invalid_parameter`, existing target without `overwrite` → error, nothing written; input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit regions <file> --export <folder>` |
| `measure_levels` | levels of any file (input, finished mix), streamed without separation, with the same meters as `job_status.levels`: `peak_dbfs`, `true_peak_dbtp`, `rms_dbfs`, `loudness_lufs`, `loudness_range_lu` (loudness range LRA per EBU Tech 3342, 0.1 LU; `null` under 3 s; also in `job_status.levels`), `dc_offset_dbfs` (DC offset: largest magnitude of the channel mean, 0.1 dB; `null` for silence), `flat_peaks` (clipped peaks: ≥ 3 equal samples of one channel from −1 dBFS and ≥ 99 % of the peak value; also in `job_status.levels`) with a hint in `notes`, `leading_silence_s`/`trailing_silence_s` (silence before the first or after the last sample above −60 dBFS in any channel, 1 ms; equal to `duration_s` for silence), `channel_rms_dbfs` (RMS per channel, 0.1 dB, `null` for a silent channel; hint in `notes` for a silent channel or ≥ 10 dB difference), `noise_floor_dbfs` (10th percentile of the RMS of the 50 ms blocks without digital silence, 0.1 dB; hint in `notes` above −50 dBFS and ≥ 30 dB below the RMS), `hum_hz`/`hum_dbfs` (mains hum 50 or 60 Hz if the fundamental is ≥ 20 dB above the lines ± 5 Hz; Goertzel filter over 1 s Hann blocks; level from fundamental, 2nd and 3rd harmonic, 0.1 dB; `null` without hum and under 1 s; hint in `notes`), plus `duration_s`, `channels`, `sample_rate`; input in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit levels <file>` |
| `loudness_timeline` | loudness over time of a file, streamed without a model, K-weighting as in `measure_levels` (BS.1770): every `step_s` seconds (0.1–10, default 1) one point with momentary (400 ms window) and short-term loudness (3 s window, EBU Tech 3341) in LUFS to 0.1 LU; `null` for a window that is not yet full or silent (≤ −70 LUFS); under 400 ms or more than 10 000 points → `invalid_parameter`; input in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit loudness <file> [--step <s>]` (JSON) |
| `waveform_peaks` | waveform overview of a file, streamed without a model: `buckets` (1–10 000) equally long time slices with `min`/`max` over all channels (4 decimal places), plus `duration_s`; fewer frames than `buckets` → one entry per frame; input in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit waveform <file> --buckets N` (default 1000) |
| `detect_clicks` | find clicks and jumps in a file (typically a stem), streamed without a model: each sample step (first difference) over all channels against the median of the step magnitudes of its window (`window_ms`, 1–100, default 10 ms); if it lies `threshold_db` above it (6–60, default 20), it is a hit; hits closer than 20 ms form one click (time and strength of the strongest step); returns `count` (all) and `clicks` `[{time_s, strength_db}]` (at most the first 1 000); input in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit clicks <file>` |
| `align_offset` | find the time offset between two files (e.g. stem against original) without a model: mono sum of the first 30 s of each file, cross-correlation via FFT, search up to `max_offset_s` (0.001–2 s, default 0.5); returns `offset_s`/`offset_frames` (positive if `other` starts later), normalized `correlation` (−1…1, negative = polarity inverted) and `notes` (filled if `correlation` is below 0.5, i.e. no reliable offset); silent → `null`; differing sample rate → `invalid_parameter`; both inputs in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit align <reference> <file> [--max-offset <s>]` |
| `null_test` | null test without a model, streamed: measure original minus sum of the stems (1–64 files) to check edited, mixed or externally produced stems without listening; returns `residual_db` (energy of the residue relative to the original in dB, `null` for a silent original or an exactly zero residue), `residual_peak_dbfs` (`null` for zero residue), `windows` `[{start_s, residual_db}]` = the 10 loudest seconds of the residue (RMS in dBFS), descending, and `notes` (filled if the residue is louder than the original, e.g. a stem with inverted polarity); differing sample rate or channel count → `invalid_parameter`, shorter files padded with silence; all inputs in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit nulltest <original> <stem> ...` |
| `bleed_report` | measure bleed between two files (e.g. vocals and instrumental of a separation), streamed without a model: mono sum per file, Pearson correlation over the whole file (`correlation`, −1…1, `null` if one file is silent) and per window (`window_s`, 0.1–10 s, default 1); `windows` `[{start_s, correlation}]` = the 10 windows with the highest magnitude, descending, silent windows left out; differing sample rate → `invalid_parameter`, shorter file padded with silence; both inputs in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit bleed <a> <b> [--window <s>]` |
| `band_energy` | energy per octave band of a file (typically a stem), streamed without a model, to detect low-frequency bleed (e.g. bass rumble in vocals or drums) before `band_limits`: mono sum, Hann-windowed FFT (8192 points, 50 % overlap), power per octave band (centers 1 kHz · 2ⁿ, 31.25 Hz … 16 kHz, edges center/√2 and center·√2, upper edge at most Nyquist, bands from Nyquist on left out); `bands` `[{low_hz, high_hz, energy_db}]`, `energy_db` = share of the sum of all bands (together 0 dB), `null` for a silent band or silent file; input in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit bands <file>` |
| `spectral_cutoff` | effective bandwidth of a file (typically the source before separation), streamed without a model with the same mono Hann FFT as `band_energy`: `cutoff_hz` = highest frequency whose summed power is at most 60 dB below the loudest bin, rounded to 10 Hz, `null` for silence; `nyquist_hz`; `notes` filled if `cutoff_hz` is below 19 kHz (band-limited source, e.g. MP3 with a low bit rate or upsampled from 32 kHz; no separation can recover anything above it); input in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit cutoff <file>` |
| `mix_stems` | mix files (usually stems of a separation) with their own `gain_db` per file (−60…+12 dB), streamed, into one file `<out_dir>/<name>.<wav\|flac>`, e.g. karaoke with a quiet guide vocal; same sample rate and channel count required, shorter files are padded with silence; format by default like the first input; returns `path`, `level` (like `job_status.levels`) and `notes` on clipping; input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit mix <file>:<dB> ... -o <target>` |
| `mid_side` | split a stereo file without a model, streamed, into mono `<output_dir>/<name>_mid` = (L+R)/2 and `<name>_side` = (L−R)/2 (quick comparison with model separation; centered content like bass and kick also ends up in the mid); format by default like the input; returns `files`, `levels` (like `job_status.levels`, stems `mid`/`side`) and `notes` (identical channels, more than two channels); mono input → `invalid_parameter`; input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit midside <file> [-o <folder>]` |
| `remove_dc` | remove the DC offset of a file: subtract the mean per channel in two streamed passes (first measure, then write), to `<out_dir>/<name>.<wav\|flac>`; format by default like the input; returns `path`, `removed_dbfs` per channel (0.1 dB, `null` for 0), `level` of the copy (like `job_status.levels`) and `notes` (no DC offset → samples unchanged); input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit dc <input> -o <target>` |
| `fade_edges` | linear fade in and out at the edges: gain 0 → 1 over the first `fade_in_ms`, 1 → 0 over the last `fade_out_ms` (each 0…60 000, default 10); first and last sample 0, sample-accurate in between, both 0 → unchanged copy; fades together longer than the file → `invalid_parameter`, no file; streamed in two passes (length, then writing) to `<out_dir>/<name>.<wav\|flac>`, `name` by default `<input>_faded`; returns `path` and `level` of the copy; input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit fade <input> --in <ms> --out-ms <ms> -o <target>` |
| `normalize_file` | bring a finished file (stem export, `mix_stems` result) to a target with one gain, without a new separation: exactly one of `peak_dbfs` (highest sample, −60…0) or `lufs` (integrated loudness per ITU-R BS.1770-4 like `measure_levels`, −70…0); no limiting, if the loudness target drives samples above 0 dBFS, `notes` names the resulting peak; silence or no loudness (under 400 ms) → `invalid_parameter`, no file; streamed in two passes (measure, then write) to `<out_dir>/<name>.<wav\|flac>`, `name` by default `<input>_normalized`; returns `path`, `gain_db`, `level` of the copy and `notes`; input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit normalize <input> (--peak <dBFS> \| --lufs <LUFS>) -o <target>` |
| `convert_audio` | convert a finished file without a new separation to another sample rate (`sample_rate` 8 000…192 000, default like the input) and/or another format, e.g. 44.1 kHz/`wav16` for CD or 48 kHz/`wav24` for video; same rate → samples unchanged, only the format changes; other rate → FFT resampler (rubato), streamed, length = duration · new rate; downsampling below the measured bandwidth (`spectral_cutoff`) → hint in `notes`; rate out of range → `invalid_parameter`, no file; to `<out_dir>/<name>.<wav\|flac>`, `name` by default `<input>_<sample_rate>`, format by default like the input; returns `path`, `sample_rate`, `level` of the copy and `notes`; input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit convert <file> [--rate <hz>] [--format <f>] -o <target>` |
| `compare_to_reference` | rate a stem (`estimate`) against a reference recording of the same source (`reference`, e.g. separately recorded vocals or a track of an open test set), for instance to compare models or presets: streamed without a model, SDR (gain errors count) and SI-SDR (Le Roux et al. 2019) overall and per channel to 0.01 dB, plus `frames_compared` and `notes`; same sample rate and channel count required, otherwise `invalid_parameter`; different length → only the shorter one compared, hint in `notes`; silent reference → `invalid_parameter`; both files in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit compare <stem> <reference>` (JSON) |
| `invert_polarity` | invert the polarity of a file (each sample becomes −x), e.g. if a stem cancels with the original (`align_offset` reports negative correlation, `stereo_report` negative channel correlation); optionally only channel `channel` (0 = left, 1 = right); streamed, length and sample rate stay, to `<out_dir>/<name>.<wav\|flac>`, `name` by default `<input>_inverted`; returns `path` and `level` of the copy (like `job_status.levels`); channel outside the channel count → `invalid_parameter`; input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit invert <input> [--channel <i>] -o <target>` |
| `remap_channels` | rearrange the channels of a stereo file, e.g. after a silent channel in `measure_levels`: `left_to_both`/`right_to_both` copies one channel to both sides, `swap` swaps left and right, `mono_sum` writes the mean of both channels as one channel; streamed, length and sample rate stay, to `<out_dir>/<name>.<wav\|flac>`, `name` by default `<input>_<mode>`; returns `path` and `level` of the copy (like `job_status.levels`); mono or more than two channels → `invalid_parameter`; input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit channels <input> <mode> -o <target>` |
| `shift_audio` | shift a file by `offset_ms` (−10000…10000, shorter than the file), length stays the same: positive → silence at the front, end trimmed; negative → start trimmed, silence at the end; 0 → samples unchanged; streamed in two passes (length, then writing) to `<out_dir>/<name>.<wav\|flac>`, `name` by default `<input>_shifted`; returns `path`, `offset_frames` and `level` of the copy (like `job_status.levels`); offset typically from `align_offset` (`offset_ms` = −1000 · `offset_s`); input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit shift <input> <ms> -o <target>` |
| `trim_silence` | cut off silence at the start and end: keeps everything from the first to the last sample above `threshold_dbfs` (−120…0, default −60 like `leading_silence_s`, any channel) plus a `pad_ms` (0…1000, default 10) margin on both sides; file without silent edges → samples unchanged; pure silence → `invalid_parameter`, no file; streamed in two passes (find edges, then write) to `<out_dir>/<name>.<wav\|flac>`, `name` by default `<input>_trimmed`; returns `path`, `removed_start_s`, `removed_end_s` and `level` of the copy; afterwards no longer sample-aligned with the original, `shift_audio` with `offset_ms` = 1000 · `removed_start_s` restores the alignment; input and output in `VSPLIT_ALLOWED_DIRS`; CLI `vsplit trim <input> -o <target>` |
| `separate_preview` | job for an excerpt (`start_s` or `start: "loudest"`, `duration_s`, default 15 s; the reply names the `start_s` used) with one or more models (`models`) to compare them before the full run; storage see "Preview" |
| `separate_file` | start a job: input file, output folder, optional `preset`, model, stems, format, `max_memory_mb`, `priority`, `threads`, `device` (`cpu`, `directml`, `cuda`; fallback to CPU with a hint in `notes`, see `docs/gpu.md`), returns `job_id` |
| `separate_ensemble` | like `separate_file`, but with `models` (at least two) and optional `weights` (per model, sum 1, otherwise equal): each model separates each block in turn, the stems are averaged with the weights; only stems that all models provide (`invalid_parameter` names the common stems); sidecar lists all models with SHA-256 and weight |
| `job_status` | status, progress (0..1), `eta_s`, `rtf`, `phase` while running (`decode`, `load_model`, `separate` with `block`/`blocks`, `write`), output files, `peak_memory_mb`, hints (`notes`), error |
| `wait_job` | waits for the end of a job and sends MCP progress notifications meanwhile (ADR-0013) |
| `cancel_job` | cancel a running job |
| `pause_job`, `resume_job` | pause and resume a job, progress is kept (ADR-0012) |
| `batch_submit` | many files (files, folders, patterns like `songs/*.mp3`, M3U/M3U8) with the same settings into one output folder; returns `batch_id` and report, see "Batch processing" |
| `batch_status`, `batch_cancel`, `batch_retry_failed` | report (counters per state, per file state, outputs, error, `job_id`), cancel all open entries, requeue failed ones |
| `doctor` | self-check: CPU extensions, RAM, ONNX providers (`cpu`, `directml`, `cuda` with `available` = the runtime supports it, `enabled` = vsplit is built with the feature), model cache (`installed`, `missing`, `checksum_mismatch` against the SHA-256 in the manifest), write permissions for cache and permitted folders, plus `advice` |
| `verify_stems` | null test: residual level (`residual_db`, peak level in dBFS) of original minus sum of the stems |
| `pipeline_validate`, `pipeline_run` | check a multi-stage pipeline (TOML text or JSON object) or start it as a job, see "Pipelines" |

Errors are structured: tool errors return `{code, message, hint}` as `structuredContent` (`isError`), a failed job returns the same object in the `error` field of `job_status`. `code` is the variant name of `vsplit_core::Error` in snake_case (e.g. `out_of_memory`, `empty_audio`, `unsupported_format`), `hint` the recommended action.

Progress is also sent as MCP progress notifications via `wait_job`. Input and output paths must lie in `VSPLIT_ALLOWED_DIRS` (ADR-0013).

## Cost: compute only

There are no quotas for duration, number of stems or number of files, and only one output quality (no preview variant). The only "price" of a run is compute time and memory; `estimate_job` estimates both before the start from the file header and the real-time factor: preferably the one measured on this machine with `benchmark_model`, otherwise the one on the reference hardware in `docs/models.md`. The values are explicitly estimates (field `note`).

## Presets and advanced parameters

For a usable result, `separate_file` needs only the input file, output folder and `preset` (ADR-0014). Everything else is optional:

| Parameter | Effect |
| --- | --- |
| `model` | a different model than the preset's or the default model; different quality, speed, license |
| `stems` | which stems are written; `residual` adds original minus the written stems |
| `format` | `wav16`, `wav24`, `wav32f`, `flac`; if omitted, lossless with the bit depth of the source |
| `overwrite` | replace existing stem files instead of aborting with an error |
| `max_memory_mb` | upper limit of the audio buffers; smaller means shorter blocks and more crossfades, not worse separation (ADR-0011) |
| `priority` | `below_normal` keeps the machine responsive, `normal` finishes faster (ADR-0012) |
| `threads` | upper limit of inference threads; fewer threads leave cores free for other work |
| `band_limits` | high-pass and/or low-pass per model stem against bleed; what the filter removes ends up in `residual` |
| `reuse` | return existing stems of an earlier run instead of recomputing, if its sidecar names the same source (`source_sha256`), the same models (SHA-256) and settings and every stem file is unchanged (SHA-256 per file in `files` of the sidecar); the model is then neither loaded nor downloaded |
| `overlap` | share of each model segment that it shares with the next, 0 to 0.9 (default 0.25, otherwise `invalid_parameter`); more smooths audible segment boundaries and costs compute time (factor 0.75/(1 − `overlap`), 0.5 about 1.5×, 0.9 about 7.5×); recorded in the sidecar |

Overlap of the model segments (`overlap`): each segment is faded in and out linearly, each over the overlap length; beyond half an overlap the ramps meet in the middle (triangle). The weighted segments are added and divided by the sum of the weights. Up to 0.5 this sum is exactly 1 everywhere, so the default 0.25 stays bit-identical to the earlier fixed quarter; above that each sample averages over up to 1/(1 − `overlap`) model runs. The blocks in which the file is streamed overlap independently of this by a fixed quarter, so that the STFT edges disappear in the crossfade.

Band filter (`band_limits`): 2nd-order Butterworth (bilinear transform per the "Audio EQ Cookbook"), applied forwards and backwards per block before `residual` is computed. The zero-phase variant was chosen instead of a causal filter because a phase shift in the passband would otherwise end up as a difference in `residual` (about −17 dB at 10× the cutoff frequency); compared with a linear-phase FIR it needs no delay compensation and hardly any compute time. The transients at the block edges fall into the crossfade; the sum of all outputs remains the original in any case, because `residual` is computed from the filtered stems. Due to the forward and backward pass, the cutoff frequency is at −6 dB and the slope 24 dB/octave.

## Preview (`separate_preview`)

The excerpt is written once as `<name>_preview.wav` (bit depth of the source) into the output folder; each model separates it with `separate_file` into the subfolder `<output>/<model-id>/`. The stems of different models have the same names there (`<name>_preview_vocals.wav` etc.) and can be compared directly, e.g. with `verify_stems` or the quality harness. An excerpt beyond the end of the file ends at the end of the file. With `start: "loudest"` (`core::loudest_excerpt`) the excerpt starts where the mean short-term loudness (power average of the 3 s values on a 1 s grid, coarser only beyond 10 000 s) over its length is highest, the earliest on a tie; a file no longer than the excerpt starts at 0 s. This decodes the file once more before the job starts. The app always previews the loudest 30 s and names the range in the result title. Quality and model are the same as in the full run; only the length is shorter.

Compute time: it grows with the length of the excerpt, not with the length of the file, and in whole model segments (Spleeter: about 12 s, overlapping by a quarter). 5 s and 10 s therefore cost almost the same; measured (release, synthetic mix): 15 s excerpt 1.1 s, 30 s excerpt 2.7 s compute time.

Deviations from a full run (ignored test `spleeter_preview_scales_with_length_and_matches_the_full_run_on_its_grid`, error energy relative to the full-run stem):

- If the excerpt starts at 0 s, its segments lie on the same grid as in the full run: the result is bit-identical up to about 4 s before the end of the excerpt. In the last seconds the model lacks the context behind the cut (measured −16 dB to −2.5 dB in the last 3 s).
- If the excerpt starts later, the segment boundaries fall differently. On the synthetic test mix (harmonic tone plus bass, no real voice) the whole excerpt deviated by about −2 dB, up to 0 dB at the edge. The model is uncertain with such material and reacts strongly to the context; with real music the deviation is probably smaller, but it is not measured (no copyrighted test files in the repo).
- Consequence: the preview is suitable for comparing models with each other (all see the same excerpt), not as an exact extract of the later full run.

## Batch processing (`batch_submit`, `vsplit batch`)

Each file is its own job in the job manager; an error only affects its entry. After every change the queue is stored as `vsplit-batch.json` in the output folder (replaced via a temporary file) and is at the same time the JSON report. If the same output folder is opened again, finished and failed entries remain; running and cancelled ones become open again and run again, new inputs are appended at the end.

File names are determined by the naming scheme relative to the output folder with `{title}` (file name of the source without extension), `{stem}` and `{ext}`; default `{title}/{stem}.{ext}`, the sidecar lies next to the stems. `{title}` and `{stem}` are mandatory so that nothing overlaps; paths that leave the output folder are rejected. Existing files are never overwritten in a batch: the entry then fails. If a run was killed exactly between renaming two stems, the same entry therefore fails on resume because of the already existing stem and must be cleaned up by hand.

Parallelism: the CLI takes `--jobs` (default 1). Each concurrent file loads its own model and up to `max_memory_mb` of audio buffers (default 2 GiB), and inference uses all cores anyway; more than 1 only pays off with a lot of RAM. The MCP server shares its single job worker with `separate_file`, so batches run there one after another.

## Pipelines (`pipeline_validate`, `pipeline_run`)

A pipeline is a list of steps (TOML or JSON, ADR-0017). Each step reads a named track (`input`, default `mix` = input file) and adds its output tracks: `separate` (model, optional `stems`, otherwise all stems of the model) provides the stem names, `lead_backing` provides `lead` and `backing`, `dereverb` provides `dry` and `reverb`. Track names are unique; a second step of the same kind on a different input is therefore a validation error.

```toml
keep_intermediates = false

[[steps]]
kind = "separate"
model = "spleeter-2stems"

[[steps]]
kind = "lead_backing"
input = "vocals"

[[steps]]
kind = "dereverb"
input = "lead"
```

The final tracks (no later stage reads them) are written, with `keep_intermediates` all tracks, each as `<title>_<track>.<ext>`, plus `<title>.vsplit-pipeline.json` with the resolved pipeline, SHA-256 of the source and the models, and the format; the run can be repeated from it. An error in a step ends the job with `pipeline_step` and names the number and kind of the step; nothing is written then. `lead_backing` and `dereverb` have no model yet and fail with `step_unavailable` until the maintainer approves models and licenses. The pipeline holds the whole song and all tracks in memory (no block processing yet as in `separate_file`).

## Data flow of `separate_file`

Block by block (ADR-0011): the source is read packet by packet and sent through steps 1 to 5 in overlapping blocks (length from `max_memory_mb`); finished sections go straight into `<name>.part` and are renamed at the end. Running out of memory in the model leads to a restart with half the block length (`Outcome::notes`); `peak_memory_mb` estimates the audio buffers.

1. Decode to f32, stereo, original sample rate.
2. Resample to the model sample rate (usually 44.1 kHz).
3. Split into overlapping segments; per segment STFT (if the model is spectral), inference, iSTFT, overlap-add.
4. Optional stem combination, conversion back with `match_source` (sample rate, channel count and length of the source), encode, write.
5. Optional stem `residual`: original minus the sum of the other stems, so that all stems together give the original (`residual`, null test with `verify_stems`).
6. Sidecar `<source>.vsplit.json` (`RunInfo`): vsplit version, model with SHA-256, `license`, `commercial_use` and `license_note` of the model (also per ensemble member), stems, format, SHA-256 of the source file. `Outcome`/`job_status` report `commercial_use` (false if any model of the run forbids commercial use) so agents can warn before stems are passed on; older sidecars without the license fields stay readable and reusable.

Output: the default format follows the bit depth of the source (`OutputFormat::matching`: up to 16 bit → WAV 16, up to 24 bit or lossy → WAV 24, above → WAV 32 float). Title, artist, album, date, track number and genre from the source (`decode_source`) are written into the stems as RIFF INFO or Vorbis comment. `output_info` returns sample rate, channels, format and a warning if the source has energy above the model's `bandwidth_hz`.

Feasibility of high-band blending (not decided): above the model bandwidth, the original high band (high-pass from `bandwidth_hz`) could be added to the instrumental or "rest" stem. Technically simple (take the STFT bins above the limit from the mix), but hi-hats and the voice's sibilants then end up in the same stem; this would only be clean with a full-band model. Decision open, separate ticket if needed.

## Security: MCP over HTTP

The default is stdio; HTTP is off. `vsplit-mcp --http <port>` instead starts Streamable HTTP at `http://127.0.0.1:<port>/mcp` (port `0` picks a free port, the address is on the first line of stderr).

- Bind address fixed to `127.0.0.1`, only the port is configurable; `serve_http` refuses any non-loopback address.
- The `Host` header must be `localhost`, `127.0.0.1` or `::1` (protection against DNS rebinding).
- Requests with an `Origin` header (web pages in the browser) are rejected with 403; agents do not send one.
- No authentication: any local process on the machine can call the tools. File access stays restricted to `VSPLIT_ALLOWED_DIRS` (ADR-0013); on multi-user machines use stdio.
- All HTTP sessions share the process's model selection and job queue.

## Quality

- TDD, unit tests per module, integration tests with short synthetic signals (sine + noise); no copyrighted test files in the repo.
- Quality harness (ADR-0010): SDR/SI-SDR per stem on synthetic test mixes, JSON report with real-time factor, configurable regression threshold (`VSPLIT_MIN_SDR`); CI job `quality` is non-blocking.
- Model tests that need downloads run behind `--features model-tests` or `#[ignore]`.
- `cargo clippy -D warnings`, `cargo fmt`, editorconfig-checker, markdownlint, Trivy.

## Decisions

See `docs/adr/`.
