# ADR-0011: Block-wise processing with a memory budget

- Status: Accepted
- Date: 2026-12-12

## Context

With long recordings, comparable tools run out of memory (`docs/user-pain-points.md`). Until now `separate_file` decoded the whole file and held several complete copies (resampling, stems, residual stem, encoded file) in memory at the same time. The requirement therefore grew linearly with the file length.

## Decision

- `separate_file` reads the source packet by packet (`SourceReader`), separates it in overlapping **blocks** and writes each finished section on immediately (`StemWriter`: WAV via hound, FLAC frame by frame with STREAMINFO corrected afterwards). Files are created as `<name>.part` and renamed only at the end; cancellation or errors leave no partial files.
- The overlap-add core (`segment.rs`) is streaming-capable: it holds at most one segment of input and output and passes finished sections on immediately. The same function splits the model segments internally and the blocks externally; neighboring blocks overlap by a quarter and are crossfaded linearly.
- Block length from `max_memory_mb` (default 2048): per channel and frame, 24 buffers of 4 bytes each are assumed, at least for two channels. Below the minimum block length (2^15 frames) the budget is rejected with `MemoryBudget { min_mb }`.
- If the backend reports out-of-memory (`Error::OutOfMemory`; ONNX Runtime messages about failed allocation are mapped to it), the run restarts with half the block length and records this in `Outcome::notes`. Below the minimum block length the error stands.
- `Outcome::peak_memory_mb` (also in `JobStatus`) is the estimate of the audio buffers for the chosen block length. The model itself (ONNX Runtime) is not included.
- `separate_file_with` takes a `Backend` (closure per block) instead of the model. This way fake backends test the memory limit, seams and out-of-memory without a model.

## Consequences

- Peak heap no longer depends on the file length (test `streaming_memory`: 10 min and 2 h synthetic, same peak value, under an 8 MiB budget).
- Files that fit into one block (with the default budget a good four minutes of stereo at 44.1 kHz) are separated in one piece as before. Longer ones get block seams; the crossfade hides them but costs a quarter of compute time per seam.
- After an out-of-memory restart, progress only rises again once the new run overtakes the old position.
- Mapping ONNX Runtime error texts to out-of-memory is a heuristic and must be checked with GPU providers.
- MCP: `separate_file(max_memory_mb)` and `job_status.peak_memory_mb`/`notes` follow with the MCP tools; `JobStatus` already serializes the fields.
