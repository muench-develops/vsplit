# Model export

Scripts that convert open model weights into the ONNX form vsplit expects (ADR-0019). The exported files are never committed.

## Open-Unmix UMX-HQ

Weights: MIT, Zenodo record 3370489 (sigsep/open-unmix-pytorch). The script downloads them from the original source through the `openunmix` package.

```powershell
cd tools/export
uv run umx_hq.py --out $env:TEMP\umx-hq.onnx
vsplit models import umx-hq $env:TEMP\umx-hq.onnx
```

The script checks the ONNX model against PyTorch (with a different frame count than at export) and prints the SHA-256. It must match the one in `crates/core/models.toml`, otherwise `vsplit models import` rejects the file. All versions are pinned in `pyproject.toml` and `uv.lock`, because the exported bytes depend on them.

Tensors: input `mix` `(1, 2, 2049, frames)` with STFT magnitudes (n_fft 4096, hop 1024, Hann), output `stems` `(4, 1, 2, 2049, frames)` in the order vocals, drums, bass, other.

## HT-Demucs v4 (htdemucs, htdemucs_6s)

Weights: according to the author for research purposes only (facebookresearch/demucs#327), the code is MIT. The script downloads the original weights through the `demucs` package and only starts with `--accept-license`; the import also requires the confirmation (ADR-0020).

```powershell
cd tools/export
uv run htdemucs.py --model htdemucs --accept-license --out $env:TEMP\htdemucs.onnx
vsplit models import htdemucs $env:TEMP\htdemucs.onnx --accept-license
```

For six stems use `--model htdemucs_6s` and `vsplit models import htdemucs-6s …`. The script replaces the complex-valued steps of the model with real-valued ones, checks the ONNX model against the unchanged PyTorch model and prints the SHA-256.

Tensors: input `mix` `(1, 2, 343980)` with a stereo segment of 7.8 s at 44.1 kHz (pad shorter segments with zeros), output `stems` `(1, stems, 2, 343980)` in the order drums, bass, other, vocals (6 stems: plus guitar, piano).
