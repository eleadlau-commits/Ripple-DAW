//! Shifter: a pitch shifter, a frequency shifter and a ring modulator.
//!
//! * **Pitch** reads the input back through two overlapping grains (Hann windows, half a window
//!   apart) whose read heads move at the pitch ratio. Each new grain starts where the input
//!   best matches what the other grain is playing (a short normalised cross-correlation
//!   search), so the splice lands in phase, as in WSOLA (Verhelst & Roelands, "An overlap-add
//!   technique based on waveform similarity (WSOLA) for high quality time-scale modification of
//!   speech", ICASSP 1993) and pitch-synchronous OLA (Moulines & Charpentier, "Pitch-synchronous
//!   waveform processing techniques for text-to-speech synthesis using diphones", Speech
//!   Communication 1990). The window size trades smearing for roughness, as in hardware
//!   shifters.
//! * **Frequency** moves every partial by the same number of Hz (single-sideband modulation):
//!   the analytic signal from a Hilbert transformer made of two chains of four second-order
//!   allpasses (Olli Niemitalo, "Hilbert transform", yehar.com, 2001: the coefficients and
//!   structure, published for free use), multiplied by a complex oscillator. "Wide" shifts the
//!   right channel the other way. Feedback sends the output back in (the barber-pole effect).
//! * **Ring** multiplies by a sine: both sidebands.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::fx::db_to_gain;
use crate::fx2::flush;
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::interp::ring_for;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 19;
/// How many numbers its settings take.
pub const FLOATS: usize = SHIFTER_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/shifter.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 19,
    key: "shifter",
    name: "Shifter",
    role: Role::Audio,
    about: "Shifts pitch, frequency or ring modulates. Pitch mode transposes up to two octaves; Frequency mode moves every partial by the same hertz, for metallic sounds. Feedback and an LFO add motion.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("mode", "Mode", &["pitch", "frequency", "ring"], 0),
        Field::linear("pitch", "Pitch", -24.0, 24.0, 7.0, "st")
            .param("Shifter pitch"),
        Field::linear("fine", "Fine", -50.0, 50.0, 0.0, ""),
        Field::linear("window", "Window", 10.0, 100.0, 50.0, ""),
        Field::linear("freq", "Frequency", -5000.0, 5000.0, 100.0, "Hz")
            .param("Shifter frequency"),
        Field::flag("wide", "Wide", false),
        Field::linear("feedback", "Feedback", 0.0, 0.95, 0.0, ""),
        Field::linear("lfoAmount", "Lfo amount", 0.0, 1.0, 0.0, ""),
        Field::linear("lfoRate", "Lfo rate", 0.01, 20.0, 0.5, ""),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, "")
            .param("Shifter dry/wet"),
    ],
    presets: &[
        ("Octave Up", &[("mode", Value::Name("pitch")), ("pitch", Value::Num(12.0)), ("mix", Value::Num(0.5))]),
        ("Fifth Below", &[("mode", Value::Name("pitch")), ("pitch", Value::Num(-7.0)), ("mix", Value::Num(0.4))]),
        ("Barber Pole", &[("mode", Value::Name("frequency")), ("freq", Value::Num(2.0)), ("feedback", Value::Num(0.6)), ("mix", Value::Num(0.5))]),
        ("Ring Bells", &[("mode", Value::Name("ring")), ("freq", Value::Num(440.0)), ("lfoAmount", Value::Num(0.2)), ("lfoRate", Value::Num(0.3)), ("mix", Value::Num(0.6))]),
    ],
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "shifter", FLOATS, Role::Audio, |m| {
    shifter_unit_at(m.sample_rate)
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// What it rings on for, seconds.
const SHORT_TAIL_S: f32 = 0.5;

/// Shifter: its grain lines made with it.
pub struct ShifterUnit(Shifter);

/// A new Shifter at the standard rate (control side: allocates).
pub fn shifter_unit() -> Box<dyn Unit> {
    shifter_unit_at(SAMPLE_RATE as f32)
}

/// A new Shifter at sample rate `fs` (control side: allocates).
pub fn shifter_unit_at(fs: f32) -> Box<dyn Unit> {
    let mut s = Shifter::at_rate(fs);
    let _ = s.give(Box::new(ShifterLines::at_rate(fs)));
    Box::new(ShifterUnit(s))
}

impl Unit for ShifterUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ShifterSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.on() {
            (SHORT_TAIL_S * self.0.fs) as u64
        } else {
            0
        }
    }
}

/// The numbers the kind reads for these settings (the inverse of `from_floats`).
pub fn shifter_floats(s: &ShifterSettings) -> [f32; FLOATS] {
    let b = |x: bool| x as u32 as f32;
    [
        b(s.on),
        s.mode as u32 as f32,
        s.semis,
        s.fine,
        s.window_ms,
        s.freq,
        b(s.wide),
        s.feedback,
        s.lfo_amount,
        s.lfo_rate,
        s.mix,
    ]
}

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

pub const SHIFTER_FLOATS: usize = 11;
/// The input ring, per channel (a power of two: room for a 4x shift of a 100 ms window).
const RING: usize = 1 << 15;
/// Frames compared when a grain starts, and the shortest a read head may lag the input.
const MATCH: usize = 48;
const MARGIN: f32 = (MATCH + 8) as f32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShiftMode {
    #[default]
    Pitch,
    Frequency,
    Ring,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShifterSettings {
    pub on: bool,
    pub mode: ShiftMode,
    /// Pitch: semitones (-24..24) and cents.
    pub semis: f32,
    pub fine: f32,
    /// Pitch: the grain size, ms.
    pub window_ms: f32,
    /// Frequency and ring: Hz (-5000..5000).
    pub freq: f32,
    /// Frequency: the right channel shifts the other way.
    pub wide: bool,
    /// Frequency: output back to input, 0..0.95.
    pub feedback: f32,
    /// An LFO moving the shift: depth 0..1 (12 semitones or 500 Hz) and rate (Hz).
    pub lfo_amount: f32,
    pub lfo_rate: f32,
    pub mix: f32,
}

impl Default for ShifterSettings {
    fn default() -> Self {
        Self {
            on: false,
            mode: ShiftMode::Pitch,
            semis: 7.0,
            fine: 0.0,
            window_ms: 50.0,
            freq: 100.0,
            wide: false,
            feedback: 0.0,
            lfo_amount: 0.0,
            lfo_rate: 0.5,
            mix: 1.0,
        }
    }
}

impl ShifterSettings {
    /// on, mode (pitch frequency ring), semitones, cents, window (ms), freq (Hz), wide,
    /// feedback, LFO amount, LFO rate (Hz), mix.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < SHIFTER_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            mode: match v[1] as u32 {
                1 => ShiftMode::Frequency,
                2 => ShiftMode::Ring,
                _ => ShiftMode::Pitch,
            },
            semis: v[2].clamp(-24.0, 24.0),
            fine: v[3].clamp(-50.0, 50.0),
            window_ms: v[4].clamp(10.0, 100.0),
            freq: v[5].clamp(-5000.0, 5000.0),
            wide: v[6] != 0.0,
            feedback: v[7].clamp(0.0, 0.95),
            lfo_amount: v[8].clamp(0.0, 1.0),
            lfo_rate: v[9].clamp(0.01, 20.0),
            mix: v[10].clamp(0.0, 1.0),
        })
    }
}

// ---- The Hilbert transformer ----

/// Niemitalo's coefficients (a, not a²): path A (which is also a frame late), and path B.
const HILBERT_A: [f32; 4] = [0.692_387_8, 0.936_065_4, 0.988_229_5, 0.998_748_8];
const HILBERT_B: [f32; 4] = [0.402_192_1, 0.856_171_1, 0.972_290_9, 0.995_288_5];

/// Splits a signal into two outputs a quarter cycle apart, flat in level, across 20 Hz to
/// 20 kHz (within about a degree, at 44.1 or 48 kHz; the band is a share of the rate, so at
/// 96 kHz its low end is about 40 Hz).
#[derive(Debug, Clone, Copy, Default)]
pub struct Hilbert {
    /// Per path and section: the last two inputs and outputs.
    x: [[[f32; 2]; 4]; 2],
    y: [[[f32; 2]; 4]; 2],
    late: f32,
}

impl Hilbert {
    /// One frame: (in phase, quadrature).
    #[inline]
    pub fn tick(&mut self, input: f32) -> (f32, f32) {
        let mut out = [input, input];
        for (p, coefs) in [HILBERT_A, HILBERT_B].iter().enumerate() {
            let mut v = out[p];
            for (k, &a) in coefs.iter().enumerate() {
                let a2 = a * a;
                let (x, y) = (&mut self.x[p][k], &mut self.y[p][k]);
                // y[n] = a²(x[n] + y[n-2]) - x[n-2]
                let o = a2 * (v + y[1]) - x[1];
                x[1] = x[0];
                x[0] = v;
                y[1] = y[0];
                y[0] = o;
                v = o;
            }
            out[p] = v;
        }
        // Path A, a frame late, lags path B by a quarter cycle: B is in phase, A the quadrature.
        let a = self.late;
        self.late = out[0];
        (out[1], a)
    }

    fn flush(&mut self) {
        for v in self
            .x
            .iter_mut()
            .chain(self.y.iter_mut())
            .flatten()
            .flatten()
        {
            flush(v);
        }
        flush(&mut self.late);
    }
}

/// The input rings: made on the control side the first time Shifter is on.
#[derive(Debug, Clone)]
pub struct ShifterLines {
    ring: [Vec<f32>; 2],
}

impl Default for ShifterLines {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl ShifterLines {
    /// The rings for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let len = ring_for(RING, fs);
        Self {
            ring: [vec![0.0; len], vec![0.0; len]],
        }
    }
}

/// A grain: where it is in its window, and how far its read head lags the input.
#[derive(Debug, Clone, Copy, Default)]
struct Grain {
    t: f32,
    delay: f32,
}

/// Reads the ring `delay` frames back from `write` (linear: grains move smoothly).
#[inline]
fn tap(buf: &[f32], write: usize, delay: f32) -> f32 {
    let d = delay.max(1.0);
    let whole = d as usize;
    let f = d - whole as f32;
    let mask = buf.len() - 1;
    let a = buf[write.wrapping_sub(whole) & mask];
    let b = buf[write.wrapping_sub(whole + 1) & mask];
    a + (b - a) * f
}

#[derive(Debug)]
pub struct Shifter {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ShifterSettings,
    mem: Option<Box<ShifterLines>>,
    write: usize,
    grains: [Grain; 2],
    hilbert: [Hilbert; 2],
    phase: f64,
    lfo: f32,
    last: [f32; 2],
    gains: [f32; 2],
}

/// The best place for a grain to start, between `lo` and `hi` frames back: where the input
/// (mono, `l` + `r`) looks most like what a head `other` frames back is about to read.
fn best_start(l: &[f32], r: &[f32], write: usize, other: f32, lo: f32, hi: f32) -> f32 {
    let mask = l.len() - 1;
    let at = |d: usize, j: usize| {
        let i = write.wrapping_sub(d).wrapping_add(j) & mask;
        l[i] + r[i]
    };
    let o = other as usize;
    let score = |d: usize| {
        let (mut dot, mut e) = (0.0f32, 1e-9f32);
        for j in (0..MATCH).step_by(2) {
            let c = at(d, j);
            dot += c * at(o, j);
            e += c * c;
        }
        dot / e.sqrt()
    };
    // Coarse (every 8 frames), then fine around the best: about 40 candidates, not 400.
    let (lo_i, hi_i) = (lo as usize, hi as usize);
    let mut best = (f32::MIN, lo_i);
    let mut d = lo_i;
    while d <= hi_i {
        let s = score(d);
        if s > best.0 {
            best = (s, d);
        }
        d += 8;
    }
    let (from, to) = (best.1.saturating_sub(7).max(lo_i), (best.1 + 7).min(hi_i));
    for d in from..=to {
        let s = score(d);
        if s > best.0 {
            best = (s, d);
        }
    }
    best.1 as f32
}

impl Default for Shifter {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Shifter {
    /// A Shifter for sample rate `fs` (its rings come with [`Shifter::give`]).
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: ShifterSettings::default(),
            mem: None,
            write: 0,
            grains: Default::default(),
            hilbert: Default::default(),
            phase: 0.0,
            lfo: 0.0,
            last: [0.0; 2],
            gains: [0.0; 2],
        }
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    fn gains(s: &ShifterSettings) -> [f32; 2] {
        [s.mix, 1.0 - s.mix]
    }

    pub fn set(&mut self, s: &ShifterSettings) {
        if s.on && !self.s.on {
            self.gains = Self::gains(s);
            let w = s.window_ms * 0.001 * self.fs;
            self.grains = [
                Grain {
                    t: 0.0,
                    delay: MARGIN,
                },
                Grain {
                    t: 0.5 * w,
                    delay: MARGIN,
                },
            ];
        }
        self.s = *s;
    }

    pub fn give(&mut self, mem: Box<ShifterLines>) -> Option<Box<ShifterLines>> {
        self.mem.replace(mem)
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        let to = Self::gains(&s);
        let from = self.gains;
        let fs = self.fs;
        let lfo_step = s.lfo_rate / fs;
        match s.mode {
            ShiftMode::Pitch => {
                let Some(mem) = &mut self.mem else { return };
                let w = s.window_ms * 0.001 * fs;
                let search = (0.01 * fs).min(0.5 * w);
                let [rl, rr] = &mut mem.ring;
                let len = rl.len();
                for i in 0..n {
                    let t = (i + 1) as f32 / n as f32;
                    let wet = from[0] + (to[0] - from[0]) * t;
                    let dry = from[1] + (to[1] - from[1]) * t;
                    let (l, r) = (left[i], right[i]);
                    rl[self.write] = l;
                    rr[self.write] = r;
                    self.write = (self.write + 1) & (len - 1);
                    let lfo = (std::f32::consts::TAU * self.lfo).sin();
                    self.lfo = (self.lfo + lfo_step).fract();
                    let semis = s.semis + s.fine * 0.01 + 12.0 * s.lfo_amount * lfo;
                    let ratio = (semis / 12.0).exp2();
                    let (mut ol, mut or) = (0.0, 0.0);
                    for g in 0..2 {
                        if self.grains[g].t >= w {
                            // A new grain, half a window after the other: start it where it
                            // best continues the other's sound.
                            let nominal = MARGIN + (ratio - 1.0).max(0.0) * w;
                            let other = self.grains[1 - g].delay.max(MARGIN);
                            let start = best_start(
                                rl,
                                rr,
                                self.write,
                                other,
                                nominal,
                                nominal + 2.0 * search,
                            );
                            self.grains[g] = Grain {
                                t: self.grains[g].t - w,
                                delay: start,
                            };
                        }
                        let gr = &mut self.grains[g];
                        let win = 0.5 - 0.5 * (std::f32::consts::TAU * gr.t / w).cos();
                        let d = gr.delay.clamp(MARGIN, (len - 4) as f32);
                        ol += win * tap(rl, self.write, d);
                        or += win * tap(rr, self.write, d);
                        gr.delay += 1.0 - ratio;
                        gr.t += 1.0;
                    }
                    left[i] = ol * wet + l * dry;
                    right[i] = or * wet + r * dry;
                }
            }
            ShiftMode::Frequency | ShiftMode::Ring => {
                let ring = s.mode == ShiftMode::Ring;
                for i in 0..n {
                    let t = (i + 1) as f32 / n as f32;
                    let wet = from[0] + (to[0] - from[0]) * t;
                    let dry = from[1] + (to[1] - from[1]) * t;
                    let lfo = (std::f32::consts::TAU * self.lfo).sin();
                    self.lfo = (self.lfo + lfo_step).fract();
                    let hz = s.freq + 500.0 * s.lfo_amount * lfo;
                    let ph = std::f64::consts::TAU * self.phase;
                    let (sn, cs) = (ph.sin() as f32, ph.cos() as f32);
                    self.phase = (self.phase + hz as f64 / fs as f64).rem_euclid(1.0);
                    let x = [left[i], right[i]];
                    let mut y = [0.0f32; 2];
                    for c in 0..2 {
                        let input = x[c] + s.feedback * self.last[c];
                        y[c] = if ring {
                            input * cs
                        } else {
                            let (a, b) = self.hilbert[c].tick(input);
                            // Up: a cos - b sin; the other way for a wide right channel.
                            let sign = if s.wide && c == 1 { -1.0 } else { 1.0 };
                            a * cs - sign * b * sn
                        };
                        self.last[c] = y[c];
                    }
                    left[i] = y[0] * wet + x[0] * dry;
                    right[i] = y[1] * wet + x[1] * dry;
                }
                for h in &mut self.hilbert {
                    h.flush();
                }
                for v in &mut self.last {
                    flush(v);
                }
            }
        }
        self.gains = to;
        let _ = db_to_gain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.5 * (std::f32::consts::TAU * f * i as f32 / FS).sin())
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

    fn run(s: ShifterSettings, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut d = Shifter::default();
        d.give(Box::default());
        d.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            d.process(a, b);
        }
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        (l, r)
    }

    #[test]
    fn hilbert_outputs_are_a_quarter_cycle_apart() {
        for f in [50.0f32, 200.0, 1000.0, 5000.0, 15_000.0] {
            let mut h = Hilbert::default();
            let x = sine(f, 48_000);
            let (mut a, mut b) = (vec![], vec![]);
            for v in &x {
                let (p, q) = h.tick(*v);
                a.push(p);
                b.push(q);
            }
            let (a, b) = (&a[24_000..], &b[24_000..]);
            // Equal level, and uncorrelated (90 degrees): their dot product is ~0.
            let ea: f32 = a.iter().map(|v| v * v).sum();
            let eb: f32 = b.iter().map(|v| v * v).sum();
            let dot: f32 = a.iter().zip(b).map(|(p, q)| p * q).sum();
            assert!((ea / eb - 1.0).abs() < 0.02, "{f} Hz: levels {ea} {eb}");
            assert!((dot / ea).abs() < 0.03, "{f} Hz: correlation {}", dot / ea);
        }
    }

    #[test]
    fn frequency_shift_suppresses_the_other_sideband() {
        let x = sine(1000.0, 48_000);
        let s = ShifterSettings {
            on: true,
            mode: ShiftMode::Frequency,
            freq: 200.0,
            ..Default::default()
        };
        let (l, _) = run(s, &x);
        let tail = &l[8000..];
        let up = energy(tail, 1200.0);
        let down = energy(tail, 800.0);
        let left = energy(tail, 1000.0);
        // At least 40 dB of sideband suppression, and the carrier gone.
        assert!(up > 1e4 * down, "1200 Hz {up}, 800 Hz {down}");
        assert!(up > 1e4 * left);
        // Shifting down is the mirror image; wide shifts the right channel down.
        let (dl, dr) = run(ShifterSettings { freq: -200.0, ..s }, &x);
        assert!(energy(&dl[8000..], 800.0) > 1e4 * energy(&dl[8000..], 1200.0));
        let (_, wr) = run(ShifterSettings { wide: true, ..s }, &x);
        assert!(energy(&wr[8000..], 800.0) > 1e3 * energy(&wr[8000..], 1200.0));
        let _ = dr;
    }

    #[test]
    fn ring_makes_both_sidebands() {
        let x = sine(1000.0, 48_000);
        let (l, _) = run(
            ShifterSettings {
                on: true,
                mode: ShiftMode::Ring,
                freq: 300.0,
                ..Default::default()
            },
            &x,
        );
        let (u, d) = (energy(&l[8000..], 1300.0), energy(&l[8000..], 700.0));
        assert!((u / d - 1.0).abs() < 0.1);
    }

    #[test]
    fn pitch_shift_moves_a_tone_by_its_interval() {
        for (semis, from, to) in [
            (12.0f32, 300.0f32, 600.0f32),
            (-12.0, 600.0, 300.0),
            (7.0, 400.0, 599.32),
        ] {
            let x = sine(from, 48_000);
            let (l, _) = run(
                ShifterSettings {
                    on: true,
                    semis,
                    ..Default::default()
                },
                &x,
            );
            let tail = &l[12_000..];
            let target = energy(tail, to);
            assert!(
                target > 20.0 * energy(tail, from),
                "{semis}: {target} vs {}",
                energy(tail, from)
            );
            // And it is near full level: the splices line up.
            let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
            assert!(rms > 0.25, "{semis}: rms {rms}");
        }
        let mut v = [0.0f32; SHIFTER_FLOATS];
        v[0] = 1.0;
        v[1] = 1.0;
        v[4] = 1000.0;
        let s = ShifterSettings::from_floats(&v).unwrap();
        assert_eq!(s.mode, ShiftMode::Frequency);
        assert_eq!(s.window_ms, 100.0);
    }

    #[test]
    fn the_numbers_come_back_as_its_settings() {
        let sh = ShifterSettings {
            on: true,
            mode: ShiftMode::Ring,
            ..Default::default()
        };
        assert_eq!(ShifterSettings::from_floats(&shifter_floats(&sh)), Some(sh));
    }
}
