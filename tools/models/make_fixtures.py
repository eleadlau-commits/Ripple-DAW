"""Makes the small reference fixtures the page's tests compare against
(app/web/lite/fixtures/ml-reference.json): Demucs's own STFT, inverse STFT and chunked
overlap-add (demucs 4.0.1), and Basic Pitch's own note decoding (basic-pitch 0.4.0), each on
a few hundred numbers, so the tests need neither PyTorch nor a model download.

    pip install torch demucs==4.0.1 basic-pitch==0.4.0   (or put their sources on PYTHONPATH)
    python make_fixtures.py ../../app/web/lite/fixtures/ml-reference.json
"""

import json
import random
import sys

import numpy as np
import torch
from torch import nn

from demucs.apply import apply_model
from demucs.spec import ispectro, spectro
from demucs.hdemucs import pad1d
from basic_pitch import note_creation as nc

torch.manual_seed(1)
rng = np.random.default_rng(1)
r = lambda a: [round(float(v), 7) for v in np.asarray(a).ravel()]
out = {}

# ---- STFT and inverse, as HTDemucs._spec / _ispec do them, at a small size ----
nfft, hop = 64, 16
x = torch.randn(2, 203) * 0.5
z = spectro(x, nfft, hop)  # [2, 33, frames]
out["stft"] = {"nfft": nfft, "hop": hop, "x": r(x), "re": r(z.real), "im": r(z.imag), "frames": z.shape[-1]}
zr = torch.complex(torch.randn(33, 9), torch.randn(33, 9))
y = ispectro(zr[None], hop, length=150)[0]
out["istft"] = {"nfft": nfft, "hop": hop, "re": r(zr.real), "im": r(zr.imag), "frames": 9, "length": 150, "y": r(y)}


# HTDemucs._spec and _ispec with this nfft (as methods of a stand-in).
def spec(x):
    import math
    le = int(math.ceil(x.shape[-1] / hop))
    pad = hop // 2 * 3
    xp = pad1d(x, (pad, pad + le * hop - x.shape[-1]), mode="reflect")
    zz = spectro(xp, nfft, hop)[..., :-1, :]
    return zz[..., 2: 2 + le]


def ispec(zz, length):
    import math
    zz = torch.nn.functional.pad(zz, (0, 0, 0, 1))
    zz = torch.nn.functional.pad(zz, (2, 2))
    pad = hop // 2 * 3
    le = hop * int(math.ceil(length / hop)) + 2 * pad
    xx = ispectro(zz, hop, length=le)
    return xx[..., pad: pad + length]


zs = spec(x)
out["spec"] = {"nfft": nfft, "hop": hop, "re": r(zs.real), "im": r(zs.imag), "frames": zs.shape[-1], "back": r(ispec(zs, x.shape[-1]))}


# ---- apply_model: chunks, overlap-add and shifts, with a stand-in network ----
class Fake(nn.Module):
    """Four 'sources' that depend on where in the chunk a sample is, so the chunking shows."""

    samplerate = 100
    segment = 1.0
    sources = ["drums", "bass", "other", "vocals"]
    audio_channels = 2

    def forward(self, mix):
        L = mix.shape[-1]
        ramp = torch.linspace(0, 1, L)
        outs = [mix * (k + 1) * 0.25 + 0.01 * k * ramp + 0.001 * mix.mean() for k in range(4)]
        return torch.stack(outs, 1)

    def valid_length(self, length):
        return 100


mix = torch.randn(1, 2, 437) * 0.3
fake = Fake()
plain = apply_model(fake, mix, shifts=0, split=True, overlap=0.25)
random.seed(7)
offsets = [random.randint(0, 50) for _ in range(2)]
random.seed(7)
shifted = apply_model(fake, mix, shifts=2, split=True, overlap=0.25)
out["apply"] = {"rate": 100, "segment": 100, "mix": r(mix), "plain": r(plain), "shifted": r(shifted), "offsets": offsets}

# ---- Basic Pitch: decoding frames and onsets into notes ----
T, F = 200, 88
frames = np.zeros((T, F), np.float32)
onsets = np.zeros((T, F), np.float32)
for _ in range(14):
    p, t0 = rng.integers(10, 80), rng.integers(0, T - 30)
    d = rng.integers(8, 60)
    amp = rng.uniform(0.35, 0.95)
    frames[t0:t0 + d, p] = np.maximum(frames[t0:t0 + d, p], amp * np.linspace(1, 0.6, len(frames[t0:t0 + d, p])))
    if rng.uniform() < 0.7:
        onsets[t0, p] = max(onsets[t0, p], rng.uniform(0.55, 0.95))
frames += rng.uniform(0, 0.12, frames.shape).astype(np.float32)
onsets += rng.uniform(0, 0.1, onsets.shape).astype(np.float32)
frames = np.round(frames, 3).astype(np.float32)
onsets = np.round(onsets, 3).astype(np.float32)
notes = nc.output_to_notes_polyphonic(frames.copy(), onsets.copy(), onset_thresh=0.5, frame_thresh=0.3, min_note_len=11,
                                      infer_onsets=True, max_freq=None, min_freq=None, melodia_trick=True)
times = nc.model_frames_to_time(T)
out["notes"] = {
    "frames": [round(float(v), 3) for v in frames.ravel()], "onsets": [round(float(v), 3) for v in onsets.ravel()], "T": T,
    "notes": [[int(a), int(b), int(p), round(float(v), 6)] for a, b, p, v in notes],
    "times": r(times),
}

json.dump(out, open(sys.argv[1], "w"), separators=(",", ":"))
print("wrote", sys.argv[1])
