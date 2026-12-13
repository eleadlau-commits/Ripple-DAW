//! Patch Instrument: a Pure Data patch as a track's instrument, as Max for Live's instruments.
//! The track's notes and controllers go into the patch (`[notein]`, `[ctlin]`, `[bendin]`,
//! `[touchin]`, `[polytouchin]`) as they come, and it plays through `[dac~ 1 2]`; Pd's ticks of
//! 64 frames run as the engine asks for sound ([`ripple_pd::Voice`]), so a note sounds from the
//! next tick on (Pd's own timing). Its `[r param-NAME]` receivers are its parameters (its
//! holder, [`PARAMS`]: automation, macros, clip envelopes and knob surfaces move them).
//!
//! The patch is loaded on the control side and sent ahead of the settings that name it
//! ([`crate::Command::SetInstrumentMemory`]); in the browser, until the page has loaded Pd (or if
//! it isn't built), it is silent.

use ripple_device_sdk::{Field, Manifest};
use super::pd_effect::{load_at, patch_at, Held};
use crate::chain::{KindInfo, Memory};
use crate::instrument::{Instrument, InstrumentInfo};
use crate::EventKind;
use ripple_pd::patch::hash_floats;
use ripple_pd::{Midi, Voice, MAX_PARAMS};
use std::any::Any;

/// Its instrument code (the page's `core/devices/pd-instrument.js`).
pub const CODE: u8 = 15;
/// Its parameters' holder's device code.
pub const PARAMS: u16 = 109;
/// The patch's number (four numbers of 16 bits), then each parameter's position 0..1.
pub const FLOATS: usize = 4 + MAX_PARAMS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/pdInstrument.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 109,
    key: "pdInstrument",
    name: "Patch Instrument",
    role: crate::chain::Role::Params,
    about: "A Pure Data patch as the track’s instrument. Notes and controllers go into the patch, and its audio output is the track’s sound. Its param receivers become the device’s knobs. It plays in the browser and the desktop app.",
    tags: &["instrument", "patch", "pure", "data", "pd", "max", "for", "live", "synth"],
    fields: &[
        Field::linear("patch0", "Patch 0", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("patch1", "Patch 1", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("patch2", "Patch 2", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("patch3", "Patch 3", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("p1", "Parameter 1", 0.0, 1.0, 0.03807615230460922, "%")
            .param("Parameter 1"),
        Field::linear("p2", "Parameter 2", 0.0, 1.0, 0.24050632911392406, "%")
            .param("Parameter 2"),
        Field::linear("p3", "Parameter 3", 0.0, 1.0, 0.5, "%")
            .param("Parameter 3"),
        Field::linear("p4", "Parameter 4", 0.0, 1.0, 0.0, "%")
            .param("Parameter 4"),
        Field::linear("p5", "Parameter 5", 0.0, 1.0, 0.0, "%")
            .param("Parameter 5"),
        Field::linear("p6", "Parameter 6", 0.0, 1.0, 0.0, "%")
            .param("Parameter 6"),
        Field::linear("p7", "Parameter 7", 0.0, 1.0, 0.0, "%")
            .param("Parameter 7"),
        Field::linear("p8", "Parameter 8", 0.0, 1.0, 0.0, "%")
            .param("Parameter 8"),
        Field::linear("p9", "Parameter 9", 0.0, 1.0, 0.0, "%")
            .param("Parameter 9"),
        Field::linear("p10", "Parameter 10", 0.0, 1.0, 0.0, "%")
            .param("Parameter 10"),
        Field::linear("p11", "Parameter 11", 0.0, 1.0, 0.0, "%")
            .param("Parameter 11"),
        Field::linear("p12", "Parameter 12", 0.0, 1.0, 0.0, "%")
            .param("Parameter 12"),
        Field::linear("p13", "Parameter 13", 0.0, 1.0, 0.0, "%")
            .param("Parameter 13"),
        Field::linear("p14", "Parameter 14", 0.0, 1.0, 0.0, "%")
            .param("Parameter 14"),
        Field::linear("p15", "Parameter 15", 0.0, 1.0, 0.0, "%")
            .param("Parameter 15"),
        Field::linear("p16", "Parameter 16", 0.0, 1.0, 0.0, "%")
            .param("Parameter 16"),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::instrument_params(
    PARAMS,
    "pdInstrumentParams",
    CODE,
    FLOATS,
)
.manifest(&MANIFEST)
.instrument_memory(Memory {
    key: |v| patch_at(v, 0),
    make: |v| load_at(v, 0),
})
.bench("Patch Instrument (a sine patch)", || {
    let mut v = vec![0.0; FLOATS];
    v[..4].copy_from_slice(&hash_floats(ripple_pd::register(SINE_PATCH)));
    v[4] = 0.5;
    v
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "pdInstrument",
    floats: FLOATS,
    make: |_| Box::<PdInstrument>::default(),
}];

/// A sine at each note's pitch while it is held (one voice, the last note), at its `level`
/// parameter: the bench's and the tests'.
pub const SINE_PATCH: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 notein;\n\
#X obj 30 60 mtof;\n\
#X obj 30 90 osc~;\n\
#X obj 100 60 / 127;\n\
#X obj 30 120 *~;\n\
#X obj 30 180 *~;\n\
#X obj 120 120 r param-level;\n\
#X obj 30 210 dac~ 1 2;\n\
#X text 10 250 param level 0 1 0.5;\n\
#X connect 0 0 1 0;\n\
#X connect 1 0 2 0;\n\
#X connect 0 1 3 0;\n\
#X connect 3 0 4 1;\n\
#X connect 2 0 4 0;\n\
#X connect 4 0 5 0;\n\
#X connect 6 0 5 1;\n\
#X connect 5 0 7 0;\n\
#X connect 5 0 7 1;\n";

#[derive(Default)]
pub struct PdInstrument {
    held: Held,
    voice: Voice,
    /// The notes held now, one bit each.
    down: [u64; 2],
}

impl PdInstrument {
    fn send(&mut self, m: Midi) {
        if let Some(p) = self.held.playing() {
            p.midi_in(m);
            // An instrument's MIDI out goes nowhere.
            p.midi_out(|_| {});
        }
    }
}

impl Instrument for PdInstrument {
    fn set(&mut self, v: &[f32]) {
        self.held.set(v, 0);
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let pitch = pitch.min(127);
        self.down[(pitch >> 6) as usize] |= 1 << (pitch & 63);
        self.send(Midi::Note {
            channel: 0,
            pitch,
            velocity: ((velocity.clamp(0.0, 1.0) * 127.0).round() as u8).max(1),
        });
    }
    fn note_off(&mut self, pitch: u8) {
        let pitch = pitch.min(127);
        self.down[(pitch >> 6) as usize] &= !(1 << (pitch & 63));
        self.send(Midi::Note {
            channel: 0,
            pitch,
            velocity: 0,
        });
    }
    fn control(&mut self, kind: EventKind, number: u8, value: f32) {
        let e = crate::NoteEvent::control(0, kind, number, value);
        if let Some(m) = super::pd_midi::to_midi(&e) {
            self.send(m);
        }
    }
    fn reset_controls(&mut self) {
        self.control(EventKind::Bend, 0, 0.0);
        self.control(EventKind::Cc, 1, 0.0);
        self.control(EventKind::Cc, 64, 0.0);
    }
    fn release_all(&mut self) {
        for pitch in 0..128u8 {
            if self.down[(pitch >> 6) as usize] & (1 << (pitch & 63)) != 0 {
                self.note_off(pitch);
            }
        }
    }
    fn active(&self) -> bool {
        self.held.hash.is_some()
            && self.held.patch.is_some()
            && (self.down != [0, 0] || self.voice.level > 1e-5)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        match self.held.playing() {
            Some(p) => self.voice.process(p, left, right),
            None => false,
        }
    }
    fn give(&mut self, m: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        self.held.give(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_plays_its_notes_once_its_patch_arrives() {
        let mut v = vec![0.0; FLOATS];
        v[..4].copy_from_slice(&hash_floats(ripple_pd::register(SINE_PATCH)));
        v[4] = 1.0;
        let mut u = PdInstrument::default();
        u.set(&v);
        u.note_on(69, 1.0);
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        assert!(!u.process(&mut l, &mut r)); // no patch yet
        assert!(u
            .give(crate::chain::instrument_memory(CODE, &v).unwrap())
            .is_none());
        assert_eq!(crate::chain::instrument_memory_key(CODE, &v), patch_at(&v, 0));
        u.note_on(69, 1.0);
        assert!(u.active());
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        assert!(u.process(&mut l, &mut r));
        let peak = l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.9, "{peak}");
        u.release_all();
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        u.process(&mut l, &mut r);
        assert!(l[100..].iter().all(|x| *x == 0.0));
        assert!(!u.active());
    }
}
