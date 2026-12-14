use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use flacenc::bitsink::ByteSink;
use flacenc::component::{BitRepr, MetadataBlockData, Stream, StreamInfo};
use flacenc::config;
use flacenc::error::{Verified, Verify};
use flacenc::source::{Context, Fill, FrameBuf};
use hound::{SampleFormat, WavSpec, WavWriter};

use crate::domain::{AudioBuffer, OutputFormat, SampleRate, Stem, Tags};
use crate::error::{Error, Result};
use crate::flat_peaks::FlatPeakMeter;
use crate::loudness::LoudnessMeter;
use crate::true_peak::TruePeakMeter;

const FORMATS: [OutputFormat; 4] = [
    OutputFormat::Wav16,
    OutputFormat::Wav24,
    OutputFormat::Wav32Float,
    OutputFormat::Flac,
];

/// FLAC metadata block type of a Vorbis comment (RFC 9639).
const FLAC_VORBIS_COMMENT: u8 = 4;

/// Longer tag values (from untrusted sources) are dropped; FLAC blocks cap at 16 MiB anyway.
const MAX_TAG_BYTES: usize = 4096;

/// Bit depth of FLAC output; 24 bit keeps separated stems above 16-bit quality.
const FLAC_BITS: u16 = OutputFormat::Flac.bits_per_sample();

/// Formats [`write_stem`] can produce.
pub fn list_output_formats() -> &'static [OutputFormat] {
    &FORMATS
}

/// Writes `buf` to `<out_dir>/<input file stem>_<stem>.<ext>` and returns that path.
///
/// Title, artist, album, date, track and genre from `tags` are stored as RIFF INFO (WAV) or
/// Vorbis comment (FLAC).
///
/// `out_dir` must be an existing directory. An existing file is only replaced when
/// `overwrite` is set. A failed encode never leaves a partial or truncated file behind.
pub fn write_stem(
    buf: &AudioBuffer,
    input: &Path,
    stem: Stem,
    format: OutputFormat,
    tags: &Tags,
    out_dir: &Path,
    overwrite: bool,
) -> Result<PathBuf> {
    let path = stem_path(input, stem, format, out_dir)?;
    let mut writer = StemWriter::create(
        path,
        format,
        buf.sample_rate(),
        buf.num_channels(),
        tags,
        overwrite,
    )?;
    writer.write(buf.channels())?;
    writer.finish()
}

/// Stem file names without a naming scheme: `<input file stem>_<stem>.<ext>`.
pub const DEFAULT_NAMING: &str = "{title}_{stem}.{ext}";

/// `<out_dir>/<input file stem>_<stem>.<ext>`.
pub(crate) fn stem_path(
    input: &Path,
    stem: Stem,
    format: OutputFormat,
    out_dir: &Path,
) -> Result<PathBuf> {
    named_path(DEFAULT_NAMING, input, stem.as_str(), format, out_dir)
}

/// `<out_dir>/<naming>` with `{title}` (input file stem), `{stem}` and `{ext}` filled in;
/// a path that would leave `out_dir` is refused.
pub(crate) fn named_path(
    naming: &str,
    input: &Path,
    stem: &str,
    format: OutputFormat,
    out_dir: &Path,
) -> Result<PathBuf> {
    validate_naming(naming)?;
    if !out_dir.is_dir() {
        return Err(Error::InvalidOutputDir(out_dir.to_owned()));
    }
    let title = input
        .file_stem()
        .ok_or_else(|| Error::InvalidInputName(input.to_owned()))?
        .to_string_lossy();
    let relative = render(naming, &title, stem, format.extension());
    if !stays_inside(&relative) {
        return Err(Error::InvalidInputName(input.to_owned()));
    }
    Ok(out_dir.join(relative))
}

/// Checks a naming scheme: a relative path with `{title}` and `{stem}`, so files of
/// different inputs and stems never collide, and no other placeholders.
pub fn validate_naming(naming: &str) -> Result<()> {
    let invalid = |why: &str| Err(Error::InvalidNaming(format!("{naming:?} {why}")));
    if !(naming.contains("{title}") && naming.contains("{stem}")) {
        return invalid("needs {title} and {stem}");
    }
    if render(naming, "", "", "").contains(['{', '}']) {
        return invalid("may only use {title}, {stem} and {ext}");
    }
    if !stays_inside(&render(naming, "t", "s", "e")) {
        return invalid("must be a relative path inside the output directory");
    }
    Ok(())
}

/// The title goes in last, so braces in a file name are not read as placeholders.
pub(crate) fn render(naming: &str, title: &str, stem: &str, ext: &str) -> String {
    naming
        .replace("{stem}", stem)
        .replace("{ext}", ext)
        .replace("{title}", title)
}

fn stays_inside(relative: &str) -> bool {
    Path::new(relative)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
}

/// `<out_dir>/<input file stem><suffix>`; `out_dir` must be an existing directory.
pub(crate) fn output_path(input: &Path, out_dir: &Path, suffix: &str) -> Result<PathBuf> {
    if !out_dir.is_dir() {
        return Err(Error::InvalidOutputDir(out_dir.to_owned()));
    }
    let mut name = input
        .file_stem()
        .ok_or_else(|| Error::InvalidInputName(input.to_owned()))?
        .to_owned();
    name.push(suffix);
    Ok(out_dir.join(name))
}

/// Writes `bytes` to `path`; an existing file is only replaced when `overwrite` is set.
pub(crate) fn write_file(path: &Path, bytes: &[u8], overwrite: bool) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .create_new(!overwrite)
        .open(path)
        .map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => Error::OutputExists(path.to_owned()),
            _ => write_err(path, e),
        })?;
    file.write_all(bytes).map_err(|e| write_err(path, e))
}

/// Writes one audio file chunk by chunk into `<path>.part` and renames it on
/// [`finish`](Self::finish), so a failed or cancelled run never leaves a partial file
/// behind and memory use does not grow with the length of the audio.
pub(crate) struct StemWriter {
    path: PathBuf,
    part: Part,
    overwrite: bool,
    tags: Tags,
    sink: Sink,
    channels: usize,
    meter: LevelMeter,
    spool: Option<Spool>,
}

/// Measures the [`Level`] of planar audio chunk by chunk.
#[derive(Debug, Clone)]
pub(crate) struct LevelMeter {
    level: Level,
    loudness: LoudnessMeter,
    true_peak: TruePeakMeter,
    flat_peaks: FlatPeakMeter,
    /// Sum of the samples per channel, for the DC offset.
    sums: Vec<f64>,
}

impl LevelMeter {
    pub(crate) fn new(rate: u32, channels: usize) -> Self {
        Self {
            level: Level::default(),
            loudness: LoudnessMeter::new(rate, channels),
            true_peak: TruePeakMeter::new(channels),
            flat_peaks: FlatPeakMeter::new(channels),
            sums: vec![0.0; channels],
        }
    }

    /// Adds planar `channels` of equal length; with `int_bits`, samples beyond full scale
    /// of that integer format count as clipped.
    pub(crate) fn push(&mut self, channels: &[Vec<f32>], int_bits: Option<u16>) {
        for &x in channels.iter().flatten() {
            self.level.peak = self.level.peak.max(x.abs());
            self.level.sum_squares += f64::from(x) * f64::from(x);
            self.level.samples += 1;
            if int_bits.is_some_and(|bits| clips(x, bits)) {
                self.level.clipped += 1;
            }
        }
        for (sum, channel) in self.sums.iter_mut().zip(channels) {
            *sum += channel.iter().map(|&x| f64::from(x)).sum::<f64>();
        }
        self.loudness.push(channels);
        self.true_peak.push(channels);
        self.flat_peaks.push(channels);
    }

    pub(crate) fn level(&self) -> Level {
        Level {
            lufs: self.loudness.integrated_lufs(),
            lra: self.loudness.loudness_range_lu(),
            true_peak: self.true_peak.peak(),
            dc: self.dc(),
            flat_peaks: self.flat_peaks.count(),
            ..self.level
        }
    }

    fn dc(&self) -> f64 {
        let frames = self.level.samples / self.sums.len().max(1) as u64;
        if frames == 0 {
            return 0.0;
        }
        self.sums
            .iter()
            .map(|sum| (sum / frames as f64).abs())
            .fold(0.0, f64::max)
    }
}

/// Peaks, loudness and number of clipped samples of what a [`StemWriter`] encoded.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Level {
    pub peak: f32,
    pub clipped: u64,
    pub sum_squares: f64,
    pub samples: u64,
    pub lufs: Option<f64>,
    /// Loudness range in LU.
    pub lra: Option<f64>,
    pub true_peak: f32,
    /// Largest absolute mean of a channel.
    pub dc: f64,
    pub flat_peaks: u64,
}

/// Raw interleaved f32 samples held back until the gain is known.
struct Spool {
    // Declared before `part`, so the file is closed before it is removed.
    file: BufWriter<File>,
    part: Part,
    peak: f32,
    loudness: LoudnessMeter,
}

/// Frames per chunk when a spool is encoded.
const REPLAY_FRAMES: usize = 1 << 16;

/// Temporary file that is removed unless it was renamed into place.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        // Gone already after a successful finish.
        let _ = fs::remove_file(&self.0);
    }
}

enum Sink {
    Wav(WavWriter<BufWriter<File>>, OutputFormat),
    Flac(Box<FlacSink>),
}

impl StemWriter {
    /// Starts `path`; an existing file is only replaced when `overwrite` is set.
    pub(crate) fn create(
        path: PathBuf,
        format: OutputFormat,
        rate: SampleRate,
        channels: usize,
        tags: &Tags,
        overwrite: bool,
    ) -> Result<Self> {
        if !overwrite && path.exists() {
            return Err(Error::OutputExists(path));
        }
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(".part");
        let part = Part(path.with_file_name(name));
        let file = File::create(&part.0).map_err(|e| write_err(&part.0, e))?;
        let sink = open_sink(BufWriter::new(file), format, rate, channels, tags)?;
        Ok(Self {
            path,
            part,
            overwrite,
            tags: tags.clone(),
            sink,
            channels,
            meter: LevelMeter::new(rate.get(), channels),
            spool: None,
        })
    }

    /// Holds the samples back in `<path>.spool` until [`finish_scaled`](Self::finish_scaled)
    /// knows the gain, so memory use still does not grow with the length of the audio.
    pub(crate) fn spooled(mut self) -> Result<Self> {
        let mut name = self.path.file_name().unwrap_or_default().to_owned();
        name.push(".spool");
        let path = self.path.with_file_name(name);
        // create_new: never truncate or follow a file or link that is already there.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| write_err(&path, e))?;
        self.spool = Some(Spool {
            file: BufWriter::new(file),
            part: Part(path),
            peak: 0.0,
            loudness: self.meter.loudness.clone(),
        });
        Ok(self)
    }

    /// Peak of the samples held back by [`spooled`](Self::spooled) so far.
    pub(crate) fn spooled_peak(&self) -> f32 {
        self.spool.as_ref().map_or(0.0, |s| s.peak)
    }

    /// Integrated loudness of the samples held back by [`spooled`](Self::spooled) so far.
    pub(crate) fn spooled_lufs(&self) -> Option<f64> {
        self.spool.as_ref()?.loudness.integrated_lufs()
    }

    /// Appends planar `channels` of equal length.
    pub(crate) fn write(&mut self, channels: &[Vec<f32>]) -> Result<()> {
        let Some(spool) = &mut self.spool else {
            return self.encode(channels);
        };
        spool.loudness.push(channels);
        let frames = channels.first().map_or(0, Vec::len);
        let mut bytes = Vec::with_capacity(frames * channels.len() * 4);
        for frame in 0..frames {
            for channel in channels {
                let x = channel[frame];
                spool.peak = spool.peak.max(x.abs());
                bytes.extend_from_slice(&x.to_le_bytes());
            }
        }
        spool
            .file
            .write_all(&bytes)
            .map_err(|e| write_err(&spool.part.0, e))
    }

    fn encode(&mut self, channels: &[Vec<f32>]) -> Result<()> {
        self.meter.push(channels, self.sink.int_bits());
        let frames = channels.first().map_or(0, Vec::len);
        match &mut self.sink {
            Sink::Wav(writer, format) => {
                for frame in 0..frames {
                    for channel in channels {
                        let x = channel[frame];
                        match format {
                            OutputFormat::Wav16 => writer.write_sample(quantize(x, 16)),
                            OutputFormat::Wav24 => writer.write_sample(quantize(x, 24)),
                            _ => writer.write_sample(x),
                        }
                        .map_err(wav_err)?;
                    }
                }
                Ok(())
            }
            Sink::Flac(flac) => flac.write(channels, frames),
        }
    }

    /// Encodes the samples held back by [`spooled`](Self::spooled) times `gain`, so that
    /// [`level`](Self::level) covers everything the file will contain.
    pub(crate) fn encode_spool(&mut self, gain: f32) -> Result<()> {
        match self.spool.take() {
            Some(spool) => self.replay(spool, gain),
            None => Ok(()),
        }
    }

    /// Level of what was encoded so far.
    pub(crate) fn level(&self) -> Level {
        self.meter.level()
    }

    /// Completes the file and moves it to its final path; a spool is encoded unscaled.
    /// Dropping the writer instead leaves no file behind.
    pub(crate) fn finish(mut self) -> Result<PathBuf> {
        self.encode_spool(1.0)?;
        match self.sink {
            Sink::Wav(writer, _) => {
                writer.finalize().map_err(wav_err)?;
                append_riff_info(&self.part.0, &self.tags)?;
            }
            Sink::Flac(flac) => flac.finish().map_err(|e| write_err(&self.part.0, e))?,
        }
        if !self.overwrite && self.path.exists() {
            return Err(Error::OutputExists(self.path));
        }
        fs::rename(&self.part.0, &self.path).map_err(|e| write_err(&self.path, e))?;
        Ok(self.path)
    }

    fn replay(&mut self, spool: Spool, gain: f32) -> Result<()> {
        let err = |e| write_err(&spool.part.0, e);
        let mut file = spool.file.into_inner().map_err(|e| err(e.into_error()))?;
        file.seek(SeekFrom::Start(0)).map_err(err)?;
        let mut reader = BufReader::new(file);
        let n = self.channels;
        let bytes = REPLAY_FRAMES * n * 4;
        let mut chunk = Vec::with_capacity(bytes);
        loop {
            chunk.clear();
            (&mut reader)
                .take(bytes as u64)
                .read_to_end(&mut chunk)
                .map_err(err)?;
            if chunk.is_empty() {
                return Ok(());
            }
            let samples: Vec<f32> = chunk
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&b| f32::from_le_bytes(b) * gain)
                .collect();
            let planar: Vec<Vec<f32>> = (0..n)
                .map(|c| samples.iter().skip(c).step_by(n).copied().collect())
                .collect();
            self.encode(&planar)?;
        }
    }
}

impl Sink {
    /// Bit depth of an integer format, `None` for float samples, which are never clipped.
    fn int_bits(&self) -> Option<u16> {
        match self {
            Self::Wav(_, OutputFormat::Wav16) => Some(16),
            Self::Wav(_, OutputFormat::Wav24) => Some(24),
            Self::Wav(..) => None,
            Self::Flac(_) => Some(FLAC_BITS),
        }
    }
}

fn open_sink(
    out: BufWriter<File>,
    format: OutputFormat,
    rate: SampleRate,
    channels: usize,
    tags: &Tags,
) -> Result<Sink> {
    let channel_count = u16::try_from(channels)
        .map_err(|_| Error::Encode(format!("too many channels: {channels}")))?;
    let (bits, sample_format) = match format {
        OutputFormat::Wav16 => (16, SampleFormat::Int),
        OutputFormat::Wav24 => (24, SampleFormat::Int),
        OutputFormat::Wav32Float => (32, SampleFormat::Float),
        OutputFormat::Flac => {
            return Ok(Sink::Flac(Box::new(FlacSink::new(
                out, rate, channels, tags,
            )?)));
        }
    };
    let spec = WavSpec {
        channels: channel_count,
        sample_rate: rate.get(),
        bits_per_sample: bits,
        sample_format,
    };
    Ok(Sink::Wav(
        WavWriter::new(out, spec).map_err(wav_err)?,
        format,
    ))
}

/// FLAC encoded frame by frame; STREAMINFO is rewritten with the final values at the end.
struct FlacSink {
    out: BufWriter<File>,
    config: Verified<config::Encoder>,
    info: StreamInfo,
    comment: Option<Vec<u8>>,
    frame: (FrameBuf, Context),
    /// Interleaved samples not yet filling a whole block.
    pending: Vec<i32>,
    block: usize,
}

impl FlacSink {
    fn new(
        mut out: BufWriter<File>,
        rate: SampleRate,
        channels: usize,
        tags: &Tags,
    ) -> Result<Self> {
        let config = config::Encoder::default()
            .into_verified()
            .map_err(|e| flac_err(&e))?;
        let block = config.block_size;
        let bits = usize::from(FLAC_BITS);
        let mut info =
            StreamInfo::new(rate.get() as usize, channels, bits).map_err(|e| flac_err(&e))?;
        info.set_block_sizes(block, block)
            .map_err(|e| flac_err(&e))?;
        let comment = tag_fields(tags).next().map(|_| vorbis_comment(tags));
        let frame = (
            FrameBuf::with_size(channels, block).map_err(|e| flac_err(&e))?,
            Context::new(bits, channels),
        );
        out.write_all(&flac_header(&info, comment.as_deref())?)
            .map_err(|e| Error::Encode(e.to_string()))?;
        Ok(Self {
            out,
            config,
            info,
            comment,
            frame,
            pending: Vec::new(),
            block,
        })
    }

    fn write(&mut self, channels: &[Vec<f32>], frames: usize) -> Result<()> {
        let mut pending = std::mem::take(&mut self.pending);
        pending.extend(
            (0..frames)
                .flat_map(|frame| channels.iter().map(move |c| c[frame]))
                .map(|x| quantize(x, FLAC_BITS)),
        );
        let whole = self.block * channels.len();
        let mut start = 0;
        while pending.len() - start >= whole {
            self.encode(&pending[start..start + whole])?;
            start += whole;
        }
        pending.drain(..start);
        self.pending = pending;
        Ok(())
    }

    fn encode(&mut self, interleaved: &[i32]) -> Result<()> {
        self.frame
            .fill_interleaved(interleaved)
            .map_err(|e| flac_err(&e))?;
        let number = self.frame.1.current_frame_number().unwrap_or(0);
        let frame =
            flacenc::encode_fixed_size_frame(&self.config, &self.frame.0, number, &self.info)
                .map_err(|e| flac_err(&e))?;
        self.info.update_frame_info(&frame);
        let mut sink = ByteSink::new();
        frame.write(&mut sink).map_err(|e| flac_err(&e))?;
        self.out
            .write_all(sink.as_slice())
            .map_err(|e| Error::Encode(e.to_string()))
    }

    fn finish(mut self: Box<Self>) -> std::io::Result<()> {
        let to_io = |e: Error| std::io::Error::other(e.to_string());
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            self.encode(&rest).map_err(to_io)?;
        }
        self.info.set_md5_digest(&self.frame.1.md5_digest());
        // flacenc counts the short last block as minimum block size; RFC 9639 excludes it, and
        // decoders (symphonia) then misread the stream as variable-blocksize.
        let max = self.info.max_block_size();
        self.info
            .set_block_sizes(max, max)
            .map_err(|e| to_io(flac_err(&e)))?;
        let header = flac_header(&self.info, self.comment.as_deref()).map_err(to_io)?;
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&header)?;
        self.out.flush()
    }
}

/// `fLaC`, STREAMINFO and an optional Vorbis comment; its length never changes, so the
/// final version overwrites the first in place.
fn flac_header(info: &StreamInfo, comment: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut stream = Stream::with_stream_info(info.clone());
    if let Some(comment) = comment {
        let block = MetadataBlockData::new_unknown(FLAC_VORBIS_COMMENT, comment)
            .map_err(|e| flac_err(&e))?;
        stream.add_metadata_block(block);
    }
    let mut sink = ByteSink::new();
    stream.write(&mut sink).map_err(|e| flac_err(&e))?;
    Ok(sink.into_inner())
}

/// Appends a `LIST/INFO` chunk with the present tags to the WAV file at `path` and fixes the RIFF
/// size.
fn append_riff_info(path: &Path, tags: &Tags) -> Result<()> {
    let mut info = b"INFO".to_vec();
    for (id, _, value) in tag_fields(tags) {
        push_riff_chunk(&mut info, id, &[value.as_bytes(), &[0]].concat())?;
    }
    if info.len() == 4 {
        return Ok(());
    }
    let io = |e| write_err(path, e);
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(io)?;
    let len = file.seek(SeekFrom::End(0)).map_err(io)?;
    let mut list = vec![0; (len % 2) as usize];
    push_riff_chunk(&mut list, b"LIST", &info)?;
    file.write_all(&list).map_err(io)?;
    let riff_size = riff_len(len as usize + list.len() - 8)?;
    file.seek(SeekFrom::Start(4)).map_err(io)?;
    file.write_all(&riff_size.to_le_bytes()).map_err(io)
}

/// Present tags as (RIFF INFO id, Vorbis comment key, value).
fn tag_fields(tags: &Tags) -> impl Iterator<Item = (&'static [u8; 4], &'static str, &str)> {
    [
        (b"INAM", "TITLE", &tags.title),
        (b"IART", "ARTIST", &tags.artist),
        (b"IPRD", "ALBUM", &tags.album),
        (b"ICRD", "DATE", &tags.date),
        (b"ITRK", "TRACKNUMBER", &tags.track),
        (b"IGNR", "GENRE", &tags.genre),
    ]
    .into_iter()
    .filter_map(|(id, key, value)| Some((id, key, value.as_deref()?)))
    .filter(|(_, _, value)| value.len() <= MAX_TAG_BYTES)
}

fn push_riff_chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) -> Result<()> {
    out.extend_from_slice(id);
    out.extend_from_slice(&riff_len(data.len())?.to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    Ok(())
}

fn riff_len(len: usize) -> Result<u32> {
    u32::try_from(len).map_err(|_| Error::Encode("WAV exceeds 4 GiB".into()))
}

/// Vorbis comment block body: little-endian lengths, `KEY=value` entries.
fn vorbis_comment(tags: &Tags) -> Vec<u8> {
    let entries: Vec<String> = tag_fields(tags)
        .map(|(_, key, value)| format!("{key}={value}"))
        .collect();
    let mut out = Vec::new();
    push_vorbis_string(&mut out, "vsplit");
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for entry in &entries {
        push_vorbis_string(&mut out, entry);
    }
    out
}

fn push_vorbis_string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn wav_err(e: hound::Error) -> Error {
    Error::Encode(e.to_string())
}

fn flac_err(e: &dyn std::fmt::Debug) -> Error {
    Error::Encode(format!("{e:?}"))
}

fn write_err(path: &Path, e: std::io::Error) -> Error {
    Error::Write {
        path: path.to_owned(),
        reason: e.to_string(),
    }
}

/// Scales `x` (nominally -1..1) to a signed `bits`-wide integer, clipping out-of-range values.
fn quantize(x: f32, bits: u16) -> i32 {
    let full_scale = (1_i64 << (bits - 1)) as f32;
    (x * full_scale)
        .round()
        .clamp(-full_scale, full_scale - 1.0) as i32
}

/// Whether [`quantize`] clips `x`.
fn clips(x: f32, bits: u16) -> bool {
    let full_scale = (1_i64 << (bits - 1)) as f32;
    let v = (x * full_scale).round();
    v > full_scale - 1.0 || v < -full_scale
}
