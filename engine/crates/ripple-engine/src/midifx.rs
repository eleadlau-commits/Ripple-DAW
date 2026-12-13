//! MIDI effects: a note-event stage before a track's instrument, as Live's MIDI effects sit
//! before its instrument. Arpeggiator, Chord, Scale, Note Length, Random and Velocity, each at
//! most once, in the order the track gives. They change the events of a block (from the
//! track's clips and from live input) before the instrument or plug-in hears them.
//!
//! Real-time safe: every device's state is a fixed array (held notes, pitch maps), and the
//! events go between two buffers the engine made with room for a block's events. Nothing here
//! allocates; a device that would make more events than the buffer holds drops the rest.

use crate::{EventKind, NoteEvent};

/// How many kinds of MIDI effect there are; a track holds each at most once.
pub const KINDS: usize = 6;
/// How many held notes the arpeggiator follows at once.
pub const ARP_NOTES: usize = 32;
/// How many notes the Chord adds to each one.
pub const CHORD_NOTES: usize = 6;
/// How many floats [`MidiFxSettings::from_floats`] reads (across wasm and the desktop).
pub const MIDIFX_FLOATS: usize = 48;

/// One kind of MIDI effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Arp,
    Chord,
    Scale,
    Length,
    Random,
    Velocity,
}

impl Kind {
    pub const ALL: [Kind; KINDS] = [
        Kind::Arp,
        Kind::Chord,
        Kind::Scale,
        Kind::Length,
        Kind::Random,
        Kind::Velocity,
    ];

    /// Its code across the engine's boundaries: 0 Arpeggiator, 1 Chord, 2 Scale, 3 Note Length,
    /// 4 Random, 5 Velocity.
    pub fn from_code(code: u32) -> Option<Kind> {
        Self::ALL.get(code as usize).copied()
    }
}

/// The order the arpeggiator plays its held notes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Up,
    Down,
    UpDown,
    Random,
    /// In the order the keys went down.
    Played,
}

impl Style {
    fn from_code(code: f32) -> Style {
        match code as i32 {
            1 => Style::Down,
            2 => Style::UpDown,
            3 => Style::Random,
            4 => Style::Played,
            _ => Style::Up,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArpSettings {
    pub on: bool,
    pub style: Style,
    /// The step, in quarter notes (0.25 a sixteenth), on the song's tempo.
    pub rate: f32,
    /// How long each note sounds, as a share of the step (0.05..1).
    pub gate: f32,
    /// How many octaves the pattern climbs (1..4).
    pub octaves: u8,
    /// Keeps playing the last chord after the keys go up, until a new one is pressed.
    pub hold: bool,
}

impl Default for ArpSettings {
    fn default() -> Self {
        Self {
            on: false,
            style: Style::Up,
            rate: 0.25,
            gate: 0.5,
            octaves: 1,
            hold: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChordSettings {
    pub on: bool,
    /// Semitones above (or below) each note to add a note at; 0 adds none.
    pub shifts: [i8; CHORD_NOTES],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleSettings {
    pub on: bool,
    /// The scale's root, 0..12 (C..B).
    pub root: u8,
    /// Which semitones above the root are in the scale, a bit each (bit 0 the root).
    pub mask: u16,
}

impl Default for ScaleSettings {
    fn default() -> Self {
        Self {
            on: false,
            root: 0,
            mask: 0b1010_1011_0101, // major
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LengthSettings {
    pub on: bool,
    /// Every note lasts this many quarter notes, whatever its key's length.
    pub beats: f32,
}

impl Default for LengthSettings {
    fn default() -> Self {
        Self {
            on: false,
            beats: 0.25,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RandomSettings {
    pub on: bool,
    /// The chance a note moves, 0..1.
    pub chance: f32,
    /// How many places it can move to (1..24), `interval` semitones apart.
    pub choices: u8,
    pub interval: u8,
    /// 0 up, 1 down, 2 either way.
    pub direction: u8,
}

impl Default for RandomSettings {
    fn default() -> Self {
        Self {
            on: false,
            chance: 0.5,
            choices: 1,
            interval: 12,
            direction: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VelocitySettings {
    pub on: bool,
    /// Bends the velocities: above 0 lifts soft notes, below 0 pushes them down (-1..1).
    pub drive: f32,
    /// What velocity 0 and 1 come out as (0..1).
    pub low: f32,
    pub high: f32,
    /// How much each velocity is moved at random, 0..1.
    pub random: f32,
}

impl Default for VelocitySettings {
    fn default() -> Self {
        Self {
            on: false,
            drive: 0.0,
            low: 0.0,
            high: 1.0,
            random: 0.0,
        }
    }
}

/// A track's MIDI effects: which run, in what order, and each one's settings.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MidiFxSettings {
    order: [Kind; KINDS],
    len: u8,
    pub arp: ArpSettings,
    pub chord: ChordSettings,
    pub scale: ScaleSettings,
    pub length: LengthSettings,
    pub random: RandomSettings,
    pub velocity: VelocitySettings,
}

impl MidiFxSettings {
    /// The devices in `order` (each kind once; later repeats are dropped).
    pub fn with_order(mut self, order: &[Kind]) -> Self {
        self.len = 0;
        for &k in order {
            if (self.len as usize) < KINDS && !self.order().contains(&k) {
                self.order[self.len as usize] = k;
                self.len += 1;
            }
        }
        self
    }

    pub fn order(&self) -> &[Kind] {
        &self.order[..self.len as usize]
    }

    /// Whether `kind` is in the chain and switched on.
    pub fn runs(&self, kind: Kind) -> bool {
        self.order().contains(&kind)
            && match kind {
                Kind::Arp => self.arp.on,
                Kind::Chord => self.chord.on && self.chord.shifts.iter().any(|&s| s != 0),
                Kind::Scale => self.scale.on,
                Kind::Length => self.length.on,
                Kind::Random => self.random.on,
                Kind::Velocity => self.velocity.on,
            }
    }

    /// Whether any device runs: a track without one skips the stage.
    pub fn any(&self) -> bool {
        self.order().iter().any(|&k| self.runs(k))
    }

    /// From the numbers the page sends (app/web/lite/mixwasm.js midiFxFloats): [0] how many
    /// devices, [1..7] their kind codes in order; then from 8 the Arpeggiator (on, style, rate,
    /// gate, octaves, hold), from 16 the Chord (on, six shifts), from 24 the Scale (on, root,
    /// mask), from 28 Note Length (on, beats), from 32 Random (on, chance, choices, interval,
    /// direction), from 40 Velocity (on, drive, low, high, random). Missing numbers are zero;
    /// every value is held to its range.
    pub fn from_floats(v: &[f32]) -> Self {
        let f = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let on = |i: usize| f(i) != 0.0;
        let count = (f(0).max(0.0) as usize).min(KINDS);
        let mut order = [Kind::Arp; KINDS];
        let mut len = 0;
        for i in 0..count {
            if let Some(k) = Kind::from_code(f(1 + i).max(0.0) as u32) {
                order[len] = k;
                len += 1;
            }
        }
        let mut shifts = [0i8; CHORD_NOTES];
        for (i, s) in shifts.iter_mut().enumerate() {
            *s = f(17 + i).round().clamp(-36.0, 36.0) as i8;
        }
        Self::default().with_order(&order[..len]).with(|s| {
            s.arp = ArpSettings {
                on: on(8),
                style: Style::from_code(f(9)),
                rate: f(10).clamp(1.0 / 32.0, 4.0),
                gate: f(11).clamp(0.05, 1.0),
                octaves: f(12).round().clamp(1.0, 4.0) as u8,
                hold: on(13),
            };
            s.chord = ChordSettings { on: on(16), shifts };
            s.scale = ScaleSettings {
                on: on(24),
                root: f(25).round().clamp(0.0, 11.0) as u8,
                mask: (f(26).max(0.0) as u32 & 0xfff) as u16 | 1,
            };
            s.length = LengthSettings {
                on: on(28),
                beats: f(29).clamp(1.0 / 64.0, 16.0),
            };
            s.random = RandomSettings {
                on: on(32),
                chance: f(33).clamp(0.0, 1.0),
                choices: f(34).round().clamp(1.0, 24.0) as u8,
                interval: f(35).round().clamp(1.0, 24.0) as u8,
                direction: f(36).round().clamp(0.0, 2.0) as u8,
            };
            s.velocity = VelocitySettings {
                on: on(40),
                drive: f(41).clamp(-1.0, 1.0),
                low: f(42).clamp(0.0, 1.0),
                high: f(43).clamp(0.0, 1.0),
                random: f(44).clamp(0.0, 1.0),
            };
        })
    }

    fn with(mut self, f: impl FnOnce(&mut Self)) -> Self {
        f(&mut self);
        self
    }
}

pub use ripple_device_sdk::FxClock;

// ---- Pure arithmetic ----

/// `pitch` moved to the nearest note of the scale (`root`, `mask`); halfway, the lower one.
pub fn snap_to_scale(pitch: u8, root: u8, mask: u16) -> u8 {
    let mask = mask | 1;
    let inside = |p: i32| mask & (1 << (p - root as i32).rem_euclid(12)) != 0;
    let p = pitch as i32;
    for d in 0..12 {
        for q in [p - d, p + d] {
            if (0..128).contains(&q) && inside(q) {
                return q as u8;
            }
        }
    }
    pitch
}

/// A velocity (0..1) bent by `drive` (-1..1), into `low..high`.
pub fn shape_velocity(v: f32, drive: f32, low: f32, high: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    let shaped = v.powf(4f32.powf(-drive.clamp(-1.0, 1.0)));
    low + (high - low) * shaped
}

/// The arpeggiator's `step`-th note, given its held notes in the order they went down
/// (`played`) and sorted by pitch (`sorted`, the same notes), climbing `octaves`; `roll` picks
/// for [`Style::Random`]. The index into `played`, and the octaves above it.
pub fn arp_pick(
    style: Style,
    played_len: usize,
    sorted: &[u8],
    played: &[u8],
    octaves: u8,
    step: u32,
    roll: u32,
) -> Option<u8> {
    let n = played_len.min(sorted.len()).min(played.len());
    if n == 0 {
        return None;
    }
    let len = n * octaves.max(1) as usize;
    let step = step as usize;
    let idx = match style {
        Style::Up | Style::Played => step % len,
        Style::Down => len - 1 - step % len,
        Style::UpDown => {
            if len == 1 {
                0
            } else {
                let period = 2 * len - 2;
                let s = step % period;
                if s < len {
                    s
                } else {
                    period - s
                }
            }
        }
        Style::Random => roll as usize % len,
    };
    let base = if style == Style::Played {
        played[idx % n]
    } else {
        sorted[idx % n]
    };
    let p = base as usize + 12 * (idx / n);
    (p < 128).then_some(p as u8)
}

/// A small, fast random number generator (xorshift32).
#[derive(Debug, Clone, Copy)]
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    /// 0..1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// Puts an event in `out` while there is room.
#[inline]
fn push(out: &mut Vec<NoteEvent>, e: NoteEvent) {
    if out.len() < out.capacity() {
        out.push(e);
    }
}

const NONE: u8 = 255;

// ---- The devices' state ----

#[derive(Debug, Clone)]
struct Arp {
    /// Held notes in the order they went down: pitch and velocity.
    held: [(u8, f32); ARP_NOTES],
    count: usize,
    /// Keys physically down (with hold, `held` keeps notes after their keys go up).
    down: u32,
    step: u32,
    /// The last grid step played (none after a reset).
    last: Option<i64>,
    /// Where the grid starts, in quarter notes: zero while rolling; when stopped, the moment
    /// the first key went down, so it plays at once.
    origin: f64,
    /// The note sounding and the clock frame it ends on.
    sounding: Option<(u8, u64)>,
    rng: Rng,
}

impl Default for Arp {
    fn default() -> Self {
        Self {
            held: [(0, 0.0); ARP_NOTES],
            count: 0,
            down: 0,
            step: 0,
            last: None,
            origin: 0.0,
            sounding: None,
            rng: Rng(0x9e37_79b9),
        }
    }
}

impl Arp {
    fn reset(&mut self) {
        self.count = 0;
        self.down = 0;
        self.step = 0;
        self.last = None;
        self.sounding = None;
    }

    fn key(&mut self, e: &NoteEvent, s: &ArpSettings, q: f64) {
        if e.on {
            if s.hold && self.down == 0 {
                self.count = 0; // a new chord takes the place of the one held
            }
            self.down += 1;
            if self.held[..self.count].iter().any(|h| h.0 == e.pitch) {
                return;
            }
            if self.count == 0 {
                self.step = 0;
                self.last = None;
                self.origin = q;
            }
            if self.count < ARP_NOTES {
                self.held[self.count] = (e.pitch, e.velocity);
                self.count += 1;
            }
        } else {
            self.down = self.down.saturating_sub(1);
            if !s.hold {
                self.release(e.pitch);
            }
        }
    }

    fn release(&mut self, pitch: u8) {
        if let Some(i) = self.held[..self.count].iter().position(|h| h.0 == pitch) {
            self.held.copy_within(i + 1..self.count, i);
            self.count -= 1;
        }
    }

    /// Plays one step at block frame `at` (clock frame `clock + at`).
    fn step(&mut self, s: &ArpSettings, at: u32, clock: u64, beat: f64, out: &mut Vec<NoteEvent>) {
        if let Some((p, _)) = self.sounding.take() {
            push(out, NoteEvent::note(at, false, p, 0.0));
        }
        if self.count == 0 {
            return;
        }
        let mut played = [0u8; ARP_NOTES];
        let mut sorted = [0u8; ARP_NOTES];
        for (i, h) in self.held[..self.count].iter().enumerate() {
            played[i] = h.0;
            sorted[i] = h.0;
        }
        sorted[..self.count].sort_unstable();
        let roll = self.rng.next();
        let pick = arp_pick(
            s.style,
            self.count,
            &sorted[..self.count],
            &played[..self.count],
            s.octaves,
            self.step,
            roll,
        );
        self.step = self.step.wrapping_add(1);
        let Some(p) = pick else { return };
        let base = p % 12;
        let v = self.held[..self.count]
            .iter()
            .find(|h| h.0 % 12 == base && h.0 <= p)
            .map_or(0.8, |h| h.1);
        push(out, NoteEvent::note(at, true, p, v));
        let len = ((s.gate as f64 * s.rate as f64 * beat) as u64).max(1);
        self.sounding = Some((p, clock + at as u64 + len));
    }

    fn run(&mut self, s: &ArpSettings, input: &[NoteEvent], out: &mut Vec<NoteEvent>, c: &FxClock) {
        let rate = s.rate.max(1.0 / 64.0) as f64;
        let per_frame = 1.0 / c.beat.max(1.0);
        let n = c.frames as u64;
        let mut i = 0;
        let mut f: u64 = 0; // frames before this are done
        loop {
            let q_at = |frame: u64| c.quarters + frame as f64 * per_frame;
            // The next grid step at or after frame f.
            let origin = if c.rolling { 0.0 } else { self.origin };
            let mut k = ((q_at(f) - origin) / rate - 1e-9).ceil() as i64;
            if let Some(last) = self.last {
                k = k.max(last + 1);
            }
            let step_q = origin + k as f64 * rate;
            // Floored (with room for rounding): a step is played in the block its beat falls in.
            let step_at = ((step_q - c.quarters) / per_frame + 1e-6).max(0.0).floor() as u64;
            let step_at = if self.count > 0 {
                step_at.max(f)
            } else {
                u64::MAX
            };
            let in_at = input.get(i).map_or(u64::MAX, |e| e.at as u64);
            let off_at = self
                .sounding
                .map_or(u64::MAX, |(_, end)| end.saturating_sub(c.clock).max(f));
            let next = in_at.min(step_at).min(off_at);
            if next >= n {
                break;
            }
            if in_at == next {
                let e = input[i];
                i += 1;
                if e.is_note() {
                    self.key(&e, s, q_at(e.at as u64));
                } else {
                    push(out, e);
                }
            } else if off_at == next {
                if let Some((p, _)) = self.sounding.take() {
                    push(out, NoteEvent::note(next as u32, false, p, 0.0));
                }
            } else {
                self.last = Some(k);
                self.step(s, next as u32, c.clock, c.beat, out);
            }
            f = next;
        }
        // Inputs past the block's frames (none should be) still count.
        for e in &input[i..] {
            if e.is_note() {
                self.key(e, s, c.quarters);
            } else {
                push(out, *e);
            }
        }
    }

    fn busy(&self) -> bool {
        self.count > 0 || self.sounding.is_some()
    }
}

/// For devices that move a note's pitch: what each key became, so its note-off matches.
#[derive(Debug, Clone)]
struct PitchMap {
    to: [u8; 128],
}

impl Default for PitchMap {
    fn default() -> Self {
        Self { to: [NONE; 128] }
    }
}

impl PitchMap {
    fn run(&mut self, input: &[NoteEvent], out: &mut Vec<NoteEvent>, mut f: impl FnMut(u8) -> u8) {
        for e in input {
            if !e.is_note() {
                push(out, *e);
                continue;
            }
            let k = e.pitch as usize & 127;
            if e.on {
                if self.to[k] != NONE {
                    push(out, NoteEvent::note(e.at, false, self.to[k], 0.0));
                }
                let p = f(e.pitch).min(127);
                self.to[k] = p;
                push(out, NoteEvent { pitch: p, ..*e });
            } else {
                let p = std::mem::replace(&mut self.to[k], NONE);
                push(
                    out,
                    NoteEvent {
                        pitch: if p == NONE { e.pitch } else { p },
                        ..*e
                    },
                );
            }
        }
    }
}

#[derive(Debug, Clone)]
struct Chord {
    /// The notes each key sounds (itself first).
    notes: [[u8; CHORD_NOTES + 1]; 128],
    /// How many keys hold each output note: it ends when the last lets go.
    count: [u8; 128],
}

impl Default for Chord {
    fn default() -> Self {
        Self {
            notes: [[NONE; CHORD_NOTES + 1]; 128],
            count: [0; 128],
        }
    }
}

impl Chord {
    fn run(&mut self, s: &ChordSettings, input: &[NoteEvent], out: &mut Vec<NoteEvent>) {
        for e in input {
            if !e.is_note() {
                push(out, *e);
                continue;
            }
            let k = e.pitch as usize & 127;
            if e.on {
                self.off(k, e.at, out);
                let mut list = [NONE; CHORD_NOTES + 1];
                let mut len = 0;
                for shift in std::iter::once(0).chain(s.shifts.iter().copied().filter(|&x| x != 0))
                {
                    let p = e.pitch as i32 + shift as i32;
                    if !(0..128).contains(&p) || list[..len].contains(&(p as u8)) {
                        continue;
                    }
                    list[len] = p as u8;
                    len += 1;
                    let c = &mut self.count[p as usize];
                    *c = c.saturating_add(1);
                    push(
                        out,
                        NoteEvent {
                            pitch: p as u8,
                            ..*e
                        },
                    );
                }
                self.notes[k] = list;
            } else if self.notes[k][0] == NONE {
                push(out, *e);
            } else {
                self.off(k, e.at, out);
            }
        }
    }

    fn off(&mut self, k: usize, at: u32, out: &mut Vec<NoteEvent>) {
        let list = std::mem::replace(&mut self.notes[k], [NONE; CHORD_NOTES + 1]);
        for &p in list.iter().take_while(|&&p| p != NONE) {
            let c = &mut self.count[p as usize];
            *c = c.saturating_sub(1);
            if *c == 0 {
                push(out, NoteEvent::note(at, false, p, 0.0));
            }
        }
    }
}

#[derive(Debug, Clone)]
struct Length {
    /// The clock frame each note ends on (u64::MAX: not sounding).
    ends: [u64; 128],
    sounding: u32,
}

impl Default for Length {
    fn default() -> Self {
        Self {
            ends: [u64::MAX; 128],
            sounding: 0,
        }
    }
}

impl Length {
    fn run(
        &mut self,
        s: &LengthSettings,
        input: &[NoteEvent],
        out: &mut Vec<NoteEvent>,
        c: &FxClock,
    ) {
        let len = ((s.beats as f64 * c.beat) as u64).max(1);
        for e in input {
            if !e.is_note() {
                push(out, *e);
                continue;
            }
            if !e.on {
                continue; // the length decides, not the key
            }
            let k = e.pitch as usize & 127;
            let now = c.clock + e.at as u64;
            if self.ends[k] != u64::MAX {
                // Still sounding: it ends here (or earlier) before it starts again.
                let at = self.ends[k].saturating_sub(c.clock).min(e.at as u64);
                push(out, NoteEvent::note(at as u32, false, e.pitch, 0.0));
            } else {
                self.sounding += 1;
            }
            push(out, *e);
            self.ends[k] = now + len;
        }
        if self.sounding > 0 {
            let end = c.clock + c.frames as u64;
            for (p, t) in self.ends.iter_mut().enumerate() {
                if *t < end {
                    let at = t.saturating_sub(c.clock);
                    push(out, NoteEvent::note(at as u32, false, p as u8, 0.0));
                    *t = u64::MAX;
                    self.sounding -= 1;
                }
            }
        }
    }
}

/// A track's MIDI effects as they run: their settings and state.
#[derive(Debug, Clone)]
pub struct MidiFx {
    settings: MidiFxSettings,
    /// Any device runs (cached from the settings).
    on: bool,
    arp: Arp,
    chord: Chord,
    scale: PitchMap,
    random: PitchMap,
    length: Length,
    rng: Rng,
    /// Notes sounding at the end of the chain, so a change to the chain can end them.
    sounding: [bool; 128],
    /// The chain changed: end what it left sounding before the next block.
    flush: bool,
}

impl Default for MidiFx {
    fn default() -> Self {
        Self {
            settings: MidiFxSettings::default(),
            on: false,
            arp: Arp::default(),
            chord: Chord::default(),
            scale: PitchMap::default(),
            random: PitchMap::default(),
            length: Length::default(),
            rng: Rng(0x2545_f491),
            sounding: [false; 128],
            flush: false,
        }
    }
}

impl MidiFx {
    pub fn settings(&self) -> &MidiFxSettings {
        &self.settings
    }

    /// New settings. When which devices run (or their order) changes, the notes the chain
    /// left sounding end at the next block, and every device starts afresh.
    pub fn set(&mut self, s: &MidiFxSettings) {
        let shape = |x: &MidiFxSettings| {
            let mut runs = [false; KINDS];
            for (r, k) in runs.iter_mut().zip(Kind::ALL) {
                *r = x.runs(k);
            }
            (
                x.order,
                x.len,
                runs,
                x.chord.shifts,
                x.scale,
                x.random.interval,
            )
        };
        if shape(s) != shape(&self.settings) {
            self.flush = true;
        }
        if self.settings.arp.hold && !s.arp.hold && self.arp.down == 0 {
            self.arp.count = 0; // hold let go with no key down: the latched chord ends
        }
        self.settings = *s;
        self.on = s.any();
    }

    /// Whether the stage has anything to do this block.
    pub fn active(&self) -> bool {
        self.on || self.flush
    }

    /// Whether it may still make notes with nothing coming in (an arpeggio, a note held for its
    /// length): the track keeps running.
    pub fn busy(&self) -> bool {
        self.on && (self.arp.busy() || self.length.sounding > 0)
    }

    /// Forgets every held note (the transport stopped, jumped or looped; the instrument lets
    /// go of what sounds).
    pub fn reset(&mut self) {
        self.arp.reset();
        self.chord = Chord::default();
        self.scale = PitchMap::default();
        self.random = PitchMap::default();
        self.length = Length::default();
        self.sounding = [false; 128];
    }

    /// Runs the block's events (`events`, in time order, `at` inside the block) through the
    /// devices in order; the result is left in `events`, in time order. `spare` and `scratch`
    /// are buffers with the same capacity as `events`.
    pub fn process(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        if std::mem::take(&mut self.flush) {
            // End what the chain left sounding, ahead of this block's events.
            spare.clear();
            for (p, s) in self.sounding.iter_mut().enumerate() {
                if std::mem::take(s) {
                    push(spare, NoteEvent::note(0, false, p as u8, 0.0));
                }
            }
            spare.extend_from_slice(&events[..events.len().min(spare.capacity() - spare.len())]);
            std::mem::swap(events, spare);
            self.reset();
        }
        let s = self.settings;
        for &kind in s.order() {
            if !s.runs(kind) {
                continue;
            }
            spare.clear();
            let mut sort = false;
            match kind {
                Kind::Arp => {
                    self.arp.run(&s.arp, events, spare, clock);
                    sort = true;
                }
                Kind::Chord => self.chord.run(&s.chord, events, spare),
                Kind::Scale => {
                    let (root, mask) = (s.scale.root, s.scale.mask);
                    self.scale
                        .run(events, spare, |p| snap_to_scale(p, root, mask));
                }
                Kind::Length => {
                    self.length.run(&s.length, events, spare, clock);
                    sort = true;
                }
                Kind::Random => {
                    let r = s.random;
                    let rng = &mut self.rng;
                    self.random.run(events, spare, |p| {
                        if rng.unit() >= r.chance {
                            return p;
                        }
                        let step = 1 + (rng.next() % r.choices.max(1) as u32) as i32;
                        let down = match r.direction {
                            0 => false,
                            1 => true,
                            _ => rng.next() & 1 == 1,
                        };
                        let shift = step * r.interval as i32 * if down { -1 } else { 1 };
                        (p as i32 + shift).clamp(0, 127) as u8
                    });
                }
                Kind::Velocity => {
                    let v = s.velocity;
                    for e in events.iter() {
                        let mut e = *e;
                        if e.is_note() && e.on {
                            let mut x = shape_velocity(e.velocity, v.drive, v.low, v.high);
                            if v.random > 0.0 {
                                x += (self.rng.unit() - 0.5) * v.random;
                            }
                            e.velocity = x.clamp(1.0 / 127.0, 1.0);
                        }
                        push(spare, e);
                    }
                }
            }
            if sort {
                let n = spare.len();
                crate::dsp::sort_stable_by_key(spare, &mut scratch[..n.max(1)], |e| (e.at, e.on));
            }
            std::mem::swap(events, spare);
        }
        for e in events.iter() {
            if e.kind == EventKind::Note {
                self.sounding[e.pitch as usize & 127] = e.on;
            }
        }
    }
}

// ---- One MIDI effect as a device ----

/// One MIDI effect as a free-chain device (`crate::kinds::midi_arp` and the five after it): this
/// stage with that effect alone. Its numbers are the effect's part of
/// [`MidiFxSettings::from_floats`]'s, from where that part starts. Nothing here counts frames in
/// seconds (every time is in beats of [`FxClock`]), so it runs at any sample rate as it is.
pub struct MidiFxUnit {
    fx: Box<MidiFx>,
    kind: usize,
}

/// Where each MIDI effect's numbers start in [`MidiFxSettings::from_floats`]'s list.
const MIDI_AT: [usize; KINDS] = [8, 16, 24, 28, 32, 40];

impl MidiFxUnit {
    /// The stage with effect `kind` (0 arpeggiator .. 5 velocity) alone (control side).
    pub fn new(kind: usize) -> Self {
        Self {
            fx: Box::default(),
            kind,
        }
    }
}

impl crate::chain::Unit for MidiFxUnit {
    fn set(&mut self, v: &[f32]) {
        let mut all = [0.0f32; MIDIFX_FLOATS];
        all[0] = 1.0;
        all[1] = self.kind as f32;
        let at = MIDI_AT[self.kind];
        let n = (all.len() - at).min(8).min(v.len());
        all[at..at + n].copy_from_slice(&v[..n]);
        self.fx.set(&MidiFxSettings::from_floats(&all));
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        self.fx.process(events, spare, scratch, clock);
    }
    fn midi_active(&self) -> bool {
        self.fx.active()
    }
    fn midi_busy(&self) -> bool {
        self.fx.busy()
    }
    fn midi_reset(&mut self) {
        self.fx.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEAT: f64 = 24_000.0; // 120 bpm

    fn bufs() -> (Vec<NoteEvent>, Vec<NoteEvent>, Vec<NoteEvent>) {
        (
            Vec::with_capacity(256),
            Vec::with_capacity(256),
            vec![NoteEvent::note(0, false, 0, 0.0); 256],
        )
    }

    fn arp_fx(style: Style, rate: f32, gate: f32, octaves: u8) -> MidiFx {
        let mut fx = MidiFx::default();
        let mut s = MidiFxSettings::default().with_order(&[Kind::Arp]);
        s.arp = ArpSettings {
            on: true,
            style,
            rate,
            gate,
            octaves,
            hold: false,
        };
        fx.set(&s);
        fx.flush = false;
        fx
    }

    /// Runs `blocks` blocks of `n` frames rolling from the song's start, feeding `input` in the
    /// first; returns every event with its frame from the start.
    fn run(fx: &mut MidiFx, input: &[NoteEvent], n: usize, blocks: usize) -> Vec<(u64, NoteEvent)> {
        let (mut ev, mut spare, mut scratch) = bufs();
        let mut all = Vec::new();
        for b in 0..blocks {
            ev.clear();
            if b == 0 {
                ev.extend_from_slice(input);
            }
            let clock = FxClock {
                clock: (b * n) as u64,
                quarters: (b * n) as f64 / BEAT,
                beat: BEAT,
                rolling: true,
                frames: n,
            };
            fx.process(&mut ev, &mut spare, &mut scratch, &clock);
            all.extend(ev.iter().map(|e| ((b * n) as u64 + e.at as u64, *e)));
        }
        all
    }

    fn ons(events: &[(u64, NoteEvent)]) -> Vec<(u64, u8)> {
        events
            .iter()
            .filter(|(_, e)| e.on)
            .map(|(t, e)| (*t, e.pitch))
            .collect()
    }

    #[test]
    fn arp_plays_up_on_the_grid_at_its_rate() {
        let mut fx = arp_fx(Style::Up, 0.25, 0.5, 1);
        let chord = [
            NoteEvent::note(0, true, 64, 0.8),
            NoteEvent::note(0, true, 60, 0.8),
            NoteEvent::note(0, true, 67, 0.8),
        ];
        let out = run(&mut fx, &chord, 1000, 30);
        let step = (BEAT / 4.0) as u64; // a sixteenth: 6000 frames
        let got = ons(&out);
        assert_eq!(
            &got[..5],
            &[
                (0, 60),
                (step, 64),
                (2 * step, 67),
                (3 * step, 60),
                (4 * step, 64)
            ]
        );
        // Each note ends half a step later, before the next starts.
        let first_off = out.iter().find(|(_, e)| !e.on).unwrap();
        assert_eq!(
            first_off,
            &(
                step / 2,
                NoteEvent::note((step / 2 % 1000) as u32, false, 60, 0.0)
            )
        );
    }

    #[test]
    fn arp_styles_order_the_notes() {
        let sorted = [60, 64, 67];
        let played = [64, 60, 67];
        let seq = |style, oct| {
            (0..8)
                .map(|s| arp_pick(style, 3, &sorted, &played, oct, s, 0).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(seq(Style::Up, 1), [60, 64, 67, 60, 64, 67, 60, 64]);
        assert_eq!(seq(Style::Down, 1), [67, 64, 60, 67, 64, 60, 67, 64]);
        assert_eq!(seq(Style::UpDown, 1), [60, 64, 67, 64, 60, 64, 67, 64]);
        assert_eq!(seq(Style::Played, 1), [64, 60, 67, 64, 60, 67, 64, 60]);
        assert_eq!(seq(Style::Up, 2), [60, 64, 67, 72, 76, 79, 60, 64]);
        // Random stays among the notes and their octaves.
        for r in 0..20 {
            let p = arp_pick(Style::Random, 3, &sorted, &played, 2, 0, r).unwrap();
            assert!([60, 64, 67, 72, 76, 79].contains(&p));
        }
        assert_eq!(arp_pick(Style::Up, 0, &[], &[], 1, 0, 0), None);
    }

    #[test]
    fn arp_stops_when_the_keys_go_up_and_holds_with_hold() {
        let mut fx = arp_fx(Style::Up, 0.5, 0.5, 1);
        let step = (BEAT / 2.0) as u64;
        let (mut ev, mut spare, mut scratch) = bufs();
        let mut clock = FxClock {
            clock: 0,
            quarters: 0.0,
            beat: BEAT,
            rolling: true,
            frames: step as usize,
        };
        ev.push(NoteEvent::note(0, true, 60, 0.8));
        fx.process(&mut ev, &mut spare, &mut scratch, &clock);
        assert_eq!(ev.iter().filter(|e| e.on).count(), 1);
        // Key up: the sounding note ends, nothing more plays.
        clock.clock = step;
        clock.quarters = 0.5;
        ev.clear();
        ev.push(NoteEvent::note(0, false, 60, 0.0));
        fx.process(&mut ev, &mut spare, &mut scratch, &clock);
        assert!(ev.iter().all(|e| !e.on));
        assert!(!fx.busy());
        // With hold the chord plays on after the keys go up.
        let mut s = *fx.settings();
        s.arp.hold = true;
        fx.set(&s);
        let out = run(
            &mut fx,
            &[
                NoteEvent::note(0, true, 60, 0.8),
                NoteEvent::note(10, false, 60, 0.0),
            ],
            1000,
            60,
        );
        assert!(ons(&out).len() >= 4, "{:?}", ons(&out));
        assert!(fx.busy());
    }

    #[test]
    fn arp_starts_at_once_when_stopped() {
        let mut fx = arp_fx(Style::Up, 0.25, 0.5, 1);
        let (mut ev, mut spare, mut scratch) = bufs();
        let clock = FxClock {
            clock: 12_345,
            quarters: 7.31,
            beat: BEAT,
            rolling: false,
            frames: 512,
        };
        ev.push(NoteEvent::note(100, true, 60, 0.8));
        fx.process(&mut ev, &mut spare, &mut scratch, &clock);
        assert_eq!(ev.iter().find(|e| e.on).map(|e| e.at), Some(100));
    }

    #[test]
    fn chord_adds_its_notes_and_ends_them_with_the_key() {
        let mut fx = MidiFx::default();
        let mut s = MidiFxSettings::default().with_order(&[Kind::Chord]);
        s.chord = ChordSettings {
            on: true,
            shifts: [4, 7, 0, 0, 0, 0],
        };
        fx.set(&s);
        let out = run(
            &mut fx,
            &[
                NoteEvent::note(0, true, 60, 0.5),
                NoteEvent::note(50, false, 60, 0.0),
            ],
            100,
            1,
        );
        let ons: Vec<_> = out
            .iter()
            .filter(|(_, e)| e.on)
            .map(|(_, e)| (e.pitch, e.velocity))
            .collect();
        assert_eq!(ons, [(60, 0.5), (64, 0.5), (67, 0.5)]);
        let offs: Vec<_> = out
            .iter()
            .filter(|(_, e)| !e.on)
            .map(|(t, e)| (*t, e.pitch))
            .collect();
        assert_eq!(offs, [(50, 60), (50, 64), (50, 67)]);
        // Two keys sharing a note: it ends with the last.
        let out = run(
            &mut fx,
            &[
                NoteEvent::note(0, true, 60, 0.5),
                NoteEvent::note(0, true, 67, 0.5),
                NoteEvent::note(10, false, 60, 0.0),
            ],
            100,
            1,
        );
        let offs: Vec<_> = out
            .iter()
            .filter(|(_, e)| !e.on)
            .map(|(_, e)| e.pitch)
            .collect();
        assert_eq!(offs, [60, 64], "67 is still held by its own key");
    }

    #[test]
    fn scale_snaps_to_the_nearest_note_and_ends_the_snapped_one() {
        let major = 0b1010_1011_0101;
        assert_eq!(snap_to_scale(61, 0, major), 60); // C# to C (halfway: down)
        assert_eq!(snap_to_scale(66, 0, major), 65); // F# to F
        assert_eq!(snap_to_scale(64, 0, major), 64);
        // D major: C goes to C#... halfway between B and C#: down to B.
        assert_eq!(snap_to_scale(60, 2, major), 59);
        assert_eq!(snap_to_scale(63, 2, major), 62);
        let mut fx = MidiFx::default();
        let mut s = MidiFxSettings::default().with_order(&[Kind::Scale]);
        s.scale = ScaleSettings {
            on: true,
            root: 0,
            mask: major,
        };
        fx.set(&s);
        let out = run(
            &mut fx,
            &[
                NoteEvent::note(0, true, 61, 0.5),
                NoteEvent::note(9, false, 61, 0.0),
            ],
            100,
            1,
        );
        assert_eq!(
            out.iter().map(|(_, e)| (e.on, e.pitch)).collect::<Vec<_>>(),
            [(true, 60), (false, 60)]
        );
    }

    #[test]
    fn note_length_ends_notes_on_their_length() {
        let mut fx = MidiFx::default();
        let mut s = MidiFxSettings::default().with_order(&[Kind::Length]);
        s.length = LengthSettings {
            on: true,
            beats: 0.5,
        };
        fx.set(&s);
        let out = run(
            &mut fx,
            &[
                NoteEvent::note(5, true, 60, 0.5),
                NoteEvent::note(6, false, 60, 0.0),
            ],
            1000,
            20,
        );
        let got: Vec<_> = out.iter().map(|(t, e)| (*t, e.on)).collect();
        assert_eq!(got, [(5, true), (5 + BEAT as u64 / 2, false)]);
        assert!(!fx.busy());
    }

    #[test]
    fn velocity_and_random_stay_in_range() {
        assert!((shape_velocity(0.5, 0.0, 0.0, 1.0) - 0.5).abs() < 1e-6);
        assert!(shape_velocity(0.5, 1.0, 0.0, 1.0) > 0.8);
        assert!(shape_velocity(0.5, -1.0, 0.0, 1.0) < 0.1);
        assert!((shape_velocity(1.0, 0.0, 0.2, 0.6) - 0.6).abs() < 1e-6);
        let mut fx = MidiFx::default();
        let mut s = MidiFxSettings::default().with_order(&[Kind::Random, Kind::Velocity]);
        s.random = RandomSettings {
            on: true,
            chance: 1.0,
            choices: 2,
            interval: 12,
            direction: 0,
        };
        s.velocity = VelocitySettings {
            on: true,
            drive: 0.0,
            low: 0.5,
            high: 0.5,
            random: 0.0,
        };
        fx.set(&s);
        for _ in 0..20 {
            let out = run(
                &mut fx,
                &[
                    NoteEvent::note(0, true, 60, 1.0),
                    NoteEvent::note(1, false, 60, 0.0),
                ],
                10,
                1,
            );
            let on = out[0].1;
            assert!(on.pitch == 72 || on.pitch == 84, "{}", on.pitch);
            assert!((on.velocity - 0.5).abs() < 1e-6);
            assert_eq!(out[1].1.pitch, on.pitch, "the off follows the moved note");
        }
    }

    #[test]
    fn changing_the_chain_ends_what_it_left_sounding() {
        let mut fx = MidiFx::default();
        let mut s = MidiFxSettings::default().with_order(&[Kind::Chord]);
        s.chord = ChordSettings {
            on: true,
            shifts: [7, 0, 0, 0, 0, 0],
        };
        fx.set(&s);
        run(&mut fx, &[NoteEvent::note(0, true, 60, 0.5)], 10, 1);
        s.chord.on = false;
        fx.set(&s);
        assert!(fx.active());
        let out = run(&mut fx, &[], 10, 1);
        let offs: Vec<_> = out.iter().map(|(_, e)| (e.on, e.pitch)).collect();
        assert_eq!(offs, [(false, 60), (false, 67)]);
        assert!(!fx.active());
    }

    #[test]
    fn floats_round_trip_into_settings() {
        let mut v = [0.0f32; MIDIFX_FLOATS];
        v[0] = 3.0;
        v[1..4].copy_from_slice(&[5.0, 0.0, 5.0]); // a repeat is dropped
        v[8..14].copy_from_slice(&[1.0, 2.0, 0.5, 0.75, 9.0, 1.0]);
        v[16] = 1.0;
        v[17] = 4.0;
        v[24..27].copy_from_slice(&[1.0, 14.0, 0b1010_1011_0101 as f32]);
        v[40..45].copy_from_slice(&[1.0, 0.5, 0.1, 0.9, 0.2]);
        let s = MidiFxSettings::from_floats(&v);
        assert_eq!(s.order(), &[Kind::Velocity, Kind::Arp]);
        assert_eq!(s.arp.style, Style::UpDown);
        assert_eq!(s.arp.octaves, 4);
        assert!(s.arp.hold && s.arp.on);
        assert_eq!(s.scale.root, 11);
        assert!(s.runs(Kind::Arp) && s.runs(Kind::Velocity) && !s.runs(Kind::Chord));
        assert!(MidiFxSettings::from_floats(&[f32::NAN; 3])
            .order()
            .is_empty());
    }
}
