"""Export Open-Unmix UMX-HQ (MIT, Zenodo 3370489) to one ONNX file.

Input `mix`: float32 STFT magnitudes, shape (1, 2, 2049, frames),
n_fft 4096, hop 1024.
Output `stems`: float32 magnitude estimates, shape (4, 1, 2, 2049, frames),
in the order vocals, drums, bass, other (the order of models.toml).

Usage: uv run umx_hq.py [--out umx-hq.onnx]
Then:  vsplit models import umx-hq <out>
"""

import argparse
import hashlib

import numpy as np
import onnxruntime
import openunmix
import torch
import torch.nn.functional as F

TARGETS = ["vocals", "drums", "bass", "other"]
BINS = 2049


def spec_forward(m, x):
    """OpenUnmix.forward (open-unmix-pytorch, MIT) for one stereo sample.

    The frame count stays dynamic: the original reads it from
    `x.data.shape`, which the tracer turns into a constant.
    """
    x = x.permute(3, 0, 1, 2)
    mix = x.detach().clone()
    x = x[..., : m.nb_bins]
    x = (x + m.input_mean) * m.input_scale
    x = m.bn1(m.fc1(x.reshape(-1, 2 * m.nb_bins)))
    x = torch.tanh(x.reshape(-1, 1, m.hidden_size))
    x = torch.cat([x, m.lstm(x)[0]], -1)
    x = F.relu(m.bn2(m.fc2(x.reshape(-1, x.shape[-1]))))
    x = m.bn3(m.fc3(x)).reshape(-1, 1, 2, m.nb_output_bins)
    x = x * m.output_scale + m.output_mean
    return (F.relu(x) * mix).permute(1, 2, 3, 0)


class FourStems(torch.nn.Module):
    def __init__(self, models):
        super().__init__()
        self.models = torch.nn.ModuleList(models)

    def forward(self, mix):
        return torch.stack([spec_forward(model, mix) for model in self.models])


def export(path):
    specs = openunmix.umxhq_spec(targets=TARGETS, pretrained=True)
    model = FourStems([specs[t] for t in TARGETS]).eval()
    torch.onnx.export(
        model,
        torch.rand(1, 2, BINS, 64),
        path,
        input_names=["mix"],
        output_names=["stems"],
        dynamic_axes={"mix": {3: "frames"}, "stems": {4: "frames"}},
        opset_version=17,
        dynamo=False,
    )
    return model


def check(model, path):
    """The ONNX graph must match the original OpenUnmix.forward.

    Uses a frame count other than the traced one.
    """
    seed = torch.Generator().manual_seed(0)
    mix = torch.rand(1, 2, BINS, 101, generator=seed)
    with torch.no_grad():
        expected = torch.stack([m(mix) for m in model.models]).numpy()
    cpu = ["CPUExecutionProvider"]
    session = onnxruntime.InferenceSession(path, providers=cpu)
    (actual,) = session.run(None, {"mix": mix.numpy()})
    # Also fails on a shape mismatch.
    np.testing.assert_allclose(actual, expected, rtol=1e-3, atol=1e-4)


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", default="umx-hq.onnx")
    out = parser.parse_args().out
    torch.manual_seed(0)
    model = export(out)
    check(model, out)
    print(f"{out} sha256 {sha256(out)}")


if __name__ == "__main__":
    main()
