//! CV Utility (code 113): two control voltages, A and B, each from an interface input (or none,
//! its offset alone: a DC level to automate), each scaled (an attenuverter) and offset, then
//! combined (crossfaded, added, multiplied, the lower, the higher or the difference), slewed
//! (separate rise and fall) and, if asked, quantised to semitones at 1 V per octave. The result
//! goes to output A, B on its own to output B, and the result is also a modulator's value
//! (±5 V across its mappings' ranges), so it moves Ripple's parameters too.
//!
//! As Max for Live's CV Utility (CV Tools, studied through Ableton's public pages only); the
//! arithmetic is plain.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use super::cv_io::{self, board_slot, board_write, in_channel, out_channel, slew_step_at};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/cv-utility.js`). Never change it.
pub const CODE: u16 = 113;
pub const FLOATS: usize = 15;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cvUtility.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 113,
    key: "cvUtility",
    name: "CV Utility",
    role: crate::chain::Role::Audio,
    about: "Takes two control voltages from interface inputs (or just their offsets), scales and offsets them, and combines them: mix, add, multiply, min, max or A minus B. It can slew and quantise the result to semitones. The result goes to interface outputs and can move mapped controls. Desktop app only.",
    fields: &[
        Field::flag("on", "On", true),
        Field::int("inA", "In A", 0.0, 32.0, 0.0),
        Field::int("inB", "In B", 0.0, 32.0, 0.0),
        Field::linear("gainA", "Gain A", -2.0, 2.0, 1.0, "")
            .param("CV Utility gain A"),
        Field::linear("offsetA", "Offset A", -10.0, 10.0, 0.0, "V")
            .param("CV Utility offset A"),
        Field::linear("gainB", "Gain B", -2.0, 2.0, 1.0, "")
            .param("CV Utility gain B"),
        Field::linear("offsetB", "Offset B", -10.0, 10.0, 0.0, "V")
            .param("CV Utility offset B"),
        Field::choice("mode", "Mode", &["mix", "add", "multiply", "min", "max", "difference"], 0),
        Field::linear("mix", "Mix", 0.0, 1.0, 0.0, "%")
            .param("CV Utility mix"),
        Field::linear("rise", "Rise", 0.0, 5000.0, 0.0, "ms")
            .param("CV Utility rise"),
        Field::linear("fall", "Fall", 0.0, 5000.0, 0.0, "ms")
            .param("CV Utility fall"),
        Field::int("outA", "Out A", 0.0, 32.0, 0.0),
        Field::int("outB", "Out B", 0.0, 32.0, 0.0),
        Field::flag("quantize", "Quantize", false),
    ],
    presets: &[
        ("Automation to CV", &[("offsetA", Value::Num(0.0)), ("outA", Value::Num(3.0))]),
        ("VCA (A × B)", &[("mode", Value::Name("multiply")), ("inA", Value::Num(1.0)), ("inB", Value::Num(2.0)), ("outA", Value::Num(3.0))]),
        ("Slew Limiter", &[("inA", Value::Num(1.0)), ("rise", Value::Num(200.0)), ("fall", Value::Num(200.0)), ("outA", Value::Num(3.0))]),
        ("Pitch Quantizer", &[("inA", Value::Num(1.0)), ("quantize", Value::Flag(true)), ("outA", Value::Num(3.0))]),
        ("Crossfade A to B", &[("mode", Value::Name("mix")), ("inA", Value::Num(1.0)), ("inB", Value::Num(2.0)), ("mix", Value::Num(0.5)), ("outA", Value::Num(3.0))]),
    ],
    check: Check {
        card: "cv-utility",
        heard: &[],
    },
    round_trip: Some(|v| CvUtilitySettings::from_floats(v).map(|s| s.to_floats().to_vec()).unwrap_or_default()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "cvUtility", FLOATS, Role::Audio, |m| {
    Box::new(CvUtilityUnit::at_rate(m.max_block, m.sample_rate))
})
.manifest(&MANIFEST)
.modulator()
.bench("CV Utility (A × B, slewed)", || {
    CvUtilitySettings {
        on: true,
        mode: Mode::Multiply,
        offset_a: 2.0,
        offset_b: 1.5,
        rise_ms: 20.0,
        fall_ms: 80.0,
        out_a: 3,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// A crossfaded into B by the mix.
    #[default]
    Mix,
    Add,
    Multiply,
    Min,
    Max,
    /// A minus B.
    Difference,
}

impl Mode {
    pub fn from_index(i: u32) -> Mode {
        [
            Mode::Mix,
            Mode::Add,
            Mode::Multiply,
            Mode::Min,
            Mode::Max,
            Mode::Difference,
        ][i.min(5) as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CvUtilitySettings {
    pub on: bool,
    pub in_a: u8,
    pub in_b: u8,
    /// Attenuverters, -2..2.
    pub gain_a: f32,
    /// Volts added, -10..10.
    pub offset_a: f32,
    pub gain_b: f32,
    pub offset_b: f32,
    pub mode: Mode,
    /// A to B, 0..1 (Mix only).
    pub mix: f32,
    pub rise_ms: f32,
    pub fall_ms: f32,
    pub out_a: u8,
    pub out_b: u8,
    /// To the nearest semitone at 1 V per octave.
    pub quantize: bool,
    /// Its board slot (the card's meter), 0: none.
    pub slot: f32,
}

impl Default for CvUtilitySettings {
    fn default() -> Self {
        Self {
            on: true,
            in_a: 0,
            in_b: 0,
            gain_a: 1.0,
            offset_a: 0.0,
            gain_b: 1.0,
            offset_b: 0.0,
            mode: Mode::Mix,
            mix: 0.0,
            rise_ms: 0.0,
            fall_ms: 0.0,
            out_a: 0,
            out_b: 0,
            quantize: false,
            slot: 0.0,
        }
    }
}

impl CvUtilitySettings {
    /// on, in A, in B, gain A, offset A, gain B, offset B, mode, mix, rise, fall, out A, out B,
    /// quantize, board slot.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            in_a: in_channel(v[1]),
            in_b: in_channel(v[2]),
            gain_a: v[3].clamp(-2.0, 2.0),
            offset_a: v[4].clamp(-10.0, 10.0),
            gain_b: v[5].clamp(-2.0, 2.0),
            offset_b: v[6].clamp(-10.0, 10.0),
            mode: Mode::from_index(v[7].max(0.0) as u32),
            mix: v[8].clamp(0.0, 1.0),
            rise_ms: v[9].clamp(0.0, 5000.0),
            fall_ms: v[10].clamp(0.0, 5000.0),
            out_a: out_channel(v[11]),
            out_b: out_channel(v[12]),
            quantize: v[13] != 0.0,
            slot: v[14],
        })
    }

    pub fn to_floats(&self) -> [f32; FLOATS] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            self.in_a as f32,
            self.in_b as f32,
            self.gain_a,
            self.offset_a,
            self.gain_b,
            self.offset_b,
            self.mode as u32 as f32,
            self.mix,
            self.rise_ms,
            self.fall_ms,
            self.out_a as f32,
            self.out_b as f32,
            b(self.quantize),
            self.slot,
        ]
    }
}

/// A and B (volts, after their gains and offsets) combined.
pub fn combine(mode: Mode, mix: f32, a: f32, b: f32) -> f32 {
    match mode {
        Mode::Mix => a + (b - a) * mix,
        Mode::Add => a + b,
        // Volts times volts, read as a VCA: B at 10 V passes A whole.
        Mode::Multiply => a * b / cv_io::VOLTS_FULL_SCALE,
        Mode::Min => a.min(b),
        Mode::Max => a.max(b),
        Mode::Difference => a - b,
    }
}

/// Volts to the nearest semitone at 1 V per octave.
pub fn quantize_volts(v: f32) -> f32 {
    (v * 12.0).round() / 12.0
}

/// A modulator's value for a voltage: ±5 V across 0..1.
pub fn cv_value(volts: f32) -> f32 {
    (0.5 + volts / 10.0).clamp(0.0, 1.0)
}

/// A slew towards `target` from `level`, with separate rise and fall steps.
#[inline]
pub fn slew(level: f32, target: f32, rise: f32, fall: f32) -> f32 {
    level + (target - level) * if target > level { rise } else { fall }
}

pub struct CvUtilityUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: CvUtilitySettings,
    a: Vec<f32>,
    b: Vec<f32>,
    level: [f32; 2],
    steps: [f32; 2],
}

impl CvUtilityUnit {
    pub fn new(max_block: usize) -> Self {
        Self::at_rate(max_block, crate::SAMPLE_RATE as f32)
    }

    /// The same, at sample rate `fs`.
    pub fn at_rate(max_block: usize, fs: f32) -> Self {
        Self {
            fs,
            s: CvUtilitySettings::default(),
            a: vec![0.0; max_block],
            b: vec![0.0; max_block],
            level: [0.0; 2],
            steps: [1.0; 2],
        }
    }

    /// One block's outputs (volts) into its own buffers: A's result, then B alone.
    pub fn render(&mut self, n: usize, io: crate::external::Io) -> (&[f32], &[f32]) {
        let s = self.s;
        let n = n.min(self.a.len());
        cv_io::receive(io, s.in_a, &mut self.a[..n]);
        cv_io::receive(io, s.in_b, &mut self.b[..n]);
        let [rise, fall] = self.steps;
        let [mut la, mut lb] = self.level;
        for (a, b) in self.a[..n].iter_mut().zip(&mut self.b[..n]) {
            let va = cv_io::sample_to_volts(*a) * s.gain_a + s.offset_a;
            let vb = cv_io::sample_to_volts(*b) * s.gain_b + s.offset_b;
            la = slew(la, combine(s.mode, s.mix, va, vb), rise, fall);
            lb = slew(lb, vb, rise, fall);
            *a = if s.quantize { quantize_volts(la) } else { la };
            *b = if s.quantize { quantize_volts(lb) } else { lb };
        }
        self.level = [la, lb];
        (&self.a[..n], &self.b[..n])
    }
}

impl Unit for CvUtilityUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = CvUtilitySettings::from_floats(&clean::<FLOATS>(v)) {
            self.s = s;
            self.steps = [slew_step_at(s.rise_ms, self.fs), slew_step_at(s.fall_ms, self.fs)];
        }
    }
    fn always(&self) -> bool {
        self.s.on && (self.s.out_a != 0 || self.s.out_b != 0 || self.s.in_a != 0 || self.s.in_b != 0)
    }
    fn live_only(&self) -> bool {
        self.s.on && (self.s.in_a != 0 || self.s.in_b != 0)
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = l.len().min(self.a.len());
        let (a, b) = self.render(n, ctx.io);
        let (last_a, last_b) = (a.last().copied(), b.last().copied());
        for (buf, ch) in [(&mut self.a, s.out_a), (&mut self.b, s.out_b)] {
            if ch != 0 {
                for x in &mut buf[..n] {
                    *x = cv_io::volts_to_sample(*x);
                }
                cv_io::send(ctx.io, ch, &buf[..n]);
            }
        }
        if let Some(slot) = board_slot(s.slot) {
            board_write(slot, 0, last_a.unwrap_or(0.0));
            board_write(slot, 1, last_b.unwrap_or(0.0));
        }
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then(|| cv_value(self.level[0]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let s = CvUtilitySettings {
            in_a: 3,
            in_b: 4,
            gain_a: -0.5,
            offset_a: 2.0,
            mode: Mode::Max,
            mix: 0.3,
            rise_ms: 10.0,
            out_a: 5,
            out_b: 6,
            quantize: true,
            slot: 2.0,
            ..Default::default()
        };
        assert_eq!(CvUtilitySettings::from_floats(&s.to_floats()), Some(s));
    }

    #[test]
    fn combines_and_quantises() {
        assert_eq!(combine(Mode::Mix, 0.25, 0.0, 4.0), 1.0);
        assert_eq!(combine(Mode::Add, 0.0, 1.0, 2.0), 3.0);
        assert_eq!(combine(Mode::Multiply, 0.0, 3.0, 10.0), 3.0);
        assert_eq!(combine(Mode::Min, 0.0, 3.0, -1.0), -1.0);
        assert_eq!(combine(Mode::Max, 0.0, 3.0, -1.0), 3.0);
        assert_eq!(combine(Mode::Difference, 0.0, 3.0, 1.0), 2.0);
        assert!((quantize_volts(0.49) - 0.5).abs() < 1e-6);
        assert_eq!(cv_value(0.0), 0.5);
        assert_eq!(cv_value(5.0), 1.0);
    }

    #[test]
    fn offsets_alone_are_a_dc_level_and_slew_glides() {
        let mut u = CvUtilityUnit::new(512);
        let mut s = CvUtilitySettings {
            offset_a: 2.5,
            offset_b: -1.0,
            ..Default::default()
        };
        u.set(&s.to_floats());
        let (a, b) = u.render(64, crate::external::Io::NONE);
        assert!(a.iter().all(|&x| x == 2.5));
        assert!(b.iter().all(|&x| x == -1.0));
        s.offset_a = 5.0;
        s.rise_ms = 10.0;
        u.set(&s.to_floats());
        let (a, _) = u.render(480, crate::external::Io::NONE);
        // 480 frames is one time constant: 63% of the way.
        assert!((a[479] - (2.5 + 2.5 * 0.632)).abs() < 0.02, "{}", a[479]);
        assert!(a.windows(2).all(|w| w[1] >= w[0]));
    }
}
