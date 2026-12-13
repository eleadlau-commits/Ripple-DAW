//! CC Control: a MIDI effect that sends controllers to the instrument from knobs that can be
//! automated, mapped to macros and modulated: Mod Wheel (CC 1), Pitch Bend, Pressure,
//! Expression (CC 11) and Sustain (CC 64), and eight more of any controller number. Each is sent
//! when its value changes, and all of them again when the transport starts or jumps, so the
//! instrument always hears where they stand. The notes pass through.
//!
//! Sources: the behaviour follows the "CC Control" section of Ableton's public Live 12 manual
//! (no code).

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::kinds::midi_pitch::push;
use crate::midifx::FxClock;
use crate::{EventKind, NoteEvent};

/// Its code: saved by the page in songs (`core/devices/cc-control.js` has the same). Never
/// change it.
pub const CODE: u16 = 40;
pub const FLOATS: usize = CC_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/ccControl.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 40,
    key: "ccControl",
    name: "CC Control",
    role: crate::chain::Role::Midi,
    about: "Sends MIDI controller values to the instrument from knobs you can automate: Mod Wheel, Pitch Bend, Pressure, Expression, Sustain and eight controllers of your choosing. It sends a value only when it changes.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("modwheel", "Mod wheel", 0.0, 1.0, 0.0, "%")
            .param("CC Control mod wheel"),
        Field::linear("bend", "Pitch bend", -1.0, 1.0, 0.0, "")
            .param("CC Control pitch bend"),
        Field::linear("pressure", "Pressure", 0.0, 1.0, 0.0, "%")
            .param("CC Control pressure"),
        Field::linear("expression", "Expression", 0.0, 1.0, 1.0, "%")
            .param("CC Control expression"),
        Field::flag("sustain", "Sustain", false),
        Field::int("cc0", "Cc 0", 0.0, 127.0, 0.0),
        Field::linear("value0", "Custom 1", 0.0, 1.0, 0.0, "%")
            .param("CC Control custom 1"),
        Field::int("cc1", "Cc 1", 0.0, 127.0, 0.0),
        Field::linear("value1", "Custom 2", 0.0, 1.0, 0.0, "%")
            .param("CC Control custom 2"),
        Field::int("cc2", "Cc 2", 0.0, 127.0, 0.0),
        Field::linear("value2", "Custom 3", 0.0, 1.0, 0.0, "%")
            .param("CC Control custom 3"),
        Field::int("cc3", "Cc 3", 0.0, 127.0, 0.0),
        Field::linear("value3", "Custom 4", 0.0, 1.0, 0.0, "%")
            .param("CC Control custom 4"),
        Field::int("cc4", "Cc 4", 0.0, 127.0, 0.0),
        Field::linear("value4", "Custom 5", 0.0, 1.0, 0.0, "%")
            .param("CC Control custom 5"),
        Field::int("cc5", "Cc 5", 0.0, 127.0, 0.0),
        Field::linear("value5", "Custom 6", 0.0, 1.0, 0.0, "%")
            .param("CC Control custom 6"),
        Field::int("cc6", "Cc 6", 0.0, 127.0, 0.0),
        Field::linear("value6", "Custom 7", 0.0, 1.0, 0.0, "%")
            .param("CC Control custom 7"),
        Field::int("cc7", "Cc 7", 0.0, 127.0, 0.0),
        Field::linear("value7", "Custom 8", 0.0, 1.0, 0.0, "%")
            .param("CC Control custom 8"),
    ],
    presets: &[
        ("Mod Wheel Half", &[("modwheel", Value::Num(0.5))]),
        ("Brightness and Resonance", &[("cc0", Value::Num(74.0)), ("value0", Value::Num(0.7)), ("cc1", Value::Num(71.0)), ("value1", Value::Num(0.3))]),
        ("Sustain Down", &[("sustain", Value::Flag(true))]),
    ],
    check: Check {
        card: "cc-control",
        heard: &[],
    },
    round_trip: Some(|v| CcSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "ccControl", FLOATS, Role::Midi, |_| {
    Box::<CcControlUnit>::default()
})
.manifest(&MANIFEST)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// The custom controllers.
pub const SLOTS: usize = 8;
pub const CC_FLOATS: usize = 6 + 2 * SLOTS;
/// What it sends: the five fixed ones, then the slots.
const OUTS: usize = 5 + SLOTS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CcSettings {
    pub on: bool,
    pub modwheel: f32,
    /// -1..1.
    pub bend: f32,
    pub pressure: f32,
    pub expression: f32,
    pub sustain: bool,
    /// Each slot's controller (1..127; 0: unused) and value 0..1.
    pub slots: [(u8, f32); SLOTS],
}

impl Default for CcSettings {
    fn default() -> Self {
        Self {
            on: true,
            modwheel: 0.0,
            bend: 0.0,
            pressure: 0.0,
            expression: 1.0,
            sustain: false,
            slots: [(0, 0.0); SLOTS],
        }
    }
}

impl CcSettings {
    /// on, mod wheel, bend, pressure, expression, sustain, then per slot: controller, value.
    pub fn to_floats(&self) -> [f32; CC_FLOATS] {
        let mut v = [0.0; CC_FLOATS];
        v[..6].copy_from_slice(&[
            self.on as u32 as f32,
            self.modwheel,
            self.bend,
            self.pressure,
            self.expression,
            self.sustain as u32 as f32,
        ]);
        for (k, (cc, x)) in self.slots.iter().enumerate() {
            v[6 + 2 * k] = *cc as f32;
            v[7 + 2 * k] = *x;
        }
        v
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            modwheel: at(1).clamp(0.0, 1.0),
            bend: at(2).clamp(-1.0, 1.0),
            pressure: at(3).clamp(0.0, 1.0),
            expression: at(4).clamp(0.0, 1.0),
            sustain: at(5) >= 0.5,
            slots: std::array::from_fn(|k| {
                (at(6 + 2 * k).round().clamp(0.0, 127.0) as u8, at(7 + 2 * k).clamp(0.0, 1.0))
            }),
        }
    }

    /// Everything it sends, as events at frame 0 (a slot without a controller: `None`).
    pub fn events(&self) -> [Option<NoteEvent>; OUTS] {
        let c = |kind, n, v| Some(NoteEvent::control(0, kind, n, v));
        let mut out = [None; OUTS];
        out[0] = c(EventKind::Cc, 1, self.modwheel);
        out[1] = c(EventKind::Bend, 0, self.bend);
        out[2] = c(EventKind::Pressure, 0, self.pressure);
        out[3] = c(EventKind::Cc, 11, self.expression);
        out[4] = c(EventKind::Cc, 64, self.sustain as u32 as f32);
        for (k, (cc, v)) in self.slots.iter().enumerate() {
            if *cc > 0 {
                out[5 + k] = c(EventKind::Cc, *cc, *v);
            }
        }
        out
    }
}

/// A controller's value as MIDI sends it (so a move too small to send sends nothing).
fn step(e: &NoteEvent) -> i32 {
    match e.kind {
        EventKind::Bend => ((e.velocity + 1.0) * 8191.5).round() as i32,
        _ => (e.velocity * 127.0).round() as i32,
    }
}

#[derive(Debug, Clone)]
pub struct CcControlUnit {
    s: CcSettings,
    /// What was last sent of each (i32::MIN: nothing yet).
    sent: [i32; OUTS],
    dirty: bool,
}

impl Default for CcControlUnit {
    fn default() -> Self {
        Self {
            s: CcSettings::default(),
            sent: [i32::MIN; OUTS],
            dirty: true,
        }
    }
}

impl Unit for CcControlUnit {
    fn set(&mut self, v: &[f32]) {
        let s = CcSettings::from_floats(&clean::<FLOATS>(v));
        if s != self.s {
            self.s = s;
            self.dirty = true;
        }
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        _scratch: &mut [NoteEvent],
        _clock: &FxClock,
    ) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        spare.clear();
        for (k, e) in self.s.events().into_iter().enumerate() {
            if let Some(e) = e {
                let v = step(&e);
                if v != self.sent[k] {
                    self.sent[k] = v;
                    push(spare, e);
                }
            } else {
                self.sent[k] = i32::MIN;
            }
        }
        // Frame 0, not notes: ahead of everything in the block, which stays in order.
        for e in events.iter() {
            push(spare, *e);
        }
        std::mem::swap(events, spare);
    }
    fn midi_active(&self) -> bool {
        self.s.on && self.dirty
    }
    fn midi_busy(&self) -> bool {
        self.s.on && self.dirty
    }
    fn midi_reset(&mut self) {
        self.sent = [i32::MIN; OUTS];
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::midi_pitch::tests::run;

    #[test]
    fn settings_round_trip() {
        let mut s = CcSettings { modwheel: 0.5, sustain: true, bend: -0.25, ..Default::default() };
        s.slots[3] = (74, 0.7);
        assert_eq!(CcSettings::from_floats(&s.to_floats()), s);
        let w = CcSettings::from_floats(&[1.0, 9.0, -9.0]);
        assert_eq!((w.modwheel, w.bend), (1.0, -1.0));
    }

    #[test]
    fn it_sends_what_changed_and_everything_after_a_reset() {
        let mut u = CcControlUnit::default();
        let mut s = CcSettings { modwheel: 0.5, ..Default::default() };
        s.slots[0] = (74, 1.0);
        u.set(&s.to_floats());
        let out = run(&mut u, &[NoteEvent::note(0, true, 60, 0.8)]);
        // Mod, bend, pressure, expression, sustain, CC 74, then the note.
        assert_eq!(out.len(), 7);
        assert_eq!((out[0].kind, out[0].pitch, out[0].velocity), (EventKind::Cc, 1, 0.5));
        assert_eq!((out[5].pitch, out[6].kind), (74, EventKind::Note));
        assert!(!u.midi_active(), "nothing more to send");
        u.set(&CcSettings { modwheel: 0.75, ..s }.to_floats());
        let out = run(&mut u, &[]);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].pitch, out[0].velocity), (1, 0.75));
        u.midi_reset();
        assert_eq!(run(&mut u, &[]).len(), 6);
    }
}
