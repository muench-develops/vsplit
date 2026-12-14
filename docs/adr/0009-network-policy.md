# ADR-0009: Network policy – local, offline-capable, no telemetry

- Status: Accepted
- Date: 2026-12-12

## Context

Users load unreleased music and client material. Online splitters store uploads, pass them on to service providers or use them for training (`docs/user-pain-points.md`). vsplit processes everything locally; this should be verifiable and switchable off.

## Decision

- The only network access is the explicitly triggered model download (ADR-0008, HTTPS, SHA-256).
- No telemetry, no crash reports, no uploads. `NetworkPolicy` in `core` reports this in machine-readable form (`telemetry`, `crash_reports`, `uploads` always `false`).
- `VSPLIT_OFFLINE=1` (also `true`, `yes`, `on`) switches off every network access: `ModelCache::with_policy` rejects downloads before a connection is established. The CLI switch `--offline` and the MCP tool `network_policy` build on this API.
- A test checks that network code (`ureq`, `std::net`, …) only appears in `crates/core/src/download.rs`.

## Consequences

- New network functions need their own ADR and an adjustment of the source code test.
- Dependencies with built-in telemetry are excluded.
