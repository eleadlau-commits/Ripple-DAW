//! Poli: a polyphonic analogue-style synth of the early-eighties kind, after Live 12 Suite's Poli
//! as Ableton describes it in public (one oscillator a voice with saw, pulse, sub and noise mixed,
//! pulse-width modulation, a high pass and a resonant low pass with one envelope, a delayed LFO,
//! and a stereo chorus). The arithmetic is Ripple's own:
//! * the saw and the pulse are band-limited with polyBLEP (V. Välimäki and A. Huovilainen,
//!   "Antialiasing oscillators in subtractive synthesis", IEEE SPM 24(2), 2007), the pulse the
//!   difference of two saws so its width can move;
//! * the low pass is two of Andrew Simper's zero-delay-feedback state-variable filters in series
//!   (24 dB an octave, [`crate::effects`]), the first resonant;
//! * the chorus is two taps of one delay line swept by a triangle in opposite phases (the
//!   bucket-brigade chorus's idea), modes I, II and I + II.
//!
//! Every voice is a fixed-size struct and the chorus's line is made with the instrument: nothing
//! allocates while it plays.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::KindInfo;
use crate::drift::{pick_voice, poly_blep};
use crate::effects::{svf_k, FilterKind, Svf, SvfCoefs};
use ripple_dsp::svf::svf_g_at;
use crate::fx2::Noise;
use crate::instrument::{Instrument, InstrumentInfo};
use crate::synth::{Adsr, Controls, Env, Rates, Stage};
use crate::{EventKind, SAMPLE_RATE};

/// Its code (the page's `rl_instrument_kind` and `rl_synth3` kind; songs keep its name).
pub const CODE: u8 = 16;
/// Its parameters' holder's code ([`KindInfo::instrument_params`]).
pub const PARAMS: u16 = 110;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/poli.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 110,
    key: "poli",
    name: "Poli",
    role: crate::chain::Role::Params,
    about: "A polyphonic analogue-style synth: one oscillator per voice mixing saw, pulse, sub and noise. The sound goes through a high pass and a resonant 24 dB low pass with one envelope. A delayed LFO and a stereo chorus finish it.",
    tags: &["instrument", "poli", "synth", "polyphonic", "analog", "juno", "pwm", "chorus", "pad", "strings", "brass"],
    fields: &[
        Field::linear("saw", "Saw", 0.0, 1.0, 0.8, "%")
            .param("Poli saw"),
        Field::linear("pulse", "Pulse", 0.0, 1.0, 0.0, "%")
            .param("Poli pulse"),
        Field::linear("width", "Pulse width", 0.0, 1.0, 0.3, "%")
            .param("Poli pulse width"),
        Field::linear("pwm", "PWM", 0.0, 1.0, 0.0, "%")
            .param("Poli PWM"),
        Field::linear("sub", "Sub", 0.0, 1.0, 0.3, "%")
            .param("Poli sub"),
        Field::linear("noise", "Noise", 0.0, 1.0, 0.0, "%")
            .param("Poli noise"),
        Field::int("octave", "Octave", -2.0, 2.0, 0.0),
        Field::linear("detune", "Detune", 0.0, 50.0, 0.0, "ct")
            .param("Poli detune"),
        Field::linear("hpf", "High pass", 0.0, 1.0, 0.0, "%")
            .param("Poli high pass"),
        Field::log("cutoff", "Cutoff", 20.0, 20000.0, 2200.0, "Hz")
            .param("Poli cutoff"),
        Field::linear("resonance", "Resonance", 0.0, 1.0, 0.25, "%")
            .param("Poli resonance"),
        Field::linear("env", "Filter envelope", -1.0, 1.0, 0.3, "")
            .param("Poli filter envelope"),
        Field::linear("lfoFilter", "LFO to filter", 0.0, 1.0, 0.0, "%")
            .param("Poli LFO to filter"),
        Field::linear("key", "Key tracking", 0.0, 1.0, 0.5, "%")
            .param("Poli key tracking"),
        Field::log("attack", "Attack", 0.5, 20000.0, 5.0, "ms")
            .param("Poli attack"),
        Field::log("decay", "Decay", 1.0, 20000.0, 600.0, "ms")
            .param("Poli decay"),
        Field::linear("sustain", "Sustain", 0.0, 1.0, 0.6, "%")
            .param("Poli sustain"),
        Field::log("release", "Release", 1.0, 20000.0, 350.0, "ms")
            .param("Poli release"),
        Field::flag("gate", "Gate", false),
        Field::log("lfoRate", "LFO rate", 0.1, 30.0, 3.0, "Hz")
            .param("Poli LFO rate"),
        Field::linear("lfoDelay", "LFO delay", 0.0, 5000.0, 300.0, "ms")
            .param("Poli LFO delay"),
        Field::linear("vibrato", "Vibrato", 0.0, 1.0, 0.0, "%")
            .param("Poli vibrato"),
        Field::choice("chorus", "Chorus", &["off", "I", "II", "I+II"], 1),
        Field::linear("velocity", "Velocity", 0.0, 1.0, 0.5, "%")
            .param("Poli velocity"),
        Field::linear("glide", "Glide", 0.0, 2000.0, 0.0, "ms")
            .param("Poli glide"),
        Field::flag("mono", "Mono", false),
        Field::linear("gain", "Volume", -60.0, 12.0, -12.0, "dB")
            .param("Poli volume"),
    ],
    presets: &[
        ("Poli Brass", &[]),
        ("Juno Strings", &[("saw", Value::Num(0.8)), ("pulse", Value::Num(0.3)), ("pwm", Value::Num(0.4)), ("sub", Value::Num(0.0)), ("cutoff", Value::Num(3500.0)), ("resonance", Value::Num(0.1)), ("env", Value::Num(0.1)), ("attack", Value::Num(350.0)), ("decay", Value::Num(1500.0)), ("sustain", Value::Num(0.85)), ("release", Value::Num(1200.0)), ("chorus", Value::Name("I+II"))]),
        ("PWM Pad", &[("saw", Value::Num(0.0)), ("pulse", Value::Num(0.9)), ("width", Value::Num(0.4)), ("pwm", Value::Num(0.7)), ("lfoRate", Value::Num(0.6)), ("lfoDelay", Value::Num(0.0)), ("sub", Value::Num(0.2)), ("cutoff", Value::Num(2400.0)), ("env", Value::Num(0.1)), ("attack", Value::Num(600.0)), ("sustain", Value::Num(0.9)), ("release", Value::Num(1500.0)), ("chorus", Value::Name("II"))]),
        ("Hoover Stab", &[("saw", Value::Num(1.0)), ("pulse", Value::Num(0.5)), ("pwm", Value::Num(0.8)), ("lfoRate", Value::Num(6.0)), ("detune", Value::Num(25.0)), ("cutoff", Value::Num(6000.0)), ("env", Value::Num(-0.2)), ("attack", Value::Num(2.0)), ("decay", Value::Num(300.0)), ("sustain", Value::Num(0.7)), ("release", Value::Num(200.0)), ("glide", Value::Num(120.0)), ("chorus", Value::Name("I+II"))]),
        ("Poly Bass", &[("saw", Value::Num(0.7)), ("sub", Value::Num(0.8)), ("octave", Value::Num(-1.0)), ("cutoff", Value::Num(500.0)), ("resonance", Value::Num(0.45)), ("env", Value::Num(0.5)), ("decay", Value::Num(250.0)), ("sustain", Value::Num(0.3)), ("release", Value::Num(120.0)), ("chorus", Value::Name("off"))]),
        ("Soft Keys", &[("saw", Value::Num(0.0)), ("pulse", Value::Num(0.6)), ("width", Value::Num(0.1)), ("sub", Value::Num(0.3)), ("cutoff", Value::Num(1500.0)), ("env", Value::Num(0.45)), ("decay", Value::Num(900.0)), ("sustain", Value::Num(0.2)), ("release", Value::Num(500.0)), ("velocity", Value::Num(0.8)), ("chorus", Value::Name("I"))]),
        ("Mono Lead", &[("saw", Value::Num(0.9)), ("pulse", Value::Num(0.3)), ("detune", Value::Num(12.0)), ("cutoff", Value::Num(3000.0)), ("resonance", Value::Num(0.35)), ("env", Value::Num(0.3)), ("vibrato", Value::Num(0.2)), ("lfoRate", Value::Num(5.5)), ("lfoDelay", Value::Num(500.0)), ("mono", Value::Flag(true)), ("glide", Value::Num(80.0)), ("chorus", Value::Name("off"))]),
    ],
    // The order the page writes its settings in.
    saved_order: &["saw", "pulse", "width", "pwm", "sub", "noise", "octave", "detune", "hpf", "cutoff", "resonance", "env", "lfoFilter", "key", "attack", "decay", "sustain", "release", "lfoRate", "lfoDelay", "vibrato", "velocity", "glide", "gain", "gate", "mono", "chorus"],
    round_trip: Some(|v| PoliSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::instrument_params(
    PARAMS,
    "poliParams",
    CODE,
    POLI_FLOATS,
)
.manifest(&MANIFEST)
.bench(
    "Poli (saw, pulse with PWM, sub, chorus I + II, a hit every 1/16)",
    || {
        PoliSettings {
            chorus: 3,
            pwm: 0.5,
            ..PoliSettings::default()
        }
        .to_floats()
        .to_vec()
    },
)];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "poli",
    floats: POLI_FLOATS,
    make: |m| Box::new(Poli::at_rate(m.voices.min(VOICES), m.sample_rate)),
}];

impl Instrument for Poli {
    fn set(&mut self, v: &[f32]) {
        Poli::set(self, &PoliSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Poli::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Poli::note_off(self, pitch);
    }
    fn control(&mut self, kind: EventKind, number: u8, value: f32) {
        if self.controls.set(kind, number, value) {
            for v in self.voices.iter_mut().filter(|v| v.gate && v.pedal) {
                v.release();
            }
        }
    }
    fn reset_controls(&mut self) {
        self.control(EventKind::Cc, 121, 0.0);
    }
    fn release_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.release();
        }
    }
    fn active(&self) -> bool {
        Poli::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Poli::process(self, left, right)
    }
}

const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`PoliSettings::from_floats`] reads.
pub const POLI_FLOATS: usize = 27;
/// Voices made by [`Poli::default`] (six, as the instruments it follows had).
pub const VOICES: usize = 8;
/// Frames between filter retunes, and the chorus's chunk.
const STEP: usize = 16;
/// The chorus's line, frames (a power of two).
const LINE: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoliSettings {
    /// The mix: saw, pulse, sub (a square an octave down) and noise, 0..1 each.
    pub saw: f32,
    pub pulse: f32,
    /// The pulse's width, 0 (50%) .. 1 (5%), and how far the LFO moves it, 0..1.
    pub width: f32,
    pub pwm: f32,
    pub sub: f32,
    pub noise: f32,
    /// Octaves, -2..2.
    pub octave: f32,
    /// A second oscillator a voice detuned by this many cents (0: one), 0..50.
    pub detune: f32,
    /// The high pass, 0 (off) .. 1 (1 kHz).
    pub hpf: f32,
    /// The low pass: Hz (20..20,000), resonance 0..1, the envelope's reach -1..1 (±6 octaves),
    /// the LFO's -0..1 (±3 octaves), key tracking 0..1.
    pub cutoff: f32,
    pub resonance: f32,
    pub env: f32,
    pub lfo_filter: f32,
    pub key: f32,
    pub adsr: Adsr,
    /// The level follows a gate instead of the envelope.
    pub gate: bool,
    /// The LFO: Hz (0.1..30), how long it takes to rise after a note starts (ms, 0..5000), and its
    /// vibrato (0..1: a semitone).
    pub lfo_rate: f32,
    pub lfo_delay_ms: f32,
    pub vibrato: f32,
    /// 0 off, 1 I, 2 II, 3 I + II.
    pub chorus: u8,
    pub velocity: f32,
    /// Glide from the last note, ms (0..2000).
    pub glide_ms: f32,
    /// One note at a time.
    pub mono: bool,
    pub gain_db: f32,
}

impl Default for PoliSettings {
    fn default() -> Self {
        PoliSettings {
            saw: 0.8,
            pulse: 0.0,
            width: 0.3,
            pwm: 0.0,
            sub: 0.3,
            noise: 0.0,
            octave: 0.0,
            detune: 0.0,
            hpf: 0.0,
            cutoff: 2200.0,
            resonance: 0.25,
            env: 0.3,
            lfo_filter: 0.0,
            key: 0.5,
            adsr: Adsr {
                attack_ms: 5.0,
                decay_ms: 600.0,
                sustain: 0.6,
                release_ms: 350.0,
            },
            gate: false,
            lfo_rate: 3.0,
            lfo_delay_ms: 300.0,
            vibrato: 0.0,
            chorus: 1,
            velocity: 0.5,
            glide_ms: 0.0,
            mono: false,
            gain_db: -12.0,
        }
    }
}

impl PoliSettings {
    /// saw, pulse, width, pwm, sub, noise, octave, detune, hpf, cutoff, resonance, env, lfo
    /// filter, key, attack, decay, sustain, release, gate, lfo rate, lfo delay, vibrato, chorus,
    /// velocity, glide, mono, gain.
    pub fn to_floats(&self) -> [f32; POLI_FLOATS] {
        [
            self.saw,
            self.pulse,
            self.width,
            self.pwm,
            self.sub,
            self.noise,
            self.octave,
            self.detune,
            self.hpf,
            self.cutoff,
            self.resonance,
            self.env,
            self.lfo_filter,
            self.key,
            self.adsr.attack_ms,
            self.adsr.decay_ms,
            self.adsr.sustain,
            self.adsr.release_ms,
            self.gate as u8 as f32,
            self.lfo_rate,
            self.lfo_delay_ms,
            self.vibrato,
            self.chorus as f32,
            self.velocity,
            self.glide_ms,
            self.mono as u8 as f32,
            self.gain_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> PoliSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        PoliSettings {
            saw: u(0),
            pulse: u(1),
            width: u(2),
            pwm: u(3),
            sub: u(4),
            noise: u(5),
            octave: at(6).round().clamp(-2.0, 2.0),
            detune: at(7).clamp(0.0, 50.0),
            hpf: u(8),
            cutoff: at(9).clamp(20.0, 20_000.0),
            resonance: u(10),
            env: at(11).clamp(-1.0, 1.0),
            lfo_filter: u(12),
            key: u(13),
            adsr: Adsr {
                attack_ms: at(14).clamp(0.5, 20_000.0),
                decay_ms: at(15).clamp(1.0, 20_000.0),
                sustain: u(16),
                release_ms: at(17).clamp(1.0, 20_000.0),
            },
            gate: at(18) >= 0.5,
            lfo_rate: at(19).clamp(0.1, 30.0),
            lfo_delay_ms: at(20).clamp(0.0, 5000.0),
            vibrato: u(21),
            chorus: at(22).round().clamp(0.0, 3.0) as u8,
            velocity: u(23),
            glide_ms: at(24).clamp(0.0, 2000.0),
            mono: at(25) >= 0.5,
            gain_db: at(26).clamp(-60.0, 12.0),
        }
    }
}

/// The chorus modes' sweep rates (Hz) and depths (ms) around a 3.5 ms centre: I, II, and I + II
/// (faster and shallower).
pub fn chorus_mode(mode: u8) -> Option<(f32, f32)> {
    match mode {
        1 => Some((0.5, 1.7)),
        2 => Some((0.83, 1.9)),
        3 => Some((7.5, 0.35)),
        _ => None,
    }
}

/// The high pass's corner, Hz, for its knob (0: none).
pub fn hpf_hz(x: f32) -> f32 {
    if x <= 0.0 {
        0.0
    } else {
        20.0 * 50f32.powf(x)
    }
}

/// The pulse's width (0.05..0.5) for its knob and the LFO's push.
#[inline]
pub fn pulse_width(width: f32, pwm: f32, lfo: f32) -> f32 {
    (0.5 - 0.45 * width + 0.4 * pwm * lfo).clamp(0.05, 0.95)
}

#[inline]
fn saw(p: f32, dt: f32) -> f32 {
    2.0 * p - 1.0 - poly_blep(p, dt)
}

/// A band-limited pulse of width `w`: the difference of two saws.
#[inline]
fn pulse(p: f32, dt: f32, w: f32) -> f32 {
    let mut q = p + w;
    if q >= 1.0 {
        q -= 1.0;
    }
    0.5 * (saw(p, dt) - saw(q, dt))
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    gate: bool,
    pedal: bool,
    age: u64,
    level: f32,
    /// The pitch it plays now (it glides to `note`).
    pitch: f32,
    amp: Env,
    fenv: Env,
    /// The LFO's share, rising over its delay.
    lfo_in: f32,
    phase: [f32; 2],
    sub: f32,
    hp: f32,
    lp: [Svf; 2],
}

impl Voice {
    fn idle() -> Voice {
        Voice {
        note: 0,
        gate: false,
        pedal: false,
        age: 0,
        level: 0.0,
        pitch: 0.0,
        amp: Env::IDLE,
        fenv: Env::IDLE,
        lfo_in: 0.0,
        phase: [0.0; 2],
        sub: 0.0,
        hp: 0.0,
        lp: [Svf::default(); 2],
        }
    }

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }

    fn release(&mut self) {
        self.gate = false;
        self.pedal = false;
        self.amp.stage = Stage::Release;
        self.fenv.stage = Stage::Release;
    }
}

#[derive(Debug, Clone)]
pub struct Poli {
    s: PoliSettings,
    rates: Rates,
    gain: f32,
    voices: Box<[Voice]>,
    clock: u64,
    noise: Noise,
    controls: Controls,
    lfo: f32,
    /// The last note played (glides start from it).
    last: f32,
    line: Box<[f32]>,
    at: usize,
    sweep: f32,
    fs: f32,
}

impl Default for Poli {
    fn default() -> Self {
        Self::new(VOICES)
    }
}

impl Poli {
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// A Poli with `voices` voices at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let mut p = Poli {
            s: PoliSettings::default(),
            rates: Rates::default(),
            gain: 0.0,
            voices: vec![Voice::idle(); voices.max(1)].into_boxed_slice(),
            clock: 0,
            noise: Noise(0x5eed_1234),
            controls: Controls::default(),
            lfo: 0.0,
            last: -1.0,
            line: vec![0.0; LINE].into_boxed_slice(),
            at: 0,
            sweep: 0.0,
            fs,
        };
        p.set(&PoliSettings::default());
        p
    }

    pub fn set(&mut self, s: &PoliSettings) {
        self.s = *s;
        self.rates = Rates::at(&s.adsr, self.fs);
        self.gain = crate::fx::db_to_gain(s.gain_db);
    }

    pub fn settings(&self) -> &PoliSettings {
        &self.s
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        let vs = &self.voices;
        let i = if self.s.mono {
            0
        } else {
            pick_voice(
                vs.len(),
                |i| vs[i].active(),
                |i| vs[i].note == note,
                |i| vs[i].gate,
                |i| vs[i].amp.level,
                |i| vs[i].age,
            )
        };
        self.clock += 1;
        let vel = velocity.clamp(0.0, 1.0);
        let s = self.s;
        let from = if s.glide_ms > 0.0 && self.last >= 0.0 {
            self.last
        } else {
            note as f32
        };
        self.last = note as f32;
        let v = &mut self.voices[i];
        // Mono, a held note goes on into the next without starting its envelopes again.
        let legato = s.mono && v.gate;
        let sounding = v.active();
        if !sounding {
            *v = Voice::idle();
        }
        v.note = note;
        v.pitch = if s.glide_ms <= 0.0 {
            note as f32
        } else if s.mono && sounding {
            v.pitch
        } else {
            from
        };
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.level = 1.0 - s.velocity * (1.0 - vel * vel);
        if !legato {
            v.amp.stage = Stage::Attack;
            v.fenv.stage = Stage::Attack;
            v.lfo_in = 0.0;
        }
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        for v in self.voices.iter_mut().filter(|v| v.gate && v.note == note) {
            if held {
                v.pedal = true;
            } else {
                v.release();
            }
        }
    }

    /// Adds the voices into `left` and `right`; whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let rates = self.rates;
        let gain = self.gain;
        let fs = self.fs;
        let bend = crate::dsp::bend_semitones(self.controls.bend, 0.0, 0.0);
        let vibrato = s.vibrato.max(self.controls.modulation);
        let glide = if s.glide_ms > 0.0 {
            1.0 - (-1.0 / (s.glide_ms * 0.001 * fs / 4.0)).exp()
        } else {
            1.0
        };
        let lfo_rise = if s.lfo_delay_ms > 0.0 {
            STEP as f32 / (s.lfo_delay_ms * 0.001 * fs)
        } else {
            1.0
        };
        let hp_hz = hpf_hz(s.hpf);
        let hp_a = if hp_hz > 0.0 {
            (-std::f32::consts::TAU * hp_hz / fs).exp()
        } else {
            0.0
        };
        let k1 = svf_k(s.resonance);
        let chorus = chorus_mode(s.chorus);
        let mut i = 0;
        while i < n {
            let end = (i + STEP).min(n);
            let len = end - i;
            let lfo = 1.0 - 4.0 * (self.lfo - 0.5).abs();
            self.lfo = (self.lfo + s.lfo_rate * len as f32 / fs).fract();
            let mut mono = [0.0f32; STEP];
            for v in self.voices.iter_mut().filter(|v| v.active()) {
                v.lfo_in = (v.lfo_in + lfo_rise).min(1.0);
                let l = lfo * v.lfo_in;
                let pitch = v.pitch + 12.0 * s.octave + bend + vibrato * l;
                let f = crate::fx2::note_hz(pitch);
                let dt = (f / fs).min(0.45);
                let dt2 = (dt * (s.detune / 1200.0).exp2()).min(0.45);
                let w = pulse_width(s.width, s.pwm, l);
                let key_oct = s.key * (v.note as f32 - 60.0) / 12.0;
                let oct = key_oct + 6.0 * s.env * v.fenv.level + 3.0 * s.lfo_filter * l;
                let fc = (s.cutoff * oct.exp2()).clamp(20.0, 20_000.0);
                let g = svf_g_at(fc, fs);
                let c1 = SvfCoefs::new(g, k1);
                let c2 = SvfCoefs::new(g, std::f32::consts::SQRT_2);
                let two = s.detune > 0.0;
                for x in mono.iter_mut().take(len) {
                    v.pitch += glide * (v.note as f32 - v.pitch);
                    let mut y = 0.0;
                    for (k, d) in [dt, dt2].into_iter().enumerate() {
                        if k == 1 && !two {
                            break;
                        }
                        let p = v.phase[k];
                        y += s.saw * saw(p, d) + s.pulse * pulse(p, d, w);
                        v.phase[k] = p + d;
                        if v.phase[k] >= 1.0 {
                            v.phase[k] -= 1.0;
                        }
                    }
                    if two {
                        y *= 0.7;
                    }
                    let q = v.sub;
                    let sq = if q < 0.5 { 1.0 } else { -1.0 };
                    let q2 = if q >= 0.5 { q - 0.5 } else { q + 0.5 };
                    let hd = 0.5 * dt;
                    y += s.sub * (sq + poly_blep(q, hd) - poly_blep(q2, hd));
                    v.sub = q + hd;
                    if v.sub >= 1.0 {
                        v.sub -= 1.0;
                    }
                    if s.noise > 0.0 {
                        y += s.noise * self.noise.sample();
                    }
                    // The high pass: a one-pole's low pass taken away.
                    if hp_a > 0.0 {
                        v.hp = y + hp_a * (v.hp - y);
                        y -= v.hp;
                    }
                    let a = v.lp[0].tick(&c1, FilterKind::LowPass, y);
                    let b = v.lp[1].tick(&c2, FilterKind::LowPass, a);
                    v.fenv.next(&rates);
                    let e = v.amp.next(&rates);
                    let level = if s.gate {
                        if v.gate || v.pedal {
                            1.0
                        } else {
                            e
                        }
                    } else {
                        e
                    };
                    *x += b * level * v.level;
                }
                for f in v.lp.iter_mut() {
                    f.flush();
                }
                if !v.active() {
                    *v = Voice::idle();
                }
            }
            // The chorus: two taps of one line, swept in opposite phases.
            match chorus {
                Some((rate, depth)) => {
                    let mask = LINE - 1;
                    for (j, x) in mono.iter().take(len).enumerate() {
                        self.line[self.at] = *x;
                        let tri = 1.0 - 4.0 * (self.sweep - 0.5).abs();
                        self.sweep = (self.sweep + rate / fs).fract();
                        let tap = |sign: f32| {
                            let d = (3.5 + sign * depth * tri) * 0.001 * fs;
                            let back = d.floor();
                            let fr = d - back;
                            let r0 = (self.at + LINE - back as usize) & mask;
                            let r1 = (r0 + LINE - 1) & mask;
                            self.line[r0] + fr * (self.line[r1] - self.line[r0])
                        };
                        let (wl, wr) = (tap(1.0), tap(-1.0));
                        self.at = (self.at + 1) & mask;
                        left[i + j] += (0.7 * x + 0.5 * wl) * gain;
                        right[i + j] += (0.7 * x + 0.5 * wr) * gain;
                    }
                }
                None => {
                    for (j, x) in mono.iter().take(len).enumerate() {
                        left[i + j] += x * gain;
                        right[i + j] += x * gain;
                    }
                }
            }
            i = end;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(p: &mut Poli, notes: &[u8], frames: usize) -> (Vec<f32>, Vec<f32>) {
        for &n in notes {
            p.note_on(n, 100.0 / 127.0);
        }
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            p.process(a, b);
        }
        (l, r)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn level_at(x: &[f32], f: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let p = std::f64::consts::TAU * f as f64 * i as f64 / FS as f64;
            re += v as f64 * p.cos();
            im += v as f64 * p.sin();
        }
        ((re * re + im * im).sqrt() / x.len() as f64) as f32
    }

    #[test]
    fn settings_round_trip() {
        let s = PoliSettings {
            chorus: 2,
            mono: true,
            gate: true,
            octave: -1.0,
            ..PoliSettings::default()
        };
        assert_eq!(PoliSettings::from_floats(&s.to_floats()), s);
        let wild = PoliSettings::from_floats(&[f32::NAN; POLI_FLOATS]);
        assert_eq!((wild.cutoff, wild.chorus), (20.0, 0));
        let big = PoliSettings::from_floats(&[1e9; POLI_FLOATS]);
        assert_eq!((big.octave, big.chorus, big.gain_db), (2.0, 3, 12.0));
    }

    #[test]
    fn the_arithmetic() {
        assert_eq!(hpf_hz(0.0), 0.0);
        assert!((hpf_hz(1.0) - 1000.0).abs() < 0.1);
        assert_eq!(pulse_width(0.0, 0.0, 1.0), 0.5);
        assert!((pulse_width(1.0, 0.0, 0.0) - 0.05).abs() < 1e-6);
        assert!(pulse_width(0.5, 1.0, 1.0) > pulse_width(0.5, 1.0, -1.0));
        assert!(chorus_mode(0).is_none() && chorus_mode(3).is_some());
        // The pulse is high for its width's share of the cycle.
        let w = 0.25;
        let high = (0..1000)
            .filter(|&k| pulse(k as f32 / 1000.0, 0.001, w) > 0.0)
            .count();
        assert!((230..270).contains(&high), "{high}");
    }

    #[test]
    fn a_note_plays_its_pitch_and_chords_stay_under_full_scale() {
        let mut p = Poli::new(8);
        p.set(&PoliSettings {
            chorus: 0,
            ..PoliSettings::default()
        });
        let (l, _) = play(&mut p, &[57], 24_000);
        let f0 = crate::fx2::note_hz(57.0);
        let tail = &l[4800..];
        assert!(level_at(tail, f0) > 5.0 * level_at(tail, f0 * 1.37));
        let one = peak(&l);
        assert!((0.05..0.5).contains(&one), "{one}");
        for chord in [[48u8, 55, 60, 64], [36, 43, 48, 52]] {
            for chorus in 0..4 {
                let mut p = Poli::new(8);
                p.set(&PoliSettings {
                    chorus,
                    pulse: 0.6,
                    ..PoliSettings::default()
                });
                let (l, r) = play(&mut p, &chord, 24_000);
                assert!(peak(&l).max(peak(&r)) < 1.0, "{chord:?} {chorus}");
            }
        }
    }

    #[test]
    fn the_chorus_widens_and_ends() {
        let mut p = Poli::new(4);
        let (l, r) = play(&mut p, &[60], 24_000);
        let diff: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1.0, "{diff}");
        p.set(&PoliSettings {
            chorus: 0,
            ..PoliSettings::default()
        });
        let mut q = Poli::new(4);
        q.set(p.settings());
        let (l, r) = play(&mut q, &[60], 24_000);
        assert_eq!(l, r);
        q.release_all();
        play(&mut q, &[], 48_000);
        assert!(!q.active());
    }

    #[test]
    fn the_filter_darkens_and_glide_slides() {
        let bright = |cutoff: f32| {
            let mut p = Poli::new(2);
            p.set(&PoliSettings {
                cutoff,
                env: 0.0,
                chorus: 0,
                ..PoliSettings::default()
            });
            let (l, _) = play(&mut p, &[48], 24_000);
            let f0 = crate::fx2::note_hz(48.0);
            level_at(&l[4800..], 8.0 * f0) / level_at(&l[4800..], f0)
        };
        assert!(bright(8000.0) > 10.0 * bright(400.0));
        // Mono with glide: the second note starts from the first.
        let mut p = Poli::new(4);
        p.set(&PoliSettings {
            mono: true,
            glide_ms: 500.0,
            chorus: 0,
            ..PoliSettings::default()
        });
        play(&mut p, &[48], 4800);
        p.note_on(60, 0.8);
        assert_eq!(p.voices.iter().filter(|v| v.active()).count(), 1);
        assert!((p.voices[0].pitch - 48.0).abs() < 0.5);
        play(&mut p, &[], 48_000);
        assert!((p.voices[0].pitch - 60.0).abs() < 0.1);
    }
}
