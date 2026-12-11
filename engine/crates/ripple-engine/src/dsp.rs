//! The arithmetic of one block. Plain functions over slices, no state, no allocation.

use crate::Clip;

/// Left and right gains for a gain and a pan (-1..1), constant power: equal loudness as a
/// sound moves across, -3 dB each side at the centre.
pub fn pan_gains(gain: f32, pan: f32) -> [f32; 2] {
    let pan = pan.clamp(-1.0, 1.0);
    // Exact at the edges: cos(pi/2) in f32 is not quite zero, and a hard pan must be silent
    // on the other side.
    if pan == -1.0 {
        return [gain, 0.0];
    }
    if pan == 1.0 {
        return [0.0, gain];
    }
    let theta = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
    [gain * theta.cos(), gain * theta.sin()]
}

/// An envelope's value at `frame`: straight lines between its points (sorted by frame), the
/// first point's value before it and the last one's after. `None` with no points.
pub fn envelope_at(points: &[(u64, f32)], frame: u64) -> Option<f32> {
    let (first, last) = (points.first()?, points.last()?);
    if frame <= first.0 {
        return Some(first.1);
    }
    if frame >= last.0 {
        return Some(last.1);
    }
    // The first point past `frame`; there is one before it, since frame > first.0.
    let i = points.partition_point(|p| p.0 <= frame);
    let (a, b) = (points[i - 1], points[i]);
    let t = (frame - a.0) as f64 / (b.0 - a.0) as f64;
    Some(a.1 + (b.1 - a.1) * t as f32)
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
        let into = t - start;
        let g = gain_at(into);
        let s = (clip.offset + into) as usize;
        let o = (t - from) as usize;
        left[o] += src.left[s] * g;
        right[o] += src.right[s] * g;
    }
    if body_b > body_a {
        let g = clip.gain;
        let len = (body_b - body_a) as usize;
        let s = (clip.offset + body_a - start) as usize;
        let o = (body_a - from) as usize;
        scaled_add(&src.left[s..s + len], g, &mut left[o..o + len]);
        scaled_add(&src.right[s..s + len], g, &mut right[o..o + len]);
    }
    true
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
    let n = src_l.len();
    let step = [(to[0] - from[0]) / n as f32, (to[1] - from[1]) / n as f32];
    let mut peak = 0.0f32;
    for i in 0..n {
        let k = (i + 1) as f32;
        let l = src_l[i] * (from[0] + step[0] * k);
        let r = src_r[i] * (from[1] + step[1] * k);
        dst_l[i] += l;
        dst_r[i] += r;
        peak = peak.max(l.abs()).max(r.abs());
    }
    peak
}

/// Scales both channels by a gain ramping from `from` to `to`. Returns the left and right peaks.
pub(crate) fn ramp_in_place(left: &mut [f32], right: &mut [f32], from: f32, to: f32) -> [f32; 2] {
    let n = left.len();
    let step = (to - from) / n as f32;
    let mut peaks = [0.0f32; 2];
    for i in 0..n {
        let g = from + step * (i + 1) as f32;
        left[i] *= g;
        right[i] *= g;
        peaks[0] = peaks[0].max(left[i].abs());
        peaks[1] = peaks[1].max(right[i].abs());
    }
    peaks
}

/// Scales left and right by their own gains, each ramping from `from` to `to`. Returns the peak.
pub(crate) fn ramp_pair_in_place(
    left: &mut [f32],
    right: &mut [f32],
    from: [f32; 2],
    to: [f32; 2],
) -> f32 {
    let n = left.len();
    let step = [(to[0] - from[0]) / n as f32, (to[1] - from[1]) / n as f32];
    let mut peak = 0.0f32;
    for i in 0..n {
        let k = (i + 1) as f32;
        left[i] *= from[0] + step[0] * k;
        right[i] *= from[1] + step[1] * k;
        peak = peak.max(left[i].abs()).max(right[i].abs());
    }
    peak
}

/// The tempo grid, in frames.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Grid {
    /// Frames per beat.
    pub beat: f64,
    pub beats: u32,
    /// Where beat one of bar one falls.
    pub offset: f64,
}

impl Default for Grid {
    fn default() -> Self {
        Self::new(120.0, 4, 0)
    }
}

impl Grid {
    pub fn new(bpm: f32, beats: u32, offset: u64) -> Self {
        let bpm = (bpm as f64).clamp(20.0, 999.0);
        Self {
            beat: crate::SAMPLE_RATE as f64 * 60.0 / bpm,
            beats: beats.clamp(1, 32),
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

    /// The first beat starting at or after frame `at`: its frame and its index (beat 0 is bar
    /// one's first; beats before the offset have negative indexes).
    pub fn next_beat(&self, at: u64) -> (u64, i64) {
        let mut k = ((at as f64 - self.offset) / self.beat).ceil() as i64;
        loop {
            let f = (self.offset + k as f64 * self.beat).round();
            if f >= at as f64 {
                return (f as u64, k);
            }
            k += 1;
        }
    }

    pub fn is_downbeat(&self, k: i64) -> bool {
        k.rem_euclid(self.beats as i64) == 0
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
    grid: Grid,
    from: u64,
    mut sounding: Option<(u32, bool)>,
    left: &mut [f32],
    right: &mut [f32],
) -> Option<(u32, bool)> {
    let n = left.len();
    let (mut next, mut k) = grid.next_beat(from);
    for o in 0..n {
        if from + o as u64 == next {
            sounding = Some((0, grid.is_downbeat(k)));
            (next, k) = grid.next_beat(next + 1);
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

/// A delay of a whole number of frames, up to the room it was made with: plug-in delay
/// compensation. Changing the delay clears it.
#[derive(Debug, Clone)]
pub struct Delay {
    buf: [Box<[f32]>; 2],
    pos: usize,
    len: usize,
    /// Frames until what last went in has all come out: zero when it holds only silence.
    ring: usize,
    stale: bool,
}

impl Delay {
    pub fn new(room: usize) -> Self {
        Self {
            buf: [vec![0.0; room].into(), vec![0.0; room].into()],
            pos: 0,
            len: 0,
            ring: 0,
            stale: false,
        }
    }

    /// Sets the delay (clamped to the room); a change starts it from silence.
    pub fn set(&mut self, frames: usize) {
        let frames = frames.min(self.buf[0].len());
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

    /// Drops what it holds (cleared before it is next used).
    pub fn forget(&mut self) {
        self.stale = true;
        self.ring = 0;
    }

    /// Delays the block in place. `sound` false says the block is silence (to let the tail out).
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], sound: bool) {
        let len = self.len;
        if len == 0 {
            return;
        }
        let [bl, br] = &mut self.buf;
        let (bl, br) = (&mut bl[..len], &mut br[..len]);
        if self.stale {
            bl.fill(0.0);
            br.fill(0.0);
            self.pos = 0;
            self.stale = false;
        }
        // In runs up to the ring's end: each a swap of two slices (memory-speed), not a frame
        // at a time with a wrap test.
        let n = left.len().min(right.len());
        let (mut p, mut i) = (self.pos, 0);
        while i < n {
            let k = (len - p).min(n - i);
            left[i..i + k].swap_with_slice(&mut bl[p..p + k]);
            right[i..i + k].swap_with_slice(&mut br[p..p + k]);
            i += k;
            p += k;
            if p == len {
                p = 0;
            }
        }
        self.pos = p;
        self.ring = if sound {
            len
        } else {
            self.ring.saturating_sub(left.len())
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sample;
    use std::sync::Arc;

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
        d.set(1000);
        assert_eq!(d.len, 100);
        d.set(0);
        let (mut a, mut b) = ([7.0; 2], [7.0; 2]);
        d.process(&mut a, &mut b, true);
        assert_eq!(a, [7.0; 2], "no delay: untouched");
    }
}
