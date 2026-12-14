# ADR-0006: Audio input and output

- Status: Accepted
- Date: 2026-12-12

## Context

Many input formats, lossless output.

## Decision

Decoding with `symphonia` (WAV, FLAC, MP3, AAC/M4A/MP4/MOV containers, OGG/Vorbis, MKV/WebM, in each case the first audio track of video files), resampling with `rubato`, WAV output with `hound` (16/24 bit, 32 bit float), FLAC output with a pure Rust encoder (`flacenc`, Apache-2.0, 24 bit). MP3 output later via a separate ADR, because of LGPL dependencies.

## Consequences

- No external ffmpeg dependency for the core.
