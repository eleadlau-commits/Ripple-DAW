//! The arithmetic of one block. Plain functions over slices, no state, no allocation.

use crate::Clip;

#[cfg(test)]
use ripple_dsp::mix::macro_curve_exponent;
pub use ripple_dsp::mix::{
    balance, bend_semitones, bend_value, curve_shape, envelope_curve_at, fade_gain, macro_curve,
    pan_gains, semitone_ratio, BEND_RANGE, VIBRATO_HZ,
};

/// An envelope's value at `frame`: straight lines between its points (sorted by frame), the
/// first point's value before it and the last one's after. `None` with no points. (The engine
/// reads envelopes through [`envelope_curve_at`]; this is the straight-line case, for tests.)
#[cfg(test)]
pub fn envelope_at(points: &[(u64, f32)], frame: u64) -> Option<f32> {
    envelope_curve_at(points, &[], frame)
}

/// Adds the part of `clip` that sounds in the block starting at timeline frame `from` into
/// `left` and `right`. Returns whether anything sounded.
pub(crate) fn mix_clip(clip: &Clip, from: u64, left: &mut [f32], right: &mut [f32]) -> bool {
    mix_clip_at(clip, clip.start, clip.len, from, left, right)
}

/// The same, with the clip placed at `start` and playing `len` frames (at most its own): a
/// session clip's loop places it again each time round.
#[inline(always)]
pub(crate) fn mix_clip_at(
    clip: &Clip,
    start: u64,
    len: u64,
    from: u64,
    left: &mut [f32],
    right: &mut [f32],
) -> bool {
    let len = len.min(clip.len);
    let end = start + len;
    let n = left.len() as u64;
    let a = from.max(start);
    let b = (from + n).min(end);
    if a >= b {
        return false;
    }
    let src = &clip.sample;
    let s = (clip.offset + a - start) as usize;
    mix_source(
        clip,
        start,
        len,
        a,
        b,
        from,
        &src.left[s..],
        &src.right[s..],
        left,
        right,
    );
    true
}

/// Adds frames `a..b` of a clip placed at `start` playing `len` frames, its gain, fades and
/// shape applied, into the block starting at timeline frame `from`. The audio is `sl`, `sr`,
/// starting with frame `a` (the clip's sample, or what a warp made of it just now).
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub(crate) fn mix_source(
    clip: &Clip,
    start: u64,
    len: u64,
    a: u64,
    b: u64,
    from: u64,
    sl: &[f32],
    sr: &[f32],
    left: &mut [f32],
    right: &mut [f32],
) {
    if let Some(shape) = clip.shape.as_deref() {
        mix_shaped(clip, shape, start, len, a, b, from, sl, sr, left, right);
        return;
    }
    let end = start + len;
    let fade_in = clip.fade_in as u64;
    let fade_out = clip.fade_out as u64;
    let gain_at = |into: u64| {
        let mut g = clip.gain;
        if into < fade_in {
            g *= into as f32 / fade_in as f32;
        }
        let left_over = len - into;
        if left_over < fade_out {
            g *= left_over as f32 / fade_out as f32;
        }
        g
    };
    // Only the fades pay for a gain per frame; the body between them is a plain scaled add,
    // which the compiler turns into SIMD.
    let body_a = (start + fade_in).clamp(a, b);
    let body_b = end.saturating_sub(fade_out).clamp(body_a, b);
    for t in (a..body_a).chain(body_b..b) {
        let g = gain_at(t - start);
        let s = (t - a) as usize;
        let o = (t - from) as usize;
        left[o] += sl[s] * g;
        right[o] += sr[s] * g;
    }
    if body_b > body_a {
        let g = clip.gain;
        let len = (body_b - body_a) as usize;
        let s = (body_a - a) as usize;
        let o = (body_a - from) as usize;
        scaled_add(&sl[s..s + len], g, &mut left[o..o + len]);
        scaled_add(&sr[s..s + len], g, &mut right[o..o + len]);
    }
}

/// The straight piece of an envelope that frame `frame` is on, as `v0 + dv * (f - f0) / span`
/// (`inv` = 1 / span; a flat piece has `dv` 0): what [`envelope_curve_at`] gives between two
/// straight points, before the first point and after the last. Also the frame it holds until
/// (the next point), or `u64::MAX`.
#[derive(Debug, Clone, Copy)]
struct Piece {
    f0: u64,
    v0: f32,
    dv: f32,
    inv: f64,
    until: u64,
}

impl Piece {
    fn of(points: &[(u64, f32)], frame: u64) -> Piece {
        let i = points.partition_point(|p| p.0 <= frame);
        let flat = |v: f32, until: u64| Piece {
            f0: frame,
            v0: v,
            dv: 0.0,
            inv: 0.0,
            until,
        };
        match (i.checked_sub(1).map(|j| points[j]), points.get(i)) {
            (Some(a), Some(b)) => Piece {
                f0: a.0,
                v0: a.1,
                dv: b.1 - a.1,
                inv: 1.0 / (b.0 - a.0) as f64,
                until: b.0,
            },
            (Some(a), None) => flat(a.1, u64::MAX),
            (None, Some(b)) => flat(b.1, b.0),
            (None, None) => flat(1.0, u64::MAX),
        }
    }

    fn at(&self, frame: u64) -> f32 {
        self.v0 + self.dv * ((frame - self.f0) as f64 * self.inv) as f32
    }
}

/// [`mix_clip_at`] for a clip with a [`crate::ClipShape`]: its gain and pan envelopes and
/// equal-power fades, a gain per frame (frames `a..b` of the timeline, the clip at `start`
/// playing `len`). It goes in runs that one straight piece of each envelope covers, inside or
/// outside the fades, so the frame loop has no searching and, between the fades, no branches.
#[allow(clippy::too_many_arguments)]
fn mix_shaped(
    clip: &Clip,
    shape: &crate::ClipShape,
    start: u64,
    len: u64,
    a: u64,
    b: u64,
    from: u64,
    src_l: &[f32],
    src_r: &[f32],
    left: &mut [f32],
    right: &mut [f32],
) {
    let (fade_in, fade_out) = (clip.fade_in as u64, clip.fade_out as u64);
    // The fade-out covers the frames with fewer than `fade_out` left.
    let out_from = if fade_out > 0 {
        (len + 1).saturating_sub(fade_out)
    } else {
        u64::MAX
    };
    let gains = shape.gain.as_ref().map(|e| e.points());
    let pans = shape.pan.as_ref().map(|e| e.points());
    let (to, mut into) = (b - start, a - start);
    while into < to {
        let g_piece = gains.map(|p| Piece::of(p, into));
        let p_piece = pans.map(|p| Piece::of(p, into));
        let mut end = to;
        for piece in g_piece.iter().chain(&p_piece) {
            end = end.min(piece.until);
        }
        let fading_in = into < fade_in;
        if fading_in {
            end = end.min(fade_in);
        }
        if into < out_from {
            end = end.min(out_from);
        }
        let fading_out = into >= out_from;
        let o = (start + into - from) as usize;
        let s = (start + into - a) as usize;
        let k = (end - into) as usize;
        let (sl, sr) = (&src_l[s..s + k], &src_r[s..s + k]);
        let (dl, dr) = (&mut left[o..o + k], &mut right[o..o + k]);
        // Each piece as a start and a step a frame across the run (exact to well under 1e-6:
        // the run is at most one piece long, the values about 1).
        let line = |w: &Option<Piece>, flat: f32| match w {
            Some(w) => (w.at(into), (w.dv as f64 * w.inv) as f32),
            None => (flat, 0.0),
        };
        let ((g0, gs), (p0, ps)) = (line(&g_piece, 1.0), line(&p_piece, 0.0));
        if fading_in || fading_out {
            for i in 0..k {
                let f = into + i as u64;
                let mut g = clip.gain;
                if fading_in {
                    g *= fade_gain(f as f32 / fade_in as f32, shape.power_in);
                }
                if fading_out {
                    g *= fade_gain((len - f) as f32 / fade_out as f32, shape.power_out);
                }
                g *= (g0 + gs * i as f32).max(0.0);
                let [bl, br] = balance(p0 + ps * i as f32);
                dl[i] += sl[i] * g * bl;
                dr[i] += sr[i] * g * br;
            }
        } else {
            for i in 0..k {
                let g = clip.gain * (g0 + gs * i as f32).max(0.0);
                let [bl, br] = balance(p0 + ps * i as f32);
                dl[i] += sl[i] * g * bl;
                dr[i] += sr[i] * g * br;
            }
        }
        into = end;
    }
}

/// Adds `src` times `g` into `dst` (the same length).
fn scaled_add(src: &[f32], g: f32, dst: &mut [f32]) {
    for (d, x) in dst.iter_mut().zip(src) {
        *d += x * g;
    }
}

/// Adds `src` into `dst`.
pub(crate) fn add(src: &[f32], dst: &mut [f32]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += s;
    }
}

/// Latency compensation for a recording that the engine saw start at timeline frame `start`:
/// the audio really belongs `offset` frames earlier. Returns the corrected start and how many
/// frames to drop from the front (when it would start before the timeline's zero).
pub(crate) fn compensate(start: u64, offset: u64) -> (u64, usize) {
    if start >= offset {
        (start - offset, 0)
    } else {
        (0, (offset - start) as usize)
    }
}

/// Lanes the gain loops below keep their peaks and sums in: eight independent maxima and sums
/// vectorise (one running maximum or sum is a chain of dependent operations).
const LANES: usize = 8;

/// The larger of `p` and `x` (`x` never NaN-poisons it): compiles to one vector max.
#[inline(always)]
fn lane_max(p: f32, x: f32) -> f32 {
    if x > p {
        x
    } else {
        p
    }
}

/// The ramp's gain at frame `i` of `n` (`from + step * (i + 1)`), the same in every loop here.
#[inline(always)]
fn ramp_at(from: f32, step: f32, i: usize) -> f32 {
    from + step * (i + 1) as f32
}

/// The first chunk's `(j + 1) as f32`, lane by lane; each chunk after adds `LANES` (exact below
/// 2^24 frames, so the same floats as `(i + 1) as f32`: blocks are far shorter).
const FIRST_FRAMES: [f32; LANES] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];

/// The core of [`apply_ramp_add`]: adds `src`, scaled by its ramp, into `dst`. Returns the
/// peak of what was added and, when `POWER`, the sum of its squares (both channels; one fused
/// pass, perf-rms).
#[inline(always)]
fn ramp_add_core<const POWER: bool>(
    src_l: &[f32],
    src_r: &[f32],
    from: [f32; 2],
    to: [f32; 2],
    dst_l: &mut [f32],
    dst_r: &mut [f32],
) -> (f32, f32) {
    let n = src_l.len();
    let (src_r, dst_l, dst_r) = (&src_r[..n], &mut dst_l[..n], &mut dst_r[..n]);
    let step = [(to[0] - from[0]) / n as f32, (to[1] - from[1]) / n as f32];
    let mut pk = [0.0f32; LANES];
    let mut sq = [0.0f32; LANES];
    let (cl, tl) = src_l.as_chunks::<LANES>();
    let (cr, tr) = src_r.as_chunks::<LANES>();
    let (dl, dtl) = dst_l.as_chunks_mut::<LANES>();
    let (dr, dtr) = dst_r.as_chunks_mut::<LANES>();
    let mut k = FIRST_FRAMES;
    for (((sl, sr), dl), dr) in cl.iter().zip(cr).zip(dl).zip(dr) {
        for j in 0..LANES {
            let l = sl[j] * (from[0] + step[0] * k[j]);
            let r = sr[j] * (from[1] + step[1] * k[j]);
            dl[j] += l;
            dr[j] += r;
            pk[j] = lane_max(lane_max(pk[j], l.abs()), r.abs());
            if POWER {
                sq[j] += l * l + r * r;
            }
        }
        for kj in &mut k {
            *kj += LANES as f32;
        }
    }
    let body = n - tl.len();
    for (t, ((sl, sr), (dl, dr))) in tl.iter().zip(tr).zip(dtl.iter_mut().zip(dtr)).enumerate() {
        let i = body + t;
        let l = sl * ramp_at(from[0], step[0], i);
        let r = sr * ramp_at(from[1], step[1], i);
        *dl += l;
        *dr += r;
        pk[0] = lane_max(lane_max(pk[0], l.abs()), r.abs());
        if POWER {
            sq[0] += l * l + r * r;
        }
    }
    (pk.into_iter().fold(0.0, lane_max), sq.iter().sum())
}

/// Adds `src` into `dst`, scaled by gains ramping linearly from `from` to `to` across the
/// block (so gain, pan and mute changes never click). Returns the peak of what was added.
pub(crate) fn apply_ramp_add(
    src_l: &[f32],
    src_r: &[f32],
    from: [f32; 2],
    to: [f32; 2],
    dst_l: &mut [f32],
    dst_r: &mut [f32],
) -> f32 {
    ramp_add_core::<false>(src_l, src_r, from, to, dst_l, dst_r).0
}

/// N7f: [`apply_ramp_add`], with the block's power: the sum over its frames of the two
/// channels' mean square of what was added (a true RMS meter's input), summed in the same pass.
pub(crate) fn apply_ramp_add_power(
    src_l: &[f32],
    src_r: &[f32],
    from: [f32; 2],
    to: [f32; 2],
    dst_l: &mut [f32],
    dst_r: &mut [f32],
) -> (f32, f32) {
    let (peak, sum) = ramp_add_core::<true>(src_l, src_r, from, to, dst_l, dst_r);
    (peak, sum * 0.5)
}

/// The core of [`ramp_pair_in_place`]: its peak and, when `POWER`, the sum of the squares of
/// what it leaves (both channels; one fused pass).
#[inline(always)]
fn ramp_pair_core<const POWER: bool>(
    left: &mut [f32],
    right: &mut [f32],
    from: [f32; 2],
    to: [f32; 2],
) -> (f32, f32) {
    let n = left.len();
    let right = &mut right[..n];
    let step = [(to[0] - from[0]) / n as f32, (to[1] - from[1]) / n as f32];
    let mut pk = [0.0f32; LANES];
    let mut sq = [0.0f32; LANES];
    let (cl, tl) = left.as_chunks_mut::<LANES>();
    let (cr, tr) = right.as_chunks_mut::<LANES>();
    let mut k = FIRST_FRAMES;
    for (cl, cr) in cl.iter_mut().zip(cr) {
        for j in 0..LANES {
            let l = cl[j] * (from[0] + step[0] * k[j]);
            let r = cr[j] * (from[1] + step[1] * k[j]);
            cl[j] = l;
            cr[j] = r;
            pk[j] = lane_max(lane_max(pk[j], l.abs()), r.abs());
            if POWER {
                sq[j] += l * l + r * r;
            }
        }
        for kj in &mut k {
            *kj += LANES as f32;
        }
    }
    let body = n - tl.len();
    for (t, (xl, xr)) in tl.iter_mut().zip(tr).enumerate() {
        let i = body + t;
        let l = *xl * ramp_at(from[0], step[0], i);
        let r = *xr * ramp_at(from[1], step[1], i);
        *xl = l;
        *xr = r;
        pk[0] = lane_max(lane_max(pk[0], l.abs()), r.abs());
        if POWER {
            sq[0] += l * l + r * r;
        }
    }
    (pk.into_iter().fold(0.0, lane_max), sq.iter().sum())
}

/// Scales left and right by their own gains, each ramping from `from` to `to`. Returns the peak.
pub(crate) fn ramp_pair_in_place(
    left: &mut [f32],
    right: &mut [f32],
    from: [f32; 2],
    to: [f32; 2],
) -> f32 {
    ramp_pair_core::<false>(left, right, from, to).0
}

/// N7f: [`ramp_pair_in_place`], with the block's power (the sum over its frames of the two
/// channels' mean square of what it leaves), summed in the same pass.
pub(crate) fn ramp_pair_in_place_power(
    left: &mut [f32],
    right: &mut [f32],
    from: [f32; 2],
    to: [f32; 2],
) -> (f32, f32) {
    let (peak, sum) = ramp_pair_core::<true>(left, right, from, to);
    (peak, sum * 0.5)
}

/// Scales both channels by a gain ramping from `from` to `to`. Returns the left and right
/// peaks and (N7f) each channel's sum of squares, in the same pass.
pub(crate) fn ramp_in_place_power(
    left: &mut [f32],
    right: &mut [f32],
    from: f32,
    to: f32,
) -> ([f32; 2], [f32; 2]) {
    let n = left.len();
    let right = &mut right[..n];
    let step = (to - from) / n as f32;
    let mut pk = [[0.0f32; LANES]; 2];
    let mut sq = [[0.0f32; LANES]; 2];
    let (cl, tl) = left.as_chunks_mut::<LANES>();
    let (cr, tr) = right.as_chunks_mut::<LANES>();
    let mut k = FIRST_FRAMES;
    for (cl, cr) in cl.iter_mut().zip(cr) {
        for j in 0..LANES {
            let g = from + step * k[j];
            let l = cl[j] * g;
            let r = cr[j] * g;
            cl[j] = l;
            cr[j] = r;
            pk[0][j] = lane_max(pk[0][j], l.abs());
            pk[1][j] = lane_max(pk[1][j], r.abs());
            sq[0][j] += l * l;
            sq[1][j] += r * r;
        }
        for kj in &mut k {
            *kj += LANES as f32;
        }
    }
    let body = n - tl.len();
    for (t, (xl, xr)) in tl.iter_mut().zip(tr).enumerate() {
        let g = ramp_at(from, step, body + t);
        let l = *xl * g;
        let r = *xr * g;
        *xl = l;
        *xr = r;
        pk[0][0] = lane_max(pk[0][0], l.abs());
        pk[1][0] = lane_max(pk[1][0], r.abs());
        sq[0][0] += l * l;
        sq[1][0] += r * r;
    }
    (
        [0, 1].map(|c| pk[c].into_iter().fold(0.0, lane_max)),
        [0, 1].map(|c| sq[c].iter().sum()),
    )
}

/// The tempo grid, in frames.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Grid {
    /// Frames per beat (a quarter note).
    pub beat: f64,
    /// The time signature: `beats` notes of 1/`unit` a bar (7 and 8 for 7/8).
    pub beats: u32,
    pub unit: u32,
    /// Where beat one of bar one falls.
    pub offset: f64,
}

impl Default for Grid {
    fn default() -> Self {
        Self::new(120.0, 4, 0)
    }
}

/// A time signature's bottom as the engine takes it: 1, 2, 4, 8 or 16 (anything else rounds to
/// the nearest of them; 0 is 4, as every song before denominators).
pub fn meter_unit(unit: u32) -> u32 {
    match unit {
        0 => 4,
        1 => 1,
        2 => 2,
        3..=5 => 4,
        6..=11 => 8,
        _ => 16,
    }
}

/// Quarter notes in a bar of `beats`/`unit` (3.5 for 7/8).
pub fn bar_quarters(beats: u32, unit: u32) -> f64 {
    beats.max(1) as f64 * 4.0 / meter_unit(unit) as f64
}

impl Grid {
    /// A grid in quarter-note meters (`beats`/4).
    pub fn new(bpm: f32, beats: u32, offset: u64) -> Self {
        Self::meter(bpm, beats, 4, offset)
    }

    /// A grid in `beats`/`unit`.
    pub fn meter(bpm: f32, beats: u32, unit: u32, offset: u64) -> Self {
        let bpm = (bpm as f64).clamp(20.0, 999.0);
        Self {
            beat: crate::SAMPLE_RATE as f64 * 60.0 / bpm,
            beats: beats.clamp(1, 32),
            unit: meter_unit(unit),
            offset: offset as f64,
        }
    }

    /// The same grid starting at frame 0 (for a count-in).
    pub fn at_zero(self) -> Self {
        Self {
            offset: 0.0,
            ..self
        }
    }

    /// Quarter notes a bar.
    pub fn bar(&self) -> f64 {
        bar_quarters(self.beats, self.unit)
    }

    /// The first click (a note of the time signature's unit: an eighth in 7/8) at or after frame
    /// `at`: its frame and its index (click 0 is bar one's first; negative before the offset).
    pub fn next_tick(&self, at: u64) -> (u64, i64) {
        let tick = self.beat * 4.0 / self.unit as f64;
        let mut k = ((at as f64 - self.offset) / tick).ceil() as i64;
        loop {
            let f = (self.offset + k as f64 * tick).round();
            if f >= at as f64 {
                return (f as u64, k);
            }
            k += 1;
        }
    }
}

/// Where the clicks fall: a steady [`Grid`] or a [`TempoMap`]. The metronome asks it.
pub(crate) trait Beats {
    /// The first click (one a note of the time signature's unit) at or after frame `at`: its
    /// frame, and whether it starts a bar.
    fn next_click(&self, at: u64) -> (u64, bool);
}

impl Beats for Grid {
    fn next_click(&self, at: u64) -> (u64, bool) {
        let (f, k) = self.next_tick(at);
        (f, k.rem_euclid(self.beats as i64) == 0)
    }
}

/// Frames per minute.
const FPM: f64 = crate::SAMPLE_RATE as f64 * 60.0;

/// Frames from the start of a stretch of tempo to `x` beats into it, when the tempo starts at
/// `bpm` and changes by `k` bpm a beat (0: steady). A ramp's time is the integral of 60/bpm:
/// (60/k)·ln(bpm(x)/bpm).
pub fn ramp_frames(bpm: f64, k: f64, x: f64) -> f64 {
    if k.abs() < 1e-12 {
        return x * FPM / bpm;
    }
    // ln(1 + kx/bpm) by ln_1p: exact for gentle ramps too, where ln of a number next to 1
    // would lose the digits that matter (the tempo floored just above 0, as before).
    let r = (k * x / bpm).max(1e-6 / bpm - 1.0);
    FPM / k * r.ln_1p()
}

/// The inverse of [`ramp_frames`]: beats into the stretch after `f` frames.
pub fn ramp_beats(bpm: f64, k: f64, f: f64) -> f64 {
    if k.abs() < 1e-12 {
        return f * bpm / FPM;
    }
    bpm / k * (k * f / FPM).exp_m1()
}

/// One stretch of a tempo map: from `beat` (quarter notes from bar one), which falls on
/// `frame`, the tempo goes from `bpm` by `k` bpm a beat (0: steady) until the next one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoSeg {
    pub beat: f64,
    pub frame: f64,
    pub bpm: f64,
    pub k: f64,
}

/// A time signature from bar `bar` (0 is bar one), which starts on `beat` (quarter notes):
/// `beats` notes of 1/`unit` a bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meter {
    pub bar: i64,
    pub beat: f64,
    pub beats: u32,
    pub unit: u32,
}

impl Meter {
    /// Quarter notes a bar.
    pub fn quarters(&self) -> f64 {
        bar_quarters(self.beats, self.unit)
    }
}

/// The song's tempo as it changes: steps and ramps, and time-signature changes at bars. Made
/// on the control side ([`TempoMap::new`] allocates); reading it never does. Beats and frames
/// convert both ways by a binary search and a closed form.
#[derive(Debug, Clone, PartialEq)]
pub struct TempoMap {
    segs: Vec<TempoSeg>,
    meters: Vec<Meter>,
}

impl TempoMap {
    /// `offset`: the frame bar one starts on. `points`: (beat, bpm, ramp) tempo changes, beats
    /// from bar one; `ramp` glides to the next point's tempo (the last one stays). A song
    /// starts at the first point's tempo. `meters`: (bar, beats a bar) in quarter notes, bar 0
    /// being bar one; before the first, 4/4. [`TempoMap::with_units`] takes any n/d.
    pub fn new(offset: u64, points: &[(f64, f64, bool)], meters: &[(u32, u32)]) -> Self {
        let ms: Vec<(u32, u32, u32)> = meters.iter().map(|&(bar, b)| (bar, b, 4)).collect();
        Self::with_units(offset, points, &ms)
    }

    /// As [`TempoMap::new`], with meters (bar, beats, unit): 7/8 from bar 3 is (2, 7, 8).
    pub fn with_units(
        offset: u64,
        points: &[(f64, f64, bool)],
        meters: &[(u32, u32, u32)],
    ) -> Self {
        let mut pts: Vec<(f64, f64, bool)> = points
            .iter()
            .filter(|p| p.0.is_finite() && p.1.is_finite())
            .map(|&(b, bpm, r)| (b.max(0.0), bpm.clamp(20.0, 999.0), r))
            .collect();
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        pts.dedup_by(|later, earlier| {
            if (later.0 - earlier.0).abs() < 1e-9 {
                *earlier = *later;
                true
            } else {
                false
            }
        });
        if pts.is_empty() {
            pts.push((0.0, 120.0, false));
        }
        if pts[0].0 > 0.0 {
            let first = (0.0, pts[0].1, false);
            pts.insert(0, first);
        }
        let mut segs = Vec::with_capacity(pts.len());
        let mut frame = offset as f64;
        for i in 0..pts.len() {
            let (beat, bpm, ramp) = pts[i];
            let k = match pts.get(i + 1) {
                Some(next) if ramp => (next.1 - bpm) / (next.0 - beat),
                _ => 0.0,
            };
            segs.push(TempoSeg {
                beat,
                frame,
                bpm,
                k,
            });
            if let Some(next) = pts.get(i + 1) {
                frame += ramp_frames(bpm, k, next.0 - beat);
            }
        }
        let mut ms: Vec<(u32, u32, u32)> = meters.to_vec();
        ms.sort_by_key(|m| m.0);
        ms.dedup_by(|later, earlier| {
            if later.0 == earlier.0 {
                *earlier = *later;
                true
            } else {
                false
            }
        });
        if ms.first().is_none_or(|m| m.0 > 0) {
            ms.insert(0, (0, 4, 4));
        }
        let mut out: Vec<Meter> = Vec::with_capacity(ms.len());
        for (bar, beats, unit) in ms {
            let beat = match out.last() {
                Some(m) => m.beat + (bar as i64 - m.bar) as f64 * m.quarters(),
                None => 0.0,
            };
            out.push(Meter {
                bar: bar as i64,
                beat,
                beats: beats.clamp(1, 32),
                unit: meter_unit(unit),
            });
        }
        Self { segs, meters: out }
    }

    /// One steady tempo (what [`Grid`] does), as a map.
    pub fn steady(bpm: f64, beats: u32, offset: u64) -> Self {
        Self::new(offset, &[(0.0, bpm, false)], &[(0, beats)])
    }

    /// The time signatures, from bar one on.
    pub fn meters(&self) -> &[Meter] {
        &self.meters
    }

    pub fn segments(&self) -> &[TempoSeg] {
        &self.segs
    }

    /// The stretch of tempo `beat` falls in (before bar one: the first, steady).
    fn seg_of_beat(&self, beat: f64) -> &TempoSeg {
        let i = self.segs.partition_point(|s| s.beat <= beat);
        &self.segs[i.saturating_sub(1)]
    }

    fn seg_of_frame(&self, frame: f64) -> &TempoSeg {
        let i = self.segs.partition_point(|s| s.frame <= frame);
        &self.segs[i.saturating_sub(1)]
    }

    /// The frame (fractional) where `beat` falls.
    pub fn frame_at(&self, beat: f64) -> f64 {
        let s = self.seg_of_beat(beat);
        let x = beat - s.beat;
        let k = if x < 0.0 { 0.0 } else { s.k };
        s.frame + ramp_frames(s.bpm, k, x)
    }

    /// The beat (quarter notes from bar one, fractional) at `frame`.
    pub fn beat_at(&self, frame: f64) -> f64 {
        let s = self.seg_of_frame(frame);
        let f = frame - s.frame;
        let k = if f < 0.0 { 0.0 } else { s.k };
        s.beat + ramp_beats(s.bpm, k, f)
    }

    /// The tempo at `frame`, bpm.
    pub fn bpm_at(&self, frame: f64) -> f64 {
        let s = self.seg_of_frame(frame);
        if frame <= s.frame {
            return s.bpm;
        }
        s.bpm + s.k * ramp_beats(s.bpm, s.k, frame - s.frame)
    }

    /// The time signature in force at `beat`.
    pub fn meter_of(&self, beat: f64) -> &Meter {
        let i = self.meters.partition_point(|m| m.beat <= beat);
        &self.meters[i.saturating_sub(1)]
    }

    /// The beat bar `bar` (0 is bar one) starts on.
    pub fn bar_beat(&self, bar: i64) -> f64 {
        let i = self.meters.partition_point(|m| m.bar <= bar);
        let m = &self.meters[i.saturating_sub(1)];
        m.beat + (bar - m.bar) as f64 * m.quarters()
    }

    /// The bar `beat` is in: its index (0 is bar one), the beat it starts on, and its length
    /// in quarter notes.
    pub fn bar_at(&self, beat: f64) -> (i64, f64, f64) {
        let m = self.meter_of(beat);
        let q = m.quarters();
        let n = ((beat - m.beat) / q + 1e-9).floor();
        (m.bar + n as i64, m.beat + n * q, q)
    }
}

impl Beats for TempoMap {
    fn next_click(&self, at: u64) -> (u64, bool) {
        let mut b = self.beat_at(at as f64) - 1e-6;
        loop {
            let i = self
                .meters
                .partition_point(|m| m.beat <= b)
                .saturating_sub(1);
            let m = &self.meters[i];
            let tick = 4.0 / m.unit as f64;
            let mut c = m.beat + ((b - m.beat) / tick).ceil() * tick;
            if let Some(next) = self.meters.get(i + 1) {
                if c > next.beat - 1e-9 {
                    c = next.beat;
                }
            }
            let f = self.frame_at(c).round();
            if f >= at as f64 {
                let (_, start, _) = self.bar_at(c);
                return (f.max(0.0) as u64, (start - c).abs() < 1e-6);
            }
            b = c + 1e-6;
        }
    }
}

/// How long a click lasts, in frames (30 ms).
pub(crate) const CLICK_LEN: u32 = 1440;

/// One frame of a click, `i` frames after it starts: a short decaying tone, higher on a bar's
/// first beat.
pub(crate) fn click(i: u32, accent: bool) -> f32 {
    let freq = if accent { 1568.0 } else { 1046.5 };
    let t = i as f32 / crate::SAMPLE_RATE as f32;
    (std::f32::consts::TAU * freq * t).sin() * (-t / 0.006).exp() * 0.5
}

/// Adds the metronome for the block starting at frame `from` into both channels. `sounding`
/// carries a click that began in an earlier block; returns the one still sounding at the end.
pub(crate) fn metronome(
    grid: &impl Beats,
    from: u64,
    mut sounding: Option<(u32, bool)>,
    left: &mut [f32],
    right: &mut [f32],
) -> Option<(u32, bool)> {
    let n = left.len();
    let (mut next, mut accent) = grid.next_click(from);
    for o in 0..n {
        if from + o as u64 == next {
            sounding = Some((0, accent));
            (next, accent) = grid.next_click(next + 1);
        }
        if let Some((i, accent)) = sounding {
            let x = click(i, accent);
            left[o] += x;
            right[o] += x;
            sounding = (i + 1 < CLICK_LEN).then_some((i + 1, accent));
        }
    }
    sounding
}

/// Sorts `v` by `key`, keeping items with equal keys in the order they came, in `scratch` (at
/// least as long as `v`) so it never allocates: runs of 32 by insertion (nearly sorted input
/// costs about one pass), then merged pairwise.
pub fn sort_stable_by_key<T: Copy, K: Ord>(v: &mut [T], scratch: &mut [T], key: impl Fn(&T) -> K) {
    const RUN: usize = 32;
    let n = v.len();
    for run in v.chunks_mut(RUN) {
        for i in 1..run.len() {
            let x = run[i];
            let k = key(&x);
            let mut j = i;
            while j > 0 && key(&run[j - 1]) > k {
                run[j] = run[j - 1];
                j -= 1;
            }
            run[j] = x;
        }
    }
    if n <= RUN {
        return;
    }
    let scratch = &mut scratch[..n];
    let mut width = RUN;
    let mut in_v = true;
    while width < n {
        let (src, dst): (&[T], &mut [T]) = if in_v {
            (&*v, &mut *scratch)
        } else {
            (&*scratch, &mut *v)
        };
        let mut start = 0;
        while start < n {
            let mid = (start + width).min(n);
            let end = (start + 2 * width).min(n);
            let (mut a, mut b) = (start, mid);
            for slot in &mut dst[start..end] {
                // The left run's item first when the keys are equal: stable.
                let left = a < mid && (b >= end || key(&src[a]) <= key(&src[b]));
                if left {
                    *slot = src[a];
                    a += 1;
                } else {
                    *slot = src[b];
                    b += 1;
                }
            }
            start = end;
        }
        in_v = !in_v;
        width *= 2;
    }
    if !in_v {
        v.copy_from_slice(scratch);
    }
}

/// [`metronome`] for a song heard `late` frames after the timeline (plug-in delay
/// compensation): the block starting at frame `from` clicks what the timeline had `late`
/// frames earlier, nothing before the song's first frame.
pub(crate) fn metronome_late(
    grid: &impl Beats,
    from: u64,
    late: u64,
    sounding: Option<(u32, bool)>,
    left: &mut [f32],
    right: &mut [f32],
) -> Option<(u32, bool)> {
    match from.checked_sub(late) {
        Some(at) => metronome(grid, at, sounding, left, right),
        None => {
            // Before the song's first frame is heard only a click already sounding (a
            // count-in's last) rings on.
            let skip = ((late - from) as usize).min(left.len());
            let mut sounding = sounding;
            for o in 0..skip {
                let Some((i, accent)) = sounding else { break };
                let x = click(i, accent);
                left[o] += x;
                right[o] += x;
                sounding = (i + 1 < CLICK_LEN).then_some((i + 1, accent));
            }
            if skip == left.len() {
                return sounding;
            }
            metronome(grid, 0, sounding, &mut left[skip..], &mut right[skip..])
        }
    }
}

/// Frames a change of a [`Delay`] crossfades over, from the old delay's sound to the new one's.
pub const DELAY_FADE: usize = 128;

/// A delay of a whole number of frames, up to the room it was made with: plug-in delay
/// compensation. A change while it plays keeps what it holds: for [`DELAY_FADE`] frames the
/// sound fades from the old delay's tap to the new one's (both read the same history), so a
/// plug-in that changes its latency neither drops the held audio nor clicks. Growing repeats
/// the last frames heard (or, with no history, fades into the silence before it); shrinking
/// skips some.
#[derive(Debug, Clone)]
pub struct Delay {
    /// The history, a ring one longer than the room (so the longest delay never reads a
    /// frame the same chunk overwrites).
    buf: [Box<[f32]>; 2],
    /// Where the next frame is written.
    pos: usize,
    len: usize,
    /// The delay faded out of, while `fade` frames of the crossfade are left.
    from: usize,
    fade: usize,
    /// Frames of history written since it was last cleared (at most the ring): older ones
    /// read as silence, so clearing never has to fill the ring.
    valid: usize,
    /// Frames until what last went in has all come out: zero when it holds only silence.
    ring: usize,
    /// How many times a delay was asked for past the room (and clamped).
    pub clamped: u32,
}

impl Delay {
    pub fn new(room: usize) -> Self {
        let size = if room > 0 { room + 1 } else { 0 };
        Self {
            buf: [vec![0.0; size].into(), vec![0.0; size].into()],
            pos: 0,
            len: 0,
            from: 0,
            fade: 0,
            valid: 0,
            ring: 0,
            clamped: 0,
        }
    }

    /// The longest delay it can make, frames.
    pub fn room(&self) -> usize {
        self.buf[0].len().saturating_sub(1)
    }

    /// Sets the delay (clamped to the room: returns false then, and counts it in `clamped`).
    /// A change crossfades from the old delay to the new over [`DELAY_FADE`] frames.
    pub fn set(&mut self, frames: usize) -> bool {
        let fits = frames <= self.room();
        if !fits {
            self.clamped = self.clamped.saturating_add(1);
        }
        let frames = frames.min(self.room());
        if frames != self.len {
            // Mid-fade, it fades on from whichever tap is heard more now.
            self.from = if self.fade * 2 > DELAY_FADE {
                self.from
            } else {
                self.len
            };
            self.len = frames;
            self.fade = if self.valid == 0 && self.ring == 0 {
                0 // nothing held: nothing to fade
            } else {
                DELAY_FADE
            };
        }
        fits
    }

    /// Sets the delay at once, starting from silence (no crossfade): for a test plug-in that
    /// must be an exact shift.
    #[cfg(test)]
    pub fn set_now(&mut self, frames: usize) {
        let frames = frames.min(self.room());
        if frames != self.len {
            self.len = frames;
            self.forget();
        }
    }

    /// The delay in use, frames.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether sound that went in is still to come out.
    pub fn ringing(&self) -> bool {
        self.ring > 0
    }

    /// Drops what it holds.
    pub fn forget(&mut self) {
        self.valid = 0;
        self.ring = 0;
        self.fade = 0;
    }

    /// Delays the block in place. `sound` false says the block is silence (to let the tail out).
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], sound: bool) {
        let size = self.buf[0].len();
        if size == 0 || (self.len == 0 && self.fade == 0 && self.ring == 0 && !sound) {
            return;
        }
        let n = left.len().min(right.len());
        let mut i = 0;
        while i < n {
            let far = self.len.max(if self.fade > 0 { self.from } else { 0 });
            // A chunk never overwrites history it still has to read.
            let c = (n - i).min(size - far);
            let (l, r) = (&mut left[i..i + c], &mut right[i..i + c]);
            self.write(l, r);
            if self.fade > 0 {
                self.read_fading(l, r);
            } else if self.len > 0 {
                self.read(self.len, l, r);
            }
            i += c;
        }
        let held = self.len.max(if self.fade > 0 { self.from } else { 0 });
        self.ring = if sound {
            held
        } else {
            self.ring.saturating_sub(n)
        };
    }

    /// Writes a chunk into the history (in at most two runs, at the ring's end).
    fn write(&mut self, l: &[f32], r: &[f32]) {
        let size = self.buf[0].len();
        let c = l.len();
        let k = (size - self.pos).min(c);
        let [bl, br] = &mut self.buf;
        bl[self.pos..self.pos + k].copy_from_slice(&l[..k]);
        br[self.pos..self.pos + k].copy_from_slice(&r[..k]);
        bl[..c - k].copy_from_slice(&l[k..]);
        br[..c - k].copy_from_slice(&r[k..]);
        self.pos = (self.pos + c) % size;
        self.valid = (self.valid + c).min(size);
    }

    /// The chunk just written (`out.len()` frames), delayed by `d`, into `l` and `r`: frames
    /// from before the history read as silence.
    fn read(&self, d: usize, l: &mut [f32], r: &mut [f32]) {
        let size = self.buf[0].len();
        let c = l.len();
        // The chunk's first frame went in at pos - c; `d` before it.
        let start = (self.pos + 2 * size - c - d) % size;
        let k = (size - start).min(c);
        let [bl, br] = &self.buf;
        l[..k].copy_from_slice(&bl[start..start + k]);
        r[..k].copy_from_slice(&br[start..start + k]);
        l[k..].copy_from_slice(&bl[..c - k]);
        r[k..].copy_from_slice(&br[..c - k]);
        // Output frame j is d + c - 1 - j frames older than the newest: silence past `valid`.
        let silent = (d + c).saturating_sub(self.valid).min(c);
        l[..silent].fill(0.0);
        r[..silent].fill(0.0);
    }

    /// One frame of history `age` frames before the newest (silence past `valid`).
    fn at(&self, age: usize) -> (f32, f32) {
        if age >= self.valid {
            return (0.0, 0.0);
        }
        let size = self.buf[0].len();
        let i = (self.pos + size - 1 - age) % size;
        (self.buf[0][i], self.buf[1][i])
    }

    /// The chunk just written, crossfading from the old delay's tap to the new one's.
    fn read_fading(&mut self, l: &mut [f32], r: &mut [f32]) {
        let c = l.len();
        for j in 0..c {
            let age = c - 1 - j;
            let (ol, or) = self.at(age + self.from);
            let (nl, nr) = self.at(age + self.len);
            let g = if self.fade > 0 {
                let g = self.fade as f32 / (DELAY_FADE + 1) as f32;
                self.fade -= 1;
                g
            } else {
                0.0
            };
            l[j] = nl + (ol - nl) * g;
            r[j] = nr + (or - nr) * g;
        }
    }
}

/// Frames a warped clip's new render crossfades with its old one over (about 43 ms).
pub const SWAP: u64 = 2048;

/// The gain at timeline frame `frame` of a render swapping in (`out` false) or out (`out`
/// true) on frame `at`: equal power across [`SWAP`] frames from `at`, so the two (the same
/// music, rendered for two tempos) keep their loudness through it; before `at` only the old
/// one sounds, after it only the new.
pub fn swap_gain(frame: u64, at: u64, out: bool) -> f32 {
    let x = (frame.saturating_sub(at) as f64 / SWAP as f64).min(1.0) as f32;
    let x = if frame < at { 0.0 } else { x };
    let a = x * std::f32::consts::FRAC_PI_2;
    if out {
        a.cos()
    } else {
        a.sin()
    }
}

/// Frames [`Declick`] bends a jump over (2 ms).
pub const DECLICK: usize = 96;

/// How much of a jump's step is still added back `k` frames after it: 1 at the jump, falling
/// along a smoothstep to 0 at [`DECLICK`] (no corner at either end).
pub fn declick_gain(k: usize) -> f32 {
    if k >= DECLICK {
        return 0.0;
    }
    let t = k as f32 / DECLICK as f32;
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Bends a track's clip audio over a jump in the playhead (a tempo change that keeps the beat
/// moves the song under its clips): the step between the last frame heard before the jump and
/// the first after it is added back and faded out over [`DECLICK`] frames, so the wave turns
/// across instead of clicking. Costs one comparison a block when there is no jump.
#[derive(Debug, Clone, Copy, Default)]
pub struct Declick {
    /// The last frame it let through, and the engine clock just after it.
    last: [f32; 2],
    at: u64,
    /// The step being faded out, and the frames of the fade still to go.
    step: [f32; 2],
    left: usize,
    armed: bool,
}

impl Declick {
    /// The playhead jumps before the next block.
    pub fn jump(&mut self) {
        self.armed = true;
    }

    /// Runs on the block that starts at engine clock `clock`. Returns whether it added anything.
    pub fn run(&mut self, clock: u64, left: &mut [f32], right: &mut [f32]) -> bool {
        let n = left.len().min(right.len());
        if n == 0 {
            return false;
        }
        // Not heard in the block just before (it rested): it was silent.
        if self.at != clock {
            self.last = [0.0; 2];
        }
        if std::mem::take(&mut self.armed) {
            self.step = [self.last[0] - left[0], self.last[1] - right[0]];
            self.left = if self.step == [0.0; 2] { 0 } else { DECLICK };
        }
        let added = self.left > 0;
        if added {
            let m = n.min(self.left);
            for i in 0..m {
                let g = declick_gain(DECLICK - self.left + i);
                left[i] += self.step[0] * g;
                right[i] += self.step[1] * g;
            }
            self.left -= m;
        }
        self.last = [left[n - 1], right[n - 1]];
        self.at = clock + n as u64;
        added
    }
}

/// Frames a small phase nudge ([`crate::Command::NudgePhase`]) moves the playhead by in one
/// step. Each step is a jump that [`Declick`] bends over, one every [`NUDGE_EVERY`] frames, so
/// the playhead slews by 1.6% (16 ms a second) and a sine's steepest step grows by under 3%,
/// below hearing, where a millisecond in one go (M18) made it 2.4 times as steep: a click.
pub const NUDGE_STEP: i64 = 1;
/// Frames between two small nudge steps (measured best against a 1 kHz sine: closer and the
/// bends pile up, further and the slew is slower for nothing).
pub const NUDGE_EVERY: usize = 64;
/// A nudge larger than this (50 ms: aligning the beat on start, a clock that jumped) moves the
/// playhead at once, as a seek.
pub const NUDGE_JUMP: i64 = 2400;

/// How much of a pending phase nudge to apply in one step: all of a large one, at most
/// [`NUDGE_STEP`] of a small one.
pub fn nudge_step(pending: i64) -> i64 {
    if pending.abs() > NUDGE_JUMP {
        pending
    } else {
        pending.clamp(-NUDGE_STEP, NUDGE_STEP)
    }
}

/// Frames a small nudge of `frames` takes to land, slewing [`NUDGE_STEP`] every
/// [`NUDGE_EVERY`] frames (0 for one that lands at once).
pub fn nudge_frames(frames: i64) -> u64 {
    if frames.abs() > NUDGE_JUMP {
        return 0;
    }
    frames.unsigned_abs().div_ceil(NUDGE_STEP as u64) * NUDGE_EVERY as u64
}

/// The playhead after a nudge of `step` frames from `position`, or `None` to wait (it would
/// go before the top, or leave the loop it is in: the loop's end wraps it first).
pub fn nudged(position: u64, step: i64, loop_range: Option<(u64, u64)>) -> Option<u64> {
    let p = position.checked_add_signed(step)?;
    match loop_range {
        Some((a, b)) if position >= a && position < b && (p < a || p >= b) => None,
        _ => Some(p),
    }
}

// ---- Tempo Follower: tempo from an audio input (ripple-native's tempo_follow.rs runs it) ----
//
// An onset strength (the rise of a hop's log energy, after a first difference that leans on
// the attacks), its autocorrelation over the lags of 60 to 200 bpm weighed by a log-Gaussian
// preference around 120 bpm, and the peak's lag refined by a parabola through its neighbours:
// D. P. W. Ellis, "Beat tracking by dynamic programming", Journal of New Music Research 36(1),
// 2007 (the onset envelope, the tempo prior and the autocorrelation), and J. P. Bello et al., "A
// tutorial on onset detection in music signals", IEEE TSAP 13(5), 2005 (the energy rise).

/// Frames a hop of the onset strength (5.3 ms at 48 kHz).
pub const ONSET_HOP: usize = 256;
/// Hops the onset strength keeps: about 5.5 s.
pub const ONSET_HOPS: usize = 1024;
/// The tempo range followed, bpm.
pub const FOLLOW_SLOWEST: f64 = 60.0;
pub const FOLLOW_FASTEST: f64 = 200.0;

/// The onset strength of a stream of samples, a value a hop, kept in a fixed ring.
#[derive(Debug, Clone)]
pub struct Onsets {
    hops: Box<[f32]>,
    /// Hops written in all (the next goes at `written % ONSET_HOPS`).
    written: usize,
    energy: f32,
    filled: usize,
    last_x: f32,
    last_log: f32,
}

impl Default for Onsets {
    fn default() -> Self {
        Onsets {
            hops: vec![0.0; ONSET_HOPS].into_boxed_slice(),
            written: 0,
            energy: 0.0,
            filled: 0,
            last_x: 0.0,
            last_log: 0.0,
        }
    }
}

impl Onsets {
    /// Takes samples (mono, 48 kHz).
    pub fn push(&mut self, xs: &[f32]) {
        for &x in xs {
            // The first difference leans on the attacks (a high shelf of +6 dB an octave).
            let d = x - self.last_x;
            self.last_x = x;
            self.energy += d * d;
            self.filled += 1;
            if self.filled == ONSET_HOP {
                let log = (self.energy / ONSET_HOP as f32 + 1e-9).ln();
                let rise = (log - self.last_log).max(0.0);
                self.last_log = log;
                self.hops[self.written % ONSET_HOPS] = rise;
                self.written += 1;
                self.energy = 0.0;
                self.filled = 0;
            }
        }
    }

    /// Seconds of onset strength held.
    pub fn seconds(&self) -> f64 {
        self.written.min(ONSET_HOPS) as f64 * ONSET_HOP as f64 / crate::SAMPLE_RATE as f64
    }

    /// The last `n` hops, oldest first, into `out` (its first `n`); how many there were.
    pub fn last(&self, out: &mut [f32]) -> usize {
        let n = out.len().min(self.written).min(ONSET_HOPS);
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.hops[(self.written - n + i) % ONSET_HOPS];
        }
        n
    }

    pub fn clear(&mut self) {
        *self = Onsets {
            hops: std::mem::take(&mut self.hops),
            ..Default::default()
        };
        self.hops.fill(0.0);
    }
}

/// The tempo an onset strength (`o`, one value every `hop_s` seconds) beats at, and how sure
/// (the autocorrelation at the beat over the energy: near 1 for a steady pulse, near 0 for
/// noise), or None for too little or silence.
pub fn tempo_of_onsets(o: &[f32], hop_s: f64) -> Option<(f64, f64)> {
    let lag_of = |bpm: f64| 60.0 / bpm / hop_s;
    let (lo, hi) = (
        lag_of(FOLLOW_FASTEST).floor() as usize,
        lag_of(FOLLOW_SLOWEST).ceil() as usize,
    );
    // At least a beat and a half of the slowest tempo (2 s holds 375 hops).
    if o.len() < hi + hi / 2 || lo < 2 {
        return None;
    }
    // Smoothed a little (a triangle 5 hops wide), so a beat that falls between hops still
    // lines up with the next one at a whole lag: without it a period of 91.4 hops correlates
    // better at its double, and the tempo comes out halved.
    let smooth: Vec<f64> = (0..o.len())
        .map(|i| {
            let at = |d: isize| {
                let j = i as isize + d;
                if j < 0 || j >= o.len() as isize {
                    0.0
                } else {
                    o[j as usize] as f64
                }
            };
            (at(-2) + 2.0 * at(-1) + 3.0 * at(0) + 2.0 * at(1) + at(2)) / 9.0
        })
        .collect();
    let o = &smooth[..];
    let mean = o.iter().sum::<f64>() / o.len() as f64;
    let acf = |lag: usize| -> f64 {
        let n = o.len() - lag;
        (0..n)
            .map(|i| (o[i] - mean) * (o[i + lag] - mean))
            .sum::<f64>()
            / n as f64
    };
    // The prior: a log-Gaussian around 120 bpm, an octave wide (Ellis's).
    let weight = |lag: f64| {
        let bpm = 60.0 / (lag * hop_s);
        let x = (bpm / 120.0).log2();
        (-0.5 * x * x).exp()
    };
    let mut score = vec![0.0f64; hi + 2];
    for (lag, s) in score.iter_mut().enumerate().take(hi + 2).skip(lo - 1) {
        // A beat's lag and its double both ring with a steady pulse: count them together,
        // so a tempo and its half are told apart by what falls between.
        let twice = if 2 * lag < o.len() { acf(2 * lag) } else { 0.0 };
        *s = (acf(lag) + 0.5 * twice) * weight(lag as f64);
    }
    let mut best = (lo..=hi).max_by(|&a, &b| score[a].total_cmp(&score[b]))?;
    // The prior leans to 120: a steady 174 can lose to its half. Where the pulse at half the
    // lag is as strong as at the lag itself, every beat is there and the faster is the tempo
    // (a half-time feel leaves the in-between beats weak, and keeps the slower).
    let half = best.div_ceil(2);
    if half > lo {
        let top = (half - 1..=half + 1)
            .filter(|l| (lo..=hi).contains(l))
            .max_by(|&a, &b| acf(a).total_cmp(&acf(b)));
        if let Some(top) = top {
            if acf(top) >= 0.9 * acf(best) {
                best = top;
            }
        }
    }
    let peak = score[best];
    if peak.is_nan() || peak <= 0.0 {
        return None;
    }
    let energy = acf(0);
    // A parabola through the peak and its neighbours.
    let (a, b, c) = (score[best - 1], peak, score[best + 1]);
    let den = a - 2.0 * b + c;
    let shift = if den.abs() > 1e-12 {
        (0.5 * (a - c) / den).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    // The beat's later multiples pin the period down finer (a hop is 1.3 bpm at 174): find the
    // autocorrelation's peak near the farthest multiple that still overlaps by a third, and
    // divide.
    let mut period = best as f64 + shift;
    let far = (2 * o.len() / 3) / best.max(1);
    if far >= 2 {
        let k = far as f64;
        let at = (k * period).round() as usize;
        let reach = far.min(at - 1);
        let from = at - reach;
        let to = (at + reach).min(o.len() - 2);
        if let Some(top) = (from..=to).max_by(|&a, &b| acf(a).total_cmp(&acf(b))) {
            let (a, b, c) = (acf(top - 1), acf(top), acf(top + 1));
            let den = a - 2.0 * b + c;
            let shift = if den.abs() > 1e-12 {
                (0.5 * (a - c) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            period = (top as f64 + shift) / k;
        }
    }
    let bpm = 60.0 / (period * hop_s);
    Some((bpm, (acf(best) / energy.max(1e-12)).clamp(0.0, 1.0)))
}

/// cos(x) from additions and multiplications only, so it gives the same bits on every target
/// (the system's libm on the desktop and Rust's own in the browser's wasm differ by an ulp now
/// and then): a quarter-turn reduction, then the Taylor series to x^22 on [-pi/4, pi/4] (within
/// 2e-16 of the true value there). For the offline windows a page and the desktop each work
/// out ([`crate::stretch`]), not the audio thread's oscillators.
pub fn portable_cos(x: f64) -> f64 {
    use std::f64::consts::FRAC_PI_2;
    if !x.is_finite() {
        return f64::NAN;
    }
    let q = (x / FRAC_PI_2).round();
    // The reduction in two parts (pi/2's high and low halves) keeps it exact for small q.
    const P1: f64 = 1.570_796_326_734_125_6;
    const P2: f64 = 6.077_100_506_506_192e-11;
    let r = (x - q * P1) - q * P2;
    let r2 = r * r;
    let series = |odd: bool| {
        let (mut term, mut sum, mut k) =
            (if odd { r } else { 1.0 }, 0.0, if odd { 1.0 } else { 0.0 });
        for _ in 0..12 {
            sum += term;
            term *= -r2 / ((k + 1.0) * (k + 2.0));
            k += 2.0;
        }
        sum
    };
    match (q as i64).rem_euclid(4) {
        0 => series(false),
        1 => -series(true),
        2 => -series(false),
        _ => series(true),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn portable_cos_is_cos() {
        for i in -4000..4000 {
            let x = i as f64 * 0.0123;
            assert!((super::portable_cos(x) - x.cos()).abs() < 1e-14, "{x}");
        }
        assert_eq!(super::portable_cos(0.0), 1.0);
        assert!(super::portable_cos(f64::NAN).is_nan());
    }

    use super::{curve_shape, envelope_at, envelope_curve_at};

    #[test]
    fn macro_curves_keep_their_ends_and_round_trip() {
        use super::macro_curve;
        /// The macro position that [`macro_curve`] takes to `y` (its inverse).
        fn macro_curve_inverse(y: f32, amount: f32, s: bool) -> f32 {
            let y = if y.is_finite() {
                y.clamp(0.0, 1.0)
            } else {
                0.0
            };
            if amount == 0.0 || !amount.is_finite() {
                return y;
            }
            let e = 1.0 / super::macro_curve_exponent(amount);
            if !s {
                return y.powf(e);
            }
            if y < 0.5 {
                0.5 * (2.0 * y).powf(e)
            } else {
                1.0 - 0.5 * (2.0 - 2.0 * y).powf(e)
            }
        }
        for s in [false, true] {
            for amount in [-1.0, -0.4, 0.0, 0.3, 1.0] {
                assert_eq!(macro_curve(0.0, amount, s), 0.0);
                assert!((macro_curve(1.0, amount, s) - 1.0).abs() < 1e-6);
                let mut last = -1.0;
                for i in 0..=100 {
                    let x = i as f32 / 100.0;
                    let y = macro_curve(x, amount, s);
                    assert!(y >= last, "rising: {amount} {s} {x}");
                    last = y;
                    let back = macro_curve_inverse(y, amount, s);
                    // Where the curve is flat, f32 can't tell nearby positions apart: then the
                    // way back lands where the curve gives the same value.
                    let same = (macro_curve(back, amount, s) - y).abs() < 1e-5;
                    assert!(
                        (back - x).abs() < 1e-4 || same,
                        "{amount} {s}: {x} -> {y} -> {back}"
                    );
                }
            }
        }
        // A power curve above 0 starts slowly; below 0, fast.
        assert!((macro_curve(0.5, 1.0, false) - 0.5f32.powf(8.0)).abs() < 1e-7);
        assert!(macro_curve(0.5, -1.0, false) > 0.9);
        // An S-curve passes the middle unmoved, slow near the ends when bent up.
        assert!((macro_curve(0.5, 0.7, true) - 0.5).abs() < 1e-6);
        assert!(macro_curve(0.1, 0.7, true) < 0.1 && macro_curve(0.9, 0.7, true) > 0.9);
        assert!(macro_curve(0.1, -0.7, true) > 0.1);
        // Out of range and not numbers read as the ends and a straight line.
        assert_eq!(macro_curve(2.0, 0.5, false), 1.0);
        assert_eq!(macro_curve(f32::NAN, 0.5, true), 0.0);
        assert_eq!(macro_curve(0.25, f32::NAN, true), 0.25);
    }

    #[test]
    fn a_phase_nudge_slews_in_small_steps_and_jumps_when_large() {
        use super::{nudge_frames, nudge_step, nudged, NUDGE_EVERY, NUDGE_STEP};
        assert_eq!(nudge_step(10), NUDGE_STEP);
        assert_eq!(nudge_step(-10), -NUDGE_STEP);
        assert_eq!(nudge_step(-300), -NUDGE_STEP);
        assert_eq!(nudge_step(48_000), 48_000, "a large one at once");
        assert_eq!(nudge_frames(48_000), 0);
        assert_eq!(nudge_frames(-5), 5 * NUDGE_EVERY as u64 / NUDGE_STEP as u64);
        assert_eq!(nudged(1000, -48, None), Some(952));
        assert_eq!(nudged(10, -48, None), None, "not before the top");
        assert_eq!(
            nudged(1990, 48, Some((0, 2000))),
            None,
            "waits for the loop to wrap"
        );
        assert_eq!(
            nudged(5000, 48, Some((0, 2000))),
            Some(5048),
            "outside the loop"
        );
    }

    #[test]
    fn a_swap_crossfades_with_equal_power_from_its_frame() {
        use super::{swap_gain, SWAP};
        assert_eq!(swap_gain(100, 1000, false), 0.0);
        assert_eq!(swap_gain(100, 1000, true), 1.0);
        assert_eq!(swap_gain(1000 + SWAP, 1000, false), 1.0);
        assert!(swap_gain(1000 + SWAP + 5, 1000, true).abs() < 1e-6);
        for f in (1000..1000 + SWAP).step_by(97) {
            let (i, o) = (swap_gain(f, 1000, false), swap_gain(f, 1000, true));
            assert!((i * i + o * o - 1.0).abs() < 1e-5, "power kept at {f}");
        }
    }

    #[test]
    fn a_jump_bends_over_and_nothing_else_changes() {
        use super::{declick_gain, Declick, DECLICK};
        assert_eq!(declick_gain(0), 1.0);
        assert_eq!(declick_gain(DECLICK), 0.0);
        assert!((1..DECLICK).all(|k| declick_gain(k) < declick_gain(k - 1)));
        let mut d = Declick::default();
        let (mut l, mut r) = (vec![0.5f32; 64], vec![-0.5f32; 64]);
        assert!(!d.run(0, &mut l, &mut r), "no jump: untouched");
        assert_eq!(l, vec![0.5; 64]);
        // The playhead jumps to where the wave is at -0.5: it starts from 0.5 and bends down.
        d.jump();
        let (mut l, mut r) = (vec![-0.5f32; 64], vec![0.5f32; 64]);
        assert!(d.run(64, &mut l, &mut r));
        assert_eq!((l[0], r[0]), (0.5, -0.5));
        assert!(l.windows(2).all(|w| (w[1] - w[0]).abs() < 0.02), "no step");
        let (mut l2, mut r2) = (vec![-0.5f32; 64], vec![0.5f32; 64]);
        assert!(d.run(128, &mut l2, &mut r2));
        assert_eq!(l2[DECLICK - 64..], vec![-0.5; 128 - DECLICK]);
        // After a block it sat out, the frame before counts as silence.
        d.jump();
        let (mut l, mut r) = (vec![0.25f32; 8], vec![0.0f32; 8]);
        d.run(1000, &mut l, &mut r);
        assert_eq!(l[0], 0.0);
    }

    #[test]
    fn a_curve_bends_a_segment_and_keeps_its_ends() {
        // Straight at 0, and both ends fixed whatever the curve.
        for c in [-1.0, -0.4, 0.0, 0.3, 1.0] {
            assert_eq!(curve_shape(0.0, c), 0.0);
            assert!((curve_shape(1.0, c) - 1.0).abs() < 1e-12, "{c}");
        }
        assert_eq!(curve_shape(0.25, 0.0), 0.25);
        // Above the line for a positive curve, below for a negative, the same amount.
        let up = curve_shape(0.5, 0.5);
        let down = curve_shape(0.5, -0.5);
        assert!(up > 0.5 && down < 0.5);
        assert!(
            (up - 0.5 - (0.5 - down)).abs() < 1e-12,
            "symmetric about the line"
        );
        // The known value: k = 3 at t = 0.5.
        let k: f64 = 3.0;
        assert!((up - (1.0 - (-k * 0.5).exp()) / (1.0 - (-k).exp())).abs() < 1e-12);
        // Monotonic, so a curve never overshoots its two values.
        let mut last = 0.0;
        for i in 1..=100 {
            let v = curve_shape(i as f64 / 100.0, 1.0);
            assert!(v > last && v <= 1.0 + 1e-12);
            last = v;
        }
        // Held to its range.
        assert_eq!(curve_shape(-1.0, 0.5), 0.0);
        assert_eq!(curve_shape(2.0, 5.0), curve_shape(1.0, 1.0));
        // Tiny curves are straight (no 0/0).
        assert_eq!(curve_shape(0.3, 1e-6), 0.3);
    }

    #[test]
    fn envelope_curves_are_exact_per_frame() {
        let p = [(0, 0.0), (1000, 1.0), (2000, 0.0)];
        // No curves: the same straight lines as before.
        for f in [0, 1, 250, 999, 1000, 1500, 2000, 9999] {
            assert_eq!(envelope_curve_at(&p, &[], f), envelope_at(&p, f));
            assert_eq!(
                envelope_curve_at(&p, &[0.0, 0.0, 0.0], f),
                envelope_at(&p, f)
            );
        }
        // The first segment curved up, the second straight.
        let c = [0.5, 0.0, 0.0];
        for f in 0..=2000u64 {
            let v = envelope_curve_at(&p, &c, f).unwrap();
            if f < 1000 {
                let want = curve_shape(f as f64 / 1000.0, 0.5) as f32;
                assert!((v - want).abs() < 1e-6, "frame {f}");
            } else {
                assert_eq!(Some(v), envelope_at(&p, f), "frame {f}");
            }
        }
        // A falling segment with a negative curve holds near its start, then drops.
        let c = [0.0, -1.0];
        let early = envelope_curve_at(&p, &c, 1100).unwrap();
        assert!(early > 0.9 && early < 1.0, "{early}");
        assert_eq!(envelope_curve_at(&p, &c, 2000), Some(0.0));
        assert_eq!(envelope_curve_at(&p, &c, 1000), Some(1.0));
    }

    #[test]
    fn the_stable_sort_keeps_equal_keys_in_order_and_matches_std() {
        let mut seed = 0x1234_5678u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for n in [0usize, 1, 2, 31, 32, 33, 64, 100, 257, 1024] {
            // (key, arrival order): few distinct keys, so many ties.
            let v: Vec<(u32, u32)> = (0..n as u32).map(|i| (rnd() % 7, i)).collect();
            let mut want = v.clone();
            want.sort_by_key(|x| x.0);
            let mut got = v.clone();
            let mut scratch = vec![(0, 0); n];
            sort_stable_by_key(&mut got, &mut scratch, |x| x.0);
            assert_eq!(got, want, "{n}");
        }
    }

    use super::*;

    #[test]
    fn the_power_variants_sum_the_squares_of_what_they_write() {
        let (mut l, mut r) = (vec![0.5f32; 4], vec![0.0f32; 4]);
        let (peak, sum) = ramp_pair_in_place_power(&mut l, &mut r, [1.0; 2], [1.0; 2]);
        assert_eq!(peak, 0.5);
        assert!((sum - 4.0 * 0.125).abs() < 1e-6);
        let (mut dl, mut dr) = (vec![0.0f32; 4], vec![0.0f32; 4]);
        let (peak, sum) =
            apply_ramp_add_power(&[1.0; 4], &[1.0; 4], [0.5; 2], [0.5; 2], &mut dl, &mut dr);
        assert_eq!(peak, 0.5);
        assert!((sum - 4.0 * 0.25).abs() < 1e-6);
        assert_eq!(dl, [0.5; 4]);
        let (mut l, mut r) = (vec![1.0f32; 4], vec![-1.0f32; 4]);
        let (peaks, sums) = ramp_in_place_power(&mut l, &mut r, 0.5, 0.5);
        assert_eq!(peaks, [0.5, 0.5]);
        assert!((sums[0] - 1.0).abs() < 1e-6 && (sums[1] - 1.0).abs() < 1e-6);
    }

    /// perf-rms: the fused lane loops write what the plain per-sample loops wrote, bit for bit,
    /// with the same peaks, and sum the squares of what they wrote, past the eight lanes and in
    /// their remainder (and on an empty block).
    #[test]
    fn the_fused_gain_loops_match_the_plain_ones() {
        for n in [0usize, 1, 7, 8, 9, 13, 64, 131] {
            let src = |s: f32| -> Vec<f32> {
                (0..n)
                    .map(|i| ((i as f32 * 0.37 + s).sin()) * 1.3)
                    .collect()
            };
            let (sl, sr) = (src(0.0), src(1.0));
            let (from, to) = ([0.2f32, 0.9], [0.8f32, 0.1]);
            let step = [(to[0] - from[0]) / n as f32, (to[1] - from[1]) / n as f32];
            let gain = |c: usize, i: usize| from[c] + step[c] * (i + 1) as f32;
            // The plain loops, as they were.
            let (mut el, mut er) = (vec![0.25f32; n], vec![-0.25f32; n]);
            let (mut epeak, mut esq) = (0.0f32, 0.0f64);
            for i in 0..n {
                let (l, r) = (sl[i] * gain(0, i), sr[i] * gain(1, i));
                el[i] += l;
                er[i] += r;
                epeak = epeak.max(l.abs()).max(r.abs());
                esq += (l * l + r * r) as f64;
            }
            let (mut dl, mut dr) = (vec![0.25f32; n], vec![-0.25f32; n]);
            let (peak, sum) = apply_ramp_add_power(&sl, &sr, from, to, &mut dl, &mut dr);
            assert_eq!((dl.clone(), dr.clone()), (el, er), "{n}");
            assert_eq!(peak, epeak, "{n}");
            assert!((sum as f64 - esq * 0.5).abs() < 1e-4 * (1.0 + esq), "{n}");
            let (mut dl, mut dr) = (vec![0.25f32; n], vec![-0.25f32; n]);
            assert_eq!(apply_ramp_add(&sl, &sr, from, to, &mut dl, &mut dr), epeak);

            let (mut l, mut r) = (sl.clone(), sr.clone());
            let (peak, sum) = ramp_pair_in_place_power(&mut l, &mut r, from, to);
            for i in 0..n {
                assert_eq!(l[i], sl[i] * gain(0, i));
                assert_eq!(r[i], sr[i] * gain(1, i));
            }
            assert_eq!(peak, epeak, "{n}");
            assert!((sum as f64 - esq * 0.5).abs() < 1e-4 * (1.0 + esq), "{n}");
            let (mut l2, mut r2) = (sl.clone(), sr.clone());
            assert_eq!(ramp_pair_in_place(&mut l2, &mut r2, from, to), epeak);
            assert_eq!((l2, r2), (l, r));

            let (mut l, mut r) = (sl.clone(), sr.clone());
            let (peaks, sums) = ramp_in_place_power(&mut l, &mut r, 0.3, 0.7);
            let s1 = (0.7 - 0.3) / n as f32;
            let mut ep = [0.0f32; 2];
            let mut es = [0.0f64; 2];
            for i in 0..n {
                let g = 0.3 + s1 * (i + 1) as f32;
                assert_eq!(l[i], sl[i] * g);
                assert_eq!(r[i], sr[i] * g);
                ep[0] = ep[0].max(l[i].abs());
                ep[1] = ep[1].max(r[i].abs());
                es[0] += (l[i] * l[i]) as f64;
                es[1] += (r[i] * r[i]) as f64;
            }
            assert_eq!(peaks, ep, "{n}");
            for c in 0..2 {
                assert!((sums[c] as f64 - es[c]).abs() < 1e-4 * (1.0 + es[c]), "{n}");
            }
        }
    }
    use crate::Sample;
    use std::sync::Arc;

    #[test]
    fn a_bend_moves_two_semitones_and_the_wheel_sways_half_of_one() {
        assert_eq!(bend_value(0, 64), 0.0, "8192 is the centre");
        assert_eq!(bend_value(0, 0), -1.0);
        assert!((bend_value(127, 127) - 1.0).abs() < 2e-4);
        assert_eq!(bend_semitones(0.0, 0.0, 0.3), 0.0);
        assert_eq!(bend_semitones(1.0, 0.0, 0.0), 2.0);
        assert_eq!(bend_semitones(-3.0, 0.0, 0.0), -2.0, "clamped");
        assert!(
            (bend_semitones(0.0, 1.0, 0.25) - 0.5).abs() < 1e-6,
            "the top of the sway"
        );
        assert!((bend_semitones(0.0, 0.5, 0.75) + 0.25).abs() < 1e-6);
        assert_eq!(semitone_ratio(0.0), 1.0);
        assert!((semitone_ratio(12.0) - 2.0).abs() < 1e-5);
        assert!((semitone_ratio(-2.0) - 0.890_899).abs() < 1e-5);
    }

    /// The clip's frame `t` of the timeline, one frame at a time, as mix_clip was first written.
    fn reference(clip: &Clip, t: u64) -> (f32, f32) {
        if t < clip.start || t >= clip.start + clip.len {
            return (0.0, 0.0);
        }
        let into = t - clip.start;
        let mut g = clip.gain;
        if into < clip.fade_in as u64 {
            g *= into as f32 / clip.fade_in as f32;
        }
        let left_over = clip.len - into;
        if left_over < clip.fade_out as u64 {
            g *= left_over as f32 / clip.fade_out as f32;
        }
        let s = (clip.offset + into) as usize;
        (clip.sample.left[s] * g, clip.sample.right[s] * g)
    }

    #[test]
    fn clips_mix_the_same_in_any_block_with_any_fades() {
        let left: Vec<f32> = (0..500)
            .map(|i| ((i * 7919) % 101) as f32 / 50.0 - 1.0)
            .collect();
        let right: Vec<f32> = left.iter().map(|v| -v * 0.5).collect();
        let sample = Arc::new(Sample::new(left, right));
        // Fades shorter than, overlapping and longer than the clip.
        for (fade_in, fade_out) in [(0, 0), (10, 20), (150, 120), (400, 30), (0, 300)] {
            let clip = Clip {
                id: 1,
                start: 37,
                offset: 13,
                len: 250,
                gain: 0.8,
                fade_in,
                fade_out,
                sample: sample.clone(),
                shape: None,
            };
            for block in [1usize, 16, 64, 100] {
                let mut from = 0;
                while from < 340 {
                    let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
                    mix_clip(&clip, from, &mut l, &mut r);
                    for i in 0..block {
                        let (a, b) = reference(&clip, from + i as u64);
                        assert!((l[i] - a).abs() < 1e-6 && (r[i] - b).abs() < 1e-6);
                    }
                    from += block as u64;
                }
            }
        }
    }

    #[test]
    fn fades_and_balance() {
        assert_eq!(fade_gain(0.0, true), 0.0);
        assert!((fade_gain(1.0, true) - 1.0).abs() < 1e-6);
        assert!((fade_gain(0.5, false) - 0.5).abs() < 1e-6);
        // Equal power: the two halves of a crossfade keep the power at one.
        for i in 0..=10 {
            let x = i as f32 / 10.0;
            let p = fade_gain(x, true).powi(2) + fade_gain(1.0 - x, true).powi(2);
            assert!((p - 1.0).abs() < 1e-5);
        }
        assert_eq!(balance(0.0), [1.0, 1.0]);
        assert_eq!(balance(-1.0), [1.0, 0.0]);
        assert_eq!(balance(0.5), [0.5, 1.0]);
    }

    #[test]
    fn a_shaped_clip_mixes_the_same_in_any_block() {
        let left: Vec<f32> = (0..500).map(|i| (i % 37) as f32 / 37.0).collect();
        let sample = Arc::new(Sample::new(left.clone(), left));
        let shape = crate::ClipShape::make(
            true,
            false,
            vec![(0, 0.2), (120, 1.0), (200, 0.5)],
            vec![(0, -1.0), (250, 1.0)],
        );
        let clip = Clip {
            id: 1,
            start: 37,
            offset: 13,
            len: 250,
            gain: 0.8,
            fade_in: 40,
            fade_out: 30,
            sample,
            shape,
        };
        let whole = {
            let (mut l, mut r) = (vec![0.0; 340], vec![0.0; 340]);
            mix_clip(&clip, 0, &mut l, &mut r);
            (l, r)
        };
        for block in [1usize, 16, 64, 100] {
            let mut from = 0;
            while from < 340 {
                let n = block.min(340 - from as usize);
                let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
                mix_clip(&clip, from, &mut l, &mut r);
                for i in 0..n {
                    let k = from as usize + i;
                    assert!((l[i] - whole.0[k]).abs() < 1e-6 && (r[i] - whole.1[k]).abs() < 1e-6);
                }
                from += block as u64;
            }
        }
        // At 100 frames in: the gain envelope at 0.2 + 0.8 * 100/120, pan at -0.2.
        let into = 100usize;
        let g = 0.8 * (0.2 + 0.8 * 100.0 / 120.0);
        let s = ((13 + into) % 37) as f32 / 37.0;
        let pan = -1.0 + 2.0 * 100.0 / 250.0;
        assert!((whole.0[37 + into] - s * g * balance(pan)[0]).abs() < 1e-5);
        assert!((whole.1[37 + into] - s * g * balance(pan)[1]).abs() < 1e-5);
    }

    #[test]
    fn a_delay_is_a_shift_whatever_the_blocks() {
        for len in [1usize, 7, 64, 100] {
            let mut d = Delay::new(100);
            d.set(len);
            let x: Vec<f32> = (1..=1000).map(|i| i as f32).collect();
            let (mut l, mut r) = (x.clone(), x.clone());
            let mut at = 0;
            for &b in [1usize, 3, 128, 7, 64, 99, 100, 101, 2].iter().cycle() {
                if at >= x.len() {
                    break;
                }
                let e = (at + b).min(x.len());
                d.process(&mut l[at..e], &mut r[at..e], true);
                at = e;
            }
            for i in 0..x.len() {
                let want = if i < len { 0.0 } else { x[i - len] };
                assert_eq!((l[i], r[i]), (want, want), "delay {len}, frame {i}");
            }
        }
    }

    #[test]
    fn a_delay_holds_back_by_its_frames_and_lets_its_tail_out() {
        let mut d = Delay::new(100);
        d.set(5);
        let mut l: Vec<f32> = (1..=8).map(|x| x as f32).collect();
        let mut r: Vec<f32> = l.iter().map(|x| -x).collect();
        d.process(&mut l[..3], &mut r[..3], true);
        d.process(&mut l[3..], &mut r[3..], true);
        assert_eq!(l, [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0]);
        assert_eq!(r[7], -3.0);
        assert!(d.ringing());
        let (mut z, mut zr) = ([0.0; 4], [0.0; 4]);
        d.process(&mut z, &mut zr, false);
        assert_eq!(z, [4.0, 5.0, 6.0, 7.0]);
        assert!(d.ringing());
        d.process(&mut z, &mut zr, false);
        assert_eq!(z[0], 8.0);
        assert!(!d.ringing(), "all out");
        // A change, or forgetting, starts from silence; the room bounds it.
        d.forget();
        let (mut a, mut b) = ([9.0; 6], [9.0; 6]);
        d.process(&mut a, &mut b, true);
        assert_eq!(a, [0.0, 0.0, 0.0, 0.0, 0.0, 9.0]);
        assert!(!d.set(1000), "past the room: clamped");
        assert_eq!((d.len, d.clamped), (100, 1));
        // Down to none: a crossfade, then untouched.
        assert!(d.set(0));
        let (mut a, mut b) = ([7.0; DELAY_FADE + 2], [7.0; DELAY_FADE + 2]);
        d.process(&mut a, &mut b, true);
        assert_eq!(a[DELAY_FADE..], [7.0; 2], "no delay: untouched");
    }

    #[test]
    fn a_delay_that_changes_while_it_plays_keeps_what_it_holds_and_fades() {
        // A ramp in, so every frame says where it came from.
        let x: Vec<f32> = (1..=4000).map(|i| i as f32).collect();
        for (a, b) in [(300usize, 700usize), (700, 300), (0, 500), (500, 0)] {
            let mut d = Delay::new(1000);
            d.set(a);
            let (mut l, mut r) = (x.clone(), x.clone());
            d.process(&mut l[..2000], &mut r[..2000], true);
            d.set(b);
            for c in l[2000..].chunks_mut(37).zip(r[2000..].chunks_mut(37)) {
                d.process(c.0, c.1, true);
            }
            for i in 0..x.len() {
                let old = if i >= a { x[i - a] } else { 0.0 };
                let new = if i >= b { x[i - b] } else { 0.0 };
                if i < 2000 {
                    assert_eq!(l[i], old, "{a}->{b} before, {i}");
                } else if i >= 2000 + DELAY_FADE {
                    assert_eq!(l[i], new, "{a}->{b} after, {i}");
                } else {
                    // Between the two taps: never a drop to silence.
                    let (lo, hi) = (old.min(new), old.max(new));
                    assert!(
                        l[i] >= lo - 1e-3 && l[i] <= hi + 1e-3,
                        "{a}->{b} fading, {i}: {}",
                        l[i]
                    );
                    assert!(l[i] > 0.0, "{a}->{b}: held audio dropped at {i}");
                }
            }
            // The crossfade moves a little each frame: no jump.
            for i in 2000..2000 + DELAY_FADE {
                let step = (l[i] - l[i - 1]).abs();
                assert!(
                    step <= (a.abs_diff(b) as f32) / DELAY_FADE as f32 + 2.0,
                    "{a}->{b} step at {i}: {step}"
                );
            }
        }
    }

    #[test]
    fn a_steady_map_agrees_with_the_grid() {
        let m = TempoMap::steady(120.0, 4, 1000);
        let g = Grid::new(120.0, 4, 1000);
        assert_eq!(m.frame_at(0.0), 1000.0);
        assert_eq!(m.frame_at(3.0), 1000.0 + 3.0 * 24_000.0);
        assert!((m.beat_at(1000.0 + 36_000.0) - 1.5).abs() < 1e-12);
        assert!(
            (m.beat_at(0.0) + 1000.0 / 24_000.0).abs() < 1e-12,
            "before bar one"
        );
        for at in [0u64, 999, 1000, 1001, 25_000, 97_000, 1_000_000] {
            assert_eq!(Beats::next_click(&m, at), g.next_click(at), "at {at}");
        }
        assert_eq!(m.bpm_at(5e5), 120.0);
    }

    #[test]
    fn beats_and_frames_round_trip_through_steps_and_ramps() {
        // 120 bpm for a bar, a step to 90, then from beat 8 a ramp to 150 at beat 16, steady after.
        let m = TempoMap::new(
            480,
            &[
                (0.0, 120.0, false),
                (4.0, 90.0, false),
                (8.0, 90.0, true),
                (16.0, 150.0, false),
            ],
            &[],
        );
        assert_eq!(m.frame_at(4.0), 480.0 + 4.0 * 24_000.0);
        assert!((m.frame_at(8.0) - (480.0 + 96_000.0 + 4.0 * 32_000.0)).abs() < 1e-6);
        // The ramp's length, by the closed form and by adding up small steps.
        let mut sum = 0.0;
        let steps = 100_000;
        for i in 0..steps {
            let b = 8.0 + 8.0 * (i as f64 + 0.5) / steps as f64;
            let bpm = 90.0 + 60.0 * (b - 8.0) / 8.0;
            sum += 8.0 / steps as f64 * FPM / bpm;
        }
        assert!((m.frame_at(16.0) - m.frame_at(8.0) - sum).abs() < 0.01);
        for i in 0..400 {
            let b = -2.0 + i as f64 * 0.07;
            let f = m.frame_at(b);
            assert!((m.beat_at(f) - b).abs() < 1e-9, "beat {b}");
        }
        for f in [0.0, 480.0, 50_000.0, 224_480.0, 300_000.0, 500_000.0, 2e6] {
            assert!((m.frame_at(m.beat_at(f)) - f).abs() < 1e-6, "frame {f}");
        }
        // Monotonic, and the tempo halfway up the ramp is halfway between.
        let mut last = f64::NEG_INFINITY;
        for i in 0..200 {
            let f = m.frame_at(i as f64 * 0.1);
            assert!(f > last);
            last = f;
        }
        assert!((m.bpm_at(m.frame_at(12.0)) - 120.0).abs() < 1e-6);
        assert_eq!(m.bpm_at(m.frame_at(20.0)), 150.0);
        assert_eq!(m.bpm_at(m.frame_at(5.0)), 90.0);
        // A ramp down too.
        let d = TempoMap::new(0, &[(0.0, 160.0, true), (8.0, 80.0, false)], &[]);
        for i in 0..100 {
            let b = i as f64 * 0.13;
            assert!((d.beat_at(d.frame_at(b)) - b).abs() < 1e-9);
        }
    }

    #[test]
    fn time_signatures_change_at_bars() {
        // Two bars of 4, then 3/4 from bar three, then 7/8-ish (7 beats) from bar five.
        let m = TempoMap::new(0, &[(0.0, 120.0, false)], &[(2, 3), (4, 7)]);
        assert_eq!(m.bar_at(0.0), (0, 0.0, 4.0));
        assert_eq!(m.bar_at(7.5), (1, 4.0, 4.0));
        assert_eq!(m.bar_at(8.0), (2, 8.0, 3.0));
        assert_eq!(m.bar_at(11.0), (3, 11.0, 3.0));
        assert_eq!(m.bar_at(14.0), (4, 14.0, 7.0));
        assert_eq!(m.bar_at(21.0), (5, 21.0, 7.0));
        assert_eq!(m.bar_at(-1.0), (-1, -4.0, 4.0));
        // Clicks every quarter (24000 frames at 120); accents on the bars' first beats.
        let downs: Vec<i64> = (0..30)
            .filter(|&k| Beats::next_click(&m, k as u64 * 24_000) == (k as u64 * 24_000, true))
            .collect();
        assert_eq!(downs, vec![0, 4, 8, 11, 14, 21, 28]);
    }

    #[test]
    fn eighth_note_meters_count_in_eighths() {
        // A bar of 4/4, then 7/8 from bar two, then 6/8 from bar four, then 4/4 again.
        let m = TempoMap::with_units(
            0,
            &[(0.0, 120.0, false)],
            &[(1, 7, 8), (3, 6, 8), (4, 4, 4)],
        );
        assert_eq!(m.bar_at(4.0), (1, 4.0, 3.5));
        assert_eq!(m.bar_at(7.4), (1, 4.0, 3.5));
        assert_eq!(m.bar_at(7.5), (2, 7.5, 3.5));
        assert_eq!(m.bar_beat(3), 11.0);
        assert_eq!(m.bar_at(13.9), (3, 11.0, 3.0));
        assert_eq!(m.bar_beat(4), 14.0);
        assert_eq!(m.bar_at(14.0), (4, 14.0, 4.0));
        let (bar, start, q) = m.bar_at(15.0);
        assert_eq!((bar, start, q), (4, 14.0, 4.0));
        assert_eq!((m.meter_of(5.0).beats, m.meter_of(5.0).unit), (7, 8));
        // The metronome clicks each eighth in 7/8 and 6/8, each quarter in 4/4, and accents the
        // bars' first beats: 4/4 (4 clicks), 7 + 7, 6, then 4/4.
        let mut clicks = Vec::new();
        let mut at = 0;
        while clicks.len() < 28 {
            let (f, accent) = Beats::next_click(&m, at);
            clicks.push((f as f64 / 24_000.0, accent));
            at = f + 1;
        }
        let want: Vec<(f64, bool)> = (0..4)
            .map(|k| (k as f64, k == 0))
            .chain((0..14).map(|k| (4.0 + k as f64 * 0.5, k % 7 == 0)))
            .chain((0..6).map(|k| (11.0 + k as f64 * 0.5, k == 0)))
            .chain((0..4).map(|k| (14.0 + k as f64, k == 0)))
            .collect();
        assert_eq!(clicks, want);
        // The steady grid in 7/8 agrees.
        let g = Grid::meter(120.0, 7, 8, 0);
        assert_eq!(g.bar(), 3.5);
        let s = TempoMap::with_units(0, &[(0.0, 120.0, false)], &[(0, 7, 8)]);
        for at in [0u64, 1, 11_999, 12_000, 84_000, 84_001, 1_000_000] {
            assert_eq!(Beats::next_click(&s, at), g.next_click(at), "at {at}");
        }
        assert_eq!(meter_unit(0), 4);
        assert_eq!(meter_unit(8), 8);
        assert_eq!(meter_unit(7), 8);
        assert_eq!(meter_unit(99), 16);
    }

    #[test]
    fn the_metronome_follows_a_tempo_change() {
        // 120 bpm for four beats, then 60: clicks at 0, 24000, .. 96000, then every 48000.
        let m = TempoMap::new(0, &[(0.0, 120.0, false), (4.0, 60.0, false)], &[]);
        let mut l = vec![0.0f32; 250_000];
        let mut r = vec![0.0f32; 250_000];
        let mut sounding = None;
        let mut at = 0u64;
        while (at as usize) < l.len() {
            let n = 128.min(l.len() - at as usize);
            let (a, b) = (at as usize, at as usize + n);
            sounding = metronome(&m, at, sounding, &mut l[a..b], &mut r[a..b]);
            at += n as u64;
        }
        // Each click starts with a zero sample (sin 0), so look for where sound begins after silence.
        let mut begins = Vec::new();
        let mut quiet = CLICK_LEN as usize;
        for (i, x) in l.iter().enumerate() {
            if x.abs() > 1e-9 {
                if quiet >= 1000 {
                    begins.push(i - 1);
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        assert_eq!(
            begins,
            vec![0, 24_000, 48_000, 72_000, 96_000, 144_000, 192_000, 240_000]
        );
    }

    /// A click (a 1 ms burst) at `bpm` with a little noise, `secs` long.
    fn clicks(bpm: f64, secs: f64, noise: f32) -> Vec<f32> {
        let n = (secs * 48_000.0) as usize;
        let period = 60.0 / bpm * 48_000.0;
        let mut seed = 0x1234_5678u32;
        (0..n)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let r = (seed as f32 / u32::MAX as f32 - 0.5) * noise;
                let k = (i as f64 / period).floor();
                let since = i as f64 - k * period;
                let click = if since < 48.0 {
                    (std::f64::consts::TAU * 2000.0 * since / 48_000.0).sin() as f32 * 0.8
                } else {
                    0.0
                };
                click + r
            })
            .collect()
    }

    fn follow(x: &[f32]) -> Option<(f64, f64)> {
        let mut o = Onsets::default();
        o.push(x);
        let mut hops = vec![0.0; ONSET_HOPS];
        let n = o.last(&mut hops);
        tempo_of_onsets(&hops[..n], ONSET_HOP as f64 / 48_000.0)
    }

    #[test]
    fn the_tempo_follower_locks_to_a_123_bpm_click_within_two_seconds() {
        let x = clicks(123.0, 2.0, 0.02);
        let (bpm, sure) = follow(&x).expect("a tempo");
        assert!((bpm - 123.0).abs() < 0.5, "{bpm}");
        assert!(sure > 0.5, "{sure}");
        // Other tempos, and longer listening.
        for t in [72.0, 96.0, 140.0, 174.0] {
            for secs in [2.5, 5.0] {
                let (bpm, _) = follow(&clicks(t, secs, 0.02)).unwrap();
                assert!((bpm - t).abs() < 0.8, "{t} after {secs} s: {bpm}");
            }
        }
    }

    #[test]
    fn the_tempo_follower_says_nothing_of_silence_or_too_little() {
        assert!(follow(&vec![0.0; 96_000]).is_none());
        assert!(follow(&clicks(120.0, 0.5, 0.0)).is_none());
        // Noise alone: no confident tempo.
        let noise = clicks(120.0, 3.0, 0.5)
            .iter()
            .enumerate()
            .map(|(i, x)| if i % 24_000 < 48 { 0.0 } else { *x })
            .collect::<Vec<_>>();
        if let Some((_, sure)) = follow(&noise) {
            assert!(sure < 0.3, "{sure}");
        }
        // The ring keeps the newest hops, oldest first.
        let mut o = Onsets::default();
        o.push(&vec![0.0; ONSET_HOP * (ONSET_HOPS + 10)]);
        let mut last = vec![1.0; 4];
        assert_eq!(o.last(&mut last), 4);
        assert!((o.seconds() - ONSET_HOPS as f64 * ONSET_HOP as f64 / 48_000.0).abs() < 1e-9);
        o.clear();
        assert_eq!(o.last(&mut last), 0);
    }
}
