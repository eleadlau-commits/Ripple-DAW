//! CV Envelope Follower (code 116): how loud the track is, followed every frame (a peak
//! detector with separate rise and fall times, as the Envelope Follower modulator,
//! `modulators.rs`) and sent to an interface output as a control voltage, `offset + level ×
//! envelope`. The sound passes on untouched; its value also drives its mappings.
//!
//! As Max for Live's CV Envelope Follower (CV Tools, studied through Ableton's public pages
//! only). The follower: U. Zölzer, ed., *DAFX*, 2nd ed., Wiley 2011, ch. 4.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use super::cv_io::{self, board_slot, board_write, out_channel, slew_step_at};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::modulators::{follower_value, FollowerSettings, FOLLOWER_N};

/// Its code: saved by the page in songs (`core/devices/cv-follower.js`). Never change it.
pub const CODE: u16 = 116;
pub const FLOATS: usize = FOLLOWER_N + 4;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cvEnvFollower.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 116,
    key: "cvEnvFollower",
    name: "CV Envelope Follower",
    role: crate::chain::Role::Audio,
    about: "Follows how loud the track is and sends it to an interface output as a control voltage. Rise and Fall set how quickly it follows. The sound passes on untouched, and the value can also move mapped controls. Desktop app only.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("gain", "Gain", -24.0, 24.0, 0.0, "dB")
            .param("CV Envelope Follower gain"),
        Field::log("rise", "Rise", 0.1, 1000.0, 10.0, "ms")
            .param("CV Envelope Follower rise"),
        Field::log("fall", "Fall", 1.0, 5000.0, 200.0, "ms")
            .param("CV Envelope Follower fall"),
        Field::linear("amount", "Amount", 0.0, 1.0, 1.0, ""),
        Field::flag("invert", "Invert", false),
        Field::linear("level", "Level", 0.0, 10.0, 5.0, "V")
            .param("CV Envelope Follower level"),
        Field::linear("cvOffset", "Offset", -10.0, 10.0, 0.0, "V")
            .param("CV Envelope Follower offset"),
        Field::int("out", "Out", 0.0, 32.0, 0.0),
    ],
    presets: &[
        ("Drum Follower", &[("rise", Value::Num(1.0)), ("fall", Value::Num(80.0)), ("gain", Value::Num(6.0)), ("out", Value::Num(3.0))]),
        ("Slow Swell", &[("rise", Value::Num(300.0)), ("fall", Value::Num(1500.0)), ("out", Value::Num(3.0))]),
        ("Ducking CV", &[("invert", Value::Flag(true)), ("rise", Value::Num(5.0)), ("fall", Value::Num(250.0)), ("out", Value::Num(3.0))]),
    ],
    check: Check {
        card: "cv-follower",
        heard: &[],
    },
    round_trip: Some(|v| CvFollowerSettings::from_floats(v).map(|s| s.to_floats().to_vec()).unwrap_or_default()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(
    CODE,
    "cvEnvFollower",
    FLOATS,
    Role::Audio,
    |m| Box::new(CvFollowerUnit::at_rate(m.max_block, m.sample_rate)),
)
.manifest(&MANIFEST)
.modulator()
.bench("CV Envelope Follower", || {
    CvFollowerSettings {
        out: 3,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CvFollowerSettings {
    pub follow: FollowerSettings,
    /// Volts at full level, 0..10.
    pub level: f32,
    pub offset: f32,
    pub out: u8,
    pub slot: f32,
}

impl Default for CvFollowerSettings {
    fn default() -> Self {
        Self {
            follow: FollowerSettings {
                on: true,
                ..FollowerSettings::default()
            },
            level: 5.0,
            offset: 0.0,
            out: 0,
            slot: 0.0,
        }
    }
}

impl CvFollowerSettings {
    /// The Envelope Follower's numbers, then level, offset, out, board slot.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < FLOATS {
            return None;
        }
        let k = FOLLOWER_N;
        Some(Self {
            follow: FollowerSettings::from_floats(v)?,
            level: v[k].clamp(0.0, 10.0),
            offset: v[k + 1].clamp(-10.0, 10.0),
            out: out_channel(v[k + 2]),
            slot: v[k + 3],
        })
    }

    pub fn to_floats(&self) -> [f32; FLOATS] {
        let mut v = [0.0; FLOATS];
        v[..FOLLOWER_N].copy_from_slice(&self.follow.to_floats());
        v[FOLLOWER_N..].copy_from_slice(&[self.level, self.offset, self.out as f32, self.slot]);
        v
    }
}

pub struct CvFollowerUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: CvFollowerSettings,
    gain: f32,
    rise: f32,
    fall: f32,
    level: f32,
    buf: Vec<f32>,
}

impl CvFollowerUnit {
    pub fn new(max_block: usize) -> Self {
        Self::at_rate(max_block, crate::SAMPLE_RATE as f32)
    }

    /// The same, at sample rate `fs`.
    pub fn at_rate(max_block: usize, fs: f32) -> Self {
        let mut u = Self {
            fs,
            s: CvFollowerSettings::default(),
            gain: 1.0,
            rise: 1.0,
            fall: 1.0,
            level: 0.0,
            buf: vec![0.0; max_block],
        };
        u.set(&CvFollowerSettings::default().to_floats());
        u
    }

    /// The block's envelope as volts into its buffer.
    pub fn render(&mut self, l: &[f32], r: &[f32]) -> &[f32] {
        let s = self.s;
        let n = l.len().min(r.len()).min(self.buf.len());
        let mut level = self.level;
        for ((o, a), b) in self.buf[..n].iter_mut().zip(l).zip(r) {
            let peak = a.abs().max(b.abs()) * self.gain;
            let peak = if peak.is_finite() { peak } else { 0.0 };
            level += (peak - level) * if peak > level { self.rise } else { self.fall };
            *o = s.offset + s.level * follower_value(&s.follow, level);
        }
        self.level = if level < 1e-9 { 0.0 } else { level };
        &self.buf[..n]
    }
}

impl Unit for CvFollowerUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = CvFollowerSettings::from_floats(&clean::<FLOATS>(v)) {
            self.s = s;
            self.gain = crate::fx::db_to_gain(s.follow.gain_db);
            self.rise = slew_step_at(s.follow.rise_ms, self.fs);
            self.fall = slew_step_at(s.follow.fall_ms, self.fs);
        }
    }
    fn always(&self) -> bool {
        self.s.follow.on && self.s.out != 0
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        if !self.s.follow.on {
            return;
        }
        let s = self.s;
        let last = self.render(l, r).last().copied();
        let n = l.len().min(r.len()).min(self.buf.len());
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
        let f = self.s.follow;
        f.on.then(|| follower_value(&f, self.level))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let s = CvFollowerSettings {
            level: 3.0,
            offset: 1.0,
            out: 4,
            slot: 5.0,
            ..Default::default()
        };
        assert_eq!(CvFollowerSettings::from_floats(&s.to_floats()), Some(s));
    }

    #[test]
    fn it_rises_with_the_sound_and_falls_after() {
        let mut u = CvFollowerUnit::new(48_000);
        let loud = vec![0.5f32; 4800];
        let v = u.render(&loud, &loud).to_vec();
        // 10 ms rise: after 100 ms it is there (half of full scale: 2.5 V of 5).
        assert!((v[4799] - 2.5).abs() < 0.01, "{}", v[4799]);
        let quiet = vec![0.0f32; 9600];
        let v = u.render(&quiet, &quiet).to_vec();
        // 200 ms fall: after 200 ms, 37% left.
        assert!((v[9599] - 2.5 * 0.368).abs() < 0.03, "{}", v[9599]);
    }
}
