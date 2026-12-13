//! Echo: a tape-style stereo delay. Two delay lines (free in ms or synced to the tempo, the right
//! linked to the left or set on its own), stereo, ping-pong or mid/side; a high pass and a
//! resonant low pass in the feedback loop; wow (a slow drift of the tape speed) and flutter (a
//! fast wobble with a little randomness) on the read heads; tape saturation in the loop, so
//! feedback past 100% blooms instead of blowing up; hiss; a small reverb in the loop or after
//! it; and ducking, which turns the echoes down while the dry sound plays.
//!
//! Sources (published descriptions; no code was copied):
//! * the read heads use 4-point Hermite interpolation (Niemitalo, "Polynomial Interpolators for
//!   High-Quality Resampling of Oversampled Audio", 2001), and a changing delay time glides,
//!   which repitches the echoes as a tape machine does;
//! * the loop filters are the zero-delay-feedback state-variable filter ([`crate::effects::Svf`],
//!   after Andrew Simper's "Linear Trapezoidal Integrated SVF", Cytomic, 2013);
//! * the reverb is a four-line feedback delay network with a Householder matrix (Jot & Chaigne,
//!   "Digital delay networks for designing artificial reverberators", AES 1991), fed through two
//!   Schroeder allpasses for diffusion;
//! * the wow and flutter rates and depths follow the typical figures for tape transports given in
//!   Välimäki, Bilbao, Smith, Abel, Pakarinen & Berners, "Virtual analog effects" (in DAFX, 2nd
//!   ed., Wiley 2011), section 12.4.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::effects::{soft_clip, svf_k, Clock, FilterKind, Svf, SvfCoefs};
use crate::fx::{db_to_gain, fast_db, fast_gain};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::fx2::{flush, frames_at, read_ring, rescale_step, Noise};
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::interp::{ring_for, scale_frames};
use ripple_dsp::svf::svf_g_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 16;
/// How many numbers its settings take.
pub const FLOATS: usize = ECHO_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/echo.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 16,
    key: "echo",
    name: "Echo",
    role: Role::Audio,
    about: "A tape-style delay: two times (on the beat or free), stereo, ping-pong or mid/side, with filters, wow, flutter and hiss in the loop. A reverb sits inside or after the echoes, ducking clears space while you play, and feedback past 100% saturates instead of running away.",
    fields: &[
        Field::flag("on", "On", false),
        Field::flag("sync", "Sync", true),
        Field::linear("beatsL", "Beats l", 0.015625, 8.0, 0.75, ""),
        Field::linear("beatsR", "Beats r", 0.015625, 8.0, 0.75, ""),
        Field::linear("timeL", "Time l", 1.0, 5000.0, 375.0, ""),
        Field::linear("timeR", "Time r", 1.0, 5000.0, 375.0, ""),
        Field::flag("link", "Link", true),
        Field::linear("feedback", "Feedback", 0.0, 1.1, 0.45, "")
            .param("Echo feedback"),
        Field::linear("input", "Input", -24.0, 24.0, 0.0, ""),
        Field::choice("mode", "Mode", &["stereo", "pingPong", "midSide"], 0),
        Field::log("highPass", "High pass", 20.0, 4000.0, 80.0, "Hz")
            .param("Echo high pass"),
        Field::log("lowPass", "Low pass", 200.0, 20000.0, 8000.0, "Hz")
            .param("Echo low pass"),
        Field::linear("resonance", "Resonance", 0.0, 1.0, 0.1, ""),
        Field::linear("wow", "Wow", 0.0, 1.0, 0.15, "")
            .param("Echo wow"),
        Field::linear("flutter", "Flutter", 0.0, 1.0, 0.1, ""),
        Field::linear("rate", "Rate", 0.05, 10.0, 0.6, ""),
        Field::linear("noise", "Noise", 0.0, 1.0, 0.0, ""),
        Field::linear("reverb", "Reverb", 0.0, 1.0, 0.0, "")
            .param("Echo reverb"),
        Field::linear("decay", "Decay", 0.0, 1.0, 0.5, ""),
        Field::flag("reverbLoop", "Reverb loop", false),
        Field::linear("duck", "Duck", 0.0, 1.0, 0.0, ""),
        Field::linear("duckRelease", "Duck release", 10.0, 3000.0, 250.0, ""),
        Field::linear("width", "Width", 0.0, 2.0, 1.0, ""),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.35, "")
            .param("Echo dry/wet"),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, ""),
    ],
    param_order: &["feedback", "lowPass", "highPass", "wow", "reverb", "mix"],
    presets: &[
        ("Tape Slap", &[("sync", Value::Flag(false)), ("timeL", Value::Num(110.0)), ("feedback", Value::Num(0.15)), ("wow", Value::Num(0.3)), ("flutter", Value::Num(0.25)), ("noise", Value::Num(0.1)), ("lowPass", Value::Num(5000.0)), ("mix", Value::Num(0.3))]),
        ("Dub Delay", &[("beatsL", Value::Num(0.75)), ("feedback", Value::Num(0.8)), ("highPass", Value::Num(300.0)), ("lowPass", Value::Num(2500.0)), ("resonance", Value::Num(0.35)), ("reverb", Value::Num(0.3)), ("reverbLoop", Value::Flag(true)), ("mix", Value::Num(0.4))]),
        ("Ping-Pong Eighths", &[("beatsL", Value::Num(0.5)), ("mode", Value::Name("pingPong")), ("feedback", Value::Num(0.5)), ("wow", Value::Num(0.05)), ("flutter", Value::Num(0.02)), ("mix", Value::Num(0.3))]),
        ("Ducked Vocal Echo", &[("beatsL", Value::Num(0.75)), ("beatsR", Value::Num(1.0)), ("link", Value::Flag(false)), ("feedback", Value::Num(0.4)), ("duck", Value::Num(0.8)), ("mix", Value::Num(0.35))]),
    ],
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "echo", FLOATS, Role::Audio, |m| {
    echo_unit_at(m.sample_rate)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Echo: its tape made with it.
pub struct EchoUnit(Echo);

/// A new Echo at the standard rate (made on the control side: its tape is allocated here).
pub fn echo_unit() -> Box<dyn Unit> {
    echo_unit_at(SAMPLE_RATE as f32)
}

/// A new Echo at sample rate `fs` (control side: allocates).
pub fn echo_unit_at(fs: f32) -> Box<dyn Unit> {
    let mut e = Echo::at_rate(fs);
    let _ = e.give(Box::new(EchoTape::at_rate(fs)));
    Box::new(EchoUnit(e))
}

impl Unit for EchoUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = EchoSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        self.0.tail(frames_per_beat)
    }
}

/// The numbers the kind reads for these settings (the inverse of `from_floats`), for tests, the
/// benchmarks and anything that builds a device from settings.
pub fn echo_floats(s: &EchoSettings) -> [f32; FLOATS] {
    let b = |x: bool| x as u32 as f32;
    [
        b(s.on),
        b(s.sync),
        s.beats_l,
        s.beats_r,
        s.ms_l,
        s.ms_r,
        b(s.link),
        s.feedback,
        s.input_db,
        s.mode as f32,
        s.hp,
        s.lp,
        s.res,
        s.wow,
        s.flutter,
        s.rate,
        s.noise,
        s.reverb,
        s.decay,
        b(s.reverb_loop),
        s.duck,
        s.duck_release,
        s.width,
        s.mix,
        s.output_db,
    ]
}

// ---- The DSP ----

/// The tape: a power of two, a little over five seconds.
pub const TAPE: usize = 1 << 18;
/// The longest delay time, frames (room left for the wow and flutter).
pub const ECHO_MAX: f32 = (TAPE - 2048) as f32;
/// How many numbers [`EchoSettings::from_floats`] reads.
pub const ECHO_FLOATS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EchoSettings {
    pub on: bool,
    /// The times are note values of the tempo (`beats_*`), not ms.
    pub sync: bool,
    pub beats_l: f32,
    pub beats_r: f32,
    pub ms_l: f32,
    pub ms_r: f32,
    /// The right time follows the left.
    pub link: bool,
    /// 0..1.1: past 1 the tape saturates and holds the echoes.
    pub feedback: f32,
    /// Into the tape, dB (drives the saturation).
    pub input_db: f32,
    /// 0 stereo, 1 ping-pong, 2 mid/side.
    pub mode: u32,
    /// The loop's high pass and low pass (Hz), and the low pass's resonance 0..1.
    pub hp: f32,
    pub lp: f32,
    pub res: f32,
    /// Wow and flutter 0..1, and the wow's rate (Hz).
    pub wow: f32,
    pub flutter: f32,
    pub rate: f32,
    /// Tape hiss 0..1.
    pub noise: f32,
    /// The reverb's level 0..1, its decay 0..1, and whether it sits in the loop (else after it).
    pub reverb: f32,
    pub decay: f32,
    pub reverb_loop: bool,
    /// Ducking 0..1, and how fast the echoes come back (ms).
    pub duck: f32,
    pub duck_release: f32,
    /// The echoes' stereo width 0..2.
    pub width: f32,
    pub mix: f32,
    pub output_db: f32,
}

impl Default for EchoSettings {
    fn default() -> Self {
        Self {
            on: false,
            sync: true,
            beats_l: 0.75,
            beats_r: 0.75,
            ms_l: 375.0,
            ms_r: 375.0,
            link: true,
            feedback: 0.45,
            input_db: 0.0,
            mode: 0,
            hp: 80.0,
            lp: 8000.0,
            res: 0.1,
            wow: 0.15,
            flutter: 0.1,
            rate: 0.6,
            noise: 0.0,
            reverb: 0.0,
            decay: 0.5,
            reverb_loop: false,
            duck: 0.0,
            duck_release: 250.0,
            width: 1.0,
            mix: 0.35,
            output_db: 0.0,
        }
    }
}

impl EchoSettings {
    /// on, sync, beats L, beats R, ms L, ms R, link, feedback, input (dB), mode (stereo
    /// ping-pong mid/side), high pass, low pass, resonance, wow, flutter, rate (Hz), noise,
    /// reverb, decay, reverb in loop, duck, duck release (ms), width, mix, output (dB).
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < ECHO_FLOATS {
            return None;
        }
        let b = |i: usize| v[i] != 0.0;
        Some(Self {
            on: b(0),
            sync: b(1),
            beats_l: v[2].clamp(1.0 / 64.0, 8.0),
            beats_r: v[3].clamp(1.0 / 64.0, 8.0),
            ms_l: v[4].clamp(1.0, 5000.0),
            ms_r: v[5].clamp(1.0, 5000.0),
            link: b(6),
            feedback: v[7].clamp(0.0, 1.1),
            input_db: v[8].clamp(-24.0, 24.0),
            mode: (v[9].max(0.0) as u32).min(2),
            hp: v[10].clamp(20.0, 4000.0),
            lp: v[11].clamp(200.0, 20_000.0),
            res: v[12].clamp(0.0, 1.0),
            wow: v[13].clamp(0.0, 1.0),
            flutter: v[14].clamp(0.0, 1.0),
            rate: v[15].clamp(0.05, 10.0),
            noise: v[16].clamp(0.0, 1.0),
            reverb: v[17].clamp(0.0, 1.0),
            decay: v[18].clamp(0.0, 1.0),
            reverb_loop: b(19),
            duck: v[20].clamp(0.0, 1.0),
            duck_release: v[21].clamp(10.0, 3000.0),
            width: v[22].clamp(0.0, 2.0),
            mix: v[23].clamp(0.0, 1.0),
            output_db: v[24].clamp(-36.0, 12.0),
        })
    }

    /// The left and right delay times, frames, at this tempo (`frames_per_beat`), at the
    /// standard rate.
    pub fn times(&self, frames_per_beat: f64) -> [f32; 2] {
        self.times_at(frames_per_beat, SAMPLE_RATE as f32)
    }

    /// [`EchoSettings::times`] at sample rate `fs` (the longest is [`ECHO_MAX`]'s time).
    pub fn times_at(&self, frames_per_beat: f64, fs: f32) -> [f32; 2] {
        let most = scale_frames(ECHO_MAX as f64, fs) as f32;
        let one = |beats: f32, ms: f32| {
            let f = if self.sync {
                beats as f64 * frames_per_beat
            } else {
                ms as f64 * 0.001 * fs as f64
            };
            (f as f32).clamp(8.0, most)
        };
        let l = one(self.beats_l, self.ms_l);
        let r = if self.link {
            l
        } else {
            one(self.beats_r, self.ms_r)
        };
        [l, r]
    }
}

/// How many frames the echoes take to fall 60 dB with this feedback and delay time (the first
/// echo's delay at least; capped at a minute when the tape holds them), at the standard rate.
pub fn echo_tail(feedback: f32, delay: f32) -> u64 {
    echo_tail_at(feedback, delay, SAMPLE_RATE as f32)
}

/// [`echo_tail`] at sample rate `fs`.
pub fn echo_tail_at(feedback: f32, delay: f32, fs: f32) -> u64 {
    let fb = feedback.clamp(0.0, 0.999) as f64;
    let repeats = if fb < 1e-3 {
        1.0
    } else {
        1.0 + (1e-3f64).ln() / fb.ln()
    };
    ((repeats * delay as f64) as u64).min(60 * fs as u64)
}

/// How much ducking turns the echoes down for a dry level (linear peak): from -40 dBFS up to
/// full level it reaches `duck` × 30 dB.
pub fn duck_gain(duck: f32, level: f32) -> f32 {
    if duck <= 0.0 {
        return 1.0;
    }
    let db = fast_db(level.max(1e-6));
    let share = ((db + 40.0) / 40.0).clamp(0.0, 1.0);
    fast_gain(-30.0 * duck * share)
}

/// A sine for the heads' LFOs at phase `p` (cycles, 0..2).
#[inline]
fn lfo_sine(p: f32) -> f32 {
    crate::wavetable::fast_sine((p.fract() * 4_294_967_296.0) as u32)
}

// ---- The reverb ----

const VERB_LINES: [usize; 4] = [1557, 1867, 2203, 2633];
const VERB_AP: [usize; 2] = [142, 379];
const VERB_LEN: usize = 4096;
const AP_LEN: usize = 512;

/// A small FDN reverb, all wet, for the echoes.
#[derive(Debug, Clone)]
pub struct EchoVerb {
    /// The sample rate, Hz.
    fs: f32,
    /// The lines' and allpasses' lengths (frames) and their rings (powers of two).
    lens: [usize; 4],
    ap_lens: [usize; 2],
    lines: [Vec<f32>; 4],
    ap: [Vec<f32>; 2],
    pos: usize,
    ap_pos: usize,
    lp: [f32; 4],
    /// The damping low pass's step.
    damp: f32,
    gains: [f32; 4],
}

impl Default for EchoVerb {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl EchoVerb {
    /// Its lines for sample rate `fs` (the same times as at the standard rate; allocates).
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            lens: VERB_LINES.map(|l| frames_at(l, fs)),
            ap_lens: VERB_AP.map(|l| frames_at(l, fs)),
            lines: std::array::from_fn(|_| vec![0.0; ring_for(VERB_LEN, fs)]),
            ap: std::array::from_fn(|_| vec![0.0; ring_for(AP_LEN, fs)]),
            pos: 0,
            ap_pos: 0,
            lp: [0.0; 4],
            damp: rescale_step(0.45, fs),
            gains: [0.0; 4],
        }
    }

    /// The decay (0..1) as a reverb time from 0.3 to 6 s.
    pub fn rt60(decay: f32) -> f32 {
        0.3 * 20f32.powf(decay.clamp(0.0, 1.0))
    }

    fn set(&mut self, decay: f32) {
        let rt = Self::rt60(decay);
        for (g, &len) in self.gains.iter_mut().zip(self.lens.iter()) {
            *g = 10f32.powf(-3.0 * len as f32 / (rt * self.fs));
        }
    }

    /// One frame in (mono), two out.
    #[inline]
    fn tick(&mut self, x: f32) -> (f32, f32) {
        // Each ring is taken as a slice of exactly its length (mask + 1) and every index is
        // masked, so the frame has no bounds checks (the rings' lengths follow the rate since
        // M28; with them fixed the compiler knew; M28 performance referee).
        // Diffusion: two Schroeder allpasses (g 0.6).
        let mut v = x;
        let ap_mask = self.ap[0].len() - 1;
        let ap_pos = self.ap_pos & ap_mask;
        for (buf, &len) in self.ap.iter_mut().zip(&self.ap_lens) {
            let buf = &mut buf[..=ap_mask];
            let d = buf[(ap_pos + ap_mask + 1 - len) & ap_mask];
            let w = v + 0.6 * d;
            buf[ap_pos] = w;
            v = d - 0.6 * w;
        }
        self.ap_pos = (ap_pos + 1) & ap_mask;
        let mask = self.lines[0].len() - 1;
        let pos = self.pos & mask;
        let mut out = [0.0f32; 4];
        for k in 0..4 {
            let o = self.lines[k][..=mask][(pos + mask + 1 - self.lens[k]) & mask];
            // Damping: a gentle low pass in each line.
            self.lp[k] += self.damp * (o - self.lp[k]);
            out[k] = self.lp[k] * self.gains[k];
        }
        // Householder: each line gets every other line, mixed losslessly.
        let sum = 0.5 * (out[0] + out[1] + out[2] + out[3]);
        for (line, o) in self.lines.iter_mut().zip(out) {
            line[..=mask][pos] = o - sum + v;
        }
        self.pos = (pos + 1) & mask;
        for l in &mut self.lp {
            flush(l);
        }
        (out[0] + out[2], out[1] + out[3])
    }
}

/// The tape and the reverb: about 2 MB, made on the control side the first time Echo is on.
#[derive(Debug, Clone)]
pub struct EchoTape {
    tape: [Vec<f32>; 2],
    verb: EchoVerb,
}

impl Default for EchoTape {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl EchoTape {
    /// The tape and reverb for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let len = ring_for(TAPE, fs);
        Self {
            tape: [vec![0.0; len], vec![0.0; len]],
            verb: EchoVerb::at_rate(fs),
        }
    }
}

#[derive(Debug)]
pub struct Echo {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: EchoSettings,
    mem: Option<Box<EchoTape>>,
    write: usize,
    /// The delay times in use (frames), gliding to the settings'.
    time: [f32; 2],
    /// Gains in use: input, wet, dry.
    gains: [f32; 3],
    hp: [Svf; 2],
    lp: [Svf; 2],
    phase: [f32; 2],
    jitter: [f32; 2],
    noise: Noise,
    env: f32,
    fresh: bool,
}

impl Default for Echo {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Echo {
    /// An Echo for sample rate `fs` (its tape comes with [`Echo::give`]).
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: EchoSettings::default(),
            mem: None,
            write: 0,
            time: [0.0; 2],
            gains: [0.0; 3],
            hp: Default::default(),
            lp: Default::default(),
            phase: [0.0; 2],
            jitter: [0.0; 2],
            noise: Noise::default(),
            env: 0.0,
            fresh: false,
        }
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    fn gains(s: &EchoSettings) -> [f32; 3] {
        let out = db_to_gain(s.output_db);
        [db_to_gain(s.input_db), s.mix * out, (1.0 - s.mix) * out]
    }

    pub fn set(&mut self, s: &EchoSettings) {
        if s.on && !self.s.on {
            self.fresh = true;
            self.gains = Self::gains(s);
        }
        self.s = *s;
        if let Some(m) = &mut self.mem {
            m.verb.set(s.decay);
        }
    }

    pub fn give(&mut self, mem: Box<EchoTape>) -> Option<Box<EchoTape>> {
        let old = self.mem.replace(mem);
        self.fresh = true;
        if let Some(m) = &mut self.mem {
            m.verb.set(self.s.decay);
        }
        old
    }

    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        if !self.s.on || self.mem.is_none() || self.s.mix <= 0.0 {
            return 0;
        }
        let [l, r] = self.s.times_at(frames_per_beat, self.fs);
        let verb = if self.s.reverb > 0.0 {
            (EchoVerb::rt60(self.s.decay) * self.fs) as u64
        } else {
            0
        };
        echo_tail_at(self.s.feedback, l.max(r), self.fs) + verb
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        let Some(m) = &mut self.mem else { return };
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        let fs = self.fs;
        let target = s.times_at(clock.frames_per_beat, fs);
        if self.fresh {
            self.time = target;
            self.fresh = false;
        }
        let to = Self::gains(&s);
        let from = self.gains;
        // Coefficients for the block: the loop filters are fixed while it runs.
        let hp = SvfCoefs::new(svf_g_at(s.hp, fs), svf_k(0.0));
        let lp = SvfCoefs::new(svf_g_at(s.lp, fs), svf_k(s.res * 0.85));
        // A changed time glides over about 150 ms: the tape speeds up or slows down.
        let glide = 1.0 / (0.15 * fs);
        let wow_depth = s.wow * 0.0025 * fs; // up to 2.5 ms
        let flutter_depth = s.flutter * 0.0003 * fs; // up to 0.3 ms
        let wow_step = s.rate / fs;
        let flutter_step = (s.rate * 7.3 + 4.0).min(14.0) / fs;
        let hiss = s.noise * 0.004;
        let duck_rel = (-1.0 / (s.duck_release * 0.001 * fs)).exp();
        let jitter_step = rescale_step(0.002, fs);
        let feedback = s.feedback;
        let verb_amt = s.reverb;
        let EchoTape { tape, verb } = &mut **m;
        let [tl, tr] = tape;
        let len = tl.len();
        let mask = len - 1;
        // The longest a head reads back, once per block (a usize to f32 is not one instruction).
        let longest = (len - 8) as f32;
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let g = |k: usize| from[k] + (to[k] - from[k]) * t;
            let (dry_l, dry_r) = (left[i], right[i]);
            // Ducking follows the dry sound's peak (fast attack).
            let peak = dry_l.abs().max(dry_r.abs());
            self.env = if peak > self.env {
                peak
            } else {
                peak + duck_rel * (self.env - peak)
            };
            let (mut in_l, mut in_r) = (dry_l * g(0), dry_r * g(0));
            if s.mode == 2 {
                (in_l, in_r) = (0.5 * (in_l + in_r), 0.5 * (in_l - in_r));
            }
            // The heads: wow (sine), flutter (a faster sine with a little noise), the right a
            // quarter cycle on.
            let mut heads = [0.0f32; 2];
            for c in 0..2 {
                self.time[c] += (target[c] - self.time[c]) * glide.min(1.0);
                let w = lfo_sine(self.phase[0] + 0.25 * c as f32);
                let f = lfo_sine(self.phase[1] + 0.31 * c as f32);
                if flutter_depth > 0.0 {
                    self.jitter[c] += jitter_step * (self.noise.sample() - self.jitter[c]);
                }
                let d = self.time[c]
                    + wow_depth * (1.0 + w)
                    + flutter_depth * (1.0 + f + 4.0 * self.jitter[c]);
                let buf = if c == 0 { &*tl } else { &*tr };
                heads[c] = read_ring(buf, self.write, d.clamp(4.0, longest));
            }
            self.phase[0] = (self.phase[0] + wow_step).fract();
            self.phase[1] = (self.phase[1] + flutter_step).fract();
            // The loop filters colour every echo.
            let mut fb = [0.0f32; 2];
            for c in 0..2 {
                let x = self.hp[c].tick(&hp, FilterKind::HighPass, heads[c]);
                fb[c] = self.lp[c].tick(&lp, FilterKind::LowPass, x);
            }
            if verb_amt > 0.0 && s.reverb_loop {
                let (rl, rr) = verb.tick(0.5 * (fb[0] + fb[1]));
                fb[0] += verb_amt * (rl * 0.7 - 0.3 * fb[0]);
                fb[1] += verb_amt * (rr * 0.7 - 0.3 * fb[1]);
            }
            let hiss_l = if hiss > 0.0 {
                hiss * self.noise.sample()
            } else {
                0.0
            };
            let hiss_r = if hiss > 0.0 {
                hiss * self.noise.sample()
            } else {
                0.0
            };
            // Tape saturation: a soft curve on what goes back on the tape.
            let back_l = soft_clip(fb[0] * feedback);
            let back_r = soft_clip(fb[1] * feedback);
            let (wl, wr) = if s.mode == 1 {
                (0.5 * (in_l + in_r) + back_r, back_l)
            } else {
                (in_l + back_l, in_r + back_r)
            };
            tl[self.write] = wl + hiss_l;
            tr[self.write] = wr + hiss_r;
            self.write = (self.write + 1) & mask;
            // What comes out: the filtered echoes, with the reverb after them if it isn't in
            // the loop, at the width asked for.
            let (mut el, mut er) = (fb[0], fb[1]);
            if s.mode == 2 {
                (el, er) = (el + er, el - er);
            }
            if verb_amt > 0.0 && !s.reverb_loop {
                let (rl, rr) = verb.tick(0.5 * (el + er));
                el += verb_amt * rl * 0.7;
                er += verb_amt * rr * 0.7;
            }
            let mid = 0.5 * (el + er);
            let side = 0.5 * (el - er) * s.width;
            let duck = duck_gain(s.duck, self.env);
            let wet = g(1) * duck;
            left[i] = dry_l * g(2) + (mid + side) * wet;
            right[i] = dry_r * g(2) + (mid - side) * wet;
        }
        self.gains = to;
        for f in self.hp.iter_mut().chain(self.lp.iter_mut()) {
            f.flush();
        }
        flush(&mut self.env);
        for j in &mut self.jitter {
            flush(j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo(s: EchoSettings) -> Echo {
        let mut e = Echo::default();
        e.give(Box::default());
        e.set(&s);
        e
    }

    fn plain() -> EchoSettings {
        EchoSettings {
            on: true,
            wow: 0.0,
            flutter: 0.0,
            hp: 20.0,
            lp: 20_000.0,
            res: 0.0,
            mix: 1.0,
            feedback: 0.0,
            ..Default::default()
        }
    }

    /// An impulse through, in blocks of 128; the left and right outputs.
    fn impulse(e: &mut Echo, frames: usize, clock: &Clock) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; frames];
        let mut r = vec![0.0f32; frames];
        l[0] = 0.5;
        r[0] = 0.5;
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            e.process(a, b, clock);
        }
        (l, r)
    }

    fn peak_at(x: &[f32]) -> usize {
        x.iter()
            .enumerate()
            .fold(
                (0, 0.0f32),
                |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
            )
            .0
    }

    #[test]
    fn synced_echo_lands_on_the_beat() {
        // 120 bpm: a beat is 24,000 frames; a dotted eighth 18,000.
        let clock = Clock {
            playing: true,
            quarters: 0.0,
            frames_per_beat: 24_000.0,
        };
        let mut e = echo(EchoSettings {
            beats_l: 1.0,
            ..plain()
        });
        let (l, _) = impulse(&mut e, 30_000, &clock);
        let at = peak_at(&l);
        assert!((at as i64 - 24_000).abs() <= 2, "the echo came at {at}");
        let mut e = echo(EchoSettings {
            beats_l: 0.75,
            ..plain()
        });
        let (l, _) = impulse(&mut e, 30_000, &clock);
        assert!((peak_at(&l) as i64 - 18_000).abs() <= 2);
        // At 90 bpm a beat is 32,000 frames.
        let slow = Clock {
            frames_per_beat: 32_000.0,
            ..clock
        };
        let mut e = echo(EchoSettings {
            beats_l: 1.0,
            ..plain()
        });
        let (l, _) = impulse(&mut e, 40_000, &slow);
        assert!((peak_at(&l) as i64 - 32_000).abs() <= 2);
    }

    #[test]
    fn free_time_feedback_and_ping_pong() {
        let clock = Clock::STOPPED;
        let mut e = echo(EchoSettings {
            sync: false,
            ms_l: 100.0,
            feedback: 0.5,
            mode: 1,
            ..plain()
        });
        let (l, r) = impulse(&mut e, 20_000, &clock);
        // Ping-pong: the first echo on the left at 4,800, the second on the right at 9,600.
        assert!((peak_at(&l[..7000]) as i64 - 4800).abs() <= 2);
        assert!((peak_at(&r[..12_000]) as i64 - 9600).abs() <= 2);
        assert!(r[4790..4810].iter().all(|v| v.abs() < 1e-3));
        let first = l[4795..4806].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let second = r[9595..9606].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(
            second < first * 0.6 && second > first * 0.3,
            "{first} {second}"
        );
    }

    #[test]
    fn saturated_feedback_stays_bounded_and_ducking_ducks() {
        let clock = Clock::STOPPED;
        let mut e = echo(EchoSettings {
            sync: false,
            ms_l: 30.0,
            feedback: 1.1,
            noise: 1.0,
            wow: 1.0,
            flutter: 1.0,
            reverb: 1.0,
            reverb_loop: true,
            ..plain()
        });
        let mut l = vec![0.0f32; 96_000];
        let mut r = vec![0.0f32; 96_000];
        for (i, v) in l.iter_mut().enumerate().take(4800) {
            *v = (i as f32 * 0.05).sin() * 0.8;
        }
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            e.process(a, b, &clock);
        }
        assert!(l
            .iter()
            .chain(r.iter())
            .all(|v| v.is_finite() && v.abs() < 8.0));
        assert!(
            l[90_000..].iter().any(|v| v.abs() > 0.01),
            "the tape holds the echoes"
        );
        assert_eq!(duck_gain(0.0, 1.0), 1.0);
        assert!((duck_gain(1.0, 1.0) / db_to_gain(-30.0) - 1.0).abs() < 0.01);
        assert_eq!(duck_gain(1.0, 0.001), 1.0);
        assert!(echo_tail(0.5, 1000.0) > 9000 && echo_tail(0.5, 1000.0) < 12_000);
        assert_eq!(echo_tail(1.1, 48_000.0), 60 * 48_000);
    }

    #[test]
    fn settings_read_from_floats() {
        let mut v = [0.0f32; ECHO_FLOATS];
        v[0] = 1.0;
        v[7] = 5.0;
        v[9] = 7.0;
        let s = EchoSettings::from_floats(&v).unwrap();
        assert!(s.on && s.feedback == 1.1 && s.mode == 2 && s.beats_l == 1.0 / 64.0);
        assert!(EchoSettings::from_floats(&v[..10]).is_none());
    }

    #[test]
    fn the_numbers_come_back_as_its_settings() {
        let e = EchoSettings {
            on: true,
            mode: 2,
            feedback: 0.8,
            ..Default::default()
        };
        assert_eq!(EchoSettings::from_floats(&echo_floats(&e)), Some(e));
    }
}
