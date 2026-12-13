//! CV In (code 117): a control voltage from an interface input moves Ripple's parameters. The
//! input is scaled, offset and smoothed, then read across a range (0..range, or ±range when
//! bipolar) as a modulator's value 0..1, which its mappings carry to any parameter on the
//! track as a macro does. The sound passes on untouched.
//!
//! As Max for Live's CV In (CV Tools, studied through Ableton's public pages only).

use ripple_device_sdk::{Check, Field, Manifest, Value};
use super::cv_io::{self, board_slot, board_write, in_channel};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/cv-in.js`). Never change it.
pub const CODE: u16 = 117;
pub const FLOATS: usize = 8;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cvIn.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 117,
    key: "cvIn",
    name: "CV In",
    role: crate::chain::Role::Audio,
    about: "Reads a control voltage from an interface input and uses it to move Ripple’s controls. Scale, offset and smoothing shape it, and its mappings carry it to any parameter on the track. The sound passes on untouched. Desktop app only.",
    fields: &[
        Field::flag("on", "On", true),
        Field::int("input", "Input", 0.0, 32.0, 0.0),
        Field::linear("gain", "Gain", -2.0, 2.0, 1.0, "")
            .param("CV In gain"),
        Field::linear("offset", "Offset", -10.0, 10.0, 0.0, "V")
            .param("CV In offset"),
        Field::linear("smooth", "Smooth", 0.0, 2000.0, 0.0, "ms")
            .param("CV In smooth"),
        Field::flag("bipolar", "Bipolar", false),
        Field::linear("range", "Range", 0.1, 10.0, 5.0, "V")
            .param("CV In range"),
    ],
    presets: &[
        ("Unipolar 0 to 5 V", &[("input", Value::Num(1.0)), ("range", Value::Num(5.0))]),
        ("Bipolar ±5 V", &[("input", Value::Num(1.0)), ("range", Value::Num(5.0)), ("bipolar", Value::Flag(true))]),
        ("Smoothed 0 to 10 V", &[("input", Value::Num(1.0)), ("range", Value::Num(10.0)), ("smooth", Value::Num(50.0))]),
    ],
    check: Check {
        card: "cv-in",
        heard: &[],
    },
    round_trip: Some(|v| CvInSettings::from_floats(v).map(|s| s.to_floats().to_vec()).unwrap_or_default()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "cvIn", FLOATS, Role::Audio, |m| {
    Box::new(CvInUnit::at_rate(m.max_block, m.sample_rate))
})
.manifest(&MANIFEST)
.modulator()
.bench("CV In (smoothed)", || {
    CvInSettings {
        input: 1,
        smooth_ms: 20.0,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CvInSettings {
    pub on: bool,
    pub input: u8,
    /// -2..2.
    pub gain: f32,
    /// Volts added, -10..10.
    pub offset: f32,
    pub smooth_ms: f32,
    pub bipolar: bool,
    /// Volts across the value's whole range (or each half when bipolar), 0.1..10.
    pub range: f32,
    pub slot: f32,
}

impl Default for CvInSettings {
    fn default() -> Self {
        Self {
            on: true,
            input: 0,
            gain: 1.0,
            offset: 0.0,
            smooth_ms: 0.0,
            bipolar: false,
            range: 5.0,
            slot: 0.0,
        }
    }
}

impl CvInSettings {
    /// on, input, gain, offset, smooth (ms), bipolar, range (V), board slot.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            input: in_channel(v[1]),
            gain: v[2].clamp(-2.0, 2.0),
            offset: v[3].clamp(-10.0, 10.0),
            smooth_ms: v[4].clamp(0.0, 2000.0),
            bipolar: v[5] != 0.0,
            range: v[6].clamp(0.1, 10.0),
            slot: v[7],
        })
    }

    pub fn to_floats(&self) -> [f32; FLOATS] {
        [
            self.on as u32 as f32,
            self.input as f32,
            self.gain,
            self.offset,
            self.smooth_ms,
            self.bipolar as u32 as f32,
            self.range,
            self.slot,
        ]
    }
}

/// The value 0..1 a voltage stands for.
pub fn in_value(s: &CvInSettings, volts: f32) -> f32 {
    let v = if s.bipolar {
        0.5 + 0.5 * volts / s.range
    } else {
        volts / s.range
    };
    v.clamp(0.0, 1.0)
}

pub struct CvInUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: CvInSettings,
    step: f32,
    volts: f32,
    buf: Vec<f32>,
}

impl CvInUnit {
    pub fn new(max_block: usize) -> Self {
        Self::at_rate(max_block, crate::SAMPLE_RATE as f32)
    }

    /// The same, at sample rate `fs`.
    pub fn at_rate(max_block: usize, fs: f32) -> Self {
        Self {
            fs,
            s: CvInSettings::default(),
            step: 1.0,
            volts: 0.0,
            buf: vec![0.0; max_block],
        }
    }

    /// Follows a block of input (samples), smoothed; the volts at its end.
    pub fn follow(&mut self, input: &[f32]) -> f32 {
        let s = self.s;
        for &x in input {
            let target = cv_io::sample_to_volts(x) * s.gain + s.offset;
            if target.is_finite() {
                self.volts += (target - self.volts) * self.step;
            }
        }
        if input.is_empty() {
            self.volts += (s.offset - self.volts) * self.step;
        }
        self.volts
    }
}

impl Unit for CvInUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = CvInSettings::from_floats(&clean::<FLOATS>(v)) {
            self.s = s;
            self.step = cv_io::slew_step_at(s.smooth_ms, self.fs);
        }
    }
    fn always(&self) -> bool {
        self.s.on && self.s.input != 0
    }
    fn live_only(&self) -> bool {
        self.s.on && self.s.input != 0
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        if !self.s.on {
            return;
        }
        let n = l.len().min(self.buf.len());
        let mut buf = std::mem::take(&mut self.buf);
        cv_io::receive(ctx.io, self.s.input, &mut buf[..n]);
        let v = self.follow(&buf[..n]);
        self.buf = buf;
        if let Some(slot) = board_slot(self.s.slot) {
            board_write(slot, 0, v);
        }
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then(|| in_value(&self.s, self.volts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let s = CvInSettings {
            input: 4,
            gain: -1.0,
            offset: 2.0,
            smooth_ms: 30.0,
            bipolar: true,
            range: 2.5,
            slot: 6.0,
            ..Default::default()
        };
        assert_eq!(CvInSettings::from_floats(&s.to_floats()), Some(s));
    }

    #[test]
    fn a_voltage_is_read_as_a_value() {
        let mut u = CvInUnit::new(64);
        let mut s = CvInSettings::default();
        u.set(&s.to_floats());
        // 2.5 V of a 5 V range: half way.
        assert_eq!(u.follow(&[0.25; 64]), 2.5);
        assert_eq!(u.modulation(), Some(0.5));
        s.bipolar = true;
        u.set(&s.to_floats());
        assert_eq!(u.follow(&[-0.5; 64]), -5.0);
        assert_eq!(u.modulation(), Some(0.0));
        s.gain = 0.5;
        s.offset = 1.0;
        u.set(&s.to_floats());
        assert_eq!(u.follow(&[0.2; 64]), 2.0);
    }
}
