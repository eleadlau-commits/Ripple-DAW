//! CV Triggers (instrument code 20, parameters' holder 128): plays modular drum modules from the
//! track's notes. Eight triggers, each answering one note with a pulse (a trigger of a set
//! length, or a gate held as long as the note) on an interface output, at a level that can
//! follow the velocity. The notes default to a Drum Rack's first eight pads (C1 up), so a drum
//! clip plays them as it stands.
//!
//! As Max for Live's CV Triggers (CV Tools, studied through Ableton's public pages only).

use ripple_device_sdk::{Field, Manifest, Value};
use super::cv_io::{self, board_slot, board_write, out_channel};
use crate::chain::KindInfo;
use crate::instrument::{Instrument, InstrumentInfo};

/// Its code (the page's `rl_instrument_kind` and `rl_synth3` kind; songs keep its name).
pub const CODE: u8 = 20;
/// Its parameters' holder's code ([`KindInfo::instrument_params`]).
pub const PARAMS: u16 = 128;
pub const TRIGGERS: usize = 8;
pub const FLOATS: usize = 2 * TRIGGERS + 5;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cvTriggers.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 128,
    key: "cvTriggers",
    name: "CV Triggers",
    role: crate::chain::Role::Params,
    about: "Plays modular drum modules from the track’s notes. Each of eight triggers answers one note with a pulse on an interface output: a short trigger, or a gate held as long as the note, at a level that can follow velocity. Desktop app only.",
    tags: &["instrument", "cv", "modular", "eurorack", "trigger", "gate", "drums", "tools"],
    fields: &[
        Field::int("note0", "Note 1", 0.0, 127.0, 36.0)
            .param("CV Triggers note 1"),
        Field::int("note1", "Note 2", 0.0, 127.0, 37.0)
            .param("CV Triggers note 2"),
        Field::int("note2", "Note 3", 0.0, 127.0, 38.0)
            .param("CV Triggers note 3"),
        Field::int("note3", "Note 4", 0.0, 127.0, 39.0)
            .param("CV Triggers note 4"),
        Field::int("note4", "Note 5", 0.0, 127.0, 40.0)
            .param("CV Triggers note 5"),
        Field::int("note5", "Note 6", 0.0, 127.0, 41.0)
            .param("CV Triggers note 6"),
        Field::int("note6", "Note 7", 0.0, 127.0, 42.0)
            .param("CV Triggers note 7"),
        Field::int("note7", "Note 8", 0.0, 127.0, 43.0)
            .param("CV Triggers note 8"),
        Field::int("out0", "Out 0", 0.0, 32.0, 0.0),
        Field::int("out1", "Out 1", 0.0, 32.0, 0.0),
        Field::int("out2", "Out 2", 0.0, 32.0, 0.0),
        Field::int("out3", "Out 3", 0.0, 32.0, 0.0),
        Field::int("out4", "Out 4", 0.0, 32.0, 0.0),
        Field::int("out5", "Out 5", 0.0, 32.0, 0.0),
        Field::int("out6", "Out 6", 0.0, 32.0, 0.0),
        Field::int("out7", "Out 7", 0.0, 32.0, 0.0),
        Field::flag("gate", "Gate", false),
        Field::linear("length", "Length", 1.0, 200.0, 10.0, "ms")
            .param("CV Triggers length"),
        Field::linear("level", "Level", 0.0, 10.0, 5.0, "V")
            .param("CV Triggers level"),
        Field::flag("velocity", "Velocity", false),
        Field::linear("slot", "Slot", 0.0, 1.0, 0.0, "").computed(),
    ],
    presets: &[
        ("Eight Triggers", &[("out0", Value::Num(3.0)), ("out1", Value::Num(4.0)), ("out2", Value::Num(5.0)), ("out3", Value::Num(6.0)), ("out4", Value::Num(7.0)), ("out5", Value::Num(8.0)), ("out6", Value::Num(9.0)), ("out7", Value::Num(10.0))]),
        ("Three Drum Modules", &[("out0", Value::Num(3.0)), ("note1", Value::Num(38.0)), ("out1", Value::Num(4.0)), ("note2", Value::Num(42.0)), ("out2", Value::Num(5.0))]),
        ("Gates", &[("gate", Value::Flag(true)), ("out0", Value::Num(3.0)), ("out1", Value::Num(4.0)), ("out2", Value::Num(5.0)), ("out3", Value::Num(6.0))]),
    ],
    round_trip: Some(|v| CvTriggersSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] =
    &[
        KindInfo::instrument_params(PARAMS, "cvTriggersParams", CODE, FLOATS)
.manifest(&MANIFEST).bench(
            "CV Triggers (8 outputs)",
            || {
                let mut s = CvTriggersSettings::default();
                for (k, t) in s.outs.iter_mut().enumerate() {
                    *t = 3 + k as u8;
                }
                s.to_floats().to_vec()
            },
        ),
    ];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "cvTriggers",
    floats: FLOATS,
    make: |m| Box::new(CvTriggers::at_rate(m.sample_rate)),
}];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CvTriggersSettings {
    pub notes: [u8; TRIGGERS],
    pub outs: [u8; TRIGGERS],
    /// Gates held as long as the note (else triggers of `length_ms`).
    pub gate: bool,
    pub length_ms: f32,
    /// Volts at full velocity, 0..10.
    pub level: f32,
    /// The level follows the velocity.
    pub velocity: bool,
    pub slot: f32,
}

impl Default for CvTriggersSettings {
    fn default() -> Self {
        Self {
            notes: std::array::from_fn(|k| 36 + k as u8),
            outs: [0; TRIGGERS],
            gate: false,
            length_ms: 10.0,
            level: 5.0,
            velocity: false,
            slot: 0.0,
        }
    }
}

impl CvTriggersSettings {
    /// The eight notes, the eight outputs, gate, length (ms), level, velocity, board slot.
    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            notes: std::array::from_fn(|k| at(k).clamp(0.0, 127.0) as u8),
            outs: std::array::from_fn(|k| out_channel(at(TRIGGERS + k))),
            gate: at(16) != 0.0,
            length_ms: at(17).clamp(1.0, 200.0),
            level: at(18).clamp(0.0, 10.0),
            velocity: at(19) != 0.0,
            slot: at(20),
        }
    }

    pub fn to_floats(&self) -> [f32; FLOATS] {
        let mut v = [0.0; FLOATS];
        for k in 0..TRIGGERS {
            v[k] = self.notes[k] as f32;
            v[TRIGGERS + k] = self.outs[k] as f32;
        }
        v[16..].copy_from_slice(&[
            self.gate as u32 as f32,
            self.length_ms,
            self.level,
            self.velocity as u32 as f32,
            self.slot,
        ]);
        v
    }
}

pub struct CvTriggers {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: CvTriggersSettings,
    /// Frames each trigger stays high (u32::MAX: a gate held), and its level.
    left: [u32; TRIGGERS],
    level: [f32; TRIGGERS],
    /// Hits since it was made, each trigger (for the card's lights).
    hits: [u32; TRIGGERS],
    buf: [f32; 256],
    /// The block's place on the interface's clock, and how far into it this stretch starts.
    io: crate::external::Io,
    at: usize,
}

impl Default for CvTriggers {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: CvTriggersSettings::default(),
            left: [0; TRIGGERS],
            level: [0.0; TRIGGERS],
            hits: [0; TRIGGERS],
            buf: [0.0; 256],
            io: crate::external::Io::NONE,
            at: 0,
        }
    }
}

impl CvTriggers {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    fn length(&self) -> u32 {
        (self.s.length_ms * 0.001 * self.fs).max(1.0) as u32
    }

    /// Trigger `k`'s next `out.len()` frames (volts), counting it down.
    pub fn render(&mut self, k: usize, out: &mut [f32]) {
        for o in out.iter_mut() {
            *o = if self.left[k] > 0 {
                if self.left[k] != u32::MAX {
                    self.left[k] -= 1;
                }
                self.level[k]
            } else {
                0.0
            };
        }
    }

    pub fn hits(&self) -> [u32; TRIGGERS] {
        self.hits
    }
}

impl Instrument for CvTriggers {
    fn set(&mut self, v: &[f32]) {
        self.s = CvTriggersSettings::from_floats(v);
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let len = if self.s.gate { u32::MAX } else { self.length() };
        for k in 0..TRIGGERS {
            if self.s.notes[k] == pitch {
                self.left[k] = len;
                self.level[k] = self.s.level * if self.s.velocity { velocity } else { 1.0 };
                self.hits[k] = self.hits[k].wrapping_add(1);
            }
        }
    }
    fn note_off(&mut self, pitch: u8) {
        for k in 0..TRIGGERS {
            if self.s.notes[k] == pitch && self.left[k] == u32::MAX {
                self.left[k] = 0;
            }
        }
    }
    fn release_all(&mut self) {
        for l in &mut self.left {
            if *l == u32::MAX {
                *l = 0;
            }
        }
    }
    fn block(&mut self, io: crate::external::Io) {
        self.io = io;
        self.at = 0;
    }
    fn sends_io(&self) -> bool {
        self.s.outs.iter().any(|&o| o != 0)
    }
    fn active(&self) -> bool {
        self.s.outs.iter().any(|&o| o != 0) || self.s.slot != 0.0
    }
    fn process(&mut self, left: &mut [f32], _right: &mut [f32]) -> bool {
        for start in (0..left.len()).step_by(256) {
            let n = (left.len() - start).min(256);
            for k in 0..TRIGGERS {
                let ch = self.s.outs[k];
                if ch == 0 {
                    // Not wired: still counted down, so a trigger never waits for its output.
                    self.left[k] = match self.left[k] {
                        u32::MAX => u32::MAX,
                        l => l.saturating_sub(n as u32),
                    };
                    continue;
                }
                let mut buf = self.buf;
                self.render(k, &mut buf[..n]);
                for x in &mut buf[..n] {
                    *x = cv_io::volts_to_sample(*x);
                }
                cv_io::send(self.io.later(self.at + start), ch, &buf[..n]);
            }
        }
        if let Some(slot) = board_slot(self.s.slot) {
            for (k, h) in self.hits.iter().enumerate() {
                board_write(slot, k, *h as f32);
            }
        }
        self.at += left.len();
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let mut s = CvTriggersSettings {
            gate: true,
            length_ms: 4.0,
            level: 8.0,
            velocity: true,
            slot: 2.0,
            ..Default::default()
        };
        s.outs[2] = 5;
        s.notes[7] = 49;
        assert_eq!(CvTriggersSettings::from_floats(&s.to_floats()), s);
    }

    #[test]
    fn a_note_fires_its_trigger_for_its_length() {
        let mut t = CvTriggers::default();
        let mut s = CvTriggersSettings {
            length_ms: 1.0,
            velocity: true,
            ..Default::default()
        };
        s.outs[2] = 5;
        t.set(&s.to_floats());
        t.note_on(38, 0.5);
        let mut out = [0.0; 100];
        t.render(2, &mut out);
        assert!(out[..48].iter().all(|&x| x == 2.5), "48 frames at half of 5 V");
        assert!(out[48..].iter().all(|&x| x == 0.0));
        t.render(0, &mut out);
        assert!(out.iter().all(|&x| x == 0.0), "another trigger stays low");
        // As gates: held until the note ends.
        s.gate = true;
        t.set(&s.to_floats());
        t.note_on(38, 1.0);
        t.render(2, &mut out);
        assert!(out.iter().all(|&x| x == 5.0));
        t.note_off(38);
        t.render(2, &mut out);
        assert!(out.iter().all(|&x| x == 0.0));
        assert_eq!(t.hits()[2], 2);
    }
}
