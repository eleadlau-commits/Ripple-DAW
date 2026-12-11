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

/// How far a full pitch bend moves the built-in instruments, semitones (the MIDI default).
pub const BEND_RANGE: f32 = 2.0;
/// How far the mod wheel at the top sways the built-in instruments' pitch (vibrato), semitones.
pub const VIBRATO_DEPTH: f32 = 0.5;
/// The vibrato's rate, Hz.
pub const VIBRATO_HZ: f32 = 5.5;

/// A 14-bit pitch bend (0..16384, 8192 the centre) as -1..1: the top is a hair under 1, as
/// MIDI has one more step below the centre than above it.
pub fn bend_value(lsb: u8, msb: u8) -> f32 {
    let v = ((msb as i32 & 127) << 7) | (lsb as i32 & 127);
    (v - 8192) as f32 / 8192.0
}

/// The pitch, in semitones, of a bend (-1..1) plus the vibrato's sway at `phase` (cycles) for
/// a mod wheel at `depth` (0..1).
pub fn bend_semitones(bend: f32, depth: f32, phase: f32) -> f32 {
    let sway = if depth > 0.0 {
        depth.min(1.0) * VIBRATO_DEPTH * (phase * std::f32::consts::TAU).sin()
    } else {
        0.0
    };
    bend.clamp(-1.0, 1.0) * BEND_RANGE + sway
}

/// The frequency ratio of `semis` semitones.
pub fn semitone_ratio(semis: f32) -> f32 {
    if semis == 0.0 {
        1.0
    } else {
        (semis * (std::f32::consts::LN_2 / 12.0)).exp()
    }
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

/// Where the beats fall: a steady [`Grid`] or a [`TempoMap`]. The metronome asks it.
pub(crate) trait Beats {
    /// The first beat starting at or after frame `at`: its frame and its index from bar one.
    fn next_beat(&self, at: u64) -> (u64, i64);
    fn is_downbeat(&self, k: i64) -> bool;
}

impl Beats for Grid {
    fn next_beat(&self, at: u64) -> (u64, i64) {
        Grid::next_beat(self, at)
    }
    fn is_downbeat(&self, k: i64) -> bool {
        Grid::is_downbeat(self, k)
    }
}

/// Frames per minute.
const FPM: f64 = crate::SAMPLE_RATE as f64 * 60.0;

/// Frames from the start of a stretch of tempo to `x` beats into it, when the tempo starts at
/// `bpm` and changes by `k` bpm a beat (0: steady). A ramp's time is the integral of 60/bpm:
/// (60/k)·ln(bpm(x)/bpm).
pub fn ramp_frames(bpm: f64, k: f64, x: f64) -> f64 {
    if k.abs() < 1e-9 {
        return x * FPM / bpm;
    }
    let to = (bpm + k * x).max(1e-6);
    FPM / k * (to / bpm).ln()
}

/// The inverse of [`ramp_frames`]: beats into the stretch after `f` frames.
pub fn ramp_beats(bpm: f64, k: f64, f: f64) -> f64 {
    if k.abs() < 1e-9 {
        return f * bpm / FPM;
    }
    bpm / k * ((k * f / FPM).exp() - 1.0)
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

/// A time signature from bar `bar` (0 is bar one), which starts on `beat`: `beats` a bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meter {
    pub bar: i64,
    pub beat: f64,
    pub beats: u32,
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
    /// starts at the first point's tempo. `meters`: (bar, beats a bar), bar 0 being bar one;
    /// before the first, 4.
    pub fn new(offset: u64, points: &[(f64, f64, bool)], meters: &[(u32, u32)]) -> Self {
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
        let mut ms: Vec<(u32, u32)> = meters.to_vec();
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
            ms.insert(0, (0, 4));
        }
        let mut out: Vec<Meter> = Vec::with_capacity(ms.len());
        for (bar, beats) in ms {
            let beats = beats.clamp(1, 32);
            let beat = match out.last() {
                Some(m) => m.beat + (bar as i64 - m.bar) as f64 * m.beats as f64,
                None => 0.0,
            };
            out.push(Meter {
                bar: bar as i64,
                beat,
                beats,
            });
        }
        Self { segs, meters: out }
    }

    /// One steady tempo (what [`Grid`] does), as a map.
    pub fn steady(bpm: f64, beats: u32, offset: u64) -> Self {
        Self::new(offset, &[(0.0, bpm, false)], &[(0, beats)])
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
    fn meter_of(&self, beat: f64) -> &Meter {
        let i = self.meters.partition_point(|m| m.beat <= beat);
        &self.meters[i.saturating_sub(1)]
    }

    /// The bar `beat` is in: its index (0 is bar one), the beat it starts on, and its beats.
    pub fn bar_at(&self, beat: f64) -> (i64, f64, u32) {
        let m = self.meter_of(beat);
        let n = ((beat - m.beat) / m.beats as f64 + 1e-9).floor();
        (m.bar + n as i64, m.beat + n * m.beats as f64, m.beats)
    }
}

impl Beats for TempoMap {
    fn next_beat(&self, at: u64) -> (u64, i64) {
        let mut k = (self.beat_at(at as f64) - 1e-6).ceil() as i64;
        loop {
            let f = self.frame_at(k as f64).round();
            if f >= at as f64 {
                return (f.max(0.0) as u64, k);
            }
            k += 1;
        }
    }

    fn is_downbeat(&self, k: i64) -> bool {
        let (_, start, _) = self.bar_at(k as f64);
        (start - k as f64).abs() < 1e-6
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
            assert_eq!(Beats::next_beat(&m, at), g.next_beat(at), "at {at}");
        }
        for k in -5..9 {
            assert_eq!(Beats::is_downbeat(&m, k), g.is_downbeat(k));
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
        assert_eq!(m.bar_at(0.0), (0, 0.0, 4));
        assert_eq!(m.bar_at(7.5), (1, 4.0, 4));
        assert_eq!(m.bar_at(8.0), (2, 8.0, 3));
        assert_eq!(m.bar_at(11.0), (3, 11.0, 3));
        assert_eq!(m.bar_at(14.0), (4, 14.0, 7));
        assert_eq!(m.bar_at(21.0), (5, 21.0, 7));
        assert_eq!(m.bar_at(-1.0), (-1, -4.0, 4));
        let downs: Vec<i64> = (0..30).filter(|&k| Beats::is_downbeat(&m, k)).collect();
        assert_eq!(downs, vec![0, 4, 8, 11, 14, 21, 28]);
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
}
