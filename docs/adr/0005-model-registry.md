# ADR-0005: Model registry with checksum and license

- Status: Accepted
- Date: 2026-12-12

## Context

Models are large, have different licenses and must not go into the repo.

## Decision

Manifest `models.toml` with id, stems, sample rate, URL, SHA-256, license and `commercial_use`. Download at runtime into a cache directory (`directories` crate), checksum verification is mandatory. Default model: Spleeter 2-stems ONNX; permissive 4-stem model: Open-Unmix UMX-HQ; HT-Demucs and UVR models only opt-in with a license notice (changed by ADR-0021: an installed `htdemucs` becomes the default). Details in `docs/models.md`.

## Consequences

- Reproducible and tamper-proof.
- The license is visible to users and agents at all times.
