//! Roar: multi-stage saturation. Up to three stages, each a shaper (nine curves, with drive and
//! bias) and a filter after it, routed one of five ways: a single stage, three in series, three
//! in parallel, mid and side (stage one on the mid, two on the side), or three bands (a stage
//! each). The stages run oversampled (2x or 4x); a compressor follows them, and a feedback path
//! (a delay, free or synced, through a band pass) sends the output back to the input.
//!
//! Sources (published descriptions; no code was copied):
//! * oversampling is [`crate::inserts::Oversampler`]'s halfband filters (Crochiere & Rabiner,
//!   "Multirate Digital Signal Processing", 1983);
//! * the filters are the zero-delay-feedback SVF (Zavalishin, "The Art of VA Filter Design",
//!   rev. 2.1.2, 2020, ch. 4; Simper, Cytomic 2013) tuned for the oversampled rate;
//! * the folding curves are the usual sine and triangle wavefolders (e.g. Esqueda, Pöntynen,
//!   Parker & Bilbao, "Virtual Analog Models of the Lockhart and Serge Wavefolders", Applied
//!   Sciences 2017, for their character);
//! * the bands are split by [`crate::effects::Crossover`] (4th-order Linkwitz-Riley).

use ripple_device_sdk::{Field, Manifest, Saved, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::devices::fast_tanh;
use crate::effects::{svf_k, Clock, Crossover, FilterKind, Svf, SvfCoefs};
use crate::fx::{db_to_gain, fast_db, fast_gain, gain_reduction};
use crate::fx2::{flush, read_ring};
use crate::inserts::{Oversampler, OS_BLOCK};
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::interp::ring_for;
use ripple_dsp::smooth::{one_pole_at, rescale_pole};
use ripple_dsp::svf::svf_g_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 18;
/// How many numbers its settings take.
pub const FLOATS: usize = ROAR_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/roar.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 18,
    key: "roar",
    name: "Roar",
    role: Role::Audio,
    about: "Saturation in up to three stages, each with one of nine curves, a bias and a filter. The stages run single, in series, in parallel, mid/side or by frequency band, oversampled, with feedback for screaming tones.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("routing", "Routing", &["single", "serial", "parallel", "midSide", "multiband"], 0),
        Field::linear("input", "Input", -24.0, 24.0, 0.0, "dB")
            .param("Roar input"),
        Field::int("oversample", "Oversample", 1.0, 4.0, 2.0).saved(Saved::OneOf(&[1.0, 2.0, 4.0])),
        Field::flag("on1", "On1", true),
        Field::choice("shape1", "Shape1", &["soft", "tube", "diode", "hard", "fold", "triFold", "rectify", "fractal", "crush"], 0),
        Field::linear("drive1", "Drive", -12.0, 48.0, 12.0, "dB")
            .param("Roar drive"),
        Field::linear("bias1", "Bias1", -1.0, 1.0, 0.0, ""),
        Field::choice("filter1", "Filter1", &["off", "lowpass", "bandpass", "highpass", "notch"], 0),
        Field::log("freq1", "Filter", 20.0, 20000.0, 2000.0, "Hz")
            .param("Roar filter"),
        Field::linear("res1", "Res1", 0.0, 1.0, 0.3, ""),
        Field::linear("level1", "Level1", -36.0, 12.0, 0.0, ""),
        Field::flag("on2", "On2", true),
        Field::choice("shape2", "Shape2", &["soft", "tube", "diode", "hard", "fold", "triFold", "rectify", "fractal", "crush"], 1),
        Field::linear("drive2", "Drive2", -12.0, 48.0, 6.0, ""),
        Field::linear("bias2", "Bias2", -1.0, 1.0, 0.0, ""),
        Field::choice("filter2", "Filter2", &["off", "lowpass", "bandpass", "highpass", "notch"], 0),
        Field::linear("freq2", "Freq2", 20.0, 20000.0, 2000.0, ""),
        Field::linear("res2", "Res2", 0.0, 1.0, 0.3, ""),
        Field::linear("level2", "Level2", -36.0, 12.0, 0.0, ""),
        Field::flag("on3", "On3", true),
        Field::choice("shape3", "Shape3", &["soft", "tube", "diode", "hard", "fold", "triFold", "rectify", "fractal", "crush"], 4),
        Field::linear("drive3", "Drive3", -12.0, 48.0, 3.0, ""),
        Field::linear("bias3", "Bias3", -1.0, 1.0, 0.0, ""),
        Field::choice("filter3", "Filter3", &["off", "lowpass", "bandpass", "highpass", "notch"], 0),
        Field::linear("freq3", "Freq3", 20.0, 20000.0, 2000.0, ""),
        Field::linear("res3", "Res3", 0.0, 1.0, 0.3, ""),
        Field::linear("level3", "Level3", -36.0, 12.0, 0.0, ""),
        Field::linear("feedback", "Feedback", 0.0, 1.0, 0.0, "")
            .param("Roar feedback"),
        Field::linear("fbTime", "Fb time", 2.0, 1000.0, 50.0, ""),
        Field::flag("fbSync", "Fb sync", false),
        Field::linear("fbBeats", "Fb beats", 0.015625, 2.0, 0.25, ""),
        Field::linear("fbFreq", "Fb freq", 20.0, 20000.0, 1000.0, ""),
        Field::linear("lowFreq", "Low freq", 30.0, 2000.0, 200.0, ""),
        Field::linear("highFreq", "High freq", 400.0, 16000.0, 2500.0, ""),
        Field::linear("comp", "Comp", 0.0, 1.0, 0.0, ""),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, ""),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, "")
            .param("Roar dry/wet"),
    ],
    presets: &[
        ("Warm Saturation", &[("routing", Value::Name("single")), ("shape1", Value::Name("tube")), ("drive1", Value::Num(9.0)), ("mix", Value::Num(0.8))]),
        ("Fold Growl", &[("routing", Value::Name("serial")), ("shape1", Value::Name("fold")), ("drive1", Value::Num(18.0)), ("filter1", Value::Name("bandpass")), ("freq1", Value::Num(900.0)), ("res1", Value::Num(0.5)), ("shape2", Value::Name("soft")), ("drive2", Value::Num(6.0))]),
        ("Multiband Grit", &[("routing", Value::Name("multiband")), ("shape1", Value::Name("soft")), ("drive1", Value::Num(6.0)), ("shape2", Value::Name("tube")), ("drive2", Value::Num(12.0)), ("shape3", Value::Name("crush")), ("drive3", Value::Num(4.0)), ("level3", Value::Num(-6.0)), ("comp", Value::Num(0.3))]),
        ("Screaming Feedback", &[("routing", Value::Name("single")), ("shape1", Value::Name("diode")), ("drive1", Value::Num(20.0)), ("feedback", Value::Num(0.6)), ("fbTime", Value::Num(12.0)), ("fbFreq", Value::Num(1800.0)), ("mix", Value::Num(0.6))]),
    ],
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "roar", FLOATS, Role::Audio, |m| {
    roar_unit_at(m.sample_rate)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Roar: its feedback lines made with it.
pub struct RoarUnit(Roar);

/// A new Roar at the standard rate (control side: allocates).
pub fn roar_unit() -> Box<dyn Unit> {
    roar_unit_at(SAMPLE_RATE as f32)
}

/// A new Roar at sample rate `fs` (control side: allocates).
pub fn roar_unit_at(fs: f32) -> Box<dyn Unit> {
    let mut r = Roar::at_rate(fs);
    let _ = r.give(Box::new(RoarLines::at_rate(fs)));
    Box::new(RoarUnit(r))
}

impl Unit for RoarUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = RoarSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        self.0.tail(frames_per_beat)
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
}

/// The numbers the kind reads for these settings (the inverse of `from_floats`).
pub fn roar_floats(s: &RoarSettings) -> [f32; FLOATS] {
    let b = |x: bool| x as u32 as f32;
    let mut v = [0.0; FLOATS];
    v[..4].copy_from_slice(&[
        b(s.on),
        s.routing as u32 as f32,
        s.input_db,
        s.oversample as f32,
    ]);
    for (i, st) in s.stages.iter().enumerate() {
        let o = 4 + 8 * i;
        v[o..o + 8].copy_from_slice(&[
            b(st.on),
            st.shape as u32 as f32,
            st.drive_db,
            st.bias,
            st.filter as f32,
            st.freq,
            st.res,
            st.level_db,
        ]);
    }
    v[28..].copy_from_slice(&[
        s.fb_amount,
        s.fb_ms,
        b(s.fb_sync),
        s.fb_beats,
        s.fb_freq,
        s.low,
        s.high,
        s.comp,
        s.output_db,
        s.mix,
    ]);
    v
}

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

/// The stages' DC blockers' pole at the standard rate (about 5 Hz, as
/// [`crate::devices::dc_block`]'s).
const DC_POLE: f32 = 1.0 - std::f32::consts::TAU * 5.0 / 48_000.0;

/// A DC blocker with pole `pole` (`y = x - x1 + pole * y1`).
#[inline]
fn dc_block(z: &mut [f32; 2], pole: f32, x: f32) -> f32 {
    let y = x - z[0] + pole * z[1];
    *z = [x, y];
    y
}

pub const ROAR_FLOATS: usize = 38;
pub const STAGES: usize = 3;
/// The feedback line, a power of two (1.36 s).
const LINE: usize = 1 << 16;
const DRY: usize = 64;
/// The shortest feedback time, frames: never shorter than a chunk, so a chunk reads only what
/// earlier chunks wrote.
const FB_MIN: f32 = 96.0;

/// The shaper's curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Soft,
    Tube,
    Diode,
    Hard,
    Fold,
    TriFold,
    Rectify,
    Fractal,
    Crush,
}

impl Shape {
    pub const ALL: [Shape; 9] = [
        Shape::Soft,
        Shape::Tube,
        Shape::Diode,
        Shape::Hard,
        Shape::Fold,
        Shape::TriFold,
        Shape::Rectify,
        Shape::Fractal,
        Shape::Crush,
    ];

    pub fn from_index(i: u32) -> Shape {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }

    /// The curve at `x`: slope about 1 at 0 and bounded (within ±1.2) everywhere.
    #[inline]
    pub fn at(self, x: f32) -> f32 {
        match self {
            Shape::Soft => fast_tanh(x),
            // Asymmetric: the negative half saturates earlier (even harmonics).
            Shape::Tube => {
                if x >= 0.0 {
                    fast_tanh(x)
                } else {
                    fast_tanh(1.6 * x) / 1.6
                }
            }
            Shape::Diode => {
                if x >= 0.0 {
                    1.0 - (-x.min(20.0)).exp()
                } else {
                    -0.35 * (1.0 - x.max(-20.0).exp())
                }
            }
            Shape::Hard => x.clamp(-1.0, 1.0),
            Shape::Fold => (x.clamp(-64.0, 64.0) * std::f32::consts::FRAC_PI_2).sin(),
            Shape::TriFold => ((x.clamp(-64.0, 64.0) - 1.0).rem_euclid(4.0) - 2.0).abs() - 1.0,
            Shape::Rectify => {
                let t = fast_tanh(x);
                0.7 * t.abs() + 0.3 * t
            }
            Shape::Fractal => {
                let x = x.clamp(-64.0, 64.0);
                0.6 * fast_tanh(x) + 0.2 * (2.2 * x).sin() + 0.06 * (9.1 * x).sin()
            }
            Shape::Crush => (fast_tanh(x) * 8.0).round() / 8.0,
        }
    }
}

/// One stage's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stage {
    pub on: bool,
    pub shape: Shape,
    pub drive_db: f32,
    /// Added before the curve (-1..1): makes it lopsided.
    pub bias: f32,
    /// 0 off, then low pass, band pass, high pass, notch.
    pub filter: u32,
    pub freq: f32,
    pub res: f32,
    pub level_db: f32,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            on: true,
            shape: Shape::Soft,
            drive_db: 12.0,
            bias: 0.0,
            filter: 0,
            freq: 2000.0,
            res: 0.3,
            level_db: 0.0,
        }
    }
}

/// How the stages are wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Routing {
    #[default]
    Single,
    Serial,
    Parallel,
    MidSide,
    Multiband,
}

impl Routing {
    pub fn from_index(i: u32) -> Routing {
        match i {
            1 => Routing::Serial,
            2 => Routing::Parallel,
            3 => Routing::MidSide,
            4 => Routing::Multiband,
            _ => Routing::Single,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoarSettings {
    pub on: bool,
    pub routing: Routing,
    pub input_db: f32,
    /// 1, 2 or 4.
    pub oversample: u32,
    pub stages: [Stage; STAGES],
    /// Feedback 0..1, its time (ms, or `fb_beats` of the tempo when synced) and band pass (Hz).
    pub fb_amount: f32,
    pub fb_ms: f32,
    pub fb_sync: bool,
    pub fb_beats: f32,
    pub fb_freq: f32,
    /// The band splits (Multiband), Hz.
    pub low: f32,
    pub high: f32,
    /// The compressor after the stages, 0..1.
    pub comp: f32,
    pub output_db: f32,
    pub mix: f32,
}

impl Default for RoarSettings {
    fn default() -> Self {
        Self {
            on: false,
            routing: Routing::Single,
            input_db: 0.0,
            oversample: 2,
            stages: [
                Stage::default(),
                Stage {
                    shape: Shape::Tube,
                    drive_db: 6.0,
                    ..Stage::default()
                },
                Stage {
                    shape: Shape::Fold,
                    drive_db: 3.0,
                    ..Stage::default()
                },
            ],
            fb_amount: 0.0,
            fb_ms: 50.0,
            fb_sync: false,
            fb_beats: 0.25,
            fb_freq: 1000.0,
            low: 200.0,
            high: 2500.0,
            comp: 0.0,
            output_db: 0.0,
            mix: 1.0,
        }
    }
}

impl RoarSettings {
    /// on, routing (single serial parallel mid/side multiband), input (dB), oversampling, then
    /// per stage (3): on, shape, drive (dB), bias, filter (off lp bp hp notch), freq, res,
    /// level (dB); then feedback amount, time (ms), sync, beats, freq; low and high splits;
    /// compressor; output (dB); mix.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < ROAR_FLOATS {
            return None;
        }
        let b = |i: usize| v[i] != 0.0;
        let stage = |o: usize| Stage {
            on: b(o),
            shape: Shape::from_index(v[o + 1].max(0.0) as u32),
            drive_db: v[o + 2].clamp(-12.0, 48.0),
            bias: v[o + 3].clamp(-1.0, 1.0),
            filter: (v[o + 4].max(0.0) as u32).min(4),
            freq: v[o + 5].clamp(20.0, 20_000.0),
            res: v[o + 6].clamp(0.0, 1.0),
            level_db: v[o + 7].clamp(-36.0, 12.0),
        };
        Some(Self {
            on: b(0),
            routing: Routing::from_index(v[1].max(0.0) as u32),
            input_db: v[2].clamp(-24.0, 24.0),
            oversample: match v[3] as u32 {
                0 | 1 => 1,
                2 | 3 => 2,
                _ => 4,
            },
            stages: [stage(4), stage(12), stage(20)],
            fb_amount: v[28].clamp(0.0, 1.0),
            fb_ms: v[29].clamp(2.0, 1000.0),
            fb_sync: b(30),
            fb_beats: v[31].clamp(1.0 / 64.0, 2.0),
            fb_freq: v[32].clamp(20.0, 20_000.0),
            low: v[33].clamp(30.0, 2000.0),
            high: v[34].clamp(400.0, 16_000.0),
            comp: v[35].clamp(0.0, 1.0),
            output_db: v[36].clamp(-36.0, 12.0),
            mix: v[37].clamp(0.0, 1.0),
        })
    }

    /// The stages a lane runs in series: Serial all three; every other wiring one.
    fn serial(&self) -> bool {
        self.routing == Routing::Serial
    }

    /// The feedback time, frames, at the standard rate.
    pub fn fb_frames(&self, frames_per_beat: f64) -> f32 {
        self.fb_frames_at(frames_per_beat, SAMPLE_RATE as f32)
    }

    /// [`RoarSettings::fb_frames`] at sample rate `fs` (held inside the line made for it).
    pub fn fb_frames_at(&self, frames_per_beat: f64, fs: f32) -> f32 {
        let f = if self.fb_sync {
            (self.fb_beats as f64 * frames_per_beat) as f32
        } else {
            self.fb_ms * 0.001 * fs
        };
        f.clamp(FB_MIN, (ring_for(LINE, fs) - 8) as f32)
    }
}

/// A stage's numbers for a block, at the rate it runs at.
#[derive(Debug, Clone, Copy)]
struct StageRun {
    on: bool,
    shape: Shape,
    drive: f32,
    bias: f32,
    kind: Option<FilterKind>,
    coefs: SvfCoefs,
    level: f32,
    /// The DC blocker's pole at the rate the stage runs at.
    dc: f32,
}

impl StageRun {
    fn new(s: &Stage, factor: u32, fs: f32) -> Self {
        let kind = match s.filter {
            1 => Some(FilterKind::LowPass),
            2 => Some(FilterKind::BandPass),
            3 => Some(FilterKind::HighPass),
            4 => Some(FilterKind::Notch),
            _ => None,
        };
        let rate = fs * factor as f32;
        let g = (std::f32::consts::PI * s.freq.clamp(10.0, 0.45 * rate) / rate).tan();
        let drive = db_to_gain(s.drive_db);
        Self {
            on: s.on,
            shape: s.shape,
            drive,
            bias: s.bias * 0.5,
            kind,
            coefs: SvfCoefs::new(g, svf_k(s.res)),
            // A driven curve is louder: bring it back towards the input's level.
            level: db_to_gain(s.level_db) / drive.sqrt().max(1.0),
            dc: rescale_pole(DC_POLE, fs),
        }
    }
}

/// One lane's stage states: a filter and a DC blocker per stage.
#[derive(Debug, Clone, Copy, Default)]
struct Lane {
    svf: [Svf; STAGES],
    dc: [[f32; 2]; STAGES],
}

impl Lane {
    /// One frame through stage `k` (what [`Lane::stage_buf`] does to a buffer).
    #[cfg(test)]
    fn stage(&mut self, k: usize, r: &StageRun, x: f32) -> f32 {
        let y = r.shape.at(x * r.drive + r.bias);
        let y = dc_block(&mut self.dc[k], r.dc, y);
        let y = match r.kind {
            Some(kind) => self.svf[k].tick(&r.coefs, kind, y),
            None => y,
        };
        y * r.level
    }

    /// [`Lane::stage`] over a whole buffer, one step at a time (the curve, the DC blocker, the
    /// filter, the level), each step's choice made once: every frame gets the same arithmetic
    /// in the same order, so the result is the same to the bit, and the curve's loop has no
    /// branch on the shape in it.
    fn stage_buf(&mut self, k: usize, r: &StageRun, b: &mut [f32]) {
        let (drive, bias) = (r.drive, r.bias);
        macro_rules! curve {
            ($shape:expr) => {
                for v in b.iter_mut() {
                    *v = $shape.at(*v * drive + bias);
                }
            };
        }
        match r.shape {
            Shape::Soft => curve!(Shape::Soft),
            Shape::Tube => curve!(Shape::Tube),
            Shape::Diode => curve!(Shape::Diode),
            Shape::Hard => curve!(Shape::Hard),
            Shape::Fold => curve!(Shape::Fold),
            Shape::TriFold => curve!(Shape::TriFold),
            Shape::Rectify => curve!(Shape::Rectify),
            Shape::Fractal => curve!(Shape::Fractal),
            Shape::Crush => curve!(Shape::Crush),
        }
        let (z, pole) = (&mut self.dc[k], r.dc);
        for v in b.iter_mut() {
            *v = dc_block(z, pole, *v);
        }
        if let Some(kind) = r.kind {
            let (f, c) = (&mut self.svf[k], &r.coefs);
            macro_rules! filter {
                ($kind:expr) => {
                    for v in b.iter_mut() {
                        *v = f.tick(c, $kind, *v);
                    }
                };
            }
            match kind {
                FilterKind::LowPass => filter!(FilterKind::LowPass),
                FilterKind::HighPass => filter!(FilterKind::HighPass),
                FilterKind::BandPass => filter!(FilterKind::BandPass),
                FilterKind::Notch => filter!(FilterKind::Notch),
            }
        }
        for v in b.iter_mut() {
            *v *= r.level;
        }
    }

    fn flush(&mut self) {
        for s in &mut self.svf {
            s.flush();
        }
        for z in self.dc.iter_mut().flatten() {
            flush(z);
        }
    }
}

/// The feedback lines: made on the control side the first time Roar is on.
#[derive(Debug, Clone)]
pub struct RoarLines {
    line: [Vec<f32>; 2],
}

impl Default for RoarLines {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl RoarLines {
    /// The lines for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let len = ring_for(LINE, fs);
        Self {
            line: [vec![0.0; len], vec![0.0; len]],
        }
    }
}

#[derive(Debug)]
pub struct Roar {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: RoarSettings,
    mem: Option<Box<RoarLines>>,
    os: [Oversampler; 6],
    lanes: [Lane; 6],
    xo: Crossover,
    dry: [crate::fx2::Floats<DRY>; 2],
    dry_pos: usize,
    write: usize,
    fb_svf: [Svf; 2],
    comp_env: f32,
    /// Gains in use: input, wet, dry.
    gains: [f32; 3],
}

impl Default for Roar {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Roar {
    /// A Roar for sample rate `fs` (its lines come with [`Roar::give`]).
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: RoarSettings::default(),
            mem: None,
            os: Default::default(),
            lanes: Default::default(),
            xo: Crossover::default(),
            dry: Default::default(),
            dry_pos: 0,
            write: 0,
            fb_svf: Default::default(),
            comp_env: 0.0,
            gains: [0.0; 3],
        }
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    fn factor(&self) -> u32 {
        self.s.oversample
    }

    pub fn latency(&self) -> usize {
        if self.s.on {
            Oversampler::latency(self.factor())
        } else {
            0
        }
    }

    fn gains(s: &RoarSettings) -> [f32; 3] {
        let out = db_to_gain(s.output_db);
        [db_to_gain(s.input_db), s.mix * out, (1.0 - s.mix) * out]
    }

    pub fn set(&mut self, s: &RoarSettings) {
        let fresh = (s.on && !self.s.on) || s.oversample != self.s.oversample;
        if fresh {
            self.os = Default::default();
            self.lanes = Default::default();
            self.dry = Default::default();
            self.gains = Self::gains(s);
        }
        let snap = fresh || s.routing != self.s.routing;
        self.s = *s;
        self.xo.set_at(s.low, s.high, snap, self.fs as f64);
    }

    pub fn give(&mut self, mem: Box<RoarLines>) -> Option<Box<RoarLines>> {
        self.mem.replace(mem)
    }

    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        if !self.s.on {
            return 0;
        }
        let short = self.fs as u64 / 5;
        if self.s.fb_amount > 0.0 {
            let fb = self.s.fb_frames_at(frames_per_beat, self.fs);
            crate::echo::echo_tail_at(self.s.fb_amount, fb, self.fs) + short
        } else {
            short
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        let factor = self.factor();
        let late = Oversampler::latency(factor);
        let fs = self.fs;
        let runs: [StageRun; STAGES] =
            std::array::from_fn(|k| StageRun::new(&s.stages[k], factor, fs));
        let to = Self::gains(&s);
        let from = self.gains;
        let fb_frames = s.fb_frames_at(clock.frames_per_beat, fs);
        let fb_coefs = SvfCoefs::new(svf_g_at(s.fb_freq, fs), svf_k(0.5));
        let fb_amount = if self.mem.is_some() { s.fb_amount } else { 0.0 };
        let comp_threshold = -6.0 - 24.0 * s.comp;
        let comp_ratio = 1.0 + 7.0 * s.comp;
        let (comp_a, comp_r) = (one_pole_at(300.0, fs), one_pole_at(5.0, fs));
        let serial = s.serial();
        let line_mask = ring_for(LINE, fs) - 1;
        let parallel_count = runs.iter().filter(|r| r.on).count().max(1) as f32;
        let mut i0 = 0;
        while i0 < n {
            let m = (n - i0).min(OS_BLOCK);
            let mut x = [[0.0f32; OS_BLOCK]; 2];
            let mut dry = [[0.0f32; OS_BLOCK]; 2];
            for i in 0..m {
                let t = (i0 + i + 1) as f32 / n as f32;
                let gin = from[0] + (to[0] - from[0]) * t;
                let (l, r) = (left[i0 + i], right[i0 + i]);
                let mut fb = [0.0f32; 2];
                if let (Some(mem), true) = (&self.mem, fb_amount > 0.0) {
                    let w = (self.write + i) & line_mask;
                    fb = [
                        read_ring(&mem.line[0], w, fb_frames),
                        read_ring(&mem.line[1], w, fb_frames),
                    ];
                }
                x[0][i] = l * gin + fb[0];
                x[1][i] = r * gin + fb[1];
                // The dry sound, held back as long as the oversampling holds the wet.
                let p = (self.dry_pos + i) & (DRY - 1);
                self.dry[0].0[p] = l;
                self.dry[1].0[p] = r;
                let q = (p + DRY - late) & (DRY - 1);
                dry[0][i] = self.dry[0].0[q];
                dry[1][i] = self.dry[1].0[q];
            }
            self.dry_pos = (self.dry_pos + m) & (DRY - 1);
            // Into lanes.
            let mut lanes = [[0.0f32; OS_BLOCK]; 6];
            let count = match s.routing {
                Routing::MidSide => {
                    for i in 0..m {
                        lanes[0][i] = 0.5 * (x[0][i] + x[1][i]);
                        lanes[1][i] = 0.5 * (x[0][i] - x[1][i]);
                    }
                    2
                }
                Routing::Multiband => {
                    let mut bands = [[[0.0f32; 64]; 2]; 3];
                    self.xo.split(&x[0][..m], &x[1][..m], &mut bands);
                    for (b, band) in bands.iter().enumerate() {
                        for c in 0..2 {
                            lanes[2 * b + c][..m].copy_from_slice(&band[c][..m]);
                        }
                    }
                    6
                }
                _ => {
                    lanes[0][..m].copy_from_slice(&x[0][..m]);
                    lanes[1][..m].copy_from_slice(&x[1][..m]);
                    2
                }
            };
            for (li, lane_buf) in lanes.iter_mut().enumerate().take(count) {
                let lane = &mut self.lanes[li];
                let routing = s.routing;
                let mut run = |b: &mut [f32]| match routing {
                    Routing::Single => lane.stage_buf(0, &runs[0], b),
                    Routing::Parallel => {
                        let mut sum = [0.0f32; 4 * OS_BLOCK];
                        let sum = &mut sum[..b.len()];
                        for (k, r) in runs.iter().enumerate() {
                            if r.on {
                                let mut y = [0.0f32; 4 * OS_BLOCK];
                                let y = &mut y[..b.len()];
                                y.copy_from_slice(b);
                                lane.stage_buf(k, r, y);
                                for (s, y) in sum.iter_mut().zip(y.iter()) {
                                    *s += y;
                                }
                            }
                        }
                        for (v, s) in b.iter_mut().zip(sum.iter()) {
                            *v = s / parallel_count;
                        }
                    }
                    Routing::MidSide | Routing::Multiband => {
                        let k = if routing == Routing::MidSide {
                            li
                        } else {
                            li / 2
                        };
                        if runs[k].on {
                            lane.stage_buf(k, &runs[k], b);
                        }
                    }
                    Routing::Serial => {
                        debug_assert!(serial);
                        for (k, r) in runs.iter().enumerate() {
                            if r.on {
                                lane.stage_buf(k, r, b);
                            }
                        }
                    }
                };
                if factor > 1 {
                    self.os[li].run(factor, &mut lane_buf[..m], run);
                } else {
                    run(&mut lane_buf[..m]);
                }
            }
            // Back to left and right.
            for i in 0..m {
                let (mut l, mut r) = match s.routing {
                    Routing::MidSide => (lanes[0][i] + lanes[1][i], lanes[0][i] - lanes[1][i]),
                    Routing::Multiband => (
                        lanes[0][i] + lanes[2][i] + lanes[4][i],
                        lanes[1][i] + lanes[3][i] + lanes[5][i],
                    ),
                    _ => (lanes[0][i], lanes[1][i]),
                };
                if s.comp > 0.0 {
                    let peak = l.abs().max(r.abs());
                    let a = if peak > self.comp_env { comp_a } else { comp_r };
                    self.comp_env += a * (peak - self.comp_env);
                    let red = gain_reduction(
                        fast_db(self.comp_env.max(1e-6)),
                        comp_threshold,
                        comp_ratio,
                        6.0,
                    );
                    let g = fast_gain(red * (1.0 - 0.5 * s.comp));
                    l *= g;
                    r *= g;
                }
                if let (Some(mem), true) = (&mut self.mem, fb_amount > 0.0) {
                    let w = (self.write + i) & line_mask;
                    for (c, v) in [l, r].into_iter().enumerate() {
                        let band = self.fb_svf[c].tick(&fb_coefs, FilterKind::BandPass, v);
                        mem.line[c][w] = crate::effects::soft_clip(band * fb_amount * 1.2);
                    }
                }
                let t = (i0 + i + 1) as f32 / n as f32;
                let wet = from[1] + (to[1] - from[1]) * t;
                let dg = from[2] + (to[2] - from[2]) * t;
                left[i0 + i] = l * wet + dry[0][i] * dg;
                right[i0 + i] = r * wet + dry[1][i] * dg;
            }
            self.write = (self.write + m) & line_mask;
            i0 += m;
        }
        self.gains = to;
        for lane in &mut self.lanes {
            lane.flush();
        }
        for f in &mut self.fb_svf {
            f.flush();
        }
        flush(&mut self.comp_env);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: RoarSettings, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut d = Roar::default();
        d.give(Box::default());
        d.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(100).zip(r.chunks_mut(100)) {
            d.process(a, b, &Clock::STOPPED);
        }
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        (l, r)
    }

    fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect()
    }

    fn energy(x: &[f32], f: f32) -> f32 {
        let w = std::f32::consts::TAU * f / FS;
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for v in x {
            let s0 = v + 2.0 * w.cos() * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2) / x.len() as f32
    }

    #[test]
    fn a_stage_run_over_a_buffer_matches_it_run_frame_by_frame() {
        let x: Vec<f32> = (0..256)
            .map(|i| 1.3 * (i as f32 * 0.37).sin() + 0.2 * (i as f32 * 2.1).cos())
            .collect();
        for shape in Shape::ALL {
            for filter in 0..5 {
                for factor in [1, 4] {
                    let st = Stage {
                        shape,
                        filter,
                        bias: 0.3,
                        drive_db: 9.0,
                        freq: 3000.0,
                        res: 0.7,
                        level_db: -2.0,
                        ..Stage::default()
                    };
                    let r = StageRun::new(&st, factor, FS);
                    let (mut a, mut b) = (Lane::default(), Lane::default());
                    let mut buf = x.clone();
                    // Twice, so the states carry over between buffers too.
                    for _ in 0..2 {
                        let want: Vec<f32> = x.iter().map(|v| a.stage(1, &r, *v)).collect();
                        buf.copy_from_slice(&x);
                        b.stage_buf(1, &r, &mut buf);
                        for (i, (g, w)) in buf.iter().zip(&want).enumerate() {
                            assert!(
                                g.to_bits() == w.to_bits(),
                                "{shape:?} {filter} at {i}: {g} vs {w}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_shape_is_bounded_and_near_unity_slope_at_zero() {
        for shape in Shape::ALL {
            for i in -2000..=2000 {
                let x = i as f32 * 0.05;
                assert!(shape.at(x).abs() <= 1.21, "{shape:?} at {x}");
            }
            if shape != Shape::Crush {
                let slope = (shape.at(0.01) - shape.at(-0.01)) / 0.02;
                assert!(slope > 0.25 && slope < 1.7, "{shape:?} slope {slope}");
            }
        }
    }

    #[test]
    fn stages_add_harmonics_in_every_routing() {
        let x = sine(441.0, 0.5, 24_000);
        for routing in 0..5 {
            let s = RoarSettings {
                on: true,
                routing: Routing::from_index(routing),
                ..Default::default()
            };
            let (l, _) = run(s, &x);
            let tail = &l[4000..];
            let third = energy(tail, 1323.0);
            assert!(third > 1e-5, "routing {routing}: third harmonic {third}");
        }
    }

    #[test]
    fn oversampling_cuts_aliasing() {
        // A hard clip of 9 kHz: its 3rd harmonic (27 kHz) folds to 21 kHz and 5th (45 kHz) to
        // 3 kHz at 48 kHz; oversampled, far less comes back at 3 kHz.
        let x = sine(9000.0, 0.8, 24_000);
        let stage = Stage {
            shape: Shape::Hard,
            drive_db: 18.0,
            ..Stage::default()
        };
        let mk = |oversample| RoarSettings {
            on: true,
            oversample,
            stages: [stage; 3],
            ..Default::default()
        };
        let (plain, _) = run(mk(1), &x);
        let (four, _) = run(mk(4), &x);
        let alias = |y: &[f32]| energy(&y[4000..], 3000.0);
        assert!(
            alias(&four) < 0.05 * alias(&plain),
            "{} {}",
            alias(&four),
            alias(&plain)
        );
    }

    #[test]
    fn feedback_rings_on_and_settings_read() {
        let mut x = vec![0.0f32; 48_000];
        x[0] = 0.9;
        let (dry_tail, _) = run(
            RoarSettings {
                on: true,
                ..Default::default()
            },
            &x,
        );
        let (fb_tail, _) = run(
            RoarSettings {
                on: true,
                fb_amount: 0.9,
                fb_ms: 20.0,
                ..Default::default()
            },
            &x,
        );
        let late = |y: &[f32]| y[2000..6000].iter().map(|v| v * v).sum::<f32>();
        assert!(late(&fb_tail) > 100.0 * late(&dry_tail).max(1e-12));
        let mut v = [0.0f32; ROAR_FLOATS];
        v[0] = 1.0;
        v[1] = 3.0;
        v[3] = 4.0;
        v[13] = 4.0; // stage 2's shape
        let s = RoarSettings::from_floats(&v).unwrap();
        assert_eq!(s.routing, Routing::MidSide);
        assert_eq!(s.oversample, 4);
        assert_eq!(s.stages[1].shape, Shape::Fold);
        let mut r = Roar::default();
        r.set(&s);
        assert_eq!(r.latency(), Oversampler::latency(4));
    }

    #[test]
    fn the_numbers_come_back_as_its_settings() {
        let mut r = RoarSettings {
            on: true,
            routing: Routing::Multiband,
            oversample: 4,
            ..Default::default()
        };
        r.stages[2].filter = 3;
        assert_eq!(RoarSettings::from_floats(&roar_floats(&r)), Some(r));
    }
}
