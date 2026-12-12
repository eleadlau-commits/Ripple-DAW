//! A grid controller's pads played straight into the engine, in the desktop app (the page's
//! controller surface, `app/web/lite/surface.js`, says what each pad plays). The page works out
//! the pads' notes (a scale's notes in key or chromatic, a Drum Rack's pads, the step
//! sequencer's drums, a Custom Layout) and sends the table whenever it changes (the
//! `surfacepads` message); the MIDI inputs' callbacks ([`crate::midi`]) then play a pad as the
//! note it stands for, on the tracks the page named, stamped on its own frame like a keyboard's
//! note: no trip through the page, so a pad sounds as soon as a key does.
//!
//! The page is still told of the press (for the pad's light and the step sequencer), and of the
//! note played, under the device's name with [`PADS_SUFFIX`], to record it as a keyboard's.
//!
//! Set from the UI thread, read in the inputs' callbacks; never on the audio thread.

use crate::midi::{targets_mask, Tracks};
use std::sync::{Mutex, RwLock};

/// The note a pad played is reported to the page under the device's name with this after it.
pub const PADS_SUFFIX: &str = " (pads)";

/// A port's name without what tells its input from its output ("MIDIIN2 (Ableton Push 2)" and
/// "MIDIOUT2 (...)", "Launchpad X LPX MIDI In" and "... Out"), lowercase, so the page can name
/// a controller by its output and the input's notes still find it. As the page's `portBase`.
pub fn port_base(name: &str) -> String {
    let lower = name.to_lowercase();
    let mut out = String::with_capacity(lower.len());
    let b = lower.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // midiin<d> / midiout<d> → midi<d>
        let rest = &lower[i..];
        let skip = if rest.starts_with("midiin") && b.get(i + 6).is_some_and(u8::is_ascii_digit) {
            Some(6)
        } else if rest.starts_with("midiout") && b.get(i + 7).is_some_and(u8::is_ascii_digit) {
            Some(7)
        } else {
            None
        };
        if let Some(n) = skip {
            out.push_str("midi");
            i += n;
            continue;
        }
        out.push(b[i] as char);
        i += 1;
    }
    out.split(|c: char| c.is_whitespace())
        .filter(|w| !w.is_empty() && !matches!(*w, "in" | "out" | "input" | "output"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// One controller's pads: what each pad note plays (or nothing), and where.
#[derive(Debug, Clone)]
struct Table {
    base: String,
    notes: [Option<u8>; 128],
    tracks: Tracks,
}

/// The grid controllers' pad tables, and the pads held down (so a pad's release ends the note
/// its press played, whatever the table says by then).
#[derive(Debug, Default)]
pub struct Pads {
    tables: RwLock<Vec<Table>>,
    held: Mutex<Vec<(String, u8, u8)>>,
}

/// What a pad press or release becomes: the note, and the tracks it goes to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Played {
    pub pitch: u8,
    pub tracks: Tracks,
}

impl Pads {
    /// The table of controller `device`: (pad note, note it plays) pairs, played on `tracks`.
    /// No pairs: its pads play nothing here (the page handles them, as in Session mode).
    pub fn set(&self, device: &str, pairs: &[(u8, u8)], tracks: &[usize]) {
        let base = port_base(device);
        let Ok(mut t) = self.tables.write() else {
            return;
        };
        t.retain(|x| x.base != base);
        if pairs.is_empty() {
            return;
        }
        let mut notes = [None; 128];
        for &(pad, note) in pairs {
            if pad < 128 && note < 128 {
                notes[pad as usize] = Some(note);
            }
        }
        t.push(Table {
            base,
            notes,
            tracks: targets_mask(tracks),
        });
    }

    /// Whether any controller's pads are played here.
    pub fn any(&self) -> bool {
        self.tables.read().is_ok_and(|t| !t.is_empty())
    }

    /// A note-on or -off (`velocity` 0) of `pad` from `device`: what it plays, if it is a pad
    /// of a table. A release always ends what its press played.
    pub fn press(&self, device: &str, pad: u8, velocity: u8) -> Option<Played> {
        let base = port_base(device);
        let mut held = self.held.lock().ok()?;
        let tables = self.tables.read().ok()?;
        let table = tables.iter().find(|t| t.base == base);
        if velocity == 0 {
            let i = held.iter().position(|h| h.0 == base && h.1 == pad)?;
            let (_, _, pitch) = held.swap_remove(i);
            return Some(Played {
                pitch,
                tracks: table.map(|t| t.tracks).unwrap_or_default(),
            });
        }
        let t = table?;
        let pitch = t.notes[pad as usize & 127]?;
        held.retain(|h| !(h.0 == base && h.1 == pad));
        held.push((base, pad, pitch));
        Some(Played {
            pitch,
            tracks: t.tracks,
        })
    }

    /// The note pad `pad` of `device` is holding down, if it is: a pad's own expression (Push's
    /// polyphonic aftertouch, numbered by the pad) goes to that note.
    pub fn held_note(&self, device: &str, pad: u8) -> Option<u8> {
        let base = port_base(device);
        let held = self.held.lock().ok()?;
        held.iter().find(|h| h.0 == base && h.1 == pad).map(|h| h.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_finds_the_table_named_by_its_output() {
        assert_eq!(
            port_base("MIDIIN2 (Ableton Push 2)"),
            port_base("MIDIOUT2 (Ableton Push 2)")
        );
        assert_eq!(
            port_base("MIDIIN2 (Ableton Push 2)"),
            "midi2 (ableton push 2)"
        );
        assert_eq!(
            port_base("Launchpad X LPX MIDI In"),
            port_base("Launchpad X LPX MIDI Out")
        );
        assert_ne!(
            port_base("Ableton Push 2"),
            port_base("MIDIIN2 (Ableton Push 2)")
        );
    }

    #[test]
    fn a_pad_plays_its_note_and_its_release_ends_it_whatever_the_table_says_by_then() {
        let pads = Pads::default();
        pads.set("MIDIOUT2 (Ableton Push 2)", &[(36, 48), (37, 50)], &[2]);
        assert!(pads.any());
        let on = pads.press("MIDIIN2 (Ableton Push 2)", 37, 100).unwrap();
        assert_eq!(on.pitch, 50);
        assert_eq!(on.tracks.iter().collect::<Vec<_>>(), vec![2]);
        assert_eq!(
            pads.press("MIDIIN2 (Ableton Push 2)", 40, 100),
            None,
            "not a pad"
        );
        assert_eq!(pads.press("Keys", 37, 100), None, "another device");
        // The table changes (an octave up) while the pad is held.
        pads.set("MIDIOUT2 (Ableton Push 2)", &[(36, 60), (37, 62)], &[2]);
        assert_eq!(
            pads.press("MIDIIN2 (Ableton Push 2)", 37, 0).unwrap().pitch,
            50
        );
        assert_eq!(pads.press("MIDIIN2 (Ableton Push 2)", 37, 0), None, "once");
        // No pairs: the pads play nothing here.
        pads.set("MIDIOUT2 (Ableton Push 2)", &[], &[]);
        assert!(!pads.any());
        assert_eq!(pads.press("MIDIIN2 (Ableton Push 2)", 36, 100), None);
    }

    #[test]
    fn a_held_pads_pressure_finds_its_note() {
        let pads = Pads::default();
        pads.set("MIDIOUT2 (Ableton Push 2)", &[(36, 48), (37, 50)], &[2]);
        assert_eq!(
            pads.held_note("MIDIIN2 (Ableton Push 2)", 37),
            None,
            "not held"
        );
        pads.press("MIDIIN2 (Ableton Push 2)", 37, 100).unwrap();
        assert_eq!(pads.held_note("MIDIIN2 (Ableton Push 2)", 37), Some(50));
        assert_eq!(pads.held_note("Keys", 37), None, "another device");
        pads.press("MIDIIN2 (Ableton Push 2)", 37, 0).unwrap();
        assert_eq!(
            pads.held_note("MIDIIN2 (Ableton Push 2)", 37),
            None,
            "let go"
        );
    }
}
