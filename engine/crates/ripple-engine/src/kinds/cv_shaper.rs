//! CV Shaper (code 115): a drawn shape (the Shaper modulator's breakpoints, `modulators.rs`)
//! played every frame and sent to an interface output as a control voltage. It runs free (on
//! the song's beat when synced and playing), starts again at each note the track plays
//! (Retrigger) or plays once per note and holds its end (One Shot): a multi-stage envelope for
//! a modular voice. Its value drives its mappings as the Shaper's does.
//!
//! As Max for Live's CV Shaper (CV Tools, studied through Ableton's public pages only).

use ripple_device_sdk::{Check, Field, Manifest, Saved};
use super::cv_io::{self, board_slot, board_write, out_channel};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::effects::synced_phase;
use crate::instrument::InstrumentInfo;
use crate::modulators::{shape_at, ShaperSettings, SHAPER_N};
use crate::NoteEvent;

/// Its code: saved by the page in songs (`core/devices/cv-shaper.js`). Never change it.
pub const CODE: u16 = 115;
pub const FLOATS: usize = SHAPER_N + 6;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cvShaper.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 115,
    key: "cvShaper",
    name: "CV Shaper",
    role: crate::chain::Role::Audio,
    about: "A shape you draw, sent to an interface output as a control voltage. It runs free, starts again with each note, or plays once per note and holds its end, which makes a multi-stage envelope for a modular voice. Desktop app only.",
    fields: &[
        Field::flag("on", "On", true),
        Field::flag("sync", "Sync", true).saved(Saved::Truthy),
        Field::log("rate", "Rate", 0.01, 40.0, 1.0, "Hz")
            .param("CV Shaper rate"),
        Field::linear("beats", "Beats", 0.0625, 64.0, 4.0, ""),
        Field::linear("amount", "Amount", 0.0, 1.0, 1.0, "%")
            .param("CV Shaper amount"),
        Field::linear("offset", "Phase", 0.0, 1.0, 0.0, "%")
            .param("CV Shaper phase"),
        Field::linear("count", "Count", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("smooth", "Smooth", 0.0, 1.0, 0.0, "%")
            .param("CV Shaper smooth"),
        Field::choice("trigger", "Trigger", &["free", "retrigger", "oneShot"], 0),
        Field::linear("level", "Level", 0.0, 10.0, 5.0, ""),
        Field::linear("cvOffset", "Cv Offset", -10.0, 10.0, 0.0, ""),
        Field::flag("bipolar", "Bipolar", false),
        Field::int("out", "Out", 0.0, 32.0, 0.0),
    ],
    check: Check {
        card: "cv-shaper",
        heard: &[],
    },
    // No round trip: the page's `floats` puts the drawn points (the shaper's numbers past
    // `smooth`) between these fields and the last ones, so the layout is not the struct's order.
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "cvShaper", FLOATS, Role::Audio, |m| {
    Box::new(CvShaperUnit::at_rate(m.max_block, m.sample_rate))
})
.manifest(&MANIFEST)
.modulator()
.notes()
.bench("CV Shaper (synced, 3 points)", || {
    CvShaperSettings {
        out: 3,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Trigger {
    #[default]
    Free,
    Retrigger,
    OneShot,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CvShaperSettings {
    pub shape: ShaperSettings,
    pub trigger: Trigger,
    pub level: f32,
    pub offset: f32,
    pub bipolar: bool,
    pub out: u8,
    pub slot: f32,
}

impl Default for CvShaperSettings {
    fn default() -> Self {
        Self {
            shape: ShaperSettings {
                on: true,
                ..ShaperSettings::default()
            },
            trigger: Trigger::Free,
            level: 5.0,
            offset: 0.0,
            bipolar: false,
            out: 0,
            slot: 0.0,
        }
    }
}

impl CvShaperSettings {
    /// The Shaper's numbers, then trigger, level, offset, bipolar, out, board slot.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < FLOATS {
            return None;
        }
        let k = SHAPER_N;
        Some(Self {
            shape: ShaperSettings::from_floats(v)?,
            trigger: match v[k] as i32 {
                1 => Trigger::Retrigger,
                2 => Trigger::OneShot,
                _ => Trigger::Free,
            },
            level: v[k + 1].clamp(0.0, 10.0),
            offset: v[k + 2].clamp(-10.0, 10.0),
            bipolar: v[k + 3] != 0.0,
            out: out_channel(v[k + 4]),
            slot: v[k + 5],
        })
    }

    pub fn to_floats(&self) -> [f32; FLOATS] {
        let mut v = [0.0; FLOATS];
        v[..SHAPER_N].copy_from_slice(&self.shape.to_floats());
        v[SHAPER_N..].copy_from_slice(&[
            self.trigger as u32 as f32,
            self.level,
            self.offset,
            self.bipolar as u32 as f32,
            self.out as f32,
            self.slot,
        ]);
        v
    }
}

/// The shape's level (0..1, after its amount) as volts.
pub fn shaper_volts(s: &CvShaperSettings, y: f32) -> f32 {
    let y = (0.5 + s.shape.amount * (y - 0.5)).clamp(0.0, 1.0);
    s.offset + s.level * if s.bipolar { 2.0 * y - 1.0 } else { y }
}

pub struct CvShaperUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: CvShaperSettings,
    phase: f64,
    /// Frames into the block where notes started it again this block (at most 32).
    starts: [u32; 32],
    nstarts: usize,
    /// A One Shot that has played to its end.
    done: bool,
    /// The smoothed shape level, 0..1.
    y: f32,
    buf: Vec<f32>,
}

impl CvShaperUnit {
    pub fn new(max_block: usize) -> Self {
        Self::at_rate(max_block, crate::SAMPLE_RATE as f32)
    }

    /// The same, at sample rate `fs`.
    pub fn at_rate(max_block: usize, fs: f32) -> Self {
        Self {
            fs,
            s: CvShaperSettings::default(),
            // At its end: a One Shot waits for a note.
            phase: 1.0,
            starts: [0; 32],
            nstarts: 0,
            done: true,
            y: 0.0,
            buf: vec![0.0; max_block],
        }
    }

    /// One block of volts into its buffer.
    pub fn render(&mut self, n: usize, clock: &crate::effects::Clock) -> &[f32] {
        let s = self.s;
        let sh = s.shape;
        let n = n.min(self.buf.len());
        let fpb = clock.frames_per_beat.max(1.0);
        let free_synced = sh.sync && clock.playing && s.trigger == Trigger::Free;
        let step = if sh.sync {
            1.0 / (sh.beats.max(1.0 / 64.0) as f64 * fpb)
        } else {
            sh.hz.max(0.0) as f64 / self.fs as f64
        };
        let smooth = cv_io::slew_step_at(500.0 * sh.smooth, self.fs);
        let mut next = 0;
        for (i, o) in self.buf[..n].iter_mut().enumerate() {
            while next < self.nstarts && self.starts[next] as usize <= i {
                self.phase = 0.0;
                self.done = false;
                next += 1;
            }
            if free_synced {
                self.phase = synced_phase(clock.quarters + i as f64 / fpb, sh.beats);
            } else if s.trigger == Trigger::OneShot {
                if !self.done {
                    self.phase += step;
                    if self.phase >= 1.0 {
                        self.phase = 1.0;
                        self.done = true;
                    }
                }
            } else {
                self.phase = (self.phase + step).rem_euclid(1.0);
            }
            let p = if s.trigger == Trigger::OneShot {
                self.phase.min(1.0) as f32
            } else {
                ((self.phase + sh.offset as f64).rem_euclid(1.0)) as f32
            };
            let y = shape_at(&sh.points[..sh.count], p);
            self.y += (y - self.y) * smooth;
            *o = shaper_volts(&s, self.y);
        }
        self.nstarts = 0;
        &self.buf[..n]
    }
}

impl Unit for CvShaperUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = CvShaperSettings::from_floats(&clean::<FLOATS>(v)) {
            self.s = s;
        }
    }
    fn notes(&mut self, events: &[NoteEvent]) {
        if self.s.trigger == Trigger::Free {
            return;
        }
        for e in events.iter().filter(|e| e.on) {
            if self.nstarts < self.starts.len() {
                self.starts[self.nstarts] = e.at;
                self.nstarts += 1;
            }
        }
    }
    fn always(&self) -> bool {
        self.s.shape.on && self.s.out != 0
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        if !self.s.shape.on {
            self.nstarts = 0;
            return;
        }
        let s = self.s;
        let last = self.render(l.len(), &ctx.clock).last().copied();
        let n = l.len().min(self.buf.len());
        if s.out != 0 {
            for x in &mut self.buf[..n] {
                *x = cv_io::volts_to_sample(*x);
            }
            cv_io::send(ctx.io, s.out, &self.buf[..n]);
        }
        if let Some(slot) = board_slot(s.slot) {
            board_write(slot, 0, last.unwrap_or(0.0));
        }
    }
    fn modulation(&self) -> Option<f32> {
        let a = self.s.shape.amount;
        self.s
            .shape
            .on
            .then(|| (0.5 + a * (self.y - 0.5)).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Clock;

    #[test]
    fn settings_round_trip() {
        let s = CvShaperSettings {
            trigger: Trigger::OneShot,
            level: 8.0,
            offset: -2.0,
            bipolar: true,
            out: 7,
            slot: 1.0,
            ..Default::default()
        };
        assert_eq!(CvShaperSettings::from_floats(&s.to_floats()), Some(s));
    }

    #[test]
    fn a_one_shot_plays_once_per_note_and_holds_its_end() {
        let mut u = CvShaperUnit::new(48_000);
        let mut s = CvShaperSettings {
            trigger: Trigger::OneShot,
            ..Default::default()
        };
        s.shape.sync = false;
        s.shape.hz = 10.0; // 100 ms
        s.shape.count = 2;
        s.shape.points[0] = (0.0, 1.0);
        s.shape.points[1] = (1.0, 0.0);
        u.set(&s.to_floats());
        u.notes(&[NoteEvent::note(100, true, 60, 1.0)]);
        let v = u.render(48_000, &Clock::STOPPED).to_vec();
        assert!(v[..100].iter().all(|&x| x.abs() < 1e-3), "waits for its note");
        assert!((v[101] - 5.0).abs() < 0.01, "starts at the top: {}", v[101]);
        assert!((v[100 + 2400] - 2.5).abs() < 0.05, "half way down: {}", v[2500]);
        assert!(v[10_000..].iter().all(|&x| x.abs() < 1e-3), "holds its end");
    }

    #[test]
    fn free_and_synced_it_is_on_the_beat() {
        let mut u = CvShaperUnit::new(64);
        let s = CvShaperSettings::default(); // up and down over 4 beats
        u.set(&s.to_floats());
        let clock = Clock {
            playing: true,
            quarters: 2.0,
            frames_per_beat: 24_000.0,
        };
        let v = u.render(4, &clock);
        assert!((v[0] - 5.0).abs() < 0.01, "the peak half way: {}", v[0]);
    }
}
