# ADR-0015: Batch processing with a queue in the output folder

- Status: Accepted
- Date: 2026-12-12

## Context

Whole folders or playlists should be separated unattended. A cancellation or restart must not recompute finished files, an error must not hold up the rest, and existing files must never be lost.

## Decision

- **One job per file** in the existing job manager (ADR-0013). Errors, cancellation and progress apply per entry; `vsplit-core::Batch` only holds the list of entries.
- **Queue as JSON in the output folder** (`vsplit-batch.json`), replaced via a temporary file after every state change. The file is also the report (`counts`, `entries`). No central state in the user profile: the output folder identifies the batch, whoever opens it again resumes it.
- **Resume:** `running` and `cancelled` become `pending` again on opening; `done` and `failed` stay. Failed entries only run again on explicit request (`batch_retry_failed`).
- **Naming scheme** `{title}`, `{stem}`, `{ext}` relative to the output folder, default `{title}/{stem}.{ext}`; as an optional field `naming` in `SeparateRequest`, if not given `{title}_{stem}.{ext}` stays as before. Paths that leave the output folder are an error.
- **Never overwrite:** a batch always sets `overwrite` to `false`.
- **Inputs:** folder (audio files directly in it), pattern with `*`/`?` in the last path component, M3U/M3U8, single file. A small own pattern matcher instead of a new dependency.
- **MCP:** `batch_submit`, `batch_status`, `batch_cancel`, `batch_retry_failed`; every resolved input is checked against `VSPLIT_ALLOWED_DIRS`, playlist entries too.

## Consequences

- Two concurrent batches in the same output folder would write the same file; the second entry then fails on existing files, no data is lost.
- Only the CLI sets parallelism (`--jobs`, default 1); the MCP server uses its single worker.
