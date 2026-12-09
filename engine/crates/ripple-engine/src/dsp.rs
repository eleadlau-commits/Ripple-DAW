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
    let n = left.len() as u64;
    let a = from.max(clip.start);
    let b = (from + n).min(clip.end());
    if a >= b {
        return false;
    }
    let src = &clip.sample;
    let fade_in = clip.fade_in as u64;
    let fade_out = clip.fade_out as u64;
    for t in a..b {
        let into = t - clip.start; // frames into the clip
        let mut g = clip.gain;
        if into < fade_in {
            g *= into as f32 / fade_in as f32;
        }
        let left_over = clip.len - into;
        if left_over < fade_out {
            g *= left_over as f32 / fade_out as f32;
        }
        let s = (clip.offset + into) as usize;
        let o = (t - from) as usize;
        left[o] += src.left[s] * g;
        right[o] += src.right[s] * g;
    }
    true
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
