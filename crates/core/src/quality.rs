//! Quality harness: separation metrics, synthetic test mixes and a per-model report.
//!
//! A reference directory holds one sub-directory per case with `mixture.wav` and one
//! `<stem>.wav` per known source (for example `vocals.wav`). See ADR-0010.

use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;

use crate::audio::decode;
use crate::domain::{AudioBuffer, ModelId, OutputFormat, SampleRate, Stem, Tags};
use crate::download::ModelCache;
use crate::encode::StemWriter;
use crate::error::{Error, Result};
use crate::job::DEFAULT_OVERLAP;
use crate::mix::Lockstep;
use crate::registry::Registry;
use crate::segment::CancellationToken;
use crate::separate::{Separator, separate};
use crate::verify::round;

const MIXTURE: &str = "mixture.wav";
/// Keeps the ratios finite for silent signals and perfect estimates.
const EPS: f64 = 1e-12;
const RATE: u32 = 44_100;
const TEST_MIX_SECONDS: usize = 8;

/// Signal-to-distortion ratio in dB: reference energy over error energy, as used by the
/// Music Demixing Challenge. Gain errors count as distortion.
pub fn sdr(reference: &[f32], estimate: &[f32]) -> f64 {
    Sums::of(reference, estimate).sdr()
}

/// Scale-invariant SDR in dB (Le Roux et al., 2019): the estimate is first projected onto
/// the reference, so a pure gain error does not lower the score.
pub fn si_sdr(reference: &[f32], estimate: &[f32]) -> f64 {
    Sums::of(reference, estimate).si_sdr()
}

/// Running sums over a reference `s` and an estimate `e`; both ratios follow from them,
/// so long files can be scored block by block.
#[derive(Debug, Default, Clone, Copy)]
struct Sums {
    ss: f64,
    ee: f64,
    se: f64,
    /// Sum of (s - e)², kept directly so identical signals give exactly zero.
    diff: f64,
}

impl Sums {
    fn of(reference: &[f32], estimate: &[f32]) -> Self {
        let mut sums = Self::default();
        sums.add(reference, estimate);
        sums
    }

    fn add(&mut self, reference: &[f32], estimate: &[f32]) {
        for (&s, &e) in reference.iter().zip(estimate) {
            let (s, e) = (f64::from(s), f64::from(e));
            self.ss += s * s;
            self.ee += e * e;
            self.se += s * e;
            self.diff += (s - e).powi(2);
        }
    }

    fn merge(self, other: Self) -> Self {
        Self {
            ss: self.ss + other.ss,
            ee: self.ee + other.ee,
            se: self.se + other.se,
            diff: self.diff + other.diff,
        }
    }

    fn sdr(&self) -> f64 {
        ratio_db(self.ss, self.diff)
    }

    fn si_sdr(&self) -> f64 {
        let alpha = self.se / (self.ss + EPS);
        let target = alpha * alpha * self.ss;
        // ||alpha·s - e||² expanded; rounding can dip just below zero.
        let error = (self.ee - 2.0 * alpha * self.se + target).max(0.0);
        ratio_db(target, error)
    }
}

fn ratio_db(signal: f64, noise: f64) -> f64 {
    10.0 * ((signal + EPS) / (noise + EPS)).log10()
}

/// Scores of one channel in a [`ReferenceComparison`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelComparison {
    pub channel: usize,
    pub sdr_db: f64,
    pub si_sdr_db: f64,
}

/// Result of [`compare_to_reference`]; dB values are rounded to 0.01.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReferenceComparison {
    /// Over all channels, see [`sdr`].
    pub sdr_db: f64,
    /// Over all channels, see [`si_sdr`].
    pub si_sdr_db: f64,
    pub channels: Vec<ChannelComparison>,
    pub frames_compared: u64,
    pub notes: Vec<String>,
}

const COMPARE_BLOCK: usize = 65_536;

/// Streams `estimate` and `reference` side by side and scores the estimate with [`sdr`]
/// and [`si_sdr`], per channel and over all channels. Both need the same sample rate and
/// channel count; of files with different lengths only the shorter length is compared.
pub fn compare_to_reference(estimate: &Path, reference: &Path) -> Result<ReferenceComparison> {
    let mut files = Lockstep::open(&[reference, estimate])?;
    let mut sums = vec![Sums::default(); files.channels];
    let mut frames_compared = 0;
    let lengths_differ = loop {
        let longest = files.fill(COMPARE_BLOCK)?;
        let frames = files.shortest().min(COMPARE_BLOCK);
        if frames == 0 {
            break longest > 0;
        }
        let (r, e) = (files.take(0, frames), files.take(1, frames));
        for ((sums, r), e) in sums.iter_mut().zip(&r).zip(&e) {
            sums.add(r, e);
        }
        frames_compared += frames as u64;
    };
    let total = sums
        .iter()
        .fold(Sums::default(), |all, &one| all.merge(one));
    if total.ss == 0.0 {
        return Err(Error::InvalidParameter(format!(
            "{} is silent; SDR needs a reference signal",
            reference.display()
        )));
    }
    let notes = lengths_differ
        .then(|| {
            format!(
                "the files differ in length; only the first {frames_compared} frames were compared"
            )
        })
        .into_iter()
        .collect();
    Ok(ReferenceComparison {
        sdr_db: round(total.sdr()),
        si_sdr_db: round(total.si_sdr()),
        channels: sums
            .iter()
            .enumerate()
            .map(|(channel, sums)| ChannelComparison {
                channel,
                sdr_db: round(sums.sdr()),
                si_sdr_db: round(sums.si_sdr()),
            })
            .collect(),
        frames_compared,
        notes,
    })
}

/// Scores of one stem.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StemScore {
    pub stem: Stem,
    /// dB, see [`sdr`].
    pub sdr: f64,
    /// dB, see [`si_sdr`].
    pub si_sdr: f64,
}

/// Result of one reference case.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CaseReport {
    pub name: String,
    pub audio_seconds: f64,
    /// Wall-clock time of the separation alone (no decoding or model loading).
    pub compute_seconds: f64,
    /// `compute_seconds / audio_seconds`; below 1 is faster than real time.
    pub real_time_factor: f64,
    pub stems: Vec<StemScore>,
}

/// Metrics of one model over all cases of a reference directory.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityReport {
    pub model: ModelId,
    pub cases: Vec<CaseReport>,
}

impl QualityReport {
    /// Case name, stem and SDR of every stem scoring below `min_sdr` dB.
    pub fn below(&self, min_sdr: f64) -> Vec<(&str, Stem, f64)> {
        self.cases
            .iter()
            .flat_map(|case| {
                case.stems
                    .iter()
                    .filter(move |s| s.sdr < min_sdr)
                    .map(move |s| (case.name.as_str(), s.stem, s.sdr))
            })
            .collect()
    }
}

/// Separates every case of `reference_dir` with `model` (installing it if needed) and
/// scores each stem the model supports and the case has a reference for.
pub fn evaluate_separation(
    reference_dir: &Path,
    model: &ModelId,
    registry: &Registry,
    cache: &ModelCache,
) -> Result<QualityReport> {
    let info = registry
        .get(model)
        .ok_or_else(|| Error::UnknownModel(model.clone()))?;
    let cases = find_cases(reference_dir)?;
    let mut separator = Separator::load(info, &cache.install(info, |_, _| {})?)?;
    let cancel = CancellationToken::new();
    evaluate_with(model, &info.stems, &cases, |mix, stems| {
        separate(mix, &mut separator, stems, DEFAULT_OVERLAP, &cancel, |_| {})
    })
}

fn evaluate_with(
    model: &ModelId,
    supported: &[Stem],
    cases: &[PathBuf],
    mut run: impl FnMut(&AudioBuffer, &[Stem]) -> Result<Vec<(Stem, AudioBuffer)>>,
) -> Result<QualityReport> {
    let cases = cases
        .iter()
        .map(|case| {
            let mix = decode(&case.join(MIXTURE))?;
            let references = supported
                .iter()
                .map(|&stem| (stem, case.join(format!("{}.wav", stem.as_str()))))
                .filter(|(_, path)| path.is_file())
                .map(|(stem, path)| Ok((stem, decode(&path)?)))
                .collect::<Result<Vec<_>>>()?;
            let stems: Vec<Stem> = references.iter().map(|(s, _)| *s).collect();
            let started = Instant::now();
            let estimates = run(&mix, &stems)?;
            let compute_seconds = started.elapsed().as_secs_f64();
            let audio_seconds = mix.duration().as_secs_f64();
            Ok(CaseReport {
                name: case_name(case),
                audio_seconds,
                compute_seconds,
                real_time_factor: compute_seconds / audio_seconds,
                stems: references
                    .iter()
                    .zip(&estimates)
                    .map(|((stem, reference), (_, estimate))| {
                        let (r, e) = (reference.channels().concat(), estimate.channels().concat());
                        StemScore {
                            stem: *stem,
                            sdr: sdr(&r, &e),
                            si_sdr: si_sdr(&r, &e),
                        }
                    })
                    .collect(),
            })
        })
        .collect::<Result<_>>()?;
    Ok(QualityReport {
        model: model.clone(),
        cases,
    })
}

/// Sub-directories of `dir` that hold a mixture, sorted by name.
fn find_cases(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = std::fs::read_dir(dir).map_err(|e| Error::Open {
        path: dir.to_owned(),
        reason: e.to_string(),
    })?;
    let mut cases: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.join(MIXTURE).is_file())
        .collect();
    cases.sort();
    if cases.is_empty() {
        return Err(Error::NoReferences(dir.to_owned()));
    }
    Ok(cases)
}

fn case_name(case: &Path) -> String {
    case.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Writes deterministic, self-synthesised test mixes (vocals over an instrumental) into
/// `dir`, one sub-directory per case, and returns the case directories.
pub fn write_test_mixes(dir: &Path) -> Result<Vec<PathBuf>> {
    let len = TEST_MIX_SECONDS * RATE as usize;
    [
        ("voice-bass-drums", 220.0, false),
        ("voice-chords", 330.0, true),
    ]
    .into_iter()
    .map(|(name, voice_hz, chords)| {
        let vocals = stereo(voice(voice_hz, len), 1.0);
        let backing = if chords { pad(len) } else { bass_and_hats(len) };
        let instrumental = stereo(backing, 0.6);
        let mixture: Vec<Vec<f32>> = vocals
            .iter()
            .zip(&instrumental)
            .map(|(v, i)| v.iter().zip(i).map(|(a, b)| a + b).collect())
            .collect();
        let case = dir.join(name);
        std::fs::create_dir_all(&case).map_err(|e| write_err(&case, e))?;
        for (file, channels) in [
            (MIXTURE, mixture),
            ("vocals.wav", vocals),
            ("instrumental.wav", instrumental),
        ] {
            let buffer = AudioBuffer::new(SampleRate::new(RATE)?, channels)?;
            let mut writer = StemWriter::create(
                case.join(file),
                OutputFormat::Wav32Float,
                buffer.sample_rate(),
                buffer.num_channels(),
                &Tags::default(),
                true,
            )?;
            writer.write(buffer.channels())?;
            writer.finish()?;
        }
        Ok(case)
    })
    .collect()
}

fn write_err(path: &Path, e: std::io::Error) -> Error {
    Error::Write {
        path: path.to_owned(),
        reason: e.to_string(),
    }
}

fn phase(freq: f32, i: usize) -> f32 {
    TAU * freq * i as f32 / RATE as f32
}

/// Left/right copies of `mono`; `width` 1 keeps it centred, lower values pan the right side
/// down so the instrumental is not perfectly centred like the voice.
fn stereo(mono: Vec<f32>, width: f32) -> Vec<Vec<f32>> {
    let right = mono.iter().map(|x| x * width).collect();
    vec![mono, right]
}

/// Harmonic "voice" with vibrato and syllable-like amplitude envelope.
fn voice(base_hz: f32, len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let pitch = base_hz * (1.0 + 0.01 * phase(5.0, i).sin());
            let syllables = 0.5 + 0.5 * phase(2.0, i).sin().max(0.0);
            0.25 * syllables
                * (1..8)
                    .map(|h| phase(pitch * h as f32, i).sin() / h as f32)
                    .sum::<f32>()
        })
        .collect()
}

/// Bass line on 55/73 Hz plus decaying noise bursts eight times per second.
fn bass_and_hats(len: usize) -> Vec<f32> {
    let mut noise = Lcg(0x5eed);
    let burst = RATE as usize / 8;
    (0..len)
        .map(|i| {
            let bass_hz = if (i / (2 * RATE as usize)).is_multiple_of(2) {
                55.0
            } else {
                73.4
            };
            let decay = (-((i % burst) as f32) / 600.0).exp();
            0.3 * phase(bass_hz, i).sin() + 0.15 * decay * noise.next()
        })
        .collect()
}

/// C major chord with a few harmonics and soft noise.
fn pad(len: usize) -> Vec<f32> {
    let mut noise = Lcg(0xc0de);
    (0..len)
        .map(|i| {
            [261.6, 329.6, 392.0]
                .iter()
                .flat_map(|&f| (1..4).map(move |h| phase(f * h as f32, i).sin() / (3 * h) as f32))
                .sum::<f32>()
                * 0.2
                + 0.02 * noise.next()
        })
        .collect()
}

/// Tiny deterministic noise source in -1..1, so test mixes are identical on every run.
struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cases(name: &str) -> Vec<PathBuf> {
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_test_mixes(&dir).unwrap();
        find_cases(&dir).unwrap()
    }

    fn model() -> ModelId {
        ModelId::new("test").unwrap()
    }

    fn reference(case: &Path, stem: Stem) -> AudioBuffer {
        decode(&case.join(format!("{}.wav", stem.as_str()))).unwrap()
    }

    #[test]
    fn oracle_separation_scores_high_and_reports_timing() {
        let cases = cases("vsplit-quality-oracle");
        let mut current = 0;

        let report = evaluate_with(
            &model(),
            &[Stem::Vocals, Stem::Instrumental],
            &cases,
            |_, stems| {
                let case = &cases[current];
                current += 1;
                Ok(stems.iter().map(|&s| (s, reference(case, s))).collect())
            },
        )
        .unwrap();

        assert_eq!(report.cases.len(), cases.len());
        let first = &report.cases[0];
        assert_eq!(first.name, "voice-bass-drums");
        assert_eq!(first.audio_seconds, TEST_MIX_SECONDS as f64);
        assert_eq!(
            first.real_time_factor,
            first.compute_seconds / first.audio_seconds
        );
        assert_eq!(first.stems.len(), 2);
        assert!(
            first
                .stems
                .iter()
                .all(|s| s.sdr > 100.0 && s.si_sdr > 100.0)
        );
        assert!(report.below(30.0).is_empty());
    }

    #[test]
    fn only_supported_stems_with_a_reference_are_scored() {
        let cases = cases("vsplit-quality-supported");
        let mut asked = Vec::new();

        let report = evaluate_with(
            &model(),
            &[Stem::Vocals, Stem::Drums],
            &cases,
            |mix, stems| {
                asked.push(stems.to_vec());
                Ok(stems.iter().map(|&s| (s, mix.clone())).collect())
            },
        )
        .unwrap();

        assert!(asked.iter().all(|s| s == &[Stem::Vocals]));
        let vocals = &report.cases[0].stems[0];
        assert_eq!(vocals.stem, Stem::Vocals);
        assert!(vocals.sdr < 30.0, "the mix is not the vocals");
        assert!(report.below(vocals.sdr + 0.1).contains(&(
            "voice-bass-drums",
            Stem::Vocals,
            vocals.sdr
        )));
        assert!(report.below(-100.0).is_empty());
    }

    #[test]
    fn errors_of_the_separation_are_passed_on() {
        let cases = cases("vsplit-quality-error");

        let err = evaluate_with(&model(), &[Stem::Vocals], &cases, |_, _| {
            Err(Error::Cancelled)
        })
        .unwrap_err();

        assert_eq!(err, Error::Cancelled);
    }
}
