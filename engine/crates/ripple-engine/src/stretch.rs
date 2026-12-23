//! Warping, worked out ahead of playback (never on the audio thread): time-stretching that keeps
//! the pitch (WSOLA: overlap-add of windows from the source, each nudged to where it lines up best
//! with what came before), and finding a recording's tempo.
//!
//! A warped clip is rendered through a [`WarpMap`] (which source frame each output frame plays:
//! its warp markers and the song's tempo map, worked out by the page) in one of Ableton's warp
//! modes ([`Mode`]): Beats slices at transients, Tones is WSOLA, Complex a phase vocoder with
//! phase locking, Re-Pitch varispeed. [`transients`] finds where the hits are.
//!
//! Tones and Re-Pitch also run in real time in the engine ([`ClipWarp`]): placed by beats and
//! warped as they play, so a tempo change is heard at once.

use crate::clock::Timeline;

/// Window length (about 43 ms at 48 kHz) and the output hop between windows.
const N: usize = 2048;
const HS: usize = N / 2;
/// How far a window may move to line up, each way, in frames.
const SEEK: usize = 384;
/// Line-up is judged on every this-many-th frame (speed; the result barely changes).
const STEP: usize = 4;

/// The Hann window, the same bits on every target ([`crate::dsp::portable_cos`]): a page's
/// stretch (wasm) and the desktop's (ripple-bridge) of one recording come out identical.
fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let x = std::f32::consts::TAU * i as f32 / n as f32;
            (0.5 - 0.5 * crate::dsp::portable_cos(x as f64)) as f32
        })
        .collect()
}

/// Stretches stereo audio by `factor` (2.0: twice as long, half the speed, same pitch). Returns
/// the new left and right, `round(len · factor)` frames long.
pub fn stretch(left: &[f32], right: &[f32], factor: f64) -> (Vec<f32>, Vec<f32>) {
    let len = left.len().min(right.len());
    let out_len = (len as f64 * factor).round() as usize;
    if len == 0 || out_len == 0 {
        return (Vec::new(), Vec::new());
    }
    if (factor - 1.0).abs() < 1e-9 {
        return (left[..len].to_vec(), right[..len].to_vec());
    }
    let win = hann(N);
    let mono: Vec<f32> = (0..len).map(|i| left[i] + right[i]).collect();
    let at = |x: &[f32], i: isize| -> f32 {
        if i < 0 || i as usize >= x.len() {
            0.0
        } else {
            x[i as usize]
        }
    };
    let mut out_l = vec![0.0f32; out_len + N];
    let mut out_r = vec![0.0f32; out_len + N];
    let mut norm = vec![0.0f32; out_len + N];
    let ha = HS as f64 / factor; // input hop
                                 // Where the previous window was taken from: its natural continuation is the target.
    let mut prev: isize = 0;
    let mut k = 0usize;
    loop {
        let out_at = k * HS;
        if out_at >= out_len {
            break;
        }
        let nominal = (k as f64 * ha).round() as isize;
        let pos = if k == 0 {
            0
        } else {
            let target = prev + HS as isize; // what would have followed the last window
            let mut best = nominal;
            let mut best_score = f32::NEG_INFINITY;
            let lo = (nominal - SEEK as isize).max(0);
            let hi = nominal + SEEK as isize;
            let mut cand = lo;
            while cand <= hi {
                // Normalised cross-correlation over the overlap (the window's first half).
                let (mut xy, mut yy) = (0.0f32, 1e-9f32);
                let mut j = 0;
                while j < HS {
                    let a = at(&mono, target + j as isize);
                    let b = at(&mono, cand + j as isize);
                    xy += a * b;
                    yy += b * b;
                    j += STEP * 2;
                }
                let score = xy / yy.sqrt();
                if score > best_score {
                    best_score = score;
                    best = cand;
                }
                cand += STEP as isize;
            }
            best
        };
        for j in 0..N {
            let w = win[j];
            out_l[out_at + j] += at(left, pos + j as isize) * w;
            out_r[out_at + j] += at(right, pos + j as isize) * w;
            norm[out_at + j] += w;
        }
        prev = pos;
        k += 1;
    }
    for i in 0..out_len {
        // Hann at 50% overlap sums to 1 inside; the edges are evened out.
        let g = if norm[i] > 1e-3 { 1.0 / norm[i] } else { 0.0 };
        out_l[i] *= g;
        out_r[i] *= g;
    }
    out_l.truncate(out_len);
    out_r.truncate(out_len);
    (out_l, out_r)
}

/// The tempo of a recording, in beats per minute (between 70 and 180), or `None` when it has no
/// clear beat. Onsets (rises in loudness, mostly above the bass) are autocorrelated, with a mild
/// preference for tempos near 120.
pub fn detect_tempo(left: &[f32], right: &[f32], rate: u32) -> Option<f32> {
    const HOP: usize = 256;
    let len = left.len().min(right.len());
    if len < rate as usize * 4 {
        return None; // too short to tell
    }
    // A first difference takes the bass down; energy per hop; the rises are the onsets.
    let mut energy = Vec::with_capacity(len / HOP);
    let mut last = 0.0f32;
    for h in 0..len / HOP {
        let mut e = 0.0f32;
        for i in h * HOP..(h + 1) * HOP {
            let x = left[i] + right[i];
            let d = x - last;
            last = x;
            e += d * d;
        }
        energy.push((e / HOP as f32 + 1e-10).ln());
    }
    let onset: Vec<f32> = energy.windows(2).map(|w| (w[1] - w[0]).max(0.0)).collect();
    let mean = onset.iter().sum::<f32>() / onset.len() as f32;
    let flux: Vec<f32> = onset.iter().map(|x| x - mean).collect();
    let fps = rate as f32 / HOP as f32; // onset frames per second
    let lag_of = |bpm: f32| 60.0 * fps / bpm;
    let (min_lag, max_lag) = (lag_of(180.0).floor() as usize, lag_of(70.0).ceil() as usize);
    let ac = |lag: usize| -> f32 {
        let mut s = 0.0;
        for i in lag..flux.len() {
            s += flux[i] * flux[i - lag];
        }
        s / (flux.len() - lag) as f32
    };
    let zero = ac(0);
    if zero < 0.05 {
        return None; // nothing rises and falls: no beat
    }
    let mut best = (0usize, f32::NEG_INFINITY);
    for lag in min_lag..=max_lag.min(flux.len() / 2) {
        let bpm = 60.0 * fps / lag as f32;
        let prefer = (-(bpm / 120.0).log2().powi(2) / (2.0 * 0.6f32.powi(2))).exp();
        // A beat repeats: count the second and third multiples too.
        let mut v = ac(lag);
        if lag * 2 < flux.len() {
            v += 0.5 * ac(lag * 2);
        }
        let score = v * prefer;
        if score > best.1 {
            best = (lag, score);
        }
    }
    if best.0 == 0 || ac(best.0) / zero < 0.05 {
        return None;
    }
    // Refine between neighbouring lags (parabola through three points).
    let l = best.0;
    let (a, b, c) = (ac(l - 1), ac(l), ac(l + 1));
    let shift = if (a - 2.0 * b + c).abs() > 1e-12 {
        0.5 * (a - c) / (a - 2.0 * b + c)
    } else {
        0.0
    };
    let bpm = 60.0 * fps / (l as f32 + shift.clamp(-0.5, 0.5));
    Some((bpm * 10.0).round() / 10.0)
}

// ---- Warp maps, modes and rendering ----

/// How a warped clip keeps its sound as it is stretched (Ableton's warp modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Cut at the transients, each piece played at its own speed from where it now falls.
    Beats,
    /// WSOLA: good for one voice or instrument.
    Tones,
    /// A phase vocoder with phase locking: whole mixes, chords, pads.
    Complex,
    /// Complex that keeps the spectral envelope in place when transposed: voices keep their
    /// formants.
    ComplexPro,
    /// Varispeed: the pitch follows the speed, like a tape.
    Repitch,
    /// Grains (Live's Texture): overlapping windows read from where the map puts them, each
    /// scattered a little at random by its flux; for textures, pads and noise, where a
    /// smeared, cloudy stretch is wanted. Its grain size and flux are [`Sound`]'s `envelope`
    /// and `formants` ([`texture_grain`]).
    Texture,
}

impl Mode {
    /// 0 Beats, 1 Tones, 2 Complex, 3 Re-Pitch, 6 Complex Pro, 7 Texture (the codes across
    /// the wasm boundary; 4 and 5 are a render's).
    pub fn from_index(i: u32) -> Self {
        match i {
            0 => Mode::Beats,
            1 => Mode::Tones,
            3 => Mode::Repitch,
            6 => Mode::ComplexPro,
            7 => Mode::Texture,
            _ => Mode::Complex,
        }
    }
}

/// Which source frame each output frame plays: straight lines through (output, source) points,
/// both increasing. Past the ends the end segments go on (one point: one to one).
#[derive(Debug, Clone, PartialEq)]
pub struct WarpMap {
    pts: Vec<(f64, f64)>,
}

impl WarpMap {
    pub fn new(points: &[(f64, f64)]) -> Self {
        let mut pts: Vec<(f64, f64)> = Vec::with_capacity(points.len());
        for &(o, s) in points {
            if !o.is_finite() || !s.is_finite() {
                continue;
            }
            match pts.last() {
                Some(&(lo, ls)) if o <= lo || s < ls => continue,
                _ => pts.push((o, s)),
            }
        }
        if pts.is_empty() {
            pts.push((0.0, 0.0));
        }
        Self { pts }
    }

    /// Stretched by `factor` throughout (2: twice as long).
    pub fn steady(factor: f64) -> Self {
        Self::new(&[(0.0, 0.0), (factor.max(1e-6), 1.0)])
    }

    fn slope(&self, i: usize) -> f64 {
        match (self.pts.get(i), self.pts.get(i + 1)) {
            (Some(a), Some(b)) => (b.1 - a.1) / (b.0 - a.0),
            _ => 1.0,
        }
    }

    /// The segment `x` (an output frame, or a source frame with `by_src`) is in.
    fn seg(&self, x: f64, by_src: bool) -> usize {
        let i = if by_src {
            self.pts.partition_point(|p| p.1 <= x)
        } else {
            self.pts.partition_point(|p| p.0 <= x)
        };
        i.saturating_sub(1).min(self.pts.len().saturating_sub(2))
    }

    /// The source frame output frame `out` plays (fractional).
    pub fn src_at(&self, out: f64) -> f64 {
        let i = self.seg(out, false);
        let p = self.pts[i];
        p.1 + (out - p.0) * self.slope(i)
    }

    /// The output frame where source frame `src` is played.
    pub fn out_at(&self, src: f64) -> f64 {
        let i = self.seg(src, true);
        let p = self.pts[i];
        let k = self.slope(i);
        if k <= 1e-12 {
            return p.0;
        }
        p.0 + (src - p.1) / k
    }
}

/// How a warped clip sounds besides its timing: Beats' envelope (0..1: 1 lets each piece ring to
/// its end, lower fades each one out over its slot), the transposition as a ratio (Beats,
/// Complex, Complex Pro; 1: none), and how much of the spectral envelope stays put when
/// transposed (Complex Pro, 0..1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sound {
    pub envelope: f32,
    pub ratio: f32,
    pub formants: f32,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            envelope: 1.0,
            ratio: 1.0,
            formants: 1.0,
        }
    }
}

impl Sound {
    /// Transposed by `semitones` (clamped to ±48), keeping `formants` (0..1) of the envelope.
    pub fn transposed(envelope: f32, semitones: f32, formants: f32) -> Self {
        let st = if semitones.is_finite() {
            semitones.clamp(-48.0, 48.0)
        } else {
            0.0
        };
        Self {
            envelope: if envelope.is_finite() {
                envelope.clamp(0.0, 1.0)
            } else {
                1.0
            },
            ratio: crate::pvoc::semitone_ratio(st),
            formants: if formants.is_finite() {
                formants.clamp(0.0, 1.0)
            } else {
                1.0
            },
        }
    }

    /// The formants kept in `mode` (only Complex Pro keeps any).
    fn formants_in(&self, mode: Mode) -> f32 {
        if mode == Mode::ComplexPro {
            self.formants
        } else {
            0.0
        }
    }
}

/// Renders output frames `from..to` of a warped clip: what `map` says each plays, in `mode`.
/// `marks`: source frames where the hits are (Beats cuts there; Complex starts its phases afresh
/// there, so attacks stay sharp). `envelope` (0..1, Beats only): 1 lets each piece ring to its
/// end, lower fades each one out over its slot.
#[allow(clippy::too_many_arguments)]
pub fn render(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    mode: Mode,
    from: usize,
    to: usize,
    marks: &[f64],
    envelope: f32,
) -> (Vec<f32>, Vec<f32>) {
    let sound = Sound {
        envelope,
        ..Sound::default()
    };
    render_sound(left, right, map, mode, from, to, marks, sound)
}

/// [`render`] with a transposition and formants ([`Sound`]).
#[allow(clippy::too_many_arguments)]
pub fn render_sound(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    mode: Mode,
    from: usize,
    to: usize,
    marks: &[f64],
    sound: Sound,
) -> (Vec<f32>, Vec<f32>) {
    let len = left.len().min(right.len());
    let (left, right) = (&left[..len], &right[..len]);
    if to <= from || len == 0 {
        return (
            vec![0.0; to.saturating_sub(from)],
            vec![0.0; to.saturating_sub(from)],
        );
    }
    match mode {
        Mode::Repitch => repitch(left, right, map, from, to),
        Mode::Tones => wsola(left, right, map, from, to),
        Mode::Texture => {
            let n = to - from;
            let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
            texture_fill(
                left,
                right,
                from as i64,
                0,
                &mut l,
                &mut r,
                |f| map.src_at(f),
                sound,
            );
            (l, r)
        }
        Mode::Complex | Mode::ComplexPro => {
            let mut sorted = marks.to_vec();
            sorted.sort_by(f64::total_cmp);
            vocoder(
                left,
                right,
                map,
                from,
                to,
                &sorted,
                sound.ratio,
                sound.formants_in(mode),
            )
        }
        Mode::Beats => slices(
            left,
            right,
            map,
            from,
            to,
            marks,
            sound.envelope,
            sound.ratio,
        ),
    }
}

/// A frame of `x` between samples (cubic Hermite), silence outside.
#[inline]
fn cubic(x: &[f32], t: f64) -> f32 {
    let i = t.floor();
    let f = (t - i) as f32;
    let i = i as isize;
    let at = |k: isize| -> f32 {
        if k < 0 || k as usize >= x.len() {
            0.0
        } else {
            x[k as usize]
        }
    };
    let (y0, y1, y2, y3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + y1
}

fn repitch(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    from: usize,
    to: usize,
) -> (Vec<f32>, Vec<f32>) {
    let n = to - from;
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut i = map.seg(from as f64, false);
    for o in 0..n {
        let out = (from + o) as f64;
        while i + 2 < map.pts.len() && map.pts[i + 1].0 <= out {
            i += 1;
        }
        let p = map.pts[i];
        let s = p.1 + (out - p.0) * map.slope(i);
        l[o] = cubic(left, s);
        r[o] = cubic(right, s);
    }
    (l, r)
}

/// WSOLA following a map: each window's place in the source is where the map puts its middle,
/// nudged to line up with what the last window would have gone on to.
fn wsola(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    from: usize,
    to: usize,
) -> (Vec<f32>, Vec<f32>) {
    let n = to - from;
    let start = from as isize - HS as isize;
    let size = n + HS + N;
    let win = hann(N);
    let at = |x: &[f32], i: isize| -> f32 {
        if i < 0 || i as usize >= x.len() {
            0.0
        } else {
            x[i as usize]
        }
    };
    let (mut ol, mut or, mut norm) = (vec![0.0f32; size], vec![0.0f32; size], vec![0.0f32; size]);
    let mut prev: Option<isize> = None;
    let mut k = 0usize;
    loop {
        let p = start + (k * HS) as isize;
        if p >= to as isize {
            break;
        }
        let nominal = (map.src_at(p as f64 + HS as f64) - HS as f64).round() as isize;
        // The first two where the map puts them (as the engine's, which starts its windows
        // afresh after a jump without a search, so no block pays for one); then lined up.
        let pos = match prev {
            Some(prev) if k >= 2 => line_up(left, right, prev + HS as isize, nominal),
            _ => nominal,
        };
        let o = (p - start) as usize;
        for j in 0..N {
            let w = win[j];
            ol[o + j] += at(left, pos + j as isize) * w;
            or[o + j] += at(right, pos + j as isize) * w;
            norm[o + j] += w;
        }
        prev = Some(pos);
        k += 1;
    }
    finish(ol, or, &norm, HS, n)
}

/// Divides by the windows' sum and keeps `n` frames from `skip`.
fn finish(
    mut l: Vec<f32>,
    mut r: Vec<f32>,
    norm: &[f32],
    skip: usize,
    n: usize,
) -> (Vec<f32>, Vec<f32>) {
    for i in 0..l.len() {
        let g = if norm[i] > 1e-3 { 1.0 / norm[i] } else { 0.0 };
        l[i] *= g;
        r[i] *= g;
    }
    (l[skip..skip + n].to_vec(), r[skip..skip + n].to_vec())
}

/// A phase vocoder following a map ([`crate::pvoc`]: identity phase locking, a fresh start at
/// each hit, transposed by `ratio`, keeping `formants` of the spectral envelope). `marks`
/// sorted. The same frames, from the same places, as [`crate::pvoc::LiveVoc`] makes from a
/// clip's start.
#[allow(clippy::too_many_arguments)]
fn vocoder(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    from: usize,
    to: usize,
    marks: &[f64],
    ratio: f32,
    formants: f32,
) -> (Vec<f32>, Vec<f32>) {
    use crate::pvoc::{Pvoc, PH, PN};
    let n = to - from;
    let lead = PN - PH;
    let start = from as isize - lead as isize;
    let size = n + lead + PN;
    let mut pv = Pvoc::new();
    let (mut ol, mut or, mut norm) = (vec![0.0f32; size], vec![0.0f32; size], vec![0.0f32; size]);
    let mut prev_c: Option<f64> = None;
    let mut m = 0usize;
    loop {
        let p = start + (m * PH) as isize;
        if p >= to as isize {
            break;
        }
        let c = map.src_at(p as f64 + (PN / 2) as f64);
        let (a, reset, plain) = match crate::pvoc::anchored(p as f64, c, marks, |m| map.out_at(m)) {
            Some(a) => (a, true, false),
            None => (
                (c - (PN / 2) as f64).round() as isize,
                crate::pvoc::resets(prev_c, c, marks),
                true,
            ),
        };
        // A frame before a hit stops short of it (no pre-echo), as the engine's does.
        let cut = if plain {
            crate::pvoc::cut_at(p as f64, a, marks, |m| map.out_at(m))
        } else {
            None
        };
        pv.frame_cut(left, right, a, reset, ratio, formants, cut);
        let o = (p - start) as usize;
        let win = pv.window();
        for j in 0..PN {
            ol[o + j] += pv.left[j];
            or[o + j] += pv.right[j];
            norm[o + j] += win[j] * win[j];
        }
        prev_c = Some(c);
        m += 1;
    }
    finish(ol, or, &norm, lead, n)
}

/// Beats: the recording cut at `marks`, each piece played at its own speed from where the map
/// puts its start, stopping at its own end or where the next one starts.
#[allow(clippy::too_many_arguments)]
fn slices(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    from: usize,
    to: usize,
    marks: &[f64],
    envelope: f32,
    ratio: f32,
) -> (Vec<f32>, Vec<f32>) {
    let n = to - from;
    let len = left.len();
    let ratio = if ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        1.0
    };
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut cuts: Vec<usize> = marks
        .iter()
        .filter(|t| t.is_finite() && **t > 0.0 && **t < len as f64)
        .map(|t| t.round() as usize)
        .collect();
    cuts.push(0);
    cuts.sort_unstable();
    cuts.dedup();
    let envelope = envelope.clamp(0.0, 1.0);
    for (i, &s0) in cuts.iter().enumerate() {
        let s1 = cuts.get(i + 1).copied().unwrap_or(len);
        let o0 = map.out_at(s0 as f64).round();
        let o1 = map.out_at(s1 as f64).round();
        if o1 <= from as f64 || o0 >= to as f64 || o1 <= o0 {
            continue;
        }
        let slot = (o1 - o0) as f32;
        let play = slice_play(slot, (s1 - s0) as f32, ratio);
        let lo = (o0 as isize).max(from as isize) as usize;
        let hi = ((o0 + play as f64) as usize).min(to);
        for o in lo..hi {
            let d = (o as f64 - o0) as f32;
            let Some((s, g)) = slice_at(s0 as f64, d, slot, play, envelope, ratio, len) else {
                break;
            };
            let (a, b) = if ratio == 1.0 {
                (left[s as usize], right[s as usize])
            } else {
                (cubic(left, s), cubic(right, s))
            };
            l[o - from] += a * g;
            r[o - from] += b * g;
        }
    }
    (l, r)
}

/// How long a Beats piece plays: its slot (to where the next one starts) or its own length at
/// its speed (`ratio`: transposed), whichever is shorter.
pub fn slice_play(slot: f32, source_len: f32, ratio: f32) -> f32 {
    slot.min(source_len / ratio)
}

/// A Beats piece `d` frames after it starts (at source frame `s0`): the source frame it plays
/// and its gain (the envelope over its `slot`, a 3 ms fade where it stops after `play` frames,
/// a third of a millisecond's fade in unless it is the recording's start), or `None` past the
/// recording's end (`len`).
pub fn slice_at(
    s0: f64,
    d: f32,
    slot: f32,
    play: f32,
    envelope: f32,
    ratio: f32,
    len: usize,
) -> Option<(f64, f32)> {
    const OUT: f32 = 144.0;
    const IN: f32 = 16.0;
    let s = if ratio == 1.0 {
        s0 + d as f64
    } else {
        s0 + d as f64 * ratio as f64
    };
    if s >= len as f64 {
        return None;
    }
    let fade = OUT.min(play * 0.5).max(1.0);
    let mut g = 1.0 - (1.0 - envelope) * d / slot;
    if play - d < fade {
        g *= (play - d) / fade;
    }
    if s0 > 0.0 && d < IN {
        g *= (d + 1.0) / IN;
    }
    Some((s, g))
}

/// Where the hits are in a recording, in frames: peaks of spectral flux (how much louder each
/// band got since the last look), over a threshold that follows the music, at least 50 ms
/// apart, each moved to where its sound starts.
pub fn transients(left: &[f32], right: &[f32]) -> Vec<u32> {
    const TN: usize = 1024;
    const TH: usize = 256;
    let len = left.len().min(right.len());
    if len < TN {
        return Vec::new();
    }
    let mono: Vec<f32> = (0..len).map(|i| 0.5 * (left[i] + right[i])).collect();
    let win = hann(TN);
    let fft = crate::convolution::Fft::new(TN);
    let bins = TN / 2;
    let (mut re, mut im) = (vec![0.0f32; TN], vec![0.0f32; TN]);
    let mut last = vec![0.0f32; bins];
    let frames = (len - TH) / TH + 1;
    let mut flux = vec![0.0f32; frames];
    let mut level = vec![0.0f32; frames];
    for (f, slot) in flux.iter_mut().enumerate() {
        // Frame f looks at the TN frames ending TH after f·TH: its rises are new sound there.
        let end = (f * TH + TH) as isize;
        let mut e = 0.0f32;
        for j in 0..TN {
            let i = end - TN as isize + j as isize;
            let x = if i >= 0 && (i as usize) < len {
                mono[i as usize]
            } else {
                0.0
            };
            re[j] = x * win[j];
            im[j] = 0.0;
            e += x * x;
        }
        level[f] = e / TN as f32;
        fft.forward(&mut re, &mut im);
        let mut sf = 0.0f32;
        for k in 1..bins {
            let m = (1.0 + 1000.0 * (re[k] * re[k] + im[k] * im[k]).sqrt()).ln();
            sf += (m - last[k]).max(0.0);
            last[k] = m;
        }
        *slot = sf;
    }
    let top = flux.iter().fold(0.0f32, |m, &x| m.max(x));
    if top <= 0.0 {
        return Vec::new();
    }
    let mean = flux.iter().sum::<f32>() / frames as f32;
    let loud = level.iter().fold(0.0f32, |m, &x| m.max(x));
    const W: usize = 10; // ±53 ms around
    const GAP: usize = 9; // 48 ms
    let mut out: Vec<u32> = Vec::new();
    let mut last_at: Option<usize> = None;
    for f in 1..frames {
        let lo = f.saturating_sub(W);
        let hi = (f + W).min(frames - 1);
        let local = flux[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
        let peak = (f.saturating_sub(3)..=(f + 3).min(frames - 1)).all(|j| flux[j] <= flux[f]);
        let threshold = 1.5 * local + 0.5 * mean + 0.04 * top;
        // Enough sound to hear (-60 dB of the loudest), not just a quiet bump.
        let heard = level[f].max(level[(f + 1).min(frames - 1)]) > loud * 1e-6;
        if !peak || flux[f] < threshold || !heard || last_at.is_some_and(|l| f - l < GAP) {
            continue;
        }
        last_at = Some(f);
        // Where the sound starts: the 32-frame step that rose most, then the first frame in it
        // that is louder than the step before by a quarter of the rise.
        const B: usize = 32;
        let a = (f * TH + TH).saturating_sub(TN).max(B);
        let b = (f * TH + TH + TH).min(len);
        let env = |s: usize| {
            mono[s..(s + B).min(len)]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()))
        };
        let mut best = (a, f32::NEG_INFINITY);
        let mut s = a;
        while s < b {
            let rise = env(s) - env(s - B);
            if rise > best.1 {
                best = (s, rise);
            }
            s += B;
        }
        let (s, rise) = best;
        let before = env(s - B);
        let mut t = s;
        while t + 1 < (s + B).min(len) && mono[t].abs() <= before + 0.25 * rise {
            t += 1;
        }
        let t = t.saturating_sub(1) as u32;
        if out.last().is_none_or(|&l| t > l) {
            out.push(t);
        }
    }
    out
}

// ---- Warping in real time ----
//
// Every mode runs in the engine as the clip plays, from the recording itself: the clip is
// placed by beats, and each window's (or frame's, or piece's) place in the recording is worked
// out from the tempo playing now, so a tempo change (or a scene's, or a ramp) is heard at once,
// with nothing rendered again. Tones is the offline WSOLA ([`render`]) taken a window at a
// time; Complex and Complex Pro the offline phase vocoder ([`crate::pvoc::LiveVoc`]) a frame at
// a time; Beats the offline slicer worked out a run of frames at a time; Re-Pitch reads the
// recording straight. Everything they keep is made with the clip, on the control side.

/// What a clip warped as it plays keeps from block to block.
#[derive(Debug)]
enum Run {
    /// A render: nothing.
    None,
    Repitch,
    Tones(Box<Live>),
    Complex(Box<crate::pvoc::LiveVoc>),
    Beats,
    Texture,
}

/// How a warped clip is played: from the page's render, or warped here as it plays.
#[derive(Debug)]
pub struct ClipWarp {
    mode: Mode,
    /// The song's beat that the recording's first frame falls on.
    beat0: f64,
    /// Beats from `beat0` to frames of the recording (the clip's warp markers).
    map: WarpMap,
    /// Where the clip plays on the song, in beats.
    from_beat: f64,
    to_beat: f64,
    run: Run,
    /// The hits, sorted source frames (Complex starts its phases afresh there); for Beats the
    /// cuts, from 0.
    marks: Vec<f64>,
    sound: Sound,
    /// Re-Pitch: where the source was at the frame the last block ended on.
    last: Option<(u64, f64)>,
    /// A render taking the place of the clip's last one: they crossfade on the next bar line.
    swap: bool,
}

impl ClipWarp {
    /// A clip the page rendered (an export's): its audio is right for the tempo it was made
    /// at. When the tempo changes it moves with its beat (the part under the playhead carries
    /// on where it was, so it doesn't jump) until the page's new render takes its place.
    pub fn rendered() -> Self {
        Self {
            mode: Mode::Beats,
            beat0: 0.0,
            map: WarpMap::new(&[]),
            from_beat: 0.0,
            to_beat: 0.0,
            run: Run::None,
            marks: Vec::new(),
            sound: Sound::default(),
            last: None,
            swap: false,
        }
    }

    /// A render that takes over from the clip's last one (the same clip number) on the next
    /// bar line, the two crossfading there ([`crate::dsp::swap_gain`]), rather than at once.
    pub fn swapping(mut self) -> Self {
        self.swap = true;
        self
    }

    /// Whether it swaps in on a bar line.
    pub fn swaps(&self) -> bool {
        self.swap
    }

    /// A clip warped as it plays from its recording (the clip's sample), in `mode`. `points`:
    /// (beats from `beat0`, frame of the recording), both increasing, as the warp markers put
    /// them. It plays from beat `from_beat` to `to_beat` of the song. Beats cuts at the hits
    /// ([`ClipWarp::with_marks`]). Allocates: make it on the control side.
    pub fn live(
        mode: Mode,
        beat0: f64,
        points: &[(f64, f64)],
        from_beat: f64,
        to_beat: f64,
    ) -> Self {
        let run = match mode {
            Mode::Repitch => Run::Repitch,
            Mode::Tones => Run::Tones(Box::new(Live::new())),
            Mode::Complex | Mode::ComplexPro => Run::Complex(Box::default()),
            Mode::Beats => Run::Beats,
            Mode::Texture => Run::Texture,
        };
        let mut w = Self {
            mode,
            beat0,
            map: WarpMap::new(points),
            from_beat,
            to_beat: to_beat.max(from_beat),
            run,
            marks: Vec::new(),
            sound: Sound::default(),
            last: None,
            swap: false,
        };
        w.set_marks(&[]);
        w
    }

    /// With the hits at these source frames: Beats cuts there, Complex starts its phases
    /// afresh there. Allocates.
    pub fn with_marks(mut self, marks: &[f64]) -> Self {
        self.set_marks(marks);
        self
    }

    fn set_marks(&mut self, marks: &[f64]) {
        let mut m: Vec<f64> = marks
            .iter()
            .copied()
            .filter(|t| t.is_finite() && *t >= 0.0)
            .map(|t| {
                if self.mode == Mode::Beats {
                    t.round()
                } else {
                    t
                }
            })
            .collect();
        if self.mode == Mode::Beats {
            m.push(0.0);
        }
        m.sort_by(f64::total_cmp);
        m.dedup();
        self.marks = m;
    }

    /// With Beats' envelope, a transposition (Beats, Complex, Complex Pro) and the formants
    /// Complex Pro keeps ([`Sound`]).
    pub fn with_sound(mut self, sound: Sound) -> Self {
        self.sound = sound;
        self
    }

    /// Whether it is warped here as it plays (else it is a render).
    pub fn is_live(&self) -> bool {
        self.to_beat > self.from_beat
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The playhead moved by `delta` frames keeping its beat (a tempo change): what it is
    /// playing carries on without a break.
    pub(crate) fn shift(&mut self, delta: i64) {
        match &mut self.run {
            Run::Tones(live) => live.shift(delta),
            Run::Complex(voc) => voc.shift(delta),
            _ => {}
        }
        if let Some((at, s)) = self.last {
            self.last = Some(((at as i64 + delta).max(0) as u64, s));
        }
    }

    /// Where it plays under `tl`: its first timeline frame and its length in frames.
    pub(crate) fn place(&self, tl: &Timeline) -> (u64, u64) {
        let a = tl.frame_at(self.from_beat).round().max(0.0) as u64;
        let b = tl.frame_at(self.to_beat).round().max(0.0) as u64;
        (a, b.saturating_sub(a))
    }

    /// The recording's frame (fractional) heard at timeline frame `frame` under `tl`.
    pub(crate) fn src_at(&self, tl: &Timeline, frame: f64) -> f64 {
        self.map.src_at(tl.beat_at(frame) - self.beat0)
    }

    /// Adds what it plays in the block starting at timeline frame `from` (its gain, fades and
    /// shape as `clip` has them; `clip.sample` is the recording). Returns whether it sounded.
    pub(crate) fn mix(
        &mut self,
        clip: &crate::Clip,
        tl: &Timeline,
        from: u64,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        let (start, len) = self.place(tl);
        let n = left.len() as u64;
        let a = from.max(start);
        let b = (from + n).min(start + len);
        if a >= b {
            self.last = None;
            return false;
        }
        let src = &*clip.sample;
        let grid0 = tl.frame_at(self.beat0).round() as i64;
        let mut buf = [[0.0f32; CHUNK]; 2];
        let mut t = a;
        while t < b {
            let k = ((b - t) as usize).min(CHUNK);
            let [bl, br] = &mut buf;
            let (bl, br) = (&mut bl[..k], &mut br[..k]);
            let map = &self.map;
            let beat0 = self.beat0;
            match &mut self.run {
                Run::Tones(live) => {
                    live.fill(t as i64, grid0, &src.left, &src.right, bl, br, |f| {
                        map.src_at(tl.beat_at(f) - beat0)
                    });
                }
                Run::Complex(voc) => {
                    let formants = self.sound.formants_in(self.mode);
                    voc.fill(
                        t as i64,
                        grid0 + stagger(clip.id),
                        &src.left,
                        &src.right,
                        bl,
                        br,
                        |f| map.src_at(tl.beat_at(f) - beat0),
                        |s| tl.frame_at(beat0 + map.out_at(s)),
                        &self.marks,
                        self.sound.ratio,
                        formants,
                    );
                }
                Run::Beats => {
                    beats_run(map, beat0, &self.marks, self.sound, tl, t, src, bl, br);
                }
                Run::Texture => {
                    texture_fill(
                        &src.left,
                        &src.right,
                        t as i64,
                        grid0 + stagger(clip.id),
                        bl,
                        br,
                        |f| map.src_at(tl.beat_at(f) - beat0),
                        self.sound,
                    );
                }
                Run::Repitch | Run::None => {
                    // Re-Pitch: the source position, straight across each run of frames.
                    let s0 = match self.last {
                        Some((at, s)) if at == t => s,
                        _ => self.src_at(tl, t as f64),
                    };
                    let s1 = self.src_at(tl, (t + k as u64) as f64);
                    repitch_run(&src.left, &src.right, s0, s1, bl, br);
                    self.last = Some((t + k as u64, s1));
                }
            }
            crate::dsp::mix_source(clip, start, len, t, t + k as u64, from, bl, br, left, right);
            t += k as u64;
        }
        true
    }
}

// ---- Texture ----
//
// Granular time-stretching (C. Roads, *Microsound*, MIT Press 2001, ch. 3 and 5; B. Truax,
// "Real-time granular synthesis with a digital signal processor", Computer Music Journal 12(2),
// 1988): no code copied. Stateless, so a render and the engine's playback make the same grains.

/// Texture's grain, frames, for a grain size of 0..1 ([`Sound::envelope`]): 10 ms to 250 ms on
/// a log scale (0.4: about 36 ms).
pub fn texture_grain(size: f32) -> usize {
    let s = if size.is_finite() {
        size.clamp(0.0, 1.0)
    } else {
        0.4
    };
    let ms = 10.0 * 25f64.powf(s as f64);
    // Even, so a grain's halves are whole frames.
    ((ms * 0.001 * crate::SAMPLE_RATE as f64) as usize / 2 * 2).max(32)
}

/// Grain `k`'s scatter, -1..1: fixed for the grain (a hash of its number), so a render and
/// the engine's playback make the same grains.
pub fn texture_jitter(k: i64) -> f32 {
    let mut x = (k as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491_4f6c_dd1d;
    x ^= x >> 31;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 29;
    ((x >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
}

/// Texture: fills output frames `t0..t0 + out.len()` with grains on a grid from `grid0`, each
/// `texture_grain` long (Hann windows half a grain apart, which sum to one). A grain reads the
/// source from where `src_at` puts its middle, transposed by `sound.ratio`, scattered by up to
/// its flux (`sound.formants`, 0..1) of a grain either way. Allocates nothing.
#[allow(clippy::too_many_arguments)]
pub fn texture_fill(
    left: &[f32],
    right: &[f32],
    t0: i64,
    grid0: i64,
    ol: &mut [f32],
    or: &mut [f32],
    src_at: impl Fn(f64) -> f64,
    sound: Sound,
) {
    let g = texture_grain(sound.envelope) as i64;
    let hop = g / 2;
    let ratio = if sound.ratio.is_finite() && sound.ratio > 0.0 {
        sound.ratio as f64
    } else {
        1.0
    };
    let flux = if sound.formants.is_finite() {
        sound.formants.clamp(0.0, 1.0)
    } else {
        0.0
    };
    // A grain's first source frame.
    let start = |k: i64| -> f64 {
        let o = grid0 + k * hop;
        src_at((o + hop) as f64) - hop as f64 * ratio + (flux * texture_jitter(k)) as f64 * g as f64
    };
    let len = left.len().min(right.len());
    let at = |x: &[f32], i: f64| -> f32 {
        if i < 0.0 || i >= (len - 1).max(1) as f64 {
            return 0.0;
        }
        let j = i as usize;
        let f = (i - j as f64) as f32;
        x[j] + (x[j + 1] - x[j]) * f
    };
    let n = ol.len().min(or.len());
    let tau = std::f64::consts::TAU / g as f64;
    let mut cached: [(i64, f64); 2] = [(i64::MIN, 0.0); 2];
    for i in 0..n {
        let t = t0 + i as i64;
        let k = (t - grid0).div_euclid(hop);
        let (mut l, mut r) = (0.0f32, 0.0f32);
        for (c, kk) in [k, k - 1].into_iter().enumerate() {
            if cached[c].0 != kk {
                cached[c] = (kk, start(kk));
            }
            let j = (t - (grid0 + kk * hop)) as f64;
            let w = (0.5 - 0.5 * (tau * j).cos()) as f32;
            let p = cached[c].1 + j * ratio;
            l += w * at(left, p);
            r += w * at(right, p);
        }
        ol[i] = l;
        or[i] = r;
    }
}

/// How far a Complex clip's hop grid is moved along from its recording's start, by its clip
/// number: so clips that start together (stems) make their frames in different blocks, and no
/// block pays for all of them.
pub fn stagger(id: u32) -> i64 {
    ((id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 54) as i64 % crate::pvoc::PH as i64
}

/// Beats over a run of frames from timeline frame `t`: each frame plays the piece whose cut
/// the map has passed (`cuts`, sorted, from 0), from where its start falls on the timeline, at
/// its own speed, as [`render`]'s slicer does.
#[allow(clippy::too_many_arguments)]
fn beats_run(
    map: &WarpMap,
    beat0: f64,
    cuts: &[f64],
    sound: Sound,
    tl: &Timeline,
    t: u64,
    src: &crate::Sample,
    ol: &mut [f32],
    or: &mut [f32],
) {
    let k = ol.len().min(or.len());
    ol.fill(0.0);
    or.fill(0.0);
    let len = src.left.len().min(src.right.len());
    if cuts.is_empty() || len == 0 {
        return;
    }
    let envelope = sound.envelope.clamp(0.0, 1.0);
    let ratio = if sound.ratio.is_finite() && sound.ratio > 0.0 {
        sound.ratio
    } else {
        1.0
    };
    let frame_of = |s: f64| tl.frame_at(beat0 + map.out_at(s)).round();
    let mut o = 0usize;
    while o < k {
        let f = t + o as u64;
        let now = map.src_at(tl.beat_at(f as f64) - beat0);
        let i = cuts.partition_point(|&c| c <= now).saturating_sub(1);
        let s0 = cuts[i];
        if s0 >= len as f64 {
            return;
        }
        let s1 = cuts
            .get(i + 1)
            .copied()
            .unwrap_or(len as f64)
            .min(len as f64);
        let (o0, o1) = (frame_of(s0), frame_of(s1));
        // This piece's frames in the run (at least one, so the run always moves on).
        let end = ((o1.max(0.0) as u64).max(f + 1) - t).min(k as u64) as usize;
        let slot = (o1 - o0) as f32;
        if slot > 0.0 {
            let play = slice_play(slot, (s1 - s0) as f32, ratio);
            for j in o..end {
                let d = ((t + j as u64) as f64 - o0) as f32;
                if d < 0.0 || d >= play.floor() {
                    continue;
                }
                let Some((s, g)) = slice_at(s0, d, slot, play, envelope, ratio, len) else {
                    break;
                };
                let (a, b) = if ratio == 1.0 {
                    (src.left[s as usize], src.right[s as usize])
                } else {
                    (cubic(&src.left, s), cubic(&src.right, s))
                };
                ol[j] = a * g;
                or[j] = b * g;
            }
        }
        o = end;
    }
}

/// Frames a warped clip makes at a time (on the stack).
const CHUNK: usize = 256;

/// Re-Pitch over a run: the source read (cubic) from `s0` at the first frame towards `s1` at
/// the frame after the last, in a straight line.
pub fn repitch_run(left: &[f32], right: &[f32], s0: f64, s1: f64, ol: &mut [f32], or: &mut [f32]) {
    let k = ol.len().min(or.len());
    let step = (s1 - s0) / k.max(1) as f64;
    for i in 0..k {
        let s = s0 + step * i as f64;
        ol[i] = cubic(left, s);
        or[i] = cubic(right, s);
    }
}

/// Where a window lines up best: the place within [`SEEK`] of `nominal` whose start sounds
/// most like what would have followed the last window (from `target`), judged on left plus
/// right. The same arithmetic as the offline WSOLA's.
pub fn line_up(left: &[f32], right: &[f32], target: isize, nominal: isize) -> isize {
    let len = left.len().min(right.len());
    let mono = |i: isize| -> f32 {
        if i < 0 || i as usize >= len {
            0.0
        } else {
            left[i as usize] + right[i as usize]
        }
    };
    let mut best = nominal;
    let mut best_score = f32::NEG_INFINITY;
    let mut cand = (nominal - SEEK as isize).max(0);
    while cand <= nominal + SEEK as isize {
        let (mut xy, mut yy) = (0.0f32, 1e-9f32);
        let mut j = 0;
        while j < HS {
            let a = mono(target + j as isize);
            let b = mono(cand + j as isize);
            xy += a * b;
            yy += b * b;
            j += STEP * 2;
        }
        let score = xy / yy.sqrt();
        if score > best_score {
            best_score = score;
            best = cand;
        }
        cand += STEP as isize;
    }
    best
}

/// The first frame of the window-sized stretch (a segment) that holds `frame`, on a grid of
/// [`HS`] counted from `grid0` (where the clip's recording starts, so the windows fall where
/// the offline render's do).
pub fn segment_start(frame: i64, grid0: i64) -> i64 {
    frame - (frame - grid0).rem_euclid(HS as i64)
}

/// How many places a window's line-up tries ([`line_up`]).
const CANDIDATES: usize = 2 * SEEK / STEP + 1;

/// A window's line-up done a few places at a time ([`line_up`]'s arithmetic, in its order, so
/// it finds the same place), spread over the segment before the window is needed, so no block
/// pays for a whole one.
#[derive(Debug, Clone, Copy)]
struct Search {
    target: isize,
    nominal: isize,
    cand: isize,
    best: isize,
    best_score: f32,
    /// Its nominal place must be worked out again (just begun, or the tempo changed).
    fresh: bool,
    /// Whether `tgt` and `near` hold this search's frames yet (taken on its first run).
    taken: bool,
    /// The frames a score reads, left plus right (0 outside the recording): the target's every
    /// 2 [`STEP`]th, and every [`STEP`]th from the first candidate on (candidate `q`'s `j`th
    /// frame is `near[q + 2 j]`), so the scores read them without bounds checks.
    tgt: [f32; POINTS],
    near: [f32; NEAR],
}

/// The frames a line-up score adds up, and how many [`Search::near`] holds.
const POINTS: usize = HS / (2 * STEP);
const NEAR: usize = CANDIDATES + 2 * POINTS;

impl Search {
    fn idle() -> Self {
        Self {
            target: 0,
            nominal: 0,
            cand: 0,
            best: 0,
            best_score: f32::NEG_INFINITY,
            fresh: true,
            taken: false,
            tgt: [0.0; POINTS],
            near: [0.0; NEAR],
        }
    }

    fn begin(&mut self, target: isize, nominal: isize) {
        self.target = target;
        self.nominal = nominal;
        self.cand = (nominal - SEEK as isize).max(0);
        self.best = nominal;
        self.best_score = f32::NEG_INFINITY;
        self.fresh = false;
        self.taken = false;
    }

    fn done(&self) -> bool {
        self.cand > self.nominal + SEEK as isize
    }

    /// Tries up to `count` more places.
    fn run(&mut self, left: &[f32], right: &[f32], count: usize) {
        let len = left.len().min(right.len());
        let mono = |i: isize| -> f32 {
            if i < 0 || i as usize >= len {
                0.0
            } else {
                left[i as usize] + right[i as usize]
            }
        };
        if self.done() {
            return;
        }
        if !self.taken {
            // From here on `cand` only moves by STEP, so every frame a score will read is one
            // of these (the same sums as `line_up`'s, read from here instead of the clip).
            for (j, t) in self.tgt.iter_mut().enumerate() {
                *t = mono(self.target + (j * 2 * STEP) as isize);
            }
            for (q, v) in self.near.iter_mut().enumerate() {
                *v = mono(self.cand + (q * STEP) as isize);
            }
            self.taken = true;
        }
        let first = (self.nominal - SEEK as isize).max(0);
        for _ in 0..count {
            if self.done() {
                return;
            }
            let q = ((self.cand - first) / STEP as isize) as usize;
            let near = &self.near[q..q + 2 * POINTS];
            let (mut xy, mut yy) = (0.0f32, 1e-9f32);
            for (a, b) in self.tgt.iter().zip(near.iter().step_by(2)) {
                xy += a * b;
                yy += b * b;
            }
            let score = xy / yy.sqrt();
            if score > self.best_score {
                self.best_score = score;
                self.best = self.cand;
            }
            self.cand += STEP as isize;
        }
    }
}

/// WSOLA a window at a time, for the audio thread: the stretch of output being heard (one
/// segment: the second half of a window over the first half of the next), the half of the
/// last window still to be added to the next, and the next window's line-up under way. Made
/// with its clip.
#[derive(Debug)]
pub(crate) struct Live {
    win: Vec<f32>,
    /// The last window's second half, weighted, and its weights.
    tail: [Vec<f32>; 2],
    tail_w: Vec<f32>,
    /// The segment being heard, finished.
    seg: [Vec<f32>; 2],
    /// Its first timeline frame, and whether there is one.
    seg_start: i64,
    have: bool,
    /// Where in the recording the last window was taken from.
    prev: isize,
    search: Search,
}

impl Live {
    fn new() -> Self {
        Self {
            win: hann(N),
            tail: [vec![0.0; HS], vec![0.0; HS]],
            tail_w: vec![0.0; HS],
            seg: [vec![0.0; HS], vec![0.0; HS]],
            seg_start: 0,
            have: false,
            prev: 0,
            search: Search::idle(),
        }
    }

    /// The playhead moved by `delta` frames with the music keeping its place (a tempo change):
    /// what is being heard carries on, and the next window's place is worked out again.
    fn shift(&mut self, delta: i64) {
        self.seg_start += delta;
        self.search.fresh = true;
    }

    /// Fills `ol`, `or` with the output from timeline frame `t` on. `src_at`: the recording's
    /// frame heard at a timeline frame. A frame outside the segment held, other than the next
    /// one's, starts the windows afresh there (a jump).
    #[allow(clippy::too_many_arguments)]
    fn fill(
        &mut self,
        t: i64,
        grid0: i64,
        left: &[f32],
        right: &[f32],
        ol: &mut [f32],
        or: &mut [f32],
        src_at: impl Fn(f64) -> f64,
    ) {
        let k = ol.len().min(or.len());
        let h = HS as i64;
        let mut i = 0;
        while i < k {
            let f = t + i as i64;
            if !self.have || f < self.seg_start || f >= self.seg_start + 2 * h {
                // A jump (or the start): the window before, then this segment's, both where
                // the map puts them (as the offline render's first two).
                let s = segment_start(f, grid0);
                self.window(s - h, None, left, right, &src_at);
                self.window(s, None, left, right, &src_at);
                self.seg_start = s;
                self.have = true;
                self.search.fresh = true;
            } else if f >= self.seg_start + h {
                let s = self.seg_start + h;
                // Lined up if the search had the frames to finish (it always has from a
                // segment's start); else where the map puts it, rather than make this block
                // pay for the rest (just after a jump, or a tempo change late in a segment).
                let pos = (!self.search.fresh && self.search.done()).then_some(self.search.best);
                self.window(s, pos, left, right, &src_at);
                self.seg_start = s;
                self.search.fresh = true;
            }
            // The next window's line-up, in step with the frames heard (and a place ahead).
            let next = self.seg_start + h;
            self.ready(next, &src_at);
            let o = (f - self.seg_start) as usize;
            let m = (HS - o).min(k - i);
            self.search
                .run(left, right, (m * CANDIDATES).div_ceil(HS) + 1);
            ol[i..i + m].copy_from_slice(&self.seg[0][o..o + m]);
            or[i..i + m].copy_from_slice(&self.seg[1][o..o + m]);
            i += m;
        }
    }

    /// Begins the line-up of the window starting at `p`, if it hasn't been.
    fn ready(&mut self, p: i64, src_at: &impl Fn(f64) -> f64) {
        if self.search.fresh {
            let nominal = (src_at(p as f64 + HS as f64) - HS as f64).round() as isize;
            self.search.begin(self.prev + HS as isize, nominal);
        }
    }

    /// Takes the window that starts at timeline frame `p` from the recording at `pos` (`None`:
    /// where the map puts it): its first half finishes the segment from `p` (over the last
    /// window's second half), its second half waits for the next.
    fn window(
        &mut self,
        p: i64,
        pos: Option<isize>,
        left: &[f32],
        right: &[f32],
        src_at: &impl Fn(f64) -> f64,
    ) {
        let pos =
            pos.unwrap_or_else(|| (src_at(p as f64 + HS as f64) - HS as f64).round() as isize);
        let len = left.len().min(right.len());
        let at = |x: &[f32], i: isize| -> f32 {
            if i < 0 || i as usize >= len {
                0.0
            } else {
                x[i as usize]
            }
        };
        let [tl, tr] = &mut self.tail;
        let [sl, sr] = &mut self.seg;
        for j in 0..HS {
            let w = self.win[j];
            let norm = self.tail_w[j] + w;
            let g = if norm > 1e-3 { 1.0 / norm } else { 0.0 };
            sl[j] = (tl[j] + at(left, pos + j as isize) * w) * g;
            sr[j] = (tr[j] + at(right, pos + j as isize) * w) * g;
            let w2 = self.win[HS + j];
            tl[j] = at(left, pos + (HS + j) as isize) * w2;
            tr[j] = at(right, pos + (HS + j) as isize) * w2;
            self.tail_w[j] = w2;
        }
        self.prev = pos;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pvoc::PN;
    use std::sync::Arc;

    fn sine(freq: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin() * 0.5)
            .collect()
    }

    /// A recording with some movement in it: two tones, one swelling, and a few clicks.
    fn music(frames: usize) -> (Vec<f32>, Vec<f32>) {
        let l: Vec<f32> = (0..frames)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                let swell = 0.5 + 0.5 * (std::f32::consts::TAU * 1.5 * t).sin();
                let click = if i % 12_000 < 40 { 0.4 } else { 0.0 };
                0.3 * (std::f32::consts::TAU * 220.0 * t).sin()
                    + 0.2 * swell * (std::f32::consts::TAU * 331.0 * t).sin()
                    + click
            })
            .collect();
        let r = l
            .iter()
            .enumerate()
            .map(|(i, x)| x * 0.8 + 0.01 * (i % 7) as f32)
            .collect();
        (l, r)
    }

    /// Plays a live warp from timeline frame `from` for `frames` in blocks of odd sizes.
    fn play_live(
        w: &mut ClipWarp,
        clip: &crate::Clip,
        tl: &Timeline,
        from: u64,
        frames: usize,
    ) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        let sizes = [128, 333, 64, 1, 512, 77];
        let mut at = 0;
        let mut k = 0;
        while at < frames {
            let n = sizes[k % sizes.len()].min(frames - at);
            w.mix(
                clip,
                tl,
                from + at as u64,
                &mut l[at..at + n],
                &mut r[at..at + n],
            );
            at += n;
            k += 1;
        }
        (l, r)
    }

    fn worst(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
    }

    #[test]
    fn a_search_spread_over_blocks_finds_what_line_up_finds() {
        let (l, r) = music(48_000);
        let len = l.len() as isize;
        for (target, nominal) in [
            (5_000isize, 6_100isize),
            (0, 100),
            (20_000, 19_000),
            (len - 900, len - 300),
            (len - 2_000, len + 200),
            (37_123, 36_000),
        ] {
            let mut s = Search::idle();
            s.begin(target, nominal);
            let mut k = 0;
            while !s.done() {
                s.run(&l, &r, [1, 7, 30, 3][k % 4]);
                k += 1;
            }
            assert_eq!(
                s.best,
                line_up(&l, &r, target, nominal),
                "{target} {nominal}"
            );
        }
    }

    #[test]
    fn a_segment_starts_on_the_hop_grid_from_the_recordings_start() {
        assert_eq!(segment_start(0, 0), 0);
        assert_eq!(segment_start(1023, 0), 0);
        assert_eq!(segment_start(1024, 0), 1024);
        assert_eq!(segment_start(1500, 100), 1124);
        assert_eq!(segment_start(50, 100), 100 - 1024);
    }

    #[test]
    fn lining_up_finds_where_the_audio_goes_on() {
        // A sine: what follows a window from `target` is best matched a whole period on.
        let x = sine(250.0, 20_000);
        let at = line_up(&x, &x, 6000 + HS as isize, 7000);
        let period = 48_000.0 / 250.0;
        let d = (at - (6000 + HS as isize)) as f32 / period;
        assert!((d - d.round()).abs() < 0.05, "{at}: {d} periods");
    }

    #[test]
    fn texture_grains_rebuild_the_sound_and_keep_its_pitch() {
        assert_eq!(texture_grain(0.0), 480);
        assert_eq!(texture_grain(1.0), 12_000);
        assert!(texture_grain(f32::NAN) > 1000);
        let j: Vec<f32> = (0..1000).map(texture_jitter).collect();
        assert!(j.iter().all(|v| (-1.0..=1.0).contains(v)));
        assert!(j.iter().sum::<f32>().abs() < 60.0);
        // One to one, no flux: the grains sum back to the recording (Hann at half a grain).
        let x = sine(330.0, 48_000);
        let one = WarpMap::new(&[(0.0, 0.0), (48_000.0, 48_000.0)]);
        let sound = Sound {
            envelope: 0.4,
            formants: 0.0,
            ..Sound::default()
        };
        let (l, _) = render_sound(&x, &x, &one, Mode::Texture, 0, 48_000, &[], sound);
        let e = worst(&l[4000..40_000], &x[4000..40_000]);
        assert!(e < 1e-3, "{e}");
        // Stretched to twice as long, with flux: the pitch stays (zero crossings of the sine).
        let slow = WarpMap::new(&[(0.0, 0.0), (96_000.0, 48_000.0)]);
        let sound = Sound {
            formants: 0.5,
            ..sound
        };
        let (l, _) = render_sound(&x, &x, &slow, Mode::Texture, 0, 96_000, &[], sound);
        assert!(l.iter().all(|v| v.is_finite()));
        let spectrum = |f: f32| {
            let w = std::f32::consts::TAU * f / 48_000.0;
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for v in &l[10_000..80_000] {
                let s0 = v + 2.0 * w.cos() * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2
        };
        assert!(spectrum(330.0) > 20.0 * spectrum(165.0));
        // The engine's live grains are the render's (same grid, same scatter).
        let pts_beats = [(0.0, 0.0), (4.0, 48_000.0)];
        let tl = Timeline::new(crate::dsp::Grid::new(60.0, 4, 0), None);
        let map = WarpMap::new(&[(0.0, 0.0), (192_000.0, 48_000.0)]);
        let (ol, _) = render_sound(&x, &x, &map, Mode::Texture, 0, 192_000, &[], sound);
        let sample = Arc::new(crate::Sample::new(x.clone(), x.clone()));
        let clip = crate::Clip::whole(1, 0, sample);
        let mut w = ClipWarp::live(Mode::Texture, 0.0, &pts_beats, 0.0, 4.0).with_sound(sound);
        let (ll, _) = play_live(&mut w, &clip, &tl, 0, 192_000);
        let rms = |v: &[f32]| (v.iter().map(|y| y * y).sum::<f32>() / v.len() as f32).sqrt();
        let (a, b) = (rms(&ll[20_000..180_000]), rms(&ol[20_000..180_000]));
        assert!((a / b - 1.0).abs() < 0.1, "{a} {b}");
        assert_eq!(Mode::from_index(7), Mode::Texture);
    }

    #[test]
    fn live_tones_sound_like_the_offline_render() {
        // A recording at 100 bpm played in a song at 120: beats 0..10.
        let (sl, sr) = music(10 * 28_800 + 4_000);
        let pts_beats = [(0.0, 0.0), (10.0, 10.0 * 28_800.0)];
        let tl = Timeline::new(crate::dsp::Grid::new(120.0, 4, 0), None);
        let total = 10 * 24_000;
        let map = WarpMap::new(&[(0.0, 0.0), (total as f64, 10.0 * 28_800.0)]);
        let (ol, or) = render(&sl, &sr, &map, Mode::Tones, 0, total, &[], 1.0);
        let sample = Arc::new(crate::Sample::new(sl.clone(), sr.clone()));
        let clip = crate::Clip::whole(1, 0, sample);
        let mut w = ClipWarp::live(Mode::Tones, 0.0, &pts_beats, 0.0, 10.0);
        let (l, r) = play_live(&mut w, &clip, &tl, 0, total);
        assert!(ol.iter().any(|x| x.abs() > 0.3));
        let e = worst(&l, &ol).max(worst(&r, &or));
        assert!(e < 1e-4, "live against offline: {e}");
        // Started mid-way (a seek): its windows line up from there, so its waves needn't
        // meet the render's frame for frame, but it is as loud, window by window.
        let mut w = ClipWarp::live(Mode::Tones, 0.0, &pts_beats, 0.0, 10.0);
        let from = 100_000;
        let (l, _) = play_live(&mut w, &clip, &tl, from, 40_960);
        let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        for (i, part) in l.chunks(4096).enumerate() {
            let o = from as usize + i * 4096;
            let (a, b) = (rms(part), rms(&ol[o..o + part.len()]));
            assert!(
                (a / b - 1.0).abs() < 0.2,
                "after a seek, window {i}: {a} against {b}"
            );
        }
    }

    #[test]
    fn live_repitch_sounds_like_the_offline_render() {
        let (sl, sr) = music(10 * 28_800 + 4_000);
        let tl = Timeline::new(crate::dsp::Grid::new(120.0, 4, 0), None);
        let total = 10 * 24_000;
        let map = WarpMap::new(&[(0.0, 0.0), (total as f64, 10.0 * 28_800.0)]);
        let (ol, _) = render(&sl, &sr, &map, Mode::Repitch, 0, total, &[], 1.0);
        let sample = Arc::new(crate::Sample::new(sl, sr));
        let clip = crate::Clip::whole(1, 0, sample);
        let pts = [(0.0, 0.0), (10.0, 10.0 * 28_800.0)];
        let mut w = ClipWarp::live(Mode::Repitch, 0.0, &pts, 0.0, 10.0);
        let (l, _) = play_live(&mut w, &clip, &tl, 0, total);
        let e = worst(&l, &ol);
        assert!(e < 1e-3, "live against offline: {e}");
    }

    #[test]
    fn a_live_warp_follows_a_tempo_change_at_once_without_a_jump() {
        let (sl, sr) = music(16 * 28_800);
        let sample = Arc::new(crate::Sample::new(sl, sr));
        let clip = crate::Clip::whole(1, 0, sample);
        let pts = [(0.0, 0.0), (16.0, 16.0 * 28_800.0)];
        let mut w = ClipWarp::live(Mode::Tones, 0.0, &pts, 0.0, 16.0);
        let t120 = Timeline::new(crate::dsp::Grid::new(120.0, 4, 0), None);
        let t90 = Timeline::new(crate::dsp::Grid::new(90.0, 4, 0), None);
        // Four beats at 120, then (the playhead keeping its beat: frame 96000 → 128000) at 90.
        let (a, _) = play_live(&mut w, &clip, &t120, 0, 96_000);
        let (b, _) = play_live(&mut w, &clip, &t90, 128_000, 64_000);
        // The recording's place follows the beat at once: beat 4 is its frame 115200.
        assert!((w.src_at(&t90, 128_000.0) - 4.0 * 28_800.0).abs() < 1e-6);
        assert_eq!(w.place(&t90), (0, 16 * 32_000));
        // The join is no worse than the audio's own steps around it (no restart, no click).
        let own = a[90_000..96_000]
            .windows(2)
            .fold(0.0f32, |m, p| m.max((p[1] - p[0]).abs()));
        assert!((b[0] - a[95_999]).abs() <= own * 2.0 + 0.05);
        assert!(b.iter().any(|x| x.abs() > 0.3));
    }

    #[test]
    fn live_complex_sounds_like_the_offline_render_from_a_hit_on() {
        // 100 bpm in a song at 120; the clicks are hits, where both start their phases afresh
        // (the live one began a few frames later, so they meet from the first hit on).
        let (sl, sr) = music(10 * 28_800 + 4_000);
        let pts = [(0.0, 0.0), (10.0, 10.0 * 28_800.0)];
        let tl = Timeline::new(crate::dsp::Grid::new(120.0, 4, 0), None);
        let total = 10 * 24_000;
        let map = WarpMap::new(&[(0.0, 0.0), (total as f64, 10.0 * 28_800.0)]);
        let marks: Vec<f64> = (1..24).map(|k| (k * 12_000) as f64).collect();
        let sample = Arc::new(crate::Sample::new(sl.clone(), sr.clone()));
        // Clip 0: its hop grid is not moved along, so the frames fall where the render's do.
        assert_eq!(stagger(0), 0);
        let clip = crate::Clip::whole(0, 0, sample);
        for (mode, semis) in [(Mode::Complex, 0.0), (Mode::ComplexPro, 2.0)] {
            let sound = Sound::transposed(1.0, semis, 1.0);
            let (ol, or) = render_sound(&sl, &sr, &map, mode, 0, total, &marks, sound);
            let mut w = ClipWarp::live(mode, 0.0, &pts, 0.0, 10.0)
                .with_marks(&marks)
                .with_sound(sound);
            let (l, r) = play_live(&mut w, &clip, &tl, 0, total);
            assert!(ol.iter().any(|x| x.abs() > 0.3));
            let e = worst(&l[24_000..], &ol[24_000..]).max(worst(&r[24_000..], &or[24_000..]));
            assert!(e < 1e-3, "{mode:?}: live against offline: {e}");
        }
    }

    #[test]
    fn complex_at_half_speed_hears_no_attack_before_it_comes() {
        // A tone that starts at a hit, slowed to twice as long: nothing before the hit's place
        // (the frames before it stop short of it: no pre-echo), and the attack on its frame.
        let n = 96_000;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                if i < 48_000 {
                    0.0
                } else {
                    0.5 * (i as f32 * 0.05).sin()
                }
            })
            .collect();
        let total = 2 * n;
        let map = WarpMap::new(&[(0.0, 0.0), (total as f64, n as f64)]);
        for mode in [Mode::Complex, Mode::ComplexPro] {
            let (l, _) = render(&x, &x, &map, mode, 0, total, &[48_000.0], 1.0);
            let before = l[..96_000 - 8].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(before < 1e-3, "{mode:?}: before the attack {before}");
            let first = l.iter().position(|v| v.abs() > 0.01).unwrap();
            assert!(
                (first as i64 - 96_000).abs() < 24,
                "{mode:?}: attack at {first}"
            );
        }
    }

    #[test]
    fn complex_keeps_an_attack_whole_and_where_the_map_puts_it() {
        // Clicks every 12 000 frames over a soft tone, slowed to 1.3 times as long.
        let n = 120_000;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let k = i % 12_000;
                0.05 * (i as f32 * 0.03).sin()
                    + if k < 200 {
                        0.8 * (-(k as f32) / 40.0).exp() * if k % 2 == 0 { 1.0 } else { -1.0 }
                    } else {
                        0.0
                    }
            })
            .collect();
        let marks: Vec<f64> = (1..10).map(|k| (k * 12_000) as f64).collect();
        let total = (n as f64 * 1.3) as usize;
        let map = WarpMap::new(&[(0.0, 0.0), (total as f64, n as f64)]);
        let (l, _) = render(&x, &x, &map, Mode::Complex, 0, total, &marks, 1.0);
        for k in 2..9 {
            let at = map.out_at((k * 12_000) as f64).round() as usize;
            let peak = l[at..at + 50].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let before = l[at - 2_000..at - 10]
                .iter()
                .fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.7, "click {k}: peak {peak}");
            assert!(
                before < 0.1,
                "click {k}: nothing smeared before it ({before})"
            );
        }
    }

    #[test]
    fn live_beats_sound_like_the_offline_render() {
        let (sl, sr) = music(10 * 28_800 + 4_000);
        let pts = [(0.0, 0.0), (10.0, 10.0 * 28_800.0)];
        let tl = Timeline::new(crate::dsp::Grid::new(120.0, 4, 0), None);
        let total = 10 * 24_000;
        let map = WarpMap::new(&[(0.0, 0.0), (total as f64, 10.0 * 28_800.0)]);
        let marks: Vec<f64> = (1..24).map(|k| (k * 12_000) as f64).collect();
        let sample = Arc::new(crate::Sample::new(sl.clone(), sr.clone()));
        let clip = crate::Clip::whole(3, 0, sample);
        for (env, semis) in [(1.0, 0.0), (0.4, -3.0)] {
            let sound = Sound::transposed(env, semis, 0.0);
            let (ol, or) = render_sound(&sl, &sr, &map, Mode::Beats, 0, total, &marks, sound);
            let mut w = ClipWarp::live(Mode::Beats, 0.0, &pts, 0.0, 10.0)
                .with_marks(&marks)
                .with_sound(sound);
            let (l, r) = play_live(&mut w, &clip, &tl, 0, total);
            assert!(ol.iter().any(|x| x.abs() > 0.3));
            let e = worst(&l, &ol).max(worst(&r, &or));
            assert!(
                e < 1e-3,
                "envelope {env}, {semis} st: live against offline: {e}"
            );
        }
    }

    #[test]
    fn live_complex_and_beats_follow_a_tempo_change_at_once_without_a_jump() {
        let (sl, sr) = music(16 * 28_800);
        let sample = Arc::new(crate::Sample::new(sl, sr));
        let clip = crate::Clip::whole(7, 0, sample);
        let pts = [(0.0, 0.0), (16.0, 16.0 * 28_800.0)];
        let marks: Vec<f64> = (1..38).map(|k| (k * 12_000) as f64).collect();
        for mode in [Mode::Complex, Mode::Beats] {
            let mut w = ClipWarp::live(mode, 0.0, &pts, 0.0, 16.0).with_marks(&marks);
            let t120 = Timeline::new(crate::dsp::Grid::new(120.0, 4, 0), None);
            let t90 = Timeline::new(crate::dsp::Grid::new(90.0, 4, 0), None);
            let (a, _) = play_live(&mut w, &clip, &t120, 0, 96_000);
            w.shift(128_000 - 96_000);
            let (b, _) = play_live(&mut w, &clip, &t90, 128_000, 64_000);
            assert!((w.src_at(&t90, 128_000.0) - 4.0 * 28_800.0).abs() < 1e-6);
            let own = a[90_000..96_000]
                .windows(2)
                .fold(0.0f32, |m, p| m.max((p[1] - p[0]).abs()));
            assert!(
                (b[0] - a[95_999]).abs() <= own * 2.0 + 0.05,
                "{mode:?}: a jump at the change"
            );
            assert!(b.iter().any(|x| x.abs() > 0.3));
        }
        // Beats at 90: the click at source frame 4 · 28 800 + 12 000 · k lands on its new beat.
        let mut w = ClipWarp::live(Mode::Beats, 0.0, &pts, 0.0, 16.0).with_marks(&marks);
        let t90 = Timeline::new(crate::dsp::Grid::new(90.0, 4, 0), None);
        let (b, _) = play_live(&mut w, &clip, &t90, 0, 16 * 32_000);
        for k in [12, 20, 30] {
            let at = (k as f64 * 12_000.0 / 28_800.0 * 32_000.0).round() as usize;
            let before = b[at - 300..at - 20]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()));
            let after = b[at..at + 40].iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(
                after > before * 0.9 && after > 0.4,
                "click {k} at {at}: {before} then {after}"
            );
        }
    }

    #[test]
    fn complex_transposes_and_keeps_its_length() {
        let s = sine(440.0, 96_000);
        let map = WarpMap::steady(1.0);
        for semis in [7.0f32, 12.0, -12.0, -5.0] {
            let sound = Sound::transposed(1.0, semis, 1.0);
            for mode in [Mode::Complex, Mode::ComplexPro] {
                let (l, r) = render_sound(&s, &s, &map, mode, 0, 96_000, &[], sound);
                assert_eq!(l.len(), 96_000);
                let want = 440.0 * semitone(semis);
                let got = crossings(&l[8_000..88_000]);
                assert!(
                    (got / want - 1.0).abs() < 0.01,
                    "{mode:?} {semis}: {got} Hz, want {want}"
                );
                assert!(worst(&l, &r) < 1e-4);
            }
        }
    }

    fn semitone(st: f32) -> f32 {
        2f32.powf(st / 12.0)
    }

    /// A buzz at `f0` through a resonance at `formant` Hz (a vowel-like sound).
    fn vowel(f0: f32, formant: f32, frames: usize) -> Vec<f32> {
        let period = (48_000.0 / f0) as usize;
        let w = std::f32::consts::TAU * formant / 48_000.0;
        let r = 0.985f32;
        let (a1, a2) = (2.0 * r * w.cos(), -r * r);
        let (mut y1, mut y2) = (0.0f32, 0.0f32);
        (0..frames)
            .map(|i| {
                let x = if i % period == 0 { 1.0 } else { 0.0 };
                let y = x + a1 * y1 + a2 * y2;
                y2 = y1;
                y1 = y;
                y * 0.05
            })
            .collect()
    }

    /// Where the spectrum of `x` (its middle 4096 frames) is loudest between 500 and 3000 Hz,
    /// smoothed over ±200 Hz.
    fn formant_of(x: &[f32]) -> f32 {
        let n = 8192;
        let at = x.len() / 2 - n / 2;
        let fft = crate::convolution::Fft::new(n);
        let win = hann(n);
        let mut re: Vec<f32> = (0..n).map(|i| x[at + i] * win[i]).collect();
        let mut im = vec![0.0f32; n];
        fft.forward(&mut re, &mut im);
        let mag: Vec<f32> = (0..n / 2)
            .map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt())
            .collect();
        let hz = 48_000.0 / n as f32;
        let span = (200.0 / hz) as usize;
        let (lo, hi) = ((500.0 / hz) as usize, (3000.0 / hz) as usize);
        let best = (lo..hi)
            .max_by(|&a, &b| {
                let s = |k: usize| mag[k - span..k + span].iter().sum::<f32>();
                s(a).total_cmp(&s(b))
            })
            .unwrap();
        best as f32 * hz
    }

    #[test]
    fn complex_pro_keeps_the_formants_where_complex_moves_them() {
        let v = vowel(140.0, 1000.0, 96_000);
        let map = WarpMap::steady(1.0);
        let base = formant_of(&v);
        assert!((base - 1000.0).abs() < 150.0, "the vowel's formant: {base}");
        let sound = Sound::transposed(1.0, 7.0, 1.0);
        let (c, _) = render_sound(&v, &v, &map, Mode::Complex, 0, 96_000, &[], sound);
        let (p, _) = render_sound(&v, &v, &map, Mode::ComplexPro, 0, 96_000, &[], sound);
        let (fc, fp) = (formant_of(&c), formant_of(&p));
        assert!(
            (fc - 1000.0 * semitone(7.0)).abs() < 250.0,
            "Complex moves it: {fc}"
        );
        assert!((fp - 1000.0).abs() < 200.0, "Complex Pro keeps it: {fp}");
    }

    fn crossings(x: &[f32]) -> f32 {
        x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 * 48_000.0
            / x.len() as f32
    }

    #[test]
    fn stretching_keeps_the_pitch_and_sets_the_length() {
        let s = sine(440.0, 48_000);
        for factor in [0.5, 0.8, 1.25, 2.0] {
            let (l, r) = stretch(&s, &s, factor);
            assert_eq!(l.len(), (48_000.0 * factor) as usize);
            assert_eq!(r.len(), l.len());
            let mid = &l[N..l.len() - N];
            let f = crossings(mid);
            assert!((f - 440.0).abs() < 4.0, "factor {factor}: {f} Hz");
            // Level holds (no dips where windows meet).
            let peak = mid.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let low = mid
                .chunks(480)
                .map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs())))
                .fold(1.0f32, f32::min);
            assert!(peak < 0.56 && low > 0.4, "factor {factor}: {low}..{peak}");
        }
        let (l, _) = stretch(&s, &s, 1.0);
        assert_eq!(l, s);
    }

    fn clicks(bpm: f32, seconds: f32) -> Vec<f32> {
        let n = (seconds * 48_000.0) as usize;
        let beat = 60.0 / bpm * 48_000.0;
        let mut x = vec![0.0f32; n];
        let mut k = 0.0;
        while (k * beat) as usize + 2000 < n {
            let at = (k * beat) as usize;
            for i in 0..2000 {
                let env = (-(i as f32) / 300.0).exp();
                x[at + i] += env * (std::f32::consts::TAU * 1800.0 * i as f32 / 48_000.0).sin();
            }
            k += 1.0;
        }
        x
    }

    #[test]
    fn finds_the_tempo_of_a_click_track() {
        for bpm in [92.0, 120.0, 128.0, 145.0] {
            let x = clicks(bpm, 20.0);
            let found = detect_tempo(&x, &x, 48_000).unwrap();
            assert!((found - bpm).abs() < 1.0, "{bpm}: found {found}");
        }
    }

    #[test]
    fn no_tempo_in_a_steady_tone_or_a_short_file() {
        let s = sine(220.0, 48_000 * 8);
        assert_eq!(detect_tempo(&s, &s, 48_000), None);
        let c = clicks(120.0, 2.0);
        assert_eq!(detect_tempo(&c, &c, 48_000), None);
    }

    /// Clicks (a decaying 1.8 kHz tone, 40 ms) starting at these frames.
    fn clicks_at(at: &[usize], frames: usize) -> Vec<f32> {
        let mut x = vec![0.0f32; frames];
        for &a in at {
            for i in 0..1920.min(frames - a) {
                let env = (-(i as f32) / 300.0).exp();
                x[a + i] += env * (std::f32::consts::TAU * 1800.0 * i as f32 / 48_000.0).sin();
            }
        }
        x
    }

    #[test]
    fn transients_are_found_where_clicks_start() {
        let at = [4_800, 20_011, 31_500, 52_777, 60_000, 90_123];
        let x = clicks_at(&at, 100_000);
        let found = transients(&x, &x);
        assert_eq!(found.len(), at.len(), "{found:?}");
        for (f, a) in found.iter().zip(at) {
            assert!(
                (*f as i64 - a as i64).abs() <= 48,
                "{f} for {a} (within 1 ms)"
            );
        }
        // Quiet clicks under a steady tone are still hits; the tone alone has none in it.
        let tone = sine(220.0, 100_000);
        let mixed: Vec<f32> = tone.iter().zip(&x).map(|(t, c)| t + 0.5 * c).collect();
        let found = transients(&mixed, &mixed);
        let inside: Vec<_> = found.iter().filter(|&&f| f > 1000).collect();
        assert_eq!(inside.len(), at.len(), "{found:?}");
        let found = transients(&tone, &tone);
        assert!(
            found.iter().all(|&f| f < 1000),
            "only the tone's start: {found:?}"
        );
        assert!(transients(&[0.0; 50_000], &[0.0; 50_000]).is_empty());
        assert!(transients(&[0.5; 100], &[0.5; 100]).is_empty());
    }

    #[test]
    fn a_warp_map_goes_both_ways_and_on_past_its_ends() {
        // Source 0..48000 plays over 0..96000, then 48000..72000 over 96000..108000.
        let m = WarpMap::new(&[(0.0, 0.0), (96_000.0, 48_000.0), (108_000.0, 72_000.0)]);
        assert_eq!(m.src_at(48_000.0), 24_000.0);
        assert_eq!(m.src_at(102_000.0), 60_000.0);
        assert_eq!(m.src_at(120_000.0), 96_000.0, "the last slope goes on");
        assert_eq!(m.src_at(-2.0), -1.0, "and the first");
        for s in [-50.0, 0.0, 100.0, 47_999.0, 48_000.0, 70_000.0, 200_000.0] {
            assert!((m.src_at(m.out_at(s)) - s).abs() < 1e-6);
        }
        let one = WarpMap::new(&[(10.0, 0.0)]);
        assert_eq!(one.src_at(20.0), 10.0);
        // Points out of order are dropped.
        let bad = WarpMap::new(&[
            (0.0, 0.0),
            (10.0, 5.0),
            (5.0, 8.0),
            (20.0, 2.0),
            (30.0, 15.0),
        ]);
        assert_eq!(bad.pts, vec![(0.0, 0.0), (10.0, 5.0), (30.0, 15.0)]);
    }

    #[test]
    fn every_mode_keeps_the_length_and_tones_keep_the_pitch() {
        let s = sine(440.0, 48_000);
        for mode in [Mode::Tones, Mode::Complex, Mode::Repitch] {
            for factor in [0.75, 1.5] {
                let out_len = (48_000.0 * factor) as usize;
                let m = WarpMap::new(&[(0.0, 0.0), (out_len as f64, 48_000.0)]);
                let (l, r) = render(&s, &s, &m, mode, 0, out_len, &[], 1.0);
                assert_eq!(l.len(), out_len);
                assert_eq!(r.len(), out_len);
                let mid = &l[PN..out_len - PN];
                let f = crossings(mid);
                let want = if mode == Mode::Repitch {
                    440.0 / factor as f32
                } else {
                    440.0
                };
                assert!(
                    (f - want).abs() < want * 0.01,
                    "{mode:?} {factor}: {f} Hz, not {want}"
                );
                let peak = mid.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                let low = mid
                    .chunks(480)
                    .map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs())))
                    .fold(1.0f32, f32::min);
                assert!(
                    peak < 0.6 && low > 0.4,
                    "{mode:?} {factor}: level {low}..{peak}"
                );
            }
        }
    }

    #[test]
    fn complex_keeps_left_and_right_apart() {
        let l = sine(440.0, 48_000);
        let r: Vec<f32> = sine(660.0, 48_000).iter().map(|x| x * 0.5).collect();
        let m = WarpMap::new(&[(0.0, 0.0), (72_000.0, 48_000.0)]);
        let (ol, or) = render(&l, &r, &m, Mode::Complex, 0, 72_000, &[], 1.0);
        assert!((crossings(&ol[PN..72_000 - PN]) - 440.0).abs() < 4.0);
        assert!((crossings(&or[PN..72_000 - PN]) - 660.0).abs() < 6.0);
        let rp = or[PN..72_000 - PN]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((rp - 0.25).abs() < 0.05, "right keeps its level: {rp}");
    }

    /// The first transient in `x` near `want` (within `tol` frames), if there is one.
    fn hit_near(x: &[f32], want: f64, tol: f64) -> Option<f64> {
        transients(x, x)
            .into_iter()
            .map(|t| t as f64)
            .find(|t| (t - want).abs() <= tol)
    }

    #[test]
    fn a_moved_warp_marker_moves_its_hit_and_stretches_only_its_neighbours() {
        // Hits at source 0.25 s, 0.75 s, 1.25 s and 1.75 s; markers on the first three. The
        // middle one is dragged from 0.75 s to 1.0 s: between its neighbours the audio
        // stretches (first half) and squeezes (second half); outside them nothing moves.
        let at = [12_000usize, 36_000, 60_000, 84_000];
        let x = clicks_at(&at, 96_000);
        let m = WarpMap::new(&[
            (0.0, 0.0),
            (12_000.0, 12_000.0),
            (48_000.0, 36_000.0),
            (60_000.0, 60_000.0),
            (96_000.0, 96_000.0),
        ]);
        assert_eq!(
            m.src_at(30_000.0),
            24_000.0,
            "half way: a 1.5 times stretch"
        );
        assert_eq!(m.src_at(54_000.0), 48_000.0, "then a squeeze");
        assert_eq!(
            m.out_at(84_000.0),
            84_000.0,
            "past the next marker nothing moved"
        );
        let marks: Vec<f64> = at.iter().map(|&a| a as f64).collect();
        for mode in [Mode::Beats, Mode::Tones, Mode::Complex, Mode::Repitch] {
            let (l, _) = render(&x, &x, &m, mode, 0, 96_000, &marks, 1.0);
            for (src, want) in [
                (12_000.0, 12_000.0),
                (36_000.0, 48_000.0),
                (60_000.0, 60_000.0),
                (84_000.0, 84_000.0),
            ] {
                // WSOLA moves a hit by up to its seek; the vocoder's window smears it a little.
                let tol = match mode {
                    Mode::Tones => 1200.0,
                    Mode::Complex => 480.0,
                    _ => 240.0,
                };
                assert!(
                    hit_near(&l, want, tol).is_some(),
                    "{mode:?}: the hit at {src} should sound at {want}: {:?}",
                    transients(&l, &l)
                );
            }
            // Nothing sounds where the hit used to be.
            let (a, b) = (36_000 + 200, 36_000 + 2_000);
            let around = l[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let before = l[12_000 + 200..12_000 + 2_000]
                .iter()
                .fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(
                around < before * 0.5,
                "{mode:?}: {around} where the hit was"
            );
        }
    }

    #[test]
    fn a_part_renders_as_it_does_in_the_whole() {
        let at = [6_000usize, 30_000, 41_000];
        let x = clicks_at(&at, 60_000);
        let s = sine(300.0, 60_000);
        let x: Vec<f32> = x.iter().zip(&s).map(|(a, b)| a + b).collect();
        let m = WarpMap::new(&[(0.0, 0.0), (40_000.0, 30_000.0), (70_000.0, 60_000.0)]);
        let marks: Vec<f64> = at.iter().map(|&a| a as f64).collect();
        for mode in [Mode::Beats, Mode::Repitch] {
            let (whole, _) = render(&x, &x, &m, mode, 0, 70_000, &marks, 0.6);
            let (part, _) = render(&x, &x, &m, mode, 20_000, 50_000, &marks, 0.6);
            assert_eq!(&whole[20_000..50_000], &part[..], "{mode:?}");
        }
        for mode in [Mode::Tones, Mode::Complex] {
            let (whole, _) = render(&x, &x, &m, mode, 0, 70_000, &marks, 1.0);
            let (part, _) = render(&x, &x, &m, mode, 20_000, 50_000, &marks, 1.0);
            // Not sample for sample (each starts its windows afresh), but the same sound.
            let e = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
            let (ew, ep) = (e(&whole[25_000..45_000]), e(&part[5_000..25_000]));
            assert!((ew - ep).abs() < 0.1 * ew, "{mode:?}: {ew} {ep}");
        }
    }

    #[test]
    fn beats_cuts_a_slowed_piece_at_its_end_and_the_envelope_fades_it() {
        let at = [0usize, 24_000];
        let x = clicks_at(&at, 48_000);
        let held: Vec<f32> = vec![0.5; 48_000];
        let m = WarpMap::new(&[(0.0, 0.0), (96_000.0, 48_000.0)]); // half speed
        let (l, _) = render(&held, &held, &m, Mode::Beats, 0, 96_000, &[24_000.0], 1.0);
        assert!(
            (l[10_000] - 0.5).abs() < 1e-6,
            "the piece plays at its own speed"
        );
        assert_eq!(
            l[30_000], 0.0,
            "and stops at its end, before the next starts at 48000"
        );
        assert!((l[50_000] - 0.5).abs() < 0.01);
        let (f, _) = render(&held, &held, &m, Mode::Beats, 0, 96_000, &[24_000.0], 0.0);
        assert!(
            f[12_000] < 0.4 && f[12_000] > 0.3,
            "fading over its slot: {}",
            f[12_000]
        );
        let _ = x;
    }
}
