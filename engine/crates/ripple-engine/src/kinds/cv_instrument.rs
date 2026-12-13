//! CV Instrument (instrument code 19, parameters' holder 127): plays a modular voice from the
//! track's notes. One note at a time (the last one held), as a pitch CV, a gate and a
//! modulation CV (velocity, mod wheel, pressure, an envelope or the pitch bend), each to an
//! interface output; with glide, pitch bend, transpose and fine tuning.
//!
//! **Pitch.** By hand, a note is `(note − zero note) / 12 × volts per octave` volts. Calibrated,
//! it is what the oscillator needs to sound the note in tune: [`Calibrator`] steps the pitch
//! output through whole volts (−2 to +8 V), listens to the oscillator on an interface input and
//! measures its frequency at each (rising zero crossings, timed to the fraction of a frame),
//! fits `log2 f = a·V + b` by least squares and keeps each point's residual in cents. Playing,
//! [`Calibration::volts_for`] inverts that curve (the residuals interpolated between the
//! points), so an oscillator that tracks 0.97 V an octave, bends at the top or isn't tuned to C
//! still plays in tune, as Max for Live's CV Instrument's calibration does (behaviour studied
//! through Ableton's public pages only). The residuals are read on a parabola through the nearest three points. The page reads the result from the board and keeps it
//! in the song.
//!
//! Nothing allocates while it plays: the held notes are a fixed array.

use ripple_device_sdk::{Field, Manifest, Saved, Value};
use super::cv_io::{self, board_slot, board_write, in_channel, out_channel, slew_step_at};
use crate::chain::KindInfo;
use crate::instrument::{Instrument, InstrumentInfo};
use crate::EventKind;

/// Its code (the page's `rl_instrument_kind` and `rl_synth3` kind; songs keep its name).
pub const CODE: u8 = 19;
/// Its parameters' holder's code ([`KindInfo::instrument_params`]).
pub const PARAMS: u16 = 127;
/// The calibration's points: whole volts from [`CAL_FIRST`].
pub const CAL_POINTS: usize = 11;
pub const CAL_FIRST: f32 = -2.0;
pub const FLOATS: usize = 23 + CAL_POINTS;
#[cfg(test)]
const FS: f32 = crate::SAMPLE_RATE as f32;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cvInstrument.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 127,
    key: "cvInstrument",
    name: "CV Instrument",
    role: crate::chain::Role::Params,
    about: "Plays a modular voice from the track’s notes: a pitch CV, a gate and a modulation CV, each to an interface output. It plays one note at a time, with glide, bend range and tuning. Calibrate measures your oscillator and corrects its tuning. Desktop app only.",
    tags: &["instrument", "cv", "modular", "eurorack", "control", "voltage", "pitch", "gate", "calibrate", "tools"],
    fields: &[
        Field::int("pitchOut", "Pitch Out", 0.0, 32.0, 0.0),
        Field::int("gateOut", "Gate Out", 0.0, 32.0, 0.0),
        Field::int("modOut", "Mod Out", 0.0, 32.0, 0.0),
        Field::choice("modSource", "Mod Source", &["velocity", "modWheel", "pressure", "envelope", "bend"], 0),
        Field::linear("transpose", "Transpose", -48.0, 48.0, 0.0, "st")
            .param("CV Instrument transpose"),
        Field::linear("fine", "Fine", -100.0, 100.0, 0.0, "ct")
            .param("CV Instrument fine"),
        Field::linear("glide", "Glide", 0.0, 2000.0, 0.0, "ms")
            .param("CV Instrument glide"),
        Field::linear("bendRange", "Bend range", 0.0, 24.0, 2.0, "st")
            .param("CV Instrument bend range"),
        Field::linear("gateLevel", "Gate level", 0.0, 10.0, 5.0, "V")
            .param("CV Instrument gate level"),
        Field::linear("modLevel", "Mod level", 0.0, 10.0, 5.0, "V")
            .param("CV Instrument mod level"),
        Field::linear("voltsPerOctave", "Volts Per Octave", 0.5, 1.5, 1.0, ""),
        Field::linear("zeroNote", "Zero Note", 0.0, 127.0, 36.0, ""),
        Field::flag("legato", "Legato", false),
        Field::linear("attack", "Attack", 0.0, 5000.0, 5.0, "ms")
            .param("CV Instrument attack"),
        Field::linear("decay", "Decay", 1.0, 5000.0, 200.0, "ms")
            .param("CV Instrument decay"),
        Field::linear("sustain", "Sustain", 0.0, 1.0, 0.7, "%")
            .param("CV Instrument sustain"),
        Field::linear("release", "Release", 1.0, 10000.0, 300.0, "ms")
            .param("CV Instrument release"),
        Field::int("calIn", "Cal In", 0.0, 32.0, 0.0),
        Field::int("calRun", "Cal Run", 0.0, 16777216.0, 0.0).saved(Saved::Counter),
        Field::int("slot", "Slot", 0.0, 32.0, 0.0),
        Field::flag("calibrated", "Calibrated", false),
        Field::linear("calA", "Cal A", -4.0, 4.0, 0.0, ""),
        Field::linear("calB", "Cal B", -10.0, 20.0, 0.0, ""),
        Field::linear("cal0", "Cal 0", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal1", "Cal 1", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal2", "Cal 2", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal3", "Cal 3", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal4", "Cal 4", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal5", "Cal 5", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal6", "Cal 6", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal7", "Cal 7", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal8", "Cal 8", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal9", "Cal 9", -1200.0, 1200.0, 0.0, ""),
        Field::linear("cal10", "Cal 10", -1200.0, 1200.0, 0.0, ""),
    ],
    presets: &[
        ("Mono Voice", &[("pitchOut", Value::Num(3.0)), ("gateOut", Value::Num(4.0))]),
        ("Voice with Envelope", &[("pitchOut", Value::Num(3.0)), ("gateOut", Value::Num(4.0)), ("modOut", Value::Num(5.0)), ("modSource", Value::Name("envelope"))]),
        ("Gliding Lead", &[("pitchOut", Value::Num(3.0)), ("gateOut", Value::Num(4.0)), ("glide", Value::Num(80.0)), ("legato", Value::Flag(true))]),
        ("Velocity to Mod", &[("pitchOut", Value::Num(3.0)), ("gateOut", Value::Num(4.0)), ("modOut", Value::Num(5.0)), ("modSource", Value::Name("velocity"))]),
    ],
    // The order the page writes its settings in.
    saved_order: &["pitchOut", "gateOut", "modOut", "modSource", "legato", "calIn", "calRun", "slot", "calibrated", "calA", "calB", "transpose", "fine", "glide", "bendRange", "gateLevel", "modLevel", "voltsPerOctave", "zeroNote", "attack", "decay", "sustain", "release", "cal0", "cal1", "cal2", "cal3", "cal4", "cal5", "cal6", "cal7", "cal8", "cal9", "cal10"],
    // The calibration's numbers are read only while it is calibrated (calibrated on, a slope):
    // the check reads them as if it were, and gives those two back as they went.
    round_trip: Some(|v| {
        let mut c = v.to_vec();
        let (on, a) = (c[20], c[21]);
        c[20] = 1.0;
        if a.abs() <= 1e-3 {
            c[21] = 1.0;
        }
        let mut out = CvInstrumentSettings::from_floats(&c).to_floats().to_vec();
        if on == 0.0 {
            out[20] = 0.0;
        }
        if a.abs() <= 1e-3 {
            out[21] = a;
        }
        out
    }),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] =
    &[
        KindInfo::instrument_params(PARAMS, "cvInstrumentParams", CODE, FLOATS)
.manifest(&MANIFEST).bench(
            "CV Instrument (pitch, gate, envelope, glide)",
            || {
                CvInstrumentSettings {
                    pitch_out: 3,
                    gate_out: 4,
                    mod_out: 5,
                    mod_source: ModSource::Envelope,
                    glide_ms: 30.0,
                    ..Default::default()
                }
                .to_floats()
                .to_vec()
            },
        ),
    ];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "cvInstrument",
    floats: FLOATS,
    make: |m| Box::new(CvInstrument::at_rate(m.sample_rate)),
}];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModSource {
    #[default]
    Velocity,
    ModWheel,
    Pressure,
    Envelope,
    Bend,
}

impl ModSource {
    fn from_index(i: f32) -> Self {
        match i as i32 {
            1 => Self::ModWheel,
            2 => Self::Pressure,
            3 => Self::Envelope,
            4 => Self::Bend,
            _ => Self::Velocity,
        }
    }
}

/// A measured curve of the oscillator: `log2 f = a·V + b`, plus each point's residual.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calibration {
    /// Octaves a volt.
    pub a: f32,
    /// log2 of the frequency at 0 V.
    pub b: f32,
    /// Cents off the line at each point (`CAL_FIRST + k` volts).
    pub cents: [f32; CAL_POINTS],
}

impl Calibration {
    /// The line's own cents at `volts`: a parabola through the three points nearest (exact for
    /// an oscillator whose tracking bends evenly), the end points' held beyond.
    pub fn residual(&self, volts: f32) -> f32 {
        let x = (volts - CAL_FIRST).clamp(0.0, (CAL_POINTS - 1) as f32);
        let k = (x.round() as usize).clamp(1, CAL_POINTS - 2);
        let t = x - k as f32;
        let (a, b, c) = (self.cents[k - 1], self.cents[k], self.cents[k + 1]);
        b + 0.5 * t * (c - a) + 0.5 * t * t * (a - 2.0 * b + c)
    }

    /// The volts that sound `hz`.
    pub fn volts_for(&self, hz: f32) -> f32 {
        if self.a.abs() < 1e-3 || hz <= 0.0 {
            return 0.0;
        }
        let want = hz.log2();
        // The line first, then twice more with its residual where it lands.
        let mut v = (want - self.b) / self.a;
        for _ in 0..2 {
            v = (want - self.b - self.residual(v) / 1200.0) / self.a;
        }
        v
    }

    /// The frequency `volts` sound at.
    pub fn hz_at(&self, volts: f32) -> f32 {
        (self.a * volts + self.b + self.residual(volts) / 1200.0).exp2()
    }

    /// Fits the curve to `(volts, Hz)` points (those with no pitch left out); `None` with
    /// fewer than two.
    pub fn fit(points: &[(f32, f32)]) -> Option<Calibration> {
        let ok = || points.iter().filter(|p| p.1 > 0.0);
        let n = ok().count() as f64;
        if n < 2.0 {
            return None;
        }
        let (sx, sy) = ok().fold((0.0, 0.0), |(x, y), p| (x + p.0 as f64, y + (p.1 as f64).log2()));
        let (mx, my) = (sx / n, sy / n);
        let (mut sxy, mut sxx) = (0.0, 0.0);
        for p in ok() {
            let (dx, dy) = (p.0 as f64 - mx, (p.1 as f64).log2() - my);
            sxy += dx * dy;
            sxx += dx * dx;
        }
        if sxx <= 0.0 {
            return None;
        }
        let a = sxy / sxx;
        let b = my - a * mx;
        let mut cents = [f32::NAN; CAL_POINTS];
        for p in ok() {
            let k = (p.0 - CAL_FIRST).round();
            if (0.0..CAL_POINTS as f32).contains(&k) {
                cents[k as usize] = (1200.0 * ((p.1 as f64).log2() - (a * p.0 as f64 + b))) as f32;
            }
        }
        // Points that heard nothing take their nearest measured neighbour's residual.
        for k in 0..CAL_POINTS {
            if cents[k].is_nan() {
                let near = (1..CAL_POINTS).find_map(|d| {
                    [k.checked_sub(d), Some(k + d)]
                        .into_iter()
                        .flatten()
                        .filter(|&j| j < CAL_POINTS)
                        .find_map(|j| cents[j].is_finite().then_some(cents[j]))
                });
                cents[k] = near.unwrap_or(0.0);
            }
        }
        Some(Calibration {
            a: a as f32,
            b: b as f32,
            cents,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CvInstrumentSettings {
    pub pitch_out: u8,
    pub gate_out: u8,
    pub mod_out: u8,
    pub mod_source: ModSource,
    /// Semitones, -48..48.
    pub transpose: f32,
    /// Cents, -100..100.
    pub fine: f32,
    pub glide_ms: f32,
    /// Semitones at full bend, 0..24.
    pub bend_range: f32,
    /// Volts while the gate is open, 0..10.
    pub gate_level: f32,
    /// Volts at full modulation, 0..10.
    pub mod_level: f32,
    /// By hand: volts an octave (0.5..1.5) and the note at 0 V.
    pub volts_per_octave: f32,
    pub zero_note: f32,
    /// A note played over a held one keeps the gate open (else it closes for 1 ms first).
    pub legato: bool,
    pub attack_ms: f32,
    pub decay_ms: f32,
    pub sustain: f32,
    pub release_ms: f32,
    /// The input the calibration listens on.
    pub cal_in: u8,
    /// Calibration starts when this number changes.
    pub cal_run: f32,
    pub slot: f32,
    pub calibration: Option<Calibration>,
}

impl Default for CvInstrumentSettings {
    fn default() -> Self {
        Self {
            pitch_out: 0,
            gate_out: 0,
            mod_out: 0,
            mod_source: ModSource::Velocity,
            transpose: 0.0,
            fine: 0.0,
            glide_ms: 0.0,
            bend_range: 2.0,
            gate_level: 5.0,
            mod_level: 5.0,
            volts_per_octave: 1.0,
            zero_note: 36.0,
            legato: false,
            attack_ms: 5.0,
            decay_ms: 200.0,
            sustain: 0.7,
            release_ms: 300.0,
            cal_in: 0,
            cal_run: 0.0,
            slot: 0.0,
            calibration: None,
        }
    }
}

impl CvInstrumentSettings {
    /// pitch out, gate out, mod out, mod source, transpose, fine, glide, bend range, gate
    /// level, mod level, volts per octave, zero note, legato, attack, decay, sustain, release,
    /// calibration input, calibration run, board slot, calibrated, a, b, then the residuals.
    pub fn from_floats(v: &[f32]) -> Self {
        let mut f = [0.0f32; FLOATS];
        for (o, x) in f.iter_mut().zip(v) {
            *o = if x.is_finite() { *x } else { 0.0 };
        }
        let mut cents = [0.0; CAL_POINTS];
        for (c, x) in cents.iter_mut().zip(&f[23..]) {
            *c = x.clamp(-1200.0, 1200.0);
        }
        Self {
            pitch_out: out_channel(f[0]),
            gate_out: out_channel(f[1]),
            mod_out: out_channel(f[2]),
            mod_source: ModSource::from_index(f[3]),
            transpose: f[4].clamp(-48.0, 48.0),
            fine: f[5].clamp(-100.0, 100.0),
            glide_ms: f[6].clamp(0.0, 2000.0),
            bend_range: f[7].clamp(0.0, 24.0),
            gate_level: f[8].clamp(0.0, 10.0),
            mod_level: f[9].clamp(0.0, 10.0),
            volts_per_octave: f[10].clamp(0.5, 1.5),
            zero_note: f[11].clamp(0.0, 127.0),
            legato: f[12] != 0.0,
            attack_ms: f[13].clamp(0.0, 5000.0),
            decay_ms: f[14].clamp(1.0, 5000.0),
            sustain: f[15].clamp(0.0, 1.0),
            release_ms: f[16].clamp(1.0, 10_000.0),
            cal_in: in_channel(f[17]),
            cal_run: f[18],
            slot: f[19].clamp(0.0, 32.0),
            calibration: (f[20] != 0.0 && f[21].abs() > 1e-3).then_some(Calibration {
                a: f[21].clamp(-4.0, 4.0),
                b: f[22].clamp(-10.0, 20.0),
                cents,
            }),
        }
    }

    pub fn to_floats(&self) -> [f32; FLOATS] {
        let c = self.calibration;
        let mut v = [0.0; FLOATS];
        v[..23].copy_from_slice(&[
            self.pitch_out as f32,
            self.gate_out as f32,
            self.mod_out as f32,
            self.mod_source as u32 as f32,
            self.transpose,
            self.fine,
            self.glide_ms,
            self.bend_range,
            self.gate_level,
            self.mod_level,
            self.volts_per_octave,
            self.zero_note,
            self.legato as u32 as f32,
            self.attack_ms,
            self.decay_ms,
            self.sustain,
            self.release_ms,
            self.cal_in as f32,
            self.cal_run,
            self.slot,
            c.is_some() as u32 as f32,
            c.map_or(0.0, |c| c.a),
            c.map_or(0.0, |c| c.b),
        ]);
        if let Some(c) = c {
            v[23..].copy_from_slice(&c.cents);
        }
        v
    }

    /// The volts for a pitch in (fractional) MIDI notes, tuning and transpose included.
    pub fn volts_for_note(&self, note: f32) -> f32 {
        let note = note + self.transpose + self.fine / 100.0;
        match &self.calibration {
            Some(c) => c.volts_for(440.0 * ((note - 69.0) / 12.0).exp2()),
            None => (note - self.zero_note) / 12.0 * self.volts_per_octave,
        }
    }
}

// ---- Calibration, on the audio thread ----

/// What the calibration is doing (the board's word 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalState {
    Idle = 0,
    Running = 1,
    Done = 2,
    /// No pitch heard at two or more points.
    Failed = 3,
}

/// Frames to wait at each point before listening, and to listen for, at the standard rate
/// (150 ms and 300 ms; [`Calibrator::settle`] and [`Calibrator::listen`] at its rate).
pub const CAL_SETTLE: u32 = 7_200;
pub const CAL_LISTEN: u32 = 14_400;

/// Steps the pitch output through the points and measures the oscillator at each.
#[derive(Debug, Clone)]
pub struct Calibrator {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    pub state: CalState,
    point: usize,
    left: u32,
    listening: bool,
    /// The measurement: the signal's mean, whether a crossing is armed, the frames heard,
    /// the first and last crossing (fractional frames) and how many.
    dc: f32,
    sum: f64,
    count: u32,
    prev: f32,
    armed: bool,
    t: f64,
    first: f64,
    last: f64,
    crossings: u32,
    pub heard: [(f32, f32); CAL_POINTS],
    pub result: Option<Calibration>,
}

impl Default for Calibrator {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            state: CalState::Idle,
            point: 0,
            left: 0,
            listening: false,
            dc: 0.0,
            sum: 0.0,
            count: 0,
            prev: 0.0,
            armed: false,
            t: 0.0,
            first: 0.0,
            last: 0.0,
            crossings: 0,
            heard: [(0.0, 0.0); CAL_POINTS],
            result: None,
        }
    }
}

impl Calibrator {
    /// One measuring at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    /// Frames it waits at each point before listening.
    pub fn settle(&self) -> u32 {
        ripple_dsp::interp::scale_frames(CAL_SETTLE as f64, self.fs) as u32
    }

    /// Frames it listens for at each point.
    pub fn listen(&self) -> u32 {
        ripple_dsp::interp::scale_frames(CAL_LISTEN as f64, self.fs) as u32
    }

    pub fn start(&mut self) {
        *self = Self {
            fs: self.fs,
            state: CalState::Running,
            left: self.settle(),
            ..Self::default()
        };
    }

    /// The volts the pitch output holds now.
    pub fn volts(&self) -> f32 {
        CAL_FIRST + self.point.min(CAL_POINTS - 1) as f32
    }

    /// How far it is, 0..1.
    pub fn progress(&self) -> f32 {
        match self.state {
            CalState::Running => self.point as f32 / CAL_POINTS as f32,
            CalState::Done => 1.0,
            _ => 0.0,
        }
    }

    /// Hears one frame of the oscillator.
    #[inline]
    pub fn hear(&mut self, x: f32) {
        if self.state != CalState::Running {
            return;
        }
        if self.listening {
            // Rising crossings of the settled signal's mean, with 1% hysteresis.
            let y = x - self.dc;
            if y < -0.01 {
                self.armed = true;
            } else if self.armed && y >= 0.0 && self.prev < 0.0 {
                let at = self.t - 1.0 + (-self.prev / (y - self.prev)) as f64;
                if self.crossings == 0 {
                    self.first = at;
                }
                self.last = at;
                self.crossings += 1;
                self.armed = false;
            }
            self.prev = y;
            self.t += 1.0;
        } else if self.left <= self.settle() / 2 {
            // The mean over the settle's second half: where the crossings are counted.
            self.sum += x as f64;
            self.count += 1;
        }
        self.left = self.left.saturating_sub(1);
        if self.left > 0 {
            return;
        }
        if !self.listening {
            self.dc = (self.sum / self.count.max(1) as f64) as f32;
            self.sum = 0.0;
            self.count = 0;
            self.listening = true;
            self.left = self.listen();
            return;
        }
        // A point measured: its frequency (none below 3 cycles or 15 Hz).
        let hz = if self.crossings >= 4 && self.last > self.first {
            (self.crossings - 1) as f64 * self.fs as f64 / (self.last - self.first)
        } else {
            0.0
        };
        self.heard[self.point] = (self.volts(), if hz >= 15.0 { hz as f32 } else { 0.0 });
        self.point += 1;
        self.listening = false;
        self.left = self.settle();
        self.crossings = 0;
        self.armed = false;
        self.t = 0.0;
        if self.point == CAL_POINTS {
            self.result = Calibration::fit(&self.heard);
            let heard = self.heard.iter().filter(|p| p.1 > 0.0).count();
            self.state = if self.result.is_some() && heard + 2 >= CAL_POINTS {
                CalState::Done
            } else {
                CalState::Failed
            };
        }
    }
}

// ---- The instrument ----

/// Frames the gate closes for between two notes that aren't legato: 1 ms.
const GATE_GAP: u32 = 48;

pub struct CvInstrument {
    /// The sample rate, Hz (from the instrument's context).
    fs: f32,
    s: CvInstrumentSettings,
    /// The notes held, oldest first, and how many.
    held: [(u8, f32); 16],
    nheld: usize,
    /// The pitch now (notes, glided) and where it is going.
    pitch: f32,
    target: f32,
    gap: u32,
    velocity: f32,
    bend: f32,
    wheel: f32,
    pressure: f32,
    env: f32,
    env_stage: u8,
    glide: f32,
    rates: [f32; 3],
    started: bool,
    run: f32,
    cal: Calibrator,
    out: [[f32; 256]; 3],
    input: [f32; 256],
    /// The block's place on the interface's clock, and how far into it this stretch starts.
    io: crate::external::Io,
    at: usize,
}

impl CvInstrument {
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// One playing at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut i = Self {
            fs,
            s: CvInstrumentSettings::default(),
            held: [(0, 0.0); 16],
            nheld: 0,
            pitch: 60.0,
            target: 60.0,
            gap: 0,
            velocity: 0.0,
            bend: 0.0,
            wheel: 0.0,
            pressure: 0.0,
            env: 0.0,
            env_stage: 0,
            glide: 1.0,
            rates: [1.0; 3],
            started: false,
            run: 0.0,
            cal: Calibrator::at_rate(fs),
            out: [[0.0; 256]; 3],
            input: [0.0; 256],
            io: crate::external::Io::NONE,
            at: 0,
        };
        i.apply(CvInstrumentSettings::default());
        i
    }

    fn apply(&mut self, s: CvInstrumentSettings) {
        if self.started && s.cal_run != self.run && s.cal_in != 0 {
            self.cal.start();
        }
        self.run = s.cal_run;
        self.started = true;
        let fs = self.fs;
        self.glide = slew_step_at(s.glide_ms, fs);
        self.rates = [
            slew_step_at(s.attack_ms, fs),
            slew_step_at(s.decay_ms, fs),
            slew_step_at(s.release_ms, fs),
        ];
        self.s = s;
    }

    pub fn settings(&self) -> &CvInstrumentSettings {
        &self.s
    }

    pub fn calibrator(&self) -> &Calibrator {
        &self.cal
    }

    fn gate_open(&self) -> bool {
        self.nheld > 0 && self.gap == 0
    }

    /// The pitch, gate and modulation outputs (volts) for `n` frames (at most 256) into its
    /// buffers, the calibration hearing `input` (samples) as it goes.
    pub fn render(&mut self, n: usize, input: Option<&[f32]>) {
        let s = self.s;
        let n = n.min(256);
        let bend = self.bend * s.bend_range;
        let calibrating = self.cal.state == CalState::Running;
        for i in 0..n {
            self.pitch += (self.target - self.pitch) * self.glide;
            if self.gap > 0 {
                self.gap -= 1;
            }
            let open = self.gate_open();
            // The envelope: attack to 1, decay to the sustain while open; release when shut.
            if open {
                if self.env_stage == 0 {
                    self.env += (1.0 - self.env) * self.rates[0];
                    if self.env > 0.999 {
                        self.env_stage = 1;
                    }
                } else {
                    self.env += (s.sustain - self.env) * self.rates[1];
                }
            } else {
                self.env += (0.0 - self.env) * self.rates[2];
                self.env_stage = 0;
            }
            if calibrating {
                if let Some(x) = input.and_then(|x| x.get(i)) {
                    self.cal.hear(*x);
                }
                self.out[0][i] = self.cal.volts();
                self.out[1][i] = s.gate_level;
            } else {
                self.out[0][i] = s.volts_for_note(self.pitch + bend);
                self.out[1][i] = if open { s.gate_level } else { 0.0 };
            }
            let m = match s.mod_source {
                ModSource::Velocity => self.velocity,
                ModSource::ModWheel => self.wheel,
                ModSource::Pressure => self.pressure,
                ModSource::Envelope => self.env,
                ModSource::Bend => self.bend,
            };
            self.out[2][i] = s.mod_level * m;
        }
    }

    /// The outputs' last [`render`](Self::render) (pitch, gate, modulation; volts).
    pub fn outputs(&self, n: usize) -> [&[f32]; 3] {
        let n = n.min(256);
        [&self.out[0][..n], &self.out[1][..n], &self.out[2][..n]]
    }

    fn report(&self) {
        let Some(slot) = board_slot(self.s.slot) else {
            return;
        };
        let c = &self.cal;
        board_write(slot, 0, self.out[0][0]);
        board_write(slot, 1, c.state as u32 as f32);
        board_write(slot, 2, c.progress());
        if let Some(r) = c.result {
            board_write(slot, 3, r.a);
            board_write(slot, 4, r.b);
            for (k, x) in r.cents.iter().enumerate() {
                board_write(slot, 5 + k, *x);
            }
        }
        for (k, p) in c.heard.iter().enumerate() {
            board_write(slot, 5 + CAL_POINTS + k, p.1);
        }
        // Written last: the board's number for "these are whole".
        board_write(slot, 4 + 2 * CAL_POINTS + 1, self.s.cal_run);
    }
}

impl Default for CvInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl Instrument for CvInstrument {
    fn set(&mut self, v: &[f32]) {
        self.apply(CvInstrumentSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let legato = self.nheld > 0;
        // Already held: moved to the top.
        if let Some(k) = self.held[..self.nheld].iter().position(|h| h.0 == pitch) {
            self.held.copy_within(k + 1..self.nheld, k);
            self.nheld -= 1;
        }
        if self.nheld == self.held.len() {
            self.held.copy_within(1.., 0);
            self.nheld -= 1;
        }
        self.held[self.nheld] = (pitch, velocity);
        self.nheld += 1;
        self.target = pitch as f32;
        self.velocity = velocity;
        if !legato {
            // A first note starts where it is, gliding only between held notes.
            self.pitch = self.target;
            self.env_stage = 0;
        } else if !self.s.legato {
            self.gap = GATE_GAP;
            self.env_stage = 0;
        }
    }
    fn note_off(&mut self, pitch: u8) {
        if let Some(k) = self.held[..self.nheld].iter().position(|h| h.0 == pitch) {
            self.held.copy_within(k + 1..self.nheld, k);
            self.nheld -= 1;
            if let Some(&(p, v)) = self.held[..self.nheld].last() {
                self.target = p as f32;
                self.velocity = v;
            }
        }
    }
    fn control(&mut self, kind: EventKind, number: u8, value: f32) {
        match kind {
            EventKind::Bend => self.bend = value.clamp(-1.0, 1.0),
            EventKind::Pressure => self.pressure = value.clamp(0.0, 1.0),
            EventKind::Cc if number == 1 => self.wheel = value.clamp(0.0, 1.0),
            _ => {}
        }
    }
    fn reset_controls(&mut self) {
        self.bend = 0.0;
        self.wheel = 0.0;
        self.pressure = 0.0;
    }
    fn release_all(&mut self) {
        self.nheld = 0;
    }
    fn block(&mut self, io: crate::external::Io) {
        self.io = io;
        self.at = 0;
    }
    fn sends_io(&self) -> bool {
        self.s.pitch_out != 0 || self.s.gate_out != 0 || self.s.mod_out != 0
    }
    fn live_only(&self) -> bool {
        // Calibrating, it hears the oscillator: inside the callback.
        self.cal.state == CalState::Running
    }
    fn active(&self) -> bool {
        // Its outputs hold their levels, so it runs whenever it has one.
        self.s.pitch_out != 0 || self.s.gate_out != 0 || self.s.mod_out != 0 || self.s.slot != 0.0
    }
    fn process(&mut self, left: &mut [f32], _right: &mut [f32]) -> bool {
        let s = self.s;
        for start in (0..left.len()).step_by(256) {
            let n = (left.len() - start).min(256);
            let listen = self.cal.state == CalState::Running;
            if listen {
                let mut input = self.input;
                cv_io::receive(self.io.later(self.at + start), s.cal_in, &mut input[..n]);
                self.render(n, Some(&input[..n]));
            } else {
                self.render(n, None);
            }
            for (k, ch) in [s.pitch_out, s.gate_out, s.mod_out].into_iter().enumerate() {
                if ch != 0 {
                    let buf = &mut self.input[..n];
                    for (o, v) in buf.iter_mut().zip(&self.out[k][..n]) {
                        *o = cv_io::volts_to_sample(*v);
                    }
                    cv_io::send(self.io.later(self.at + start), ch, buf);
                }
            }
        }
        self.report();
        self.at += left.len();
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let mut cents = [0.0; CAL_POINTS];
        cents[3] = 4.5;
        let s = CvInstrumentSettings {
            pitch_out: 3,
            gate_out: 4,
            mod_out: 5,
            mod_source: ModSource::Bend,
            transpose: -12.0,
            fine: 3.0,
            glide_ms: 50.0,
            legato: true,
            cal_in: 2,
            cal_run: 3.0,
            slot: 4.0,
            calibration: Some(Calibration {
                a: 0.98,
                b: 5.0,
                cents,
            }),
            ..Default::default()
        };
        assert_eq!(CvInstrumentSettings::from_floats(&s.to_floats()), s);
        let d = CvInstrumentSettings::default();
        assert_eq!(CvInstrumentSettings::from_floats(&d.to_floats()), d);
    }

    #[test]
    fn by_hand_a_note_is_a_volt_an_octave() {
        let s = CvInstrumentSettings::default();
        assert_eq!(s.volts_for_note(36.0), 0.0);
        assert!((s.volts_for_note(48.0) - 1.0).abs() < 1e-6);
        assert!((s.volts_for_note(30.0) + 0.5).abs() < 1e-6);
    }

    #[test]
    fn it_plays_the_last_note_held_with_a_gate() {
        let mut i = CvInstrument::new();
        i.set(
            &CvInstrumentSettings {
                pitch_out: 3,
                gate_out: 4,
                ..Default::default()
            }
            .to_floats(),
        );
        i.note_on(48, 1.0);
        i.render(64, None);
        let [p, g, _] = i.outputs(64);
        assert!((p[63] - 1.0).abs() < 1e-5 && g[63] == 5.0);
        i.note_on(60, 0.5);
        i.render(64, None);
        let [p, g, _] = i.outputs(64);
        assert_eq!(g[0], 0.0, "the gate closes between notes");
        assert_eq!(g[63], 5.0);
        assert!((p[63] - 2.0).abs() < 1e-5);
        i.note_off(60);
        i.render(8, None);
        assert!((i.outputs(8)[0][7] - 1.0).abs() < 1e-5, "back to the held note");
        i.note_off(48);
        i.render(8, None);
        assert_eq!(i.outputs(8)[1][7], 0.0);
    }

    /// An oscillator that tracks 0.97 V an octave, bends sharp at the top, and sounds 41 Hz at
    /// 0 V; calibrated through its output, every note from C1 to C7 plays within a cent.
    #[test]
    fn calibration_fits_a_known_curve() {
        let osc_hz = |v: f32| 41.0 * (0.97 * v + 0.004 * v * v).exp2();
        let mut i = CvInstrument::new();
        let mut s = CvInstrumentSettings {
            pitch_out: 3,
            gate_out: 4,
            cal_in: 1,
            ..Default::default()
        };
        i.set(&s.to_floats());
        s.cal_run = 1.0;
        i.set(&s.to_floats());
        assert_eq!(i.calibrator().state, CalState::Running);
        let mut phase = 0.0f64;
        let mut input = [0.0f32; 256];
        let mut frames = 0;
        while i.calibrator().state == CalState::Running {
            // The oscillator hears what the pitch output held last, as through an interface.
            let v = i.outputs(1)[0][0];
            for x in input.iter_mut() {
                phase = (phase + osc_hz(v) as f64 / FS as f64).fract();
                *x = 0.3 * (2.0 * phase as f32 - 1.0); // a saw
            }
            i.render(256, Some(&input));
            frames += 256;
            assert!(frames < 10 * 48_000, "it finishes");
        }
        assert_eq!(i.calibrator().state, CalState::Done);
        let c = i.calibrator().result.unwrap();
        s.calibration = Some(c);
        for note in 24..=96 {
            let want = 440.0 * ((note as f32 - 69.0) / 12.0).exp2();
            let got = osc_hz(s.volts_for_note(note as f32));
            let cents = 1200.0 * (got / want).log2();
            assert!(cents.abs() < 1.0, "note {note}: {cents} cents");
        }
    }

    #[test]
    fn the_fit_inverts() {
        let pts: Vec<(f32, f32)> = (0..CAL_POINTS)
            .map(|k| {
                let v = CAL_FIRST + k as f32;
                (v, 50.0 * (1.02 * v).exp2())
            })
            .collect();
        let c = Calibration::fit(&pts).unwrap();
        assert!((c.a - 1.02).abs() < 1e-4);
        for v in [-1.5, 0.0, 3.3, 7.9] {
            assert!((c.volts_for(c.hz_at(v)) - v).abs() < 1e-3);
        }
        assert!(Calibration::fit(&[(0.0, 100.0)]).is_none());
    }
}
