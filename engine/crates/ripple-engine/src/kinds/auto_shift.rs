//! Auto Shift: pitch correction. It follows the pitch of a voice or a lead line, finds the
//! nearest note of a scale (a root and a scale, or every semitone), and moves the sound there,
//! quickly (the hard, stepped effect at a retune time of 0) or gently. Amount sets how much of
//! the correction is applied; Transpose and Fine move the whole result; Vibrato adds its own
//! sine on top. The shifting itself is Shifter's pitch engine ([`crate::shifter`]: two
//! overlapping grains, each started where it best continues the other).
//!
//! The pitch is found by YIN ([`PitchTracker`], shared with the Vocoder's pitch-tracking
//! carrier) on a 12 kHz copy of the input, every 256 frames.
//!
//! **MIDI sidechain** (MIDI on): the notes it hears set the target instead of the scale (the
//! last one still held; with none held it lets go), the voice moved to that note in its nearest
//! octave. On an instrument track the notes are the track's own; on an audio track, those of
//! its MIDI From ([`crate::chain::KindInfo::notes`]).
//!
//! **Formants**: Formant moves the voice's formants (±12 semitones), and Keep Formants holds them
//! where they were while the pitch moves (else they move with the pitch, as a plain shift does).
//! Either way it works by linear prediction: the input's spectral envelope (LPC, order
//! [`LPC_ORDER`], every 256 frames by the autocorrelation method and Levinson-Durbin) is taken out
//! before the shift (whitening, an FIR) and an envelope put back after it (an all-pole filter):
//! the input's own envelope read at a stretched time scale, which is the same envelope moved up
//! or down in frequency. With neither control in use it is skipped.
//!
//! Sources (published; no code copied):
//! * YIN: A. de Cheveigné and H. Kawahara, "YIN, a fundamental frequency estimator for speech
//!   and music", JASA 111(4), 2002 (the difference function, its cumulative mean normalised
//!   form, the absolute threshold and parabolic interpolation);
//! * the correction as a glide of the shift towards the nearest scale note, its speed set by a
//!   retune time: H. A. Hildebrand's description in US patent 5,973,252 (1999, expired), and
//!   the "Auto Shift" chapter of Ableton's public Live 12 manual for which controls it has;
//! * the shifter: WSOLA (Verhelst & Roelands, ICASSP 1993), as `shifter.rs` cites;
//! * linear prediction and its use to keep or move formants: J. Makhoul, "Linear prediction: a
//!   tutorial review", Proc. IEEE 63(4), 1975 (autocorrelation method, Levinson-Durbin); the
//!   source-filter shift as in Zölzer (ed.), *DAFX*, 2nd ed., ch. 8 ("formant preservation");
//! * the MIDI sidechain and formant controls: the "Auto Shift" chapter of Ableton's public
//!   Live 12 manual.
//!
//! Its rings are made with the device (control side); nothing is allocated after.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::shifter::{ShiftMode, Shifter, ShifterLines, ShifterSettings};

/// Its code: saved by the page in songs (`core/devices/auto-shift.js` has the same). Never
/// change it.
pub const CODE: u16 = 90;
pub const FLOATS: usize = AUTO_SHIFT_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/autoShift.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 90,
    key: "autoShift",
    name: "Auto Shift",
    role: crate::chain::Role::Audio,
    about: "Pitch correction for voices and lead lines. It follows the pitch, finds the nearest note of a scale and moves the sound there, at once for the hard stepped effect or over a retune time. It can follow the notes held on another track instead of a scale, and Formant keeps the voice’s character when it moves.",
    fields: &[
        Field::flag("on", "On", true),
        Field::int("root", "Root", 0.0, 11.0, 0.0),
        Field::choice("scale", "Scale", &["chromatic", "major", "minor", "harmonicMinor", "melodicMinor", "dorian", "phrygian", "lydian", "mixolydian", "majorPentatonic", "minorPentatonic", "blues"], 0),
        Field::linear("retune", "Retune", 0.0, 500.0, 20.0, "ms")
            .param("Auto Shift retune"),
        Field::linear("amount", "Amount", 0.0, 1.0, 1.0, "%")
            .param("Auto Shift amount"),
        Field::int("semis", "Transpose", -12.0, 12.0, 0.0)
            .with_unit("st")
            .param("Auto Shift transpose"),
        Field::linear("cents", "Cents", -50.0, 50.0, 0.0, ""),
        Field::linear("vibrato", "Vibrato", 0.0, 1.0, 0.0, "st")
            .param("Auto Shift vibrato"),
        Field::linear("vibratoRate", "Vibrato Rate", 0.5, 12.0, 5.5, ""),
        Field::linear("low", "Low", 50.0, 500.0, 70.0, ""),
        Field::linear("high", "High", 105.0, 1500.0, 1000.0, ""),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Auto Shift dry/wet"),
        Field::flag("midi", "Midi", false),
        Field::linear("formant", "Formant", -12.0, 12.0, 0.0, "st")
            .param("Auto Shift formant"),
        Field::flag("keep", "Keep", false),
    ],
    param_order: &["amount", "retune", "semis", "vibrato", "mix", "formant"],
    presets: &[
        ("Hard Tune", &[("retune", Value::Num(0.0)), ("scale", Value::Name("major"))]),
        ("Natural Correction", &[("retune", Value::Num(80.0)), ("amount", Value::Num(0.8)), ("scale", Value::Name("chromatic"))]),
        ("Minor Robot", &[("retune", Value::Num(0.0)), ("scale", Value::Name("minorPentatonic")), ("root", Value::Num(9.0))]),
        ("Octave Down Voice", &[("semis", Value::Num(-12.0)), ("amount", Value::Num(0.5))]),
        ("Wide Vibrato", &[("retune", Value::Num(40.0)), ("vibrato", Value::Num(0.5)), ("vibratoRate", Value::Num(5.0))]),
        ("Natural Octave Down", &[("semis", Value::Num(-12.0)), ("keep", Value::Flag(true))]),
        ("Played Harmony", &[("midi", Value::Flag(true)), ("retune", Value::Num(0.0))]),
    ],
    check: Check {
        card: "auto-shift",
        heard: &[],
    },
    round_trip: Some(|v| AutoShiftSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "autoShift", FLOATS, Role::Audio, |m| {
    Box::new(AutoShiftUnit(AutoShift::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.notes()
.bench("Auto Shift (C major, fast retune, vibrato)", || {
    AutoShiftSettings {
        scale: 1,
        vibrato: 0.3,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub struct AutoShiftUnit(AutoShift);

impl Unit for AutoShiftUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&AutoShiftSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn notes(&mut self, events: &[crate::NoteEvent]) {
        self.0.notes(events);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.s.on {
            4800
        } else {
            0
        }
    }
}

// ---- The pitch tracker (YIN on a 12 kHz copy) ----

/// The copy's rate, Hz: every 4th frame at 48 kHz (every `fs / COPY_RATE`th at any rate).
const COPY_RATE: f32 = 12_000.0;
/// The copy's ring, the frames each look compares, and how often it looks (input frames).
const RING: usize = 512;
const WINDOW: usize = 192;
pub const HOP: usize = 256;
/// The longest period looked for (frames of the copy: 60 Hz).
const MAX_LAG: usize = RING - WINDOW - 2;

/// Follows the pitch of what it hears ([`PitchTracker::push`] each frame). Its last estimate is
/// [`PitchTracker::pitch`]; it allocates nothing.
#[derive(Debug, Clone)]
pub struct PitchTracker {
    /// The copy is every `decimate`th frame, `rate` Hz.
    decimate: usize,
    rate: f32,
    ring: [f32; RING],
    write: usize,
    /// Two one-pole low passes before the copy is taken (about 2 kHz).
    lp: [f32; 2],
    a: f32,
    count: usize,
    /// Its range, Hz.
    low: f32,
    high: f32,
    hz: f32,
    clarity: f32,
    voiced: bool,
}

impl Default for PitchTracker {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl PitchTracker {
    /// One following what it hears at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let decimate = ((fs / COPY_RATE).round() as usize).max(1);
        Self {
            decimate,
            rate: fs / decimate as f32,
            ring: [0.0; RING],
            write: 0,
            lp: [0.0; 2],
            a: ripple_dsp::smooth::one_pole_at(2000.0, fs),
            count: 0,
            low: 60.0,
            high: 1000.0,
            hz: 0.0,
            clarity: 0.0,
            voiced: false,
        }
    }

    /// Looks only between `low` and `high` Hz (60..1500).
    pub fn range(&mut self, low: f32, high: f32) {
        self.low = low.clamp(self.rate / MAX_LAG as f32, 1500.0);
        self.high = high.clamp(self.low * 1.5, 1500.0);
    }

    /// One input frame; true when a new estimate is made.
    #[inline]
    pub fn push(&mut self, x: f32) -> bool {
        self.lp[0] += self.a * (x - self.lp[0]);
        self.lp[1] += self.a * (self.lp[0] - self.lp[1]);
        self.count += 1;
        if self.count.is_multiple_of(self.decimate) {
            self.ring[self.write] = self.lp[1];
            self.write = (self.write + 1) % RING;
        }
        if self.count >= HOP {
            self.count = 0;
            crate::fx2::flush(&mut self.lp[0]);
            crate::fx2::flush(&mut self.lp[1]);
            self.look();
            return true;
        }
        false
    }

    /// The last estimate, Hz, when what it hears has a clear pitch.
    pub fn pitch(&self) -> Option<f32> {
        self.voiced.then_some(self.hz)
    }

    /// How clear the last estimate was, 0..1 (0: no pitch at all).
    pub fn clarity(&self) -> f32 {
        self.clarity
    }

    fn look(&mut self) {
        // The copy in time order, oldest first.
        let mut x = [0.0f32; RING];
        let (a, b) = self.ring.split_at(self.write);
        x[..b.len()].copy_from_slice(b);
        x[b.len()..].copy_from_slice(a);
        let (lo, hi) = (
            ((self.rate / self.high) as usize).max(2),
            ((self.rate / self.low).ceil() as usize).min(MAX_LAG),
        );
        let x = &x[RING - WINDOW - hi - 2..];
        let energy: f32 = x[..WINDOW + hi].iter().map(|v| v * v).sum::<f32>();
        if energy < 1e-6 * (WINDOW + hi) as f32 {
            self.voiced = false;
            self.clarity = 0.0;
            return;
        }
        match yin(x, WINDOW, lo, hi) {
            Some((lag, clear)) => {
                self.hz = self.rate / lag;
                self.clarity = clear;
                self.voiced = true;
            }
            None => {
                self.voiced = false;
                self.clarity = 0.0;
            }
        }
    }
}

/// YIN over `x` (at least `w + hi + 2` frames): the period in frames (fractional) between `lo`
/// and `hi`, and how clear it is (1 - its aperiodicity), or `None` with no dip under the
/// threshold.
pub fn yin(x: &[f32], w: usize, lo: usize, hi: usize) -> Option<(f32, f32)> {
    const THRESHOLD: f32 = 0.2;
    const MOST: usize = MAX_LAG + 2;
    let hi = hi.min(MOST - 2).min(x.len().saturating_sub(w + 2));
    if lo + 2 >= hi {
        return None;
    }
    let mut dn = [1.0f32; MOST];
    let mut sum = 0.0f32;
    for tau in 1..=hi + 1 {
        let mut s = 0.0f32;
        for j in 0..w {
            let e = x[j] - x[j + tau];
            s += e * e;
        }
        sum += s;
        dn[tau] = if sum > 0.0 { s * tau as f32 / sum } else { 1.0 };
    }
    let mut tau = lo.max(2);
    while tau < hi {
        if dn[tau] < THRESHOLD {
            while tau + 1 < hi && dn[tau + 1] < dn[tau] {
                tau += 1;
            }
            let (a, b, c) = (dn[tau - 1], dn[tau], dn[tau + 1]);
            let den = a - 2.0 * b + c;
            let shift = if den.abs() > 1e-9 {
                (0.5 * (a - c) / den).clamp(-1.0, 1.0)
            } else {
                0.0
            };
            return Some((tau as f32 + shift, (1.0 - b).clamp(0.0, 1.0)));
        }
        tau += 1;
    }
    None
}

// ---- Settings ----

pub const AUTO_SHIFT_FLOATS: usize = 15;

/// The scales, as twelve bits from the root (bit k: k semitones up is in it), in the page's
/// order (`core/devices/auto-shift.js` AUTO_SHIFT_SCALES).
pub const SCALES: [u16; 12] = [
    0xFFF, // chromatic
    0xAB5, // major
    0x5AD, // natural minor
    0x9AD, // harmonic minor
    0xAAD, // melodic minor
    0x6AD, // dorian
    0x5AB, // phrygian
    0xAD5, // lydian
    0x6B5, // mixolydian
    0x295, // major pentatonic
    0x4A9, // minor pentatonic
    0x4E9, // blues
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoShiftSettings {
    pub on: bool,
    /// The scale's root (0 C .. 11 B) and which scale ([`SCALES`]).
    pub root: u32,
    pub scale: u32,
    /// How long a correction takes, ms (0: at once).
    pub retune_ms: f32,
    /// How much of the correction is applied, 0..1.
    pub amount: f32,
    /// Moves the result: semitones (-12..12) and cents (-50..50).
    pub semis: f32,
    pub cents: f32,
    /// Vibrato depth (semitones, 0..1) and rate (Hz, 0.5..12).
    pub vibrato: f32,
    pub vibrato_hz: f32,
    /// The range the pitch is looked for in, Hz.
    pub low: f32,
    pub high: f32,
    pub mix: f32,
    /// MIDI sidechain: the notes it hears set the target.
    pub midi: bool,
    /// Formant shift, semitones (-12..12).
    pub formant: f32,
    /// Formants stay where they were while the pitch moves.
    pub keep: bool,
}

impl Default for AutoShiftSettings {
    fn default() -> Self {
        Self {
            on: true,
            root: 0,
            scale: 0,
            retune_ms: 20.0,
            amount: 1.0,
            semis: 0.0,
            cents: 0.0,
            vibrato: 0.0,
            vibrato_hz: 5.5,
            low: 70.0,
            high: 1000.0,
            mix: 1.0,
            midi: false,
            formant: 0.0,
            keep: false,
        }
    }
}

impl AutoShiftSettings {
    /// on, root, scale, retune (ms), amount, semitones, cents, vibrato, vibrato rate (Hz), low
    /// (Hz), high (Hz), mix, MIDI, formant (semitones), keep formants.
    pub fn to_floats(&self) -> [f32; AUTO_SHIFT_FLOATS] {
        [
            self.on as u32 as f32,
            self.root as f32,
            self.scale as f32,
            self.retune_ms,
            self.amount,
            self.semis,
            self.cents,
            self.vibrato,
            self.vibrato_hz,
            self.low,
            self.high,
            self.mix,
            self.midi as u32 as f32,
            self.formant,
            self.keep as u32 as f32,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let low = at(9).clamp(50.0, 500.0);
        Self {
            on: at(0) >= 0.5,
            root: at(1).round().clamp(0.0, 11.0) as u32,
            scale: at(2).round().clamp(0.0, (SCALES.len() - 1) as f32) as u32,
            retune_ms: at(3).clamp(0.0, 500.0),
            amount: at(4).clamp(0.0, 1.0),
            semis: at(5).round().clamp(-12.0, 12.0),
            cents: at(6).clamp(-50.0, 50.0),
            vibrato: at(7).clamp(0.0, 1.0),
            vibrato_hz: at(8).clamp(0.5, 12.0),
            low,
            high: at(10).clamp(low * 1.5, 1500.0),
            mix: at(11).clamp(0.0, 1.0),
            midi: at(12) >= 0.5,
            formant: at(13).clamp(-12.0, 12.0),
            keep: at(14) >= 0.5,
        }
    }
}

// ---- Pure arithmetic ----

/// A frequency as a MIDI note (fractional).
pub fn note_of(hz: f32) -> f32 {
    69.0 + 12.0 * (hz.max(1.0) / 440.0).log2()
}

/// The note of the scale (`root`, `mask` as [`SCALES`]) nearest to `note` (fractional); on a
/// tie, the lower.
pub fn nearest_in_scale(note: f32, root: u32, mask: u16) -> f32 {
    let mask = mask | 1;
    let centre = note.round() as i32;
    let mut best = centre as f32;
    let mut gap = f32::MAX;
    for d in -6..=6 {
        let p = centre + d;
        if mask & (1 << (p - root as i32).rem_euclid(12)) == 0 {
            continue;
        }
        let g = (p as f32 - note).abs();
        if g < gap - 1e-6 {
            gap = g;
            best = p as f32;
        }
    }
    best
}

/// How far a glide with time constant `ms` moves over `n` frames (1: all the way), at the
/// standard rate.
pub fn retune_step(ms: f32, n: usize) -> f32 {
    retune_step_at(ms, n, crate::SAMPLE_RATE as f32)
}

/// [`retune_step`] at sample rate `fs`.
pub fn retune_step_at(ms: f32, n: usize, fs: f32) -> f32 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-(n as f32) / (ms * 0.001 * fs)).exp()
    }
}

/// The correction that takes `note` (fractional) to MIDI note `target` in its nearest octave.
pub fn to_note(note: f32, target: u8) -> f32 {
    let d = target as f32 - note;
    d - 12.0 * (d / 12.0).round()
}

/// The LPC order the formant control uses.
pub const LPC_ORDER: usize = 24;
/// The analysis window, frames, and the ring it is read from (room for a stretch of 2).
const LPC_WINDOW: usize = 1024;
const LPC_RING: usize = 4096;

/// Levinson-Durbin: the prediction coefficients `a[1..=p]` (a[0] = 1) of an autocorrelation
/// `r[0..=p]`, and the prediction error's power. A silent input gives a = (1, 0, ...).
pub fn levinson(r: &[f32; LPC_ORDER + 1], a: &mut [f32; LPC_ORDER + 1]) -> f32 {
    *a = [0.0; LPC_ORDER + 1];
    a[0] = 1.0;
    let mut err = r[0];
    if err <= 1e-9 {
        return 0.0;
    }
    let mut tmp = [0.0f32; LPC_ORDER + 1];
    for i in 1..=LPC_ORDER {
        let mut acc = r[i];
        for j in 1..i {
            acc += a[j] * r[i - j];
        }
        let k = (-acc / err).clamp(-0.999, 0.999);
        tmp[..i].copy_from_slice(&a[..i]);
        for j in 1..i {
            a[j] = tmp[j] + k * tmp[i - j];
        }
        a[i] = k;
        err *= 1.0 - k * k;
        if err <= 1e-12 {
            break;
        }
    }
    err
}

/// The formant stage: the whitening and colouring filters and their analysis.
pub struct Formants {
    ring: Box<[f32]>,
    write: usize,
    count: usize,
    win: Box<[f32]>,
    /// The input's envelope (whitening) and the one put back (colouring), and the gain
    /// between them.
    a_in: [f32; LPC_ORDER + 1],
    a_out: [f32; LPC_ORDER + 1],
    gain: f32,
    /// Per channel: the whitening FIR's past inputs and the colouring filter's past outputs.
    fir: [[f32; LPC_ORDER]; 2],
    iir: [[f32; LPC_ORDER]; 2],
}

impl Formants {
    fn new() -> Self {
        let mut a = [0.0; LPC_ORDER + 1];
        a[0] = 1.0;
        Self {
            ring: vec![0.0; LPC_RING].into_boxed_slice(),
            write: 0,
            count: 0,
            win: (0..LPC_WINDOW)
                .map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / LPC_WINDOW as f32).cos())
                .collect(),
            a_in: a,
            a_out: a,
            gain: 1.0,
            fir: [[0.0; LPC_ORDER]; 2],
            iir: [[0.0; LPC_ORDER]; 2],
        }
    }

    fn clear(&mut self) {
        self.fir = [[0.0; LPC_ORDER]; 2];
        self.iir = [[0.0; LPC_ORDER]; 2];
    }

    /// The envelope of the window read `stretch` times faster (formants moved up by it).
    fn analyse(&self, stretch: f32, a: &mut [f32; LPC_ORDER + 1]) -> f32 {
        let mask = LPC_RING - 1;
        let mut x = [0.0f32; LPC_WINDOW];
        for (i, v) in x.iter_mut().enumerate() {
            let back = (LPC_WINDOW - 1 - i) as f32 * stretch + 1.0;
            let w = back as usize;
            let t = back - w as f32;
            let p = self.ring[self.write.wrapping_sub(w) & mask];
            let q = self.ring[self.write.wrapping_sub(w + 1) & mask];
            *v = (p + (q - p) * t) * self.win[i];
        }
        let mut r = [0.0f32; LPC_ORDER + 1];
        for (lag, rv) in r.iter_mut().enumerate() {
            let mut acc = 0.0f32;
            for j in lag..LPC_WINDOW {
                acc += x[j] * x[j - lag];
            }
            *rv = acc;
        }
        // A touch of white noise and lag windowing keep the filter well-behaved.
        r[0] *= 1.0 + 1e-4;
        for (lag, rv) in r.iter_mut().enumerate().skip(1) {
            let g = lag as f32 * 0.002;
            *rv *= (-0.5 * g * g).exp();
        }
        levinson(&r, a)
    }

    /// Takes in one frame of the (mono) input; every 256 frames the envelopes are found again,
    /// the put-back one stretched by `stretch`.
    #[inline]
    fn listen(&mut self, x: f32, stretch: f32) {
        self.ring[self.write] = x;
        self.write = (self.write + 1) & (LPC_RING - 1);
        self.count += 1;
        if self.count >= HOP {
            self.count = 0;
            let (mut a, mut b) = ([0.0; LPC_ORDER + 1], [0.0; LPC_ORDER + 1]);
            let e_in = self.analyse(1.0, &mut a);
            let e_out = self.analyse(stretch, &mut b);
            if e_in > 1e-9 && e_out > 1e-9 {
                self.a_in = a;
                self.a_out = b;
                self.gain = (e_out / e_in).sqrt().clamp(0.1, 10.0);
            }
        }
    }

    /// Takes the envelope out of channel `c`'s frame.
    #[inline]
    fn whiten(&mut self, c: usize, x: f32) -> f32 {
        let h = &mut self.fir[c];
        let mut y = x;
        for j in 0..LPC_ORDER {
            y += self.a_in[j + 1] * h[j];
        }
        h.copy_within(0..LPC_ORDER - 1, 1);
        h[0] = x;
        y
    }

    /// Puts the (moved) envelope back on channel `c`'s frame.
    #[inline]
    fn colour(&mut self, c: usize, e: f32) -> f32 {
        let h = &mut self.iir[c];
        let mut y = e * self.gain;
        for j in 0..LPC_ORDER {
            y -= self.a_out[j + 1] * h[j];
        }
        let y = if y.is_finite() { y.clamp(-8.0, 8.0) } else { 0.0 };
        h.copy_within(0..LPC_ORDER - 1, 1);
        h[0] = y;
        y
    }
}

// ---- The DSP ----

/// Frames between updates of the shift.
const STEP: usize = 64;

pub struct AutoShift {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: AutoShiftSettings,
    tracker: PitchTracker,
    shifter: Shifter,
    formants: Formants,
    /// MIDI sidechain: the notes held, the one it aims at.
    held: [bool; 128],
    target: Option<u8>,
    /// The correction aimed at and applied now, semitones.
    aim: f32,
    corr: f32,
    vib: f32,
}

impl Default for AutoShift {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoShift {
    /// Makes its rings at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// Makes its rings for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let mut shifter = Shifter::at_rate(fs);
        drop(shifter.give(Box::new(ShifterLines::at_rate(fs))));
        let mut a = Self {
            fs,
            s: AutoShiftSettings::default(),
            tracker: PitchTracker::at_rate(fs),
            shifter,
            formants: Formants::new(),
            held: [false; 128],
            target: None,
            aim: 0.0,
            corr: 0.0,
            vib: 0.0,
        };
        a.set(&AutoShiftSettings::default());
        a
    }

    /// The correction applied now, semitones (for tests and the card).
    pub fn correction(&self) -> f32 {
        self.corr
    }

    pub fn set(&mut self, s: &AutoShiftSettings) {
        if self.formant_stage() != (s.keep || s.formant != 0.0) {
            self.formants.clear();
        }
        if !s.midi {
            self.held = [false; 128];
            self.target = None;
        }
        self.s = *s;
        self.tracker.range(s.low, s.high);
        self.shift(0.0);
    }

    /// The MIDI sidechain's notes for this block: the last one still held is the target.
    pub fn notes(&mut self, events: &[crate::NoteEvent]) {
        if !self.s.midi {
            return;
        }
        for e in events.iter().filter(|e| e.is_note()) {
            let p = e.pitch & 127;
            self.held[p as usize] = e.on;
            if e.on {
                self.target = Some(p);
            } else if self.target == Some(p) {
                self.target = (0..128u8).rev().find(|&q| self.held[q as usize]);
            }
        }
    }

    /// The note it aims at (MIDI sidechain), for tests and the card.
    pub fn target(&self) -> Option<u8> {
        self.target
    }

    fn formant_stage(&self) -> bool {
        self.s.keep || self.s.formant != 0.0
    }

    fn shift(&mut self, semis: f32) {
        let s = self.s;
        self.shifter.set(&ShifterSettings {
            on: s.on,
            mode: ShiftMode::Pitch,
            semis: semis.clamp(-24.0, 24.0),
            fine: 0.0,
            window_ms: 30.0,
            // With the formant stage, the dry sound is mixed after it.
            mix: if self.formant_stage() { 1.0 } else { s.mix },
            ..ShifterSettings::default()
        });
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len().min(right.len());
        let mask = SCALES[s.scale as usize];
        let mut done = 0;
        while done < n {
            let m = (n - done).min(STEP);
            for i in done..done + m {
                if self.tracker.push(0.5 * (left[i] + right[i])) {
                    self.aim = match (self.tracker.pitch(), s.midi, self.target) {
                        (Some(hz), true, Some(t)) => to_note(note_of(hz), t),
                        // MIDI with no note held: let go.
                        (_, true, None) => 0.0,
                        (Some(hz), false, _) => {
                            let note = note_of(hz);
                            nearest_in_scale(note, s.root, mask) - note
                        }
                        // Unvoiced: let go of the correction.
                        (None, ..) => 0.0,
                    };
                }
            }
            self.corr += (self.aim - self.corr) * retune_step_at(s.retune_ms, m, self.fs);
            self.vib = (self.vib + s.vibrato_hz * m as f32 / self.fs).fract();
            let vibrato = s.vibrato * (std::f32::consts::TAU * self.vib).sin();
            let semis = s.amount * self.corr + s.semis + s.cents * 0.01 + vibrato;
            self.shift(semis);
            if self.formant_stage() {
                // Formants moved by Formant, and with the pitch unless kept.
                let moved = s.formant + if s.keep { 0.0 } else { semis };
                let stretch = (moved / 12.0).exp2().clamp(0.5, 2.0);
                let mut dry = [[0.0f32; 2]; STEP];
                for (k, i) in (done..done + m).enumerate() {
                    dry[k] = [left[i], right[i]];
                    self.formants.listen(0.5 * (left[i] + right[i]), stretch);
                    left[i] = self.formants.whiten(0, left[i]);
                    right[i] = self.formants.whiten(1, right[i]);
                }
                self.shifter
                    .process(&mut left[done..done + m], &mut right[done..done + m]);
                for (k, i) in (done..done + m).enumerate() {
                    let (wl, wr) = (self.formants.colour(0, left[i]), self.formants.colour(1, right[i]));
                    left[i] = dry[k][0] + s.mix * (wl - dry[k][0]);
                    right[i] = dry[k][1] + s.mix * (wr - dry[k][1]);
                }
            } else {
                self.shifter
                    .process(&mut left[done..done + m], &mut right[done..done + m]);
            }
            done += m;
        }
        crate::fx2::flush(&mut self.corr);
    }
}

#[cfg(test)]
const FS: f32 = crate::SAMPLE_RATE as f32;

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.5 * (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect()
    }

    /// The pitch of `x` by counting upward zero crossings.
    fn crossings_hz(x: &[f32]) -> f32 {
        let ups: Vec<usize> = (1..x.len()).filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0).collect();
        (ups.len() - 1) as f32 * FS / (ups[ups.len() - 1] - ups[0]) as f32
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = AutoShiftSettings {
            root: 9,
            scale: 2,
            semis: -3.0,
            ..Default::default()
        };
        assert_eq!(AutoShiftSettings::from_floats(&s.to_floats()), s);
        let w = AutoShiftSettings::from_floats(&[1.0, 40.0, 99.0, -5.0, 2.0, 0.4]);
        assert_eq!((w.root, w.scale, w.retune_ms, w.amount), (11, 11, 0.0, 1.0));
        assert_eq!(w.semis, 0.0);
        assert!(w.high >= w.low * 1.5);
    }

    #[test]
    fn scales_and_nearest_notes() {
        let bits = |list: &[u32]| list.iter().fold(0u16, |m, k| m | 1 << k);
        assert_eq!(SCALES[1], bits(&[0, 2, 4, 5, 7, 9, 11]));
        assert_eq!(SCALES[2], bits(&[0, 2, 3, 5, 7, 8, 10]));
        assert_eq!(SCALES[3], bits(&[0, 2, 3, 5, 7, 8, 11]));
        assert_eq!(SCALES[4], bits(&[0, 2, 3, 5, 7, 9, 11]));
        assert_eq!(SCALES[5], bits(&[0, 2, 3, 5, 7, 9, 10]));
        assert_eq!(SCALES[6], bits(&[0, 1, 3, 5, 7, 8, 10]));
        assert_eq!(SCALES[7], bits(&[0, 2, 4, 6, 7, 9, 11]));
        assert_eq!(SCALES[8], bits(&[0, 2, 4, 5, 7, 9, 10]));
        assert_eq!(SCALES[9], bits(&[0, 2, 4, 7, 9]));
        assert_eq!(SCALES[10], bits(&[0, 3, 5, 7, 10]));
        assert_eq!(SCALES[11], bits(&[0, 3, 5, 6, 7, 10]));
        // C major: C#+0.3 (61.3) goes to D (62); 61.0 ties to C (60).
        assert_eq!(nearest_in_scale(61.3, 0, SCALES[1]), 62.0);
        assert_eq!(nearest_in_scale(61.0, 0, SCALES[1]), 60.0);
        assert_eq!(nearest_in_scale(60.4, 0, SCALES[0]), 60.0);
        // A minor pentatonic around 70 (A#): A (69).
        assert_eq!(nearest_in_scale(70.2, 9, SCALES[10]), 69.0);
        assert!((note_of(440.0) - 69.0).abs() < 1e-5);
        assert_eq!(retune_step(0.0, 64), 1.0);
    }

    #[test]
    fn the_tracker_finds_the_pitch() {
        for f in [82.4f32, 196.0, 440.0, 880.0] {
            let mut t = PitchTracker::default();
            for v in sine(f, 9600) {
                t.push(v);
            }
            let hz = t.pitch().expect("a pitch");
            assert!((note_of(hz) - note_of(f)).abs() < 0.15, "{f}: {hz}");
        }
        let mut t = PitchTracker::default();
        let mut n = crate::fx2::Noise(7);
        for _ in 0..9600 {
            t.push(0.3 * n.sample());
        }
        assert!(t.pitch().is_none() || t.clarity() < 0.85);
        let mut t = PitchTracker::default();
        for _ in 0..9600 {
            t.push(0.0);
        }
        assert!(t.pitch().is_none());
    }

    #[test]
    fn an_out_of_tune_note_is_pulled_onto_the_scale() {
        // 452 Hz is A4 + 47 cents: chromatic correction brings it to 440.
        let mut a = AutoShift::new();
        a.set(&AutoShiftSettings {
            retune_ms: 0.0,
            ..Default::default()
        });
        let mut l = sine(452.0, 48_000);
        let mut r = l.clone();
        for (x, y) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            a.process(x, y);
        }
        assert!((a.correction() + 0.47).abs() < 0.1, "{}", a.correction());
        let hz = crossings_hz(&l[24_000..]);
        assert!((hz - 440.0).abs() < 4.0, "{hz}");
        // Amount 0 leaves it where it was.
        let mut a = AutoShift::new();
        a.set(&AutoShiftSettings {
            amount: 0.0,
            ..Default::default()
        });
        let mut l = sine(452.0, 48_000);
        let mut r = l.clone();
        for (x, y) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            a.process(x, y);
        }
        assert!((crossings_hz(&l[24_000..]) - 452.0).abs() < 4.0);
    }

    #[test]
    fn the_midi_sidechain_sets_the_note() {
        // 452 Hz (A4 + 47 cents) with G4 (67) held: it goes to 392 Hz; let go, it is left alone.
        let mut a = AutoShift::new();
        a.set(&AutoShiftSettings { retune_ms: 0.0, midi: true, ..Default::default() });
        a.notes(&[crate::NoteEvent::note(0, true, 67, 0.8)]);
        assert_eq!(a.target(), Some(67));
        let mut l = sine(452.0, 48_000);
        let mut r = l.clone();
        for (x, y) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            a.process(x, y);
        }
        let hz = crossings_hz(&l[24_000..]);
        assert!((hz - 392.0).abs() < 4.0, "{hz}");
        // An octave away is the nearest octave.
        assert!((to_note(69.47, 43) - (-2.47)).abs() < 1e-3);
        a.notes(&[crate::NoteEvent::note(0, false, 67, 0.0)]);
        assert_eq!(a.target(), None);
        let mut l = sine(452.0, 48_000);
        let mut r = l.clone();
        for (x, y) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            a.process(x, y);
        }
        assert!((crossings_hz(&l[24_000..]) - 452.0).abs() < 4.0);
        // Old songs (12 numbers) have neither.
        let old = AutoShiftSettings::from_floats(&AutoShiftSettings::default().to_floats()[..12]);
        assert!(!old.midi && !old.keep && old.formant == 0.0);
    }

    /// A 150 Hz buzz through a resonance at `formant` Hz.
    fn vowel(formant: f32, n: usize) -> Vec<f32> {
        let w = std::f32::consts::TAU * formant / FS;
        let (r, mut y1, mut y2) = (0.995f32, 0.0f32, 0.0f32);
        (0..n)
            .map(|i| {
                let x = if i % 320 == 0 { 1.0 } else { 0.0 };
                let y = x + 2.0 * r * w.cos() * y1 - r * r * y2;
                y2 = y1;
                y1 = y;
                0.02 * y
            })
            .collect()
    }

    /// The frequency of the strongest of the first 30 harmonics of `f0` in `x`.
    fn loudest_harmonic(x: &[f32], f0: f32) -> f32 {
        (1..30)
            .map(|h| {
                let f = f0 * h as f32;
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (i, &v) in x.iter().enumerate() {
                    let p = std::f64::consts::TAU * f as f64 * i as f64 / FS as f64;
                    re += v as f64 * p.cos();
                    im += v as f64 * p.sin();
                }
                (f, re * re + im * im)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0
    }

    #[test]
    fn keep_formants_holds_the_resonance_while_the_pitch_moves() {
        // Up 7 semitones: a plain shift moves the 1 kHz resonance to 1.5 kHz; kept, it stays.
        let x = vowel(1000.0, 48_000);
        let run = |keep: bool| {
            let mut a = AutoShift::new();
            a.set(&AutoShiftSettings { amount: 0.0, semis: 7.0, keep, ..Default::default() });
            let (mut l, mut r) = (x.clone(), x.clone());
            for (p, q) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
                a.process(p, q);
            }
            assert!(l.iter().all(|v| v.is_finite()));
            loudest_harmonic(&l[24_000..], 150.0 * ratio7())
        };
        let moved = run(false);
        let kept = run(true);
        assert!((moved - 1500.0).abs() < 250.0, "{moved}");
        assert!((kept - 1000.0).abs() < 250.0, "{kept}");
    }

    fn ratio7() -> f32 {
        (7.0f32 / 12.0).exp2()
    }

    #[test]
    fn levinson_finds_a_one_pole_process() {
        // r[k] = 0.9^k: the process x[n] = 0.9 x[n-1] + e, so a1 = -0.9 and the rest 0.
        let mut r = [0.0f32; LPC_ORDER + 1];
        for (k, v) in r.iter_mut().enumerate() {
            *v = 0.9f32.powi(k as i32);
        }
        let mut a = [0.0; LPC_ORDER + 1];
        let e = levinson(&r, &mut a);
        assert!((a[1] + 0.9).abs() < 1e-3 && a[2].abs() < 1e-3, "{a:?}");
        assert!((e - 0.19).abs() < 1e-3);
    }
}
