//! Ripple's sample instruments: the **Sampler** (one sample played across the keyboard around a
//! root key, like Ableton's Simpler) and the **Drum Rack** (sixteen pads on notes 36–51, each
//! its own sample, mixed into the track).
//!
//! Both play from [`Sample`]s shared by `Arc` (the engine hands a replaced one back to be freed)
//! and have sixteen voices made up front; a seventeenth note takes the oldest. Pitch is the
//! playback rate, read between frames with a four-point Hermite curve.

use crate::synth::{Adsr, Controls, Env, Rates, Stage, SWAY};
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
/// How fast a stolen voice, or a pad's last hit cut by its next, fades: about 2.5 ms to -80 dB,
/// short enough not to smear the new hit and long enough not to click.
const CUT_POLE: f32 = 0.9262;
/// Room for voices fading out after being stolen or cut, on top of the [`VOICES`] that sound.
const FADING: usize = 4;
/// Voice slots: those that sound, and those fading out.
const SLOTS: usize = VOICES + FADING;

/// Which built-in instrument plays an instrument track's notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Synth,
    Sampler,
    Drums,
    /// The Wavetable synth (`wavetable.rs`).
    Wavetable,
    /// Instruments round three: the Drift analogue synth (`drift.rs`) and the FM synth (`fm.rs`).
    Drift,
    Fm,
    /// A registered instrument ([`crate::kinds`], e.g. the Analog synth and the Electric
    /// piano): its place in [`crate::instrument::instruments`].
    Unit(u8),
}

impl Kind {
    /// 0 synth, 1 sampler, 2 drums, 3 wavetable, 4 drift, 5 FM, or a registered instrument's
    /// code (6 analog, 7 electric; the code across the engine's boundaries). Control side.
    pub fn from_index(i: u32) -> Kind {
        match i {
            1 => Kind::Sampler,
            2 => Kind::Drums,
            3 => Kind::Wavetable,
            4 => Kind::Drift,
            5 => Kind::Fm,
            _ => u8::try_from(i)
                .ok()
                .and_then(crate::instrument::instrument_index)
                .map_or(Kind::Synth, Kind::Unit),
        }
    }

    /// The kind the page calls `name` ('synth', 'sampler', 'drums', ..., or a registered
    /// instrument's name); the synth for any other. Control side.
    pub fn named(name: &str) -> Kind {
        match name {
            "sampler" => Kind::Sampler,
            "drums" => Kind::Drums,
            "wavetable" => Kind::Wavetable,
            "drift" => Kind::Drift,
            "fm" => Kind::Fm,
            _ => crate::instrument::instruments()
                .position(|i| i.name == name)
                .map_or(Kind::Synth, |i| Kind::Unit(i as u8)),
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
    /// A crossfade into the loop's end from just before its start, as a share of the loop's
    /// length (0 none, up to 1), so a loop of any sample wraps without a click.
    pub loop_xfade: f32,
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
            loop_xfade: 0.0,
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

/// How many key/velocity zones the Sampler holds (a multisample, or slices).
pub const ZONES: usize = 32;

/// One Sampler zone: a sample of its own played over a range of keys and velocities, around
/// its own root key, from `start` to `end` (shares of its sample). The Sampler's other settings
/// (envelopes, filter, loop: its positions as shares of the zone's part) apply to every zone.
/// While any zone has a sample, the zones play in place of the Sampler's own sample; each
/// zone that hears a note plays it (zones may overlap, to layer).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZoneSettings {
    /// Lowest and highest key, inclusive.
    pub lo: u8,
    pub hi: u8,
    /// Lowest and highest velocity, 1..127 inclusive.
    pub vlo: u8,
    pub vhi: u8,
    pub root: u8,
    pub start: f32,
    pub end: f32,
    /// Semitones on top.
    pub tune: f32,
    pub gain_db: f32,
}

impl Default for ZoneSettings {
    fn default() -> Self {
        Self {
            lo: 0,
            hi: 127,
            vlo: 1,
            vhi: 127,
            root: 60,
            start: 0.0,
            end: 1.0,
            tune: 0.0,
            gain_db: 0.0,
        }
    }
}

impl ZoneSettings {
    /// Whether it plays `note` at `velocity` (0..1).
    pub fn hears(&self, note: u8, velocity: f32) -> bool {
        let v = (velocity.clamp(0.0, 1.0) * 127.0).round().max(1.0) as u8;
        (self.lo..=self.hi).contains(&note) && (self.vlo..=self.vhi).contains(&v)
    }

    /// The Sampler's settings as this zone plays them.
    fn apply(&self, s: &SamplerSettings) -> SamplerSettings {
        let (a, b) = (
            self.start.clamp(0.0, 1.0),
            self.end.clamp(0.0, 1.0).max(self.start),
        );
        let at = |x: f32| a + x.clamp(0.0, 1.0) * (b - a);
        SamplerSettings {
            root: self.root.min(127),
            transpose: s.transpose + self.tune,
            start: a,
            end: b,
            loop_start: at(s.loop_start),
            loop_end: at(s.loop_end),
            gain_db: s.gain_db + self.gain_db,
            ..*s
        }
    }
}

// ---- Simpler modes ----

/// The most slices Slice mode cuts a sample into (notes from [`FIRST_PAD`] up).
pub const MAX_SLICES: usize = 128;
/// How many numbers [`SimplerSettings::from_floats`] reads.
pub const SIMPLER_FLOATS: usize = 8 + MAX_SLICES;
/// The fade at a warped slice's cut, frames (4 ms): no click where it is cut short.
const SLICE_CUT: f64 = 192.0;

/// How the Sampler plays its sample (Live's Simpler modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SimplerMode {
    /// Across the keyboard around the root key, polyphonic, gate or one-shot, looping.
    #[default]
    Classic,
    /// The whole sample, one note at a time, with a fade in and out.
    OneShot,
    /// Cut into slices, one a key from C1 up.
    Slice,
}

impl SimplerMode {
    pub fn from_index(i: u32) -> Self {
        match i {
            1 => SimplerMode::OneShot,
            2 => SimplerMode::Slice,
            _ => SimplerMode::Classic,
        }
    }
}

/// The Sampler's mode and what One-Shot and Slice need: fades, trigger or gate, the slices
/// (shares of the sample, in order) and how they follow the song's tempo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimplerSettings {
    pub mode: SimplerMode,
    pub fade_in_ms: f32,
    pub fade_out_ms: f32,
    /// One-Shot and Slice: a note plays to the end whatever its note-off (trigger), or stops
    /// with it (gate, fading out over `fade_out_ms`).
    pub trigger: bool,
    /// Slice: several slices at once (poly), or each cutting the last (mono).
    pub poly: bool,
    /// Slice with warp: each slice is heard for its length times this (the sample's tempo over
    /// the song's), cut short with a fade when the song is faster, leaving a gap when slower;
    /// 1 plays each slice whole (warp off).
    pub warp: f32,
    pub count: usize,
    pub starts: [f32; MAX_SLICES],
}

impl Default for SimplerSettings {
    fn default() -> Self {
        Self {
            mode: SimplerMode::Classic,
            fade_in_ms: 0.0,
            fade_out_ms: 0.1,
            trigger: true,
            poly: false,
            warp: 1.0,
            count: 0,
            starts: [0.0; MAX_SLICES],
        }
    }
}

impl SimplerSettings {
    /// mode (classic one-shot slice), fade in (ms), fade out (ms), trigger, poly, warp (the
    /// slices' length factor), count, unused, then the slices' starts (shares, in order).
    pub fn from_floats(v: &[f32]) -> SimplerSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let count = (at(6).max(0.0) as usize).min(MAX_SLICES);
        let mut starts = [0.0f32; MAX_SLICES];
        let mut last = 0.0f32;
        for (k, st) in starts.iter_mut().enumerate().take(count) {
            let x = at(8 + k).clamp(last, 1.0);
            *st = x;
            last = x;
        }
        SimplerSettings {
            mode: SimplerMode::from_index(at(0).max(0.0) as u32),
            fade_in_ms: at(1).clamp(0.0, 2000.0),
            fade_out_ms: at(2).clamp(0.0, 2000.0),
            trigger: at(3) != 0.0,
            poly: at(4) != 0.0,
            warp: if at(5) > 0.0 {
                at(5).clamp(0.05, 20.0)
            } else {
                1.0
            },
            count,
            starts,
        }
    }

    pub fn to_floats(&self) -> [f32; SIMPLER_FLOATS] {
        let mut v = [0.0; SIMPLER_FLOATS];
        v[..7].copy_from_slice(&[
            self.mode as u32 as f32,
            self.fade_in_ms,
            self.fade_out_ms,
            self.trigger as u32 as f32,
            self.poly as u32 as f32,
            self.warp,
            self.count as f32,
        ]);
        v[8..8 + MAX_SLICES].copy_from_slice(&self.starts);
        v
    }

    /// Slice `i`'s span as shares of the sample: its start to the next's (the last to `end`).
    pub fn slice(&self, i: usize, end: f32) -> Option<(f32, f32)> {
        (i < self.count).then(|| {
            let a = self.starts[i];
            let b = if i + 1 < self.count {
                self.starts[i + 1]
            } else {
                end.max(a)
            };
            (a, b)
        })
    }
}

/// How many frames of a span of `len` frames a warped slice is heard for (`warp`: the sample's
/// tempo over the song's; at or above 1 the slice plays whole).
pub fn warped_len(len: f64, warp: f32) -> f64 {
    if warp >= 1.0 {
        len
    } else {
        (len * warp as f64).max(1.0)
    }
}

/// The gain of the fades at the span's edges at frame `pos`: rising over `fade_in` frames from
/// `start`, falling over `fade_out` frames to `end`.
#[inline]
pub fn edge_gain(pos: f64, start: f64, end: f64, fade_in: f64, fade_out: f64) -> f32 {
    let mut g = 1.0f64;
    if fade_in > 0.0 && pos < start + fade_in {
        g = ((pos - start) / fade_in).clamp(0.0, 1.0);
    }
    if fade_out > 0.0 && pos > end - fade_out {
        g = g.min(((end - pos) / fade_out).clamp(0.0, 1.0));
    }
    g as f32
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

/// The loop crossfade's length in frames: `share` of the loop `a..b`, no longer than what lies
/// before the loop's start (the fade reads that far back).
pub fn loop_xfade(a: f64, b: f64, share: f32) -> f64 {
    ((b - a) * share.clamp(0.0, 1.0) as f64)
        .min(a - 1.0)
        .max(0.0)
        .floor()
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
    /// Frames of the loop's crossfade (0 none): within them of its end, the sound blends into
    /// what lies the loop's length earlier.
    xfade: f64,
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
    /// Fades at the span's start and end, frames of the sample (One-Shot, Slice).
    fade_in: f64,
    fade_out: f64,
}

impl Zone {
    const EMPTY: Zone = Zone {
        start: 0.0,
        end: 0.0,
        looping: None,
        xfade: 0.0,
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
        fade_in: 0.0,
        fade_out: 0.0,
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
            xfade: looping.map_or(0.0, |(a, b)| loop_xfade(a, b, s.loop_xfade)),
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
            fade_in: 0.0,
            fade_out: 0.0,
        }
    }

    /// The Sampler's zone in One-Shot mode: the whole span, fading in and out, no loop; a
    /// gated note-off fades out over the fade-out time.
    fn one_shot(s: &SamplerSettings, sim: &SimplerSettings, frames: usize) -> Zone {
        let mut z = Zone::sampler(s, frames);
        z.looping = None;
        z.xfade = 0.0;
        z.one_shot = sim.trigger;
        z.amp = Rates::of(&crate::synth::Adsr {
            attack_ms: 0.1,
            decay_ms: 1.0,
            sustain: 1.0,
            release_ms: sim.fade_out_ms.max(5.0),
        });
        let len = z.end - z.start;
        z.fade_in = (sim.fade_in_ms as f64 * 0.001 * FS as f64).min(0.5 * len);
        z.fade_out = (sim.fade_out_ms as f64 * 0.001 * FS as f64).min(0.5 * len);
        z
    }

    /// Slice `i`'s zone: its span (shortened by the warp), at the sample's own pitch plus the
    /// transpose, the Sampler's envelopes and filter.
    fn slice(s: &SamplerSettings, sim: &SimplerSettings, i: usize, frames: usize) -> Zone {
        let Some((a, b)) = sim.slice(i, s.end) else {
            return Zone::EMPTY;
        };
        let mut z = Zone::sampler(s, frames);
        let (start, end) = span(a, b, frames);
        let heard = warped_len(end - start, sim.warp);
        z.start = start;
        z.end = start + heard;
        z.looping = None;
        z.xfade = 0.0;
        z.one_shot = sim.trigger;
        z.root = None;
        z.fade_in = (sim.fade_in_ms as f64 * 0.001 * FS as f64).min(0.5 * heard);
        let cut = if heard < end - start { SLICE_CUT } else { 0.0 };
        z.fade_out = (sim.fade_out_ms as f64 * 0.001 * FS as f64)
            .max(cut)
            .min(0.5 * heard);
        z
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
    /// Let go while the sustain pedal was down: released when it comes up.
    pedal: bool,
    age: u64,
    /// Where in the sample, frames.
    pos: f64,
    /// Velocity gain.
    level: f32,
    amp: Env,
    filt: Env,
    /// Filter states, two per channel.
    ic: [f32; 4],
    /// Below 1 while it is being choked (or cut) away.
    fade: f32,
    /// What `fade` is multiplied by each frame while below 1.
    pole: f32,
}

impl Voice {
    const IDLE: Voice = Voice {
        pad: 0,
        note: 0,
        gate: false,
        pedal: false,
        age: 0,
        pos: 0.0,
        level: 0.0,
        amp: Env::IDLE,
        filt: Env::IDLE,
        ic: [0.0; 4],
        fade: 1.0,
        pole: 1.0,
    };

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }

    fn start(&mut self, pad: u8, note: u8, velocity: f32, age: u64, z: &Zone) {
        *self = Voice {
            pad,
            note,
            gate: true,
            pedal: false,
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
            pole: 1.0,
        };
    }

    /// Playing and not on its way out: one of the [`VOICES`] notes that sound.
    fn sounding(&self) -> bool {
        self.active() && self.fade == 1.0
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
        self.fade_out(CHOKE_POLE);
    }

    /// Starts a very quick fade: stolen, or cut by its pad's next hit.
    fn cut(&mut self) {
        self.fade_out(CUT_POLE);
    }

    fn fade_out(&mut self, pole: f32) {
        self.gate = false;
        self.fade = self.fade.min(0.999);
        self.pole = self.pole.min(pole);
    }
}

/// The slot to start a note on. With all [`VOICES`] sounding, one is stolen first: the oldest
/// of those already let go, else the oldest; it fades out (no click) in a slot of its own
/// while the new note starts in a free one. Only if every slot is busy does the voice nearest
/// to silence give way at once.
fn take_voice(voices: &mut [Voice; SLOTS]) -> usize {
    if voices.iter().filter(|v| v.sounding()).count() >= VOICES {
        let victim = voices
            .iter()
            .enumerate()
            .filter(|(_, v)| v.sounding())
            .min_by_key(|(_, v)| (v.amp.stage != Stage::Release, v.age))
            .map(|(i, _)| i);
        if let Some(i) = victim {
            voices[i].cut();
        }
    }
    voices.iter().position(|v| !v.active()).unwrap_or_else(|| {
        voices
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.sounding())
            .min_by(|(_, a), (_, b)| a.fade.total_cmp(&b.fade))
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

/// Reads `n` frames from `sl`/`sr` from `pos` on, `rate` frames a frame, handing each to
/// `put(frame, left, right)`; returns where it got to. Every frame read must lie inside the
/// sample (the caller works out how far that holds).
#[inline(always)]
fn read_run(
    sl: &[f32],
    sr: &[f32],
    pos: f64,
    rate: f64,
    n: usize,
    mut put: impl FnMut(usize, f32, f32),
) -> f64 {
    let at = pos as usize;
    let frac = pos - at as f64;
    if rate == 1.0 && frac == 0.0 {
        // On a whole frame at the sample's own speed (an untuned pad, a note at the root):
        // the curve passes through the frames themselves, so read them straight.
        let (a, b) = (&sl[at..at + n], &sr[at..at + n]);
        for i in 0..n {
            put(i, a[i], b[i]);
        }
        return pos + n as f64;
    }
    // Fixed point, 32.32: each frame's place is worked out from the run's start, not from the
    // frame before, so frames don't wait on each other (and nothing drifts).
    const ONE: f64 = 4_294_967_296.0;
    let start = (frac * ONE) as u64;
    let step = (rate * ONE) as u64;
    for i in 0..n {
        let p = start + i as u64 * step;
        let j = at + (p >> 32) as usize;
        let t = (p as u32) as f32 * (1.0 / ONE as f32);
        let (a, b) = (&sl[j - 1..j + 3], &sr[j - 1..j + 3]);
        put(
            i,
            hermite(a[0], a[1], a[2], a[3], t),
            hermite(b[0], b[1], b[2], b[3], t),
        );
    }
    pos + n as f64 * rate
}

/// One step of channel `c`'s state-variable filter (states in `ic`, two a channel): low-pass,
/// or high-pass when `hp`.
#[inline(always)]
fn svf(ic: &mut [f32; 4], c: usize, x: f32, [a1, a2, a3]: [f32; 3], k: f32, hp: bool) -> f32 {
    let (s1, s2) = (ic[2 * c], ic[2 * c + 1]);
    let v3 = x - s2;
    let v1 = a1 * s1 + a2 * v3;
    let v2 = s2 + a2 * s1 + a3 * v3;
    ic[2 * c] = 2.0 * v1 - s1;
    ic[2 * c + 1] = 2.0 * v2 - s2;
    if hp {
        x - k * v1 - v2
    } else {
        v2
    }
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
            // Filter states decaying on silent input (a silent loop, a sustain past the
            // sound) would shrink into denormals, which are slow where nothing flushes them
            // (WebAssembly, the export thread): snap them to zero well before.
            for s in v.ic.iter_mut() {
                if s.abs() < 1e-15 {
                    *s = 0.0;
                }
            }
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
            // The common case, in a tight loop: not choked, and far enough from the sample's
            // (or the loop's) end that four frames can be read straight and nothing ends or
            // wraps.
            if v.fade == 1.0 && v.pos >= 1.0 && v.pos >= z.start + z.fade_in {
                // A frame of slack below the last straight read, and none inside the loop's
                // crossfade or the fade-out.
                let mut bound = ((limit as f64) - 3.0).min(end - z.fade_out);
                if let (Some((_, b)), true) = (z.looping, z.xfade > 0.0) {
                    bound = bound.min(b - z.xfade - 1.0);
                }
                let run = (((bound - v.pos) / rate).ceil().max(0.0) as usize).min(stop - j);
                if run > 0 {
                    let (l, r) = (&mut left[j..j + run], &mut right[j..j + run]);
                    let (amp, rates) = (&mut v.amp, &z.amp);
                    v.pos = if filtered {
                        let (filt, ic) = (&mut v.filt, &mut v.ic);
                        let hp = z.filter == FilterKind::HighPass;
                        read_run(sl, sr, v.pos, rate, run, |i, x0, x1| {
                            let a = amp.next(rates);
                            filt.next(&z.filt);
                            let y0 = svf(ic, 0, x0, [a1, a2, a3], k, hp);
                            let y1 = svf(ic, 1, x1, [a1, a2, a3], k, hp);
                            l[i] += y0 * a * gain[0];
                            r[i] += y1 * a * gain[1];
                        })
                    } else if amp.stage == Stage::Sustain {
                        // Held at its sustain level: no envelope to step.
                        let g = [gain[0] * amp.level, gain[1] * amp.level];
                        read_run(sl, sr, v.pos, rate, run, |i, x0, x1| {
                            l[i] += x0 * g[0];
                            r[i] += x1 * g[1];
                        })
                    } else {
                        read_run(sl, sr, v.pos, rate, run, |i, x0, x1| {
                            let a = amp.next(rates);
                            l[i] += x0 * a * gain[0];
                            r[i] += x1 * a * gain[1];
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
            if let (Some((a, b)), true) = (z.looping, z.xfade > 0.0) {
                if v.pos >= b - z.xfade {
                    // Crossfading: blend towards what lies a loop's length back, which is
                    // where the sound goes on from once it wraps to the loop's start.
                    let w = ((v.pos - (b - z.xfade)) / z.xfade).clamp(0.0, 1.0) as f32;
                    let back = v.pos - (b - a);
                    let at = back as usize;
                    let t = (back - at as f64) as f32;
                    let p = |d: isize| index(at as isize + d, None, len);
                    let (q0, q1, q2, q3) = (p(-1), p(0), p(1), p(2));
                    let y0 = hermite(sl[q0], sl[q1], sl[q2], sl[q3], t);
                    let y1 = hermite(sr[q0], sr[q1], sr[q2], sr[q3], t);
                    x0 += (y0 - x0) * w;
                    x1 += (y1 - x1) * w;
                }
            }
            if filtered {
                v.filt.next(&z.filt);
                let hp = z.filter == FilterKind::HighPass;
                x0 = svf(&mut v.ic, 0, x0, [a1, a2, a3], k, hp);
                x1 = svf(&mut v.ic, 1, x1, [a1, a2, a3], k, hp);
            }
            let mut g = amp * v.fade;
            if z.fade_in > 0.0 || z.fade_out > 0.0 {
                g *= edge_gain(v.pos, z.start, end, z.fade_in, z.fade_out);
            }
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
                v.fade *= v.pole;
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
    /// The key/velocity zones, their samples, and what each voice of theirs needs.
    zone_settings: [ZoneSettings; ZONES],
    zone_samples: [Option<Arc<Sample>>; ZONES],
    zones: [Zone; ZONES],
    /// Whether any zone has a sample: the zones play in place of `sample`.
    zoned: bool,
    voices: [Voice; SLOTS],
    clock: u64,
    controls: Controls,
    /// The mode (Simpler's), and the slices' zones (voice `pad` [`SLICE_PAD`] + the slice).
    simpler: SimplerSettings,
    slices: Box<[Zone; MAX_SLICES]>,
}

/// A voice's `pad` for slice 0 (0 is the Sampler's own sample, 1..=ZONES its zones).
const SLICE_PAD: u8 = ZONES as u8 + 1;

/// The zone and sample a Sampler voice plays (by its `pad`).
#[inline]
fn voice_zone<'a>(
    pad: u8,
    zone: &'a Zone,
    sample: &'a Option<Arc<Sample>>,
    zones: &'a [Zone; ZONES],
    zone_samples: &'a [Option<Arc<Sample>>; ZONES],
    slices: &'a [Zone; MAX_SLICES],
) -> (&'a Zone, &'a Option<Arc<Sample>>) {
    match pad {
        0 => (zone, sample),
        p if p >= SLICE_PAD => (&slices[(p - SLICE_PAD) as usize], sample),
        p => (&zones[p as usize - 1], &zone_samples[p as usize - 1]),
    }
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            settings: SamplerSettings::default(),
            sample: None,
            zone: Zone::EMPTY,
            zone_settings: [ZoneSettings::default(); ZONES],
            zone_samples: Default::default(),
            zones: [Zone::EMPTY; ZONES],
            zoned: false,
            voices: [Voice::IDLE; SLOTS],
            clock: 0,
            controls: Controls::default(),
            simpler: SimplerSettings::default(),
            slices: Box::new([Zone::EMPTY; MAX_SLICES]),
        }
    }
}

impl Sampler {
    /// The mode and its settings (One-Shot's fades, Slice's slices). A change of mode lets
    /// sounding notes go.
    pub fn set_simpler(&mut self, sim: &SimplerSettings) {
        if sim.mode != self.simpler.mode {
            self.release_all();
        }
        self.simpler = *sim;
        self.prepare();
    }

    pub fn simpler(&self) -> &SimplerSettings {
        &self.simpler
    }

    /// Whether a note-off leaves its notes to play on.
    fn plays_on(&self) -> bool {
        match self.simpler.mode {
            SimplerMode::Classic => self.zone.one_shot,
            _ => self.simpler.trigger,
        }
    }

    /// Cuts every sounding note quickly (a mono mode's new note).
    fn cut_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.sounding()) {
            v.cut();
        }
    }

    pub fn set(&mut self, s: &SamplerSettings) {
        self.settings = *s;
        self.prepare();
    }

    pub fn settings(&self) -> &SamplerSettings {
        &self.settings
    }

    /// Loads a sample (or none), handing back the one it held. Sounding notes stop.
    pub fn set_sample(&mut self, sample: Option<Arc<Sample>>) -> Option<Arc<Sample>> {
        self.voices = [Voice::IDLE; SLOTS];
        let old = std::mem::replace(&mut self.sample, sample);
        self.prepare();
        old
    }

    fn prepare(&mut self) {
        let frames = self.sample.as_ref().map_or(0, |s| s.frames() as usize);
        let sim = self.simpler;
        self.zone = match sim.mode {
            SimplerMode::OneShot => Zone::one_shot(&self.settings, &sim, frames),
            _ => Zone::sampler(&self.settings, frames),
        };
        for i in 0..MAX_SLICES {
            self.slices[i] = if sim.mode == SimplerMode::Slice {
                Zone::slice(&self.settings, &sim, i, frames)
            } else {
                Zone::EMPTY
            };
        }
        for i in 0..ZONES {
            self.prepare_zone(i);
        }
    }

    fn prepare_zone(&mut self, i: usize) {
        let frames = self.zone_samples[i]
            .as_ref()
            .map_or(0, |s| s.frames() as usize);
        self.zones[i] = Zone::sampler(&self.zone_settings[i].apply(&self.settings), frames);
        self.zoned = self.zone_samples.iter().any(Option::is_some);
    }

    /// Sets zone `zone`'s keys, velocities and the rest; false if there is no such zone.
    pub fn set_zone(&mut self, zone: usize, z: &ZoneSettings) -> bool {
        if zone >= ZONES {
            return false;
        }
        self.zone_settings[zone] = *z;
        self.prepare_zone(zone);
        true
    }

    /// Loads zone `zone`'s sample (or none), handing back the one it held, or the new one if
    /// there is no such zone (`Err`). The zone's sounding notes stop.
    pub fn set_zone_sample(
        &mut self,
        zone: usize,
        sample: Option<Arc<Sample>>,
    ) -> Result<Option<Arc<Sample>>, Option<Arc<Sample>>> {
        if zone >= ZONES {
            return Err(sample);
        }
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pad as usize == zone + 1)
        {
            *v = Voice::IDLE;
        }
        let old = std::mem::replace(&mut self.zone_samples[zone], sample);
        self.prepare_zone(zone);
        Ok(old)
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        if self.sample.is_none() && !self.zoned {
            return;
        }
        match self.simpler.mode {
            SimplerMode::OneShot if self.sample.is_some() => {
                self.cut_all();
                self.clock += 1;
                let i = take_voice(&mut self.voices);
                self.voices[i].start(0, note, velocity, self.clock, &self.zone);
                return;
            }
            SimplerMode::Slice if self.sample.is_some() => {
                let Some(k) = note
                    .checked_sub(FIRST_PAD)
                    .map(usize::from)
                    .filter(|&k| k < self.simpler.count)
                else {
                    return;
                };
                if self.simpler.poly {
                    for v in self.voices.iter_mut() {
                        if v.gate && v.note == note {
                            v.cut();
                        }
                    }
                } else {
                    self.cut_all();
                }
                self.clock += 1;
                let i = take_voice(&mut self.voices);
                let z = self.slices[k];
                self.voices[i].start(SLICE_PAD + k as u8, note, velocity, self.clock, &z);
                return;
            }
            _ => {}
        }
        // The same note again lets its last one go (it rings out under the new one).
        for v in self.voices.iter_mut() {
            if v.gate && v.note == note {
                v.release();
            }
        }
        if !self.zoned {
            self.clock += 1;
            let i = take_voice(&mut self.voices);
            self.voices[i].start(0, note, velocity, self.clock, &self.zone);
            return;
        }
        // Every zone that hears it plays it (voice `pad` is the zone's number plus one).
        for z in 0..ZONES {
            if self.zone_samples[z].is_some() && self.zone_settings[z].hears(note, velocity) {
                self.clock += 1;
                let i = take_voice(&mut self.voices);
                self.voices[i].start(z as u8 + 1, note, velocity, self.clock, &self.zones[z]);
            }
        }
    }

    pub fn note_off(&mut self, note: u8) {
        if self.plays_on() {
            for v in self.voices.iter_mut().filter(|v| v.note == note) {
                v.gate = false;
            }
            return;
        }
        let held = self.controls.sustain;
        for v in self.voices.iter_mut() {
            if v.gate && v.note == note {
                if held {
                    v.pedal = true;
                } else {
                    v.release();
                }
            }
        }
    }

    /// A MIDI controller: pitch bend, the mod wheel, the sustain pedal.
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        if self.controls.set(kind, number, value) {
            for v in self.voices.iter_mut().filter(|v| v.gate && v.pedal) {
                v.release();
            }
        }
    }

    /// The controllers as they stand.
    pub fn controls(&self) -> &Controls {
        &self.controls
    }

    /// Bend, mod wheel and pedal back to rest (the transport stopped or jumped).
    pub fn reset_controls(&mut self) {
        self.control(crate::EventKind::Cc, 121, 0.0);
    }

    /// Lets every held note go (stop, seek, a loop's wrap); one-shots play on.
    pub fn release_all(&mut self) {
        let one_shot = self.plays_on();
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.pedal = false;
            if one_shot {
                v.gate = false;
            } else {
                v.release();
            }
        }
    }

    /// Adds the voices into `left` and `right`. Returns whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if self.sample.is_none() && !self.zoned {
            return false;
        }
        if self.controls.still() {
            let mut any = false;
            for v in self.voices.iter_mut().filter(|v| v.active()) {
                let (z, s) = voice_zone(
                    v.pad,
                    &self.zone,
                    &self.sample,
                    &self.zones,
                    &self.zone_samples,
                    &self.slices,
                );
                let Some(s) = s else {
                    *v = Voice::IDLE;
                    continue;
                };
                any = true;
                render(v, z, s, z.rate(v.note), left, right);
            }
            return any;
        }
        // Bent, or swaying: a rate for each short stretch.
        let mut any = false;
        let step = if self.controls.modulation > 0.0 {
            SWAY
        } else {
            left.len().max(1)
        };
        for (l, r) in left.chunks_mut(step).zip(right.chunks_mut(step)) {
            let ratio = self.controls.ratio(l.len()) as f64;
            for v in self.voices.iter_mut().filter(|v| v.active()) {
                let (z, s) = voice_zone(
                    v.pad,
                    &self.zone,
                    &self.sample,
                    &self.zones,
                    &self.zone_samples,
                    &self.slices,
                );
                let Some(s) = s else {
                    *v = Voice::IDLE;
                    continue;
                };
                any = true;
                render(v, z, s, z.rate(v.note) * ratio, l, r);
            }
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
    voices: [Voice; SLOTS],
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
            voices: [Voice::IDLE; SLOTS],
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
        // Its own last hit is cut, quickly but not with a click (Live's Drum Rack does the
        // same): a pad never stacks up hits of itself.
        for v in self.voices.iter_mut().filter(|v| v.sounding()) {
            if v.pad as usize == pad {
                v.cut();
            }
        }
        self.clock += 1;
        let i = take_voice(&mut self.voices);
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

    /// Cuts every pad off quickly, as a pad of the same choke group does (a Drum Rack's
    /// pad chain choked by another chain's pad).
    pub fn choke_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.choke();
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

    /// A straight run reads what the frame-by-frame Hermite curve reads: exactly, on whole
    /// frames at rate 1, and to float rounding at any other rate.
    #[test]
    fn a_run_reads_the_curve_frame_by_frame_reads() {
        let x: Vec<f32> = (0..4000)
            .map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5)
            .collect();
        let reference = |pos: f64| {
            let at = pos as usize;
            let t = (pos - at as f64) as f32;
            hermite(x[at - 1], x[at], x[at + 1], x[at + 2], t)
        };
        for (pos, rate) in [
            (10.0, 1.0),
            (10.25, 1.0),
            (10.0, 0.7123),
            (3.5, 1.4983),
            (7.0, 2.0),
        ] {
            let n = 1000;
            let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
            let end = read_run(&x, &x, pos, rate, n, |i, a, b| {
                l[i] = a;
                r[i] = b;
            });
            assert!((end - (pos + n as f64 * rate)).abs() < 1e-9);
            for i in 0..n {
                let want = reference(pos + i as f64 * rate);
                if rate == 1.0 && pos.fract() == 0.0 {
                    assert_eq!(l[i], want, "rate 1, frame {i}");
                } else {
                    assert!(
                        (l[i] - want).abs() < 1e-5,
                        "{pos} {rate} frame {i}: {} {want}",
                        l[i]
                    );
                }
                assert_eq!(l[i], r[i]);
            }
        }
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
    fn zones_split_the_keyboard_each_around_its_own_root() {
        // Three samples (220, 440 and 880 Hz), each mapped to a third of the keyboard with its
        // root where it sounds at its own pitch, as a chromatic drag maps them.
        let mut s = Sampler::default();
        s.set(&SamplerSettings::default());
        for (i, (hz, lo, hi, root)) in [
            (220.0, 0, 59, 57),
            (440.0, 60, 71, 69),
            (880.0, 72, 127, 81),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(s.set_zone(
                i,
                &ZoneSettings {
                    lo,
                    hi,
                    root,
                    ..Default::default()
                }
            ));
            assert!(s
                .set_zone_sample(i, Some(sine(hz, 96_000)))
                .unwrap()
                .is_none());
        }
        assert!(!s.set_zone(ZONES, &ZoneSettings::default()));
        assert!(s.set_zone_sample(ZONES, Some(sine(1.0, 10))).is_err());
        // Each key plays its zone: at the root, the sample's own pitch; a fifth up, 1.5 times.
        for (note, hz) in [
            (57, 220.0),
            (69, 440.0),
            (81, 880.0),
            (64, 440.0 * 0.7491),
            (52, 220.0 * 0.7491),
        ] {
            s.note_on(note, 1.0);
            let out = run(&mut |l, r| s.process(l, r), 24_000);
            let p = pitch(&out[2400..]);
            assert!(
                (p - hz).abs() < hz * 0.01 + 3.0,
                "note {note}: {p} Hz, not {hz}"
            );
            s.note_off(note);
            run(&mut |l, r| s.process(l, r), 24_000);
        }
        // Velocity zones: a layer only loud notes reach.
        s.set_zone(
            3,
            &ZoneSettings {
                lo: 60,
                hi: 71,
                vlo: 100,
                root: 69,
                ..Default::default()
            },
        );
        s.set_zone_sample(3, Some(sine(440.0, 96_000))).unwrap();
        s.note_on(69, 0.5);
        assert_eq!(s.voices.iter().filter(|v| v.sounding()).count(), 1);
        s.note_on(69, 1.0);
        assert_eq!(
            s.voices.iter().filter(|v| v.sounding() && v.gate).count(),
            2,
            "both layers"
        );
        // Taking every zone's sample away goes back to the Sampler's own (here none).
        s.release_all();
        for i in 0..4 {
            assert!(s.set_zone_sample(i, None).unwrap().is_some());
        }
        s.note_on(60, 1.0);
        assert!(!s.active());
    }

    #[test]
    fn a_zone_plays_only_its_part_of_the_sample() {
        // A slice: the second half of a sample that is silent in its first half.
        let mut x = vec![0.0f32; 4800];
        x[2400..].fill(0.5);
        let smp = Arc::new(Sample::new(x.clone(), x));
        let mut s = Sampler::default();
        s.set(&SamplerSettings {
            one_shot: true,
            ..Default::default()
        });
        s.set_zone(
            0,
            &ZoneSettings {
                lo: 36,
                hi: 36,
                root: 36,
                start: 0.5,
                end: 1.0,
                ..Default::default()
            },
        );
        s.set_zone_sample(0, Some(smp)).unwrap();
        s.note_on(36, 1.0);
        let out = run(&mut |l, r| s.process(l, r), 4800);
        assert!(out[100] > 0.1, "starts in the sound: {}", out[100]);
        assert!(
            out[2500..].iter().all(|v| v.abs() < 1e-6),
            "and stops at the end"
        );
        s.note_on(37, 1.0);
        assert!(!s.active(), "no zone on that key");
    }

    #[test]
    fn a_loop_crossfade_takes_the_click_out_of_the_wrap() {
        assert_eq!(loop_xfade(1000.0, 2000.0, 0.5), 500.0);
        assert_eq!(
            loop_xfade(100.0, 2000.0, 0.5),
            99.0,
            "no further back than the start"
        );
        assert_eq!(loop_xfade(1000.0, 2000.0, 0.0), 0.0);
        // A 100 Hz sine looped over a length that isn't whole cycles (12.75 of them): without
        // a crossfade it jumps at the wrap; with one, the steps stay small.
        let largest_step = |xfade: f32| {
            let mut s = Sampler::default();
            s.set_sample(Some(sine(100.0, 9600)));
            s.set(&SamplerSettings {
                loop_on: true,
                loop_start: 0.25,
                loop_end: 0.25 + 6120.0 / 9600.0,
                loop_xfade: xfade,
                amp: crate::synth::Adsr {
                    attack_ms: 0.1,
                    decay_ms: 1.0,
                    sustain: 1.0,
                    release_ms: 10.0,
                },
                ..Default::default()
            });
            s.note_on(60, 1.0);
            let out = run(&mut |l, r| s.process(l, r), 24_000);
            out[200..]
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        // A 100 Hz sine at 0.5 moves at most 2 pi 100 / 48k * 0.5 = 0.0065 a frame (times the
        // pan law's 0.71).
        let (hard, soft) = (largest_step(0.0), largest_step(0.3));
        assert!(hard > 0.2, "{hard}");
        assert!(soft < 0.01, "{soft}");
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
    fn the_sampler_bends_and_its_pedal_holds() {
        let mut s = Sampler::default();
        s.set_sample(Some(sine(440.0, 96_000)));
        s.set(&SamplerSettings {
            root: 69,
            ..Default::default()
        });
        s.note_on(69, 1.0);
        s.control(crate::EventKind::Bend, 0, -1.0);
        let out = run(&mut |l, r| s.process(l, r), 24_000);
        let want = 440.0 * 2f32.powf(-2.0 / 12.0);
        let p = pitch(&out[2400..]);
        assert!((p - want).abs() < 6.0, "{p} for {want}");
        s.reset_controls();
        s.release_all();
        run(&mut |l, r| s.process(l, r), 24_000);
        // The pedal: a note let go keeps sounding until the pedal comes up.
        s.control(crate::EventKind::Cc, 64, 1.0);
        s.note_on(69, 1.0);
        s.note_off(69);
        run(&mut |l, r| s.process(l, r), 24_000);
        assert!(s.voices.iter().any(|v| v.gate), "held");
        s.control(crate::EventKind::Cc, 64, 0.0);
        run(&mut |l, r| s.process(l, r), 24_000);
        assert!(!s.active(), "released with the pedal");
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

    /// A filtered voice held on silence (a silent loop) lets its filter states fall to zero,
    /// not into denormals (which WebAssembly doesn't flush).
    #[test]
    fn a_filter_on_silence_settles_to_zero() {
        let mut x = vec![0.0f32; 48_000];
        x[..200].fill(0.9);
        let mut s = Sampler::default();
        s.set_sample(Some(Arc::new(Sample::new(x.clone(), x))));
        s.set(&SamplerSettings {
            filter: FilterKind::LowPass,
            cutoff: 200.0,
            resonance: 0.0,
            loop_on: true,
            loop_start: 0.5,
            loop_end: 1.0,
            ..Default::default()
        });
        s.note_on(60, 1.0);
        run(&mut |l, r| s.process(l, r), 96_000);
        let v = s.voices.iter().find(|v| v.active()).expect("still held");
        assert!(v.ic.iter().all(|x| *x == 0.0), "{:?}", v.ic);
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
        let sounding = |s: &Sampler, n: u8| s.voices.iter().any(|v| v.sounding() && v.note == n);
        assert!(sounding(&s, 100));
        assert!(!sounding(&s, 40), "the oldest went");
        assert!(
            s.voices.iter().any(|v| v.note == 40 && v.active()),
            "fading out, not cut dead"
        );
        assert!(sounding(&s, 41));
        run(&mut |l, r| s.process(l, r), 480);
        assert!(!s.voices.iter().any(|v| v.note == 40 && v.active()));
        assert_eq!(s.voices.iter().filter(|v| v.active()).count(), VOICES);
        // A note already let go is stolen before an older one still held.
        s.note_off(45);
        s.note_on(101, 0.8);
        assert!(!sounding(&s, 45) && sounding(&s, 41) && sounding(&s, 101));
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

    /// Each pad sounds once at most (a hit cuts its own last one), so sixteen pads never run
    /// out of voices: nothing is stolen from another pad.
    #[test]
    fn the_rack_never_steals_from_another_pad() {
        let mut d = rack();
        for p in 4..PADS {
            d.set_sample(p, Some(sine(100.0, 48_000))).unwrap();
        }
        for p in 0..PADS as u8 {
            d.note_on(FIRST_PAD + p, 1.0);
        }
        let first = d.voices.iter().filter(|v| v.active()).map(|v| v.age).min();
        let first = first.unwrap();
        for _ in 0..8 {
            d.note_on(FIRST_PAD + 1, 1.0);
            d.note_on(FIRST_PAD + 7, 1.0);
            run(&mut |l, r| d.process(l, r), 64);
        }
        assert_eq!(d.voices.iter().filter(|v| v.sounding()).count(), VOICES);
        assert!(d.voices.iter().any(|v| v.age == first && v.sounding()));
    }

    /// Hitting a pad again cuts its last hit with a short fade: hits of one pad never stack
    /// up, however fast the roll.
    #[test]
    fn a_pad_cuts_its_own_last_hit() {
        let mut d = rack();
        for _ in 0..40 {
            d.note_on(FIRST_PAD, 1.0);
            run(&mut |l, r| d.process(l, r), 64);
            assert!(d.voices.iter().filter(|v| v.active()).count() <= 2);
        }
        run(&mut |l, r| d.process(l, r), 240);
        assert_eq!(d.voices.iter().filter(|v| v.active()).count(), 1);
    }

    /// A stolen voice fades out over a few milliseconds instead of stopping dead.
    #[test]
    fn a_stolen_voice_fades_without_a_click() {
        let mut s = Sampler::default();
        s.set_sample(Some(Arc::new(Sample {
            left: vec![0.25; 96_000],
            right: vec![0.25; 96_000],
        })));
        for n in 0..VOICES as u8 {
            s.note_on(40 + n, 1.0);
        }
        let before = run(&mut |l, r| s.process(l, r), 9600);
        let level = *before.last().unwrap();
        s.note_on(100, 1.0);
        let after = run(&mut |l, r| s.process(l, r), 960);
        let step = std::iter::once(level)
            .chain(after.iter().copied())
            .collect::<Vec<_>>()
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        let one = level / VOICES as f32;
        assert!(one > 0.01, "each voice is heard ({one})");
        assert!(
            step < one * 0.1,
            "no click: largest step {step}, a voice {one}"
        );
    }

    /// A sample of steps: frame i holds the level of the eighth it is in (0.1, 0.2, ...).
    fn steps(frames: usize) -> Arc<Sample> {
        let x: Vec<f32> = (0..frames)
            .map(|i| 0.1 * (1 + i * 8 / frames) as f32)
            .collect();
        Arc::new(Sample::new(x.clone(), x))
    }

    fn sliced(count: usize, warp: f32, poly: bool) -> SimplerSettings {
        let mut sim = SimplerSettings {
            mode: SimplerMode::Slice,
            count,
            warp,
            poly,
            fade_out_ms: 0.0,
            ..Default::default()
        };
        for (k, st) in sim.starts.iter_mut().enumerate().take(count) {
            *st = k as f32 / count as f32;
        }
        sim
    }

    #[test]
    fn simpler_settings_come_back_from_their_numbers() {
        let sim = sliced(8, 0.5, true);
        assert_eq!(SimplerSettings::from_floats(&sim.to_floats()), sim);
        assert_eq!(sim.slice(7, 1.0), Some((0.875, 1.0)));
        assert_eq!(sim.slice(8, 1.0), None);
        // Out-of-order starts are put in order; a warp of 0 means off.
        let mut v = sim.to_floats();
        v[8 + 3] = 0.1;
        v[5] = 0.0;
        let back = SimplerSettings::from_floats(&v);
        assert!(back.starts[..8].windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(back.warp, 1.0);
        assert_eq!(warped_len(1000.0, 0.5), 500.0);
        assert_eq!(warped_len(1000.0, 2.0), 1000.0);
        assert_eq!(edge_gain(5.0, 0.0, 100.0, 10.0, 0.0), 0.5);
        assert_eq!(edge_gain(95.0, 0.0, 100.0, 0.0, 10.0), 0.5);
    }

    #[test]
    fn slice_mode_plays_a_slice_a_key_from_c1() {
        let mut s = Sampler::default();
        s.set_sample(Some(steps(48_000)));
        s.set_simpler(&sliced(8, 1.0, false));
        // Slice 2 (D1): the third eighth, level 0.3, for 6000 frames, then silence.
        s.note_on(FIRST_PAD + 2, 1.0);
        let out = run(&mut |l, r| s.process(l, r), 9000);
        let g = out[1000] / 0.3;
        assert!(g > 0.3, "it plays slice 2 ({})", out[1000]);
        assert!(out[200..5900].iter().all(|v| (v / g - 0.3).abs() < 0.02));
        assert!(
            out[6100..].iter().all(|v| v.abs() < 1e-6),
            "and stops at its end"
        );
        // Past the slices: nothing.
        s.note_on(FIRST_PAD + 8, 1.0);
        s.note_on(FIRST_PAD - 1, 1.0);
        assert!(!s.active());
    }

    #[test]
    fn mono_slices_cut_each_other_and_poly_ones_layer() {
        for poly in [false, true] {
            let mut s = Sampler::default();
            s.set_sample(Some(steps(48_000)));
            s.set_simpler(&sliced(8, 1.0, poly));
            s.note_on(FIRST_PAD, 1.0);
            run(&mut |l, r| s.process(l, r), 256);
            s.note_on(FIRST_PAD + 4, 1.0);
            run(&mut |l, r| s.process(l, r), 2048);
            let n = s.voices.iter().filter(|v| v.active()).count();
            assert_eq!(n, if poly { 2 } else { 1 }, "poly {poly}");
        }
    }

    #[test]
    fn a_warped_slice_is_cut_to_the_song_tempo_without_a_click() {
        let mut s = Sampler::default();
        s.set_sample(Some(steps(48_000)));
        // The song twice as fast as the sample: each slice heard for half its length.
        s.set_simpler(&sliced(8, 0.5, false));
        s.note_on(FIRST_PAD + 1, 1.0);
        let out = run(&mut |l, r| s.process(l, r), 6000);
        assert!(out[2000].abs() > 0.05);
        assert!(out[3100..].iter().all(|v| v.abs() < 1e-6), "cut at half");
        let step = out
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(step < 0.01, "faded, not clicked: {step}");
    }

    #[test]
    fn one_shot_mode_is_mono_and_fades() {
        let mut s = Sampler::default();
        s.set_sample(Some(steps(4800)));
        s.set_simpler(&SimplerSettings {
            mode: SimplerMode::OneShot,
            fade_in_ms: 10.0,
            fade_out_ms: 10.0,
            trigger: true,
            ..Default::default()
        });
        s.note_on(60, 1.0);
        s.note_off(60);
        let out = run(&mut |l, r| s.process(l, r), 6000);
        // Fades in over 480 frames, plays on past its note-off, fades out at its end.
        assert!(out[10].abs() < out[2000].abs() * 0.1);
        assert!(out[3000].abs() > 0.1);
        assert!(out[4790].abs() < 0.05 && out[4900..].iter().all(|v| *v == 0.0));
        s.note_on(60, 1.0);
        run(&mut |l, r| s.process(l, r), 256);
        s.note_on(64, 1.0);
        run(&mut |l, r| s.process(l, r), 1024);
        assert_eq!(s.voices.iter().filter(|v| v.active()).count(), 1);
        // Gate: a note-off fades it out.
        s.set_simpler(&SimplerSettings {
            mode: SimplerMode::OneShot,
            trigger: false,
            fade_out_ms: 5.0,
            ..Default::default()
        });
        s.note_on(60, 1.0);
        run(&mut |l, r| s.process(l, r), 256);
        s.note_off(60);
        run(&mut |l, r| s.process(l, r), 1024);
        assert!(!s.active());
    }
}
