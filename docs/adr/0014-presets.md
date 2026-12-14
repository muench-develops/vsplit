# ADR-0014: Presets choose model and stems

- Status: Accepted
- Date: 2026-12-12

## Context

Anyone who only wants to "remove vocals" should not need to know a model, stems or a format. Which model fits depends on what the registry knows, what is already installed and how much RAM the computer has. The choice must be reproducible so that agents and tests can rely on it.

## Decision

- **Four presets** in `vsplit-core` (`Preset`): `instrumental` (writes `instrumental`), `acapella` (`vocals`), `drums_only` (`drums`), `four_stems` (`vocals`, `drums`, `bass`, `other`).
- **Selection (`recommend`):** candidates are all registry models that deliver the stems of the preset. Order of criteria: fits into RAM (`memory_mb` at most the main memory; `unknown` counts as fitting), is installed, is the (session) default model, is commercially usable, smallest `id`. No models are fixed per preset; this way the license decision stays with the registry and the default model (`docs/models.md`).
- **Hardware** is a value (`Hardware { memory_mb }`) that the server determines once via `sysinfo`; tests set it directly. GPU follows later.
- **Format and overlap** keep their default values (bit depth of the source, a quarter of the segment). Explicit parameters of `separate_file` (`model`, `stems`, `format` …) take precedence over the preset.
- **MCP:** `recommend_preset(goal)` returns model, stems, `installed` and a one-sentence reason; `separate_file(preset=…)` uses the same selection.

## Consequences

- As long as the registry only knows Spleeter 2-stems, `drums_only` and `four_stems` report the error `NoModelForPreset`; with Open-Unmix they work without a code change.
- An installed model beats a better-licensed one that would first have to be downloaded. Since only explicitly downloaded models are installed, the choice stays with the user.
