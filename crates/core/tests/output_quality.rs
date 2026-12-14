use std::f32::consts::TAU;
use std::path::{Path, PathBuf};

use vsplit_core::{
    AudioBuffer, ModelId, ModelInfo, OutputFormat, Registry, SampleRate, Stem, Tags, decode_source,
    match_source, output_info, remix, resample, write_stem,
};

fn rate(hz: u32) -> SampleRate {
    SampleRate::new(hz).unwrap()
}

fn tone(freqs: &[(f32, f32)], hz: u32, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| {
            freqs
                .iter()
                .map(|(f, amp)| amp * (TAU * f * i as f32 / hz as f32).sin())
                .sum()
        })
        .collect()
}

fn out_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn spleeter() -> ModelInfo {
    Registry::builtin()
        .get(&ModelId::new("spleeter-2stems").unwrap())
        .unwrap()
        .clone()
}

#[test]
fn model_output_is_converted_back_to_source_rate_channels_and_length() {
    let source = AudioBuffer::new(
        rate(48_000),
        vec![tone(&[(1_000.0, 0.5)], 48_000, 48_000); 2],
    )
    .unwrap();
    let model_rate = resample(&source, rate(44_100)).unwrap();
    let model_mono = remix(&model_rate, 1).unwrap();

    let restored = match_source(&model_mono, &source).unwrap();

    assert_eq!(restored.sample_rate(), source.sample_rate());
    assert_eq!(restored.num_channels(), 2);
    assert_eq!(restored.frames(), source.frames());
    let mid = &restored.channels()[1][20_000..20_100];
    let expected = &source.channels()[1][20_000..20_100];
    for (x, y) in mid.iter().zip(expected) {
        assert!((x - y).abs() < 0.01, "{x} vs {y}");
    }
}

#[test]
fn default_format_follows_source_bit_depth() {
    assert_eq!(OutputFormat::matching(Some(16)), OutputFormat::Wav16);
    assert_eq!(OutputFormat::matching(Some(24)), OutputFormat::Wav24);
    assert_eq!(OutputFormat::matching(Some(32)), OutputFormat::Wav32Float);
    assert_eq!(OutputFormat::matching(None), OutputFormat::Wav24);
}

#[test]
fn wav_24_bit_48k_in_gives_24_bit_48k_out() {
    let dir = out_dir("quality-24-48");
    let audio =
        AudioBuffer::new(rate(48_000), vec![tone(&[(440.0, 0.5)], 48_000, 4_800); 2]).unwrap();
    let source = write_stem(
        &audio,
        Path::new("in.wav"),
        Stem::Vocals,
        OutputFormat::Wav24,
        &Tags::default(),
        &dir,
        false,
    )
    .unwrap();

    let decoded = decode_source(&source).unwrap();
    let format = OutputFormat::matching(decoded.bits_per_sample);
    let out = write_stem(
        &decoded.audio,
        &source,
        Stem::Instrumental,
        format,
        &decoded.tags,
        &dir,
        false,
    )
    .unwrap();
    let written = decode_source(&out).unwrap();

    assert_eq!(format, OutputFormat::Wav24);
    assert_eq!(written.bits_per_sample, Some(24));
    assert_eq!(written.audio.sample_rate(), rate(48_000));
    assert_eq!(written.audio.num_channels(), 2);
}

#[test]
fn source_tags_are_written_to_wav_and_flac() {
    let dir = out_dir("quality-tags");
    let audio = AudioBuffer::new(rate(44_100), vec![tone(&[(440.0, 0.5)], 44_100, 2_000)]).unwrap();
    let tags = Tags {
        title: Some("Größte Hits".into()),
        artist: Some("Die Band".into()),
        album: Some("Live in Köln".into()),
        date: Some("1999".into()),
        track: Some("7".into()),
        genre: Some("Krautrock".into()),
    };

    let write = |format| {
        write_stem(
            &audio,
            Path::new("song.wav"),
            Stem::Vocals,
            format,
            &tags,
            &dir,
            false,
        )
        .unwrap()
    };

    assert_eq!(
        decode_source(&write(OutputFormat::Flac)).unwrap().tags,
        tags
    );

    // symphonia 0.6.1 parses but drops WAV INFO lists, so check the RIFF bytes directly.
    let wav_path = write(OutputFormat::Wav16);
    let wav = std::fs::read(&wav_path).unwrap();
    let riff_size = u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize;
    assert_eq!(riff_size, wav.len() - 8);
    let info = &wav[wav.windows(4).position(|w| w == b"INFO").unwrap()..];
    let contains = |needle: &[u8]| info.windows(needle.len()).any(|w| w == needle);
    assert!(contains(b"INAM") && contains("Größte Hits".as_bytes()));
    assert!(contains(b"IART") && contains(b"Die Band"));
    assert!(contains(b"IPRD") && contains("Live in Köln".as_bytes()));
    assert!(contains(b"ICRD") && contains(b"1999"));
    assert!(contains(b"ITRK") && contains(b"7\0"));
    assert!(contains(b"IGNR") && contains(b"Krautrock"));
    assert_eq!(
        decode_source(&wav_path).unwrap().audio.frames(),
        audio.frames()
    );
}

#[test]
fn models_report_their_bandwidth() {
    assert_eq!(spleeter().bandwidth_hz, 11_025);
}

#[test]
fn wider_source_than_model_bandwidth_is_flagged() {
    let wide = AudioBuffer::new(
        rate(48_000),
        vec![tone(&[(1_000.0, 0.5), (15_000.0, 0.05)], 48_000, 48_000)],
    )
    .unwrap();

    let info = output_info(&wide, OutputFormat::Flac, &spleeter());

    assert_eq!(info.sample_rate, 48_000);
    assert_eq!(info.channels, 1);
    assert_eq!(info.format, OutputFormat::Flac);
    assert!(info.bandwidth_warning.unwrap().contains("11025"));
}

#[test]
fn narrow_source_has_no_bandwidth_warning() {
    let narrow = AudioBuffer::new(
        rate(48_000),
        vec![tone(&[(1_000.0, 0.5)], 48_000, 48_000); 2],
    )
    .unwrap();
    let low_rate =
        AudioBuffer::new(rate(22_050), vec![tone(&[(10_000.0, 0.5)], 22_050, 22_050)]).unwrap();

    for source in [narrow, low_rate] {
        assert_eq!(
            output_info(&source, OutputFormat::Wav24, &spleeter()).bandwidth_warning,
            None
        );
    }
}

#[test]
fn output_info_serializes_for_mcp() {
    let silent = AudioBuffer::new(rate(44_100), vec![vec![0.0; 100]]).unwrap();

    let json =
        serde_json::to_string(&output_info(&silent, OutputFormat::Wav24, &spleeter())).unwrap();

    assert_eq!(
        json,
        r#"{"sample_rate":44100,"channels":1,"format":"wav24","bandwidth_warning":null}"#
    );
}

#[test]
fn oversized_tags_from_untrusted_sources_are_dropped() {
    let dir = out_dir("quality-long-tags");
    let audio = AudioBuffer::new(rate(44_100), vec![vec![0.0; 100]]).unwrap();
    let tags = Tags {
        title: Some("x".repeat(5_000)),
        artist: Some("ok".into()),
        genre: Some("y".repeat(5_000)),
        ..Tags::default()
    };

    let path = write_stem(
        &audio,
        Path::new("song.wav"),
        Stem::Vocals,
        OutputFormat::Flac,
        &tags,
        &dir,
        false,
    )
    .unwrap();

    let written = decode_source(&path).unwrap().tags;
    assert_eq!(written.title, None);
    assert_eq!(written.artist.as_deref(), Some("ok"));
    assert_eq!(written.genre, None);
}

#[test]
fn a_source_without_tags_gives_stems_without_tag_blocks() {
    let dir = out_dir("quality-no-tags");
    let audio = AudioBuffer::new(rate(44_100), vec![vec![0.0; 100]]).unwrap();
    let write = |format| {
        let path = write_stem(
            &audio,
            Path::new("song.wav"),
            Stem::Vocals,
            format,
            &Tags::default(),
            &dir,
            false,
        )
        .unwrap();
        std::fs::read(path).unwrap()
    };

    assert!(!write(OutputFormat::Wav16).windows(4).any(|w| w == b"LIST"));
    assert!(!write(OutputFormat::Flac).windows(6).any(|w| w == b"vsplit"));
}
