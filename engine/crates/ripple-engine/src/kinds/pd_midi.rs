//! Patch MIDI Effect: a Pure Data patch among a track's MIDI effects, as Max for Live's MIDI
//! devices. The block's notes and controllers go into the patch at their frames (`[notein]`,
//! `[ctlin]`, `[bendin]`, `[touchin]`, `[polytouchin]`), and what it sends back
//! (`[noteout]`, `[ctlout]`, `[bendout]`, `[touchout]`, `[polytouchout]`) takes their place:
//! at the same frame when the patch answers an event at once, at the end of a tick when its
//! clocks (`[metro]`, `[delay]`, `[pipe]`) sent it. Pd's clocks run on whole ticks of 64 frames,
//! counted across blocks. A note's own bend and slide (MPE) pass by untouched. Its
//! parameters, the patch's loading and the browser's pass-through are the Patch Effect's
//! ([`super::pd_effect`]).

use ripple_device_sdk::{Field, Manifest};
use super::pd_effect::{load_at, patch_at, Held};
use crate::chain::{KindInfo, Memory, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::midifx::FxClock;
use crate::{EventKind, NoteEvent};
use ripple_pd::{Midi, BLOCK, MAX_PARAMS};
use std::any::Any;

/// Its code: saved by the page in songs (`core/devices/pd-midi.js` has the same). Never change
/// it.
pub const CODE: u16 = 39;
/// On, the patch's number (four numbers of 16 bits), then each parameter's position 0..1.
pub const FLOATS: usize = 1 + 4 + MAX_PARAMS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/pdMidi.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 39,
    key: "pdMidi",
    name: "Patch MIDI Effect",
    role: crate::chain::Role::Midi,
    about: "A Pure Data patch among the MIDI effects. Notes and controllers go into the patch, and what it sends out plays on to the instrument. Its param receivers become the device’s knobs. It plays in the browser and the desktop app.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("patch0", "Patch 0", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("patch1", "Patch 1", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("patch2", "Patch 2", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("patch3", "Patch 3", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("p1", "Parameter 1", 0.0, 1.0, 0.5, "%")
            .param("Parameter 1"),
        Field::linear("p2", "Parameter 2", 0.0, 1.0, 0.0, "%")
            .param("Parameter 2"),
        Field::linear("p3", "Parameter 3", 0.0, 1.0, 0.0, "%")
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

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "pdMidi", FLOATS, Role::Midi, |_| {
    Box::<PdMidiUnit>::default()
})
.manifest(&MANIFEST)
.memory(Memory {
    key: |v| patch_at(v, 1),
    make: |v| load_at(v, 1),
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// A patch that plays each note up by its `shift` parameter (0..24 semitones, 12 at its
/// default): the tests'.
pub const SHIFT_PATCH: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 notein;\n\
#X obj 30 90 +;\n\
#X obj 100 30 r param-shift;\n\
#X obj 30 150 noteout;\n\
#X text 10 200 param shift 0 24 12 st;\n\
#X connect 0 0 1 0;\n\
#X connect 2 0 1 1;\n\
#X connect 1 0 3 0;\n\
#X connect 0 1 3 1;\n\
#X connect 0 2 3 2;\n";

/// An engine event as MIDI into a patch (`None`: one a patch has no inlet for).
pub fn to_midi(e: &NoteEvent) -> Option<Midi> {
    let b7 = |v: f32| (v.clamp(0.0, 1.0) * 127.0).round() as u8;
    Some(match e.kind {
        EventKind::Note => Midi::Note {
            channel: 0,
            pitch: e.pitch.min(127),
            velocity: if e.on { b7(e.velocity).max(1) } else { 0 },
        },
        EventKind::Cc => Midi::Cc {
            channel: 0,
            number: e.pitch.min(127),
            value: b7(e.velocity),
        },
        EventKind::Bend => Midi::Bend {
            channel: 0,
            value: (e.velocity.clamp(-1.0, 1.0) * 8192.0).round().clamp(-8192.0, 8191.0) as i16,
        },
        EventKind::Pressure => Midi::Pressure {
            channel: 0,
            value: b7(e.velocity),
        },
        EventKind::NotePressure => Midi::PolyPressure {
            channel: 0,
            pitch: e.pitch.min(127),
            value: b7(e.velocity),
        },
        _ => return None,
    })
}

/// MIDI from a patch as an engine event at frame `at`.
pub fn from_midi(m: Midi, at: u32) -> NoteEvent {
    let v7 = |v: u8| v as f32 / 127.0;
    match m {
        Midi::Note {
            pitch, velocity, ..
        } => NoteEvent::note(at, velocity > 0, pitch, v7(velocity)),
        Midi::Cc { number, value, .. } => NoteEvent::control(at, EventKind::Cc, number, v7(value)),
        Midi::Bend { value, .. } => {
            NoteEvent::control(at, EventKind::Bend, 0, (value as f32 / 8192.0).clamp(-1.0, 1.0))
        }
        Midi::Pressure { value, .. } => {
            NoteEvent::control(at, EventKind::Pressure, 0, v7(value))
        }
        Midi::PolyPressure { pitch, value, .. } => {
            NoteEvent::control(at, EventKind::NotePressure, pitch, v7(value))
        }
    }
}

#[derive(Default)]
pub struct PdMidiUnit {
    held: Held,
    /// Frames since the last tick (0..64).
    phase: usize,
}

const SILENT: [f32; 2 * BLOCK] = [0.0; 2 * BLOCK];

impl PdMidiUnit {
    /// Runs a tick; what the patch sent goes into `events` at frame `at`.
    fn tick(&mut self, events: &mut Vec<NoteEvent>, at: u32) {
        let Some(p) = self.held.playing() else { return };
        let mut out = [0.0; 2 * BLOCK];
        p.tick(&SILENT, &mut out);
        p.midi_out(|m| {
            if events.len() < events.capacity() {
                events.push(from_midi(m, at));
            }
        });
    }
}

impl Unit for PdMidiUnit {
    fn set(&mut self, v: &[f32]) {
        self.held.set(v, 1);
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        _spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        if self.held.playing().is_none() {
            return; // through untouched
        }
        let n = events.len().min(scratch.len());
        scratch[..n].copy_from_slice(&events[..n]);
        events.clear();
        let frames = clock.frames;
        let last = frames.saturating_sub(1) as u32;
        // Where the next tick ends, from the block's start.
        let mut next = BLOCK - self.phase;
        for e in scratch[..n].iter() {
            while next <= e.at as usize && next <= frames {
                self.tick(events, (next as u32).min(last));
                next += BLOCK;
            }
            match to_midi(e) {
                Some(m) => {
                    let Some(p) = self.held.playing() else { return };
                    p.midi_in(m);
                    p.midi_out(|m| {
                        if events.len() < events.capacity() {
                            events.push(from_midi(m, e.at));
                        }
                    });
                }
                None => {
                    if events.len() < events.capacity() {
                        events.push(*e);
                    }
                }
            }
        }
        while next <= frames {
            self.tick(events, (next as u32).min(last));
            next += BLOCK;
        }
        self.phase = (self.phase + frames) % BLOCK;
    }
    fn midi_active(&self) -> bool {
        self.held.hash.is_some() && self.held.patch.is_some()
    }
    fn midi_busy(&self) -> bool {
        // A patch may make notes of its own (a [metro]).
        self.midi_active()
    }
    fn give(&mut self, m: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        self.held.give(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_pd::patch::hash_floats;

    #[test]
    fn notes_go_through_the_patch_at_their_frames() {
        let mut v = vec![0.0; FLOATS];
        v[0] = 1.0;
        v[1..5].copy_from_slice(&hash_floats(ripple_pd::register(SHIFT_PATCH)));
        v[5] = 0.5; // 12 semitones
        let mut u = PdMidiUnit::default();
        u.set(&v);
        let clock = FxClock {
            clock: 0,
            quarters: 0.0,
            beat: 24_000.0,
            rolling: true,
            frames: 128,
        };
        let mut events = Vec::with_capacity(64);
        let mut spare = Vec::with_capacity(64);
        let mut scratch = [NoteEvent::note(0, false, 0, 0.0); 64];
        events.push(NoteEvent::note(10, true, 60, 0.8));
        // No patch yet: through untouched.
        u.midi(&mut events, &mut spare, &mut scratch, &clock);
        assert_eq!(events[0].pitch, 60);
        assert!(u.give(crate::chain::memory(CODE, &v).unwrap()).is_none());
        events.push(NoteEvent::control(20, EventKind::NoteBend, 60, 0.5));
        events.push(NoteEvent::note(100, false, 60, 0.0));
        u.midi(&mut events, &mut spare, &mut scratch, &clock);
        let got: Vec<_> = events.iter().map(|e| (e.at, e.on, e.pitch, e.kind)).collect();
        assert_eq!(
            got,
            [
                (10, true, 72, EventKind::Note),
                (20, false, 60, EventKind::NoteBend),
                (100, false, 72, EventKind::Note)
            ]
        );
        assert!((events[0].velocity - 102.0 / 127.0).abs() < 1e-6);
        // Its parameter, automated: 24 semitones.
        v[5] = 1.0;
        u.set(&v);
        events.clear();
        events.push(NoteEvent::note(0, true, 48, 1.0));
        u.midi(&mut events, &mut spare, &mut scratch, &clock);
        assert_eq!(events[0].pitch, 72);
    }

    #[test]
    fn events_convert_both_ways() {
        for e in [
            NoteEvent::note(5, true, 64, 1.0),
            NoteEvent::note(5, false, 64, 0.0),
            NoteEvent::control(5, EventKind::Cc, 7, 1.0),
            NoteEvent::control(5, EventKind::Bend, 0, -1.0),
            NoteEvent::control(5, EventKind::Pressure, 0, 0.0),
            NoteEvent::control(5, EventKind::NotePressure, 61, 1.0),
        ] {
            assert_eq!(from_midi(to_midi(&e).unwrap(), 5), e);
        }
        assert!(to_midi(&NoteEvent::control(0, EventKind::NoteSlide, 60, 0.5)).is_none());
    }
}
