# ADR-0021: HT-Demucs is the default model once installed

- Status: Accepted
- Date: 2026-12-13
- Changes: the default-model rule of ADR-0005 and `docs/models.md`

## Context

ADR-0005 made Spleeter 2-Stems the default and kept HT-Demucs opt-in because its pretrained weights are released for research only (facebookresearch/demucs#327). In the maintainer's listening test on 2026-12-13 the HT-Demucs instrumental sounded clearly better, with fewer vocal leftovers (instrumental SDR 7.6 dB instead of 6.7 dB against an official instrumental). The maintainer decided: the project is non-commercial, so `htdemucs` may be the default. The weights are still never shipped, and export and import stay bound to the explicit license acceptance of ADR-0020.

## Decision

- New optional manifest field `preferred` (here `htdemucs`). It must name a listed model.
- `Registry::prefer_installed(cache)` makes `preferred` the default if it is installed with the manifest checksum. CLI, MCP server and UI call it once at startup.
- If it is not installed, `default` (`spleeter-2stems`) stays the default: no download, no `license_not_accepted`, no prompt.
- An explicit choice (`--model`, MCP `select_model`, the model radio in the UI) still wins over the default.
- HT-Demucs has no instrumental stem. `instrumental` is an alias for every model with vocals but no instrumental stem: the mix minus the vocals, sample for sample the `residual` of a vocals run. `list_models`/`list_stems` name it in `stem_aliases`, the sidecar records it, and `residual` next to such an `instrumental` is rejected because it would subtract the instrumental twice. This replaces the earlier `unsupported_stem` error.

## Consequences

- `list_models.default`, `vsplit models list` and the UI preselection follow the install state.
- `recommend_preset` already prefers installed models and uses the default as the next tie-breaker, so it needs no change.
- A model imported while the MCP server runs becomes the default only after a restart; `select_model` covers the session until then.
