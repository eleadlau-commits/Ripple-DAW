//! Resonators: five tuned feedback comb filters with a damping low-pass in the loop, the
//! Karplus-Strong string (K. Karplus and A. Strong, "Digital synthesis of plucked-string and
//! drum timbres", CMJ 7(2), 1983; D. A. Jaffe and J. O. Smith, "Extensions of the Karplus-Strong
//! plucked-string algorithm", CMJ 7(2), 1983) driven by the input. Mode B negates the feedback:
//! odd harmonics only, an octave lower (no code copied).

use ripple_device_sdk::{Field, Manifest, Saved, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{svf_k, FilterKind, Svf, SvfCoefs};
use crate::fx::db_to_gain;
use crate::fx2::flush;
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::interp::ring_for;
use ripple_dsp::smooth::one_pole_at;
use ripple_dsp::svf::svf_g_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 81;
/// How many numbers its settings take.
pub const FLOATS: usize = RESONATORS_N;
pub const RESONATORS_N: usize = 28;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/resonators.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 81,
    key: "resonators",
    name: "Resonators",
    role: Role::Audio,
    about: "Five tuned resonators that ring at a chord of pitches. Set the root note, then each of the other four as an interval. Decay, Color and Width shape them; a filter picks what feeds them.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("filter", "Filter", &["off", "lowpass", "bandpass", "highpass", "notch"], 0),
        Field::log("filterFreq", "Filter", 20.0, 18000.0, 1000.0, "Hz")
            .param("Resonators filter"),
        Field::flag("modeB", "Mode b", false),
        Field::linear("decay", "Decay", 0.0, 1.0, 0.5, "")
            .param("Resonators decay"),
        Field::linear("color", "Color", 0.0, 1.0, 0.5, "")
            .param("Resonators color"),
        Field::linear("width", "Width", 0.0, 1.0, 1.0, "")
            .param("Resonators width"),
        Field::linear("note", "Note", 24.0, 108.0, 48.0, "st")
            .param("Resonators note"),
        Field::linear("fine", "Fine", -50.0, 50.0, 0.0, ""),
        Field::linear("gain1", "Gain1", 0.0, 1.0, 1.0, ""),
        Field::flag("res.0.on", "Res on 1", true).saved(Saved::Truthy),
        Field::int("res.0.semis", "Res semis 1", -24.0, 24.0, 12.0),
        Field::linear("res.0.cents", "Res cents 1", -50.0, 50.0, 0.0, ""),
        Field::linear("res.0.gain", "Res gain 1", 0.0, 1.0, 0.8, ""),
        Field::flag("res.1.on", "Res on 2", true).saved(Saved::Truthy),
        Field::int("res.1.semis", "Res semis 2", -24.0, 24.0, 7.0),
        Field::linear("res.1.cents", "Res cents 2", -50.0, 50.0, 0.0, ""),
        Field::linear("res.1.gain", "Res gain 2", 0.0, 1.0, 0.7, ""),
        Field::flag("res.2.on", "Res on 3", true).saved(Saved::Truthy),
        Field::int("res.2.semis", "Res semis 3", -24.0, 24.0, 3.0),
        Field::linear("res.2.cents", "Res cents 3", -50.0, 50.0, 0.0, ""),
        Field::linear("res.2.gain", "Res gain 3", 0.0, 1.0, 0.6, ""),
        Field::flag("res.3.on", "Res on 4", true).saved(Saved::Truthy),
        Field::int("res.3.semis", "Res semis 4", -24.0, 24.0, 19.0),
        Field::linear("res.3.cents", "Res cents 4", -50.0, 50.0, 0.0, ""),
        Field::linear("res.3.gain", "Res gain 4", 0.0, 1.0, 0.5, ""),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "")
            .param("Resonators dry/wet"),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, ""),
    ],
    presets: &[
        ("Minor Chord", &[("note", Value::Num(48.0)), ("decay", Value::Num(0.6)), ("mix", Value::Num(0.5))]),
        ("Octaves", &[("note", Value::Num(36.0)), ("res.0.semis", Value::Num(12.0)), ("res.1.semis", Value::Num(24.0)), ("res.2.semis", Value::Num(-12.0)), ("res.3.semis", Value::Num(19.0)), ("decay", Value::Num(0.7)), ("color", Value::Num(0.7))]),
        ("Hollow Mode B", &[("note", Value::Num(55.0)), ("modeB", Value::Flag(true)), ("decay", Value::Num(0.5)), ("filter", Value::Name("bandpass")), ("filterFreq", Value::Num(800.0))]),
    ],
    round_trip: Some(|v| {
        ResonatorsSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "resonators", FLOATS, Role::Audio, |m| {
    Box::new(ResonatorsUnit(Box::new(Resonators::at_rate(m.sample_rate))))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

/// How many resonators there are.
pub const RESONATOR_COUNT: usize = 5;
/// The lowest note a resonator tunes to (its delay line's length, at the standard rate).
const LOWEST_HZ: f32 = 20.0;
const LINE: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResonatorsSettings {
    pub on: bool,
    /// The input filter: 0 off, 1 low-pass, 2 band-pass, 3 high-pass, 4 notch; its centre (Hz).
    pub filter: u32,
    pub filter_freq: f32,
    /// Mode B: negative feedback (odd harmonics, an octave lower).
    pub mode_b: bool,
    /// How long they ring, 0..1 (50 ms to 10 s), and how bright, 0..1.
    pub decay: f32,
    pub color: f32,
    /// 0: all in the middle; 1: I, III and V on the left, II and IV on the right.
    pub width: f32,
    /// Resonator I's note (MIDI, 24..108) and cents; the others' offsets from it.
    pub note: f32,
    pub fine: f32,
    /// Per resonator: on (I always), semitones from I, cents, level 0..1.
    pub on_r: [bool; RESONATOR_COUNT],
    pub semis: [f32; RESONATOR_COUNT],
    pub cents: [f32; RESONATOR_COUNT],
    pub gain: [f32; RESONATOR_COUNT],
    pub mix: f32,
    pub output_db: f32,
}

impl Default for ResonatorsSettings {
    fn default() -> Self {
        Self {
            on: false,
            filter: 0,
            filter_freq: 1000.0,
            mode_b: false,
            decay: 0.5,
            color: 0.5,
            width: 1.0,
            note: 48.0,
            fine: 0.0,
            on_r: [true; RESONATOR_COUNT],
            // A minor chord with its fifth and octave: Live's resonators default to a chord too.
            semis: [0.0, 12.0, 7.0, 3.0, 19.0],
            cents: [0.0; RESONATOR_COUNT],
            gain: [1.0, 0.8, 0.7, 0.6, 0.5],
            mix: 0.5,
            output_db: 0.0,
        }
    }
}

impl ResonatorsSettings {
    /// on, filter (off lp bp hp notch), filter freq, mode (A B), decay, color, width, note,
    /// fine, gain I, then for II..V: on, semitones, cents, gain; mix, output (dB).
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < RESONATORS_N {
            return None;
        }
        let mut s = Self {
            on: v[0] != 0.0,
            filter: (v[1].max(0.0) as u32).min(4),
            filter_freq: v[2].clamp(20.0, 18_000.0),
            mode_b: v[3] != 0.0,
            decay: v[4].clamp(0.0, 1.0),
            color: v[5].clamp(0.0, 1.0),
            width: v[6].clamp(0.0, 1.0),
            note: v[7].clamp(24.0, 108.0),
            fine: v[8].clamp(-50.0, 50.0),
            mix: v[26].clamp(0.0, 1.0),
            output_db: v[27].clamp(-36.0, 12.0),
            ..Default::default()
        };
        s.on_r[0] = true;
        s.semis[0] = 0.0;
        s.cents[0] = 0.0;
        s.gain[0] = v[9].clamp(0.0, 1.0);
        for k in 1..RESONATOR_COUNT {
            let b = 10 + 4 * (k - 1);
            s.on_r[k] = v[b] != 0.0;
            s.semis[k] = v[b + 1].clamp(-24.0, 24.0);
            s.cents[k] = v[b + 2].clamp(-50.0, 50.0);
            s.gain[k] = v[b + 3].clamp(0.0, 1.0);
        }
        Some(s)
    }

    pub fn to_floats(&self) -> [f32; RESONATORS_N] {
        let mut v = [0.0; RESONATORS_N];
        v[0] = self.on as u32 as f32;
        v[1] = self.filter as f32;
        v[2] = self.filter_freq;
        v[3] = self.mode_b as u32 as f32;
        v[4] = self.decay;
        v[5] = self.color;
        v[6] = self.width;
        v[7] = self.note;
        v[8] = self.fine;
        v[9] = self.gain[0];
        for k in 1..RESONATOR_COUNT {
            let b = 10 + 4 * (k - 1);
            v[b] = self.on_r[k] as u32 as f32;
            v[b + 1] = self.semis[k];
            v[b + 2] = self.cents[k];
            v[b + 3] = self.gain[k];
        }
        v[26] = self.mix;
        v[27] = self.output_db;
        v
    }

    /// The decay as resonator I's T60, seconds.
    pub fn t60(&self) -> f32 {
        0.05 * 200f32.powf(self.decay)
    }

    /// Resonator `k`'s frequency, Hz, at the standard rate.
    pub fn freq(&self, k: usize) -> f32 {
        self.freq_at(k, SAMPLE_RATE as f32)
    }

    /// [`ResonatorsSettings::freq`] at sample rate `fs`.
    pub fn freq_at(&self, k: usize, fs: f32) -> f32 {
        let note = self.note + self.fine / 100.0 + self.semis[k] + self.cents[k] / 100.0;
        crate::fx2::note_hz(note).clamp(LOWEST_HZ, 0.4 * fs)
    }
}

/// A comb's loop gain for a period of `period` frames ringing `t60` seconds, at the standard
/// rate.
pub fn comb_feedback(period: f32, t60: f32) -> f32 {
    comb_feedback_at(period, t60, SAMPLE_RATE as f32)
}

/// [`comb_feedback`] at sample rate `fs`.
pub fn comb_feedback_at(period: f32, t60: f32, fs: f32) -> f32 {
    10f32.powf(-3.0 * period / (t60.max(1e-3) * fs))
}

#[derive(Debug, Clone)]
pub struct Resonators {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ResonatorsSettings,
    /// The delay lines, each a power of two (as long in time as [`LINE`] at the standard rate).
    lines: [Vec<f32>; RESONATOR_COUNT],
    at: usize,
    /// Per resonator: its period (frames), loop gain, input level, damping state, pan side.
    period: [f32; RESONATOR_COUNT],
    fb: [f32; RESONATOR_COUNT],
    level: [f32; RESONATOR_COUNT],
    damp: [f32; RESONATOR_COUNT],
    side: [[f32; 2]; RESONATOR_COUNT],
    damp_a: f32,
    filter: Svf,
    filter_c: SvfCoefs,
    out: f32,
}

impl Default for Resonators {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Resonators {
    /// Resonators for sample rate `fs`, their lines made (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let mut r = Self {
            fs,
            s: ResonatorsSettings::default(),
            lines: std::array::from_fn(|_| vec![0.0; ring_for(LINE, fs)]),
            at: 0,
            period: [100.0; RESONATOR_COUNT],
            fb: [0.0; RESONATOR_COUNT],
            level: [0.0; RESONATOR_COUNT],
            damp: [0.0; RESONATOR_COUNT],
            side: [[0.7; 2]; RESONATOR_COUNT],
            damp_a: 1.0,
            filter: Svf::default(),
            filter_c: SvfCoefs::new(svf_g_at(1000.0, fs), svf_k(0.2)),
            out: 1.0,
        };
        r.set(&ResonatorsSettings::default());
        r
    }

    pub fn set(&mut self, s: &ResonatorsSettings) {
        let fs = self.fs;
        let line = self.lines[0].len();
        self.s = *s;
        let t60 = s.t60();
        // The loop's low-pass: dark (1 kHz) to open (16 kHz).
        self.damp_a = one_pole_at(1000.0 * 16f32.powf(s.color), fs);
        for k in 0..RESONATOR_COUNT {
            let p = (fs / s.freq_at(k, fs)).clamp(2.0, (line - 2) as f32);
            self.period[k] = p;
            let g = comb_feedback_at(p, t60, fs);
            self.fb[k] = if s.mode_b { -g } else { g };
            // White noise in comes out at about its own level (a comb's power gain is
            // 1 / (1 - g²)), shared by the resonators that sound.
            let on = s.on_r[k] && s.gain[k] > 0.0;
            self.level[k] = if on {
                s.gain[k] * (1.0 - g * g).sqrt()
            } else {
                0.0
            };
            // I, III and V lean left, II and IV right.
            let pan = if k % 2 == 0 { -s.width } else { s.width } * 0.8;
            self.side[k] = crate::pan_gains(1.0, pan);
        }
        let n = (0..RESONATOR_COUNT)
            .filter(|&k| self.level[k] > 0.0)
            .count()
            .max(1) as f32;
        for l in &mut self.level {
            *l /= n.sqrt();
        }
        self.filter_c = SvfCoefs::new(svf_g_at(s.filter_freq, fs), svf_k(0.2));
        self.out = db_to_gain(s.output_db);
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn tail(&self) -> u64 {
        if self.s.on {
            (self.s.t60() * self.fs) as u64
        } else {
            0
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let kind = match s.filter {
            1 => Some(FilterKind::LowPass),
            2 => Some(FilterKind::BandPass),
            3 => Some(FilterKind::HighPass),
            4 => Some(FilterKind::Notch),
            _ => None,
        };
        let (wet, dry) = (s.mix * self.out, 1.0 - s.mix);
        let len = self.lines[0].len();
        let mask = len - 1;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let at = self.at & mask;
            let mut x = 0.5 * (*l + *r);
            if let Some(k) = kind {
                x = self.filter.tick(&self.filter_c, k, x);
            }
            let (mut ol, mut or) = (0.0f32, 0.0f32);
            for k in 0..RESONATOR_COUNT {
                if self.level[k] == 0.0 {
                    continue;
                }
                // Exactly the ring, every index masked: no bounds checks per read (its length
                // follows the rate since M28; M28 performance referee).
                let line = &mut self.lines[k][..=mask];
                // The sound a period ago, read between frames.
                let p = self.period[k];
                let i = p as usize;
                let t = p - i as f32;
                let a = line[(at + len - i) & mask];
                let b = line[(at + len - i - 1) & mask];
                let back = a + (b - a) * t;
                self.damp[k] += self.damp_a * (back - self.damp[k]);
                let y = x * self.level[k] + self.fb[k] * self.damp[k];
                line[at] = y;
                ol += y * self.side[k][0];
                or += y * self.side[k][1];
            }
            self.at = (at + 1) & mask;
            *l = *l * dry + ol * wet;
            *r = *r * dry + or * wet;
        }
        self.filter.flush();
        for d in &mut self.damp {
            flush(d);
        }
    }
}

/// Resonators: their delay lines made with it.
pub struct ResonatorsUnit(Box<Resonators>);

/// New Resonators at the standard rate (control side: allocates).
pub fn resonators_unit() -> Box<dyn Unit> {
    Box::new(ResonatorsUnit(Box::default()))
}

impl Unit for ResonatorsUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ResonatorsSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        self.0.tail()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// The magnitude at `freq` (one DFT bin, Hann-windowed).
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

    #[test]
    fn resonators_ring_at_their_notes() {
        let mut res = Resonators::default();
        let s = ResonatorsSettings {
            on: true,
            note: 57.0, // A3, 220 Hz
            on_r: [true, false, false, false, false],
            decay: 0.7,
            mix: 1.0,
            width: 0.0,
            ..Default::default()
        };
        res.set(&s);
        let mut l = vec![0.0; 48_000];
        l[0] = 1.0;
        let mut r = l.clone();
        res.process(&mut l, &mut r);
        assert!(level_at(&l, 220.0) > 5.0 * level_at(&l, 330.0));
        // Mode B: an octave lower.
        let mut res = Resonators::default();
        res.set(&ResonatorsSettings { mode_b: true, ..s });
        let mut l = vec![0.0; 48_000];
        l[0] = 1.0;
        let mut r = l.clone();
        res.process(&mut l, &mut r);
        assert!(level_at(&l, 110.0) > 5.0 * level_at(&l, 220.0));
    }

    #[test]
    fn resonators_on_noise_stay_near_unity() {
        let mut res = Resonators::default();
        res.set(&ResonatorsSettings {
            on: true,
            mix: 1.0,
            ..Default::default()
        });
        let mut n = crate::fx2::Noise(7);
        let mut l: Vec<f32> = (0..96_000).map(|_| 0.3 * n.sample()).collect();
        let mut r = l.clone();
        let input = rms(&l);
        res.process(&mut l, &mut r);
        let out = rms(&l[48_000..]);
        assert!(out > 0.25 * input && out < 2.0 * input, "{out} vs {input}");
        assert!(l.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let r = ResonatorsSettings {
            on: true,
            mode_b: true,
            ..Default::default()
        };
        assert_eq!(ResonatorsSettings::from_floats(&r.to_floats()), Some(r));
    }
}
