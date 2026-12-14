//! Time ranges with audible content of a file (typically a vocal stem), from an RMS gate.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::audio::SourceReader;
use crate::domain::{OutputFormat, Tags};
use crate::encode::StemWriter;
use crate::error::{Error, Result};

const MAX_EXPORT_REGIONS: usize = 500;
const MAX_PAD_S: f64 = 2.0;
const FADE_S: f64 = 0.005;

/// Gate settings for [`activity_regions`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActivityOptions {
    /// Length of one RMS window in seconds (default 0.05, at most 10).
    pub window_s: f64,
    /// A window counts as active if its RMS over all channels reaches this level (default -40 dBFS).
    pub threshold_dbfs: f64,
    /// Regions shorter than this are dropped after merging (default 0.25 s).
    pub min_region_s: f64,
    /// Regions separated by a shorter pause are merged (default 0.5 s).
    pub min_gap_s: f64,
}

impl Default for ActivityOptions {
    fn default() -> Self {
        Self {
            window_s: 0.05,
            threshold_dbfs: -40.0,
            min_region_s: 0.25,
            min_gap_s: 0.5,
        }
    }
}

/// One active time range in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Region {
    pub start_s: f64,
    pub end_s: f64,
}

impl ActivityOptions {
    fn validate(&self) -> Result<()> {
        let valid = self.window_s > 0.0
            && self.window_s <= 10.0
            && self.threshold_dbfs.is_finite()
            && (0.0..f64::INFINITY).contains(&self.min_region_s)
            && (0.0..f64::INFINITY).contains(&self.min_gap_s);
        if valid {
            Ok(())
        } else {
            Err(Error::InvalidParameter(format!(
                "activity options need 0 < window_s <= 10, a finite threshold_dbfs and \
                finite, non-negative min_region_s and min_gap_s; got {self:?}"
            )))
        }
    }
}

/// Streams `path` in RMS windows over all channels and returns the ranges whose
/// windows reach the threshold, merged across short pauses and without short blips.
pub fn activity_regions(path: &Path, options: &ActivityOptions) -> Result<Vec<Region>> {
    Ok(scan(path, options)?.0)
}

/// Regions as [`activity_regions`] returns them, plus the number of frames in the file.
fn scan(path: &Path, options: &ActivityOptions) -> Result<(Vec<Region>, usize)> {
    options.validate()?;
    let mut reader = SourceReader::open(path)?;
    let rate = f64::from(reader.sample_rate.get());
    let window = ((options.window_s * rate).round() as usize).max(1);
    let gate = 10_f64.powf(options.threshold_dbfs / 10.0) * reader.channels as f64;
    // Active window ranges [start, end) in window indices.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut mark = |index: usize, energy: f64, frames: usize| {
        if energy / frames as f64 >= gate {
            match spans.last_mut() {
                Some(last) if last.1 == index => last.1 += 1,
                _ => spans.push((index, index + 1)),
            }
        }
    };
    let (mut energy, mut filled, mut index, mut total) = (0.0_f64, 0, 0, 0);
    while let Some(chunk) = reader.next_chunk()? {
        let frames = chunk.first().map_or(0, Vec::len);
        for i in 0..frames {
            energy += chunk.iter().map(|c| f64::from(c[i]).powi(2)).sum::<f64>();
            filled += 1;
            if filled == window {
                mark(index, energy, filled);
                (energy, filled, index) = (0.0, 0, index + 1);
            }
        }
        total += frames;
    }
    if filled > 0 {
        mark(index, energy, filled);
    }

    let seconds = |w: usize| (w * window).min(total) as f64 / rate;
    let mut regions: Vec<Region> = Vec::new();
    for (start, end) in spans {
        let (start_s, end_s) = (seconds(start), seconds(end));
        match regions.last_mut() {
            Some(last) if start_s - last.end_s < options.min_gap_s => last.end_s = end_s,
            _ => regions.push(Region { start_s, end_s }),
        }
    }
    regions.retain(|r| r.end_s - r.start_s >= options.min_region_s);
    let regions = regions
        .into_iter()
        .map(|r| Region {
            start_s: ms(r.start_s),
            end_s: ms(r.end_s),
        })
        .collect();
    Ok((regions, total))
}

/// Millisecond precision hides float noise such as 2.9999999999999996.
fn ms(s: f64) -> f64 {
    (s * 1e3).round() / 1e3
}

/// One file written by [`export_regions`], with its range in the source in seconds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RegionFile {
    pub path: PathBuf,
    pub start_s: f64,
    pub end_s: f64,
}

/// Writes every region [`activity_regions`] finds in `path` to its own file
/// `<name>_region_<nnn>` in `out_dir`, widened by `pad_s` (0 to 2 s) on both sides within
/// the file and faded in and out over 5 ms so the cuts do not click. Streams the source;
/// `format` defaults to its bit depth. Fails before writing anything if there are more
/// than 500 regions or, without `overwrite`, if a target already exists.
pub fn export_regions(
    path: &Path,
    out_dir: &Path,
    options: &ActivityOptions,
    pad_s: f64,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<Vec<RegionFile>> {
    if !(0.0..=MAX_PAD_S).contains(&pad_s) {
        return Err(Error::InvalidParameter(format!(
            "pad_s must be 0..={MAX_PAD_S}, got {pad_s}"
        )));
    }
    let (regions, total) = scan(path, options)?;
    if regions.len() > MAX_EXPORT_REGIONS {
        return Err(Error::InvalidParameter(format!(
            "{} regions found, at most {MAX_EXPORT_REGIONS} can be exported;             raise min_region_s, min_gap_s or threshold_dbfs",
            regions.len()
        )));
    }
    let mut reader = SourceReader::open(path)?;
    let rate = f64::from(reader.sample_rate.get());
    let format = format.unwrap_or_else(|| OutputFormat::matching(reader.bits_per_sample));
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let frame = |s: f64| ((s * rate).round().max(0.0) as usize).min(total);
    let spans: Vec<(PathBuf, usize, usize)> = regions
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let file = format!("{name}_region_{:03}.{}", i + 1, format.extension());
            (
                out_dir.join(file),
                frame(r.start_s - pad_s),
                frame(r.end_s + pad_s),
            )
        })
        .collect();
    if !overwrite && let Some((existing, ..)) = spans.iter().find(|(p, ..)| p.exists()) {
        return Err(Error::OutputExists(existing.clone()));
    }

    let fade = (FADE_S * rate).round().max(1.0) as f32;
    let (mut next, mut pos, mut files) = (0, 0, Vec::with_capacity(spans.len()));
    // Writers of the regions overlapping the current chunk; padding can make them overlap.
    let mut open: Vec<(StemWriter, usize, usize)> = Vec::new();
    while let Some(chunk) = reader.next_chunk()? {
        let end = pos + chunk.first().map_or(0, Vec::len);
        while let Some((file, start, stop)) = spans.get(next).filter(|s| s.1 < end) {
            let writer = StemWriter::create(
                file.clone(),
                format,
                reader.sample_rate,
                reader.channels,
                &Tags::default(),
                overwrite,
            )?;
            open.push((writer, *start, *stop));
            next += 1;
        }
        for (writer, start, stop) in &mut open {
            let (from, to) = ((*start).max(pos), (*stop).min(end));
            let gain = |f: usize| {
                let edge = (f - *start).min(*stop - 1 - f) as f32;
                (edge / fade).min(1.0)
            };
            let part = chunk
                .iter()
                .map(|c| (from..to).map(|f| c[f - pos] * gain(f)).collect())
                .collect::<Vec<_>>();
            writer.write(&part)?;
        }
        // Padded regions keep their order, so the finished ones are at the front.
        let done = open.iter().take_while(|w| w.2 <= end).count();
        for (writer, ..) in open.drain(..done) {
            files.push(writer.finish()?);
        }
        pos = end;
    }
    for (writer, ..) in open {
        files.push(writer.finish()?);
    }
    Ok(spans
        .into_iter()
        .zip(files)
        .map(|((_, start, stop), path)| RegionFile {
            path,
            start_s: ms(start as f64 / rate),
            end_s: ms(stop as f64 / rate),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const RATE: u32 = 8_000;
    const SECONDS: usize = 7;
    const WINDOW: f64 = 0.05;

    /// Mono file of `SECONDS` with quiet noise (about -66 dBFS) and a loud tone in `tones`.
    fn wav(name: &str, tones: &[(f64, f64)]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("vsplit-activity-{name}.wav"));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        let mut state = 1_u32;
        for i in 0..RATE as usize * SECONDS {
            let t = i as f64 / f64::from(RATE);
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let noise = (state as f32 / u32::MAX as f32 - 0.5) * 2e-3;
            let tone = if tones.iter().any(|&(a, b)| (a..b).contains(&t)) {
                (std::f64::consts::TAU * 440.0 * t).sin() as f32 * 0.5
            } else {
                0.0
            };
            writer.write_sample(noise + tone).unwrap();
        }
        writer.finalize().unwrap();
        path
    }

    fn regions(name: &str, tones: &[(f64, f64)]) -> Vec<Region> {
        activity_regions(&wav(name, tones), &ActivityOptions::default()).unwrap()
    }

    fn assert_near(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= WINDOW,
            "{actual} vs {expected}"
        );
    }

    #[test]
    fn two_tones_give_two_regions_within_one_window() {
        let found = regions("two", &[(1.0, 3.0), (5.0, 6.0)]);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_near(found[0].start_s, 1.0);
        assert_near(found[0].end_s, 3.0);
        assert_near(found[1].start_s, 5.0);
        assert_near(found[1].end_s, 6.0);
    }

    #[test]
    fn a_pause_shorter_than_min_gap_is_merged() {
        let found = regions("gap", &[(1.0, 2.0), (2.2, 3.0)]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_near(found[0].start_s, 1.0);
        assert_near(found[0].end_s, 3.0);
    }

    #[test]
    fn regions_shorter_than_min_region_are_dropped() {
        let found = regions("blip", &[(1.0, 1.1), (4.0, 5.0)]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_near(found[0].start_s, 4.0);
    }

    #[test]
    fn a_region_reaching_the_end_stops_at_the_file_length() {
        let found = regions("end", &[(6.5, 7.5)]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].end_s, SECONDS as f64);
    }

    #[test]
    fn noise_below_the_threshold_gives_no_regions() {
        assert!(regions("quiet", &[]).is_empty());
    }

    fn export(name: &str, tones: &[(f64, f64)], overwrite: bool) -> Result<Vec<RegionFile>> {
        let out = std::env::temp_dir().join(format!("vsplit-export-{name}"));
        std::fs::create_dir_all(&out).unwrap();
        let options = ActivityOptions::default();
        export_regions(&wav(name, tones), &out, &options, 0.05, None, overwrite)
    }

    fn frames(path: &Path) -> usize {
        hound::WavReader::open(path).unwrap().duration() as usize
    }

    #[test]
    fn two_tones_are_exported_as_two_padded_files() {
        let files = export("export-two", &[(0.5, 1.5), (3.0, 4.0)], true).unwrap();
        assert_eq!(files.len(), 2, "{files:?}");
        assert!(
            files[0]
                .path
                .ends_with("vsplit-activity-export-two_region_001.wav")
        );
        assert!(
            files[1]
                .path
                .ends_with("vsplit-activity-export-two_region_002.wav")
        );
        assert_near(files[0].start_s, 0.45);
        assert_near(files[1].end_s, 4.05);
        for file in &files {
            let expected = (file.end_s - file.start_s) * f64::from(RATE);
            assert!(
                (frames(&file.path) as f64 - expected).abs() <= 1.0,
                "{file:?}"
            );
            let samples: Vec<f32> = hound::WavReader::open(&file.path)
                .unwrap()
                .samples::<f32>()
                .map(|s| s.unwrap())
                .collect();
            // Faded in and out, so the cut does not click.
            assert!(samples[0].abs() < 1e-3 && samples[samples.len() - 1].abs() < 1e-3);
        }
    }

    #[test]
    fn padding_stops_at_the_file_bounds() {
        let files = export("export-bounds", &[(0.0, 1.0), (6.5, 7.5)], true).unwrap();
        assert_eq!(files[0].start_s, 0.0);
        assert_eq!(files[1].end_s, SECONDS as f64);
    }

    #[test]
    fn overlapping_padding_writes_both_regions_in_full() {
        let out = std::env::temp_dir().join("vsplit-export-overlap");
        std::fs::create_dir_all(&out).unwrap();
        let path = wav("export-overlap", &[(0.5, 1.5), (3.0, 4.0)]);
        let files =
            export_regions(&path, &out, &ActivityOptions::default(), 1.0, None, true).unwrap();
        assert_near(files[0].end_s, 2.5);
        assert_near(files[1].start_s, 2.0);
        for file in &files {
            let expected = (file.end_s - file.start_s) * f64::from(RATE);
            assert!(
                (frames(&file.path) as f64 - expected).abs() <= 1.0,
                "{file:?}"
            );
        }
    }

    #[test]
    fn silence_exports_nothing() {
        assert!(export("export-quiet", &[], true).unwrap().is_empty());
    }

    #[test]
    fn an_existing_target_without_overwrite_writes_nothing() {
        let tones = [(0.5, 1.5), (3.0, 4.0)];
        let files = export("export-exists", &tones, true).unwrap();
        std::fs::remove_file(&files[0].path).unwrap();
        let result = export("export-exists", &tones, false);
        assert!(matches!(result, Err(Error::OutputExists(_))), "{result:?}");
        assert!(!files[0].path.exists());
    }

    #[test]
    fn too_many_regions_are_rejected() {
        // 700 short blips, one per 80-frame step, each inside its own 40-frame window.
        let tones: Vec<_> = (0..700)
            .map(|i| (i as f64 * 0.01 + 0.001, i as f64 * 0.01 + 0.004))
            .collect();
        let path = wav("export-many", &tones);
        let options = ActivityOptions {
            window_s: 0.005,
            min_region_s: 0.0,
            min_gap_s: 0.0,
            ..Default::default()
        };
        let result = export_regions(&path, &std::env::temp_dir(), &options, 0.0, None, true);
        assert!(
            matches!(&result, Err(Error::InvalidParameter(m)) if m.contains("min_region_s")),
            "{result:?}"
        );
    }

    #[test]
    fn padding_outside_the_range_is_rejected() {
        for pad in [-0.1, 2.5, f64::NAN] {
            let path = wav("export-pad", &[]);
            let options = ActivityOptions::default();
            let result = export_regions(&path, &std::env::temp_dir(), &options, pad, None, true);
            assert!(matches!(result, Err(Error::InvalidParameter(_))), "{pad}");
        }
    }

    #[test]
    fn invalid_options_are_rejected() {
        let path = wav("invalid", &[]);
        for options in [
            ActivityOptions {
                window_s: 0.0,
                ..Default::default()
            },
            ActivityOptions {
                window_s: 11.0,
                ..Default::default()
            },
            ActivityOptions {
                threshold_dbfs: f64::NAN,
                ..Default::default()
            },
            ActivityOptions {
                min_region_s: -1.0,
                ..Default::default()
            },
            ActivityOptions {
                min_gap_s: f64::INFINITY,
                ..Default::default()
            },
        ] {
            let result = activity_regions(&path, &options);
            assert!(
                matches!(result, Err(Error::InvalidParameter(_))),
                "{options:?}"
            );
        }
    }
}
