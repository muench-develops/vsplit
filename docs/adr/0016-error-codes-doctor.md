# ADR-0016: Error codes with recommended action and `doctor`

- Status: Accepted
- Date: 2026-12-12

## Context

Users of other splitters search forums for solutions to out-of-memory, unreadable files or graphics card problems (`docs/user-pain-points.md`). Agents using MCP need errors they can react to without text analysis.

## Decision

- **Code = variant name** of `vsplit_core::Error` in snake_case (`OutOfMemory` becomes `out_of_memory`), derived from the `Debug` name. Renaming a variant is therefore a visible API change.
- **`Error::hint()`** returns a recommended action for every variant; the `match` is exhaustive, so new variants need a hint.
- **One format everywhere:** `ErrorReport {code, message, hint}` as `structuredContent` of MCP tool errors and in the `error` field of `job_status`; the CLI prints the message and a `hint: …` line to stderr.
- **Empty files** (0 bytes or 0 frames according to the header) fail immediately with `empty_audio` instead of writing empty stems.
- **`doctor`** (core, MCP tool, `vsplit doctor [--json]`) checks CPU extensions, RAM, ONNX providers, the model cache against the SHA-256 of the manifest (marker from the installation, no re-hashing of the unpacked files) and write access via a probe file. Missing folders count as writable if the nearest existing parent folder is; `doctor` creates nothing.
- **Providers:** `available` asks the bundled ONNX Runtime, `enabled` says whether vsplit uses it (so far only `cpu`).

## Consequences

- The `error` field of `job_status` is now an object instead of a text.
- `batch` reports keep the error text (field `error` as a string), so that existing `vsplit-batch.json` files stay readable.
