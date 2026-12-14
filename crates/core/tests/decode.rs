use std::f32::consts::TAU;
use std::path::PathBuf;
use std::time::Duration;

use hound::{SampleFormat, WavSpec, WavWriter};
use vsplit_core::{AUDIO_EXTENSIONS, Error, audio_duration, decode};

fn tmp(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name)
}

fn sine(i: usize, rate: u32) -> f32 {
    0.5 * (TAU * 440.0 * i as f32 / rate as f32).sin()
}

/// Writes a 16-bit WAV; channel `c` of frame `i` is `sine(i) * (c + 1) / channels`.
fn write_wav16(name: &str, channels: u16, rate: u32, frames: usize) -> PathBuf {
    let path = tmp(name);
    let spec = WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut w = WavWriter::create(&path, spec).unwrap();
    for i in 0..frames {
        for c in 0..channels {
            let v = sine(i, rate) * f32::from(c + 1) / f32::from(channels);
            w.write_sample((v * f32::from(i16::MAX)) as i16).unwrap();
        }
    }
    w.finalize().unwrap();
    path
}

#[test]
fn stereo_wav_stays_stereo_with_rate_duration_and_samples() {
    let path = write_wav16("stereo.wav", 2, 44_100, 22_050);
    let buf = decode(&path).unwrap();

    assert_eq!(buf.num_channels(), 2);
    assert_eq!(buf.sample_rate().get(), 44_100);
    assert_eq!(buf.frames(), 22_050);
    assert_eq!(buf.duration(), Duration::from_millis(500));
    for i in [0, 1, 100, 22_049] {
        let expected = sine(i, 44_100);
        assert!((buf.channel(0).unwrap()[i] - expected / 2.0).abs() < 1e-3);
        assert!((buf.channel(1).unwrap()[i] - expected).abs() < 1e-3);
    }
}

#[test]
fn audio_duration_reads_the_length_from_the_header() {
    let path = write_wav16("duration.wav", 2, 8_000, 4_000);
    assert_eq!(
        audio_duration(&path).unwrap(),
        Some(Duration::from_millis(500))
    );
    assert!(matches!(
        audio_duration(&tmp("no-such.wav")),
        Err(Error::Open { .. })
    ));
}

#[test]
fn mono_wav_is_detected_as_mono() {
    let path = write_wav16("mono.wav", 1, 22_050, 2_205);
    let buf = decode(&path).unwrap();

    assert_eq!(buf.num_channels(), 1);
    assert_eq!(buf.sample_rate().get(), 22_050);
    assert_eq!(buf.duration(), Duration::from_millis(100));
}

#[test]
fn float_wav_keeps_values_and_rate() {
    let path = tmp("float.wav");
    let spec = WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut w = WavWriter::create(&path, spec).unwrap();
    for v in [0.25_f32, -0.75, 1.0] {
        w.write_sample(v).unwrap();
    }
    w.finalize().unwrap();

    let buf = decode(&path).unwrap();
    assert_eq!(buf.sample_rate().get(), 48_000);
    assert_eq!(buf.channel(0).unwrap(), &[0.25, -0.75, 1.0]);
}

#[test]
fn missing_file_names_the_path() {
    let path = tmp("does-not-exist.wav");
    let err = decode(&path).unwrap_err();

    assert!(matches!(err, Error::Open { .. }), "{err:?}");
    assert!(err.to_string().contains("does-not-exist.wav"), "{err}");
}

#[test]
fn garbage_file_is_reported_as_unsupported_format() {
    let path = tmp("garbage.mp3");
    std::fs::write(&path, b"this is not audio at all, just text bytes").unwrap();
    let err = decode(&path).unwrap_err();

    assert!(matches!(err, Error::UnsupportedFormat { .. }), "{err:?}");
    assert!(err.to_string().contains("garbage.mp3"), "{err}");
    assert!(
        err.to_string().contains("probe"),
        "symphonia reason kept: {err}"
    );
    assert_eq!(err.code(), "unsupported_format");
}

#[test]
fn truncated_header_is_an_error_not_a_panic() {
    let full = write_wav16("full.wav", 2, 44_100, 100);
    let path = tmp("truncated.wav");
    std::fs::write(&path, &std::fs::read(full).unwrap()[..20]).unwrap();

    assert!(decode(&path).is_err());
}

#[path = "support/mkv.rs"]
mod mkv;

fn pcm16(frames: usize, channels: u16, rate: u32) -> Vec<i16> {
    (0..frames)
        .flat_map(|i| (0..channels).map(move |_| (sine(i, rate) * f32::from(i16::MAX)) as i16))
        .collect()
}

#[test]
fn mkv_and_webm_pcm_tracks_are_decoded() {
    for (name, doc_type) in [("pcm.mkv", "matroska"), ("pcm.webm", "webm")] {
        let path = tmp(name);
        let samples = pcm16(800, 2, 8_000);
        mkv::write(
            &path,
            doc_type,
            mkv::Track::Pcm16 {
                rate: 8_000,
                channels: 2,
                samples: &samples,
            },
        );

        let buf = decode(&path).unwrap();
        assert_eq!(buf.num_channels(), 2, "{name}");
        assert_eq!(buf.sample_rate().get(), 8_000, "{name}");
        assert_eq!(buf.frames(), 800, "{name}");
        assert!((buf.channel(1).unwrap()[3] - sine(3, 8_000)).abs() < 1e-3);
    }
}

#[test]
fn video_without_audio_track_is_reported_as_no_audio_track() {
    let path = tmp("video-only.mkv");
    mkv::write(&path, "matroska", mkv::Track::Video);
    let err = decode(&path).unwrap_err();

    assert!(matches!(err, Error::NoAudioTrack(_)), "{err:?}");
    assert!(err.hint().contains("no audio track"), "{}", err.hint());
}

#[test]
fn opus_track_is_unsupported_with_a_conversion_hint() {
    let path = tmp("opus.webm");
    mkv::write(&path, "webm", mkv::Track::Opus);
    let err = decode(&path).unwrap_err();

    assert!(matches!(err, Error::UnsupportedFormat { .. }), "{err:?}");
    assert!(
        err.to_string().contains("codec"),
        "symphonia reason kept: {err}"
    );
    assert!(err.hint().contains("convert"), "{}", err.hint());
}

#[test]
fn audio_extensions_include_video_containers() {
    for ext in ["mp4", "m4v", "mov", "mkv", "webm"] {
        assert!(AUDIO_EXTENSIONS.contains(&ext), "{ext}");
    }
}

/// MPEG-1 Layer III, 128 kbit/s, 44.1 kHz, stereo: 417-byte frames of 1152 samples; all-zero
/// side info decodes to silence.
fn silent_mp3(frames: usize) -> Vec<u8> {
    let mut frame = vec![0_u8; 417];
    frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
    frame.repeat(frames)
}

/// ID3v2.3 tag whose PRIV and APIC payloads are full of frame-sync-like byte pairs.
fn id3v2_with_sync_like_bytes() -> Vec<u8> {
    let noise: Vec<u8> = [
        0xFF, 0xFE, 0x41, 0x00, 0xFF, 0xFB, 0x90, 0x64, 0xFF, 0xF3, 0x18, 0xC4,
    ]
    .repeat(2_000);
    let mut frames = Vec::new();
    for (id, prefix) in [
        (b"PRIV", &b"owner\0"[..]),
        (b"APIC", &b"\0image/jpeg\0\x03\0"[..]),
    ] {
        let size = (prefix.len() + noise.len()) as u32;
        frames.extend_from_slice(id);
        frames.extend_from_slice(&size.to_be_bytes());
        frames.extend_from_slice(&[0, 0]);
        frames.extend_from_slice(prefix);
        frames.extend_from_slice(&noise);
    }
    let size = frames.len() as u32;
    let synchsafe = [21, 14, 7, 0].map(|shift| ((size >> shift) & 0x7F) as u8);
    let mut tag = b"ID3\x03\x00\x00".to_vec();
    tag.extend_from_slice(&synchsafe);
    tag.extend(frames);
    tag
}

#[test]
fn mp3_behind_a_large_id3v2_tag_with_sync_like_bytes_is_decoded() {
    let plain = tmp("plain.mp3");
    std::fs::write(&plain, silent_mp3(40)).unwrap();
    let tagged = tmp("big-id3v2.mp3");
    std::fs::write(
        &tagged,
        [id3v2_with_sync_like_bytes(), silent_mp3(40)].concat(),
    )
    .unwrap();

    let expected = decode(&plain).unwrap();
    let buf = decode(&tagged).unwrap();

    assert_eq!(buf.sample_rate().get(), 44_100);
    assert_eq!(buf.num_channels(), 2);
    assert_eq!(buf.frames(), expected.frames());
    assert_eq!(
        audio_duration(&tagged).unwrap(),
        audio_duration(&plain).unwrap()
    );
}
