//! Similar sounds and sound-type tags (N7d; similar.js, Live 12's Similar Sample Search and its
//! auto tags), as plain functions with tests.
//!
//! - [`analyse`]: a sound's features, the same whatever its sample rate (resampled to 32 kHz
//!   first; every window and band in seconds and hertz): 13 MFCC means and deviations (a
//!   40-band mel filterbank, log energies, DCT-II, as in S. Davis and P. Mermelstein,
//!   "Comparison of parametric representations for monosyllabic word recognition", IEEE Trans.
//!   ASSP 28(4), 1980), spectral centroid and flatness, the onset rate (spectral flux in the
//!   drums-to-MIDI bands, ripple-plugin-stems `tomidi`), its length, loudness, the bands' shares
//!   of its energy, its attack, and how much of it is voiced and how its pitch glides (YIN,
//!   `tomidi::pitch_track`), which tells a voice.
//! - [`sound_tags`]: kick, snare, hat, perc, drums, bass, pad, lead, vocal, loop, one-shot.
//! - [`Index`]: Show Similar: every record standardised (each dimension by the set's own mean
//!   and spread, each group weighted), unit length, in one flat array; a query is a pass of dot
//!   products (cosine similarity) with a running top k.
//! - [`midi_vector`]: a MIDI clip's notes described, for the same index.

// The browser build hears nothing (no analysis there): its helpers go unused.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

/// What [`analyse`] gives (similar.js analyse's record).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Features {
    /// The raw values, in [`DIMS`] order.
    pub f: Vec<f64>,
    pub seconds: f64,
    pub onsets: usize,
    pub attack: f64,
    pub decay: f64,
    pub steady: f64,
    pub voiced: f64,
    pub glide: f64,
    pub silent: bool,
}

/// The analysis rate (Hz).
pub const RATE: u32 = 32_000;
const N: usize = 1024;
const HOP: usize = 512;
const MELS: usize = 40;
const MFCC: usize = 13;
const F_LO: f64 = 30.0;
const F_HI: f64 = 15_000.0;
/// Longer sounds are judged on their first 30 s.
pub const MAX_SECONDS: f64 = 30.0;
/// The vector's length: 13 MFCC means, 13 deviations, centroid, flatness, onset rate, length,
/// loudness, low, mid, high.
pub const DIMS: usize = 2 * MFCC + 8;

/// Each dimension's weight in the distance: the timbre (MFCC means) counts most.
fn weights() -> [f64; DIMS] {
    let mut w = [1.1; DIMS];
    for (i, x) in w.iter_mut().enumerate() {
        *x = if i == 0 {
            0.6
        } else if i < MFCC {
            1.0
        } else if i < 2 * MFCC {
            0.55
        } else if i == 2 * MFCC + 2 || i == 2 * MFCC + 3 {
            1.4
        } else {
            1.1
        };
    }
    w
}

fn hz_to_mel(f: f64) -> f64 {
    2595.0 * (1.0 + f / 700.0).log10()
}
fn mel_to_hz(m: f64) -> f64 {
    700.0 * (10f64.powf(m / 2595.0) - 1.0)
}

/// The mel filters over the FFT's bins (first bin, weights) and the DCT-II.
struct Plans {
    bank: Vec<(usize, Vec<f64>)>,
    dct: Vec<f64>,
}

fn plans() -> Plans {
    let (lo, hi) = (hz_to_mel(F_LO), hz_to_mel(F_HI));
    let edges: Vec<f64> = (0..MELS + 2)
        .map(|i| mel_to_hz(lo + (hi - lo) * i as f64 / (MELS + 1) as f64))
        .collect();
    let bin_hz = RATE as f64 / N as f64;
    let bank = (0..MELS)
        .map(|m| {
            let (a, c, b) = (edges[m], edges[m + 1], edges[m + 2]);
            let first = ((a / bin_hz).floor() as usize).max(1);
            let last = ((b / bin_hz).ceil() as usize).min(N / 2);
            let w = (first..=last)
                .map(|k| {
                    let f = k as f64 * bin_hz;
                    if f <= a || f >= b {
                        0.0
                    } else if f <= c {
                        (f - a) / (c - a)
                    } else {
                        (b - f) / (b - c)
                    }
                })
                .collect();
            (first, w)
        })
        .collect();
    let mut dct = vec![0.0; MFCC * MELS];
    for i in 0..MFCC {
        for m in 0..MELS {
            dct[i * MELS + m] = (std::f64::consts::PI * i as f64 * (m as f64 + 0.5) / MELS as f64)
                .cos()
                * ((if i > 0 { 2.0 } else { 1.0 }) / MELS as f64).sqrt();
        }
    }
    Plans { bank, dct }
}

fn r4(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

/// A sound's features (similar.js analyse): `left`, `right` at `rate`.
#[cfg(not(target_arch = "wasm32"))]
pub fn analyse(left: &[f32], right: &[f32], rate: u32) -> Features {
    use ripple_plugin_stems::dsp::{hann, resample, RealFft};
    use ripple_plugin_stems::tomidi::{band_flux, pick_peaks_with, pitch_track};
    let p = plans();
    let n = left.len().min(right.len());
    let mut mono: Vec<f32> = (0..n).map(|i| (left[i] + right[i]) / 2.0).collect();
    let most = (MAX_SECONDS * rate as f64).round() as usize;
    mono.truncate(most);
    let x = resample(&mono, rate, RATE);
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    if peak.is_nan() || peak <= 1e-6 {
        return Features {
            f: vec![0.0; DIMS],
            steady: 1.0,
            silent: true,
            ..Features::default()
        };
    }
    // Trimmed to where it sounds: within 60 dB of its peak.
    let floor = peak * 1e-3;
    let (mut a, mut b) = (0usize, x.len() - 1);
    while a < b && x[a].abs() < floor {
        a += 1;
    }
    while b > a && x[b].abs() < floor {
        b -= 1;
    }
    let x = &x[a..=b];
    let seconds = x.len() as f64 / RATE as f64;
    let frames = x.len().div_ceil(HOP).max(1);
    let mut fft = RealFft::new(N);
    let w = hann(N);
    let h = N / 2 + 1;
    let mut buf = vec![0f64; N];
    let (mut re, mut im, mut pow) = (vec![0f64; h], vec![0f64; h], vec![0f64; h]);
    let mut mf = vec![0f64; frames * MFCC];
    let (mut energy, mut cent, mut flat) =
        (vec![0f64; frames], vec![0f64; frames], vec![0f64; frames]);
    let mut log_mel = [0f64; MELS];
    let bin_hz = RATE as f64 / N as f64;
    let k_lo = (50.0 / bin_hz).ceil() as usize;
    let k_hi = (F_HI / bin_hz).floor() as usize;
    for f in 0..frames {
        let at = (f * HOP) as i64 - (N / 2) as i64;
        for i in 0..N {
            let j = at + i as i64;
            buf[i] = if j >= 0 && (j as usize) < x.len() {
                x[j as usize] as f64 * w[i]
            } else {
                0.0
            };
        }
        fft.forward(&buf, &mut re, &mut im);
        for k in 0..h {
            pow[k] = re[k] * re[k] + im[k] * im[k];
        }
        let (mut e, mut num, mut log_sum) = (0.0, 0.0, 0.0);
        for (k, &pk) in pow.iter().enumerate().take(k_hi + 1).skip(k_lo) {
            e += pk;
            num += pk * k as f64;
            log_sum += (pk + 1e-12).ln();
        }
        let width = (k_hi - k_lo + 1) as f64;
        energy[f] = e;
        cent[f] = if e > 0.0 { num / e * bin_hz } else { 0.0 };
        flat[f] = if e > 0.0 {
            (log_sum / width).exp() / (e / width)
        } else {
            1.0
        };
        let fl = e * 1e-8 + 1e-12;
        for (m, (first, fw)) in p.bank.iter().enumerate() {
            let s: f64 = fw.iter().enumerate().map(|(k, w)| w * pow[first + k]).sum();
            log_mel[m] = s.max(fl).ln();
        }
        for i in 0..MFCC {
            mf[f * MFCC + i] = (0..MELS).map(|m| p.dct[i * MELS + m] * log_mel[m]).sum();
        }
    }
    let top = energy.iter().cloned().fold(0.0, f64::max);
    let on: Vec<usize> = (0..frames).filter(|&f| energy[f] >= top * 1e-5).collect();
    let cnt_on = on.len().max(1) as f64;
    let mut mean = [0f64; MFCC];
    let mut sd = [0f64; MFCC];
    for &f in &on {
        for i in 0..MFCC {
            mean[i] += mf[f * MFCC + i] / cnt_on;
        }
    }
    for &f in &on {
        for i in 0..MFCC {
            sd[i] += (mf[f * MFCC + i] - mean[i]).powi(2) / cnt_on;
        }
    }
    let (mut e_sum, mut c_sum, mut f_sum) = (0.0, 0.0, 0.0);
    for &f in &on {
        e_sum += energy[f];
        c_sum += cent[f] * energy[f];
        f_sum += flat[f];
    }
    let centroid = if e_sum > 0.0 { c_sum / e_sum } else { 0.0 };
    let flatness = if on.is_empty() {
        1.0
    } else {
        f_sum / on.len() as f64
    };
    let (mut sq, mut cnt) = (0.0, 0usize);
    for &f in &on {
        for v in &x[f * HOP..((f + 1) * HOP).min(x.len())] {
            sq += (*v as f64) * (*v as f64);
            cnt += 1;
        }
    }
    let loudness = 10.0 * (sq / cnt.max(1) as f64 + 1e-12).log10();
    let mut rise = 0;
    while rise < frames - 1 && energy[rise] < 0.5 * top {
        rise += 1;
    }
    let mut fall = rise;
    while fall < frames - 1 && energy[fall] >= 0.01 * top {
        fall += 1;
    }
    let attack = (rise * HOP) as f64 / RATE as f64;
    let decay = ((fall - rise) * HOP) as f64 / RATE as f64;
    let mut after: Vec<f64> = energy[rise..].to_vec();
    after.sort_by(f64::total_cmp);
    let steady = if after.len() > 4 {
        let q = |p: f64| after[(p * (after.len() - 1) as f64).floor() as usize];
        let hi = q(0.9);
        q(0.1) / if hi != 0.0 { hi } else { 1.0 }
    } else {
        1.0
    };
    // Onsets and the bands' shares, with silence either side.
    let mut pad = vec![0f32; x.len() + 4096];
    pad[2048..2048 + x.len()].copy_from_slice(x);
    let fx = band_flux(&pad, RATE as f64);
    let tot = match fx.energy.iter().sum::<f64>() {
        t if t != 0.0 => t,
        _ => 1.0,
    };
    let len = fx.flux[0].len();
    let mut sum = vec![0f32; len];
    for o in &fx.flux {
        let m = o.iter().cloned().fold(0f32, f32::max);
        if m > 0.0 {
            for (s, v) in sum.iter_mut().zip(o) {
                *s += v / m;
            }
        }
    }
    let onsets = pick_peaks_with(&sum, 0.25, 12, 24).len().max(1);
    let onset_rate = onsets as f64 / seconds.max(0.25);
    // Voicing and glide.
    let part = &x[..x.len().min(20 * RATE as usize)];
    let v16 = resample(part, RATE, 16_000);
    let (mut voiced, mut glide) = (0.0, 0.0);
    if v16.len() > 1600 {
        let tr = pitch_track(&v16);
        let max_r = tr.rms.iter().cloned().fold(0f32, f32::max);
        let (mut loud, mut vo, mut moves, mut steps) = (0usize, 0usize, 0.0, 0usize);
        for i in 0..tr.f0.len() {
            if tr.rms[i] < max_r * 0.05 {
                continue;
            }
            loud += 1;
            if tr.f0[i] > 0.0 {
                vo += 1;
                if i > 0 && tr.f0[i - 1] > 0.0 {
                    let st = (12.0 * (tr.f0[i] as f64 / tr.f0[i - 1] as f64).log2()).abs();
                    if st < 1.0 {
                        moves += st;
                        steps += 1;
                    }
                }
            }
        }
        voiced = if loud > 0 {
            vo as f64 / loud as f64
        } else {
            0.0
        };
        glide = if steps > 0 { moves / steps as f64 } else { 0.0 };
    }
    let mut f: Vec<f64> = mean.to_vec();
    f.extend(sd.iter().map(|v| v.sqrt()));
    f.extend([
        centroid,
        flatness,
        onset_rate,
        seconds,
        loudness,
        fx.energy[0] / tot,
        fx.energy[1] / tot,
        fx.energy[2] / tot,
    ]);
    Features {
        f: f.into_iter().map(r4).collect(),
        seconds: r4(seconds),
        onsets,
        attack: r4(attack),
        decay: r4(decay),
        steady: r4(steady),
        voiced: r4(voiced),
        glide: r4(glide),
        silent: false,
    }
}

/// The raw features made comparable (similar.js embed): logs of what spans decades.
pub fn embed(rec: &Features) -> Vec<f64> {
    let f = &rec.f;
    let mut out = vec![0.0; DIMS];
    if f.len() < DIMS {
        return out;
    }
    out[..2 * MFCC].copy_from_slice(&f[..2 * MFCC]);
    let c = 2 * MFCC;
    out[c] = (f[c].max(20.0) / 1000.0).log2() * 4.0;
    out[c + 1] = f[c + 1].max(1e-4).log10() * 3.0;
    out[c + 2] = (1.0 + f[c + 2]).log2() * 3.0;
    out[c + 3] = (0.05 + f[c + 3]).log2() * 3.0;
    out[c + 4] = f[c + 4] / 4.0;
    for i in c + 5..DIMS {
        out[i] = f[i] * 8.0;
    }
    out
}

/// The sound types a tag filter offers, and the forms.
pub const SOUND_TYPES: [&str; 9] = [
    "kick", "snare", "hat", "perc", "drums", "bass", "pad", "lead", "vocal",
];
pub const FORMS: [&str; 2] = ["loop", "one-shot"];

/// The tags a sound's features earn (similar.js soundTags): its form, then one type.
pub fn sound_tags(rec: &Features) -> Vec<&'static str> {
    if rec.silent || rec.f.len() < DIMS {
        return Vec::new();
    }
    let c = 2 * MFCC;
    let (centroid, flatness, seconds) = (rec.f[c], rec.f[c + 1], rec.f[c + 3]);
    let (low, mid, high) = (rec.f[c + 5], rec.f[c + 6], rec.f[c + 7]);
    let looped = seconds >= 1.2 && rec.onsets >= 3 && rec.steady < 0.25;
    let mut tags = vec![if looped { "loop" } else { "one-shot" }];
    let percussive = rec.attack < 0.05;
    let noisy = flatness > 0.08;
    let ty = if rec.voiced > 0.45
        && rec.glide > 0.06
        && centroid > 250.0
        && centroid < 5000.0
        && !(looped && noisy)
    {
        "vocal"
    } else if looped {
        if noisy || high > 0.1 {
            "drums"
        } else if low > 0.5 || centroid < 300.0 {
            "bass"
        } else {
            "lead"
        }
    } else if percussive
        && seconds < 2.5
        && (noisy || rec.decay < 0.7 || (rec.glide > 0.05 && rec.decay < 1.2))
    {
        if low > 0.55 && centroid < 900.0 {
            "kick"
        } else if high > 0.8 {
            "hat"
        } else if noisy && mid > 0.3 {
            "snare"
        } else {
            "perc"
        }
    } else if low > 0.5 || centroid < 350.0 {
        "bass"
    } else if rec.attack > 0.12 && seconds > 1.2 {
        "pad"
    } else {
        "lead"
    };
    tags.push(ty);
    tags
}

/// A cosine-similarity index over vectors of one length (similar.js createIndex).
pub struct Index {
    pub keys: Vec<String>,
    d: usize,
    mat: Vec<f64>,
}

impl Index {
    /// Standardised by the set's own statistics (and weighted, for [`DIMS`]-long vectors).
    pub fn new(entries: &[(String, Vec<f64>)]) -> Index {
        let n = entries.len();
        let d = entries.first().map_or(0, |e| e.1.len());
        let mut mean = vec![0.0; d];
        let mut sd = vec![0.0; d];
        for (_, v) in entries {
            for j in 0..d {
                mean[j] += v[j] / n as f64;
            }
        }
        for (_, v) in entries {
            for j in 0..d {
                sd[j] += (v[j] - mean[j]).powi(2) / n as f64;
            }
        }
        let w = (d == DIMS).then(weights);
        let scale: Vec<f64> = (0..d)
            .map(|j| w.map_or(1.0, |w| w[j]) / sd[j].sqrt().max(0.05))
            .collect();
        let mut mat = vec![0.0; n * d];
        for (i, (_, v)) in entries.iter().enumerate() {
            let row = &mut mat[i * d..(i + 1) * d];
            let mut s = 0.0;
            for j in 0..d {
                row[j] = (v[j] - mean[j]) * scale[j];
                s += row[j] * row[j];
            }
            let inv = if s > 0.0 { 1.0 / s.sqrt() } else { 0.0 };
            row.iter_mut().for_each(|z| *z *= inv);
        }
        Index {
            keys: entries.iter().map(|e| e.0.clone()).collect(),
            d,
            mat,
        }
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The `k` nearest to `key`, best first: (key, cosine), without the item itself; `keep`
    /// narrows the candidates.
    pub fn nearest(&self, key: &str, k: usize, keep: impl Fn(&str) -> bool) -> Vec<(String, f64)> {
        let Some(me) = self.keys.iter().position(|x| x == key) else {
            return Vec::new();
        };
        let d = self.d;
        let q = &self.mat[me * d..(me + 1) * d];
        let mut best: Vec<(f64, usize)> = Vec::with_capacity(k + 1);
        for i in 0..self.keys.len() {
            if i == me {
                continue;
            }
            let row = &self.mat[i * d..(i + 1) * d];
            let s: f64 = row.iter().zip(q).map(|(a, b)| a * b).sum();
            if best.len() == k && best.last().is_some_and(|b| s <= b.0) {
                continue;
            }
            if !keep(&self.keys[i]) {
                continue;
            }
            let p = best.partition_point(|b| b.0 >= s);
            best.insert(p, (s, i));
            best.truncate(k);
        }
        best.into_iter()
            .map(|(s, i)| (self.keys[i].clone(), s))
            .collect()
    }
}

/// A MIDI clip as numbers (similar.js midiVector): its pitch classes' shares, mean pitch and
/// spread, notes a beat, mean length, mean velocity and how many notes sound at once.
pub fn midi_vector(notes: &[(f64, f64, f64, f64)], looped: f64) -> Vec<f64> {
    let mut v = vec![0.0; 18];
    if notes.is_empty() {
        return v;
    }
    let n = notes.len() as f64;
    let (mut sum, mut len, mut vel) = (0.0, 0.0, 0.0);
    for &(_, p, d, ve) in notes {
        v[(p.rem_euclid(12.0)) as usize % 12] += 1.0 / n;
        sum += p;
        len += d;
        vel += ve;
    }
    let mean = sum / n;
    let sp: f64 = notes.iter().map(|x| (x.1 - mean).powi(2)).sum();
    let mut starts: Vec<i64> = notes.iter().map(|x| (x.0 * 48.0).round() as i64).collect();
    starts.sort_unstable();
    starts.dedup();
    v[12] = mean / 12.0;
    v[13] = (sp / n).sqrt() / 6.0;
    v[14] = (1.0 + n / looped.max(1.0)).log2() * 2.0;
    v[15] = (0.02 + len / n).log2();
    v[16] = vel / n / 64.0;
    v[17] = n / starts.len() as f64;
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, secs: f32, decay: f32) -> Vec<f32> {
        let n = (secs * 48_000.0) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                (t * hz * std::f32::consts::TAU).sin() * 0.5 * (-t * decay).exp()
            })
            .collect()
    }

    fn noise(secs: f32, decay: f32, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..(secs * 48_000.0) as usize)
            .map(|i| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let t = i as f32 / 48_000.0;
                ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * (-t * decay).exp()
            })
            .collect()
    }

    #[test]
    fn a_silent_sound_has_no_tags() {
        let x = vec![0f32; 48_000];
        let f = analyse(&x, &x, 48_000);
        assert!(f.silent);
        assert!(sound_tags(&f).is_empty());
    }

    #[test]
    fn a_low_thump_is_a_kick_and_a_short_hiss_a_hat() {
        // A kick: a falling low sine that dies quickly.
        let k: Vec<f32> = (0..24_000)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                let hz = 50.0 + 100.0 * (-t * 30.0).exp();
                (t * hz * std::f32::consts::TAU).sin() * (-t * 12.0).exp()
            })
            .collect();
        let f = analyse(&k, &k, 48_000);
        assert_eq!(sound_tags(&f), ["one-shot", "kick"], "{f:?}");
        // A hat: high noise, short.
        let n = noise(0.15, 40.0, 7);
        let hp: Vec<f32> = n
            .iter()
            .enumerate()
            .map(|(i, v)| if i > 0 { v - n[i - 1] } else { *v })
            .collect();
        let f = analyse(&hp, &hp, 48_000);
        let tags = sound_tags(&f);
        assert_eq!(tags[0], "one-shot");
        assert!(
            ["hat", "snare", "perc"].contains(&tags[1]),
            "{tags:?} {f:?}"
        );
    }

    #[test]
    fn the_same_sound_at_another_rate_is_the_nearest() {
        let a = tone(220.0, 1.0, 2.0);
        let b = noise(0.5, 10.0, 3);
        let c = tone(880.0, 0.3, 20.0);
        let a2: Vec<f32> = a.iter().map(|v| v * 0.7).collect();
        let entries: Vec<(String, Vec<f64>)> = [("a", &a), ("b", &b), ("c", &c), ("a2", &a2)]
            .iter()
            .map(|(k, x)| (k.to_string(), embed(&analyse(x, x, 48_000))))
            .collect();
        let ix = Index::new(&entries);
        let near = ix.nearest("a", 3, |_| true);
        assert_eq!(near[0].0, "a2", "{near:?}");
        assert!(near[0].1 > near[1].1);
        assert!(ix.nearest("a", 3, |k| k != "a2")[0].1 < near[0].1);
    }

    #[test]
    fn midi_clips_are_described_by_their_notes() {
        let v = midi_vector(&[(0.0, 60.0, 1.0, 100.0), (1.0, 64.0, 1.0, 100.0)], 4.0);
        assert_eq!(v.len(), 18);
        assert!((v[0] - 0.5).abs() < 1e-12 && (v[4] - 0.5).abs() < 1e-12);
        assert!((v[12] - 62.0 / 12.0).abs() < 1e-12);
        assert_eq!(v[17], 1.0);
    }
}
