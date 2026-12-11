"""Exports Demucs v4 (htdemucs, Hybrid Transformer Demucs) to ONNX for Ripple Workspace's
stem separation, with the STFT and its inverse left outside the model.

ONNX has no inverse STFT, and the page does the STFT itself in a few milliseconds per chunk, so
the model exported here is the network between them: it takes one chunk of the mix (time
branch) and its spectrogram (frequency branch, as HTDemucs._spec and _magnitude make it) and
returns both branches' outputs, scaled back from the model's normalisation. The page
(app/web/lite/demucs.js) does the rest exactly as demucs.apply.apply_model and
HTDemucs.forward do: chunks with overlap-add, the spectrogram, the masking (complex as
channels), the inverse spectrogram, and the sum of the two branches.

    inputs:  mix [1, 2, L] (L = segment * 44100 = 343980), spec [1, 4, 2048, T] (T = ceil(L/1024) = 336)
    outputs: freq [1, 4, 4, 2048, T] (sources x (re, im) per channel), time [1, 4, 2, L]

The network's forward is HTDemucs.forward from Demucs 4.0.1 (MIT licence, Copyright (c) Meta
Platforms, Inc. and affiliates; https://github.com/facebookresearch/demucs), cut at the two
STFTs; nothing else is changed. The pretrained weights are Demucs's own (htdemucs, signature
955717e8, MIT like the code).

Usage:
    python export_htdemucs.py --out htdemucs.onnx            # the pretrained model (downloads it)
    python export_htdemucs.py --random --out test.onnx       # untrained weights, to check the export
Writes the model and prints its size and SHA-256; --check compares the exported model (run by
ONNX Runtime) with Demucs's own forward on a chunk of noise.
"""

import argparse
import hashlib
import math
import sys
from fractions import Fraction

import numpy as np
import torch
from torch import nn

from demucs.htdemucs import HTDemucs


class Core(nn.Module):
    """HTDemucs.forward between the STFT and its inverse (demucs 4.0.1, htdemucs.py)."""

    def __init__(self, model: HTDemucs):
        super().__init__()
        self.m = model

    def forward(self, mix, mag):
        m = self.m
        length = mix.shape[-1]
        x = mag
        B, C, Fq, T = x.shape
        mean = x.mean(dim=(1, 2, 3), keepdim=True)
        std = x.std(dim=(1, 2, 3), keepdim=True)
        x = (x - mean) / (1e-5 + std)
        xt = mix
        meant = xt.mean(dim=(1, 2), keepdim=True)
        stdt = xt.std(dim=(1, 2), keepdim=True)
        xt = (xt - meant) / (1e-5 + stdt)

        saved = []
        saved_t = []
        lengths = []
        lengths_t = []
        for idx, encode in enumerate(m.encoder):
            lengths.append(x.shape[-1])
            inject = None
            if idx < len(m.tencoder):
                lengths_t.append(xt.shape[-1])
                tenc = m.tencoder[idx]
                xt = tenc(xt)
                if not tenc.empty:
                    saved_t.append(xt)
                else:
                    inject = xt
            x = encode(x, inject)
            if idx == 0 and m.freq_emb is not None:
                frs = torch.arange(x.shape[-2], device=x.device)
                emb = m.freq_emb(frs).t()[None, :, :, None].expand_as(x)
                x = x + m.freq_emb_scale * emb
            saved.append(x)
        if m.crosstransformer:
            if m.bottom_channels:
                b, c, f, t = x.shape
                x = x.reshape(b, c, f * t)
                x = m.channel_upsampler(x)
                x = x.reshape(b, -1, f, t)
                xt = m.channel_upsampler_t(xt)
            x, xt = m.crosstransformer(x, xt)
            if m.bottom_channels:
                b, c, f, t = x.shape
                x = x.reshape(b, c, f * t)
                x = m.channel_downsampler(x)
                x = x.reshape(b, -1, f, t)
                xt = m.channel_downsampler_t(xt)

        for idx, decode in enumerate(m.decoder):
            skip = saved.pop(-1)
            x, pre = decode(x, skip, lengths.pop(-1))
            offset = m.depth - len(m.tdecoder)
            if idx >= offset:
                tdec = m.tdecoder[idx - offset]
                length_t = lengths_t.pop(-1)
                if tdec.empty:
                    pre = pre[:, :, 0]
                    xt, _ = tdec(pre, None, length_t)
                else:
                    skip = saved_t.pop(-1)
                    xt, _ = tdec(xt, skip, length_t)

        S = len(m.sources)
        x = x.view(B, S, -1, Fq, T)
        x = x * std[:, None] + mean[:, None]
        xt = xt.view(B, S, -1, length)
        xt = xt * stdt[:, None] + meant[:, None]
        return x, xt


def load(random_weights: bool) -> HTDemucs:
    if random_weights:
        torch.manual_seed(0)
        model = HTDemucs(sources=["drums", "bass", "other", "vocals"], segment=Fraction(39, 5))
    else:
        from demucs.pretrained import get_model
        bag = get_model("htdemucs")
        model = bag.models[0]
    model.eval()
    return model


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", required=True)
    p.add_argument("--random", action="store_true", help="untrained weights (to check the export)")
    p.add_argument("--check", action="store_true", help="compare with Demucs's own forward")
    p.add_argument("--opset", type=int, default=17)
    a = p.parse_args()

    # The fused attention kernel PyTorch uses in eval mode has no ONNX form; the plain one does
    # the same arithmetic.
    torch.backends.mha.set_fastpath_enabled(False)
    model = load(a.random)
    assert model.cac and model.sources == ["drums", "bass", "other", "vocals"], model.sources
    L = int(model.segment * model.samplerate)
    hl = model.hop_length
    T = int(math.ceil(L / hl))
    core = Core(model).eval()
    mix = torch.randn(1, 2, L) * 0.1
    with torch.no_grad():
        mag = model._magnitude(model._spec(mix))
    assert tuple(mag.shape) == (1, 4, model.nfft // 2, T), mag.shape
    with torch.no_grad():
        torch.onnx.export(
            core, (mix, mag), a.out, input_names=["mix", "spec"], output_names=["freq", "time"],
            opset_version=a.opset, do_constant_folding=True, dynamo=False,
        )
    data = open(a.out, "rb").read()
    print(f"wrote {a.out}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}")
    print(f"segment {L} samples at {model.samplerate} Hz, {T} frames, sources {model.sources}")

    if a.check:
        import onnxruntime as ort
        sess = ort.InferenceSession(a.out, providers=["CPUExecutionProvider"])
        freq, time = sess.run(None, {"mix": mix.numpy(), "spec": mag.numpy()})
        with torch.no_grad():
            ref = model(mix).numpy()
            zout = model._mask(None, torch.from_numpy(freq))
            ours = (model._ispec(zout, L) + torch.from_numpy(time)).numpy()
        err = float(np.max(np.abs(ours - ref)))
        scale = float(np.max(np.abs(ref)))
        print(f"largest difference from Demucs's forward: {err:.3g} (largest sample {scale:.3g})")
        if not err <= 1e-3 * max(scale, 1e-3):
            sys.exit("the exported model does not match Demucs")


if __name__ == "__main__":
    main()
