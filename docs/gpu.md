# GPU acceleration

By default vsplit computes on the CPU. DirectML (Windows, any DirectX 12 GPU) and CUDA (NVIDIA with CUDA/cuDNN installed) are optional Cargo features (ADR-0003):

```powershell
cargo build --release -p vsplit --features directml       # CLI
cargo build --release -p vsplit-mcp --features directml   # MCP server
```

With `directml`, `ort` loads an ONNX Runtime variant with DirectML and copies `DirectML.dll` next to the binary. Without the feature the build stays unchanged.

## Selection

- MCP: parameter `device` (`cpu`, `directml`, `cuda`; default `cpu`) for `separate_file` and `batch_submit`.
- CLI: `--device cpu|directml|cuda` for `separate` and `batch`.
- `doctor` shows per provider `available` (the runtime supports it) and `enabled` (vsplit is built with the feature).

If the requested device is not compiled in or cannot be registered (no driver, no suitable GPU), the job continues on the CPU. The reason is in `notes` of the job (`job_status`) or as `note: …` on stderr of the CLI, e.g. `cuda unavailable (not compiled in), running on the CPU`.

## Benchmark note CPU vs. DirectML

As of 2026-12-12, release build, `vsplit separate --device …`, model `spleeter-2stems`, synthetic stereo signal (tone with vibrato, bass, quiet noise), 44.1 kHz, 16 bit.

| Input | CPU | DirectML (AMD Radeon RX 7900 XT) |
| --- | --- | --- |
| 60 s | 1.5 s | 1.7 s |
| 300 s | 8.0 s (warm; first run 17.0 s) | 3.9 to 4.3 s |

- For short files, setting up the GPU session dominates; from a few minutes of audio on, DirectML is about twice as fast.
- The results are not bit-identical: the model is an FP16 export that the GPU computes in half precision. Distance of the DirectML output from the CPU output (SNR): vocals 27.5 dB, instrumental 46.8 dB; about 0.03 % of the samples differ (> 500 LSB).
- CPU cross-check: the same DirectML build with `--device cpu` takes as long as the build without the feature.
- CUDA was not measured for lack of an NVIDIA GPU.
