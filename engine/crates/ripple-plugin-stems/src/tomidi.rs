//! Convert Melody to MIDI and Convert Drums to MIDI (Live's Convert Audio to MIDI), Ripple's own
//! DSP, no model: the page's `app/web/lite/tomidi.js`, step for step (the native app's Convert
//! to MIDI, N7c). Pure functions on 48 kHz audio; notes come back in the audio's own seconds.
//!
//! Melody: YIN (A. de Cheveigné and H. Kawahara, "YIN, a fundamental frequency estimator for
//! speech and music", JASA 111(4), 2002): the difference function by FFT autocorrelation, its
//! cumulative mean normalisation, the absolute threshold and parabolic interpolation; then
//! notes from the pitch track: a run of voiced frames that stays within half a semitone, split
//! where the level rises sharply (a new attack on the same pitch).
//!
//! Drums: spectral flux onset detection (J. P. Bello et al., "A Tutorial on Onset Detection in
//! Music Signals", IEEE Trans. Speech and Audio Processing 13(5), 2005), in three bands (low for
//! the kick, middle for the snare, high for the hi-hats, as in O. Gillet and G. Richard,
//! "Automatic transcription of drum loops", ICASSP 2004), each peak-picked against a moving
//! median, then classified by which bands rose together.

use crate::dsp::{hann, resample, RealFft};

/// A note heard: `t` and `d` in seconds of the audio, `p` its MIDI pitch, `v` its velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub t: f64,
    pub d: f64,
    pub p: u8,
    pub v: u8,
}

/// C1, D1, F#1: the Drum Rack's pads (Live's too).
pub const KICK: u8 = 36;
pub const SNARE: u8 = 38;
pub const HAT: u8 = 42;

fn mono(left: &[f32], right: Option<&[f32]>) -> Vec<f32> {
    match right {
        Some(r) if r.as_ptr() != left.as_ptr() => {
            left.iter().zip(r).map(|(a, b)| (a + b) / 2.0).collect()
        }
        _ => left.to_vec(),
    }
}

// ---- Melody ----

const YIN_RATE: f64 = 16000.0;
const YIN_W: usize = 512;
const YIN_HOP: usize = 160;
const TAU_MIN: f64 = 16000.0 / 1500.0;
const TAU_MAX: usize = 291; // ceil(16000 / 55)

/// The pitch track of mono audio at 16 kHz.
pub struct Track {
    /// Hz per frame, 0 unvoiced.
    pub f0: Vec<f32>,
    pub rms: Vec<f32>,
    pub hop: f64,
    pub offset: f64,
}

/// tomidi.js pitchTrack (threshold 0.15, gate 0.01).
pub fn pitch_track(x: &[f32]) -> Track {
    let (threshold, gate) = (0.15, 0.01);
    let n = (YIN_W + TAU_MAX + YIN_W).next_power_of_two();
    let mut fft = RealFft::new(n);
    let frames = if x.len() >= YIN_W + TAU_MAX {
        (x.len() - YIN_W - TAU_MAX) / YIN_HOP + 1
    } else {
        0
    };
    let mut f0 = vec![0f32; frames];
    let mut rms = vec![0f32; frames];
    let (mut a, mut b) = (vec![0f64; n], vec![0f64; n]);
    let h = n / 2 + 1;
    let (mut ar, mut ai, mut br, mut bi) =
        (vec![0f64; h], vec![0f64; h], vec![0f64; h], vec![0f64; h]);
    let mut corr = vec![0f64; n];
    let mut d = vec![0f64; TAU_MAX + 1];
    let mut sq = vec![0f64; x.len() + 1];
    for i in 0..x.len() {
        sq[i + 1] = sq[i] + x[i] as f64 * x[i] as f64;
    }
    for f in 0..frames {
        let t = f * YIN_HOP;
        a.fill(0.0);
        b.fill(0.0);
        for i in 0..YIN_W {
            a[i] = x[t + i] as f64;
        }
        for i in 0..YIN_W + TAU_MAX {
            b[i] = x[t + i] as f64;
        }
        fft.forward(&a, &mut ar, &mut ai);
        fft.forward(&b, &mut br, &mut bi);
        for k in 0..h {
            let re = ar[k] * br[k] + ai[k] * bi[k];
            let im = ar[k] * bi[k] - ai[k] * br[k];
            ar[k] = re;
            ai[k] = im;
        }
        fft.inverse(&ar, &ai, &mut corr);
        let e0 = sq[t + YIN_W] - sq[t];
        rms[f] = (e0 / YIN_W as f64).sqrt() as f32;
        let mut run = 0.0;
        d[0] = 1.0;
        for tau in 1..=TAU_MAX {
            let et = sq[t + tau + YIN_W] - sq[t + tau];
            let diff = e0 + et - 2.0 * corr[tau];
            run += diff;
            d[tau] = if run > 0.0 {
                diff * tau as f64 / run
            } else {
                1.0
            };
        }
        if (rms[f] as f64) < gate {
            continue;
        }
        let mut best: Option<usize> = None;
        let mut tau = TAU_MIN.ceil() as usize;
        while tau < TAU_MAX {
            if d[tau] < threshold {
                while tau + 1 < TAU_MAX && d[tau + 1] < d[tau] {
                    tau += 1;
                }
                best = Some(tau);
                break;
            }
            tau += 1;
        }
        let Some(best) = best else { continue };
        let (s0, s1, s2) = (d[best - 1], d[best], d[best + 1]);
        let den = s0 + s2 - 2.0 * s1;
        let shift = if den.abs() > 1e-12 {
            (s0 - s2) / (2.0 * den)
        } else {
            0.0
        };
        f0[f] = (YIN_RATE / (best as f64 + shift.clamp(-1.0, 1.0))) as f32;
    }
    Track {
        f0,
        rms,
        hop: YIN_HOP as f64 / YIN_RATE,
        offset: YIN_W as f64 / 2.0 / YIN_RATE,
    }
}

fn midi_of(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// tomidi.js melodyNotes (minNote 0.06 s, attack 2.2).
pub fn melody_notes(tr: &Track) -> Vec<Note> {
    let (min_note, attack) = (0.06, 2.2f32);
    let n = tr.f0.len();
    let mut pitch = vec![0f64; n];
    for i in 0..n {
        if tr.f0[i] == 0.0 {
            continue;
        }
        let mut near: Vec<f64> = (i.saturating_sub(2)..=(i + 2).min(n - 1))
            .filter(|&j| tr.f0[j] != 0.0)
            .map(|j| midi_of(tr.f0[j] as f64))
            .collect();
        near.sort_by(f64::total_cmp);
        pitch[i] = near[near.len() >> 1];
    }
    let peak = tr.rms.iter().fold(0f32, |a, &b| a.max(b));
    let mut notes = Vec::new();
    let (mut start, mut sum, mut count, mut level): (Option<usize>, f64, f64, f32) =
        (None, 0.0, 0.0, 0.0);
    let close = |end: usize,
                 start: &mut Option<usize>,
                 sum: &mut f64,
                 count: &mut f64,
                 level: &mut f32,
                 notes: &mut Vec<Note>| {
        if let Some(s) = *start {
            if (end - s) as f64 * tr.hop >= min_note {
                let p = js_round(*sum / *count);
                let pk = if peak > 0.0 { peak } else { 1.0 };
                let v = js_round(40.0 + 87.0 * ((*level / pk) as f64).sqrt()).clamp(20.0, 127.0);
                notes.push(Note {
                    t: s as f64 * tr.hop + tr.offset,
                    d: (end - s) as f64 * tr.hop,
                    p: p.clamp(0.0, 127.0) as u8,
                    v: v as u8,
                });
            }
        }
        *start = None;
        *sum = 0.0;
        *count = 0.0;
        *level = 0.0;
    };
    for i in 0..n {
        if pitch[i] == 0.0 {
            close(i, &mut start, &mut sum, &mut count, &mut level, &mut notes);
            continue;
        }
        if start.is_some() {
            let now = sum / count;
            let rises =
                i >= 2 && tr.rms[i] > attack * 1e-6f32.max(tr.rms[i - 1].min(tr.rms[i - 2]));
            let away = (pitch[i] - now).abs() > 0.6
                && (i + 1 >= n || pitch[i + 1] == 0.0 || (pitch[i + 1] - now).abs() > 0.6);
            if away || rises {
                close(i, &mut start, &mut sum, &mut count, &mut level, &mut notes);
            }
        }
        if start.is_none() {
            start = Some(i);
        }
        sum += pitch[i];
        count += 1.0;
        level = level.max(tr.rms[i]);
    }
    close(n, &mut start, &mut sum, &mut count, &mut level, &mut notes);
    notes
}

/// The melody of 48 kHz audio, in seconds.
pub fn melody_to_notes(left: &[f32], right: Option<&[f32]>) -> Vec<Note> {
    let x = resample(&mono(left, right), 48000, YIN_RATE as u32);
    melody_notes(&pitch_track(&x))
}

// ---- Drums ----

const DRUM_N: usize = 2048;
const DRUM_HOP: usize = 256;
const BANDS: [(f64, f64); 3] = [(30.0, 110.0), (180.0, 3000.0), (6000.0, 18000.0)];
/// tomidi.js BAND_FLOOR: the least share of the loudest band's energy a band needs.
pub const BAND_FLOOR: [f64; 3] = [0.02, 0.02, 0.002];
const LEAK_QUANTILE: f64 = 0.5;
const LEAK_MARGIN: f32 = 1.3;

/// Each band's onset strength per frame, each band's energy, the hop in seconds.
pub struct Flux {
    pub flux: [Vec<f32>; 3],
    pub energy: [f64; 3],
    pub hop: f64,
}

/// tomidi.js bandFlux: half-wave rectified flux of the magnitude, per band.
pub fn band_flux(x: &[f32], rate: f64) -> Flux {
    let frames = if x.len() >= DRUM_N {
        (x.len() - DRUM_N) / DRUM_HOP + 1
    } else {
        0
    };
    let mut fft = RealFft::new(DRUM_N);
    let w = hann(DRUM_N);
    let mut buf = vec![0f64; DRUM_N];
    let h = DRUM_N / 2 + 1;
    let (mut re, mut im) = (vec![0f64; h], vec![0f64; h]);
    let bins: Vec<(usize, usize)> = BANDS
        .iter()
        .map(|(lo, hi)| {
            (
                (js_round(lo * DRUM_N as f64 / rate) as usize).max(1),
                (js_round(hi * DRUM_N as f64 / rate) as usize).min(DRUM_N / 2),
            )
        })
        .collect();
    let mut prev = vec![0f64; h];
    let mut flux = [vec![0f32; frames], vec![0f32; frames], vec![0f32; frames]];
    let mut energy = [0f64; 3];
    for f in 0..frames {
        for i in 0..DRUM_N {
            buf[i] = x[f * DRUM_HOP + i] as f64 * w[i];
        }
        fft.forward(&buf, &mut re, &mut im);
        for (k, &(a, b)) in bins.iter().enumerate() {
            let mut s = 0.0;
            for j in a..=b {
                let m = re[j].hypot(im[j]);
                energy[k] += m * m;
                let rise = m - prev[j];
                if rise > 0.0 && f > 0 {
                    s += rise;
                }
            }
            flux[k][f] = (s / (b - a + 1) as f64) as f32;
        }
        for j in 0..h {
            prev[j] = re[j].hypot(im[j]);
        }
    }
    Flux {
        flux,
        energy,
        hop: DRUM_HOP as f64 / rate,
    }
}

fn sorted(o: &[f32]) -> Vec<f32> {
    let mut s = o.to_vec();
    s.sort_by(f32::total_cmp);
    s
}

fn p99(o: &[f32]) -> f32 {
    let s = sorted(o);
    if s.is_empty() {
        return 0.0;
    }
    s[(0.99 * (s.len() - 1) as f64).floor() as usize]
}

/// tomidi.js pickPeaks (delta 0.2, gap 10, span 24): [(frame, strength / the 99th
/// percentile)].
pub fn pick_peaks(o: &[f32]) -> Vec<(usize, f32)> {
    pick_peaks_with(o, 0.2, 10, 24)
}

/// tomidi.js pickPeaks with its options (similar.js counts onsets with delta 0.25, gap 12).
pub fn pick_peaks_with(o: &[f32], delta: f32, gap: i64, span: usize) -> Vec<(usize, f32)> {
    let top = p99(o);
    if top.is_nan() || top <= 0.0 {
        return Vec::new();
    }
    let mut out: Vec<(usize, f32)> = Vec::new();
    let mut last = i64::MIN / 2;
    let mut win = Vec::new();
    for i in 1..o.len().saturating_sub(1) {
        if !(o[i] >= o[i - 1] && o[i] > o[i + 1]) {
            continue;
        }
        win.clear();
        win.extend_from_slice(&o[i.saturating_sub(span)..=(i + span).min(o.len() - 1)]);
        win.sort_by(f32::total_cmp);
        let med = win[win.len() >> 1];
        if o[i] < med + delta * top {
            continue;
        }
        if (i as i64) - last < gap {
            if let Some(l) = out.last_mut() {
                if o[i] > l.1 {
                    *l = (i, o[i]);
                }
            }
            last = i as i64;
            continue;
        }
        out.push((i, o[i]));
        last = i as i64;
    }
    out.into_iter()
        .map(|(i, v)| {
            let mut j = i;
            while j > 0 && i - j < 8 && o[j - 1] >= 0.5 * v && o[j - 1] <= o[j] {
                j -= 1;
            }
            (j, v / top)
        })
        .collect()
}

/// Drum hits of 48 kHz audio on the kick, snare and hi-hat pads (tomidi.js drumsToNotes).
pub fn drums_to_notes(left: &[f32], right: Option<&[f32]>) -> Vec<Note> {
    let rate = 48000.0;
    let x = mono(left, right);
    let Flux { flux, energy, hop } = band_flux(&x, rate);
    let loudest = energy.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
    let heard: Vec<bool> = (0..3)
        .map(|k| loudest > 0.0 && energy[k] >= BAND_FLOOR[k] * loudest)
        .collect();
    let peaks: Vec<Vec<(usize, f32)>> = (0..3)
        .map(|k| {
            if heard[k] {
                pick_peaks(&flux[k])
            } else {
                Vec::new()
            }
        })
        .collect();
    let norm: Vec<f32> = (0..3)
        .map(|k| {
            let v = p99(&flux[k]);
            if v == 0.0 || v.is_nan() {
                1.0
            } else {
                v
            }
        })
        .collect();
    let raw = |k: usize, i: usize| -> f32 {
        let n = flux[k].len();
        let (lo, hi) = (i.saturating_sub(2), (i + 2).min(n.saturating_sub(1)));
        flux[k]
            .iter()
            .take(hi + 1)
            .skip(lo)
            .fold(0f32, |m, &x| m.max(x))
    };
    let rel = |k: usize, i: usize| raw(k, i) / norm[k];
    // kickLeak: the snare band's flux over the kick band's at the kick hits, their median.
    let mut r: Vec<f32> = peaks[0]
        .iter()
        .map(|&(i, _)| raw(1, i) / 1e-12f32.max(raw(0, i)))
        .collect();
    r.sort_by(f32::total_cmp);
    let leak = if r.is_empty() {
        0.0
    } else {
        r[(LEAK_QUANTILE * (r.len() - 1) as f64).floor() as usize]
    };
    let at = |k: usize, i: usize| if heard[k] { rel(k, i) } else { 0.0 };
    let pitches = [KICK, SNARE, HAT];
    let mut notes = Vec::new();
    for (k, list) in peaks.iter().enumerate() {
        for &(i0, v) in list {
            let mut i = i0;
            if k == 1 && at(0, i) > 0.9 * at(1, i) {
                continue;
            }
            if k == 1 && raw(1, i) < LEAK_MARGIN * leak * raw(0, i) {
                continue;
            }
            if k == 2 && rel(1, i) > 1.6 * at(2, i) {
                continue;
            }
            if k == 0 && at(1, i) > 2.5 * at(0, i) {
                continue;
            }
            if k == 0 {
                let m = &flux[1];
                for j in i.saturating_sub(6).max(1)..i {
                    if m[j] >= m[j - 1] && m[j] > m[j + 1] && m[j] >= 0.3 * norm[1] {
                        i = j;
                        break;
                    }
                }
            }
            notes.push(Note {
                t: i as f64 * hop + (DRUM_N / 2 + DRUM_HOP) as f64 / rate,
                d: 0.1,
                p: pitches[k],
                v: js_round(30.0 + 97.0 * (v as f64).min(1.0)).clamp(20.0, 127.0) as u8,
            });
        }
    }
    notes.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.p.cmp(&b.p)));
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, secs: f64, amp: f32) -> Vec<f32> {
        (0..(secs * 48000.0) as usize)
            .map(|i| amp * (2.0 * std::f64::consts::PI * hz * i as f64 / 48000.0).sin() as f32)
            .collect()
    }

    #[test]
    fn a_melody_of_three_notes_reads_as_three_notes() {
        let mut x = Vec::new();
        for (hz, p) in [(261.63, 60u8), (329.63, 64), (392.0, 67)] {
            let _ = p;
            x.extend(sine(hz, 0.4, 0.5));
            x.extend(vec![0.0; 4800]);
        }
        let notes = melody_to_notes(&x, None);
        let ps: Vec<u8> = notes.iter().map(|n| n.p).collect();
        assert_eq!(ps, [60, 64, 67], "{notes:?}");
        assert!((notes[0].t - 0.0).abs() < 0.05, "{notes:?}");
        assert!((notes[1].t - 0.5).abs() < 0.05, "{notes:?}");
        assert!(notes.iter().all(|n| (n.d - 0.4).abs() < 0.06), "{notes:?}");
        // What the page's tomidi.js finds in the same audio.
        let page = [(0.016, 0.39), (0.506, 0.4), (1.006, 0.41)];
        for (n, (t, d)) in notes.iter().zip(page) {
            assert!(
                (n.t - t).abs() < 1e-9 && (n.d - d).abs() < 1e-9 && n.v == 127,
                "{notes:?}"
            );
        }
    }

    #[test]
    fn silence_has_no_notes() {
        let x = vec![0f32; 48000];
        assert!(melody_to_notes(&x, None).is_empty());
        assert!(drums_to_notes(&x, None).is_empty());
    }

    /// A kick: a sine sweeping down from 150 to 50 Hz with a fast decay and a click.
    fn kick() -> Vec<f32> {
        let n = 12000;
        let mut ph = 0.0f64;
        (0..n)
            .map(|i| {
                let t = i as f64 / 48000.0;
                let hz = 50.0 + 100.0 * (-t * 30.0).exp();
                ph += 2.0 * std::f64::consts::PI * hz / 48000.0;
                (0.9 * (-t * 12.0).exp() * ph.sin()) as f32
            })
            .collect()
    }

    #[test]
    fn kicks_on_the_beat_land_on_the_kick_pad() {
        let mut x = vec![0f32; 48000 * 2];
        for b in 0..4 {
            let at = b * 24000;
            for (i, s) in kick().into_iter().enumerate() {
                x[at + i] += s;
            }
        }
        let notes = drums_to_notes(&x, None);
        let kicks: Vec<&Note> = notes.iter().filter(|n| n.p == KICK).collect();
        assert_eq!(kicks.len(), 4, "{notes:?}");
        // What the page's tomidi.js finds in the same audio.
        let page = [
            (0.032, 75),
            (0.496, 127),
            (0.9973333333333333, 127),
            (1.4933333333333332, 127),
        ];
        for (k, (t, v)) in kicks.iter().zip(page) {
            assert!((k.t - t).abs() < 1e-9 && k.v == v, "{notes:?}");
        }
    }
}
