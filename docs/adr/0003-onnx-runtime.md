# ADR-0003: Inference with ONNX Runtime via ort

- Status: Accepted
- Date: 2026-12-12

## Context

Open separation models are mostly available as PyTorch or TensorFlow checkpoints, many also as ONNX exports.

## Decision

Inference via the crate `ort` (MIT/Apache-2.0) with ONNX Runtime. CPU is the default; DirectML (Windows) and CUDA come as optional Cargo features with automatic CPU fallback. Models are loaded as ONNX only.

## Consequences

- One inference path for all models.
- Exports of models that are not available run through `tools/export` (uv, PyTorch only there).
