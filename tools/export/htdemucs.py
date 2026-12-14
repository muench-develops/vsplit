"""Export HT-Demucs v4 (htdemucs or htdemucs_6s) to one ONNX file.

The Demucs code is MIT, but its author allows the pretrained weights for
research only (facebookresearch/demucs#327), so the script downloads them
only with --accept-license.

Input `mix`: float32 waveform, shape (1, 2, 343980): one 7.8 s training
segment at 44.1 kHz; the caller zero-pads shorter segments.
Output `stems`: float32 waveforms, shape (1, stems, 2, 343980), in the order
of the model's sources (the order of models.toml).

Usage: uv run htdemucs.py --model htdemucs|htdemucs_6s --accept-license [--out FILE]
Then:  vsplit models import htdemucs|htdemucs-6s <out> --accept-license
"""

import argparse
import math
import os
import tempfile
import types

import numpy as np
import onnx
import onnxruntime
import torch
import torch.nn.functional as F
from demucs import htdemucs
from demucs.pretrained import get_model

from umx_hq import sha256

SEGMENT = 343980


def pad1d(x, paddings, mode="constant", value=0.0):
    """demucs pad1d without its data-dependent assert, which torch.export rejects."""
    if mode == "reflect":
        return F.pad(x, paddings, mode=mode)
    return F.pad(x, paddings, mode=mode, value=value)


def mask(self, z, m):
    """HTDemucs._mask for cac=True, but kept real with a trailing (re, im) axis."""
    B, S, _, Fr, T = m.shape
    return m.view(B, S, -1, 2, Fr, T).permute(0, 1, 2, 4, 5, 3)


def overlap_add(frames, hop):
    """Overlap-adds frames (N, T, n_fft) whose n_fft is a multiple of hop."""
    N, T, n_fft = frames.shape
    q = n_fft // hop
    blocks = frames.reshape(N, T, q, hop)
    out = sum(F.pad(blocks[:, :, i], (0, 0, i, q - 1 - i)) for i in range(q))
    return out.reshape(N, (T + q - 1) * hop)


def istft(z, hop, length):
    """torch.istft(normalized=True, center=True, Hann) on real z (N, bins, T, 2).

    The exporter turns torch.istft into an inverse one-sided DFT, which ONNX
    does not allow, so this builds the full spectrum and uses a complex ifft.
    """
    _, bins, T, _ = z.shape
    n_fft = 2 * bins - 2
    mirror = z[:, 1:-1].flip(1) * torch.tensor([1.0, -1.0])
    full = torch.cat([z, mirror], 1).permute(0, 2, 1, 3).contiguous()
    spectrum = torch.view_as_complex(full)
    frames = torch.view_as_real(torch.fft.ifft(spectrum, dim=-1))[..., 0]
    window = torch.hann_window(n_fft)
    y = overlap_add(frames * (window * math.sqrt(n_fft)), hop)
    envelope = overlap_add((window**2).expand(1, T, n_fft), hop)
    start, end = n_fft // 2, n_fft // 2 + length
    return y[:, start:end] / envelope[:, start:end]


def ispec(self, z, length=None, scale=0):
    """HTDemucs._ispec on the real spectrum of `mask`."""
    hl = self.hop_length // (4**scale)
    z = F.pad(z, (0, 0, 0, 0, 0, 1))
    z = F.pad(z, (0, 0, 2, 2))
    pad = hl // 2 * 3
    le = hl * math.ceil(length / hl) + 2 * pad
    *other, bins, frames, _ = z.shape
    x = istft(z.reshape(-1, bins, frames, 2), hl, le).view(*other, le)
    end = pad + length
    return x[..., pad:end]


def exportable(model):
    """Swaps the complex-valued steps of `model` for real-valued equivalents."""
    htdemucs.pad1d = pad1d
    model._mask = types.MethodType(mask, model)
    model._ispec = types.MethodType(ispec, model)
    return model


def export(name, path, mix):
    model = get_model(name).models[0].eval()
    assert int(model.segment * model.samplerate) == SEGMENT, model.segment
    print("sources", model.sources)
    with torch.no_grad():
        expected = model(mix).numpy()
    with tempfile.TemporaryDirectory() as tmp:
        staged = os.path.join(tmp, "model.onnx")
        torch.onnx.export(
            exportable(model),
            (mix,),
            staged,
            input_names=["mix"],
            output_names=["stems"],
            opset_version=18,
            dynamo=True,
        )
        # The exporter writes the weights next to the graph; vsplit imports one file.
        onnx.save(onnx.load(staged), path)
    return expected


def check(path, mix, expected):
    """The ONNX graph must match the original, unpatched HTDemucs.forward."""
    cpu = ["CPUExecutionProvider"]
    session = onnxruntime.InferenceSession(path, providers=cpu)
    (actual,) = session.run(None, {"mix": mix.numpy()})
    # Also fails on a shape mismatch.
    np.testing.assert_allclose(actual, expected, rtol=1e-3, atol=1e-3)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--model", choices=["htdemucs", "htdemucs_6s"], required=True)
    parser.add_argument("--out")
    parser.add_argument(
        "--accept-license",
        action="store_true",
        help="accept that the Demucs weights are for research only",
    )
    args = parser.parse_args()
    if not args.accept_license:
        parser.error(
            "the Demucs weights are for research only (facebookresearch/demucs#327); "
            "pass --accept-license to download them"
        )
    out = args.out or f"{args.model.replace('_', '-')}.onnx"
    mix = 0.1 * torch.randn(1, 2, SEGMENT, generator=torch.Generator().manual_seed(0))
    expected = export(args.model, out, mix)
    check(out, mix, expected)
    print(f"{out} sha256 {sha256(out)}")


if __name__ == "__main__":
    main()
