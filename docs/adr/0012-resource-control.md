# ADR-0012: Resource control: priority, threads, pause and ETA

- Status: Accepted
- Date: 2026-12-12

## Context

A separation can take many minutes and blocks the computer or DAW while it runs (`docs/user-pain-points.md`). Users want to run it in the background, pause it and know how long it will still take. The workspace forbids `unsafe` (`unsafe_code = "forbid"`), but the process priority class cannot be set without FFI.

## Decision

- **Priority per thread instead of process class:** `Priority` (default `BelowNormal`, otherwise `Normal`) in `SeparateRequest`. `separate_file_with` lowers the calling thread for the duration of the run and restores it afterwards. The inference threads of ONNX Runtime are created via a custom `ThreadManager` (`ort`) and start with the same priority. Implemented with the crate `thread-priority` (MIT, safe API): on Windows `THREAD_PRIORITY_BELOW_NORMAL`, on Linux a niceness of about 7.
- **Thread count:** `SeparateRequest::threads` limits the intra-op threads of the ONNX sessions (`None` = one thread per core).
- **Pause without busy-wait:** besides "cancelled", `CancellationToken` also carries "paused" (mutex and condvar). `checkpoint()` blocks while paused and reports cancellation. The overlap-add core calls it before every segment, so a pause holds in block and model segments. Progress is kept in the memory of the running job.
- **Job state `paused`:** `JobManager::pause` and `resume` for waiting and running jobs. A paused waiting job keeps its place in the queue and, after starting, occupies its worker until it is resumed.
- **ETA and real-time factor:** the job measures its active runtime without pauses. `rtf` = active time / (progress × audio length), `eta_s` = `rtf` × remaining audio length. The caller passes the audio length with `submit_timed`. Without it there is only `eta_s`, from the same calculation over progress.

## Consequences

- The process and other threads keep their priority. What matters for the computer and DAW is the load of the compute threads, and those are all below normal.
- On Linux, a thread without privileges cannot raise its priority again. A job worker there stays lowered after a `BelowNormal` job (noted in the code as a `shortcut`).
- A pause takes effect only at the next segment. With very long model segments, the running inference still finishes.
- `eta_s` fluctuates at the start while little progress has been measured.
- MCP: `pause_job`, `resume_job` as well as `eta_s` and `rtf` in `job_status` are implemented (ADR-0013).
