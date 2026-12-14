# ADR-0017: Multi-stage pipelines with named tracks

- Status: Accepted
- Date: 2026-12-12

## Context

Lead/backing separation and reverb removal need several passes in a row; users should not have to know the order themselves. Which models compute these steps is still open (license decision by the maintainer).

## Decision

- **Description as data:** `Pipeline { steps, keep_intermediates }`, readable as TOML (`Pipeline::from_toml`) and JSON (serde). Unknown fields and step kinds are errors (`invalid_pipeline`).
- **Named tracks:** the start is `mix`. Each step reads one track and adds fixed output names (`separate`: stem names, `lead_backing`: `lead`/`backing`, `dereverb`: `dry`/`reverb`). Names are unique; duplicates are a validation error instead of an automatic rename.
- **Step interface:** `StepRunner` (step, track, cancellation → output tracks). `run_step` computes `separate` with the real models; `lead_backing` and `dereverb` return `step_unavailable` until models are approved. Tests use test doubles.
- **Controlled abort:** an error becomes `pipeline_step` with step number, kind and cause; files are created only after the last step.
- **Reproducibility:** sidecar `<title>.vsplit-pipeline.json` with the resolved pipeline (stems filled in), SHA-256 of source and models, format, vsplit version.
- **MCP first:** `pipeline_validate`, `pipeline_run` (job like `separate_file`, paths against `VSPLIT_ALLOWED_DIRS`), `list_pipelines` (ready-made pipelines from `builtin_pipelines` with the models and steps they lack; the app offers them as "Mehrstufig").

## Consequences

- The whole song and all tracks are held in memory; block processing follows as soon as real post-processing models exist.
- Two post-processing steps of the same kind in one pipeline (e.g. `dereverb` on `lead` and on `backing`) are not possible yet; that would need freely chosen output names.
- No CLI yet; it follows as a thin layer.
