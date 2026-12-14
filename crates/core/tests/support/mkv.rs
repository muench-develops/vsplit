//! Writes tiny Matroska/WebM files for tests, following the public EBML and Matroska
//! element specifications (RFC 8794, RFC 9559).
// Shared by several test crates; not each one writes every track kind.
#![allow(dead_code)]

use std::path::Path;

/// What the single track of the file holds.
pub enum Track<'a> {
    /// Interleaved 16-bit little-endian PCM.
    Pcm16 {
        rate: u32,
        channels: u16,
        samples: &'a [i16],
    },
    /// An Opus track header with one dummy packet.
    Opus,
    /// A video track only, no audio.
    Video,
}

/// Writes `track` into a Matroska file (`doc_type` "matroska" or "webm") at `path`.
pub fn write(path: &Path, doc_type: &str, track: Track) {
    let header = element(0x1A45_DFA3, &element(0x4282, doc_type.as_bytes()));
    let info = element(
        0x1549_A966,
        &[
            element(0x2A_D7B1, &uint(1_000_000)),
            element(0x4D80, b"vsplit-test"),
            element(0x5741, b"vsplit-test"),
        ]
        .concat(),
    );
    let (entry, block) = match track {
        Track::Pcm16 {
            rate,
            channels,
            samples,
        } => {
            let audio = [
                element(0xB5, &f64::from(rate).to_be_bytes()),
                element(0x9F, &uint(u64::from(channels))),
                element(0x6264, &uint(16)),
            ]
            .concat();
            let entry = [
                element(0x83, &uint(2)),
                element(0x86, b"A_PCM/INT/LIT"),
                element(0xE1, &audio),
            ]
            .concat();
            let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
            (entry, data)
        }
        Track::Opus => {
            let audio = [
                element(0xB5, &48_000_f64.to_be_bytes()),
                element(0x9F, &uint(2)),
            ]
            .concat();
            let mut head = b"OpusHead".to_vec();
            head.extend([1, 2, 0, 0, 0x80, 0xBB, 0, 0, 0, 0, 0]);
            let entry = [
                element(0x83, &uint(2)),
                element(0x86, b"A_OPUS"),
                element(0x63A2, &head),
                element(0xE1, &audio),
            ]
            .concat();
            (entry, vec![0xFC, 0xFF, 0xFE])
        }
        Track::Video => {
            let video = [element(0xB0, &uint(2)), element(0xBA, &uint(2))].concat();
            let entry = [
                element(0x83, &uint(1)),
                element(0x86, b"V_UNCOMPRESSED"),
                element(0xE0, &video),
            ]
            .concat();
            (entry, vec![0; 12])
        }
    };
    let entry = [element(0xD7, &uint(1)), element(0x73C5, &uint(1)), entry].concat();
    let tracks = element(0x1654_AE6B, &element(0xAE, &entry));
    // SimpleBlock: track 1, relative timestamp 0, keyframe flag.
    let simple_block = [&[0x81, 0, 0, 0x80][..], &block].concat();
    let cluster = element(
        0x1F43_B675,
        &[element(0xE7, &uint(0)), element(0xA3, &simple_block)].concat(),
    );
    let segment = element(0x1853_8067, &[info, tracks, cluster].concat());
    std::fs::write(path, [header, segment].concat()).unwrap();
}

/// An EBML element: ID bytes, an 8-byte size, the payload.
fn element(id: u32, payload: &[u8]) -> Vec<u8> {
    let id_bytes = id.to_be_bytes();
    let skip = id_bytes.iter().take_while(|&&b| b == 0).count();
    let mut out = id_bytes[skip..].to_vec();
    out.push(0x01);
    out.extend(&(payload.len() as u64).to_be_bytes()[1..]);
    out.extend(payload);
    out
}

fn uint(value: u64) -> Vec<u8> {
    value.to_be_bytes().to_vec()
}
