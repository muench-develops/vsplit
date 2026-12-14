# ADR-0020: Explicit license acceptance for restricted weights

- Status: Accepted
- Date: 2026-12-13

## Context

HT-Demucs v4 delivers the best separation quality, but according to the author its pretrained weights are released for research purposes only (facebookresearch/demucs#327). The ticket requires that such models are only downloaded after explicit confirmation (MCP parameter `accept_license`, CLI flag). `commercial_use = false` alone is not enough for this: the default model Spleeter carries it too (cautiously, because of unclear weights) and should stay usable without asking.

## Decision

- New manifest field `requires_license_acceptance` (default `false`). Otherwise `ModelInfo::check_license(accepted)` reports `license_not_accepted`.
- `download_model` and `import_model` (MCP) take `accept_license` (default `false`); `vsplit models download|import` have `--accept-license`. The check runs before the download or import.
- Export scripts in `tools/export` that download such weights only start with `--accept-license`.
- An already installed model runs without renewed confirmation; the confirmation applies to acquiring the weights.

## Consequences

- `list_models` shows `requires_license_acceptance` and `license_note`, so that clients can display the license before confirmation.
- Automatic installations (e.g. in jobs) go through `ModelCache::install`, which does not check itself; for models without `url` it aborts with `import_required` anyway. If a model requiring confirmation gets a `url`, the check must apply there too.
