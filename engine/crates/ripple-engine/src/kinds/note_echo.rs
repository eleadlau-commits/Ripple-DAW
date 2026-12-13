//! Note Echo: a MIDI delay. Each note comes back as echoes, a delay apart (a note value on the
//! song's grid, or ms), each softer by Feedback and moved by Pitch semitones from the one
//! before, up to Repeats of them, until they fall under Floor. Each echo lasts as long as the
//! note it echoes was held. Thru lets the played note through as well (off: only the echoes).
//!
//! Every echo is kept in a queue of fixed size by the engine frame it is due on, so echoes run
//! across blocks, the transport stopping included; an echo is only started when there is room
//! for its end, so no echo is ever left hanging. When the transport stops or jumps, the echoes
//! not yet started are dropped and every started one ends at once.
//!
//! Sources: the behaviour follows Ableton's "Note Echo" device as Live 12 Suite's public
//! documentation describes it (no code).

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::kinds::midi_pitch::{push, sort_events};
use crate::midifx::FxClock;
use crate::NoteEvent;

/// Its code: saved by the page in songs (`core/devices/note-echo.js` has the same). Never
/// change it.
pub const CODE: u16 = 42;
pub const FLOATS: usize = ECHO_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/noteEcho.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 42,
    key: "noteEcho",
    name: "Note Echo",
    role: crate::chain::Role::Midi,
    about: "Repeats each note as MIDI, a set time apart (a note value when synced). Each repeat is quieter by Feedback and can move in pitch, until it falls below the floor or the repeats run out. Thru lets the note you played sound as well.",
    fields: &[
        Field::flag("on", "On", true),
        Field::flag("sync", "Sync", true),
        Field::linear("beats", "Beats", 0.03125, 8.0, 0.5, ""),
        Field::linear("ms", "Ms", 1.0, 4000.0, 250.0, ""),
        Field::linear("feedback", "Feedback", 0.0, 1.0, 0.6, "%")
            .param("Note Echo feedback"),
        Field::int("pitch", "Pitch", -24.0, 24.0, 0.0),
        Field::int("repeats", "Repeats", 1.0, 16.0, 4.0),
        Field::flag("thru", "Thru", true),
        Field::linear("floor", "Floor", 0.0, 1.0, 0.05, "%")
            .param("Note Echo floor"),
    ],
    presets: &[
        ("Eighth Echoes", &[("beats", Value::Num(0.5)), ("feedback", Value::Num(0.7)), ("repeats", Value::Num(6.0))]),
        ("Dotted Bounce", &[("beats", Value::Num(0.75)), ("feedback", Value::Num(0.6))]),
        ("Rising Octaves", &[("beats", Value::Num(0.25)), ("pitch", Value::Num(12.0)), ("repeats", Value::Num(3.0)), ("feedback", Value::Num(0.8))]),
        ("Fifths Down", &[("beats", Value::Num(0.5)), ("pitch", Value::Num(-7.0)), ("repeats", Value::Num(4.0))]),
    ],
    check: Check {
        card: "note-echo",
        heard: &[],
    },
    round_trip: Some(|v| EchoSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "noteEcho", FLOATS, Role::Midi, |m| {
    Box::new(NoteEchoUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub const ECHO_FLOATS: usize = 9;
/// The queue: echoes due (starts and ends), plus the ends promised to notes still held.
pub const QUEUE: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EchoSettings {
    pub on: bool,
    pub sync: bool,
    pub beats: f32,
    pub ms: f32,
    /// Each echo's velocity against the one before (0..1).
    pub feedback: f32,
    /// Semitones each echo moves from the one before (-24..24).
    pub pitch: i32,
    pub repeats: u32,
    /// The played note passes too.
    pub thru: bool,
    /// Echoes softer than this (velocity 0..1) are not played.
    pub floor: f32,
}

impl Default for EchoSettings {
    fn default() -> Self {
        Self {
            on: true,
            sync: true,
            beats: 0.5,
            ms: 250.0,
            feedback: 0.6,
            pitch: 0,
            repeats: 4,
            thru: true,
            floor: 0.05,
        }
    }
}

impl EchoSettings {
    /// on, sync, beats, ms, feedback, pitch, repeats, thru, floor.
    pub fn to_floats(&self) -> [f32; ECHO_FLOATS] {
        [
            self.on as u32 as f32,
            self.sync as u32 as f32,
            self.beats,
            self.ms,
            self.feedback,
            self.pitch as f32,
            self.repeats as f32,
            self.thru as u32 as f32,
            self.floor,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            sync: at(1) >= 0.5,
            beats: at(2).clamp(1.0 / 32.0, 8.0),
            ms: at(3).clamp(1.0, 4000.0),
            feedback: at(4).clamp(0.0, 1.0),
            pitch: at(5).round().clamp(-24.0, 24.0) as i32,
            repeats: at(6).round().clamp(1.0, 16.0) as u32,
            thru: at(7) >= 0.5,
            floor: at(8).clamp(0.0, 1.0),
        }
    }

    /// The echo spacing, frames at sample rate `fs`.
    pub fn delay_frames(&self, beat: f64, fs: f64) -> u64 {
        let d = if self.sync {
            self.beats as f64 * beat
        } else {
            self.ms as f64 * 0.001 * fs
        };
        d.round().max(1.0) as u64
    }
}

/// The echoes of a note of `velocity` at `pitch`: how many (each k = 1..=n at velocity
/// `velocity · feedback^k`, pitch `pitch + k · step`).
pub fn echo_count(s: &EchoSettings, pitch: u8, velocity: f32) -> u32 {
    let mut n = 0;
    let mut v = velocity;
    for k in 1..=s.repeats {
        v *= s.feedback;
        let p = pitch as i32 + k as i32 * s.pitch;
        if v < s.floor.max(1.0 / 127.0) || !(0..=127).contains(&p) {
            break;
        }
        n = k;
    }
    n
}

#[derive(Debug, Clone, Copy, Default)]
struct Due {
    at: u64,
    on: bool,
    pitch: u8,
    velocity: f32,
}

/// How a held note was echoed, for its end: how many, the step and the spacing.
#[derive(Debug, Clone, Copy, Default)]
struct Echoed {
    count: u8,
    step: i8,
    every: u64,
}

pub struct NoteEchoUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: EchoSettings,
    queue: Box<[Due; QUEUE]>,
    len: usize,
    /// Ends promised to notes still held (room kept for them in the queue).
    promised: usize,
    held: [Echoed; 128],
}

impl Default for NoteEchoUnit {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: EchoSettings::default(),
            queue: Box::new([Due::default(); QUEUE]),
            len: 0,
            promised: 0,
            held: [Echoed::default(); 128],
        }
    }
}

impl NoteEchoUnit {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    fn add(&mut self, d: Due) {
        if self.len < QUEUE {
            self.queue[self.len] = d;
            self.len += 1;
        }
    }

    /// Schedules the ends of a held note's echoes from `from`, each its spacing apart (or all at
    /// once, `now`).
    fn ends_of(&mut self, pitch: u8, from: u64, now: bool) {
        let mut h = std::mem::take(&mut self.held[pitch as usize & 127]);
        if now {
            h.every = 0;
        }
        self.promised -= h.count as usize;
        for k in 1..=h.count as u64 {
            let p = (pitch as i32 + k as i32 * h.step as i32).clamp(0, 127) as u8;
            self.add(Due { at: from + k * h.every, on: false, pitch: p, velocity: 0.0 });
        }
    }
}

impl Unit for NoteEchoUnit {
    fn set(&mut self, v: &[f32]) {
        self.s = EchoSettings::from_floats(&clean::<FLOATS>(v));
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        let s = self.s;
        let now = clock.clock;
        let every = s.delay_frames(clock.beat, self.fs as f64);
        spare.clear();
        for e in events.iter() {
            if e.is_note() {
                let at = now + e.at as u64;
                let i = e.pitch as usize & 127;
                if self.held[i].count > 0 {
                    // A new start (or the end) of a held note: its echoes end from here.
                    self.ends_of(e.pitch, at, false);
                }
                if e.on {
                    let mut n = echo_count(&s, e.pitch, e.velocity);
                    // Each echo needs room for its start and its end.
                    let room = QUEUE.saturating_sub(self.len + self.promised) / 2;
                    n = n.min(room as u32);
                    let mut v = e.velocity;
                    for k in 1..=n as u64 {
                        v *= s.feedback;
                        let p = (e.pitch as i32 + k as i32 * s.pitch) as u8;
                        self.add(Due { at: at + k * every, on: true, pitch: p, velocity: v });
                    }
                    self.held[i] = Echoed { count: n as u8, step: s.pitch as i8, every };
                    self.promised += n as usize;
                }
                if !s.thru {
                    continue;
                }
            }
            push(spare, *e);
        }
        // Whatever falls due in this block.
        let end = now + clock.frames as u64;
        let mut k = 0;
        while k < self.len {
            let d = self.queue[k];
            if d.at < end {
                push(spare, NoteEvent::note(d.at.saturating_sub(now) as u32, d.on, d.pitch, d.velocity));
                self.len -= 1;
                self.queue[k] = self.queue[self.len];
            } else {
                k += 1;
            }
        }
        sort_events(spare, scratch);
        std::mem::swap(events, spare);
    }
    fn midi_active(&self) -> bool {
        self.s.on || self.len > 0
    }
    fn midi_busy(&self) -> bool {
        self.len > 0
    }
    fn midi_reset(&mut self) {
        // Starts not yet made are dropped; every echo that may sound ends at once.
        let mut kept = 0;
        for k in 0..self.len {
            if !self.queue[k].on {
                self.queue[kept] = Due { at: 0, ..self.queue[k] };
                kept += 1;
            }
        }
        self.len = kept;
        for p in 0..128u8 {
            if self.held[p as usize].count > 0 {
                self.ends_of(p, 0, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EventKind;

    fn block(u: &mut NoteEchoUnit, clock: u64, frames: usize, ev: &[NoteEvent]) -> Vec<NoteEvent> {
        let mut events = Vec::with_capacity(256);
        events.extend_from_slice(ev);
        let mut spare = Vec::with_capacity(256);
        let mut scratch = [NoteEvent::note(0, false, 0, 0.0); 256];
        let c = FxClock { clock, quarters: clock as f64 / 24_000.0, beat: 24_000.0, rolling: true, frames };
        u.midi(&mut events, &mut spare, &mut scratch, &c);
        events
    }

    #[test]
    fn settings_round_trip() {
        let s = EchoSettings { pitch: 7, repeats: 9, thru: false, ..Default::default() };
        assert_eq!(EchoSettings::from_floats(&s.to_floats()), s);
        assert_eq!(echo_count(&EchoSettings { feedback: 0.5, floor: 0.2, ..s }, 60, 1.0), 2);
        assert_eq!(echo_count(&EchoSettings { pitch: 12, ..s }, 100, 1.0), 2, "stops at the top");
    }

    #[test]
    fn the_repeats_land_on_the_grid_and_end_as_the_note_did() {
        // An eighth at 120 bpm is 12000 frames; a note at 0, held 3000 frames.
        let mut u = NoteEchoUnit::default();
        let s = EchoSettings { beats: 0.5, repeats: 3, feedback: 0.8, pitch: 12, floor: 0.0, ..Default::default() };
        u.set(&s.to_floats());
        let mut got = vec![];
        let mut t = 0u64;
        while t < 60_000 {
            let ev: Vec<NoteEvent> = match t {
                0 => vec![NoteEvent::note(0, true, 48, 1.0)],
                2944 => vec![NoteEvent::note(56, false, 48, 0.0)],
                _ => vec![],
            };
            for e in block(&mut u, t, 128, &ev) {
                got.push((t + e.at as u64, e.on, e.pitch, e.velocity));
            }
            t += 128;
        }
        let starts: Vec<_> = got.iter().filter(|e| e.1).map(|e| (e.0, e.2)).collect();
        assert_eq!(starts, vec![(0, 48), (12_000, 60), (24_000, 72), (36_000, 84)]);
        let ends: Vec<_> = got.iter().filter(|e| !e.1).map(|e| (e.0, e.2)).collect();
        assert_eq!(ends, vec![(3000, 48), (15_000, 60), (27_000, 72), (39_000, 84)]);
        let v: Vec<f32> = got.iter().filter(|e| e.1).map(|e| e.3).collect();
        assert!((v[2] - 0.64).abs() < 1e-5);
        assert!(!u.midi_busy());
    }

    #[test]
    fn a_reset_ends_what_sounds_and_drops_the_rest() {
        let mut u = NoteEchoUnit::default();
        u.set(&EchoSettings { beats: 0.25, repeats: 4, feedback: 1.0, floor: 0.0, ..Default::default() }.to_floats());
        block(&mut u, 0, 128, &[NoteEvent::note(0, true, 60, 1.0)]);
        // The first echo starts at 6000; the note is still held.
        let mut t = 128;
        while t < 6400 {
            block(&mut u, t, 128, &[]);
            t += 128;
        }
        u.midi_reset();
        let out = block(&mut u, t, 128, &[]);
        assert!(out.iter().all(|e| !e.on && e.kind == EventKind::Note));
        assert_eq!(out.len(), 4, "every echo's end, none of the starts");
        assert!(!u.midi_busy());
    }
}
