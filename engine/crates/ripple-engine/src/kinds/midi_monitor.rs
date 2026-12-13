//! MIDI Monitor (MIDI code 46): shows what reaches it in a track's MIDI chain. Every note,
//! controller, bend and pressure (MPE's per-note ones too) passes through untouched and is
//! written to the board ([`super::cv_io`]) with its time (the clock in ms and the song's beat),
//! the last [`ENTRIES`] of them in a ring, for the card to list, as Max for Live's MIDI Monitor
//! does (behaviour studied through Ableton's public manual only).
//!
//! The board slot: word 0 counts the events written in all (written last, after each block's);
//! entry `k` (of the count, mod [`ENTRIES`]) is the [`WORDS`] words from `1 + WORDS·(k mod
//! ENTRIES)`: kind ([`kind_code`]), number (the note or controller), value (velocity or
//! controller value 0..1, bend −1..1, a note's bend in semitones), MPE channel plus one (0:
//! none), the song's beat, the clock in ms.

use ripple_device_sdk::{Check, Field, Manifest};
use super::cv_io::{board_get, board_slot, board_write, BOARD_WORDS};
use crate::chain::{clean, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::midifx::FxClock;
use crate::{EventKind, NoteEvent};

/// Its code: saved by the page in songs (`core/devices/midi-monitor.js`). Never change it.
pub const CODE: u16 = 46;
pub const FLOATS: usize = 2;
pub const WORDS: usize = 6;
pub const ENTRIES: usize = (BOARD_WORDS - 1) / WORDS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiMonitor.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 46,
    key: "midiMonitor",
    name: "MIDI Monitor",
    role: crate::chain::Role::Midi,
    about: "Shows the MIDI that reaches it, newest first, with the time and bar.beat: notes, controllers, pitch bend and pressure, and MPE’s per-note messages by channel. Everything passes through unchanged. Freeze holds the list and Clear empties it.",
    fields: &[
        Field::flag("on", "On", true),
    ],
    check: Check {
        card: "midi-monitor",
        heard: &[],
    },
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiMonitor", FLOATS, Role::Midi, |m| {
    Box::new(MidiMonitorUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// An event's kind on the board: 0 a note-off, 1 a note-on, 2 a controller, 3 pitch bend,
/// 4 channel pressure, 5 a note's bend, 6 its slide, 7 its pressure.
pub fn kind_code(e: &NoteEvent) -> u32 {
    match e.kind {
        EventKind::Note => e.on as u32,
        EventKind::Cc => 2,
        EventKind::Bend => 3,
        EventKind::Pressure => 4,
        EventKind::NoteBend => 5,
        EventKind::NoteSlide => 6,
        EventKind::NotePressure => 7,
    }
}

pub struct MidiMonitorUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    on: bool,
    slot: Option<usize>,
}

impl Default for MidiMonitorUnit {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            on: Default::default(),
            slot: Default::default(),
        }
    }
}

impl MidiMonitorUnit {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    /// Writes the block's events to its slot.
    pub fn write(&self, events: &[NoteEvent], clock: &FxClock) {
        let Some(slot) = self.slot else {
            return;
        };
        let mut count = board_get(slot, 0) as usize;
        for e in events {
            let at = clock.clock + e.at as u64;
            let ms = (at * 1000 / self.fs as u64) % (1 << 24);
            let beat = clock.quarters + e.at as f64 / clock.beat.max(1.0);
            let base = 1 + WORDS * (count % ENTRIES);
            let words = [
                kind_code(e) as f32,
                e.pitch as f32,
                e.velocity,
                e.channel as f32,
                beat as f32,
                ms as f32,
            ];
            for (i, w) in words.into_iter().enumerate() {
                board_write(slot, base + i, w);
            }
            // Past f32's whole numbers it starts again (16.7 million events).
            count = (count + 1) % (1 << 24);
        }
        board_write(slot, 0, count as f32);
    }
}

impl Unit for MidiMonitorUnit {
    fn set(&mut self, v: &[f32]) {
        let v = clean::<FLOATS>(v);
        self.on = v[0] != 0.0;
        self.slot = board_slot(v[1]);
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        _spare: &mut Vec<NoteEvent>,
        _scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        if !events.is_empty() {
            self.write(events, clock);
        }
    }
    fn midi_active(&self) -> bool {
        self.on && self.slot.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_lists_what_passes_and_lets_it_through() {
        let mut u = MidiMonitorUnit::default();
        let slot = super::super::cv_io::BOARD_SLOTS - 2;
        u.set(&[1.0, slot as f32 + 1.0]);
        assert!(u.midi_active());
        let mut events = vec![
            NoteEvent::note(10, true, 60, 0.75),
            NoteEvent {
                kind: EventKind::Cc,
                pitch: 1,
                velocity: 0.5,
                ..NoteEvent::note(20, false, 0, 0.0)
            },
        ];
        let before = events.clone();
        let clock = FxClock {
            clock: 48_000,
            quarters: 4.0,
            beat: 24_000.0,
            rolling: true,
            frames: 64,
        };
        let (mut spare, mut scratch) = (Vec::with_capacity(8), [NoteEvent::note(0, false, 0, 0.0); 8]);
        let start = board_get(slot, 0) as usize;
        u.midi(&mut events, &mut spare, &mut scratch, &clock);
        assert_eq!(events, before, "untouched");
        assert_eq!(board_get(slot, 0) as usize, start + 2);
        let e = |k: usize, w: usize| board_get(slot, 1 + WORDS * ((start + k) % ENTRIES) + w);
        assert_eq!((e(0, 0), e(0, 1), e(0, 2)), (1.0, 60.0, 0.75));
        assert_eq!(e(0, 5), 1000.0, "the clock in ms");
        assert_eq!((e(1, 0), e(1, 1), e(1, 2)), (2.0, 1.0, 0.5));
        assert!((e(1, 4) - (4.0 + 20.0 / 24_000.0)).abs() < 1e-5);
        // Off, nothing is written.
        u.set(&[0.0, slot as f32 + 1.0]);
        assert!(!u.midi_active());
    }
}
