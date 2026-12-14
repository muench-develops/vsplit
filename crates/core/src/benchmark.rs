//! Real-time factor of a model measured on this machine, kept per model and device in
//! `benchmarks.json` of the model cache so that [`estimate_job`](crate::estimate_job)
//! can use it in place of the reference value from the registry.

use std::f32::consts::TAU;
use std::fs;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::device::Device;
use crate::domain::{AudioBuffer, ModelId, Stem};
use crate::download::ModelCache;
use crate::error::{Error, Result};
use crate::job::{Backend, DEFAULT_OVERLAP};
use crate::registry::ModelInfo;
use crate::segment::CancellationToken;
use crate::separate::{Separator, separate};

/// Length of the test signal of [`benchmark_model`] unless the caller picks one.
pub const DEFAULT_BENCHMARK_SECONDS: f64 = 10.0;

/// Longest test signal: it is separated in one piece, so its stems stay in memory.
pub const MAX_BENCHMARK_SECONDS: f64 = 60.0;

const FILE: &str = "benchmarks.json";

/// One measurement of a model on a device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Benchmark {
    pub model: ModelId,
    /// Device the model actually ran on: the CPU if the requested one was unavailable.
    pub device: Device,
    pub audio_seconds: f64,
    pub elapsed_seconds: f64,
    /// Seconds of computing per second of audio.
    pub realtime_factor: f64,
    /// Why the requested device was not used, if the model fell back to the CPU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Benchmark {
    /// Stores the measurement in the cache, replacing an older one of the same model and device.
    pub fn save(&self, cache: &ModelCache) -> Result<()> {
        let mut all = load(cache);
        all.retain(|b| (&b.model, b.device) != (&self.model, self.device));
        all.push(self.clone());
        let path = cache.root().join(FILE);
        let json = serde_json::to_string_pretty(&all).expect("benchmarks serialize");
        fs::create_dir_all(cache.root())
            .and_then(|()| fs::write(&path, json))
            .map_err(|e| Error::Write {
                path,
                reason: e.to_string(),
            })
    }
}

/// Measures `model` on `device` with `seconds` of synthetic audio, without any user file,
/// and stores the result in `cache`. Installs the model if needed.
pub fn benchmark_model(
    model: &ModelInfo,
    cache: &ModelCache,
    device: Device,
    seconds: f64,
) -> Result<Benchmark> {
    check_seconds(seconds)?;
    let dir = cache.install(model, |_, _| {})?;
    let mut separator = Separator::load_with(model, &dir, Default::default(), None, device)?;
    let note = separator.fallback().map(str::to_owned);
    let stems: Vec<Stem> = model.stems.clone();
    let mut backend =
        |block: &AudioBuffer, cancel: &CancellationToken, progress: &mut dyn FnMut(f32)| {
            separate(
                block,
                &mut separator,
                &stems,
                DEFAULT_OVERLAP,
                cancel,
                progress,
            )
        };
    let mut result = benchmark_with(model, device, seconds, &mut backend)?;
    if note.is_some() {
        result.device = Device::Cpu;
        result.note = note;
    }
    result.save(cache)?;
    Ok(result)
}

/// Times `backend` separating `seconds` of synthetic stereo audio at the model's rate.
pub fn benchmark_with(
    model: &ModelInfo,
    device: Device,
    seconds: f64,
    backend: &mut Backend,
) -> Result<Benchmark> {
    check_seconds(seconds)?;
    let audio = test_signal(model, seconds)?;
    let start = Instant::now();
    backend(&audio, &CancellationToken::new(), &mut |_| {})?;
    let elapsed_seconds = start.elapsed().as_secs_f64();
    Ok(Benchmark {
        model: model.id.clone(),
        device,
        audio_seconds: seconds,
        elapsed_seconds,
        realtime_factor: elapsed_seconds / seconds,
        note: None,
    })
}

/// The stored real-time factor of `model` on `device`; `None` if it was never measured,
/// the file cannot be read or holds an implausible value.
pub fn measured_realtime_factor(
    cache: &ModelCache,
    model: &ModelId,
    device: Device,
) -> Option<f64> {
    load(cache)
        .into_iter()
        .find(|b| &b.model == model && b.device == device)
        .map(|b| b.realtime_factor)
        .filter(|rtf| rtf.is_finite() && *rtf > 0.0)
}

/// Stored measurements; an unreadable file counts as none, the next save replaces it.
fn load(cache: &ModelCache) -> Vec<Benchmark> {
    fs::read(cache.root().join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn check_seconds(seconds: f64) -> Result<()> {
    if seconds > 0.0 && seconds <= MAX_BENCHMARK_SECONDS {
        return Ok(());
    }
    Err(Error::InvalidParameter(format!(
        "seconds must be above 0 and at most {MAX_BENCHMARK_SECONDS}, got {seconds}"
    )))
}

/// A few tones with a slow beat and a touch of noise, different per channel, so the model
/// sees music-like content rather than silence.
fn test_signal(model: &ModelInfo, seconds: f64) -> Result<AudioBuffer> {
    let rate = model.sample_rate.get();
    let frames = (seconds * f64::from(rate)).round() as usize;
    let channel = |detune: f32| -> Vec<f32> {
        let mut noise = 0x1234_5678u32;
        (0..frames)
            .map(|i| {
                let t = i as f32 / rate as f32;
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = (noise >> 8) as f32 / (1 << 24) as f32 - 0.5;
                let beat = 0.5 + 0.5 * (TAU * 2.0 * t).sin();
                [110.0, 220.0 * detune, 440.0, 880.0 * detune]
                    .iter()
                    .map(|f| 0.1 * (TAU * f * t).sin())
                    .sum::<f32>()
                    * beat
                    + 0.02 * hiss
            })
            .collect()
    };
    AudioBuffer::new(model.sample_rate, vec![channel(1.0), channel(1.01)])
}
