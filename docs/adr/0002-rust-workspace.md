# ADR-0002: Rust Cargo workspace

- Status: Accepted
- Date: 2026-12-12

## Context

Audio processing and inference should be fast and memory-safe and ship as a single binary.

## Decision

Rust (stable, edition 2024) as a Cargo workspace with the crates `core`, `mcp`, `cli`, later `ui`. Dependencies only with permissive licenses (MIT, Apache-2.0, BSD, Zlib; MPL-2.0 accepted at file level, e.g. symphonia; Unicode-3.0 for Unicode data, e.g. unicode-ident). Checking with `cargo deny` is planned.

## Consequences

- Fast native binaries for Windows.
- Python only for export tools in `tools/export`.
