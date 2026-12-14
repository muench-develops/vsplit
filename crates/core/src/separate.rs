//! Source separation with spectral mask models.
//!
//! Spleeter 2-stems (ONNX export of sherpa-onnx) has one model per stem; input `x` and
//! output `y` are float32 tensors of shape `(2 channels, splits, 512 frames, 1024 bins)`.
//! Open-Unmix UMX-HQ (exported by tools/export/umx_hq.py) is one model; input `mix` has
//! shape `(1, 2 channels, 2049 bins, frames)`, output `stems` `(4, 1, 2, 2049, frames)` in
//! the stem order of the manifest. Inputs hold STFT magnitudes of the mix, outputs the
//! magnitude estimates of the stems; these become power ratio masks applied to the complex
//! mix spectrum.
//!
//! HT-Demucs (exported by tools/export/htdemucs.py) works on waveforms: input `mix` has
//! shape `(1, 2, DEMUCS_SEGMENT)`, output `stems` `(1, stems, 2, DEMUCS_SEGMENT)`; the
//! model's own STFT branch is part of the graph.

use std::path::Path;
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use realfft::num_complex::{Complex32, Complex64};

use crate::convert::{match_source, remix, resample};
use crate::device::{self, Device};
use crate::domain::{AudioBuffer, ModelId, SampleRate, Stem};
use crate::error::{Error, Result};
use crate::priority::{Priority, Threads};
use crate::registry::ModelInfo;
use crate::segment::{CancellationToken, Segmentation, Stems, overlap_add_all};
use crate::stft::{StftParams, istft, stft};
use crate::verify::residual;

const SPLIT: usize = 512;
const BINS: usize = 1024;
const EPS: f32 = 1e-10;
const CHANNELS: usize = 2;

// shortcut: each model family's files and tensor layout are fixed here by id (three families now); move them into the manifest before adding a fourth.
const VOCALS_ONNX: &str = "sherpa-onnx-spleeter-2stems-fp16/vocals.fp16.onnx";
const ACCOMPANIMENT_ONNX: &str = "sherpa-onnx-spleeter-2stems-fp16/accompaniment.fp16.onnx";
/// HT-Demucs training segment, 39/5 s at 44.1 kHz (demucs, MIT); the exported graph has
/// this fixed input length.
const DEMUCS_SEGMENT: usize = 343_980;

/// Spectrogram of one channel: frames of complex bins.
type Spectrogram = Vec<Vec<Complex32>>;

/// Model input/output layout `(channel, frame, bin)` shared by all families.
#[derive(Debug, Clone, Copy)]
struct Layout {
    /// Lowest STFT bins the model sees; higher bins go to the last stem.
    bins: usize,
    /// The frame count is zero-padded to a multiple of this.
    frame_multiple: usize,
}

const SPLEETER: Layout = Layout {
    bins: BINS,
    frame_multiple: SPLIT,
};
const UMX: Layout = Layout {
    bins: 2049,
    frame_multiple: 1,
};

#[derive(Debug, Clone, Copy)]
enum Family {
    Spleeter,
    Umx,
    Demucs,
}

impl Family {
    fn of(id: &ModelId) -> Option<Self> {
        match id.as_str() {
            "spleeter-2stems" => Some(Self::Spleeter),
            "umx-hq" => Some(Self::Umx),
            "htdemucs" | "htdemucs-6s" => Some(Self::Demucs),
            _ => None,
        }
    }

    fn files(self, id: &ModelId) -> Vec<String> {
        match self {
            Self::Spleeter => vec![VOCALS_ONNX.into(), ACCOMPANIMENT_ONNX.into()],
            // The name ModelCache::import gives a model without URL.
            Self::Umx | Self::Demucs => vec![format!("{id}.onnx")],
        }
    }

    /// Tensor layout of the spectral families.
    fn layout(self) -> Layout {
        match self {
            Self::Spleeter => SPLEETER,
            Self::Umx => UMX,
            Self::Demucs => unreachable!("waveform models have no spectral layout"),
        }
    }
}

/// A loaded separation model, ready for [`separate`].
pub struct Separator {
    info: ModelInfo,
    /// `None` for the waveform family, which brings its own STFT.
    params: Option<StftParams>,
    family: Family,
    sessions: Vec<Session>,
    fallback: Option<String>,
    wiener_iterations: u32,
}

impl Separator {
    /// Loads the ONNX files of an installed `model` from its cache directory `dir`.
    pub fn load(model: &ModelInfo, dir: &Path) -> Result<Self> {
        Self::load_with(model, dir, Priority::default(), None, Device::default())
    }

    /// [`load`](Self::load) with the inference threads at `priority` and at most
    /// `threads` of them; `None` lets ONNX Runtime pick one per core. A `device` that
    /// cannot be used falls back to the CPU, see [`fallback`](Self::fallback).
    pub fn load_with(
        model: &ModelInfo,
        dir: &Path,
        priority: Priority,
        threads: Option<usize>,
        device: Device,
    ) -> Result<Self> {
        let unsupported = || Error::UnsupportedModel(model.id.clone());
        let family = Family::of(&model.id).ok_or_else(unsupported)?;
        let params = match family {
            Family::Demucs => None,
            _ => Some(model.stft.ok_or_else(unsupported)?),
        };
        let env = environment()?;
        // More threads than cores only add overhead; 0 lets ONNX Runtime pick.
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = threads.map_or(0, |n| n.min(cores));
        let session = |file: &str| {
            let (builder, fallback) =
                device::register(Session::builder(env).map_err(inference)?, device);
            builder
                .with_intra_threads(threads)
                .map_err(inference)?
                .with_thread_manager(Threads(priority))
                .map_err(inference)?
                .commit_from_file(dir.join(file))
                .map(|session| (session, fallback))
                .map_err(inference)
        };
        let mut sessions = Vec::new();
        let mut fallback = None;
        for file in family.files(&model.id) {
            let (s, f) = session(&file)?;
            sessions.push(s);
            fallback = fallback.or(f);
        }
        Ok(Self {
            info: model.clone(),
            params,
            family,
            sessions,
            fallback,
            wiener_iterations: 0,
        })
    }

    /// Refines the stems of a spectral model with this many rounds of multichannel Wiener
    /// filtering, see [`check_wiener_iterations`](crate::check_wiener_iterations).
    pub fn with_wiener_iterations(self, wiener_iterations: u32) -> Self {
        Self {
            wiener_iterations,
            ..self
        }
    }

    /// Why the requested device could not be used, if the model runs on the CPU instead.
    pub fn fallback(&self) -> Option<&str> {
        self.fallback.as_deref()
    }

    /// Runs the model on magnitudes laid out `(channel, frame, bin)` and returns one
    /// estimate per manifest stem in the same layout.
    fn estimate(&mut self, magnitudes: Vec<f32>) -> Result<Vec<Vec<f32>>> {
        let bins = self.family.layout().bins;
        let frames = magnitudes.len() / (CHANNELS * bins);
        match self.family {
            Family::Spleeter => {
                let shape = [CHANNELS, frames / SPLIT, SPLIT, bins];
                self.sessions
                    .iter_mut()
                    .map(|session| run(session, &shape, magnitudes.clone(), 1))
                    .collect()
            }
            Family::Umx => {
                let stems = self.info.stems.len();
                let input = swap_frames_and_bins(&magnitudes, frames, bins);
                let output = run(
                    &mut self.sessions[0],
                    &[1, CHANNELS, bins, frames],
                    input,
                    stems,
                )?;
                Ok(output
                    .chunks(CHANNELS * bins * frames)
                    .map(|stem| swap_frames_and_bins(stem, bins, frames))
                    .collect())
            }
            Family::Demucs => unreachable!("waveform models run through `waveforms`"),
        }
    }

    /// Runs the waveform model on one segment of at most [`DEMUCS_SEGMENT`] samples per
    /// channel and returns the stems at the segment's length.
    fn waveforms(&mut self, channels: &[Vec<f32>]) -> Result<Stems> {
        let output = run(
            &mut self.sessions[0],
            &[1, CHANNELS, DEMUCS_SEGMENT],
            padded_segment(channels),
            self.info.stems.len(),
        )?;
        Ok(trimmed_stems(&output, channels[0].len()))
    }
}

/// The channels one after another, each zero-padded to [`DEMUCS_SEGMENT`] samples.
fn padded_segment(channels: &[Vec<f32>]) -> Vec<f32> {
    let mut out = vec![0.0; channels.len() * DEMUCS_SEGMENT];
    for (dst, src) in out.chunks_mut(DEMUCS_SEGMENT).zip(channels) {
        dst[..src.len()].copy_from_slice(src);
    }
    out
}

/// Splits model output laid out `(stem, channel, DEMUCS_SEGMENT)` and cuts each channel to `len`.
fn trimmed_stems(output: &[f32], len: usize) -> Stems {
    output
        .chunks(CHANNELS * DEMUCS_SEGMENT)
        .map(|stem| {
            stem.chunks(DEMUCS_SEGMENT)
                .map(|channel| channel[..len].to_vec())
                .collect()
        })
        .collect()
}

/// Runs `session` on one input tensor and checks that the output holds `outputs` times
/// as many values.
fn run(session: &mut Session, shape: &[usize], data: Vec<f32>, outputs: usize) -> Result<Vec<f32>> {
    let expected = outputs * data.len();
    let input = Tensor::from_array((shape.to_vec(), data)).map_err(inference)?;
    let result = session.run(ort::inputs![input]).map_err(inference)?;
    let (_, values) = result[0].try_extract_tensor::<f32>().map_err(inference)?;
    if values.len() != expected {
        return Err(Error::Inference(
            "model output has an unexpected shape".into(),
        ));
    }
    Ok(values.to_vec())
}

/// Transposes every channel block of `data` from `rows x cols` to `cols x rows`.
fn swap_frames_and_bins(data: &[f32], rows: usize, cols: usize) -> Vec<f32> {
    let mut out = vec![0.0; data.len()];
    for (block, src) in out.chunks_mut(rows * cols).zip(data.chunks(rows * cols)) {
        for r in 0..rows {
            for c in 0..cols {
                block[c * rows + r] = src[r * cols + c];
            }
        }
    }
    out
}

/// Separates `buffer` into the requested `stems` of `model`.
///
/// The stems keep the sample rate, channel count and length of `buffer`, so they line up
/// sample by sample with it. Mono input is processed as dual mono; more than two channels
/// are not supported. The input runs through the model in segments that overlap by the
/// fraction `overlap` (see [`check_overlap`](crate::check_overlap)); `progress` rises from 0
/// to 1 and `cancel` stops the run with [`Error::Cancelled`] between segments.
pub fn separate(
    buffer: &AudioBuffer,
    model: &mut Separator,
    stems: &[Stem],
    overlap: f32,
    cancel: &CancellationToken,
    mut progress: impl FnMut(f32),
) -> Result<Vec<(Stem, AudioBuffer)>> {
    if let Some(&stem) = stems
        .iter()
        .find(|s| !model.info.offered_stems().contains(s))
    {
        return Err(Error::UnsupportedStem {
            model: model.info.id.clone(),
            stem,
        });
    }
    let input = resample(&remix(buffer, CHANNELS)?, model.info.sample_rate)?;
    let estimates = match model.params {
        Some(params) => {
            let layout = model.family.layout();
            separate_with(
                &input,
                params,
                layout,
                overlap,
                model.wiener_iterations,
                cancel,
                &mut progress,
                |m| model.estimate(m),
            )?
        }
        None => overlap_add_all(
            input.channels(),
            Segmentation::new(DEMUCS_SEGMENT, overlap),
            cancel,
            &mut progress,
            &mut |segment| model.waveforms(&segment),
        )?,
    };
    pick_stems(
        &model.info.stems,
        &estimates,
        input.sample_rate(),
        buffer,
        stems,
    )
}

/// `stems` out of the `estimates` (at `rate`) of a model with `model_stems`, matched to
/// `source`. An instrumental the model lacks is `source` minus the vocals, which is the
/// residual of a vocals run.
fn pick_stems(
    model_stems: &[Stem],
    estimates: &Stems,
    rate: SampleRate,
    source: &AudioBuffer,
    stems: &[Stem],
) -> Result<Vec<(Stem, AudioBuffer)>> {
    let pick = |stem: Stem| {
        let i = model_stems.iter().position(|&s| s == stem);
        let channels = estimates[i.expect("stems checked by the caller")].clone();
        match_source(&AudioBuffer::new(rate, channels)?, source)
    };
    stems
        .iter()
        .map(|&stem| {
            let audio = if model_stems.contains(&stem) {
                pick(stem)?
            } else {
                residual(source, &[&pick(Stem::Vocals)?])?
            };
            Ok((stem, audio))
        })
        .collect()
}

/// Separates stereo `input` segment by segment with `estimate`, returning the channels of
/// every model stem.
#[expect(
    clippy::too_many_arguments,
    reason = "the private core of `separate`, called with the plain settings by the tests"
)]
fn separate_with(
    input: &AudioBuffer,
    params: StftParams,
    layout: Layout,
    overlap: f32,
    wiener_iterations: u32,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(f32),
    mut estimate: impl FnMut(Vec<f32>) -> Result<Vec<Vec<f32>>>,
) -> Result<Stems> {
    overlap_add_all(
        input.channels(),
        Segmentation::new(segment_len(params), overlap),
        cancel,
        progress,
        &mut |segment| separate_segment(&segment, params, layout, wiener_iterations, &mut estimate),
    )
}

/// Segments as long as one model split; the overlap lets the STFT edges and the model's
/// view of the cut fall into the crossfade.
fn segment_len(params: StftParams) -> usize {
    (SPLIT - 1) * params.hop
}

fn separate_segment(
    channels: &[Vec<f32>],
    params: StftParams,
    layout: Layout,
    wiener_iterations: u32,
    estimate: &mut impl FnMut(Vec<f32>) -> Result<Vec<Vec<f32>>>,
) -> Result<Stems> {
    let spectra = channels
        .iter()
        .map(|c| stft(c, params))
        .collect::<Result<Vec<_>>>()?;
    let estimates = estimate(model_input(&spectra, layout))?;
    let mut stems = apply_masks(&spectra, &estimates, layout);
    wiener(&spectra, &mut stems, layout.bins, wiener_iterations);
    stems
        .iter()
        .map(|stem| {
            stem.iter()
                .map(|s| istft(s, params, channels[0].len()))
                .collect()
        })
        .collect()
}

/// Magnitudes of the lowest `layout.bins` bins, laid out `(channel, frame, bin)` with the
/// frame count zero-padded up to a multiple of `layout.frame_multiple`.
fn model_input(spectra: &[Spectrogram], layout: Layout) -> Vec<f32> {
    let (frames, bins) = (padded_frames(spectra, layout), layout.bins);
    let mut out = vec![0.0; spectra.len() * frames * bins];
    for (ch, spectrum) in spectra.iter().enumerate() {
        for (t, frame) in spectrum.iter().enumerate() {
            let row = &mut out[(ch * frames + t) * bins..][..bins];
            for (x, bin) in row.iter_mut().zip(frame) {
                *x = bin.norm();
            }
        }
    }
    out
}

fn padded_frames(spectra: &[Spectrogram], layout: Layout) -> usize {
    spectra[0].len().div_ceil(layout.frame_multiple) * layout.frame_multiple
}

/// Applies power ratio masks from the estimates to the mix spectra, one result per
/// estimate. Above `layout.bins` the last stem keeps the mix, so the stems always add up
/// to the input.
fn apply_masks(
    spectra: &[Spectrogram],
    estimates: &[Vec<f32>],
    layout: Layout,
) -> Vec<Vec<Spectrogram>> {
    let frames = padded_frames(spectra, layout);
    let last = estimates.len() - 1;
    let share = EPS / estimates.len() as f32;
    let mut out = vec![spectra.to_vec(); estimates.len()];
    for (ch, spectrum) in spectra.iter().enumerate() {
        for (t, frame) in spectrum.iter().enumerate() {
            for (k, &mix) in frame.iter().enumerate() {
                let i = (ch * frames + t) * layout.bins + k;
                let total = (k < layout.bins)
                    .then(|| estimates.iter().map(|e| e[i].powi(2)).sum::<f32>() + EPS);
                for (j, (stem, e)) in out.iter_mut().zip(estimates).enumerate() {
                    let mask = match total {
                        Some(total) => (e[i].powi(2) + share) / total,
                        None if j == last => 1.0,
                        None => 0.0,
                    };
                    stem[ch][t][k] = mix * mask;
                }
            }
        }
    }
    out
}

/// Stereo covariance of one bin, row major.
type Covariance = [[Complex64; 2]; 2];

/// Refines `stems`, whose sum is the mix `spectra`, below bin `bins` with `iterations`
/// rounds of multichannel Wiener filtering (Nugraha, Liutkus and Vincent 2016, the
/// post-processing of Open-Unmix): each round fits every stem a power per frame and bin
/// and a stereo covariance per bin, then replaces it with its posterior mean given the
/// mix. What the regularisation leaves over is split evenly, so the stems still add up.
fn wiener(spectra: &[Spectrogram], stems: &mut [Vec<Spectrogram>], bins: usize, iterations: u32) {
    let bins = bins.min(spectra[0].first().map_or(0, Vec::len));
    let share = 1.0 / stems.len() as f64;
    for _ in 0..iterations {
        for k in 0..bins {
            let models: Vec<_> = stems.iter().map(|stem| spatial_model(stem, k)).collect();
            for t in 0..spectra[0].len() {
                let x = [c64(spectra[0][t][k]), c64(spectra[1][t][k])];
                let mut mix = Covariance::default();
                for (power, cov) in &models {
                    for (row, src) in mix.iter_mut().zip(cov) {
                        row[0] += src[0] * power[t];
                        row[1] += src[1] * power[t];
                    }
                }
                let z = apply(&regularised_inverse(mix), x);
                let ys: Vec<_> = models
                    .iter()
                    .map(|(power, cov)| apply(cov, z).map(|y| y * power[t]))
                    .collect();
                let rest =
                    [0, 1].map(|ch| (x[ch] - ys.iter().map(|y| y[ch]).sum::<Complex64>()) * share);
                for (stem, y) in stems.iter_mut().zip(ys) {
                    for ch in 0..CHANNELS {
                        let v = y[ch] + rest[ch];
                        stem[ch][t][k] = Complex32::new(v.re as f32, v.im as f32);
                    }
                }
            }
        }
    }
}

/// Power per frame (mean over the channels) and stereo covariance normalised by the
/// total power of one stem in bin `k`.
fn spatial_model(stem: &[Spectrogram], k: usize) -> (Vec<f64>, Covariance) {
    let mut cov = Covariance::default();
    let power: Vec<f64> = (0..stem[0].len())
        .map(|t| {
            let y = [c64(stem[0][t][k]), c64(stem[1][t][k])];
            for (row, a) in cov.iter_mut().zip(y) {
                row[0] += a * y[0].conj();
                row[1] += a * y[1].conj();
            }
            (y[0].norm_sqr() + y[1].norm_sqr()) / 2.0
        })
        .collect();
    let total: f64 = power.iter().sum();
    if total > 0.0 {
        cov = cov.map(|row| row.map(|c| c / total));
    }
    (power, cov)
}

/// Inverse of `m` with a millionth of its mean diagonal added, so a covariance of one
/// direction only (e.g. dual mono) stays invertible.
fn regularised_inverse(m: Covariance) -> Covariance {
    let load = 1e-6 * (m[0][0].re + m[1][1].re) / 2.0 + 1e-30;
    let (a, d) = (m[0][0] + load, m[1][1] + load);
    let det = a * d - m[0][1] * m[1][0];
    [[d / det, -m[0][1] / det], [-m[1][0] / det, a / det]]
}

fn apply(m: &Covariance, x: [Complex64; 2]) -> [Complex64; 2] {
    m.map(|row| row[0] * x[0] + row[1] * x[1])
}

fn c64(c: Complex32) -> Complex64 {
    Complex64::new(c.re.into(), c.im.into())
}

/// ONNX Runtime allows one environment per process, even after the first is dropped, so
/// every model shares this one.
pub(crate) fn environment() -> Result<&'static Environment> {
    static ENV: OnceLock<std::result::Result<Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        // Telemetry off: vsplit never sends data anywhere (docs/privacy.md).
        ort::init()
            .with_telemetry(false)
            .build()
            .map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| Error::Inference(e.clone()))
}

fn inference(e: impl std::fmt::Display) -> Error {
    let message = e.to_string();
    // ONNX Runtime reports failed allocations only as text (CPU "bad allocation", arena "Failed to
    // allocate memory", CUDA "out of memory"); the job retries those with smaller blocks.
    let lower = message.to_lowercase();
    if ["bad alloc", "failed to allocate", "out of memory"]
        .iter()
        .any(|m| lower.contains(m))
    {
        return Error::OutOfMemory;
    }
    Error::Inference(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_OVERLAP;
    use crate::domain::SampleRate;

    const PARAMS: StftParams = StftParams {
        n_fft: 4096,
        hop: 1024,
    };
    const RATE: u32 = 44_100;

    fn sine(freq: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / RATE as f32).sin() * 0.5)
            .collect()
    }

    fn stereo(left: Vec<f32>, right: Vec<f32>) -> AudioBuffer {
        AudioBuffer::new(SampleRate::new(RATE).unwrap(), vec![left, right]).unwrap()
    }

    fn two(stems: Stems) -> [Vec<Vec<f32>>; 2] {
        stems.try_into().expect("two stems")
    }

    fn max_diff(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn waveform_segments_are_zero_padded_and_stems_trimmed_back() {
        let channels = vec![vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]];

        let input = padded_segment(&channels);
        // A model that returns the mix as each of two stems.
        let stems = trimmed_stems(&input.repeat(2), 3);

        assert_eq!(input.len(), CHANNELS * DEMUCS_SEGMENT);
        assert_eq!(input[DEMUCS_SEGMENT..][..4], [4.0, 5.0, 6.0, 0.0]);
        assert_eq!(stems, [channels.clone(), channels]);
    }

    #[test]
    fn missing_instrumental_is_the_residual_of_the_vocals() {
        let source = stereo(sine(220.0, 64), sine(330.0, 64));
        let vocals = vec![sine(440.0, 64), sine(550.0, 64)];
        let drums = vec![sine(110.0, 64), sine(660.0, 64)];
        let model = [Stem::Vocals, Stem::Drums];

        let stems = pick_stems(
            &model,
            &vec![vocals.clone(), drums],
            source.sample_rate(),
            &source,
            &[Stem::Vocals, Stem::Instrumental],
        )
        .unwrap();

        let expected = residual(&source, &[&stereo(vocals[0].clone(), vocals[1].clone())]);
        assert_eq!(stems[0].1.channels(), vocals.as_slice());
        assert_eq!(stems[1], (Stem::Instrumental, expected.unwrap()));
    }

    #[test]
    fn allocation_failures_become_out_of_memory() {
        for message in [
            "bad allocation",
            "Failed to allocate memory for requested buffer",
            "CUDA failure 2: out of memory",
        ] {
            assert_eq!(inference(message), Error::OutOfMemory, "{message}");
        }
        assert_eq!(inference("bad shape"), Error::Inference("bad shape".into()));
    }

    #[test]
    fn model_input_holds_low_bin_magnitudes_padded_to_whole_splits() {
        let frame = |scale: f32| {
            (0..2049)
                .map(|k| Complex32::new(scale * k as f32, 0.0))
                .collect()
        };
        let spectra = vec![vec![frame(1.0); 3], vec![frame(-2.0); 3]];

        let input = model_input(&spectra, SPLEETER);

        assert_eq!(input.len(), 2 * SPLIT * BINS);
        assert_eq!(input[5], 5.0);
        assert_eq!(input[2 * BINS + 1023], 1023.0);
        assert!(input[3 * BINS..SPLIT * BINS].iter().all(|&x| x == 0.0));
        assert_eq!(input[SPLIT * BINS + 7], 14.0);
    }

    #[test]
    fn masks_follow_the_power_ratio_and_send_high_bins_to_instrumental() {
        let mix = Complex32::new(2.0, -1.0);
        let spectra = vec![vec![vec![mix; 2049]]; 2];
        let mut vocals = vec![0.0; 2 * SPLIT * BINS];
        let mut accompaniment = vocals.clone();
        vocals[3] = 3.0;
        accompaniment[3] = 4.0;

        let masked = apply_masks(&spectra, &[vocals, accompaniment], SPLEETER);
        let (v, i) = (&masked[0], &masked[1]);

        assert!((v[0][0][3] - mix * (9.0 / 25.0)).norm() < 1e-6);
        assert!((i[0][0][3] - mix * (16.0 / 25.0)).norm() < 1e-6);
        assert!(
            (v[0][0][0] - mix * 0.5).norm() < 1e-6,
            "silent estimates split evenly"
        );
        assert_eq!(v[1][0][2000], Complex32::new(0.0, 0.0));
        assert_eq!(i[1][0][2000], mix);
    }

    #[test]
    fn stems_add_up_to_the_input_for_any_estimate() {
        let len = 30_000;
        let input = stereo(sine(440.0, len), sine(15_000.0, len));
        let pseudo = |m: Vec<f32>| {
            let other = m.iter().map(|x| (x * 1.7).sin().abs()).collect();
            Ok(vec![m, other])
        };

        for wiener_iterations in [0, 2] {
            let [vocals, instrumental] = two(separate_with(
                &input,
                PARAMS,
                SPLEETER,
                DEFAULT_OVERLAP,
                wiener_iterations,
                &CancellationToken::new(),
                &mut |_| {},
                pseudo,
            )
            .unwrap());

            assert_eq!(vocals[0].len(), len);
            assert_stems_sum_to_input(&vocals, &instrumental, &input);
        }
    }

    #[test]
    fn stems_add_up_to_the_input_across_segment_seams() {
        let small = StftParams { n_fft: 64, hop: 16 };
        let len = 3 * segment_len(small) + 123;
        let input = stereo(sine(440.0, len), sine(3_000.0, len));
        let pseudo = |m: Vec<f32>| {
            let other = m.iter().map(|x| (x * 1.7).sin().abs()).collect();
            Ok(vec![m, other])
        };
        for (overlap, segments) in [(0.0, 4), (DEFAULT_OVERLAP, 4), (0.5, 6), (0.9, 22)] {
            let mut seen = Vec::new();

            let [vocals, instrumental] = two(separate_with(
                &input,
                small,
                SPLEETER,
                overlap,
                0,
                &CancellationToken::new(),
                &mut |p| seen.push(p),
                pseudo,
            )
            .unwrap());

            assert_eq!(seen.len(), segments + 1, "overlap {overlap}");
            assert_stems_sum_to_input(&vocals, &instrumental, &input);
        }
    }

    fn assert_stems_sum_to_input(
        vocals: &[Vec<f32>],
        instrumental: &[Vec<f32>],
        input: &AudioBuffer,
    ) {
        for ch in 0..2 {
            let sum: Vec<f32> = vocals[ch]
                .iter()
                .zip(&instrumental[ch])
                .map(|(a, b)| a + b)
                .collect();
            assert!(max_diff(&sum, input.channels()[ch].as_slice()) < 1e-4);
        }
    }

    #[test]
    fn vocal_estimate_equal_to_the_mix_keeps_low_band_in_vocals() {
        let len = 30_000;
        let tone = sine(440.0, len);
        let input = stereo(tone.clone(), tone.clone());

        let [vocals, instrumental] = two(separate_with(
            &input,
            PARAMS,
            SPLEETER,
            DEFAULT_OVERLAP,
            0,
            &CancellationToken::new(),
            &mut |_| {},
            |m| Ok(vec![m.clone(), vec![0.0; m.len()]]),
        )
        .unwrap());

        // The hard cuts at both ends spread energy above the model band, which goes to the
        // instrumental; compare away from the edges.
        let (from, to) = (PARAMS.n_fft, len - 2 * PARAMS.n_fft);
        assert!(max_diff(&vocals[0][from..to], &tone[from..to]) < 1e-3);
        assert!(instrumental[0][from..to].iter().all(|x| x.abs() < 1e-3));
    }

    #[test]
    fn four_masks_follow_the_power_ratio_over_all_bins() {
        let mix = Complex32::new(2.0, -1.0);
        let spectra = vec![vec![vec![mix; 2049]]; 2];
        let estimates: Vec<Vec<f32>> = (1..=4).map(|s| vec![s as f32; 2 * 2049]).collect();

        let masked = apply_masks(&spectra, &estimates, UMX);

        for (s, stem) in masked.iter().enumerate() {
            let expected = mix * ((s + 1).pow(2) as f32 / 30.0);
            for k in [0, 2048] {
                assert!((stem[1][0][k] - expected).norm() < 1e-6, "stem {s} bin {k}");
            }
        }
    }

    /// Deterministic white noise in -0.5..0.5.
    fn noise(seed: u32, len: usize) -> Vec<f32> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 8) as f32 / (1 << 24) as f32 - 0.5
            })
            .collect()
    }

    fn panned(signal: &[f32], left: f32, right: f32) -> Vec<Vec<f32>> {
        vec![
            signal.iter().map(|x| x * left).collect(),
            signal.iter().map(|x| x * right).collect(),
        ]
    }

    fn spectra_of(channels: &[Vec<f32>], params: StftParams) -> Vec<Spectrogram> {
        channels.iter().map(|c| stft(c, params).unwrap()).collect()
    }

    fn sum_spectra(a: &[Spectrogram], b: &[Spectrogram]) -> Vec<Spectrogram> {
        a.iter()
            .zip(b)
            .map(|(a, b)| {
                a.iter()
                    .zip(b)
                    .map(|(a, b)| a.iter().zip(b).map(|(x, y)| x + y).collect())
                    .collect()
            })
            .collect()
    }

    const SMALL: StftParams = StftParams { n_fft: 64, hop: 16 };
    const SMALL_LAYOUT: Layout = Layout {
        bins: 33,
        frame_multiple: 1,
    };

    #[test]
    fn wiener_keeps_fully_separated_sources() {
        // Source a only in bin 3, source b only in bin 5, each with its own panning.
        let frames = 8;
        let frame = |k: usize, t: usize, pan: f32| {
            let mut bins = vec![Complex32::new(0.0, 0.0); 9];
            bins[k] = Complex32::new(1.0 + t as f32, 0.5 * t as f32) * pan;
            bins
        };
        let source = |k: usize, left: f32, right: f32| -> Vec<Spectrogram> {
            [left, right]
                .iter()
                .map(|&pan| (0..frames).map(|t| frame(k, t, pan)).collect())
                .collect()
        };
        let (a, b) = (source(3, 1.0, 0.4), source(5, 0.2, 1.0));
        let mix = sum_spectra(&a, &b);
        let mut stems = vec![a.clone(), b.clone()];

        wiener(&mix, &mut stems, 9, 2);

        for (stem, expected) in stems.iter().zip([&a, &b]) {
            for ch in 0..2 {
                for t in 0..frames {
                    for k in 0..9 {
                        let diff = (stem[ch][t][k] - expected[ch][t][k]).norm();
                        assert!(diff < 1e-4, "ch {ch} frame {t} bin {k}: {diff}");
                    }
                }
            }
        }
    }

    #[test]
    fn wiener_stems_add_up_to_the_mix_and_leave_bins_above_the_model() {
        let mix = spectra_of(&[noise(1, 2000), noise(2, 2000)], SMALL);
        let masked = apply_masks(
            &mix,
            &[
                model_input(&mix, SMALL_LAYOUT)
                    .iter()
                    .map(|x| x * 0.3)
                    .collect(),
                noise(3, 2 * mix[0].len() * 33)
                    .iter()
                    .map(|x| x.abs())
                    .collect(),
            ],
            Layout {
                bins: 20,
                ..SMALL_LAYOUT
            },
        );
        let mut untouched = masked.clone();
        let mut stems = masked.clone();

        wiener(&mix, &mut untouched, 20, 0);
        wiener(&mix, &mut stems, 20, 3);

        assert_eq!(untouched, masked);
        for ch in 0..2 {
            for t in 0..mix[0].len() {
                for k in 0..33 {
                    let sum = stems[0][ch][t][k] + stems[1][ch][t][k];
                    assert!(
                        (sum - mix[ch][t][k]).norm() < 1e-4,
                        "ch {ch} frame {t} bin {k}"
                    );
                }
                for k in 20..33 {
                    assert_eq!(stems[0][ch][t][k], masked[0][ch][t][k]);
                }
            }
        }
    }

    /// SDR of both stems of a segment of two panned noises, with a fake model that leaks
    /// a fixed share of each source into the other's estimate.
    fn leaky_sdr(wiener_iterations: u32) -> Vec<f64> {
        let len = 4000;
        let a = panned(&noise(7, len), 1.0, 0.3);
        let b = panned(&noise(8, len), 0.3, 1.0);
        let mix: Vec<Vec<f32>> = (0..2)
            .map(|ch| a[ch].iter().zip(&b[ch]).map(|(x, y)| x + y).collect())
            .collect();
        let (sa, sb) = (
            model_input(&spectra_of(&a, SMALL), SMALL_LAYOUT),
            model_input(&spectra_of(&b, SMALL), SMALL_LAYOUT),
        );
        let leaky = |own: &[f32], other: &[f32]| -> Vec<f32> {
            own.iter().zip(other).map(|(x, y)| x + 0.6 * y).collect()
        };

        let stems = separate_segment(&mix, SMALL, SMALL_LAYOUT, wiener_iterations, &mut |_| {
            Ok(vec![leaky(&sa, &sb), leaky(&sb, &sa)])
        })
        .unwrap();

        [a, b]
            .iter()
            .zip(&stems)
            .map(|(source, stem)| crate::quality::sdr(&source.concat(), &stem.concat()))
            .collect()
    }

    #[test]
    fn wiener_raises_the_sdr_of_leaky_estimates() {
        let plain = leaky_sdr(0);
        let filtered = leaky_sdr(1);

        for i in 0..2 {
            assert!(
                filtered[i] > plain[i] + 1.0,
                "stem {i}: {plain:?} -> {filtered:?}"
            );
        }
    }

    #[test]
    fn umx_layout_swaps_frames_and_bins_per_channel() {
        // Two channels of 2 frames x 3 bins.
        let data: Vec<f32> = (0..12).map(|x| x as f32).collect();

        let swapped = swap_frames_and_bins(&data, 2, 3);

        assert_eq!(swapped, [0., 3., 1., 4., 2., 5., 6., 9., 7., 10., 8., 11.]);
        assert_eq!(swap_frames_and_bins(&swapped, 3, 2), data);
    }

    #[test]
    fn four_stems_add_up_to_the_input_without_frame_padding() {
        let len = 30_000;
        let input = stereo(sine(440.0, len), sine(15_000.0, len));
        let mut frames = Vec::new();
        let pseudo = |m: Vec<f32>| {
            frames.push(m.len() / (2 * UMX.bins));
            Ok((1..=4)
                .map(|s| m.iter().map(|x| (x * s as f32).sin().abs()).collect())
                .collect())
        };

        let stems = separate_with(
            &input,
            PARAMS,
            UMX,
            DEFAULT_OVERLAP,
            0,
            &CancellationToken::new(),
            &mut |_| {},
            pseudo,
        )
        .unwrap();

        assert_eq!(frames, [stft(&input.channels()[0], PARAMS).unwrap().len()]);
        assert_eq!(stems.len(), 4);
        for ch in 0..2 {
            let sum: Vec<f32> = (0..len)
                .map(|i| stems.iter().map(|s| s[ch][i]).sum())
                .collect();
            assert!(max_diff(&sum, input.channels()[ch].as_slice()) < 1e-4);
        }
    }
}
