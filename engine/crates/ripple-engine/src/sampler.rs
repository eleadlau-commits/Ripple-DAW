//! Ripple's sample instruments: the **Sampler** (one sample played across the keyboard around a
//! root key, like Ableton's Simpler) and the **Drum Rack** (sixteen pads on notes 36–51, each
//! its own sample, mixed into the track).
//!
//! Both play from [`Sample`]s shared by `Arc` (the engine hands a replaced one back to be freed)
//! and have sixteen voices made up front; a seventeenth note takes the oldest. Pitch is the
//! playback rate, read between frames with a four-point Hermite curve.

use crate::synth::{Adsr, Env, Rates, Stage};
use crate::{Sample, SAMPLE_RATE};
use std::sync::Arc;

const FS: f32 = SAMPLE_RATE as f32;
/// Voices per instrument (the whole rack shares them).
pub const VOICES: usize = 16;
/// Pads in a Drum Rack, on notes [`FIRST_PAD`]..[`FIRST_PAD`] + 16.
pub const PADS: usize = 16;
/// The note of the first pad (C1 in Ableton's naming).
pub const FIRST_PAD: u8 = 36;
/// Filter coefficients are worked out once per this many frames.
const CONTROL: usize = 16;
/// How fast a choked voice fades: about 5 ms to -80 dB.
const CHOKE_POLE: f32 = 0.9622;

/// Which built-in instrument plays an instrument track's notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Synth,
    Sampler,
    Drums,
}

impl Kind {
    /// 0 synth, 1 sampler, 2 drums (the code across the engine's boundaries).
    pub fn from_index(i: u32) -> Kind {
        match i {
            1 => Kind::Sampler,
            2 => Kind::Drums,
            _ => Kind::Synth,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterKind {
    #[default]
    Off,
    LowPass,
    HighPass,
}

impl FilterKind {
    /// 0 off, 1 low-pass, 2 high-pass.
    pub fn from_index(i: u32) -> FilterKind {
        match i {
            1 => FilterKind::LowPass,
            2 => FilterKind::HighPass,
            _ => FilterKind::Off,
        }
    }
}

/// The Sampler's settings. Positions are shares of the sample (0..1), so they hold whatever
/// sample is loaded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SamplerSettings {
    /// The note that plays the sample at its own pitch.
    pub root: u8,
    /// Semitones, then cents, on top.
    pub transpose: f32,
    pub fine: f32,
    pub start: f32,
    pub end: f32,
    /// Loops between `loop_start` and `loop_end` while the note is held (gate mode only).
    pub loop_on: bool,
    pub loop_start: f32,
    pub loop_end: f32,
    /// One-shot: plays to the end whatever the note-off. Otherwise (gate) a note-off releases.
    pub one_shot: bool,
    pub amp: Adsr,
    /// How much velocity sets the volume, 0 (none) to 1 (all).
    pub velocity: f32,
    pub filter: FilterKind,
    pub cutoff: f32,
    /// 0..1; near 1 it rings.
    pub resonance: f32,
    /// How far the filter envelope moves the cutoff, in octaves (may be negative).
    pub filter_env: f32,
    pub filter_adsr: Adsr,
    pub gain_db: f32,
    /// -1..1.
    pub pan: f32,
}

impl Default for SamplerSettings {
    fn default() -> Self {
        Self {
            root: 60,
            transpose: 0.0,
            fine: 0.0,
            start: 0.0,
            end: 1.0,
            loop_on: false,
            loop_start: 0.0,
            loop_end: 1.0,
            one_shot: false,
            amp: Adsr {
                attack_ms: 1.0,
                decay_ms: 500.0,
                sustain: 1.0,
                release_ms: 200.0,
            },
            velocity: 0.6,
            filter: FilterKind::Off,
            cutoff: 8000.0,
            resonance: 0.2,
            filter_env: 0.0,
            filter_adsr: Adsr {
                attack_ms: 1.0,
                decay_ms: 400.0,
                sustain: 0.0,
                release_ms: 300.0,
            },
            gain_db: 0.0,
            pan: 0.0,
        }
    }
}

/// One Drum Rack pad's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PadSettings {
    pub gain_db: f32,
    /// -1..1.
    pub pan: f32,
    /// Semitones (fractions are cents).
    pub tune: f32,
    pub amp: Adsr,
    /// One-shot (the default): plays to the end whatever the note-off.
    pub one_shot: bool,
    /// Pads in the same group (1..=16) cut each other off, like an open and a closed hi-hat;
    /// 0 for none.
    pub choke: u8,
    /// How much velocity sets the volume, 0..1.
    pub velocity: f32,
    pub start: f32,
    pub end: f32,
}

impl Default for PadSettings {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            pan: 0.0,
            tune: 0.0,
            amp: Adsr {
                attack_ms: 0.1,
                decay_ms: 1000.0,
                sustain: 1.0,
                release_ms: 60.0,
            },
            one_shot: true,
            choke: 0,
            velocity: 0.6,
            start: 0.0,
            end: 1.0,
        }
    }
}

// ---- The arithmetic ----

/// The playback rate that sounds `note` from a sample recorded at `root`, moved `semis`
/// semitones more (transpose plus fine tune).
pub fn playback_rate(note: u8, root: u8, semis: f32) -> f64 {
    2f64.powf((note as f64 - root as f64 + semis as f64) / 12.0)
}

/// Four-point, third-order Hermite: the value `t` (0..1) of the way from `x0` to `x1`, with
/// `xm1` and `x2` either side.
#[inline]
pub fn hermite(xm1: f32, x0: f32, x1: f32, x2: f32, t: f32) -> f32 {
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * t + c2) * t + c1) * t + x0
}

/// A position that ran past a loop's end, brought back inside `start..end` (frames).
#[inline]
pub fn wrap(pos: f64, start: f64, end: f64) -> f64 {
    let len = end - start;
    if pos < end || len <= 0.0 {
        return pos;
    }
    start + (pos - start) % len
}

/// The frames `start..end` cover of a `frames`-long sample, from shares of it (0..1): never
/// backwards, and at least one frame when the sample has any.
pub fn span(start: f32, end: f32, frames: usize) -> (f64, f64) {
    let n = frames as f64;
    let a = (start.clamp(0.0, 1.0) as f64 * n)
        .floor()
        .min((n - 1.0).max(0.0));
    let b = (end.clamp(0.0, 1.0) as f64 * n)
        .ceil()
        .clamp(a + 1.0, n.max(1.0));
    (a, b)
}

/// The pad a note plays, if any.
pub fn pad_of(note: u8) -> Option<usize> {
    note.checked_sub(FIRST_PAD)
        .map(usize::from)
        .filter(|&p| p < PADS)
}

/// The gain a note at `velocity` (0..1) plays at, when `amount` (0..1) of the volume follows it.
#[inline]
pub fn velocity_gain(velocity: f32, amount: f32) -> f32 {
    let a = amount.clamp(0.0, 1.0);
    1.0 - a + a * velocity.clamp(0.0, 1.0)
}

// ---- Voices ----

/// What a voice needs from its settings and sample, worked out when either changes.
#[derive(Debug, Clone, Copy)]
struct Zone {
    start: f64,
    end: f64,
    /// Looping frames, when it loops.
    looping: Option<(f64, f64)>,
    one_shot: bool,
    amp: Rates,
    filt: Rates,
    filter: FilterKind,
    cutoff_ln: f32,
    /// The filter's damping (2 - 2 * resonance).
    damping: f32,
    filter_env: f32,
    /// Semitones on top of the note (sampler) or the pitch (pads).
    semis: f32,
    /// The note that plays at the sample's own speed; `None` for pads (they don't follow the
    /// keyboard).
    root: Option<u8>,
    gain: [f32; 2],
    velocity: f32,
    /// Its choke group (pads), 0 for none.
    choke: u8,
}

impl Zone {
    const EMPTY: Zone = Zone {
        start: 0.0,
        end: 0.0,
        looping: None,
        one_shot: true,
        amp: Rates {
            attack: 1.0,
            decay: 0.0,
            release: 0.0,
            sustain: 1.0,
        },
        filt: Rates {
            attack: 1.0,
            decay: 0.0,
            release: 0.0,
            sustain: 0.0,
        },
        filter: FilterKind::Off,
        cutoff_ln: 0.0,
        damping: 2.0,
        filter_env: 0.0,
        semis: 0.0,
        root: None,
        gain: [0.0; 2],
        velocity: 0.0,
        choke: 0,
    };

    fn sampler(s: &SamplerSettings, frames: usize) -> Zone {
        let (start, end) = span(s.start, s.end, frames);
        let looping = (s.loop_on && !s.one_shot).then(|| {
            let (a, b) = span(s.loop_start, s.loop_end, frames);
            // Inside the played part, and at least a few frames long.
            let a = a.clamp(start, (end - 2.0).max(start));
            (a, b.clamp(a + 2.0, end.max(a + 2.0)))
        });
        Zone {
            start,
            end,
            looping,
            one_shot: s.one_shot,
            amp: Rates::of(&s.amp),
            filt: Rates::of(&s.filter_adsr),
            filter: s.filter,
            cutoff_ln: s.cutoff.clamp(20.0, 20_000.0).ln(),
            damping: 2.0 - 2.0 * s.resonance.clamp(0.0, 0.98),
            filter_env: s.filter_env,
            semis: s.transpose + s.fine / 100.0,
            root: Some(s.root.min(127)),
            gain: crate::pan_gains(crate::fx::db_to_gain(s.gain_db), s.pan),
            velocity: s.velocity,
            choke: 0,
        }
    }

    fn pad(p: &PadSettings, frames: usize) -> Zone {
        let (start, end) = span(p.start, p.end, frames);
        Zone {
            start,
            end,
            looping: None,
            one_shot: p.one_shot,
            amp: Rates::of(&p.amp),
            semis: p.tune,
            root: None,
            gain: crate::pan_gains(crate::fx::db_to_gain(p.gain_db), p.pan),
            velocity: p.velocity,
            choke: p.choke.min(16),
            ..Zone::EMPTY
        }
    }

    fn rate(&self, note: u8) -> f64 {
        match self.root {
            Some(root) => playback_rate(note, root, self.semis),
            None => 2f64.powf(self.semis as f64 / 12.0),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    /// Which pad (0 in the Sampler).
    pad: u8,
    note: u8,
    gate: bool,
    age: u64,
    /// Where in the sample, frames.
    pos: f64,
    /// Velocity gain.
    level: f32,
    amp: Env,
    filt: Env,
    /// Filter states, two per channel.
    ic: [f32; 4],
    /// Below 1 while it is being choked away.
    fade: f32,
}

impl Voice {
    const IDLE: Voice = Voice {
        pad: 0,
        note: 0,
        gate: false,
        age: 0,
        pos: 0.0,
        level: 0.0,
        amp: Env::IDLE,
        filt: Env::IDLE,
        ic: [0.0; 4],
        fade: 1.0,
    };

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }

    fn start(&mut self, pad: u8, note: u8, velocity: f32, age: u64, z: &Zone) {
        *self = Voice {
            pad,
            note,
            gate: true,
            age,
            pos: z.start,
            level: velocity_gain(velocity, z.velocity),
            amp: Env {
                stage: Stage::Attack,
                level: 0.0,
            },
            filt: Env {
                stage: Stage::Attack,
                level: 0.0,
            },
            ic: [0.0; 4],
            fade: 1.0,
        };
    }

    fn release(&mut self) {
        self.gate = false;
        if self.active() {
            self.amp.stage = Stage::Release;
            self.filt.stage = Stage::Release;
        }
    }

    /// Starts a quick fade (a choke).
    fn choke(&mut self) {
        self.gate = false;
        self.fade = self.fade.min(0.999);
    }
}

/// The voice to start a note on: a free one, else the oldest.
fn free_voice(voices: &[Voice; VOICES]) -> usize {
    voices.iter().position(|v| !v.active()).unwrap_or_else(|| {
        voices
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.age)
            .map_or(0, |(i, _)| i)
    })
}

/// The sample index `j` reads, kept inside the sample and wrapped round the loop.
#[inline]
fn index(j: isize, looping: Option<(usize, usize)>, len: usize) -> usize {
    let mut j = j.max(0) as usize;
    if let Some((a, b)) = looping {
        if j >= b && b > a {
            j = a + (j - b) % (b - a);
        }
    }
    j.min(len - 1)
}

/// Adds `left.len()` frames read from `sl`/`sr` from `pos` on, `rate` frames a frame, scaled by
/// `gain(frame)`, into `left` and `right`; returns where it got to. Every frame read must lie
/// inside the sample (the caller works out how far that holds).
#[inline(always)]
fn read_run(
    sl: &[f32],
    sr: &[f32],
    mut pos: f64,
    rate: f64,
    left: &mut [f32],
    right: &mut [f32],
    mut gain: impl FnMut(usize) -> [f32; 2],
) -> f64 {
    // Whole frames and the fraction stepped apart: no float-to-integer conversion a frame.
    let mut at = pos as usize;
    let mut t = (pos - at as f64) as f32;
    let step = rate as usize;
    let dt = (rate - step as f64) as f32;
    for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
        let g = gain(i);
        let (a, b) = (&sl[at - 1..at + 3], &sr[at - 1..at + 3]);
        *l += hermite(a[0], a[1], a[2], a[3], t) * g[0];
        *r += hermite(b[0], b[1], b[2], b[3], t) * g[1];
        t += dt;
        at += step;
        if t >= 1.0 {
            t -= 1.0;
            at += 1;
        }
    }
    pos = at as f64 + t as f64;
    pos
}

/// Adds one voice into `left` and `right`, `rate` frames of the sample per frame.
fn render(v: &mut Voice, z: &Zone, s: &Sample, rate: f64, left: &mut [f32], right: &mut [f32]) {
    let (sl, sr) = (&s.left[..], &s.right[..]);
    let len = sl.len().min(sr.len());
    if len < 1 || z.end <= z.start {
        *v = Voice::IDLE;
        return;
    }
    let end = z.end.min(len as f64);
    let loop_frames = z.looping.map(|(a, b)| (a as usize, (b as usize).min(len)));
    // Frames read straight from the sample below this (the loop's end, or the sample's).
    let limit = loop_frames.map_or(len, |(_, b)| b);
    let k = z.damping;
    let gain = [z.gain[0] * v.level, z.gain[1] * v.level];
    let filtered = z.filter != FilterKind::Off;
    let base = z.cutoff_ln;
    let n = left.len();
    let mut i = 0;
    while i < n {
        let stop = (i + CONTROL).min(n);
        let (mut a1, mut a2, mut a3) = (0.0, 0.0, 0.0);
        if filtered {
            let fc = (base + z.filter_env * v.filt.level * std::f32::consts::LN_2)
                .exp()
                .clamp(20.0, FS * 0.45);
            let g = (std::f32::consts::PI * fc / FS).tan();
            a1 = 1.0 / (1.0 + g * (g + k));
            a2 = g * a1;
            a3 = g * a2;
        }
        let mut j = i;
        while j < stop {
            // The common case, in a tight loop: unfiltered, not choked, and far enough from the
            // sample's (or the loop's) end that four frames can be read straight and nothing
            // ends or wraps.
            if !filtered && v.fade == 1.0 && v.pos >= 1.0 {
                // A frame of slack below the last straight read: the run steps its fraction in
                // f32, which may land a hair later than f64 would.
                let bound = ((limit as f64) - 3.0).min(end);
                let run = (((bound - v.pos) / rate).ceil().max(0.0) as usize).min(stop - j);
                if run > 0 {
                    let (l, r) = (&mut left[j..j + run], &mut right[j..j + run]);
                    v.pos = if v.amp.stage == Stage::Sustain {
                        // Held at its sustain level: no envelope to step.
                        let g = [gain[0] * v.amp.level, gain[1] * v.amp.level];
                        read_run(sl, sr, v.pos, rate, l, r, |_| g)
                    } else {
                        let (env, rates) = (&mut v.amp, &z.amp);
                        read_run(sl, sr, v.pos, rate, l, r, |_| {
                            let a = env.next(rates);
                            [gain[0] * a, gain[1] * a]
                        })
                    };
                    j += run;
                    if !v.active() || (v.amp.stage == Stage::Sustain && z.amp.sustain <= 0.0) {
                        *v = Voice::IDLE;
                        return;
                    }
                    continue;
                }
            }
            let amp = v.amp.next(&z.amp);
            let at = v.pos as usize;
            let t = (v.pos - at as f64) as f32;
            let (mut x0, mut x1) = if at >= 1 && at + 2 < limit {
                // One bounds check for each side's four frames.
                let (a, b) = (&sl[at - 1..at + 3], &sr[at - 1..at + 3]);
                (
                    hermite(a[0], a[1], a[2], a[3], t),
                    hermite(b[0], b[1], b[2], b[3], t),
                )
            } else {
                let p = |d: isize| index(at as isize + d, loop_frames, len);
                let (q0, q1, q2, q3) = (p(-1), p(0), p(1), p(2));
                (
                    hermite(sl[q0], sl[q1], sl[q2], sl[q3], t),
                    hermite(sr[q0], sr[q1], sr[q2], sr[q3], t),
                )
            };
            if filtered {
                v.filt.next(&z.filt);
                let hp = z.filter == FilterKind::HighPass;
                for (c, x) in [&mut x0, &mut x1].into_iter().enumerate() {
                    let (s1, s2) = (v.ic[2 * c], v.ic[2 * c + 1]);
                    let v3 = *x - s2;
                    let v1 = a1 * s1 + a2 * v3;
                    let v2 = s2 + a2 * s1 + a3 * v3;
                    v.ic[2 * c] = 2.0 * v1 - s1;
                    v.ic[2 * c + 1] = 2.0 * v2 - s2;
                    *x = if hp { *x - k * v1 - v2 } else { v2 };
                }
            }
            let g = amp * v.fade;
            left[j] += x0 * g * gain[0];
            right[j] += x1 * g * gain[1];
            v.pos += rate;
            if let Some((a, b)) = z.looping {
                if v.pos >= b {
                    v.pos = wrap(v.pos, a, b);
                }
            } else if v.pos >= end {
                *v = Voice::IDLE;
                return;
            }
            if v.fade < 1.0 {
                v.fade *= CHOKE_POLE;
                if v.fade < 1e-4 {
                    *v = Voice::IDLE;
                    return;
                }
            }
            // Released and gone, or decayed to a silent sustain.
            if !v.active() || (v.amp.stage == Stage::Sustain && z.amp.sustain <= 0.0) {
                *v = Voice::IDLE;
                return;
            }
            j += 1;
        }
        i = stop;
    }
    if !v.ic.iter().all(|x| x.is_finite()) {
        *v = Voice::IDLE;
    }
}

// ---- The Sampler ----

/// One sample across the keyboard, for one track.
#[derive(Debug, Clone)]
pub struct Sampler {
    settings: SamplerSettings,
    sample: Option<Arc<Sample>>,
    zone: Zone,
    voices: [Voice; VOICES],
    clock: u64,
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            settings: SamplerSettings::default(),
            sample: None,
            zone: Zone::EMPTY,
            voices: [Voice::IDLE; VOICES],
            clock: 0,
        }
    }
}

impl Sampler {
    pub fn set(&mut self, s: &SamplerSettings) {
        self.settings = *s;
        self.prepare();
    }

    pub fn settings(&self) -> &SamplerSettings {
        &self.settings
    }

    /// Loads a sample (or none), handing back the one it held. Sounding notes stop.
    pub fn set_sample(&mut self, sample: Option<Arc<Sample>>) -> Option<Arc<Sample>> {
        self.voices = [Voice::IDLE; VOICES];
        let old = std::mem::replace(&mut self.sample, sample);
        self.prepare();
        old
    }

    fn prepare(&mut self) {
        let frames = self.sample.as_ref().map_or(0, |s| s.frames() as usize);
        self.zone = Zone::sampler(&self.settings, frames);
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        if self.sample.is_none() {
            return;
        }
        // The same note again lets its last one go (it rings out under the new one).
        for v in self.voices.iter_mut() {
            if v.gate && v.note == note {
                v.release();
            }
        }
        self.clock += 1;
        let i = free_voice(&self.voices);
        self.voices[i].start(0, note, velocity, self.clock, &self.zone);
    }

    pub fn note_off(&mut self, note: u8) {
        if self.zone.one_shot {
            for v in self.voices.iter_mut().filter(|v| v.note == note) {
                v.gate = false;
            }
            return;
        }
        for v in self.voices.iter_mut() {
            if v.gate && v.note == note {
                v.release();
            }
        }
    }

    /// Lets every held note go (stop, seek, a loop's wrap); one-shots play on.
    pub fn release_all(&mut self) {
        let one_shot = self.zone.one_shot;
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            if one_shot {
                v.gate = false;
            } else {
                v.release();
            }
        }
    }

    /// Adds the voices into `left` and `right`. Returns whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let Some(s) = &self.sample else {
            return false;
        };
        let mut any = false;
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            any = true;
            let rate = self.zone.rate(v.note);
            render(v, &self.zone, s, rate, left, right);
        }
        any
    }
}

// ---- The Drum Rack ----

/// Sixteen pads of samples, for one track.
#[derive(Debug, Clone)]
pub struct DrumRack {
    pads: [PadSettings; PADS],
    samples: [Option<Arc<Sample>>; PADS],
    zones: [Zone; PADS],
    voices: [Voice; VOICES],
    clock: u64,
    /// Pads started since [`DrumRack::take_hits`], one bit each.
    hits: u32,
}

impl Default for DrumRack {
    fn default() -> Self {
        Self {
            pads: [PadSettings::default(); PADS],
            samples: Default::default(),
            zones: [Zone::EMPTY; PADS],
            voices: [Voice::IDLE; VOICES],
            clock: 0,
            hits: 0,
        }
    }
}

impl DrumRack {
    /// Sets a pad's settings; false if there is no such pad.
    pub fn set_pad(&mut self, pad: usize, p: &PadSettings) -> bool {
        if pad >= PADS {
            return false;
        }
        self.pads[pad] = *p;
        self.prepare(pad);
        true
    }

    pub fn pad(&self, pad: usize) -> Option<&PadSettings> {
        self.pads.get(pad)
    }

    /// Loads a pad's sample (or none), handing back the one it held, or the new one if there
    /// is no such pad (`Err`). The pad's sounding hits stop.
    pub fn set_sample(
        &mut self,
        pad: usize,
        sample: Option<Arc<Sample>>,
    ) -> Result<Option<Arc<Sample>>, Option<Arc<Sample>>> {
        if pad >= PADS {
            return Err(sample);
        }
        for v in self.voices.iter_mut().filter(|v| v.pad as usize == pad) {
            *v = Voice::IDLE;
        }
        let old = std::mem::replace(&mut self.samples[pad], sample);
        self.prepare(pad);
        Ok(old)
    }

    fn prepare(&mut self, pad: usize) {
        let frames = self.samples[pad]
            .as_ref()
            .map_or(0, |s| s.frames() as usize);
        self.zones[pad] = Zone::pad(&self.pads[pad], frames);
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    /// The pads hit since the last call, one bit each (bit 0 the first pad), and forgets them.
    pub fn take_hits(&mut self) -> u32 {
        std::mem::take(&mut self.hits)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        let Some(pad) = pad_of(note) else { return };
        if self.samples[pad].is_none() {
            return;
        }
        self.hits |= 1 << pad;
        // Its choke group falls silent: the other pads in it are cut off.
        let group = self.zones[pad].choke;
        if group > 0 {
            for v in self.voices.iter_mut().filter(|v| v.active()) {
                let p = v.pad as usize;
                if p != pad && self.zones[p].choke == group {
                    v.choke();
                }
            }
        }
        self.clock += 1;
        let i = free_voice(&self.voices);
        let z = self.zones[pad];
        self.voices[i].start(pad as u8, note, velocity, self.clock, &z);
    }

    pub fn note_off(&mut self, note: u8) {
        let Some(pad) = pad_of(note) else { return };
        let one_shot = self.zones[pad].one_shot;
        for v in self.voices.iter_mut() {
            if v.gate && v.pad as usize == pad {
                if one_shot {
                    v.gate = false;
                } else {
                    v.release();
                }
            }
        }
    }

    /// Lets every held note go; one-shot pads play on.
    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            if self.zones[v.pad as usize].one_shot {
                v.gate = false;
            } else {
                v.release();
            }
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let mut any = false;
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            let p = v.pad as usize;
            let Some(s) = &self.samples[p] else {
                *v = Voice::IDLE;
                continue;
            };
            any = true;
            let z = &self.zones[p];
            render(v, z, s, z.rate(v.note), left, right);
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sine at `hz`, `frames` long, on both sides.
    fn sine(hz: f32, frames: usize) -> Arc<Sample> {
        let x: Vec<f32> = (0..frames)
            .map(|i| (i as f32 * hz / FS * std::f32::consts::TAU).sin() * 0.5)
            .collect();
        Arc::new(Sample::new(x.clone(), x))
    }

    fn pitch(x: &[f32]) -> f32 {
        let crossings = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f32 * FS / x.len() as f32
    }

    fn run(f: &mut impl FnMut(&mut [f32], &mut [f32]) -> bool, frames: usize) -> Vec<f32> {
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            f(a, b);
        }
        l
    }

    #[test]
    fn rate_follows_the_keyboard() {
        assert!((playback_rate(60, 60, 0.0) - 1.0).abs() < 1e-12);
        assert!((playback_rate(72, 60, 0.0) - 2.0).abs() < 1e-12);
        assert!((playback_rate(48, 60, 0.0) - 0.5).abs() < 1e-12);
        // Transpose and fine tune add up: +7 st and +500 ct is an octave.
        assert!((playback_rate(60, 60, 7.0 + 5.0) - 2.0).abs() < 1e-12);
        assert!((playback_rate(61, 60, -1.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn hermite_meets_its_points_and_follows_a_line() {
        assert_eq!(hermite(0.0, 1.0, 2.0, 3.0, 0.0), 1.0);
        assert!((hermite(0.0, 1.0, 2.0, 3.0, 1.0) - 2.0).abs() < 1e-6);
        assert!((hermite(0.0, 1.0, 2.0, 3.0, 0.25) - 1.25).abs() < 1e-6);
        // A parabola is exact too (third order).
        let f = |x: f32| x * x;
        assert!((hermite(f(-1.0), f(0.0), f(1.0), f(2.0), 0.5) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn a_loop_wraps_back_inside_itself() {
        assert_eq!(wrap(50.0, 10.0, 100.0), 50.0);
        assert_eq!(wrap(100.0, 10.0, 100.0), 10.0);
        assert_eq!(wrap(105.5, 10.0, 100.0), 15.5);
        // Past it by more than a loop's length (a very high note on a short loop).
        assert_eq!(wrap(290.0, 10.0, 100.0), 20.0);
        assert_eq!(wrap(5.0, 10.0, 10.0), 5.0, "an empty loop leaves it");
    }

    #[test]
    fn spans_stay_inside_the_sample() {
        assert_eq!(span(0.0, 1.0, 1000), (0.0, 1000.0));
        assert_eq!(span(0.25, 0.5, 1000), (250.0, 500.0));
        assert_eq!(span(0.8, 0.2, 1000), (800.0, 801.0), "never backwards");
        assert_eq!(span(-1.0, 2.0, 10), (0.0, 10.0));
        assert_eq!(span(0.0, 1.0, 0), (0.0, 1.0));
    }

    #[test]
    fn pads_sit_on_notes_36_to_51() {
        assert_eq!(pad_of(35), None);
        assert_eq!(pad_of(36), Some(0));
        assert_eq!(pad_of(51), Some(15));
        assert_eq!(pad_of(52), None);
        assert_eq!(velocity_gain(0.5, 0.0), 1.0);
        assert_eq!(velocity_gain(0.5, 1.0), 0.5);
    }

    #[test]
    fn the_sampler_plays_at_the_pitch_of_the_key() {
        let mut s = Sampler::default();
        s.set_sample(Some(sine(440.0, 96_000)));
        s.set(&SamplerSettings {
            root: 69,
            ..Default::default()
        });
        for (note, hz) in [(69, 440.0), (81, 880.0), (57, 220.0)] {
            s.note_on(note, 1.0);
            let out = run(&mut |l, r| s.process(l, r), 24_000);
            let p = pitch(&out[2400..]);
            assert!((p - hz).abs() < hz * 0.01 + 3.0, "note {note}: {p} Hz");
            s.note_off(note);
            run(&mut |l, r| s.process(l, r), 24_000);
            assert!(!s.active());
        }
        // Transpose moves it too.
        s.set(&SamplerSettings {
            root: 69,
            transpose: 12.0,
            ..Default::default()
        });
        s.note_on(69, 1.0);
        let out = run(&mut |l, r| s.process(l, r), 24_000);
        assert!((pitch(&out[2400..]) - 880.0).abs() < 9.0);
    }

    #[test]
    fn without_a_loop_it_stops_at_the_end_and_a_loop_keeps_it_going() {
        let mut s = Sampler::default();
        s.set_sample(Some(sine(440.0, 4800)));
        s.set(&SamplerSettings {
            root: 60,
            ..Default::default()
        });
        s.note_on(60, 1.0);
        let out = run(&mut |l, r| s.process(l, r), 9600);
        assert!(out[1000..4700].iter().any(|x| x.abs() > 0.3));
        assert!(out[4801..].iter().all(|x| *x == 0.0), "ended at its end");
        assert!(!s.active());

        s.set(&SamplerSettings {
            root: 60,
            loop_on: true,
            loop_start: 0.5,
            loop_end: 1.0,
            ..Default::default()
        });
        s.note_on(60, 1.0);
        let out = run(&mut |l, r| s.process(l, r), 48_000);
        assert!(s.active(), "held, it loops");
        assert!(out[40_000..].iter().any(|x| x.abs() > 0.3));
        // The loop is a whole number of the sine's cycles here: it plays on at the same pitch.
        assert!((pitch(&out[10_000..]) - 440.0).abs() < 5.0);
        s.note_off(60);
        run(&mut |l, r| s.process(l, r), 48_000);
        assert!(!s.active(), "released, it dies away");
    }

    #[test]
    fn one_shot_ignores_the_note_off_and_start_end_trim_it() {
        let mut s = Sampler::default();
        s.set_sample(Some(sine(440.0, 48_000)));
        s.set(&SamplerSettings {
            one_shot: true,
            start: 0.5,
            end: 0.75,
            ..Default::default()
        });
        s.note_on(60, 1.0);
        s.note_off(60);
        let out = run(&mut |l, r| s.process(l, r), 24_000);
        assert!(out[1000..11_000].iter().any(|x| x.abs() > 0.3), "plays on");
        assert!(out[12_100..].iter().all(|x| *x == 0.0), "a quarter of it");
    }

    #[test]
    fn the_filter_darkens_and_brightens() {
        let energy = |filter: FilterKind| {
            let mut x = 0x1234_5678u32;
            let noise: Vec<f32> = (0..48_000)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as f32 / u32::MAX as f32 - 0.5
                })
                .collect();
            let mut s = Sampler::default();
            s.set_sample(Some(Arc::new(Sample::new(noise.clone(), noise))));
            s.set(&SamplerSettings {
                filter,
                cutoff: 400.0,
                resonance: 0.0,
                ..Default::default()
            });
            s.note_on(60, 1.0);
            let out = run(&mut |l, r| s.process(l, r), 24_000);
            let hi: f32 = out.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            let all: f32 = out.iter().map(|x| x * x).sum();
            (hi, all)
        };
        let (off_hi, off_all) = energy(FilterKind::Off);
        let (lp_hi, _) = energy(FilterKind::LowPass);
        let (_, hp_all) = energy(FilterKind::HighPass);
        assert!(lp_hi < off_hi * 0.05, "low-pass takes the top off");
        assert!(
            hp_all < off_all && hp_all > off_all * 0.5,
            "high-pass takes a little"
        );
    }

    #[test]
    fn sixteen_voices_then_the_oldest_is_stolen() {
        let mut s = Sampler::default();
        s.set_sample(Some(sine(100.0, 48_000)));
        for n in 0..VOICES as u8 {
            s.note_on(40 + n, 0.8);
        }
        assert_eq!(s.voices.iter().filter(|v| v.active()).count(), VOICES);
        s.note_on(100, 0.8);
        assert!(s.voices.iter().any(|v| v.note == 100));
        assert!(!s.voices.iter().any(|v| v.note == 40), "the oldest went");
        assert!(s.voices.iter().any(|v| v.note == 41));
        // With no sample nothing starts.
        let mut e = Sampler::default();
        e.note_on(60, 1.0);
        assert!(!e.active());
    }

    fn rack() -> DrumRack {
        let mut d = DrumRack::default();
        for p in 0..4 {
            d.set_sample(p, Some(sine(200.0 + p as f32 * 100.0, 48_000)))
                .unwrap();
        }
        d
    }

    #[test]
    fn a_choke_group_cuts_the_others_off() {
        let mut d = rack();
        // Pads 2 and 3 are a closed and an open hi-hat in group 1.
        for p in [2, 3] {
            d.set_pad(
                p,
                &PadSettings {
                    choke: 1,
                    ..Default::default()
                },
            );
        }
        d.note_on(FIRST_PAD + 3, 1.0); // open
        d.note_on(FIRST_PAD, 1.0); // a kick, in no group
        run(&mut |l, r| d.process(l, r), 1024);
        d.note_on(FIRST_PAD + 2, 1.0); // closed: chokes the open one
        run(&mut |l, r| d.process(l, r), 2048); // the choke takes about 5 ms
        let sounding: Vec<usize> = d
            .voices
            .iter()
            .filter(|v| v.active())
            .map(|v| v.pad as usize)
            .collect();
        assert!(!sounding.contains(&3), "the open hi-hat was choked");
        assert!(sounding.contains(&2) && sounding.contains(&0));
        assert_eq!(d.take_hits(), 0b1101);
        assert_eq!(d.take_hits(), 0);
    }

    #[test]
    fn pads_are_one_shot_by_default_tune_and_sit_in_the_stereo_field() {
        let mut d = rack();
        d.note_on(FIRST_PAD, 1.0);
        d.note_off(FIRST_PAD);
        d.release_all();
        let out = run(&mut |l, r| d.process(l, r), 24_000);
        assert!(out[20_000..].iter().any(|x| x.abs() > 0.3), "plays on");
        assert!((pitch(&out[1000..]) - 200.0).abs() < 3.0);

        // An octave up, hard right.
        let mut d = rack();
        d.set_pad(
            0,
            &PadSettings {
                tune: 12.0,
                pan: 1.0,
                ..Default::default()
            },
        );
        d.note_on(FIRST_PAD, 1.0);
        let mut l = vec![0.0; 12_000];
        let mut r = vec![0.0; 12_000];
        d.process(&mut l, &mut r);
        assert!(l.iter().all(|x| *x == 0.0));
        assert!((pitch(&r[1000..]) - 400.0).abs() < 5.0);
        // A gate pad stops on its note-off.
        let mut d = rack();
        d.set_pad(
            1,
            &PadSettings {
                one_shot: false,
                ..Default::default()
            },
        );
        d.note_on(FIRST_PAD + 1, 1.0);
        run(&mut |l, r| d.process(l, r), 1000);
        d.note_off(FIRST_PAD + 1);
        run(&mut |l, r| d.process(l, r), 12_000);
        assert!(!d.active());
        // A note off the pads, or an empty pad, does nothing.
        d.note_on(FIRST_PAD + 9, 1.0);
        d.note_on(20, 1.0);
        assert!(!d.active());
        assert!(d.set_sample(16, None).is_err());
    }

    #[test]
    fn the_rack_steals_the_oldest_voice() {
        let mut d = rack();
        for _ in 0..VOICES {
            d.note_on(FIRST_PAD, 1.0);
        }
        let first = d.voices.iter().map(|v| v.age).min().unwrap();
        d.note_on(FIRST_PAD + 1, 1.0);
        assert!(d.voices.iter().all(|v| v.age != first), "the oldest went");
        assert_eq!(d.voices.iter().filter(|v| v.pad == 1).count(), 1);
    }
}
