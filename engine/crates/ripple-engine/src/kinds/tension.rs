//! Tension: a string instrument as a physical model. An exciter (a bow, a hammer or a plectrum)
//! drives a string; a pickup reads the string's motion at one point; a body resonates with it;
//! a damper stops it when the key comes up; other strings beside it can ring in sympathy.
//!
//! The model, from published descriptions (no code copied; see THIRD_PARTY.md):
//! * The string is a digital waveguide (J. O. Smith, *Physical Audio Signal Processing*, CCRMA
//!   2010, "Digital Waveguide Models", and "Bowed Strings"): the string is cut in two at the
//!   point where it is excited, and each part is one delay line holding a wave's round trip
//!   from that point to its end and back (the bridge on one side, the nut or finger on the
//!   other). Reflection at each end inverts the wave; the bridge end carries the string's
//!   losses (a loop gain for how long it rings and a one-pole low pass for how much sooner the
//!   high partials die: D. A. Jaffe and J. O. Smith, "Extensions of the Karplus-Strong
//!   plucked-string algorithm", Computer Music Journal 7(2), 1983) and its stiffness (a chain
//!   of first-order allpasses that make the high partials travel faster, so they sit sharp of
//!   the harmonic series: S. A. Van Duyne and J. O. Smith, "A simplified approach to modeling
//!   dispersion caused by stiffness in strings and plates", ICMC 1994; J. Rauhala and
//!   V. Välimäki, "Tunable dispersion filter design for piano synthesis", IEEE Signal
//!   Processing Letters 13(5), 2006); the nut end's low pass is the termination (a hard nut
//!   reflects everything, a finger absorbs the highs). The lines are read with third-order
//!   Lagrange interpolation so the pitch is exact and can glide (V. Välimäki, *Discrete-time
//!   modeling of acoustic tubes using fractional delay filters*, PhD thesis, Helsinki
//!   University of Technology 1995; T. I. Laakso, V. Välimäki, M. Karjalainen and
//!   U. K. Laine, "Splitting the unit delay", IEEE Signal Processing Magazine 13(1), 1996), and
//!   their lengths leave room for the filters' own phase delay at the fundamental.
//! * The bow is the friction junction of M. E. McIntyre, R. T. Schumacher and J. Woodhouse,
//!   "On the oscillations of musical instruments", JASA 74(5), 1983, in Smith's waveguide form:
//!   the difference between the bow's and the string's velocity sets how much of it the bow
//!   passes on, through a reflection coefficient that is 1 while the bow sticks and falls off
//!   as it slips. The table's shape, `(|slope·Δv| + 0.75)^-4`, with a slope falling as the bow
//!   presses harder, is the one in Perry Cook's and Gary Scavone's Synthesis ToolKit
//!   (`BowTable`, STK licence: MIT-style, https://github.com/thestk/stk/blob/master/LICENSE),
//!   written here from its description.
//! * The hammer is a mass on a nonlinear felt spring, F = K·c^p for a compression c, with p
//!   about 2.5 (A. Chaigne and A. Askenfelt, "Numerical simulations of piano strings", JASA
//!   95(2), 1994; Smith, PASP, "Piano hammer modeling"): it flies at the string, pushes it while
//!   the felt is squeezed, and bounces off on its own.
//! * The plectrum is a stiff spring that drags the string with it until the force reaches what
//!   the plectrum can hold, then slips past and lets go (G. Evangelista and F. Eckerholm,
//!   "Player-instrument interaction models for digital waveguide synthesis of guitar: touch and
//!   collisions", IEEE TASLP 18(4), 2010, in a simpler form).
//! * The force the string feeds the junction is the velocity it injects at the excitation
//!   point, split equally both ways (a string's wave impedance on each side).
//! * The body is a bank of two-pole resonators at the modes of a guitar, a violin, a cello or
//!   a piano soundboard (frequencies from N. H. Fletcher and T. D. Rossing, *The Physics of
//!   Musical Instruments*, 2nd ed., Springer 1998, ch. 9, 10, 12), shared by every voice.
//! * The sympathetic strings are six more plucked-string loops (Karplus-Strong with Jaffe and
//!   Smith's extensions), tuned to open strings, that the played strings drive.
//! * The exciter-resonator split itself, and the idea of offering a bow, a hammer and a
//!   plectrum in front of one string, follow Émilie Gillet's Mutable Instruments Elements and
//!   Rings (MIT licence, https://github.com/pichenettes/eurorack): their structure, not their
//!   code.
//!
//! Each voice owns two delay lines, sized when the instrument is made; nothing is allocated
//! while it plays. Settings arrive whole ([`Tension::set`]); per-note expression (MPE) bends
//! the note, slides the bow along the string and presses it harder.

const FS: f32 = crate::SAMPLE_RATE as f32;
use ripple_device_sdk::{Field, Manifest};
use ripple_dsp::smooth::rescale_pole;
/// How many numbers [`TensionSettings::from_floats`] reads.
pub const TENSION_FLOATS: usize = 31;
/// One delay line's length (a power of two): room for a round trip at the lowest pitch.
const LINE: usize = 2048;
const MASK: usize = LINE - 1;
/// The lowest and highest fundamental a string plays, Hz.
const LOWEST: f32 = 24.0;
const HIGHEST: f32 = 4000.0;
/// The dispersion allpasses per string.
const DISPERSION: usize = 4;
/// The body's modes.
const BODY_MODES: usize = 8;
/// The sympathetic strings and their line length.
const SYMPATHETIC: usize = 6;
const SYM_LINE: usize = 2048;
/// Frames between retunes (vibrato, bends, the damper's glide).
const STEP: usize = 32;
/// The semitones the pitch wheel bends each way.
pub const WHEEL_RANGE: f32 = 2.0;
/// The furthest a note's own bend reaches, semitones (MPE's default range).
pub const NOTE_BEND_RANGE: f32 = 48.0;

/// What drives the string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Exciter {
    #[default]
    Bow,
    Hammer,
    Plectrum,
}

impl Exciter {
    pub const ALL: [Exciter; 3] = [Exciter::Bow, Exciter::Hammer, Exciter::Plectrum];
    pub fn from_index(i: u32) -> Self {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }

    /// The pickup's output level for this exciter: one C3 at velocity 100 with the default
    /// settings (-6 dB) peaks near the synth's 0.19 on a track, and a four-note chord stays
    /// under full scale even before the track's centre pan (M20 referee bug 1: one note
    /// peaked at 2.5, a chord at 6.2). The bow sits lowest: its low chords add up most.
    /// Measured per exciter (`tests::a_note_at_the_defaults_is_as_loud_as_the_synths`, and
    /// `app/web/lite/instruments.test.mjs` on a track).
    pub const fn level(self) -> f32 {
        match self {
            Exciter::Bow => 0.085,
            Exciter::Hammer => 0.2,
            Exciter::Plectrum => 0.33,
        }
    }
}

/// The resonating body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BodyKind {
    Off,
    #[default]
    Guitar,
    Violin,
    Cello,
    Piano,
}

impl BodyKind {
    pub const ALL: [BodyKind; 5] = [
        BodyKind::Off,
        BodyKind::Guitar,
        BodyKind::Violin,
        BodyKind::Cello,
        BodyKind::Piano,
    ];
    pub fn from_index(i: u32) -> Self {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }

    /// The body's modes: frequency (Hz) and relative level. Approximate published figures
    /// (Fletcher and Rossing, ch. 9: the guitar's air mode near 100 Hz and top-plate modes
    /// above; ch. 10: the violin's A0 near 275 Hz, its corpus modes and the bridge hill near
    /// 2.5 kHz; the cello a little over an octave lower; ch. 12: a soundboard's dense low modes).
    fn modes(self) -> [(f32, f32); BODY_MODES] {
        match self {
            BodyKind::Off | BodyKind::Guitar => [
                (98.0, 1.0),
                (204.0, 0.9),
                (284.0, 0.5),
                (398.0, 0.6),
                (512.0, 0.4),
                (680.0, 0.35),
                (950.0, 0.25),
                (1400.0, 0.2),
            ],
            BodyKind::Violin => [
                (275.0, 0.8),
                (405.0, 0.6),
                (460.0, 1.0),
                (530.0, 0.9),
                (700.0, 0.5),
                (1100.0, 0.4),
                (2500.0, 0.7),
                (3200.0, 0.4),
            ],
            BodyKind::Cello => [
                (102.0, 0.9),
                (170.0, 0.6),
                (195.0, 1.0),
                (225.0, 0.8),
                (300.0, 0.5),
                (470.0, 0.4),
                (1050.0, 0.5),
                (1400.0, 0.3),
            ],
            BodyKind::Piano => [
                (55.0, 0.7),
                (110.0, 0.9),
                (180.0, 1.0),
                (260.0, 0.8),
                (350.0, 0.7),
                (510.0, 0.5),
                (760.0, 0.4),
                (1100.0, 0.3),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TensionSettings {
    pub exciter: Exciter,
    /// Where the string is excited, 0..1 (near the bridge to its middle).
    pub position: f32,
    /// How much the key's velocity moves the exciter, 0..1.
    pub velocity: f32,
    /// The bow: how hard it presses, how fast it moves, how long it takes to get going (0..1).
    pub bow_pressure: f32,
    pub bow_speed: f32,
    pub bow_attack: f32,
    /// The hammer: its mass and its felt's stiffness, 0..1.
    pub hammer_mass: f32,
    pub hammer_stiffness: f32,
    /// The plectrum: how far it reaches into the string (how hard it holds) and its stiffness.
    pub pick_protrusion: f32,
    pub pick_stiffness: f32,
    /// The string: how long it rings, how much sooner its highs die, how stiff it is (sharp
    /// overtones), how soft its far end is; all 0..1.
    pub decay: f32,
    pub damping: f32,
    pub inharmonic: f32,
    pub termination: f32,
    /// Octaves (-3..3) and cents (-100..100).
    pub octave: f32,
    pub fine: f32,
    /// Where the pickup reads the string, 0..1 from the bridge.
    pub pickup: f32,
    /// How fast the damper stops a let-go note (0: no damper, it rings out) and how much of
    /// the highs it takes first.
    pub damper: f32,
    pub damper_tone: f32,
    pub body: BodyKind,
    /// The body's size (0.5 as built; bigger is lower), how long it rings and how much of it.
    pub body_size: f32,
    pub body_decay: f32,
    pub body_mix: f32,
    /// Vibrato: Hz (0..12), cents (0..100), seconds before it fades in (0..2).
    pub vib_rate: f32,
    pub vib_depth: f32,
    pub vib_delay: f32,
    /// Sympathetic strings: how much, and their tuning (0: guitar's open strings, 1: fifths).
    pub sympathetic: f32,
    pub sym_tuning: u32,
    /// How far a note's own pressure presses the bow and its slide moves the bow, 0..1.
    pub mpe_pressure: f32,
    pub mpe_slide: f32,
    pub gain_db: f32,
}

impl Default for TensionSettings {
    fn default() -> Self {
        Self {
            exciter: Exciter::Bow,
            position: 0.2,
            velocity: 0.6,
            bow_pressure: 0.5,
            bow_speed: 0.5,
            bow_attack: 0.3,
            hammer_mass: 0.4,
            hammer_stiffness: 0.5,
            pick_protrusion: 0.5,
            pick_stiffness: 0.5,
            decay: 0.5,
            damping: 0.4,
            inharmonic: 0.1,
            termination: 0.6,
            octave: 0.0,
            fine: 0.0,
            pickup: 0.3,
            damper: 0.5,
            damper_tone: 0.5,
            body: BodyKind::Guitar,
            body_size: 0.5,
            body_decay: 0.4,
            body_mix: 0.4,
            vib_rate: 5.0,
            vib_depth: 0.0,
            vib_delay: 0.3,
            sympathetic: 0.0,
            sym_tuning: 0,
            mpe_pressure: 0.7,
            mpe_slide: 0.5,
            gain_db: -6.0,
        }
    }
}

impl TensionSettings {
    /// exciter, position, velocity, bow pressure, speed, attack, hammer mass, stiffness, pick
    /// protrusion, stiffness, decay, damping, inharmonic, termination, octave, fine, pickup,
    /// damper, damper tone, body, size, decay, mix, vibrato rate, depth, delay, sympathetic,
    /// tuning, MPE pressure, MPE slide, gain (dB).
    pub fn to_floats(&self) -> [f32; TENSION_FLOATS] {
        [
            self.exciter as u32 as f32,
            self.position,
            self.velocity,
            self.bow_pressure,
            self.bow_speed,
            self.bow_attack,
            self.hammer_mass,
            self.hammer_stiffness,
            self.pick_protrusion,
            self.pick_stiffness,
            self.decay,
            self.damping,
            self.inharmonic,
            self.termination,
            self.octave,
            self.fine,
            self.pickup,
            self.damper,
            self.damper_tone,
            self.body as u32 as f32,
            self.body_size,
            self.body_decay,
            self.body_mix,
            self.vib_rate,
            self.vib_depth,
            self.vib_delay,
            self.sympathetic,
            self.sym_tuning as f32,
            self.mpe_pressure,
            self.mpe_slide,
            self.gain_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> TensionSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        let d = TensionSettings::default();
        // Missing numbers (an older song) keep their defaults.
        let or = |i: usize, x: f32| if i < v.len() { at(i) } else { x };
        TensionSettings {
            exciter: Exciter::from_index(at(0).max(0.0) as u32),
            position: u(1),
            velocity: u(2),
            bow_pressure: u(3),
            bow_speed: u(4),
            bow_attack: u(5),
            hammer_mass: u(6),
            hammer_stiffness: u(7),
            pick_protrusion: u(8),
            pick_stiffness: u(9),
            decay: u(10),
            damping: u(11),
            inharmonic: u(12),
            termination: u(13),
            octave: at(14).round().clamp(-3.0, 3.0),
            fine: at(15).clamp(-100.0, 100.0),
            pickup: u(16),
            damper: u(17),
            damper_tone: u(18),
            body: BodyKind::from_index(at(19).max(0.0) as u32),
            body_size: u(20),
            body_decay: u(21),
            body_mix: u(22),
            vib_rate: or(23, d.vib_rate).clamp(0.0, 12.0),
            vib_depth: at(24).clamp(0.0, 100.0),
            vib_delay: or(25, d.vib_delay).clamp(0.0, 2.0),
            sympathetic: u(26),
            sym_tuning: (at(27).max(0.0) as u32).min(1),
            mpe_pressure: or(28, d.mpe_pressure).clamp(0.0, 1.0),
            mpe_slide: or(29, d.mpe_slide).clamp(0.0, 1.0),
            gain_db: or(30, d.gain_db).clamp(-60.0, 12.0),
        }
    }

    /// The string's T60 at its fundamental for a note, seconds: longer low down.
    pub fn t60(&self, note: f32) -> f32 {
        let base = 0.15 + 19.85 * self.decay * self.decay;
        (base * (-(note - 57.0) / 30.0).exp2()).clamp(0.05, 60.0)
    }

    /// Where the exciter sits for a slide of 0..1 (MPE), as a fraction of the string from the
    /// bridge (0.02..0.5).
    pub fn excite_at(&self, slide: f32) -> f32 {
        let p = self.position + self.mpe_slide * slide * (1.0 - self.position);
        0.02 + 0.48 * p.clamp(0.0, 1.0)
    }
}

// ---- Small pure pieces (tested below) ----

/// The friction junction's reflection coefficient for a velocity difference `dv` (bow minus
/// string) and slope: 1 while the bow sticks, falling as it slips.
#[inline]
pub fn bow_table(dv: f32, slope: f32) -> f32 {
    let t = (dv * slope).abs() + 0.75;
    let t2 = t * t;
    (1.0 / (t2 * t2)).clamp(0.01, 1.0)
}

/// Third-order Lagrange interpolation weights for a fractional position `f` (0..1) between the
/// second and third of four points.
#[inline]
pub fn lagrange3(f: f32) -> [f32; 4] {
    let fm1 = f - 1.0;
    let fm2 = f - 2.0;
    let fp1 = f + 1.0;
    [
        -f * fm1 * fm2 / 6.0,
        fp1 * fm1 * fm2 / 2.0,
        -fp1 * f * fm2 / 2.0,
        fp1 * f * fm1 / 6.0,
    ]
}

/// The phase delay (samples) at `w` (radians per sample) of the one-pole low pass
/// `y = (1-p)x + p·y[-1]`.
pub fn lowpass_delay(p: f32, w: f32) -> f32 {
    if p == 0.0 {
        return 0.0;
    }
    (p * w.sin()).atan2(1.0 - p * w.cos()) / w
}

/// The magnitude at `w` of the same low pass.
pub fn lowpass_gain(p: f32, w: f32) -> f32 {
    let re = 1.0 - p * w.cos();
    let im = p * w.sin();
    (1.0 - p) / (re * re + im * im).sqrt()
}

/// The phase delay (samples) at `w` of the first-order allpass `(a + z⁻¹)/(1 + a·z⁻¹)`.
pub fn allpass_delay(a: f32, w: f32) -> f32 {
    // arg(a + e^{-jw}) - arg(1 + a e^{-jw}); the phase delay is minus that over w.
    let num = (-w.sin()).atan2(a + w.cos());
    let den = (-a * w.sin()).atan2(1.0 + a * w.cos());
    -(num - den) / w
}

/// The dispersion allpass coefficient for a stiffness 0..1 at a loop of `period` samples: as
/// stiff as asked, but never using more than a third of the loop.
pub fn dispersion_coef(inharmonic: f32, period: f32, w: f32) -> f32 {
    let want = -0.95 * inharmonic.clamp(0.0, 1.0).powf(0.25);
    // A section delays DC by (1-a)/(1+a) (more than any other frequency): the stiffest
    // coefficient whose chain fits.
    let d = (period / (3.0 * DISPERSION as f32)).max(1.0);
    let _ = w;
    want.max((1.0 - d) / (1.0 + d))
}

/// A two-pole resonator at `freq` ringing `t60` seconds: `(2R cos ω, R², noise-normalised gain)`.
pub fn resonator(freq: f32, t60: f32) -> (f32, f32, f32) {
    resonator_at(freq, t60, FS)
}

/// [`resonator`] at the sample rate `fs`.
pub fn resonator_at(freq: f32, t60: f32, fs: f32) -> (f32, f32, f32) {
    let w = std::f32::consts::TAU * freq / fs;
    let r = (10f32).powf(-3.0 / (t60.max(1e-3) * fs));
    let gain = (2.0 * (1.0 - r * r)).sqrt() * w.sin();
    (2.0 * r * w.cos(), r * r, gain)
}

#[inline]
fn note_hz(note: f32) -> f32 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

#[inline]
fn flush(x: &mut f32) {
    if !x.is_finite() || x.abs() < 1e-20 {
        *x = 0.0;
    }
}

/// Reads `buf` (a ring whose next write is at `w`) `d` frames back (d ≥ 2), interpolated.
#[inline(always)]
fn read(buf: &[f32], w: usize, d: f32) -> f32 {
    let i = d as usize;
    let h = lagrange3(d - i as f32);
    let at = |k: usize| buf[(w.wrapping_sub(k)) & MASK];
    h[0] * at(i - 1) + h[1] * at(i) + h[2] * at(i + 1) + h[3] * at(i + 2)
}

/// Reads `d` frames back with linear interpolation (d ≥ 1).
#[inline(always)]
fn read_linear(buf: &[f32], w: usize, d: f32, mask: usize) -> f32 {
    let i = d as usize;
    let f = d - i as f32;
    let a = buf[w.wrapping_sub(i) & mask];
    let b = buf[w.wrapping_sub(i + 1) & mask];
    a + (b - a) * f
}

/// One note's expression (MPE): semitones, 0..1, 0..1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NoteExpr {
    pub bend: f32,
    pub slide: f32,
    pub pressure: f32,
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    /// The MPE channel it was played on, plus one (0: none); with `note`, which note it is.
    ch: u8,
    gate: bool,
    pedal: bool,
    age: u64,
    velocity: f32,
    x: NoteExpr,
    /// Frames since the note began (for the vibrato's delay).
    time: u32,
    /// The two lines' next writes and lengths (frames, round trips) now and where they glide.
    w: usize,
    neck: f32,
    bridge: f32,
    /// Loop gain per round trip (as a per-sample product is not needed: one bridge reflection
    /// per round trip), the low passes' poles, the dispersion coefficient.
    g: f32,
    g_to: f32,
    p: f32,
    p_to: f32,
    q: f32,
    a: f32,
    /// Filter states: bridge low pass, nut low pass, allpasses (x1, y1), DC blocker.
    lp: f32,
    nut: f32,
    ap: [[f32; 2]; DISPERSION],
    dc: [f32; 2],
    /// The exciter: bow envelope (0..1) and its target; hammer position and velocity; string
    /// displacement at the junction; plectrum position, its hold; whether it still touches.
    bow: f32,
    bow_to: f32,
    yh: f32,
    vh: f32,
    ys: f32,
    yp: f32,
    hold: f32,
    touching: bool,
    contact: u32,
    /// The plectrum tip's softness: a low pass on what it injects (coefficient, state).
    tip_c: f32,
    tip: f32,
    /// Peak of the last block, and frames it rings on at least.
    level: f32,
    quiet: u32,
}

impl Voice {
    const IDLE: Voice = Voice {
        note: 0,
        ch: 0,
        gate: false,
        pedal: false,
        age: 0,
        velocity: 0.0,
        x: NoteExpr {
            bend: 0.0,
            slide: 0.0,
            pressure: 0.0,
        },
        time: 0,
        w: 0,
        neck: 2.0,
        bridge: 2.0,
        g: 0.0,
        g_to: 0.0,
        p: 0.0,
        p_to: 0.0,
        q: 0.0,
        a: 0.0,
        lp: 0.0,
        nut: 0.0,
        ap: [[0.0; 2]; DISPERSION],
        dc: [0.0; 2],
        bow: 0.0,
        bow_to: 0.0,
        yh: 0.0,
        vh: 0.0,
        ys: 0.0,
        yp: 0.0,
        hold: 0.0,
        touching: false,
        contact: 0,
        tip_c: 1.0,
        tip: 0.0,
        level: 0.0,
        quiet: 0,
    };

    fn active(&self) -> bool {
        self.level > 0.0
    }
}

/// A sympathetic string: one Karplus-Strong loop.
#[derive(Debug, Clone, Copy, Default)]
struct SymString {
    len: f32,
    g: f32,
    lp: f32,
    w: usize,
}

/// The tunings of the sympathetic strings (MIDI notes).
const SYM_TUNINGS: [[f32; SYMPATHETIC]; 2] = [
    [40.0, 45.0, 50.0, 55.0, 59.0, 64.0],
    [36.0, 43.0, 50.0, 57.0, 64.0, 71.0],
];

#[derive(Debug, Clone)]
pub struct Tension {
    s: TensionSettings,
    gain: f32,
    voices: Box<[Voice]>,
    /// Each voice's two lines, `2·LINE` floats per voice: neck, then bridge.
    lines: Box<[f32]>,
    clock: u64,
    /// The channel of the note being played or moved now (MPE, plus one; 0: none), set
    /// around each call ([`crate::instrument::Instrument::set_channel`]).
    pub(crate) ch: u8,
    /// The pitch wheel (semitones), the mod wheel (0..1), the sustain pedal.
    wheel: f32,
    modwheel: f32,
    sustain: bool,
    /// Vibrato phase (cycles), shared so voices sway together as one player's hand would.
    vib_phase: f32,
    /// The body: per mode, recursion, gain, the two sides' weights, state.
    bc1: [f32; BODY_MODES],
    bc2: [f32; BODY_MODES],
    bb: [f32; BODY_MODES],
    bl: [f32; BODY_MODES],
    br: [f32; BODY_MODES],
    by1: [f32; BODY_MODES],
    by2: [f32; BODY_MODES],
    body_on: bool,
    /// Sympathetic strings and their lines.
    sym: [SymString; SYMPATHETIC],
    sym_lines: Box<[f32]>,
    /// The body's and the sympathetic strings' tails: frames they ring on after the last voice.
    tail: u32,
    /// Scratch for one block's dry sum (sized up front).
    dry: Box<[f32]>,
    fs: f32,
}

/// The most voices an instrument plays (a physical model's polyphony).
pub const MAX_VOICES: usize = 12;

/// The largest block [`Tension::process`] takes at once (longer ones are cut up).
pub const MAX_BLOCK: usize = 256;

impl Default for Tension {
    fn default() -> Self {
        Self::new(8)
    }
}

impl Tension {
    /// Made with at most [`MAX_VOICES`] voices (each string's lines are 16 KB).
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// [`Tension::new`] at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let n = voices.clamp(1, MAX_VOICES);
        let mut t = Self {
            s: TensionSettings::default(),
            gain: 0.0,
            voices: vec![Voice::IDLE; n].into_boxed_slice(),
            lines: vec![0.0; n * 2 * LINE].into_boxed_slice(),
            clock: 0,
            ch: 0,
            wheel: 0.0,
            modwheel: 0.0,
            sustain: false,
            vib_phase: 0.0,
            bc1: [0.0; BODY_MODES],
            bc2: [0.0; BODY_MODES],
            bb: [0.0; BODY_MODES],
            bl: [0.0; BODY_MODES],
            br: [0.0; BODY_MODES],
            by1: [0.0; BODY_MODES],
            by2: [0.0; BODY_MODES],
            body_on: false,
            sym: [SymString::default(); SYMPATHETIC],
            sym_lines: vec![0.0; SYMPATHETIC * SYM_LINE].into_boxed_slice(),
            tail: 0,
            dry: vec![0.0; MAX_BLOCK].into_boxed_slice(),
            fs,
        };
        t.set(&TensionSettings::default());
        t
    }

    /// New settings: the body and the sympathetic strings are worked out here, the strings
    /// at their next retune.
    pub fn set(&mut self, s: &TensionSettings) {
        let body_changed = s.body != self.s.body
            || s.body_size != self.s.body_size
            || s.body_decay != self.s.body_decay;
        self.s = *s;
        self.gain = (10f32).powf(s.gain_db / 20.0);
        self.body_on = s.body != BodyKind::Off && s.body_mix > 0.0;
        let scale = (2.0 * (0.5 - s.body_size)).exp2();
        let t60 = 0.03 + 0.5 * s.body_decay * s.body_decay;
        for (k, &(f, level)) in s.body.modes().iter().enumerate() {
            let f = (f * scale).min(0.45 * self.fs);
            // Higher modes ring a little shorter.
            let (c1, c2, g) = resonator_at(f, t60 * (1.0 - 0.05 * k as f32), self.fs);
            self.bc1[k] = c1;
            self.bc2[k] = c2;
            self.bb[k] = g * level;
            // Two listening points on the body: alternate the higher modes' signs for width.
            self.bl[k] = 1.0;
            self.br[k] = if k % 2 == 0 { 1.0 } else { -0.7 };
        }
        if body_changed {
            self.by1 = [0.0; BODY_MODES];
            self.by2 = [0.0; BODY_MODES];
        }
        let tuning = SYM_TUNINGS[s.sym_tuning.min(1) as usize];
        for (k, st) in self.sym.iter_mut().enumerate() {
            let f = note_hz(tuning[k]);
            let damp = 0.3;
            let w = std::f32::consts::TAU * f / self.fs;
            st.len = (self.fs / f - lowpass_delay(damp, w)).clamp(2.0, (SYM_LINE - 4) as f32);
            st.g = (10f32).powf(-3.0 / (4.0 * f)) / lowpass_gain(damp, w);
        }
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.time = v.time.min(u32::MAX / 2);
        }
    }

    pub fn settings(&self) -> &TensionSettings {
        &self.s
    }

    pub fn active(&self) -> bool {
        self.tail > 0 || self.voices.iter().any(Voice::active)
    }

    /// The pitch wheel, -1..1 (±[`WHEEL_RANGE`] semitones).
    pub fn pitch_wheel(&mut self, value: f32) {
        self.wheel = value.clamp(-1.0, 1.0) * WHEEL_RANGE;
    }

    /// The mod wheel, 0..1: deepens the vibrato (to 50 cents more).
    pub fn mod_wheel(&mut self, value: f32) {
        self.modwheel = value.clamp(0.0, 1.0);
    }

    /// The sustain pedal: when it comes up, the notes it held are let go.
    pub fn sustain(&mut self, down: bool) {
        let was = self.sustain;
        self.sustain = down;
        if was && !down {
            for v in self.voices.iter_mut().filter(|v| v.gate && v.pedal) {
                Self::release(v);
            }
        }
    }

    /// A note's own expression (MPE): bend (semitones), slide (0..1), pressure (0..1).
    pub fn note_expression(&mut self, note: u8, x: NoteExpr) {
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.active() && v.note == note && v.ch == self.ch)
        {
            v.x = NoteExpr {
                bend: x.bend.clamp(-NOTE_BEND_RANGE, NOTE_BEND_RANGE),
                slide: x.slide.clamp(0.0, 1.0),
                pressure: x.pressure.clamp(0.0, 1.0),
            };
        }
    }

    /// One part of a note's expression; `which` is 0 bend, 1 slide, 2 pressure.
    pub fn note_expression_part(&mut self, note: u8, which: u8, value: f32) {
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.active() && v.note == note && v.ch == self.ch)
        {
            match which {
                0 => v.x.bend = value.clamp(-NOTE_BEND_RANGE, NOTE_BEND_RANGE),
                1 => v.x.slide = value.clamp(0.0, 1.0),
                _ => v.x.pressure = value.clamp(0.0, 1.0),
            }
        }
    }

    /// The voice to play a note on: the same note ringing, a free one, the quietest let go,
    /// or the oldest.
    fn pick(&self, note: u8) -> usize {
        let vs = &self.voices;
        let n = vs.len();
        (0..n)
            .find(|&i| vs[i].active() && vs[i].note == note && vs[i].ch == self.ch)
            .or_else(|| (0..n).find(|&i| !vs[i].active()))
            .or_else(|| {
                (0..n)
                    .filter(|&i| !vs[i].gate)
                    .min_by(|&a, &b| vs[a].level.total_cmp(&vs[b].level))
            })
            .unwrap_or_else(|| (0..n).min_by_key(|&i| vs[i].age).unwrap_or(0))
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        let i = self.pick(note);
        self.clock += 1;
        let s = self.s;
        let vel = velocity.clamp(0.0, 1.0);
        let keep = self.voices[i].active() && self.voices[i].note == note && self.voices[i].ch == self.ch;
        if !keep {
            self.voices[i] = Voice::IDLE;
            self.lines[i * 2 * LINE..(i + 1) * 2 * LINE].fill(0.0);
        }
        let v = &mut self.voices[i];
        v.note = note;
        v.ch = self.ch;
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.velocity = vel;
        v.time = 0;
        if !keep {
            v.x = NoteExpr::default();
        }
        // How hard: the key's velocity scaled by how much it counts.
        let amt = 1.0 - s.velocity + s.velocity * vel;
        v.contact = 0;
        match s.exciter {
            Exciter::Bow => {
                v.bow_to = amt;
                v.touching = false;
            }
            Exciter::Hammer => {
                v.bow_to = 0.0;
                v.bow = 0.0;
                v.yh = v.ys;
                v.vh = 0.3 * amt;
                v.touching = true;
            }
            Exciter::Plectrum => {
                v.bow_to = 0.0;
                v.bow = 0.0;
                v.yp = v.ys;
                // The force it holds before it slips, and how fast it moves through the string.
                v.hold = (0.05 + 0.5 * s.pick_protrusion) * (0.3 + 0.7 * amt);
                v.vh = 0.004 + 0.03 * amt;
                // A harder, stiffer pick lets go more sharply (300 Hz to 12 kHz).
                let fc = 300.0 * (40.0f32).powf(0.5 * amt + 0.5 * s.pick_stiffness);
                v.tip_c = 1.0 - (-std::f32::consts::TAU * fc.min(0.4 * self.fs) / self.fs).exp();
                v.tip = 0.0;
                v.touching = true;
            }
        }
        Self::retune(&s, v, self.wheel, 0.0, self.fs);
        v.g = v.g_to;
        v.p = v.p_to;
        v.level = 1.0;
        v.quiet = (0.1 * self.fs) as u32;
    }

    /// The key comes up: the bow lifts; the damper comes down at the next retune.
    fn release(v: &mut Voice) {
        v.gate = false;
        v.pedal = false;
        v.bow_to = 0.0;
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.sustain;
        for v in self.voices.iter_mut() {
            if v.gate && v.note == note && v.ch == self.ch {
                if held {
                    v.pedal = true;
                } else {
                    Self::release(v);
                }
            }
        }
    }

    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active() && v.gate) {
            Self::release(v);
        }
    }

    /// Silences everything at once (a transport stop with no tails).
    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            *v = Voice::IDLE;
        }
        self.lines.fill(0.0);
        self.sym_lines.fill(0.0);
        self.by1 = [0.0; BODY_MODES];
        self.by2 = [0.0; BODY_MODES];
        for st in self.sym.iter_mut() {
            st.lp = 0.0;
        }
        self.tail = 0;
    }

    /// The pitch (semitones) a voice plays now, before vibrato.
    fn pitch(s: &TensionSettings, v: &Voice, wheel: f32) -> f32 {
        v.note as f32 + 12.0 * s.octave + s.fine / 100.0 + wheel + v.x.bend
    }

    /// Works out a voice's lengths and losses for its pitch now (`sway` semitones of vibrato).
    fn retune(s: &TensionSettings, v: &mut Voice, wheel: f32, sway: f32, fs: f32) {
        let note = Self::pitch(s, v, wheel) + sway;
        let f = note_hz(note).clamp(LOWEST, HIGHEST);
        let period = fs / f;
        let w = std::f32::consts::TAU * f / fs;
        let released = !v.gate && !v.pedal;
        let damped = released && s.damper > 0.0;
        // The bridge's low pass: stronger when damped.
        let p = 0.85 * s.damping * s.damping
            + if damped {
                0.5 * s.damper_tone * (1.0 - 0.85 * s.damping * s.damping)
            } else {
                0.0
            };
        let q = 0.6 * (1.0 - s.termination);
        let a = dispersion_coef(s.inharmonic, period, w);
        let filters =
            lowpass_delay(p, w) + lowpass_delay(q, w) + DISPERSION as f32 * allpass_delay(a, w);
        let rest = (period - filters).max(4.0);
        let beta = s.excite_at(v.x.slide);
        let bridge = (rest * beta).clamp(2.0, (LINE - 4) as f32);
        let neck = (rest - bridge).clamp(2.0, (LINE - 4) as f32);
        let mut t60 = s.t60(note);
        if damped {
            t60 = t60.min(0.02 + 1.5 * (1.0 - s.damper) * (1.0 - s.damper));
        }
        let g = (10f32).powf(-3.0 / (t60 * f)) / (lowpass_gain(p, w) * lowpass_gain(q, w));
        v.g_to = g.min(0.99995);
        v.p_to = p;
        v.q = q;
        v.a = a;
        // The caller glides from the lengths before to these across its step.
        v.neck = neck;
        v.bridge = bridge;
    }

    /// Adds the instrument into `left`/`right`. Returns whether it sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let mut at = 0;
        while at < n {
            let end = (at + MAX_BLOCK).min(n);
            self.block(&mut left[at..end], &mut right[at..end]);
            at = end;
        }
        true
    }

    fn block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len();
        let s = self.s;
        let fs = self.fs;
        // Per-frame constants tuned at the standard rate, as the same times at this one.
        let relax = rescale_pole(0.9995, fs);
        let dc_pole = rescale_pole(0.995, fs);
        let dry = &mut self.dry[..n];
        dry.fill(0.0);
        let mut any = false;
        let vib_rate = s.vib_rate / fs;
        let vib_depth = s.vib_depth / 100.0 + 0.5 * self.modwheel;
        let delay = (s.vib_delay * fs) as u32;
        let fade = (0.3 * fs).max(1.0);
        // Pickup position (fraction of the string from the bridge).
        let pick = 0.01 + 0.98 * s.pickup;
        let attack = (0.002 + 1.0 * s.bow_attack * s.bow_attack) * fs;
        let bow_up = 1.0 / attack;
        let bow_down = 1.0 / (0.03 * fs);
        // Felt stiffness and hammer mass in the string's units (its wave impedance is 1 each
        // way, so a heavy hammer is tens to hundreds of samples' worth of string).
        let hammer_k = 0.001 * (1000.0f32).powf(s.hammer_stiffness);
        let hammer_m = 20.0 * (15.0f32).powf(s.hammer_mass);
        let pick_k = 0.1 + 0.8 * s.pick_stiffness;
        let level = s.exciter.level();
        let phase0 = self.vib_phase;
        for (vi, v) in self.voices.iter_mut().enumerate() {
            if !v.active() {
                continue;
            }
            any = true;
            let base = vi * 2 * LINE;
            let (neck_buf, bridge_buf) = self.lines[base..base + 2 * LINE].split_at_mut(LINE);
            let mut loud = 0.0f32;
            let mut i = 0;
            let mut phase = phase0;
            while i < n {
                let end = (i + STEP).min(n);
                // The vibrato fades in after its delay.
                let sway = if vib_depth > 0.0 && v.time > delay {
                    let ramp = ((v.time - delay) as f32 / fade).min(1.0);
                    vib_depth * ramp * (std::f32::consts::TAU * phase).sin()
                } else {
                    0.0
                };
                let (neck0, bridge0) = (v.neck, v.bridge);
                Self::retune(&s, v, self.wheel, sway, fs);
                let steps = (end - i) as f32;
                let dn = (v.neck - neck0) / steps;
                let db = (v.bridge - bridge0) / steps;
                let (mut neck, mut bridge) = (neck0, bridge0);
                // The damper and the losses glide over the step.
                let dg = (v.g_to - v.g) / steps;
                let dp = (v.p_to - v.p) / steps;
                // Bow pressure (with the note's own pressure) sets the friction's slope.
                let press = (s.bow_pressure + s.mpe_pressure * v.x.pressure).clamp(0.0, 1.0);
                let slope = 5.0 - 4.0 * press;
                let bow_speed =
                    (0.03 + 0.25 * s.bow_speed) * (1.0 + 0.5 * s.mpe_pressure * v.x.pressure);
                let (q, a) = (v.q, v.a);
                for d in dry[i..end].iter_mut() {
                    neck += dn;
                    bridge += db;
                    v.g += dg;
                    v.p += dp;
                    let w = v.w;
                    let from_nut = read(neck_buf, w, neck);
                    let from_bridge = read(bridge_buf, w, bridge);
                    // The nut: a low pass (the termination) and an inversion.
                    v.nut += (1.0 - q) * (from_nut - v.nut);
                    let nut_ref = -v.nut;
                    // The bridge: losses, stiffness, inversion.
                    v.lp += (1.0 - v.p) * (from_bridge - v.lp);
                    let mut x = v.lp;
                    for st in v.ap.iter_mut() {
                        let y = a * x + st[0] - a * st[1];
                        st[0] = x;
                        st[1] = y;
                        x = y;
                    }
                    let bridge_ref = -v.g * x;
                    let incoming = nut_ref + bridge_ref;
                    // What the exciter injects at the junction.
                    let inject = match s.exciter {
                        Exciter::Bow => {
                            if v.bow < v.bow_to {
                                v.bow = (v.bow + bow_up).min(v.bow_to);
                            } else if v.bow > v.bow_to {
                                v.bow = (v.bow - bow_down).max(v.bow_to);
                            }
                            if v.bow > 0.0 {
                                let dv = v.bow * bow_speed - incoming;
                                dv * bow_table(dv, slope)
                            } else {
                                0.0
                            }
                        }
                        Exciter::Hammer => {
                            if v.touching {
                                let c = v.yh - v.ys;
                                let f = if c > 0.0 {
                                    hammer_k * c * c * c.sqrt()
                                } else {
                                    0.0
                                }
                                .min(2.0);
                                v.vh -= f / hammer_m;
                                v.yh += v.vh;
                                v.contact += 1;
                                // Bounced off and well clear: the hammer is done.
                                if v.contact > 64 && c < 0.0 && v.vh < 0.0 {
                                    v.touching = false;
                                }
                                if v.contact > (0.05 * fs) as u32 {
                                    v.touching = false;
                                }
                                0.5 * f
                            } else {
                                0.0
                            }
                        }
                        Exciter::Plectrum => {
                            let f = if v.touching {
                                v.yp += v.vh;
                                let f = pick_k * (v.yp - v.ys);
                                v.contact += 1;
                                if f >= v.hold || v.contact > (0.1 * fs) as u32 {
                                    // It slips past: let go.
                                    v.touching = false;
                                    0.0
                                } else {
                                    0.5 * f
                                }
                            } else {
                                0.0
                            };
                            v.tip += v.tip_c * (f - v.tip);
                            v.tip
                        }
                    };
                    let vel = incoming + inject;
                    v.ys += vel;
                    // The string's displacement at the junction relaxes (its far ends hold it).
                    v.ys *= relax;
                    neck_buf[w & MASK] = bridge_ref + inject;
                    bridge_buf[w & MASK] = nut_ref + inject;
                    v.w = w.wrapping_add(1);
                    // The pickup: the string's velocity at its point (both waves there).
                    let total = 0.5 * (neck + bridge);
                    let xs = pick * total;
                    let half_b = 0.5 * bridge;
                    let out = if xs < half_b {
                        let p = (half_b - xs).max(1.0);
                        read_linear(bridge_buf, v.w, p, MASK)
                            - read_linear(bridge_buf, v.w, (bridge - p).max(1.0), MASK)
                    } else {
                        let p = (xs - half_b).max(1.0);
                        read_linear(neck_buf, v.w, p, MASK)
                            - read_linear(neck_buf, v.w, (neck - p).max(1.0), MASK)
                    };
                    // DC blocker.
                    let y = out - v.dc[0] + dc_pole * v.dc[1];
                    v.dc[0] = out;
                    v.dc[1] = y;
                    let o = y * level;
                    *d += o;
                    loud = loud.max(o.abs());
                }
                v.neck = neck;
                v.bridge = bridge;
                v.g = v.g_to;
                v.p = v.p_to;
                v.time = v.time.saturating_add((end - i) as u32);
                phase += (end - i) as f32 * vib_rate;
                phase -= phase.floor();
                i = end;
            }
            flush(&mut v.lp);
            flush(&mut v.nut);
            flush(&mut v.ys);
            flush(&mut v.tip);
            for st in v.ap.iter_mut() {
                flush(&mut st[0]);
                flush(&mut st[1]);
            }
            flush(&mut v.dc[0]);
            flush(&mut v.dc[1]);
            v.quiet = v.quiet.saturating_sub(n as u32);
            v.level = loud;
            let ringing = v.gate || v.pedal || v.bow > 0.0 || v.touching;
            if !loud.is_finite() {
                *v = Voice::IDLE;
                neck_buf.fill(0.0);
                bridge_buf.fill(0.0);
            } else if !ringing && v.quiet == 0 && loud < 1e-5 {
                *v = Voice::IDLE;
            } else if v.level == 0.0 {
                // Still held but silent this block (a slow bow): keep it alive.
                v.level = 1e-9;
            }
        }
        self.vib_phase = (phase0 + n as f32 * vib_rate).fract();
        if any {
            self.tail = (1.5 * fs) as u32;
        }
        // Sympathetic strings, driven by the played ones.
        let amount = s.sympathetic;
        if amount > 0.0 {
            let drive = 0.02 * amount;
            for (k, st) in self.sym.iter_mut().enumerate() {
                let buf = &mut self.sym_lines[k * SYM_LINE..(k + 1) * SYM_LINE];
                let pan = (k % 2) as f32;
                for d in dry.iter_mut() {
                    let x = read_linear(buf, st.w, st.len, SYM_LINE - 1);
                    st.lp += 0.7 * (x - st.lp);
                    let y = st.g * st.lp + drive * *d;
                    buf[st.w & (SYM_LINE - 1)] = y;
                    st.w = st.w.wrapping_add(1);
                    *d += amount * 0.5 * y * (0.8 + 0.2 * pan);
                }
                flush(&mut st.lp);
            }
        }
        // The body, and out.
        let mix = if self.body_on { s.body_mix } else { 0.0 };
        let gain = self.gain;
        if mix > 0.0 {
            for i in 0..n {
                let x = dry[i];
                let (mut l, mut r) = (0.0, 0.0);
                for k in 0..BODY_MODES {
                    let y = self.bc1[k] * self.by1[k] - self.bc2[k] * self.by2[k] + self.bb[k] * x;
                    self.by2[k] = self.by1[k];
                    self.by1[k] = y;
                    l += self.bl[k] * y;
                    r += self.br[k] * y;
                }
                let body = 3.0 * mix;
                left[i] += gain * ((1.0 - mix) * x + body * l);
                right[i] += gain * ((1.0 - mix) * x + body * r);
            }
            for y in self.by1.iter_mut().chain(self.by2.iter_mut()) {
                flush(y);
            }
        } else {
            for i in 0..n {
                left[i] += gain * dry[i];
                right[i] += gain * dry[i];
            }
        }
        if !any {
            self.tail = self.tail.saturating_sub(n as u32);
        }
    }
}

// ---- In the device registry ----

/// Tension as a registered instrument ([`crate::kinds`]): code 8 (the page's
/// `rl_instrument_kind` and `rl_synth3` kind), named "tension".
pub const CODE: u8 = 8;
/// Its parameters' holder's code ([`crate::chain::KindInfo::instrument_params`]): the page's
/// `tension` kind code.
pub const PARAMS: u16 = 105;
/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/tension.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 105,
    key: "tension",
    name: "Tension",
    role: crate::chain::Role::Params,
    about: "A modelled string that is bowed, struck by a hammer or plucked. The exciter, the string’s damping and stiffness, and a body (guitar, violin, cello or piano) shape the sound. Vibrato and sympathetic strings add life, and MPE pressure and slide can play into the string.",
    tags: &["instrument", "tension", "string", "strings", "bowed", "plucked", "hammered", "physical", "model", "cello", "violin", "guitar"],
    fields: &[
        Field::choice("exciter", "Exciter", &["bow", "hammer", "plectrum"], 0),
        Field::linear("position", "Excite position", 0.0, 1.0, 0.2, "%")
            .param("Tension excite position"),
        Field::linear("velocity", "Excite force", 0.0, 1.0, 0.6, "%")
            .param("Tension excite force"),
        Field::linear("bowPressure", "Bow pressure", 0.0, 1.0, 0.5, "%")
            .param("Tension bow pressure"),
        Field::linear("bowSpeed", "Bow speed", 0.0, 1.0, 0.5, "%")
            .param("Tension bow speed"),
        Field::linear("bowAttack", "Bow attack", 0.0, 1.0, 0.3, "%")
            .param("Tension bow attack"),
        Field::linear("hammerMass", "Hammer mass", 0.0, 1.0, 0.4, "%")
            .param("Tension hammer mass"),
        Field::linear("hammerStiffness", "Hammer stiffness", 0.0, 1.0, 0.5, "%")
            .param("Tension hammer stiffness"),
        Field::linear("pickProtrusion", "Pick protrusion", 0.0, 1.0, 0.5, "%")
            .param("Tension pick protrusion"),
        Field::linear("pickStiffness", "Pick stiffness", 0.0, 1.0, 0.5, "%")
            .param("Tension pick stiffness"),
        Field::linear("decay", "Decay", 0.0, 1.0, 0.5, "%")
            .param("Tension decay"),
        Field::linear("damping", "Damping", 0.0, 1.0, 0.4, "%")
            .param("Tension damping"),
        Field::linear("inharmonic", "Inharmonicity", 0.0, 1.0, 0.1, "%")
            .param("Tension inharmonicity"),
        Field::linear("termination", "Termination", 0.0, 1.0, 0.6, "%")
            .param("Tension termination"),
        Field::int("octave", "Octave", -3.0, 3.0, 0.0),
        Field::linear("fine", "Fine tune", -100.0, 100.0, 0.0, "ct")
            .param("Tension fine tune"),
        Field::linear("pickup", "Pickup", 0.0, 1.0, 0.3, "%")
            .param("Tension pickup"),
        Field::linear("damper", "Damper", 0.0, 1.0, 0.5, "%")
            .param("Tension damper"),
        Field::linear("damperTone", "Damper tone", 0.0, 1.0, 0.5, "%")
            .param("Tension damper tone"),
        Field::choice("body", "Body", &["off", "guitar", "violin", "cello", "piano"], 1),
        Field::linear("bodySize", "Body size", 0.0, 1.0, 0.5, "%")
            .param("Tension body size"),
        Field::linear("bodyDecay", "Body decay", 0.0, 1.0, 0.4, "%")
            .param("Tension body decay"),
        Field::linear("bodyMix", "Body mix", 0.0, 1.0, 0.4, "%")
            .param("Tension body mix"),
        Field::linear("vibRate", "Vibrato rate", 0.0, 12.0, 5.0, "Hz")
            .param("Tension vibrato rate"),
        Field::linear("vibDepth", "Vibrato depth", 0.0, 100.0, 0.0, "ct")
            .param("Tension vibrato depth"),
        Field::linear("vibDelay", "Vib Delay", 0.0, 2.0, 0.3, ""),
        Field::linear("sympathetic", "Sympathetic", 0.0, 1.0, 0.0, "%")
            .param("Tension sympathetic"),
        Field::choice("symTuning", "Sym Tuning", &["open", "fifths"], 0),
        Field::linear("mpePressure", "Mpe Pressure", 0.0, 1.0, 0.7, ""),
        Field::linear("mpeSlide", "Mpe Slide", 0.0, 1.0, 0.5, ""),
        Field::linear("gain", "Volume", -60.0, 12.0, -6.0, "dB")
            .param("Tension volume"),
    ],
    round_trip: Some(|v| TensionSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[crate::chain::KindInfo] = &[crate::chain::KindInfo::instrument_params(
    PARAMS,
    "tensionParams",
    CODE,
    TENSION_FLOATS,
)
.manifest(&MANIFEST)];
pub const INSTRUMENTS: &[crate::instrument::InstrumentInfo] =
    &[crate::instrument::InstrumentInfo {
    manifest: Some(&MANIFEST),
        code: CODE,
        name: "tension",
        floats: TENSION_FLOATS,
        make: |m| Box::new(Tension::at_rate(m.voices, m.sample_rate)),
    }];

impl crate::instrument::Instrument for Tension {
    fn set(&mut self, v: &[f32]) {
        Tension::set(self, &TensionSettings::from_floats(&v[..v.len().min(TENSION_FLOATS)]));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Tension::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Tension::note_off(self, pitch);
    }
    fn set_channel(&mut self, ch: u8) -> bool {
        self.ch = ch;
        true
    }
    fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        Tension::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        self.control(crate::EventKind::Cc, 121, 0.0);
    }
    fn release_all(&mut self) {
        Tension::release_all(self);
    }
    fn active(&self) -> bool {
        Tension::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Tension::process(self, left, right)
    }
}

impl Tension {
    /// A controller: a note's own bend, slide or pressure (MPE, [`crate::mpe`]), the pitch
    /// wheel, the mod wheel (CC 1), the sustain pedal (CC 64), reset all (CC 121).
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        use crate::EventKind as K;
        match kind {
            K::NoteBend => self.note_expression_part(number, 0, value),
            K::NoteSlide => self.note_expression_part(number, 1, value),
            K::NotePressure => self.note_expression_part(number, 2, value),
            K::Bend => self.pitch_wheel(value),
            K::Cc if number == 1 => self.mod_wheel(value),
            K::Cc if number == 64 => self.sustain(value >= 0.5),
            K::Cc if number == 121 => {
                self.pitch_wheel(0.0);
                self.mod_wheel(0.0);
                self.sustain(false);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(t: &mut Tension, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            t.process(bl, br);
        }
        (l, r)
    }

    fn level_at(x: &[f32], freq: f32) -> f32 {
        let n = x.len() as f32;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
            let p = std::f64::consts::TAU * freq as f64 * i as f64 / FS as f64;
            re += (v * w) as f64 * p.cos();
            im += (v * w) as f64 * p.sin();
        }
        ((re * re + im * im).sqrt() / n as f64) as f32
    }

    /// The strongest frequency near `around` (±10%), to 0.1 Hz.
    fn peak_near(x: &[f32], around: f32) -> f32 {
        let mut best = (0.0, around);
        let mut f = around * 0.9;
        while f < around * 1.1 {
            let l = level_at(x, f);
            if l > best.0 {
                best = (l, f);
            }
            f += 0.1;
        }
        best.1
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_note_at_the_defaults_is_as_loud_as_the_synths() {
        // One C3 at velocity 100 near the synth's level, and chords under full scale before
        // the track's centre pan takes 3 dB more (M20 referee bug 1), for each exciter.
        let v = 100.0 / 127.0;
        let loudest = |exciter: Exciter, notes: &[u8]| {
            let mut t = Tension::new(8);
            t.set(&TensionSettings {
                exciter,
                ..TensionSettings::default()
            });
            for &p in notes {
                t.note_on(p, v);
            }
            let (l, r) = play(&mut t, 72_000);
            peak(&l).max(peak(&r))
        };
        for e in Exciter::ALL {
            let one = loudest(e, &[60]);
            assert!((0.08..0.35).contains(&one), "{e:?}: one C3 peaks at {one}");
            for chord in [[48, 55, 60, 64], [36, 43, 48, 52]] {
                let all = loudest(e, &chord);
                assert!(all < 1.0, "{e:?}: {chord:?} peaks at {all}");
            }
        }
    }

    fn dry(exciter: Exciter) -> TensionSettings {
        TensionSettings {
            exciter,
            body: BodyKind::Off,
            inharmonic: 0.0,
            vib_depth: 0.0,
            ..Default::default()
        }
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let s = TensionSettings {
            exciter: Exciter::Plectrum,
            body: BodyKind::Cello,
            octave: -1.0,
            fine: 12.0,
            sym_tuning: 1,
            vib_depth: 30.0,
            ..Default::default()
        };
        assert_eq!(TensionSettings::from_floats(&s.to_floats()), s);
        // An empty list is the defaults' shape, not garbage.
        let e = TensionSettings::from_floats(&[]);
        assert_eq!(e.gain_db, TensionSettings::default().gain_db);
        assert!(TensionSettings::from_floats(&[f32::NAN; TENSION_FLOATS]).position == 0.0);
    }

    #[test]
    fn the_bow_table_sticks_then_slips() {
        assert_eq!(bow_table(0.0, 3.0), 1.0);
        assert!(bow_table(0.5, 3.0) < 0.2);
        assert!(bow_table(0.5, 1.0) > bow_table(0.5, 5.0));
        assert!(bow_table(100.0, 5.0) >= 0.01);
    }

    #[test]
    fn lagrange_passes_through_its_points_and_sums_to_one() {
        assert_eq!(lagrange3(0.0), [0.0, 1.0, 0.0, 0.0]);
        let h = lagrange3(0.37);
        assert!((h.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        // It reproduces a cubic exactly: x³ sampled at -1, 0, 1, 2, read at 0.37.
        let y: f32 = [-1.0f32, 0.0, 1.0, 8.0]
            .iter()
            .zip(h)
            .map(|(a, b)| a * b)
            .sum();
        assert!((y - 0.37f32.powi(3)).abs() < 1e-5);
    }

    #[test]
    fn filter_delays_match_their_definitions() {
        // A one-pole low pass delays DC by p/(1-p).
        assert!((lowpass_delay(0.5, 1e-4) - 1.0).abs() < 1e-3);
        assert!((lowpass_gain(0.5, 1e-4) - 1.0).abs() < 1e-3);
        // A first-order allpass delays DC by (1-a)/(1+a).
        assert!((allpass_delay(-0.5, 1e-4) - 3.0).abs() < 1e-2);
        assert!(allpass_delay(-0.5, 1e-4) > allpass_delay(-0.5, 2.0));
        // Dispersion never takes more than a third of a short loop.
        let a = dispersion_coef(1.0, 12.0, std::f32::consts::TAU / 12.0);
        assert!(DISPERSION as f32 * allpass_delay(a, std::f32::consts::TAU / 12.0) <= 4.0);
    }

    fn tuned(exciter: Exciter, note: u8, inharmonic: f32) -> Vec<f32> {
        let mut t = Tension::new(2);
        t.set(&TensionSettings {
            inharmonic,
            ..dry(exciter)
        });
        t.note_on(note, 0.8);
        play(&mut t, 48_000).0
    }

    #[test]
    fn every_exciter_plays_in_tune() {
        for ex in Exciter::ALL {
            for note in [45u8, 57, 69, 81] {
                let x = tuned(ex, note, 0.0);
                let f0 = note_hz(note as f32);
                let got = peak_near(&x[12_000..], f0);
                let cents = 1200.0 * (got / f0).log2();
                assert!(
                    cents.abs() < 6.0,
                    "{ex:?} {note}: {got} for {f0} ({cents} cents)"
                );
                let p = peak(&x);
                assert!(p > 0.02 && p < 4.0, "{ex:?} {note}: peak {p}");
            }
        }
    }

    #[test]
    fn stiffness_stretches_the_overtones() {
        let f0 = note_hz(45.0);
        let x = tuned(Exciter::Hammer, 45, 0.0);
        let soft = peak_near(&x[4800..], 8.0 * f0) / f0;
        let x = tuned(Exciter::Hammer, 45, 1.0);
        let stiff = peak_near(&x[4800..], 4.15 * f0) / peak_near(&x[4800..], f0);
        assert!((soft - 8.0).abs() < 0.08, "{soft}");
        // The fourth partial sits well sharp of 4 (a stiff string's, like a piano's bass).
        assert!(stiff > 4.1, "{stiff}");
    }

    #[test]
    fn the_bow_sustains_and_stops_when_lifted() {
        let mut t = Tension::new(2);
        t.set(&TensionSettings {
            damper: 0.8,
            ..dry(Exciter::Bow)
        });
        t.note_on(57, 0.9);
        let (x, _) = play(&mut t, 96_000);
        let early = rms(&x[24_000..48_000]);
        let late = rms(&x[72_000..96_000]);
        assert!(early > 0.01 && late > 0.7 * early, "{early} {late}");
        t.note_off(57);
        play(&mut t, 96_000);
        assert!(!t.voices.iter().any(Voice::active), "the damper stopped it");
    }

    #[test]
    fn hammer_and_plectrum_ring_out_and_harder_is_brighter() {
        for ex in [Exciter::Hammer, Exciter::Plectrum] {
            let bright = |vel: f32| {
                let mut t = Tension::new(1);
                t.set(&TensionSettings {
                    velocity: 1.0,
                    ..dry(ex)
                });
                t.note_on(48, vel);
                let (x, _) = play(&mut t, 24_000);
                let f0 = note_hz(48.0);
                let a = &x[..4800];
                let hi: f32 = (6..12).map(|k| level_at(a, k as f32 * f0)).sum();
                (hi / level_at(a, f0), rms(&x))
            };
            let (hard, loud) = bright(1.0);
            let (soft, quiet) = bright(0.2);
            assert!(loud > quiet, "{ex:?} louder {loud} {quiet}");
            assert!(hard > soft, "{ex:?} brighter {hard} {soft}");
        }
        // Without a damper a struck string rings on after the key comes up.
        let mut t = Tension::new(1);
        t.set(&TensionSettings {
            damper: 0.0,
            decay: 0.8,
            ..dry(Exciter::Hammer)
        });
        t.note_on(48, 0.8);
        play(&mut t, 4800);
        t.note_off(48);
        let (x, _) = play(&mut t, 24_000);
        assert!(rms(&x[19_200..]) > 0.005);
    }

    #[test]
    fn the_pickup_position_changes_the_colour() {
        let colour = |pickup: f32| {
            let mut t = Tension::new(1);
            t.set(&TensionSettings {
                pickup,
                ..dry(Exciter::Plectrum)
            });
            t.note_on(45, 0.8);
            let (x, _) = play(&mut t, 24_000);
            let f0 = note_hz(45.0);
            level_at(&x[2400..], 2.0 * f0) / level_at(&x[2400..], f0)
        };
        // At the string's middle the even harmonics cancel.
        assert!(
            colour(0.5) < 0.5 * colour(0.2),
            "{} {}",
            colour(0.5),
            colour(0.2)
        );
    }

    #[test]
    fn mpe_bends_the_note_and_presses_the_bow() {
        let mut t = Tension::new(1);
        t.set(&dry(Exciter::Bow));
        t.note_on(57, 0.8);
        play(&mut t, 24_000);
        t.note_expression(
            57,
            NoteExpr {
                bend: 12.0,
                slide: 0.0,
                pressure: 0.0,
            },
        );
        let (x, _) = play(&mut t, 48_000);
        let got = peak_near(&x[12_000..], 440.0);
        assert!((got - 440.0).abs() < 3.0, "{got}");
        let soft = rms(&x[24_000..]);
        t.note_expression_part(57, 2, 1.0);
        let (x, _) = play(&mut t, 48_000);
        assert!(rms(&x[24_000..]) > soft, "pressure is louder");
    }

    #[test]
    fn vibrato_and_wheels_move_the_pitch() {
        let mut t = Tension::new(1);
        t.set(&TensionSettings {
            vib_depth: 50.0,
            vib_delay: 0.0,
            ..dry(Exciter::Bow)
        });
        t.pitch_wheel(1.0);
        t.note_on(57, 0.8);
        let (x, _) = play(&mut t, 48_000);
        let want = 220.0 * (2.0f32 / 12.0).exp2();
        let got = peak_near(&x[12_000..], want);
        assert!((got - want).abs() < 4.0, "{got} {want}");
    }

    #[test]
    fn body_and_sympathetic_strings_add_and_ring_after() {
        let mut t = Tension::new(1);
        let s = TensionSettings {
            body: BodyKind::Violin,
            body_mix: 0.6,
            sympathetic: 1.0,
            damper: 1.0,
            ..dry(Exciter::Plectrum)
        };
        t.set(&s);
        t.note_on(52, 0.9); // E3: its harmonics meet the open strings.
        let (l, r) = play(&mut t, 24_000);
        assert!(
            l.iter().zip(&r).any(|(a, b)| (a - b).abs() > 1e-4),
            "stereo body"
        );
        t.note_off(52);
        play(&mut t, 9600);
        // The played string is damped; the sympathetic strings still ring.
        let (l, _) = play(&mut t, 4800);
        assert!(rms(&l) > 1e-4, "{}", rms(&l));
        play(&mut t, 4 * 48_000);
        assert!(!t.active());
    }

    #[test]
    fn everything_stays_finite_at_the_extremes() {
        for ex in Exciter::ALL {
            for corner in [0.0f32, 1.0] {
                let mut t = Tension::new(8);
                t.set(&TensionSettings {
                    exciter: ex,
                    position: corner,
                    velocity: 1.0,
                    bow_pressure: corner,
                    bow_speed: 1.0 - corner,
                    hammer_mass: corner,
                    hammer_stiffness: 1.0 - corner,
                    pick_protrusion: corner,
                    pick_stiffness: 1.0,
                    decay: 1.0,
                    damping: corner,
                    inharmonic: 1.0 - corner,
                    termination: corner,
                    pickup: corner,
                    body: BodyKind::Piano,
                    body_mix: 1.0,
                    body_decay: 1.0,
                    sympathetic: 1.0,
                    vib_depth: 100.0,
                    ..Default::default()
                });
                t.mod_wheel(1.0);
                for note in (0..128).step_by(11) {
                    t.note_on(note, 1.0);
                    t.note_expression_part(note, 0, -48.0 + note as f32 * 0.7);
                    t.note_expression_part(note, 2, corner);
                }
                let (l, r) = play(&mut t, 24_000);
                assert!(
                    l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 32.0),
                    "{ex:?} {corner}: {}",
                    peak(&l)
                );
            }
        }
    }

    #[test]
    fn eight_bowed_voices_run_well_inside_real_time() {
        let mut t = Tension::new(8);
        t.set(&TensionSettings {
            sympathetic: 0.5,
            ..Default::default()
        });
        for k in 0..8 {
            t.note_on(48 + 3 * k, 0.8);
        }
        let start = std::time::Instant::now();
        play(&mut t, 48_000);
        let took = start.elapsed().as_secs_f32();
        // A second of eight voices; a debug build is many times slower than release.
        let limit = if cfg!(debug_assertions) { 20.0 } else { 0.25 };
        assert!(took < limit, "{took} s for a second of audio");
    }
}
