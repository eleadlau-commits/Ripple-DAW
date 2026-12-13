//! Pitch: a MIDI effect that transposes notes (±48 semitones) and keeps them inside a range
//! (Lowest and Range): outside it a note is blocked, folded by octaves into the range, or held
//! at its edge (Limit). A note's own expression (MPE bend, slide, pressure) follows the note to
//! where it was moved, and its end always reaches the note its start was sent as, however the
//! settings moved in between.
//!
//! Sources: the behaviour follows the "Pitch" section of Ableton's public Live 12 manual (no
//! code). Also holds [`sort_events`], the time order the engine keeps (shared by the other
//! MIDI effects of this round).

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::midifx::FxClock;
use crate::{EventKind, NoteEvent};

/// Its code: saved by the page in songs (`core/devices/midi-pitch.js` has the same). Never
/// change it.
pub const CODE: u16 = 41;
pub const FLOATS: usize = PITCH_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiPitch.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 41,
    key: "midiPitch",
    name: "Pitch",
    role: crate::chain::Role::Midi,
    about: "Transposes notes by up to four octaves either way and keeps them inside a range. A note outside Lowest and Range is blocked, folded by octaves into the range, or held at its edge. Each note’s own expression goes with it.",
    fields: &[
        Field::flag("on", "On", true),
        Field::int("pitch", "Transpose", -48.0, 48.0, 0.0)
            .with_unit("st")
            .param("Pitch transpose"),
        Field::int("lowest", "Lowest", 0.0, 127.0, 0.0),
        Field::int("range", "Range", 0.0, 127.0, 127.0),
        Field::choice("mode", "Mode", &["block", "fold", "limit"], 0),
    ],
    presets: &[
        ("Octave Up", &[("pitch", Value::Num(12.0))]),
        ("Octave Down", &[("pitch", Value::Num(-12.0))]),
        ("Bass Range", &[("lowest", Value::Num(28.0)), ("range", Value::Num(24.0)), ("mode", Value::Name("fold"))]),
        ("Fifth Up", &[("pitch", Value::Num(7.0))]),
    ],
    check: Check {
        card: "midi-pitch",
        heard: &[],
    },
    round_trip: Some(|v| PitchSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiPitch", FLOATS, Role::Midi, |_| {
    Box::<MidiPitchUnit>::default()
})
.manifest(&MANIFEST)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub const PITCH_FLOATS: usize = 5;
const NONE: u8 = 255;

/// Events in the engine's order: by frame; at one frame a note ends before one starts, and a
/// note's own expression comes after its start (as `lib.rs` sorts them).
pub fn sort_events(events: &mut [NoteEvent], scratch: &mut [NoteEvent]) {
    let n = events.len();
    if n > 1 && scratch.len() >= n {
        crate::dsp::sort_stable_by_key(events, &mut scratch[..n], |e| {
            (e.at, e.on as u8 + 2 * crate::mpe::per_note(e.kind) as u8)
        });
    }
}

/// Adds `e` if there is room.
#[inline]
pub fn push(out: &mut Vec<NoteEvent>, e: NoteEvent) {
    if out.len() < out.capacity() {
        out.push(e);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RangeMode {
    /// Notes outside the range are dropped.
    #[default]
    Block,
    /// Moved by octaves into it (to its edge when it is under an octave wide).
    Fold,
    /// Held at its nearer edge.
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchSettings {
    pub on: bool,
    /// Semitones (-48..48).
    pub pitch: i32,
    pub lowest: u8,
    /// Semitones above `lowest` the range reaches.
    pub range: u8,
    pub mode: RangeMode,
}

impl Default for PitchSettings {
    fn default() -> Self {
        Self {
            on: true,
            pitch: 0,
            lowest: 0,
            range: 127,
            mode: RangeMode::Block,
        }
    }
}

impl PitchSettings {
    /// on, pitch, lowest, range, mode (block fold limit).
    pub fn to_floats(&self) -> [f32; PITCH_FLOATS] {
        [
            self.on as u32 as f32,
            self.pitch as f32,
            self.lowest as f32,
            self.range as f32,
            self.mode as u32 as f32,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            pitch: at(1).round().clamp(-48.0, 48.0) as i32,
            lowest: at(2).round().clamp(0.0, 127.0) as u8,
            range: at(3).round().clamp(0.0, 127.0) as u8,
            mode: match at(4).round() as i32 {
                1 => RangeMode::Fold,
                2 => RangeMode::Limit,
                _ => RangeMode::Block,
            },
        }
    }
}

/// Where `pitch` goes (or `None`: blocked).
pub fn moved(s: &PitchSettings, pitch: u8) -> Option<u8> {
    let lo = s.lowest as i32;
    let hi = (lo + s.range as i32).min(127);
    let p = pitch as i32 + s.pitch;
    let p = if (lo..=hi).contains(&p) {
        p
    } else {
        match s.mode {
            RangeMode::Block => return None,
            RangeMode::Limit => p.clamp(lo, hi),
            RangeMode::Fold => {
                if hi - lo >= 11 {
                    let mut q = p;
                    while q < lo {
                        q += 12;
                    }
                    while q > hi {
                        q -= 12;
                    }
                    q
                } else {
                    p.clamp(lo, hi)
                }
            }
        }
    };
    (0..=127).contains(&p).then_some(p as u8)
}

#[derive(Debug, Clone)]
pub struct MidiPitchUnit {
    s: PitchSettings,
    /// Each held note's place: what it was sent as (or [`NONE`]).
    map: [u8; 128],
}

impl Default for MidiPitchUnit {
    fn default() -> Self {
        Self {
            s: PitchSettings::default(),
            map: [NONE; 128],
        }
    }
}

impl Unit for MidiPitchUnit {
    fn set(&mut self, v: &[f32]) {
        self.s = PitchSettings::from_floats(&clean::<FLOATS>(v));
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        _clock: &FxClock,
    ) {
        spare.clear();
        for e in events.iter() {
            let mut e = *e;
            let i = e.pitch as usize & 127;
            match e.kind {
                EventKind::Note if e.on => {
                    // A start already held: end that one first.
                    if self.map[i] != NONE {
                        push(spare, NoteEvent::note(e.at, false, self.map[i], 0.0));
                    }
                    match moved(&self.s, e.pitch) {
                        Some(p) => {
                            self.map[i] = p;
                            e.pitch = p;
                        }
                        None => {
                            self.map[i] = NONE;
                            continue;
                        }
                    }
                }
                EventKind::Note => {
                    if self.map[i] == NONE {
                        continue;
                    }
                    e.pitch = self.map[i];
                    self.map[i] = NONE;
                }
                k if crate::mpe::per_note(k) => {
                    if self.map[i] == NONE {
                        continue;
                    }
                    e.pitch = self.map[i];
                }
                _ => {}
            }
            push(spare, e);
        }
        sort_events(spare, scratch);
        std::mem::swap(events, spare);
    }
    fn midi_active(&self) -> bool {
        self.s.on
    }
    fn midi_reset(&mut self) {
        self.map = [NONE; 128];
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn run(u: &mut dyn Unit, ev: &[NoteEvent]) -> Vec<NoteEvent> {
        let mut events = Vec::with_capacity(256);
        events.extend_from_slice(ev);
        let mut spare = Vec::with_capacity(256);
        let mut scratch = [NoteEvent::note(0, false, 0, 0.0); 256];
        let clock = FxClock { clock: 0, quarters: 0.0, beat: 24_000.0, rolling: true, frames: 128 };
        u.midi(&mut events, &mut spare, &mut scratch, &clock);
        events
    }

    #[test]
    fn settings_round_trip_and_ranges() {
        let s = PitchSettings { pitch: -7, lowest: 48, range: 24, mode: RangeMode::Fold, ..Default::default() };
        assert_eq!(PitchSettings::from_floats(&s.to_floats()), s);
        assert_eq!(moved(&s, 60), Some(53));
        assert_eq!(moved(&s, 100), Some(69), "folded down by octaves");
        assert_eq!(moved(&PitchSettings { mode: RangeMode::Block, ..s }, 100), None);
        assert_eq!(moved(&PitchSettings { mode: RangeMode::Limit, ..s }, 100), Some(72));
        assert_eq!(moved(&PitchSettings { pitch: 48, ..Default::default() }, 100), None);
    }

    #[test]
    fn a_note_ends_where_it_started_and_its_expression_follows() {
        let mut u = MidiPitchUnit::default();
        u.set(&PitchSettings { pitch: 5, ..Default::default() }.to_floats());
        let out = run(&mut u, &[NoteEvent::note(0, true, 60, 0.8), NoteEvent::control(4, EventKind::NoteSlide, 60, 0.5)]);
        assert_eq!((out[0].pitch, out[1].pitch, out[1].kind), (65, 65, EventKind::NoteSlide));
        // The transposition moves while it is held: its end still reaches 65.
        u.set(&PitchSettings { pitch: -12, ..Default::default() }.to_floats());
        let out = run(&mut u, &[NoteEvent::note(9, false, 60, 0.0)]);
        assert_eq!(out[0].pitch, 65);
        // A blocked note's end is blocked too.
        u.set(&PitchSettings { lowest: 70, range: 10, ..Default::default() }.to_floats());
        assert!(run(&mut u, &[NoteEvent::note(0, true, 60, 0.8), NoteEvent::note(5, false, 60, 0.0)]).is_empty());
    }
}
