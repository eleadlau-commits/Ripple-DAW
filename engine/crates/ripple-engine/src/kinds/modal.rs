//! Modal resonators: a bank of up to 64 resonant modes run four at a time in SIMD lanes, the
//! Mallet instrument (a Collision-class mallet and noise exciter striking the bank, with
//! sympathetic resonance between its voices) and the Modal Resonator audio effect (any sound
//! exciting the bank).
//!
//! The bank follows Mutable Instruments Rings' modal resonator (MIT licence, Copyright 2015
//! Emilie Gillet; github.com/pichenettes/eurorack, `rings/dsp/resonator.cc`): each mode is a
//! stmlib trapezoidal state-variable filter's band pass (`stmlib/dsp/filter.h`, MIT), its Q set
//! from the decay so that every mode rings for the time asked, the strike position sets each
//! mode's level with a cosine across the modes, and odd and even modes go to the two sides.
//! Rings stretches its harmonic series by a stiffness; here the stretch is the stiff-string
//! formula f_k = k f0 sqrt(1 + B k^2) (N. H. Fletcher and T. D. Rossing, *The Physics of Musical
//! Instruments*, 2nd ed., Springer 1998, ch. 2), applied to whichever body is chosen:
//! * string (harmonic, Rings' own),
//! * beam (a free-free bar: (2k+1)^2/9 for k >= 1, Fletcher and Rossing ch. 2),
//! * marimba (a bar tuned 1 : 4 : 10, then the beam's series),
//! * membrane (the ideal circular membrane's modes, the zeros of the Bessel functions
//!   j_{m,n} / j_{0,1}, computed for Ripple; Fletcher and Rossing ch. 3),
//! * plate (a simply supported square plate, (m^2 + n^2) / 2; ch. 3),
//! * pipe (a closed pipe: odd harmonics; ch. 8).
//!
//! Material sets how the decay changes with frequency (wood: the highs die first; metal: the
//! highs ring as long as the lows or longer), as Ableton's Collision manual describes its
//! Material control; nothing is taken from Ableton beyond that public description.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use super::drum_synth::{semis, tan_fast};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx2::Noise;
use crate::instrument::{Instrument, InstrumentInfo};
use crate::simd::F4;
use crate::SAMPLE_RATE;
use ripple_dsp::smooth::one_pole_at;

// ---- In the device registry ([`crate::kinds`]) ----

/// The Mallet instrument's code (the page's `rl_instrument_kind` and `rl_synth3` kind).
pub const MALLET_CODE: u8 = 13;
/// The Modal Resonator effect's code (saved by the page in songs: never change it).
pub const FX_CODE: u16 = 94;
/// The Mallet's parameters' holder's code ([`KindInfo::instrument_params`]).
pub const MALLET_PARAMS: u16 = 121;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/modalFx.js`) and the plug-in's fields come from it.
pub const MODAL_FX_MANIFEST: Manifest = Manifest {
    code: 94,
    key: "modalFx",
    name: "Modal Resonator",
    role: crate::chain::Role::Audio,
    about: "Lets any sound strike a bank of up to 64 resonating modes, shaped like a string, a beam, a marimba bar, a membrane, a plate or a pipe. Tune it to a note and drums or noise ring like a pitched instrument. Odd and even modes are spread to the left and right.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("note", "Note", 12.0, 108.0, 48.0, "st")
            .param("Modal Resonator note"),
        Field::choice("body", "Body", &["string", "beam", "marimba", "membrane", "plate", "pipe"], 0),
        Field::linear("inharmonicity", "Inharmonicity", -1.0, 1.0, 0.0, "")
            .param("Modal Resonator inharmonicity"),
        Field::linear("material", "Material", 0.0, 1.0, 0.3, "%")
            .param("Modal Resonator material"),
        Field::linear("brightness", "Brightness", 0.0, 1.0, 0.6, "%")
            .param("Modal Resonator brightness"),
        Field::linear("decay", "Decay", 0.0, 1.0, 0.45, "%")
            .param("Modal Resonator decay"),
        Field::linear("position", "Position", 0.0, 1.0, 0.3, "%")
            .param("Modal Resonator position"),
        Field::linear("spread", "Spread", 0.0, 1.0, 0.4, "%")
            .param("Modal Resonator spread"),
        Field::int("modes", "Modes", 4.0, 64.0, 32.0),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 0.5, "%")
            .param("Modal Resonator dry/wet"),
        Field::linear("gain", "Gain", -60.0, 24.0, 0.0, "dB")
            .param("Modal Resonator gain"),
    ],
    presets: &[
        ("String Body", &[("body", Value::Name("string")), ("note", Value::Num(48.0)), ("decay", Value::Num(0.5)), ("mix", Value::Num(0.4))]),
        ("Metal Plate", &[("body", Value::Name("plate")), ("note", Value::Num(43.0)), ("material", Value::Num(0.9)), ("decay", Value::Num(0.7)), ("mix", Value::Num(0.35))]),
        ("Drum Shell", &[("body", Value::Name("membrane")), ("note", Value::Num(40.0)), ("material", Value::Num(0.3)), ("decay", Value::Num(0.35)), ("mix", Value::Num(0.3))]),
        ("Tuned Pipes", &[("body", Value::Name("pipe")), ("note", Value::Num(55.0)), ("material", Value::Num(0.6)), ("decay", Value::Num(0.6)), ("brightness", Value::Num(0.4)), ("mix", Value::Num(0.5))]),
    ],
    check: Check {
        card: "modalfx",
        heard: &[("mix", Value::Num(1.0)), ("gain", Value::Num(-24.0))],
    },
    round_trip: Some(|v| ModalFxSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/mallet.js`) and the plug-in's fields come from it.
pub const MALLET_MANIFEST: Manifest = Manifest {
    code: 121,
    key: "mallet",
    name: "Mallet",
    role: crate::chain::Role::Params,
    about: "A mallet and a burst of noise strike a bank of resonating modes: a string, a beam, a marimba bar, a membrane, a plate or a pipe. Material and Brightness shape the tone, Decay how long it rings. Good for bells, marimbas and tuned percussion.",
    tags: &["instrument", "mallet", "modal", "physical", "model", "marimba", "vibraphone", "bell"],
    fields: &[
        Field::choice("body", "Body", &["string", "beam", "marimba", "membrane", "plate", "pipe"], 2),
        Field::linear("inharmonicity", "Inharmonicity", -1.0, 1.0, 0.0, "")
            .param("Mallet inharmonicity"),
        Field::linear("material", "Material", 0.0, 1.0, 0.3, "%")
            .param("Mallet material"),
        Field::linear("brightness", "Brightness", 0.0, 1.0, 0.6, "%")
            .param("Mallet brightness"),
        Field::linear("decay", "Decay", 0.0, 1.0, 0.5, "%")
            .param("Mallet decay"),
        Field::linear("position", "Position", 0.0, 1.0, 0.3, "%")
            .param("Mallet position"),
        Field::linear("spread", "Spread", 0.0, 1.0, 0.4, "%")
            .param("Mallet spread"),
        Field::int("modes", "Modes", 4.0, 64.0, 32.0),
        Field::linear("mallet", "Mallet level", 0.0, 1.0, 1.0, "%")
            .param("Mallet mallet level"),
        Field::linear("stiffness", "Stiffness", 0.0, 1.0, 0.5, "%")
            .param("Mallet stiffness"),
        Field::linear("malletNoise", "Mallet noise", 0.0, 1.0, 0.1, "%")
            .param("Mallet mallet noise"),
        Field::linear("noise", "Noise level", 0.0, 1.0, 0.0, "%")
            .param("Mallet noise level"),
        Field::linear("noiseColor", "Noise color", 0.0, 1.0, 0.5, "%")
            .param("Mallet noise color"),
        Field::linear("noiseAttack", "Noise attack", 0.0, 1.0, 0.1, "%")
            .param("Mallet noise attack"),
        Field::linear("noiseDecay", "Noise decay", 0.0, 1.0, 0.3, "%")
            .param("Mallet noise decay"),
        Field::linear("release", "Release", 0.0, 1.0, 0.6, "%")
            .param("Mallet release"),
        Field::linear("sympathetic", "Sympathetic", 0.0, 1.0, 0.0, "%")
            .param("Mallet sympathetic"),
        Field::linear("tune", "Tune", -48.0, 48.0, 0.0, "st")
            .param("Mallet tune"),
        Field::linear("gain", "Volume", -60.0, 12.0, -6.0, "dB")
            .param("Mallet volume"),
    ],
    round_trip: Some(|v| MalletSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(
    FX_CODE,
    "modalFx",
    MODAL_FX_FLOATS,
    Role::Audio,
    |m| Box::new(ModalFx::at_rate(m.sample_rate)),
)
.manifest(&MODAL_FX_MANIFEST)
.bench("Modal Resonator (plate, 64 modes, long)", || {
    ModalFxSettings {
        bank: BankSettings {
            kind: ModalKind::Plate,
            modes: 64,
            decay: 0.8,
            ..BankSettings::default()
        },
        ..ModalFxSettings::default()
    }
    .to_floats()
    .to_vec()
}),
// The Mallet's parameters' holder: its settings' numbers, for automation, macros and clip
// envelopes (the page's `mallet` kind code).
KindInfo::instrument_params(MALLET_PARAMS, "malletParams", MALLET_CODE, MALLET_FLOATS)
.manifest(&MALLET_MANIFEST)
.bench("Mallet (plate, 64 modes, long, a hit every 1/16)", || {
    MalletSettings {
        bank: BankSettings {
            kind: ModalKind::Plate,
            modes: 64,
            decay: 0.8,
            ..BankSettings::default()
        },
        ..MalletSettings::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MALLET_MANIFEST),
    code: MALLET_CODE,
    name: "mallet",
    floats: MALLET_FLOATS,
    // Eight ringing bars of up to 64 modes each is a full vibraphone.
    make: |m| Box::new(Mallet::at_rate(m.voices.min(8), m.sample_rate)),
}];

impl Unit for ModalFx {
    fn set(&mut self, v: &[f32]) {
        ModalFx::set(self, &ModalFxSettings::from_floats(&clean::<MODAL_FX_FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        ModalFx::process(self, l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.s.on {
            self.tail_frames() as u64
        } else {
            0
        }
    }
}

impl Instrument for Mallet {
    fn set(&mut self, v: &[f32]) {
        Mallet::set(self, &MalletSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Mallet::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Mallet::note_off(self, pitch);
    }
    fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        Mallet::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        Mallet::reset_controls(self);
    }
    fn release_all(&mut self) {
        Mallet::release_all(self);
    }
    fn active(&self) -> bool {
        Mallet::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Mallet::process(self, left, right)
    }
}

const FS: f32 = SAMPLE_RATE as f32;
/// The most modes a bank holds (a multiple of four).
pub const MAX_MODES: usize = 64;
const GROUPS: usize = MAX_MODES / 4;
/// Frames rendered at a time.
const CHUNK: usize = 128;
/// How many numbers [`MalletSettings::from_floats`] and [`ModalFxSettings::from_floats`] read.
pub const MALLET_FLOATS: usize = 19;
pub const MODAL_FX_FLOATS: usize = 12;
/// ln(1000): a T60 is this many time constants.
const LN_1000: f32 = 6.907_755;

/// The resonating body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModalKind {
    #[default]
    String,
    Beam,
    Marimba,
    Membrane,
    Plate,
    Pipe,
}

impl ModalKind {
    pub const ALL: [ModalKind; 6] = [
        ModalKind::String,
        ModalKind::Beam,
        ModalKind::Marimba,
        ModalKind::Membrane,
        ModalKind::Plate,
        ModalKind::Pipe,
    ];

    pub fn from_index(i: usize) -> ModalKind {
        ModalKind::ALL.get(i).copied().unwrap_or_default()
    }
}

/// The circular membrane's mode ratios, j_{m,n} / j_{0,1}, the lowest 64.
const MEMBRANE: [f32; 64] = [
    1.0000, 1.5933, 2.1355, 2.2954, 2.6531, 2.9173, 3.1555, 3.5001, 3.5985, 3.6475, 4.0589, 4.1317,
    4.2304, 4.6010, 4.6101, 4.8319, 4.9033, 5.0836, 5.1308, 5.4121, 5.5404, 5.5531, 5.6508, 5.9765,
    6.0194, 6.1526, 6.1631, 6.2087, 6.4827, 6.5286, 6.6690, 6.7462, 6.8490, 6.9436, 7.0707, 7.1694,
    7.3253, 7.4024, 7.4682, 7.5145, 7.6045, 7.6652, 7.8592, 7.8925, 8.0710, 8.1314, 8.1569, 8.1600,
    8.3143, 8.4500, 8.6451, 8.6522, 8.6605, 8.7678, 8.7811, 8.8204, 8.9992, 9.1301, 9.1678, 9.2200,
    9.2388, 9.3906, 9.4643, 9.5413,
];

/// The simply supported square plate's mode ratios, (m^2 + n^2) / 2, the lowest 64.
const PLATE: [f32; 64] = [
    1.0, 2.5, 4.0, 5.0, 6.5, 8.5, 9.0, 10.0, 12.5, 13.0, 14.5, 16.0, 17.0, 18.5, 20.0, 20.5, 22.5,
    25.0, 26.0, 26.5, 29.0, 30.5, 32.5, 34.0, 36.0, 36.5, 37.0, 40.0, 41.0, 42.5, 44.5, 45.0, 48.5,
    49.0, 50.0, 50.5, 52.0, 53.0, 54.5, 56.5, 58.0, 58.5, 61.0, 62.5, 64.0, 65.0, 68.0, 68.5, 72.5,
    73.0, 74.0, 74.5, 76.5, 78.5, 80.0, 81.0, 82.0, 84.5, 85.0, 86.5, 89.0, 90.0, 90.5, 92.5,
];

/// Mode `k`'s frequency over the fundamental (k from 0), before any stretch.
pub fn base_ratio(kind: ModalKind, k: usize) -> f32 {
    let beam = |k: usize| {
        let x = (2 * k + 1) as f32 / 3.0;
        x * x
    };
    match kind {
        ModalKind::String => (k + 1) as f32,
        ModalKind::Beam => beam(k + 1) / beam(1),
        ModalKind::Marimba => match k {
            0 => 1.0,
            1 => 4.0,
            2 => 10.0,
            _ => 10.0 * beam(k) / beam(3),
        },
        ModalKind::Membrane => MEMBRANE[k.min(63)],
        ModalKind::Plate => PLATE[k.min(63)],
        ModalKind::Pipe => (2 * k + 1) as f32,
    }
}

/// Mode `k`'s ratio with the stiffness stretch: `inharmonicity` -1..1 (negative squeezes the
/// partials together, positive spreads them, as a stiff string or bar does).
#[inline]
pub fn stretched_ratio(kind: ModalKind, k: usize, inharmonicity: f32) -> f32 {
    let r = base_ratio(kind, k);
    let b = inharmonicity * inharmonicity.abs() * 0.02;
    let n = (k + 1) as f32;
    // Never below half the unstretched ratio, so nothing folds back towards the fundamental.
    r * (1.0 + b * n * n).max(0.25).sqrt()
}

/// The Q of a band pass at `f` cycles per sample that rings for `t60` seconds.
#[inline]
pub fn q_for_t60(f: f32, t60: f32) -> f32 {
    q_for_t60_at(f, t60, FS)
}

/// [`q_for_t60`] at the sample rate `fs`.
#[inline]
pub fn q_for_t60_at(f: f32, t60: f32, fs: f32) -> f32 {
    (std::f32::consts::PI * f * t60 * fs / LN_1000).max(0.5)
}

/// Mode `k`'s decay over the fundamental's, for a material 0 (wood) .. 1 (metal).
#[inline]
pub fn material_decay(ratio: f32, material: f32) -> f32 {
    ratio.powf(-(1.5 - 2.0 * material))
}

/// How a bank's modes are set out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BankSettings {
    pub kind: ModalKind,
    /// -1..1.
    pub inharmonicity: f32,
    /// 0 (wood) .. 1 (metal).
    pub material: f32,
    /// How loud the upper modes are, 0..1.
    pub brightness: f32,
    /// How long it rings, 0..1 (30 ms to 30 s).
    pub decay: f32,
    /// Where it is struck or heard, 0..1 (0: the edge, every mode; 0.5: the middle).
    pub position: f32,
    /// Odd modes left, even right, 0..1.
    pub spread: f32,
    /// Modes used, 4..64.
    pub modes: usize,
}

impl Default for BankSettings {
    fn default() -> Self {
        BankSettings {
            kind: ModalKind::Marimba,
            inharmonicity: 0.0,
            material: 0.3,
            brightness: 0.6,
            decay: 0.5,
            position: 0.3,
            spread: 0.4,
            modes: 32,
        }
    }
}

impl BankSettings {
    /// The fundamental's T60, seconds.
    pub fn t60(&self) -> f32 {
        0.03 * 1000f32.powf(self.decay)
    }
}

/// How the bank's modes are weighted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drive {
    /// Struck: a short pulse in, each mode as loud as its stmlib band pass makes it.
    Strike,
    /// Fed continuously (the effect): each mode's band pass scaled by sqrt(1/Q), so a long
    /// ring does not make a sustained input louder without bound.
    Continuous,
}

/// The bank: per mode a state-variable band pass (coefficients g, r + g, h), its state, and
/// its level on each side. Four modes per SIMD lane group.
#[derive(Debug, Clone, Copy)]
pub struct ModalBank {
    g: [[f32; 4]; GROUPS],
    rg: [[f32; 4]; GROUPS],
    h: [[f32; 4]; GROUPS],
    s1: [[f32; 4]; GROUPS],
    s2: [[f32; 4]; GROUPS],
    al: [[f32; 4]; GROUPS],
    ar: [[f32; 4]; GROUPS],
    groups: usize,
}

impl Default for ModalBank {
    fn default() -> Self {
        ModalBank {
            g: [[0.0; 4]; GROUPS],
            rg: [[1.0; 4]; GROUPS],
            h: [[1.0; 4]; GROUPS],
            s1: [[0.0; 4]; GROUPS],
            s2: [[0.0; 4]; GROUPS],
            al: [[0.0; 4]; GROUPS],
            ar: [[0.0; 4]; GROUPS],
            groups: 0,
        }
    }
}

impl ModalBank {
    /// Sets one mode: `f` cycles per sample, its Q, its levels.
    #[inline]
    pub fn set_mode(&mut self, i: usize, f: f32, q: f32, left: f32, right: f32) {
        let (gi, lane) = (i / 4, i % 4);
        let g = tan_fast(f.min(0.49));
        let r = 1.0 / q;
        self.g[gi][lane] = g;
        self.rg[gi][lane] = r + g;
        self.h[gi][lane] = 1.0 / (1.0 + r * g + g * g);
        self.al[gi][lane] = left;
        self.ar[gi][lane] = right;
        self.groups = self.groups.max(gi + 1);
    }

    /// Silences mode `i` (its level to zero; it still runs if its group does).
    pub fn mute_mode(&mut self, i: usize) {
        let (gi, lane) = (i / 4, i % 4);
        self.al[gi][lane] = 0.0;
        self.ar[gi][lane] = 0.0;
        self.s1[gi][lane] = 0.0;
        self.s2[gi][lane] = 0.0;
    }

    /// Lays the modes out for a fundamental `f0` (cycles per sample). `t60_scale` shortens
    /// or lengthens every mode's ring (a damper). Returns how many modes sound.
    pub fn tune(&mut self, f0: f32, s: &BankSettings, t60_scale: f32, drive: Drive) -> usize {
        self.tune_at(f0, s, t60_scale, drive, FS)
    }

    /// [`ModalBank::tune`] at the sample rate `fs`.
    pub fn tune_at(
        &mut self,
        f0: f32,
        s: &BankSettings,
        t60_scale: f32,
        drive: Drive,
        fs: f32,
    ) -> usize {
        let wanted = s.modes.clamp(4, MAX_MODES);
        let t60 = s.t60() * t60_scale;
        let tilt = (1.0 - s.brightness) * 1.5;
        let pos = 0.5 * s.position;
        let mut count = 0;
        for k in 0..wanted {
            let ratio = stretched_ratio(s.kind, k, s.inharmonicity);
            let f = f0 * ratio;
            if f >= 0.45 {
                break;
            }
            let t = (t60 * material_decay(ratio, s.material)).min(60.0);
            let q = q_for_t60_at(f, t, fs);
            let mut amp = (std::f32::consts::TAU * pos * k as f32).cos() * ratio.powf(-tilt);
            amp *= match drive {
                // A pulse's response grows with g (about pi f): even it out, so every note
                // and every mode is struck alike (the tilt above shapes the spectrum).
                Drive::Strike => 3.0 * (261.6 / fs) / tan_fast(f).max(1e-4),
                Drive::Continuous => 3.0 * (1.0 / q).sqrt(),
            };
            let side = if k % 2 == 0 { 1.0 } else { -1.0 } * s.spread;
            self.set_mode(k, f, q, amp * (1.0 - side), amp * (1.0 + side));
            count = k + 1;
        }
        // Whatever is left in the last group is silent; later groups are not run.
        let groups = count.div_ceil(4).max(1);
        for k in count..groups * 4 {
            self.mute_mode(k);
        }
        self.groups = groups;
        count
    }

    /// Lets everything ring out at once.
    pub fn clear(&mut self) {
        self.s1 = [[0.0; 4]; GROUPS];
        self.s2 = [[0.0; 4]; GROUPS];
    }

    /// Runs `input` through the modes and adds the result to `left` and `right` (all the same
    /// length, at most 128 frames).
    pub fn process(&mut self, input: &[f32], left: &mut [f32], right: &mut [f32]) {
        let n = input.len().min(left.len()).min(right.len()).min(CHUNK);
        let zero = F4::splat(0.0);
        let mut acc_l = [zero; CHUNK];
        let mut acc_r = [zero; CHUNK];
        // Each mode's recursion is a chain of dependent operations, so one group alone waits on
        // its own latency; four groups side by side keep the pipeline full.
        let mut gi = 0;
        while gi < self.groups {
            match self.groups - gi {
                1 => self.run::<1>(gi, &input[..n], &mut acc_l, &mut acc_r),
                2 => self.run::<2>(gi, &input[..n], &mut acc_l, &mut acc_r),
                3 => self.run::<3>(gi, &input[..n], &mut acc_l, &mut acc_r),
                _ => self.run::<4>(gi, &input[..n], &mut acc_l, &mut acc_r),
            }
            gi += 4;
        }
        let mut t = [0.0f32; 4];
        for i in 0..n {
            acc_l[i].store(&mut t);
            left[i] += (t[0] + t[1]) + (t[2] + t[3]);
            acc_r[i].store(&mut t);
            right[i] += (t[0] + t[1]) + (t[2] + t[3]);
        }
        self.tidy();
    }

    /// `K` groups from `at`, every frame of `input`.
    #[inline(always)]
    fn run<const K: usize>(
        &mut self,
        at: usize,
        input: &[f32],
        acc_l: &mut [F4; CHUNK],
        acc_r: &mut [F4; CHUNK],
    ) {
        let zero = F4::splat(0.0);
        let (mut g, mut rg, mut h, mut al, mut ar, mut s1, mut s2) = (
            [zero; K], [zero; K], [zero; K], [zero; K], [zero; K], [zero; K], [zero; K],
        );
        for j in 0..K {
            g[j] = F4::load(&self.g[at + j]);
            rg[j] = F4::load(&self.rg[at + j]);
            h[j] = F4::load(&self.h[at + j]);
            al[j] = F4::load(&self.al[at + j]);
            ar[j] = F4::load(&self.ar[at + j]);
            s1[j] = F4::load(&self.s1[at + j]);
            s2[j] = F4::load(&self.s2[at + j]);
        }
        for (i, &v) in input.iter().enumerate() {
            let x = F4::splat(v);
            let (mut l, mut r) = (acc_l[i], acc_r[i]);
            for j in 0..K {
                let hp = x.sub(rg[j].mul(s1[j])).sub(s2[j]).mul(h[j]);
                let gh = g[j].mul(hp);
                let bp = gh.add(s1[j]);
                s1[j] = gh.add(bp);
                let gb = g[j].mul(bp);
                let lp = gb.add(s2[j]);
                s2[j] = gb.add(lp);
                l = l.add(al[j].mul(bp));
                r = r.add(ar[j].mul(bp));
            }
            acc_l[i] = l;
            acc_r[i] = r;
        }
        for j in 0..K {
            s1[j].store(&mut self.s1[at + j]);
            s2[j].store(&mut self.s2[at + j]);
        }
    }

    fn tidy(&mut self) {
        for gi in 0..self.groups {
            for lane in 0..4 {
                for s in [&mut self.s1[gi][lane], &mut self.s2[gi][lane]] {
                    if !s.is_finite() || s.abs() < 1e-20 {
                        *s = 0.0;
                    }
                }
            }
        }
    }
}

// --- The Mallet instrument -------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MalletSettings {
    pub bank: BankSettings,
    /// The mallet's level, its hardness and its noise, 0..1.
    pub mallet: f32,
    pub stiffness: f32,
    pub mallet_noise: f32,
    /// The noise exciter: level, colour (dark..bright), attack and decay, 0..1.
    pub noise: f32,
    pub noise_color: f32,
    pub noise_attack: f32,
    pub noise_decay: f32,
    /// How long it rings after the key is let go, 0..1 (1: as long as it would anyway).
    pub release: f32,
    /// How much the other voices' bodies ring along, 0..1.
    pub sympathetic: f32,
    /// Semitones, -48..48.
    pub tune: f32,
    pub gain_db: f32,
}

impl Default for MalletSettings {
    fn default() -> Self {
        MalletSettings {
            bank: BankSettings::default(),
            mallet: 1.0,
            stiffness: 0.5,
            mallet_noise: 0.1,
            noise: 0.0,
            noise_color: 0.5,
            noise_attack: 0.1,
            noise_decay: 0.3,
            release: 0.6,
            sympathetic: 0.0,
            tune: 0.0,
            gain_db: -6.0,
        }
    }
}

impl MalletSettings {
    /// kind, inharmonicity, material, brightness, decay, position, spread, modes, mallet,
    /// stiffness, mallet noise, noise, noise colour, noise attack, noise decay, release,
    /// sympathetic, tune, gain (dB).
    pub fn to_floats(&self) -> [f32; MALLET_FLOATS] {
        let b = &self.bank;
        [
            b.kind as u8 as f32,
            b.inharmonicity,
            b.material,
            b.brightness,
            b.decay,
            b.position,
            b.spread,
            b.modes as f32,
            self.mallet,
            self.stiffness,
            self.mallet_noise,
            self.noise,
            self.noise_color,
            self.noise_attack,
            self.noise_decay,
            self.release,
            self.sympathetic,
            self.tune,
            self.gain_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> MalletSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        MalletSettings {
            bank: bank_from(v, 0),
            mallet: u(8),
            stiffness: u(9),
            mallet_noise: u(10),
            noise: u(11),
            noise_color: u(12),
            noise_attack: u(13),
            noise_decay: u(14),
            release: u(15),
            sympathetic: u(16),
            tune: at(17).clamp(-48.0, 48.0),
            gain_db: at(18).clamp(-60.0, 12.0),
        }
    }

    /// The mallet's contact, frames, for a velocity 0..1: 0.1 ms (hard) to 8 ms (soft).
    pub fn contact(&self, velocity: f32) -> f32 {
        self.contact_at(velocity, FS)
    }

    /// [`MalletSettings::contact`] at the sample rate `fs`.
    pub fn contact_at(&self, velocity: f32, fs: f32) -> f32 {
        let hard = (self.stiffness + 0.3 * velocity).clamp(0.0, 1.0);
        0.008 * (0.1f32 / 8.0).powf(hard) * fs
    }
}

/// A bank's eight numbers from `v[at..]`: kind, inharmonicity, material, brightness, decay,
/// position, spread, modes.
pub(crate) fn bank_from(v: &[f32], at: usize) -> BankSettings {
    let x = |i: usize| {
        v.get(at + i)
            .copied()
            .filter(|x| x.is_finite())
            .unwrap_or(0.0)
    };
    let u = |i: usize| x(i).clamp(0.0, 1.0);
    BankSettings {
        kind: ModalKind::from_index(x(0).round().max(0.0) as usize),
        inharmonicity: x(1).clamp(-1.0, 1.0),
        material: u(2),
        brightness: u(3),
        decay: u(4),
        position: u(5),
        spread: u(6),
        modes: (x(7).round() as i32).clamp(4, MAX_MODES as i32) as usize,
    }
}

#[derive(Debug, Clone, Copy)]
struct MalletVoice {
    note: u8,
    gate: bool,
    /// Let go while the sustain pedal is down: released when it comes up.
    pedal: bool,
    age: u64,
    bank: ModalBank,
    /// The mallet's pulse: frames into it, its length, its force.
    hit: f32,
    contact: f32,
    force: f32,
    /// The noise exciter's envelope, whether it is still rising, the level it rises to, and
    /// its colour filter's state.
    env: f32,
    attack: bool,
    peak: f32,
    noise_lp: f32,
    /// The excitation's low pass (brightness).
    lp: f32,
    played: u32,
    loud: f32,
}

impl MalletVoice {
    fn idle() -> MalletVoice {
        MalletVoice {
            note: 0,
            gate: false,
            pedal: false,
            age: 0,
            bank: ModalBank::default(),
            hit: 0.0,
            contact: 0.0,
            force: 0.0,
            env: 0.0,
            attack: false,
            peak: 0.0,
            noise_lp: 0.0,
            lp: 0.0,
            played: 0,
            loud: 0.0,
        }
    }
}

/// Sympathetic strings: per voice slot four harmonic modes at its note, ringing long, fed by
/// everything the instrument plays.
const SYM_PARTIALS: usize = 4;

/// The Mallet instrument.
#[derive(Debug, Clone)]
pub struct Mallet {
    s: MalletSettings,
    gain: f32,
    voices: Box<[MalletVoice]>,
    sym: ModalBank,
    sym_on: bool,
    clock: u64,
    noise: Noise,
    controls: crate::synth::Controls,
    fs: f32,
}

impl Default for Mallet {
    fn default() -> Self {
        Self::new(8)
    }
}

impl Mallet {
    /// `voices` up to 16 (the sympathetic bank keeps four modes for each).
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// A Mallet with `voices` voices at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let mut m = Mallet {
            s: MalletSettings::default(),
            gain: 0.0,
            voices: vec![MalletVoice::idle(); voices.clamp(1, MAX_MODES / SYM_PARTIALS)]
                .into_boxed_slice(),
            sym: ModalBank::default(),
            sym_on: false,
            clock: 0,
            noise: Noise(0x1234_5679),
            controls: crate::synth::Controls::default(),
            fs,
        };
        m.set(&MalletSettings::default());
        m
    }

    pub fn settings(&self) -> &MalletSettings {
        &self.s
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(|v| v.loud > 0.0) || self.sym_on
    }

    /// New settings; ringing voices are retuned to them.
    pub fn set(&mut self, s: &MalletSettings) {
        self.s = *s;
        self.gain = crate::fx::db_to_gain(s.gain_db);
        for i in 0..self.voices.len() {
            if self.voices[i].loud > 0.0 {
                self.retune(i);
            }
        }
    }

    /// A note's fundamental, with the tune and the pitch bend (two semitones), cycles per
    /// sample.
    fn f0(&self, note: u8) -> f32 {
        crate::fx2::note_hz(note as f32 + self.s.tune + 2.0 * self.controls.bend) / self.fs
    }

    fn retune(&mut self, i: usize) {
        let s = self.s;
        let fs = self.fs;
        let f0 = self.f0(self.voices[i].note);
        let v = &mut self.voices[i];
        let scale = if v.gate { 1.0 } else { Self::damped(&s) };
        v.bank.tune_at(f0, &s.bank, scale, Drive::Strike, fs);
        // This voice's sympathetic modes: the note's first four harmonics.
        for k in 0..SYM_PARTIALS {
            let f = f0 * (k + 1) as f32;
            let idx = i * SYM_PARTIALS + k;
            if f < 0.45 {
                let q = q_for_t60_at(f, 4.0 + 4.0 * s.bank.decay, fs);
                let a = 0.02 / (k + 1) as f32;
                self.sym.set_mode(idx, f, q, a, a);
            } else {
                self.sym.mute_mode(idx);
            }
        }
    }

    /// The ring left after a key is let go, as a share of the full decay.
    fn damped(s: &MalletSettings) -> f32 {
        let full = s.bank.t60();
        let left = 0.04 + 6.0 * s.release * s.release;
        (left / full).min(1.0)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        // The same note again strikes the same body; else a free voice, else the oldest.
        let vs = &self.voices;
        let i = vs
            .iter()
            .position(|v| v.loud > 0.0 && v.note == note)
            .or_else(|| vs.iter().position(|v| v.loud <= 0.0))
            .unwrap_or_else(|| {
                (0..vs.len())
                    .min_by_key(|&i| (vs[i].gate, vs[i].age))
                    .unwrap_or(0)
            });
        self.clock += 1;
        let s = self.s;
        let vel = velocity.clamp(0.0, 1.0);
        let keep = self.voices[i].loud > 0.0 && self.voices[i].note == note;
        if !keep {
            let bank = self.voices[i].bank;
            self.voices[i] = MalletVoice::idle();
            self.voices[i].bank = bank;
            self.voices[i].bank.clear();
        }
        let v = &mut self.voices[i];
        v.note = note;
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.hit = 0.0;
        v.contact = s.contact_at(vel, self.fs).max(2.0);
        v.force = vel * vel * s.mallet;
        v.env = if s.noise_attack <= 0.0 { vel } else { 0.0 };
        v.attack = true;
        v.peak = vel;
        v.played = 0;
        v.loud = 1.0;
        self.retune(i);
        if s.sympathetic > 0.0 {
            self.sym_on = true;
        }
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        for i in 0..self.voices.len() {
            if self.voices[i].gate && self.voices[i].note == note {
                if held {
                    self.voices[i].pedal = true;
                } else {
                    self.voices[i].gate = false;
                    self.retune(i);
                }
            }
        }
    }

    /// Pitch bend (retunes what rings) and the sustain pedal (holds let-go notes).
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        let bend = self.controls.bend;
        let lifted = self.controls.set(kind, number, value);
        for i in 0..self.voices.len() {
            let v = &mut self.voices[i];
            if lifted && v.gate && v.pedal {
                v.gate = false;
                v.pedal = false;
                self.retune(i);
            } else if self.controls.bend != bend && self.voices[i].loud > 0.0 {
                self.retune(i);
            }
        }
    }

    /// Bend back to rest, pedal up.
    pub fn reset_controls(&mut self) {
        self.control(crate::EventKind::Bend, 0, 0.0);
        self.control(crate::EventKind::Cc, 64, 0.0);
    }

    /// Lets every held note go.
    pub fn release_all(&mut self) {
        for i in 0..self.voices.len() {
            if self.voices[i].gate {
                self.voices[i].gate = false;
                self.retune(i);
            }
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let gain = self.gain;
        let pi = std::f32::consts::PI;
        let fs = self.fs;
        let color_a = one_pole_at(200.0 * semis(s.noise_color * 84.0), fs);
        let bright_a = one_pole_at(400.0 * semis(s.bank.brightness * 72.0), fs);
        let rise = 1.0 / ((0.001 + 0.5 * s.noise_attack * s.noise_attack) * fs);
        let fall = (-1.0 / ((0.005 + 2.0 * s.noise_decay * s.noise_decay) * fs)).exp();
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CHUNK);
            let mut sym_in = [0.0f32; CHUNK];
            for v in self.voices.iter_mut().filter(|v| v.loud > 0.0) {
                let mut ex = [0.0f32; CHUNK];
                for e in ex.iter_mut().take(len) {
                    let mut x = 0.0;
                    if v.hit < v.contact {
                        // A raised-cosine force pulse, with a little noise in it.
                        let f = 0.5 - 0.5 * (2.0 * pi * v.hit / v.contact).cos();
                        v.hit += 1.0;
                        x += f * v.force * (1.0 + s.mallet_noise * self.noise.sample());
                    }
                    if s.noise > 0.0 && (v.env > 1e-6 || v.attack) {
                        if v.attack && v.gate {
                            v.env += rise * v.peak;
                            if v.env >= v.peak {
                                v.env = v.peak;
                                v.attack = false;
                            }
                        } else {
                            v.attack = false;
                            v.env *= fall;
                        }
                        let w = self.noise.sample();
                        v.noise_lp += color_a * (w - v.noise_lp);
                        x += v.noise_lp * v.env * s.noise * 0.05;
                    }
                    v.lp += bright_a * (x - v.lp);
                    *e = v.lp;
                }
                for x in [&mut v.lp, &mut v.env, &mut v.noise_lp] {
                    if !x.is_finite() || x.abs() < 1e-15 {
                        *x = 0.0;
                    }
                }
                let mut ol = [0.0f32; CHUNK];
                let mut or = [0.0f32; CHUNK];
                v.bank.process(&ex[..len], &mut ol[..len], &mut or[..len]);
                let mut loud = 0.0f32;
                for i in 0..len {
                    let (a, b) = (ol[i] * gain, or[i] * gain);
                    left[start + i] += a;
                    right[start + i] += b;
                    sym_in[i] += ol[i] + or[i];
                    loud = loud.max(a.abs()).max(b.abs());
                }
                v.played = v.played.saturating_add(len as u32);
                let exciting = v.hit < v.contact || v.env > 1e-5;
                if !loud.is_finite() || (!exciting && v.played > 2400 && loud < 1e-5) {
                    v.loud = 0.0;
                    v.gate = false;
                    v.bank.clear();
                } else {
                    v.loud = loud.max(1e-9);
                }
            }
            if self.sym_on {
                for x in sym_in.iter_mut().take(len) {
                    *x *= s.sympathetic;
                }
                let mut sl = [0.0f32; CHUNK];
                let mut sr = [0.0f32; CHUNK];
                self.sym
                    .process(&sym_in[..len], &mut sl[..len], &mut sr[..len]);
                let mut loud = 0.0f32;
                for i in 0..len {
                    left[start + i] += sl[i] * gain;
                    right[start + i] += sr[i] * gain;
                    loud = loud.max(sl[i].abs());
                }
                let ringing = self.voices.iter().any(|v| v.loud > 0.0);
                if !loud.is_finite() || (loud < 1e-6 && !ringing) {
                    self.sym_on = false;
                    self.sym.clear();
                }
            }
            start += len;
        }
        true
    }
}

// --- The Modal Resonator effect ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModalFxSettings {
    pub on: bool,
    /// The body's fundamental as a MIDI note (fractions allowed), 12..108.
    pub note: f32,
    pub bank: BankSettings,
    /// Dry/wet, 0..1.
    pub mix: f32,
    /// The wet signal's level, dB.
    pub gain_db: f32,
}

impl Default for ModalFxSettings {
    fn default() -> Self {
        ModalFxSettings {
            on: true,
            note: 48.0,
            bank: BankSettings {
                kind: ModalKind::String,
                decay: 0.45,
                ..BankSettings::default()
            },
            mix: 0.5,
            gain_db: 0.0,
        }
    }
}

impl ModalFxSettings {
    /// on, note, kind, inharmonicity, material, brightness, decay, position, spread, modes, mix,
    /// gain (dB).
    pub fn to_floats(&self) -> [f32; MODAL_FX_FLOATS] {
        let b = &self.bank;
        [
            self.on as u8 as f32,
            self.note,
            b.kind as u8 as f32,
            b.inharmonicity,
            b.material,
            b.brightness,
            b.decay,
            b.position,
            b.spread,
            b.modes as f32,
            self.mix,
            self.gain_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> ModalFxSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        ModalFxSettings {
            on: at(0) >= 0.5,
            note: at(1).clamp(12.0, 108.0),
            bank: bank_from(v, 2),
            mix: at(10).clamp(0.0, 1.0),
            gain_db: at(11).clamp(-60.0, 24.0),
        }
    }
}

/// The Modal Resonator: the input (both sides summed) excites one bank, heard in stereo
/// through its odd and even modes, mixed with the dry signal and soft-limited.
#[derive(Debug, Clone)]
pub struct ModalFx {
    s: ModalFxSettings,
    bank: ModalBank,
    gain: f32,
    /// The input's brightness low pass.
    lp: f32,
    bright_a: f32,
    quiet: u32,
    fs: f32,
}

impl Default for ModalFx {
    fn default() -> Self {
        Self::new()
    }
}

impl ModalFx {
    pub fn new() -> Self {
        Self::at_rate(FS)
    }

    /// A Modal Resonator at the sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut m = ModalFx {
            s: ModalFxSettings::default(),
            bank: ModalBank::default(),
            gain: 1.0,
            lp: 0.0,
            bright_a: 1.0,
            quiet: 0,
            fs,
        };
        m.set(&ModalFxSettings::default());
        m
    }

    pub fn settings(&self) -> &ModalFxSettings {
        &self.s
    }

    pub fn set(&mut self, s: &ModalFxSettings) {
        self.s = *s;
        self.bank.tune_at(
            crate::fx2::note_hz(s.note) / self.fs,
            &s.bank,
            1.0,
            Drive::Continuous,
            self.fs,
        );
        self.gain = crate::fx::db_to_gain(s.gain_db);
        self.bright_a = one_pole_at(400.0 * semis(s.bank.brightness * 72.0), self.fs);
    }

    /// Lets the ring stop (the transport's stop, or the effect switched off).
    pub fn reset(&mut self) {
        self.bank.clear();
        self.lp = 0.0;
    }

    /// The tail lasts the fundamental's T60 (frames), for the chain to keep running it.
    pub fn tail_frames(&self) -> usize {
        (self.s.bank.t60().min(60.0) * self.fs) as usize
    }

    /// In place, both sides. Switched off it passes the sound and lets its ring go.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            if self.quiet != u32::MAX {
                self.reset();
                self.quiet = u32::MAX;
            }
            return;
        }
        let n = left.len().min(right.len());
        let (dry, wet) = (1.0 - self.s.mix, self.s.mix * self.gain);
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CHUNK);
            let mut input = [0.0f32; CHUNK];
            let mut quiet = true;
            for i in 0..len {
                let x = 0.5 * (left[start + i] + right[start + i]);
                quiet &= x.abs() < 1e-7;
                self.lp += self.bright_a * (x - self.lp);
                input[i] = self.lp;
            }
            if !self.lp.is_finite() || self.lp.abs() < 1e-15 {
                self.lp = 0.0;
            }
            // A long silence after the ring has died: nothing to run.
            if quiet {
                self.quiet = self.quiet.saturating_add(len as u32);
            } else {
                self.quiet = 0;
            }
            let idle = self.quiet as usize > self.tail_frames() + 4800;
            let mut wl = [0.0f32; CHUNK];
            let mut wr = [0.0f32; CHUNK];
            if !idle {
                self.bank
                    .process(&input[..len], &mut wl[..len], &mut wr[..len]);
            }
            for i in 0..len {
                let (l, r) = (&mut left[start + i], &mut right[start + i]);
                *l = *l * dry + super::drum_synth::soft_clip(wl[i] * wet);
                *r = *r * dry + super::drum_synth::soft_clip(wr[i] * wet);
            }
            start += len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn strike(m: &mut Mallet, note: u8, frames: usize) -> (Vec<f32>, Vec<f32>) {
        m.note_on(note, 1.0);
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            m.process(a, b);
        }
        (l, r)
    }

    /// The strongest frequency of `x` between `lo` and `hi` Hz (a plain DFT scan, 1 Hz steps).
    fn strongest(x: &[f32], lo: f32, hi: f32) -> f32 {
        let mut best = (0.0, lo);
        let mut f = lo;
        while f <= hi {
            let w = std::f32::consts::TAU * f / FS;
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, v) in x.iter().enumerate() {
                re += v * (w * i as f32).cos();
                im += v * (w * i as f32).sin();
            }
            let m = re * re + im * im;
            if m > best.0 {
                best = (m, f);
            }
            f += 1.0;
        }
        best.1
    }

    #[test]
    fn ratios_are_the_bodies() {
        assert_eq!(base_ratio(ModalKind::String, 2), 3.0);
        assert_eq!(base_ratio(ModalKind::Pipe, 2), 5.0);
        assert!((base_ratio(ModalKind::Beam, 1) - 2.778).abs() < 0.01);
        assert_eq!(base_ratio(ModalKind::Marimba, 1), 4.0);
        assert!((base_ratio(ModalKind::Membrane, 1) - 1.593).abs() < 0.001);
        assert_eq!(base_ratio(ModalKind::Plate, 1), 2.5);
        for kind in ModalKind::ALL {
            for k in 1..MAX_MODES {
                assert!(
                    base_ratio(kind, k) >= base_ratio(kind, k - 1),
                    "{kind:?} {k}"
                );
            }
        }
    }

    #[test]
    fn inharmonicity_stretches_and_squeezes() {
        let h = stretched_ratio(ModalKind::String, 9, 0.0);
        assert_eq!(h, 10.0);
        assert!(stretched_ratio(ModalKind::String, 9, 0.5) > 10.5);
        assert!(stretched_ratio(ModalKind::String, 9, -0.5) < 9.5);
        assert!(stretched_ratio(ModalKind::String, 63, -1.0) >= 32.0);
        // The fundamental barely moves.
        assert!((stretched_ratio(ModalKind::String, 0, 1.0) - 1.0).abs() < 0.02);
    }

    #[test]
    fn q_gives_the_t60() {
        // A band pass at 440 Hz with the Q for a 1 s T60 falls 60 dB in about a second.
        let f = 440.0 / FS;
        let mut b = ModalBank::default();
        b.set_mode(0, f, q_for_t60(f, 1.0), 1.0, 1.0);
        let mut x = vec![0.0; 128];
        x[0] = 1.0;
        let mut l = vec![0.0; 48_000 + 128];
        let mut r = vec![0.0; 48_000 + 128];
        let zeros = [0.0f32; 128];
        for (k, (a, c)) in l.chunks_mut(128).zip(r.chunks_mut(128)).enumerate() {
            b.process(if k == 0 { &x } else { &zeros[..a.len()] }, a, c);
        }
        let early = peak(&l[0..2000]);
        let late = peak(&l[47_000..48_000]);
        let db = 20.0 * (late / early).log10();
        assert!((db + 60.0).abs() < 4.0, "{db}");
    }

    #[test]
    fn material_tilts_the_decay() {
        assert!(material_decay(4.0, 0.0) < 0.2);
        assert!((material_decay(4.0, 0.75) - 1.0).abs() < 1e-6);
        assert!(material_decay(4.0, 1.0) > 1.0);
    }

    #[test]
    fn the_simd_bank_matches_scalar_filters() {
        let s = BankSettings {
            modes: 10,
            ..BankSettings::default()
        };
        let mut bank = ModalBank::default();
        let n = bank.tune(200.0 / FS, &s, 1.0, Drive::Strike);
        assert_eq!(n, 10);
        let mut input = [0.0f32; 128];
        input[0] = 1.0;
        input[1] = 0.5;
        let mut l = [0.0f32; 128];
        let mut r = [0.0f32; 128];
        bank.process(&input, &mut l, &mut r);
        // The same with stmlib's scalar filter, mode by mode.
        let mut want = [0.0f32; 128];
        for k in 0..n {
            let (gi, lane) = (k / 4, k % 4);
            let g = bank.g[gi][lane];
            let rr = bank.rg[gi][lane] - g;
            let mut f = crate::kinds::drum_synth::Svf::default();
            f.set_g_q(g, 1.0 / rr);
            for i in 0..128 {
                want[i] += bank.al[gi][lane] * f.bp(input[i]);
            }
        }
        for i in 0..128 {
            assert!((l[i] - want[i]).abs() < 1e-5 * (1.0 + want[i].abs()), "{i}");
        }
    }

    #[test]
    fn a_struck_string_rings_at_its_note() {
        let mut m = Mallet::new(4);
        m.set(&MalletSettings {
            bank: BankSettings {
                kind: ModalKind::String,
                decay: 0.6,
                ..BankSettings::default()
            },
            ..MalletSettings::default()
        });
        let (l, r) = strike(&mut m, 57, 24_000);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        let p = peak(&l);
        assert!(p > 0.02 && p < 2.0, "{p}");
        let f = strongest(&l[4800..9600], 150.0, 300.0);
        assert!((f - 220.0).abs() < 3.0, "{f}");
    }

    #[test]
    fn every_body_sounds_at_a_similar_level() {
        let mut levels = vec![];
        for kind in ModalKind::ALL {
            let mut m = Mallet::new(2);
            m.set(&MalletSettings {
                bank: BankSettings {
                    kind,
                    ..BankSettings::default()
                },
                gain_db: 0.0,
                ..MalletSettings::default()
            });
            let (l, _) = strike(&mut m, 60, 9600);
            levels.push(peak(&l));
        }
        let hi = levels.iter().cloned().fold(0.0, f32::max);
        let lo = levels.iter().cloned().fold(9.0, f32::min);
        assert!(lo > 0.05 && hi < 2.0 && hi / lo < 8.0, "{levels:?}");
    }

    #[test]
    fn release_damps_and_voices_end() {
        let s = MalletSettings {
            bank: BankSettings {
                decay: 0.9,
                ..BankSettings::default()
            },
            release: 0.0,
            ..MalletSettings::default()
        };
        let mut m = Mallet::new(2);
        m.set(&s);
        let (held, _) = strike(&mut m, 60, 4800);
        m.note_off(60);
        let mut l = vec![0.0; 48_000];
        let mut r = vec![0.0; 48_000];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            m.process(a, b);
        }
        assert!(peak(&l[9600..]) < peak(&held) * 0.01);
        assert!(!m.active(), "voices free themselves once quiet");
    }

    #[test]
    fn the_pedal_holds_and_bend_retunes() {
        let mut m = Mallet::new(2);
        m.note_on(60, 1.0);
        m.control(crate::EventKind::Cc, 64, 1.0);
        m.note_off(60);
        assert!(m.voices[0].gate && m.voices[0].pedal);
        m.control(crate::EventKind::Cc, 64, 0.0);
        assert!(!m.voices[0].gate);
        let before = m.f0(60);
        m.control(crate::EventKind::Bend, 0, 1.0);
        assert!((m.f0(60) / before - semis(2.0)).abs() < 1e-4);
        m.reset_controls();
        assert_eq!(m.f0(60), before);
    }

    #[test]
    fn velocity_and_stiffness_brighten_the_strike() {
        let s = MalletSettings::default();
        assert!(s.contact(1.0) < s.contact(0.2));
        let hard = MalletSettings {
            stiffness: 1.0,
            ..s
        };
        assert!(hard.contact(1.0) < 0.0002 * FS);
    }

    #[test]
    fn noise_exciter_sustains_a_bowed_sound() {
        let mut m = Mallet::new(2);
        m.set(&MalletSettings {
            mallet: 0.0,
            noise: 1.0,
            noise_attack: 0.2,
            noise_decay: 1.0,
            ..MalletSettings::default()
        });
        let (l, _) = strike(&mut m, 60, 48_000);
        // Rises: the first few ms quieter than later.
        assert!(rms(&l[..240]) < rms(&l[9600..14_400]));
        assert!(rms(&l[24_000..28_800]) > 1e-4);
    }

    #[test]
    fn sympathetic_strings_ring_along() {
        let base = MalletSettings {
            bank: BankSettings {
                kind: ModalKind::String,
                decay: 0.3,
                ..BankSettings::default()
            },
            release: 0.0,
            ..MalletSettings::default()
        };
        let run = |sym: f32| {
            let mut m = Mallet::new(4);
            m.set(&MalletSettings {
                sympathetic: sym,
                ..base
            });
            // An octave below primes a string; then the upper note is struck and let go.
            m.note_on(48, 1.0);
            m.note_off(48);
            let (l, _) = strike(&mut m, 60, 48_000);
            l
        };
        let dry = run(0.0);
        let wet = run(1.0);
        assert!(wet.iter().all(|v| v.is_finite()));
        // After the struck voice has died, the sympathetic strings still sound.
        assert!(rms(&wet[36_000..]) > 3.0 * rms(&dry[36_000..]).max(1e-7));
    }

    #[test]
    fn settings_round_trip() {
        let m = MalletSettings {
            bank: BankSettings {
                kind: ModalKind::Plate,
                inharmonicity: -0.3,
                modes: 48,
                ..BankSettings::default()
            },
            sympathetic: 0.4,
            tune: -12.0,
            ..MalletSettings::default()
        };
        assert_eq!(MalletSettings::from_floats(&m.to_floats()), m);
        let f = ModalFxSettings::default();
        assert_eq!(ModalFxSettings::from_floats(&f.to_floats()), f);
        let wild = MalletSettings::from_floats(&[f32::NAN, 9.0, 2.0, 0.0, 0.0, 0.0, 0.0, 999.0]);
        assert_eq!(wild.bank.kind, ModalKind::String);
        assert_eq!(wild.bank.inharmonicity, 1.0);
        assert_eq!(wild.bank.modes, MAX_MODES);
    }

    #[test]
    fn the_effect_resonates_and_stays_bounded() {
        let mut fx = ModalFx::new();
        fx.set(&ModalFxSettings {
            mix: 1.0,
            bank: BankSettings {
                decay: 1.0,
                ..ModalFxSettings::default().bank
            },
            ..ModalFxSettings::default()
        });
        let mut noise = Noise(7);
        let mut l: Vec<f32> = (0..96_000).map(|_| noise.sample()).collect();
        let mut r = l.clone();
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            fx.process(a, b);
        }
        assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() <= 1.0));
        assert!(rms(&l[48_000..]) > 0.01);
        // Its strongest tone is the note (C3, 130.8 Hz).
        let f = strongest(&l[48_000..52_800], 100.0, 160.0);
        assert!((f - 130.8).abs() < 3.0, "{f}");
    }

    #[test]
    fn the_effect_passes_dry_when_mix_is_zero() {
        let mut fx = ModalFx::new();
        fx.set(&ModalFxSettings {
            mix: 0.0,
            ..ModalFxSettings::default()
        });
        let mut l: Vec<f32> = (0..256).map(|i| (i as f32 * 0.1).sin()).collect();
        let want = l.clone();
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        assert_eq!(l, want);
    }

    /// 64 tracks, each a Mallet playing a chord of four (32 modes each): within budget even
    /// unoptimised, so nothing pathological.
    #[test]
    fn timing_sanity() {
        let mut ms: Vec<Mallet> = (0..64).map(|_| Mallet::new(8)).collect();
        for m in ms.iter_mut() {
            for n in [48, 52, 55, 60] {
                m.note_on(n, 0.8);
            }
        }
        let mut l = vec![0.0; 128];
        let mut r = vec![0.0; 128];
        let start = std::time::Instant::now();
        for _ in 0..375 {
            for m in ms.iter_mut() {
                m.process(&mut l, &mut r);
            }
        }
        let secs = start.elapsed().as_secs_f32();
        assert!(secs < 30.0, "{secs}");
    }
}
