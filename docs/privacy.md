# Privacy and network

vsplit separates audio exclusively on your own machine. Decision and rationale: `docs/adr/0009-network-policy.md`.

## What the tool never does

- Upload audio, stems, file names or metadata.
- Send telemetry, usage statistics or crash reports. The telemetry of ONNX Runtime is explicitly switched off when a model is loaded.
- Go online without an explicit request. The only network access is the requested model download over HTTPS; every file is checked against the SHA-256 checksum from the manifest.
- Open any connection at all in offline mode.

## Offline mode

`VSPLIT_OFFLINE=1` (also `true`, `yes`, `on`) blocks all network access. Then only models that are already installed can be used; a missing model results in a clear error instead of a download. The CLI switch `--offline` and the MCP tool `network_policy` follow later.

## Temporary files

The model download writes `<id>.part` and `<id>.staging` into the model cache and deletes both after success or failure. Intermediate files of the separation will in future live in the job folder.
