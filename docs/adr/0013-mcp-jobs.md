# ADR-0013: MCP jobs: permitted folders and progress

- Status: Accepted
- Date: 2026-12-12

## Context

With `separate_file` the MCP server reads files and writes stems to paths an agent specifies. An agent can be wrong or be steered by prompt injection; the server must therefore not touch arbitrary paths (CLAUDE.md, section Security). In addition, the progress of long jobs should be visible via MCP. According to the specification, MCP progress notifications belong to a request that is still running, but `separate_file` answers immediately with the `job_id`.

## Decision

- **Permitted folders:** `VSPLIT_ALLOWED_DIRS` (separated like `PATH`, on Windows `;`) names the folders in which the input file and the output folder must be located. Both paths are resolved with `canonicalize` before the check (`..`, links), then a permitted folder must be a prefix at component level. The job works with the resolved paths.
- **Closed by default:** without the variable or without an existing folder, `separate_file` rejects every path, with an error that names the variable.
- **Same error for missing and foreign:** a non-existent path and a path outside produce the same error `PathNotAllowed`, so that a client cannot probe which files exist outside.
- **Progress via `wait_job`:** `separate_file` stays non-blocking. `wait_job` waits for a job to finish, polls the status every 50 ms and sends a progress notification (`progress` 0..1, `total` 1) when progress rises, if the request carries a `progressToken`. `job_status` remains for plain polling.
- **One job at a time:** the server starts the `JobManager` with one worker, because a separation already uses all cores.
- **Testability:** `Server::with_runner` replaces the real separation with a function; this way the tests check jobs, cancellation, pause and progress without a model download.

## Consequences

- Users must set `VSPLIT_ALLOWED_DIRS` in the MCP configuration, otherwise `separate_file` is unusable (README).
- Between check and open, a local process could swap a folder for a link; for a local single-user service this is accepted.
- On Windows, `canonicalize` returns paths with the prefix `\?\`; they appear like that in `outputs`.
- If the client aborts `wait_job`, the job keeps running; cancel only via `cancel_job`.
