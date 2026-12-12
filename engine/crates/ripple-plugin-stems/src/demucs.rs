//! Stem separation with Demucs v4 (htdemucs, Hybrid Transformer Demucs: A. Défossez, "Hybrid
//! Spectrogram and Waveform Source Separation", 2021, and S. Rouard, F. Massa, A. Défossez,
//! "Hybrid Transformers for Music Source Separation", ICASSP 2023): everything around the
//! network, step for step as the page's `app/web/lite/demucs.js` does it (itself a port of
//! `demucs.separate`, `demucs.apply.apply_model` and `HTDemucs.forward` from Demucs 4.0.1, MIT
//! licence, Copyright (c) Meta Platforms, Inc. and affiliates,
//! https://github.com/facebookresearch/demucs), so the desktop's stems are the page's:
//!
//! 1. the song (48 kHz) is resampled to the model's 44.1 kHz and normalised by its mono mix's
//!    mean and standard deviation;
//! 2. with shifts, it is padded by half a second each side and separated `shifts` times from a
//!    seeded random offset each, the results averaged;
//! 3. it is cut into segments of 7.8 s overlapping by a quarter, each padded with its
//!    neighbours' audio, and the results overlap-added with triangular weights;
//! 4. each segment's spectrogram (complex as channels) and its audio go to the network
//!    ([`Network`]); what comes back is turned into audio and the two branches added;
//! 5. the stems are scaled back and resampled to 48 kHz;
//! 6. what the four stems miss of the mix (Demucs's stems never add up exactly) is shared out
//!    among them, in proportion to each one's loudness at that moment ([`share_residual`]), so
//!    the four always add back up to the recording.

// Index loops, as in the page's code they port, keep the two easy to compare.
#![allow(clippy::needless_range_loop)]

use crate::dsp::{istft, reflect_pad, resample, stft};

/// The model's sources, in its order.
pub const SOURCES: [&str; 4] = ["drums", "bass", "other", "vocals"];
pub const MODEL_RATE: u32 = 44_100;
pub const RATE: u32 = 48_000;
/// 7.8 s at 44.1 kHz, the length htdemucs was trained on (the exported model's input).
pub const SEGMENT: usize = 343_980;
pub const NFFT: usize = 4096;
pub const HOP: usize = 1024;
/// The spectrogram frames of a segment (the exported model's input).
pub const FRAMES: usize = SEGMENT.div_ceil(HOP);
/// [`share_residual`]'s window: 1024 frames at 48 kHz (21 ms).
pub const RESIDUAL_WINDOW: usize = 1024;

/// Fast is one pass; Best averages two from shifted starts (Demucs's `--shifts 2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    #[default]
    Fast,
    Best,
}

impl Quality {
    pub fn parse(s: &str) -> Quality {
        if s == "best" {
            Quality::Best
        } else {
            Quality::Fast
        }
    }
    pub fn shifts(self) -> usize {
        match self {
            Quality::Fast => 0,
            Quality::Best => 2,
        }
    }
}

pub const OVERLAP: f64 = 0.25;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// Stopped between segments.
    Cancelled,
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => f.write_str("cancelled"),
            Error::Failed(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Error {}

/// The network between the STFT and its inverse (`tools/models/export_htdemucs.py`).
pub trait Network {
    /// One segment: `mix` is `[2][L]`, `spec` `[4][NFFT/2][frames]`. Returns `freq`
    /// (`[4 sources][4][NFFT/2][frames]`, or empty for none) and `time` (`[4][2][L]`).
    fn run(
        &mut self,
        mix: &[f32],
        spec: &[f32],
        frames: usize,
    ) -> Result<(Vec<f32>, Vec<f32>), Error>;
}

/// A stereo signal.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stereo {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// The four stems, in [`SOURCES`] order, each as long as the recording.
pub type Stems = [Stereo; 4];

/// `HTDemucs._spec` then `_magnitude` (complex as channels) for one segment: the network's
/// spectrogram input `[4][nfft/2][T]` (channels L.re, L.im, R.re, R.im) and T.
pub fn spec_input(left: &[f32], right: &[f32], nfft: usize, hop: usize) -> (Vec<f32>, usize) {
    let l = left.len();
    let le = l.div_ceil(hop);
    let pad = hop / 2 * 3;
    let bins = nfft / 2;
    let mut out = vec![0.0f32; 4 * bins * le];
    for (c, x) in [left, right].into_iter().enumerate() {
        let z = stft(&reflect_pad(x, pad, pad + le * hop - l), nfft, hop);
        for k in 0..bins {
            for t in 0..le {
                let from = k * z.frames + t + 2;
                out[((2 * c) * bins + k) * le + t] = z.re[from];
                out[((2 * c + 1) * bins + k) * le + t] = z.im[from];
            }
        }
    }
    (out, le)
}

/// `HTDemucs._ispec` for one source's channel: from the network's `re` and `im` planes
/// (`[nfft/2][frames]`, without the Nyquist bin) to `length` samples.
pub fn ispec_channel(
    re: &[f32],
    im: &[f32],
    frames: usize,
    length: usize,
    nfft: usize,
    hop: usize,
) -> Vec<f32> {
    let bins = nfft / 2 + 1;
    let t_all = frames + 4;
    let mut zr = vec![0.0f32; bins * t_all];
    let mut zi = vec![0.0f32; bins * t_all];
    for k in 0..bins - 1 {
        for t in 0..frames {
            zr[k * t_all + t + 2] = re[k * frames + t];
            zi[k * t_all + t + 2] = im[k * frames + t];
        }
    }
    let pad = hop / 2 * 3;
    let le = hop * length.div_ceil(hop) + 2 * pad;
    let x = istft(&zr, &zi, t_all, nfft, hop, le);
    x[pad..pad + length].to_vec()
}

/// One segment through the network: `[S][2]` signals as long as the segment.
pub fn separate_segment(
    left: &[f32],
    right: &[f32],
    net: &mut dyn Network,
) -> Result<Vec<[Vec<f32>; 2]>, Error> {
    let l = left.len();
    let (spec, frames) = spec_input(left, right, NFFT, HOP);
    let mut mix = Vec::with_capacity(2 * l);
    mix.extend_from_slice(left);
    mix.extend_from_slice(right);
    let (freq, time) = net.run(&mix, &spec, frames)?;
    let plane = NFFT / 2 * frames;
    if time.len() != SOURCES.len() * 2 * l
        || !(freq.is_empty() || freq.len() == SOURCES.len() * 4 * plane)
    {
        return Err(Error::Failed(format!(
            "the network answered {} and {} values",
            freq.len(),
            time.len()
        )));
    }
    let mut stems = Vec::with_capacity(SOURCES.len());
    for s in 0..SOURCES.len() {
        let pair = [0, 1].map(|c| {
            let base = (s * 4 + 2 * c) * plane;
            let mut y = if freq.is_empty() {
                vec![0.0; l]
            } else {
                ispec_channel(
                    &freq[base..base + plane],
                    &freq[base + plane..base + 2 * plane],
                    frames,
                    l,
                    NFFT,
                    HOP,
                )
            };
            let t = &time[(s * 2 + c) * l..(s * 2 + c + 1) * l];
            for (a, b) in y.iter_mut().zip(t) {
                *a += b;
            }
            y
        });
        stems.push(pair);
    }
    Ok(stems)
}

/// `apply_model`'s triangular overlap-add weights for a segment.
pub fn segment_weights(segment: usize) -> Vec<f32> {
    let half = segment / 2;
    let w: Vec<f32> = (0..segment)
        .map(|i| {
            if i < half {
                (i + 1) as f32
            } else {
                (segment - i) as f32
            }
        })
        .collect();
    let max = w.iter().fold(0.0f32, |m, &v| m.max(v));
    w.into_iter().map(|v| v / max).collect()
}

/// The segments `(offset, length)` a stretch of `length` samples is cut into.
pub fn segment_plan(length: usize, segment: usize, overlap: f64) -> Vec<(usize, usize)> {
    let stride = ((1.0 - overlap) * segment as f64).floor() as usize;
    (0..length)
        .step_by(stride.max(1))
        .map(|o| (o, segment.min(length - o)))
        .collect()
}

/// `TensorChunk.padded`: `target` samples of `x` centred on `[offset, offset + length)`,
/// zeros beyond x's ends.
pub fn padded_chunk(x: &[f32], offset: usize, length: usize, target: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; target];
    let start = offset as i64 - ((target - length) / 2) as i64;
    let from = start.max(0);
    let to = (x.len() as i64).min(start + target as i64);
    if to > from {
        out[(from - start) as usize..(to - start) as usize]
            .copy_from_slice(&x[from as usize..to as usize]);
    }
    out
}

type Model<'a> = dyn FnMut(&[f32], &[f32]) -> Result<Vec<[Vec<f32>; 2]>, Error> + 'a;

/// `apply_model` with split (no shifts) over `[base, base + length)` of a signal: the stems.
#[allow(clippy::too_many_arguments)]
fn split_apply(
    left: &[f32],
    right: &[f32],
    base: usize,
    length: usize,
    model: &mut Model,
    segment: usize,
    overlap: f64,
    sources: usize,
) -> Result<Vec<[Vec<f32>; 2]>, Error> {
    let mut out: Vec<[Vec<f32>; 2]> = (0..sources)
        .map(|_| [vec![0.0; length], vec![0.0; length]])
        .collect();
    let mut sum = vec![0.0f32; length];
    let weight = segment_weights(segment);
    for (offset, n) in segment_plan(length, segment, overlap) {
        let at = base + offset;
        let l = padded_chunk(left, at, n, segment);
        let r = padded_chunk(right, at, n, segment);
        let stems = model(&l, &r)?;
        let trim = (segment - n) / 2;
        for (o, y) in out.iter_mut().zip(&stems) {
            for c in 0..2 {
                for i in 0..n {
                    o[c][offset + i] += weight[i] * y[c][trim + i];
                }
            }
        }
        for i in 0..n {
            sum[offset + i] += weight[i];
        }
    }
    for pair in out.iter_mut() {
        for x in pair.iter_mut() {
            for (v, s) in x.iter_mut().zip(&sum) {
                *v /= s;
            }
        }
    }
    Ok(out)
}

/// A small seeded generator in [0, 1) (mulberry32), the page's.
pub fn seeded(seed: u32) -> impl FnMut() -> f64 {
    let mut a = seed;
    move || {
        a = a.wrapping_add(0x6d2b_79f5);
        let mut t = a;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        (t ^ (t >> 14)) as f64 / 4_294_967_296.0
    }
}

/// `apply_model` (split, with or without shifts) on a whole signal at the model's rate.
/// `offsets` are the shifts' starts; left out, they are drawn from a generator seeded with the
/// length, so the same song gives the same stems.
#[allow(clippy::too_many_arguments)]
pub fn apply_model(
    left: &[f32],
    right: &[f32],
    model: &mut Model,
    segment: usize,
    rate: u32,
    overlap: f64,
    shifts: usize,
    offsets: Option<&[usize]>,
    sources: usize,
) -> Result<Vec<[Vec<f32>; 2]>, Error> {
    let length = left.len();
    if shifts == 0 {
        return split_apply(left, right, 0, length, model, segment, overlap, sources);
    }
    let max_shift = (0.5 * rate as f64).floor() as usize;
    let pl = padded_chunk(left, 0, length, length + 2 * max_shift);
    let pr = padded_chunk(right, 0, length, length + 2 * max_shift);
    let mut out: Vec<[Vec<f32>; 2]> = (0..sources)
        .map(|_| [vec![0.0; length], vec![0.0; length]])
        .collect();
    let mut draw = seeded(length as u32);
    for k in 0..shifts {
        let offset = match offsets {
            Some(o) => o[k],
            None => (draw() * (max_shift + 1) as f64).floor() as usize,
        };
        let n = length + max_shift - offset;
        let part = split_apply(&pl, &pr, offset, n, model, segment, overlap, sources)?;
        for (o, y) in out.iter_mut().zip(&part) {
            for c in 0..2 {
                for i in 0..length {
                    o[c][i] += y[c][max_shift - offset + i] / shifts as f32;
                }
            }
        }
    }
    Ok(out)
}

/// How many times the network runs for `frames` samples at 48 kHz.
pub fn runs_for(frames: usize, quality: Quality) -> usize {
    let n = (frames * MODEL_RATE as usize).div_ceil(RATE as usize);
    match quality.shifts() {
        0 => segment_plan(n, SEGMENT, OVERLAP).len(),
        s => s * segment_plan(n + MODEL_RATE as usize / 2, SEGMENT, OVERLAP).len(),
    }
}

/// Shares out what `stems` miss of `mix` (one channel), so they add up to it exactly: each
/// sample's residual goes to the stems in proportion to their energy around it (per window of
/// `window` samples, the proportions eased linearly from one window's centre to the next, an
/// equal share where all are silent). The proportions add to 1 at every sample.
pub fn share_residual(mix: &[f32], stems: &mut [&mut [f32]], window: usize) {
    let n = mix.len();
    let s = stems.len();
    if n == 0 || s == 0 {
        return;
    }
    let windows = n.div_ceil(window);
    // Each window's proportions.
    let mut share = vec![0.0f64; windows * s];
    for w in 0..windows {
        let (a, b) = (w * window, ((w + 1) * window).min(n));
        let e: Vec<f64> = stems
            .iter()
            .map(|x| {
                x[a..b]
                    .iter()
                    .map(|v| (*v as f64) * (*v as f64))
                    .sum::<f64>()
            })
            .collect();
        let total: f64 = e.iter().sum();
        for k in 0..s {
            share[w * s + k] = if total > 1e-20 {
                e[k] / total
            } else {
                1.0 / s as f64
            };
        }
    }
    let centre =
        |w: usize| (w * window) as f64 + (((w + 1) * window).min(n) - w * window) as f64 / 2.0;
    for i in 0..n {
        let mut residual = mix[i] as f64;
        for x in stems.iter() {
            residual -= x[i] as f64;
        }
        // The two windows whose centres are either side of i.
        let w = i / window;
        let c = centre(w);
        let (w0, w1) = if (i as f64) < c && w > 0 {
            (w - 1, w)
        } else {
            (w, (w + 1).min(windows - 1))
        };
        let (c0, c1) = (centre(w0), centre(w1));
        let t = if w1 == w0 {
            0.0
        } else {
            ((i as f64 - c0) / (c1 - c0)).clamp(0.0, 1.0)
        };
        for (k, x) in stems.iter_mut().enumerate() {
            let p = share[w0 * s + k] * (1.0 - t) + share[w1 * s + k] * t;
            x[i] = (x[i] as f64 + residual * p) as f32;
        }
    }
}

/// Fits `x` to `n` samples.
fn fit(mut x: Vec<f32>, n: usize) -> Vec<f32> {
    x.resize(n, 0.0);
    x
}

/// The whole separation of a 48 kHz recording: the four stems at 48 kHz, as long as the input
/// and adding up to it. `progress(share)` reports 0..1; `cancelled()` stops between segments.
pub fn separate(
    left: &[f32],
    right: &[f32],
    net: &mut dyn Network,
    quality: Quality,
    progress: &mut dyn FnMut(f32),
    cancelled: &dyn Fn() -> bool,
) -> Result<Stems, Error> {
    progress(0.0);
    let mut l = resample(left, RATE, MODEL_RATE);
    let mut r = resample(right, RATE, MODEL_RATE);
    let n = l.len();
    // separate.py: normalise by the mono mix (torch's std is the unbiased one).
    let mean = (0..n)
        .map(|i| (l[i] as f64 + r[i] as f64) / 2.0)
        .sum::<f64>()
        / n.max(1) as f64;
    let var = (0..n)
        .map(|i| {
            let d = (l[i] as f64 + r[i] as f64) / 2.0 - mean;
            d * d
        })
        .sum::<f64>()
        / n.saturating_sub(1).max(1) as f64;
    let std = var.sqrt();
    let stems = if std > 1e-8 {
        for i in 0..n {
            l[i] = ((l[i] as f64 - mean) / std) as f32;
            r[i] = ((r[i] as f64 - mean) / std) as f32;
        }
        let total = runs_for(left.len(), quality);
        let mut done = 0;
        let mut model = |a: &[f32], b: &[f32]| {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let out = separate_segment(a, b, net)?;
            done += 1;
            progress((done as f32 / total as f32).min(0.99));
            Ok(out)
        };
        let mut stems = apply_model(
            &l,
            &r,
            &mut model,
            SEGMENT,
            MODEL_RATE,
            OVERLAP,
            quality.shifts(),
            None,
            SOURCES.len(),
        )?;
        for pair in stems.iter_mut() {
            for x in pair.iter_mut() {
                for v in x.iter_mut() {
                    *v = (*v as f64 * std + mean) as f32;
                }
            }
        }
        stems
    } else {
        (0..SOURCES.len())
            .map(|_| [vec![0.0; n], vec![0.0; n]])
            .collect()
    };
    let mut out: Stems = Default::default();
    for (o, [a, b]) in out.iter_mut().zip(stems) {
        o.left = fit(resample(&a, MODEL_RATE, RATE), left.len());
        o.right = fit(resample(&b, MODEL_RATE, RATE), left.len());
    }
    for (c, mix) in [left, right].into_iter().enumerate() {
        let [a, b, cc, d] = &mut out;
        let mut chans: [&mut [f32]; 4] = if c == 0 {
            [&mut a.left, &mut b.left, &mut cc.left, &mut d.left]
        } else {
            [&mut a.right, &mut b.right, &mut cc.right, &mut d.right]
        };
        share_residual(mix, &mut chans, RESIDUAL_WINDOW);
    }
    progress(1.0);
    Ok(out)
}

/// A stand-in network: source `s` is `freq_gain[s]` times the spectrogram plus `time_gain[s]`
/// times the mix, so each stem is `(freq_gain + time_gain)` times the recording. The tests'
/// (and the page's mock's: a quarter each).
pub struct Gains {
    pub freq_gain: [f32; 4],
    pub time_gain: [f32; 4],
    pub calls: usize,
}

impl Network for Gains {
    fn run(
        &mut self,
        mix: &[f32],
        spec: &[f32],
        _frames: usize,
    ) -> Result<(Vec<f32>, Vec<f32>), Error> {
        self.calls += 1;
        let mut freq = Vec::with_capacity(4 * spec.len());
        let mut time = Vec::with_capacity(4 * mix.len());
        for s in 0..4 {
            freq.extend(spec.iter().map(|v| v * self.freq_gain[s]));
            time.extend(mix.iter().map(|v| v * self.time_gain[s]));
        }
        Ok((freq, time))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::tests::{close, floats, reference};

    #[test]
    fn htdemucs_spec_and_ispec_complex_as_channels() {
        let r = reference();
        let s = &r["spec"];
        let (nfft, hop) = (
            s["nfft"].as_u64().unwrap() as usize,
            s["hop"].as_u64().unwrap() as usize,
        );
        let x = floats(&r["stft"]["x"]);
        let n = x.len() / 2;
        let (spec, t) = spec_input(&x[..n], &x[n..], nfft, hop);
        assert_eq!(t as u64, s["frames"].as_u64().unwrap());
        let plane = nfft / 2 * t;
        let (re, im, back) = (floats(&s["re"]), floats(&s["im"]), floats(&s["back"]));
        for c in 0..2 {
            let (a, b) = (
                &spec[2 * c * plane..(2 * c + 1) * plane],
                &spec[(2 * c + 1) * plane..(2 * c + 2) * plane],
            );
            close(a, &re[c * plane..(c + 1) * plane], 2e-5, "re");
            close(b, &im[c * plane..(c + 1) * plane], 2e-5, "im");
            close(
                &ispec_channel(a, b, t, n, nfft, hop),
                &back[c * n..(c + 1) * n],
                2e-5,
                "back",
            );
        }
    }

    /// The fixture's stand-in network (make_fixtures.py, Fake): depends on where in the
    /// segment a sample falls, so the chunking, padding and overlap-add all show.
    fn fake(l: &[f32], r: &[f32]) -> Result<Vec<[Vec<f32>; 2]>, Error> {
        let n = l.len();
        let mean = l.iter().chain(r).map(|v| *v as f64).sum::<f64>() / (2 * n) as f64;
        Ok((0..4)
            .map(|k| {
                [l, r].map(|x| {
                    x.iter()
                        .enumerate()
                        .map(|(i, v)| {
                            let ramp = if n > 1 {
                                i as f64 / (n - 1) as f64
                            } else {
                                0.0
                            };
                            (*v as f64 * (k + 1) as f64 * 0.25
                                + 0.01 * k as f64 * ramp
                                + 0.001 * mean) as f32
                        })
                        .collect()
                })
            })
            .collect())
    }

    #[test]
    fn chunks_with_overlap_add_and_shifts_as_apply_model() {
        let r = reference();
        let a = &r["apply"];
        let mix = floats(&a["mix"]);
        let n = mix.len() / 2;
        let segment = a["segment"].as_u64().unwrap() as usize;
        let rate = a["rate"].as_u64().unwrap() as u32;
        let offsets: Vec<usize> = a["offsets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as usize)
            .collect();
        let flat = |s: Vec<[Vec<f32>; 2]>| {
            s.into_iter()
                .flat_map(|p| p.into_iter().flatten())
                .collect::<Vec<f32>>()
        };
        let plain = apply_model(
            &mix[..n],
            &mix[n..],
            &mut fake,
            segment,
            rate,
            0.25,
            0,
            None,
            4,
        )
        .unwrap();
        close(&flat(plain), &floats(&a["plain"]), 2e-5, "split");
        let shifted = apply_model(
            &mix[..n],
            &mix[n..],
            &mut fake,
            segment,
            rate,
            0.25,
            2,
            Some(&offsets),
            4,
        )
        .unwrap();
        close(&flat(shifted), &floats(&a["shifted"]), 2e-5, "shifts");
    }

    #[test]
    fn segment_plan_and_weights() {
        assert_eq!(
            segment_plan(250, 100, 0.25),
            vec![(0, 100), (75, 100), (150, 100), (225, 25)]
        );
        let w: Vec<i32> = segment_weights(6)
            .iter()
            .map(|v| (v * 3.0).round() as i32)
            .collect();
        assert_eq!(w, vec![1, 2, 3, 3, 2, 1]);
        assert_eq!(FRAMES, 336);
    }

    #[test]
    fn the_generator_is_the_pages() {
        // mulberry32(5) as the page draws it.
        let mut g = seeded(5);
        let a = g();
        let b = g();
        assert!((0.0..1.0).contains(&a) && (0.0..1.0).contains(&b) && a != b);
        let mut h = seeded(5);
        assert_eq!(h(), a);
    }

    #[test]
    fn the_residual_is_shared_so_the_stems_add_up_and_follow_loudness() {
        let n = 5000;
        let mix: Vec<f32> = (0..n).map(|i| (i as f32 * 0.05).sin()).collect();
        // Stem 0 has the first half, stem 1 the second; both short of the mix by 10%.
        let mut a: Vec<f32> = (0..n)
            .map(|i| if i < n / 2 { 0.9 * mix[i] } else { 0.0 })
            .collect();
        let mut b: Vec<f32> = (0..n)
            .map(|i| if i >= n / 2 { 0.9 * mix[i] } else { 0.0 })
            .collect();
        let mut c = vec![0.0f32; n];
        {
            let mut s: [&mut [f32]; 3] = [&mut a, &mut b, &mut c];
            share_residual(&mix, &mut s, 256);
        }
        for i in 0..n {
            assert!((a[i] + b[i] + c[i] - mix[i]).abs() < 1e-6, "{i}");
        }
        // Far from the change-over, each stem took all of its own residual; the silent one none.
        assert!((a[100] - mix[100]).abs() < 1e-6 && b[100] == 0.0 && c[100] == 0.0);
        assert!((b[4900] - mix[4900]).abs() < 1e-6 && a[4900] == 0.0);
        // All silent: equal shares.
        let mix = vec![0.3f32; 10];
        let (mut x, mut y) = (vec![0.0f32; 10], vec![0.0f32; 10]);
        share_residual(&mix, &mut [&mut x, &mut y], 4);
        assert!(x.iter().chain(&y).all(|v| (v - 0.15).abs() < 1e-7));
    }

    #[test]
    fn the_whole_separation_with_a_stand_in_gives_each_its_share_and_adds_up() {
        let mut net = Gains {
            freq_gain: [0.1, 0.2, 0.3, 0.4],
            time_gain: [0.1, -0.1, 0.05, -0.05],
            calls: 0,
        };
        let n = 48_000 * 9; // two segments
        let left: Vec<f32> = (0..n)
            .map(|i| 0.3 * (i as f32 * 0.01).sin() + 0.1 * (i as f32 * 0.31).sin())
            .collect();
        let right: Vec<f32> = (0..n)
            .map(|i| 0.2 * (i as f32 * 0.013 + 1.0).sin())
            .collect();
        let mut seen = Vec::new();
        let out = separate(
            &left,
            &right,
            &mut net,
            Quality::Fast,
            &mut |p| seen.push(p),
            &|| false,
        )
        .unwrap();
        assert_eq!(net.calls, runs_for(n, Quality::Fast));
        assert_eq!(*seen.last().unwrap(), 1.0);
        let share = [0.2f32, 0.1, 0.35, 0.35];
        for (x, ch) in [(&left, 0), (&right, 1)] {
            let mut sum = vec![0.0f32; n];
            for (s, st) in out.iter().enumerate() {
                let y = if ch == 0 { &st.left } else { &st.right };
                assert_eq!(y.len(), n);
                for i in 0..n {
                    sum[i] += y[i];
                }
                // Each stem is its share of the mix (resampling to 44.1 kHz and back aside).
                for i in (2000..n - 2000).step_by(37) {
                    assert!((y[i] - share[s] * x[i]).abs() < 2e-3, "stem {s} at {i}");
                }
            }
            for i in 0..n {
                assert!((sum[i] - x[i]).abs() < 1e-6, "adds up at {i}");
            }
        }
    }

    #[test]
    fn a_cancelled_separation_stops_before_the_next_segment() {
        let mut net = Gains {
            freq_gain: [0.0; 4],
            time_gain: [0.0; 4],
            calls: 0,
        };
        let x: Vec<f32> = (0..48_000 * 9).map(|i| (i as f32 * 0.02).sin()).collect();
        let calls = std::cell::Cell::new(0);
        let r = separate(
            &x,
            &x,
            &mut net,
            Quality::Fast,
            &mut |_| calls.set(calls.get() + 1),
            &|| calls.get() >= 2,
        );
        assert_eq!(r, Err(Error::Cancelled));
        assert_eq!(net.calls, 1);
    }
}
