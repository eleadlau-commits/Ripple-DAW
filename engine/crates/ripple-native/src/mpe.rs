//! MPE input (MIDI Polyphonic Expression, the MMA's RP-053) and polyphonic aftertouch, for the
//! desktop app's own MIDI input: a controller's channel messages turned into notes and each
//! note's own expression ([`EventKind::NoteBend`], [`EventKind::NoteSlide`],
//! [`EventKind::NotePressure`], numbered by the note's pitch), as Live does since 11. A note
//! played on an MPE member channel is (channel, pitch) from here to the engine's voice
//! (`channel`, [`ripple_engine::NoteEvent::channel`]), so two fingers on one pitch sound, bend
//! and end apart (M21 referee bug 3).
//!
//! An MPE controller plays each note on a member channel of its own and bends, slides (CC 74)
//! and presses (channel pressure) that channel; a zone's master channel (1 for the lower zone,
//! 16 for the upper) carries what is for every note. The MPE Configuration Message (RPN 6 on a
//! master channel) says how many member channels there are, and RPN 0 on a member channel the
//! zone's bend range (48 semitones unless it says).
//!
//! MPE is on for a device when the page's setting says so or when that device has sent an MPE
//! Configuration Message; otherwise every message is as before (a channel's bend and pressure
//! for the whole track). Polyphonic aftertouch (0xA0) is a note's pressure either way.
//!
//! The page does the same for Web MIDI in `app/web/lite/mpe.js`; keep the two alike.

use ripple_engine::{bend_value, EventKind};

/// A member channel's bend range unless the controller says otherwise, semitones.
pub const MEMBER_BEND: f32 = 48.0;
/// The CC that carries MPE's third dimension ("timbre", Live's slide).
pub const SLIDE_CC: u8 = 74;

/// What one message becomes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// A note-on or -off (velocity 0). `channel`: its MPE channel plus one (0: not MPE).
    Note {
        pitch: u8,
        velocity: u8,
        channel: u8,
    },
    /// A controller for the whole track: [`EventKind::Cc`], [`EventKind::Bend`] or
    /// [`EventKind::Pressure`], `value` in the kind's range.
    Control {
        kind: EventKind,
        number: u8,
        value: f32,
    },
    /// A note's own expression: `kind` a per-note kind, `value` in its range (a bend in
    /// semitones); `channel` the note's MPE channel plus one (0: polyphonic aftertouch off MPE).
    Expr {
        kind: EventKind,
        pitch: u8,
        value: f32,
        channel: u8,
    },
}

/// The most notes one member channel holds at once (an MPE controller plays one).
const CHANNEL_NOTES: usize = 8;

#[derive(Debug, Clone, Copy, Default)]
struct Channel {
    notes: [u8; CHANNEL_NOTES],
    held: usize,
    bend: f32,
    slide: f32,
    pressure: f32,
    rpn: (u8, u8),
}

impl Channel {
    fn hold(&mut self, p: u8) {
        if !self.notes[..self.held].contains(&p) && self.held < CHANNEL_NOTES {
            self.notes[self.held] = p;
            self.held += 1;
        }
    }

    fn release(&mut self, p: u8) {
        if let Some(i) = self.notes[..self.held].iter().position(|&n| n == p) {
            self.notes.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }
}

/// One device's MPE state. Fixed size: it is kept per input, and nothing in it allocates.
#[derive(Debug, Clone)]
pub struct Mpe {
    /// It sent an MPE Configuration Message: MPE whatever the setting.
    pub configured: bool,
    /// Member channels of the lower zone (channels 2.. up) and the upper (15.. down).
    lower: u8,
    upper: u8,
    range: [f32; 16],
    chan: [Channel; 16],
}

impl Default for Mpe {
    fn default() -> Self {
        Self {
            configured: false,
            lower: 15,
            upper: 0,
            range: [MEMBER_BEND; 16],
            chan: [Channel {
                rpn: (127, 127),
                ..Default::default()
            }; 16],
        }
    }
}

impl Mpe {
    /// Whether channel `ch` (0..15) is a member channel of one of the zones.
    pub fn is_member(&self, ch: u8) -> bool {
        (self.lower > 0 && (1..=self.lower).contains(&ch))
            || (self.upper > 0 && ch <= 14 && ch >= 15 - self.upper)
    }

    /// Whether MPE is on for this device (`on`: the setting).
    pub fn active(&self, on: bool) -> bool {
        on || self.configured
    }

    fn each(&self, ch: u8, kind: EventKind, value: f32, out: &mut impl FnMut(Action)) {
        let c = &self.chan[ch as usize];
        for &pitch in &c.notes[..c.held] {
            out(Action::Expr {
                kind,
                pitch,
                value,
                channel: ch + 1,
            });
        }
    }

    /// RPN data entry: the bend range (RPN 0) and the MPE Configuration Message (RPN 6). True
    /// if it was one of those.
    fn data_entry(&mut self, ch: u8, value: u8) -> bool {
        let (msb, lsb) = self.chan[ch as usize].rpn;
        if msb != 0 {
            return false;
        }
        if lsb == 6 && (ch == 0 || ch == 15) {
            let n = value.min(15);
            if ch == 0 {
                self.lower = n;
                if n + self.upper > 14 {
                    self.upper = 14u8.saturating_sub(n);
                }
            } else {
                self.upper = n;
                if n + self.lower > 14 {
                    self.lower = 14u8.saturating_sub(n);
                }
            }
            self.configured = self.lower > 0 || self.upper > 0;
            return true;
        }
        if lsb == 0 && self.is_member(ch) {
            let lower_zone = self.lower > 0 && ch <= self.lower;
            for c in 0..16u8 {
                if self.is_member(c) && (c <= self.lower) == lower_zone {
                    self.range[c as usize] = value.min(96) as f32;
                }
            }
            return true;
        }
        false
    }

    /// One channel message (`status` with its channel, and its data bytes): what it becomes,
    /// in order, through `out`. `on`: the MPE setting.
    pub fn feed(&mut self, status: u8, d1: u8, d2: u8, on: bool, mut out: impl FnMut(Action)) {
        let (kind, ch) = (status & 0xf0, status & 0x0f);
        let mpe = self.active(on) && self.is_member(ch);
        let c = ch as usize;
        // The note's id with its pitch: its channel, where MPE plays it.
        let id = if mpe { ch + 1 } else { 0 };
        match kind {
            0x90 | 0x80 => {
                let velocity = if kind == 0x90 { d2 } else { 0 };
                out(Action::Note {
                    pitch: d1,
                    velocity,
                    channel: id,
                });
                // Held notes are kept on every member channel, so MPE turned on mid-note
                // reaches them.
                if self.is_member(ch) && velocity > 0 {
                    self.chan[c].hold(d1);
                }
                if mpe && velocity > 0 {
                    // Where the channel stands, so a bend or press before the note-on is heard.
                    let st = self.chan[c];
                    for (kind, value) in [
                        (EventKind::NoteBend, st.bend),
                        (EventKind::NoteSlide, st.slide),
                        (EventKind::NotePressure, st.pressure),
                    ] {
                        if value != 0.0 {
                            out(Action::Expr {
                                kind,
                                pitch: d1,
                                value,
                                channel: id,
                            });
                        }
                    }
                } else if velocity == 0 {
                    self.chan[c].release(d1);
                }
            }
            0xa0 => out(Action::Expr {
                kind: EventKind::NotePressure,
                pitch: d1,
                value: d2 as f32 / 127.0,
                channel: id,
            }),
            0xb0 => {
                // An RPN's selectors are kept here, not played.
                if d1 == 101 {
                    self.chan[c].rpn.0 = d2;
                    return;
                } else if d1 == 100 {
                    self.chan[c].rpn.1 = d2;
                    return;
                }
                if d1 == 6 && self.data_entry(ch, d2) {
                    return;
                }
                let value = d2 as f32 / 127.0;
                if mpe && d1 == SLIDE_CC {
                    self.chan[c].slide = value;
                    self.each(ch, EventKind::NoteSlide, value, &mut out);
                } else {
                    out(Action::Control {
                        kind: EventKind::Cc,
                        number: d1,
                        value,
                    });
                }
            }
            0xe0 => {
                let v = bend_value(d1, d2);
                if mpe {
                    let st = v * self.range[c];
                    self.chan[c].bend = st;
                    self.each(ch, EventKind::NoteBend, st, &mut out);
                } else {
                    out(Action::Control {
                        kind: EventKind::Bend,
                        number: 0,
                        value: v,
                    });
                }
            }
            0xd0 => {
                let value = d1 as f32 / 127.0;
                if mpe {
                    self.chan[c].pressure = value;
                    self.each(ch, EventKind::NotePressure, value, &mut out);
                } else {
                    out(Action::Control {
                        kind: EventKind::Pressure,
                        number: 0,
                        value,
                    });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(m: &mut Mpe, msgs: &[[u8; 3]], on: bool) -> Vec<Action> {
        let mut out = Vec::new();
        for b in msgs {
            m.feed(b[0], b[1], b[2], on, |a| out.push(a));
        }
        out
    }

    fn exprs(v: &[Action]) -> Vec<(EventKind, u8, f32)> {
        v.iter()
            .filter_map(|a| match *a {
                Action::Expr {
                    kind, pitch, value, ..
                } => Some((kind, pitch, value)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_member_channels_bend_moves_only_its_own_note() {
        let mut m = Mpe::default();
        // Note-on ch 2 p60, ch 3 p64, then +2 semitones on ch 2 only (the referee's repro).
        let full = bend_value(0, 64 + 64 / 24); // about 1/24 of the way up
        let out = run(
            &mut m,
            &[[0x91, 60, 100], [0x92, 64, 100], [0xe1, 0, 64 + 64 / 24]],
            true,
        );
        assert_eq!(
            exprs(&out),
            vec![(EventKind::NoteBend, 60, full * MEMBER_BEND)]
        );
        assert!(!out.iter().any(|a| matches!(a, Action::Control { .. })));
    }

    #[test]
    fn slide_and_pressure_are_the_notes_own_and_a_bend_before_the_note_is_heard_on_it() {
        let mut m = Mpe::default();
        let out = run(
            &mut m,
            &[
                [0xe4, 0, 96],
                [0x94, 62, 90],
                [0xb4, 74, 127],
                [0xd4, 64, 0],
                [0x84, 62, 0],
                [0xd4, 10, 0],
            ],
            true,
        );
        let e = exprs(&out);
        assert_eq!(e[0], (EventKind::NoteBend, 62, 0.5 * MEMBER_BEND));
        assert_eq!(e[1], (EventKind::NoteSlide, 62, 1.0));
        assert_eq!(e[2], (EventKind::NotePressure, 62, 64.0 / 127.0));
        assert_eq!(e.len(), 3, "nothing once the note is off");
    }

    #[test]
    fn without_mpe_a_channel_is_the_whole_track_and_poly_aftertouch_is_per_note() {
        let mut m = Mpe::default();
        let out = run(
            &mut m,
            &[[0x91, 60, 100], [0xe1, 0, 96], [0xa1, 60, 127]],
            false,
        );
        assert_eq!(
            out[1],
            Action::Control {
                kind: EventKind::Bend,
                number: 0,
                value: 0.5
            }
        );
        assert_eq!(exprs(&out), vec![(EventKind::NotePressure, 60, 1.0)]);
    }

    #[test]
    fn the_configuration_message_turns_mpe_on_and_rpn_0_sets_the_range() {
        let mut m = Mpe::default();
        // MCM: lower zone, 7 member channels; then the members' range 24.
        let mut out = run(
            &mut m,
            &[[0xb0, 101, 0], [0xb0, 100, 6], [0xb0, 6, 7]],
            false,
        );
        assert!(m.configured && m.is_member(7) && !m.is_member(8));
        assert!(out
            .iter()
            .all(|a| !matches!(a, Action::Control { number: 6, .. })));
        out = run(
            &mut m,
            &[
                [0xb1, 101, 0],
                [0xb1, 100, 0],
                [0xb1, 6, 24],
                [0x93, 60, 100],
                [0xe3, 0x7f, 0x7f],
            ],
            false,
        );
        let e = exprs(&out);
        assert!((e[0].2 - 24.0 * bend_value(0x7f, 0x7f)).abs() < 1e-6);
        // Channel 1 (the master) still bends the whole track.
        let out = run(&mut m, &[[0xe0, 0, 96]], false);
        assert!(matches!(
            out[0],
            Action::Control {
                kind: EventKind::Bend,
                ..
            }
        ));
    }
}
