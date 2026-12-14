# ADR-0019: Models without download – local export and import

- Status: Accepted
- Date: 2026-12-13

## Context

The registry (ADR-0005) has so far required an HTTPS URL with a fixed SHA-256 per model. For Open-Unmix UMX-HQ there are only the PyTorch weights (MIT, Zenodo record 3370489), but no trustworthy ONNX download. Own hosting (public repo, Hugging Face) is still open.

## Decision

- `url` in the manifest is optional. A model without `url` is created locally: `tools/export` contains one Python script per model (uv, exactly pinned versions, `uv.lock`) that downloads the open weights, exports them to ONNX, checks the result against PyTorch and prints the SHA-256.
- `ModelCache::import(model, file)` installs a local file if its SHA-256 matches the one in the manifest; available as the MCP tool `import_model` and as `vsplit models import <model> <file>`. The file is copied (archives unpacked as with the download), the import works offline. Via MCP the file must be located in `VSPLIT_ALLOWED_DIRS`.
- `install`/`download_model` reports the error `import_required` for a model without `url`, with a reference to `tools/export`.
- The SHA-256 in the manifest is that of the export with the pinned versions. If the export script or a version changes, the checksum changes; it is then determined again and documented in the PR.

## Consequences

- No hosting, no costs, no external account; exported models are never committed (`*.onnx` in `.gitignore`).
- For such models, users need Python/uv once and download the weights themselves from the original source.
- The import also serves as an offline installation for models with `url`, e.g. on computers without internet.
- If hosting comes later (public repo or Hugging Face), the model gets a `url` with the same checksum; the import remains as a path.
