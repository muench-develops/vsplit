//! Model-free split of a stereo file into mid (L+R)/2 and side (L-R)/2.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::audio::SourceReader;
use crate::domain::{OutputFormat, Tags};
use crate::encode::StemWriter;
use crate::error::{Error, Result};
use crate::job::StemLevel;

/// Result of [`mid_side`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MidSideOutcome {
    /// `<name>_mid` and `<name>_side`, both mono.
    pub files: Vec<PathBuf>,
    /// Levels of both files, stem names `mid` and `side`.
    pub levels: Vec<StemLevel>,
    pub notes: Vec<String>,
}

/// Streams the first two channels of `path` into the mono files `<name>_mid` and
/// `<name>_side` in `out_dir`, so that L = M + S and R = M - S. `format` defaults to the
/// bit depth of the input. Existing files are only replaced when `overwrite` is set.
pub fn mid_side(
    path: &Path,
    out_dir: &Path,
    format: Option<OutputFormat>,
    overwrite: bool,
) -> Result<MidSideOutcome> {
    let mut reader = SourceReader::open(path)?;
    if reader.channels < 2 {
        return Err(Error::InvalidParameter(format!(
            "mid/side needs a stereo file, {} has {} channel(s); a mono file is all mid",
            path.display(),
            reader.channels
        )));
    }
    let mut notes = Vec::new();
    if reader.channels > 2 {
        notes.push(format!(
            "only the first two of {} channels were used",
            reader.channels
        ));
    }
    let format = format.unwrap_or_else(|| OutputFormat::matching(reader.bits_per_sample));
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let writer = |part: &str| {
        let file = out_dir.join(format!("{name}_{part}.{}", format.extension()));
        StemWriter::create(
            file,
            format,
            reader.sample_rate,
            1,
            &Tags::default(),
            overwrite,
        )
    };
    let (mut mid, mut side) = (writer("mid")?, writer("side")?);
    while let Some(chunk) = reader.next_chunk()? {
        let (l, r) = (&chunk[0], &chunk[1]);
        let m = l.iter().zip(r).map(|(l, r)| 0.5 * (l + r)).collect();
        let s = l.iter().zip(r).map(|(l, r)| 0.5 * (l - r)).collect();
        mid.write(&[m])?;
        side.write(&[s])?;
    }
    let levels = vec![
        StemLevel::new("mid".to_owned(), mid.level()),
        StemLevel::new("side".to_owned(), side.level()),
    ];
    if levels[1].peak_dbfs.is_none() {
        notes.push("left and right are identical, so the side is silent".to_owned());
    }
    let files = vec![mid.finish()?, side.finish()?];
    Ok(MidSideOutcome {
        files,
        levels,
        notes,
    })
}
