# ADR-0010: Quality measurement with SDR, SI-SDR and synthetic test mixes

- Status: Accepted
- Date: 2026-12-12

## Context

Users describe separation results as thin, watery or with leftover vocals (`docs/user-pain-points.md`). Without measurement, models and changes cannot be compared. Public datasets (e.g. MUSDB18) have their own, partly non-commercial licenses; whether they may be used is the maintainer's decision.

## Decision

- Metrics in `core` (`quality.rs`): **SDR** as the ratio of reference energy to error energy (definition of the Music Demixing Challenge, without the distortion filters of BSS Eval v4) and **SI-SDR** after Le Roux et al. (2019, "SDR – half-baked or well done?"). Multichannel: channels are concatenated.
- Reference directory: one subfolder per case with `mixture.wav` and `<stem>.wav`. `evaluate_separation` scores every stem the model supports and for which a reference exists, and measures compute time and real-time factor (separation only).
- Test data: until the decision on public datasets, only self-synthesized, deterministic mixes (`write_test_mixes`).
- Report as JSON (`QualityReport`, serde); `QualityReport::below(min_sdr)` returns regressions. The model test `quality_report_for_spleeter` writes `target/quality-report.json`, threshold via `VSPLIT_MIN_SDR` (default −6 dB). In CI it runs as a separate, non-blocking job.

## Consequences

- Absolute values on synthetic mixes say little about real music; they serve the relative comparison between models and versions.
- SDR scores silence against signal at 0 dB; separate tests check that stems are not silent.
- The MCP tool `evaluate_separation(reference_dir, model)` follows with the MCP server, input paths are validated there.
