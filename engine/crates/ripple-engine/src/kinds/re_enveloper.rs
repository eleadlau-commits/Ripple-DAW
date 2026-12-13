//! Re-Enveloper: reshapes the envelope of each of three bands. Each band's level is followed
//! twice, quickly (Attack and Release) and slowly (Sensitivity: the slow follower's time);
//! where the quick one stands above the slow one a hit is starting, where it falls below, a
//! sound is dying away. A band's E/C amount above 0 expands that difference (sharper attacks,
//! shorter tails), below 0 compresses it (softer attacks, longer sustain), by the ratio of the
//! two followers raised to the amount, held within ±24 dB. Each band has its own gain; the
//! bands are 4th-order Linkwitz-Riley, so with every amount at 0 they sum back flat.
//!
//! Sources (published; no code copied): the controls follow the "Re-Enveloper" section of
//! Ableton's public Live 12 manual (Creative Extensions); the two-follower transient
//! detection is the differential envelope of e.g. U. Zölzer (ed.), *DAFX*, 2nd ed., Wiley 2011,
//! ch. 4 ("transient shaping"); the bands are [`crate::effects::Crossover`].
//!
//! Nothing is allocated.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::effects::{Crossover, CHUNK};
use crate::fx::db_to_gain;
use crate::fx2::flush;
use ripple_dsp::smooth::one_pole_at;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/re-enveloper.js` has the same). Never
/// change it.
pub const CODE: u16 = 72;
pub const FLOATS: usize = RE_ENV_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/reEnveloper.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 72,
    key: "reEnveloper",
    name: "Re-Enveloper",
    role: crate::chain::Role::Audio,
    about: "Reshapes the envelopes of three frequency bands on their own. Turn a band’s E/C above 0 to sharpen its attacks and shorten its tails; below 0 softens them and lets them ring longer. Attack, Release and Sensitivity set how it follows the sound.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("low", "Low", 30.0, 2000.0, 250.0, ""),
        Field::linear("high", "High", 375.0, 16000.0, 2500.0, ""),
        Field::linear("attack", "Attack", 0.1, 200.0, 2.0, ""),
        Field::linear("release", "Release", 5.0, 2000.0, 60.0, ""),
        Field::linear("sensitivity", "Sensitivity", 20.0, 2000.0, 300.0, ""),
        Field::linear("lowAmount", "Low E/C", -1.0, 1.0, 0.0, "")
            .param("Re-Enveloper low E/C"),
        Field::linear("midAmount", "Mid E/C", -1.0, 1.0, 0.0, "")
            .param("Re-Enveloper mid E/C"),
        Field::linear("highAmount", "High E/C", -1.0, 1.0, 0.0, "")
            .param("Re-Enveloper high E/C"),
        Field::linear("lowGain", "Low gain", -24.0, 24.0, 0.0, "dB")
            .param("Re-Enveloper low gain"),
        Field::linear("midGain", "Mid gain", -24.0, 24.0, 0.0, "dB")
            .param("Re-Enveloper mid gain"),
        Field::linear("highGain", "High gain", -24.0, 24.0, 0.0, "dB")
            .param("Re-Enveloper high gain"),
        Field::linear("output", "Output", -24.0, 24.0, 0.0, "dB")
            .param("Re-Enveloper output"),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Re-Enveloper dry/wet"),
    ],
    presets: &[
        ("Punchy Drums", &[("lowAmount", Value::Num(0.6)), ("midAmount", Value::Num(0.4)), ("highAmount", Value::Num(0.2))]),
        ("Tame Room", &[("lowAmount", Value::Num(0.3)), ("midAmount", Value::Num(0.5)), ("highAmount", Value::Num(0.6)), ("release", Value::Num(40.0))]),
        ("Long Sustain", &[("lowAmount", Value::Num(-0.5)), ("midAmount", Value::Num(-0.6)), ("highAmount", Value::Num(-0.4))]),
        ("Click Kill", &[("highAmount", Value::Num(-0.8)), ("highGain", Value::Num(-2.0))]),
    ],
    check: Check {
        card: "re-enveloper",
        heard: &[("output", Value::Num(-24.0))],
    },
    round_trip: Some(|v| ReEnvSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "reEnveloper", FLOATS, Role::Audio, |m| {
    Box::new(ReEnveloperUnit(ReEnveloper::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Re-Enveloper (punchy lows, smooth highs)", || {
    ReEnvSettings {
        amount: [0.8, 0.2, -0.6],
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct ReEnveloperUnit(ReEnveloper);

impl Unit for ReEnveloperUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&ReEnvSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.s.on {
            4800
        } else {
            0
        }
    }
}

// ---- Settings ----

pub const RE_ENV_FLOATS: usize = 14;
/// Frames between gain steps.
const STEP: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReEnvSettings {
    pub on: bool,
    /// The crossovers, Hz.
    pub low: f32,
    pub high: f32,
    /// The quick follower, ms.
    pub attack_ms: f32,
    pub release_ms: f32,
    /// The slow follower, ms (Sensitivity: 20..2000).
    pub slow_ms: f32,
    /// Per band (low, mid, high): E/C -1..1 and gain (dB).
    pub amount: [f32; 3],
    pub gain_db: [f32; 3],
    pub output_db: f32,
    pub mix: f32,
}

impl Default for ReEnvSettings {
    fn default() -> Self {
        Self {
            on: true,
            low: 250.0,
            high: 2500.0,
            attack_ms: 2.0,
            release_ms: 60.0,
            slow_ms: 300.0,
            amount: [0.0; 3],
            gain_db: [0.0; 3],
            output_db: 0.0,
            mix: 1.0,
        }
    }
}

impl ReEnvSettings {
    /// on, low, high, attack, release, sensitivity (ms), E/C ×3, gain ×3, output, mix.
    pub fn to_floats(&self) -> [f32; RE_ENV_FLOATS] {
        [
            self.on as u32 as f32,
            self.low,
            self.high,
            self.attack_ms,
            self.release_ms,
            self.slow_ms,
            self.amount[0],
            self.amount[1],
            self.amount[2],
            self.gain_db[0],
            self.gain_db[1],
            self.gain_db[2],
            self.output_db,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let (low, high) = crate::effects::crossovers(at(1), at(2));
        Self {
            on: at(0) >= 0.5,
            low,
            high,
            attack_ms: at(3).clamp(0.1, 200.0),
            release_ms: at(4).clamp(5.0, 2000.0),
            slow_ms: at(5).clamp(20.0, 2000.0),
            amount: [at(6).clamp(-1.0, 1.0), at(7).clamp(-1.0, 1.0), at(8).clamp(-1.0, 1.0)],
            gain_db: [at(9).clamp(-24.0, 24.0), at(10).clamp(-24.0, 24.0), at(11).clamp(-24.0, 24.0)],
            output_db: at(12).clamp(-24.0, 24.0),
            mix: at(13).clamp(0.0, 1.0),
        }
    }
}

// ---- Pure arithmetic ----

/// A band's gain for its quick and slow levels and an E/C `amount`: (quick/slow)^(2·amount),
/// within ±24 dB; silence leaves it at unity.
pub fn reshape_gain(quick: f32, slow: f32, amount: f32) -> f32 {
    if quick < 1e-7 || slow < 1e-7 || amount == 0.0 {
        return 1.0;
    }
    (quick / slow).powf(2.0 * amount).clamp(1.0 / 16.0, 16.0)
}

fn follow(ms: f32, fs: f32) -> f32 {
    one_pole_at(1000.0 / (std::f32::consts::TAU * ms.max(0.01)), fs)
}

// ---- The DSP ----

#[derive(Debug, Clone)]
pub struct ReEnveloper {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ReEnvSettings,
    xo: Crossover,
    quick: [f32; 3],
    slow: [f32; 3],
    gain: [f32; 3],
    coefs: (f32, f32, f32),
    fresh: bool,
}

impl Default for ReEnveloper {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl ReEnveloper {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut r = Self {
            fs,
            s: ReEnvSettings::default(),
            xo: Crossover::default(),
            quick: [0.0; 3],
            slow: [0.0; 3],
            gain: [1.0; 3],
            coefs: (0.0, 0.0, 0.0),
            fresh: true,
        };
        r.set(&ReEnvSettings::default());
        r
    }

    pub fn set(&mut self, s: &ReEnvSettings) {
        let snap = self.fresh || (s.on && !self.s.on);
        self.fresh = false;
        self.s = *s;
        let fs = self.fs;
        self.xo.set_at(s.low, s.high, snap, fs as f64);
        self.coefs = (follow(s.attack_ms, fs), follow(s.release_ms, fs), follow(s.slow_ms, fs));
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let (att, rel, slow) = self.coefs;
        let out = db_to_gain(s.output_db);
        let band_gain = s.gain_db.map(db_to_gain);
        let mut bands = [[[0.0f32; CHUNK]; 2]; 3];
        let n = left.len().min(right.len());
        let mut i = 0;
        while i < n {
            let m = (n - i).min(CHUNK);
            self.xo.split(&left[i..i + m], &right[i..i + m], &mut bands);
            let mut j = 0;
            while j < m {
                let e = (j + STEP).min(m);
                for b in 0..3 {
                    // Follow the band's level over the step, then glide its gain to the new one.
                    for k in j..e {
                        let lv = bands[b][0][k].abs().max(bands[b][1][k].abs());
                        let a = if lv > self.quick[b] { att } else { rel };
                        self.quick[b] += a * (lv - self.quick[b]);
                        self.slow[b] += slow * (lv - self.slow[b]);
                    }
                    let to = reshape_gain(self.quick[b], self.slow[b], s.amount[b]) * band_gain[b];
                    let from = self.gain[b];
                    for k in j..e {
                        let g = from + (to - from) * (k + 1 - j) as f32 / (e - j) as f32;
                        bands[b][0][k] *= g;
                        bands[b][1][k] *= g;
                    }
                    self.gain[b] = to;
                }
                j = e;
            }
            for k in 0..m {
                let wl = (bands[0][0][k] + bands[1][0][k] + bands[2][0][k]) * out;
                let wr = (bands[0][1][k] + bands[1][1][k] + bands[2][1][k]) * out;
                let (l, r) = (&mut left[i + k], &mut right[i + k]);
                *l += s.mix * (wl - *l);
                *r += s.mix * (wr - *r);
            }
            i += m;
        }
        for v in self.quick.iter_mut().chain(self.slow.iter_mut()) {
            flush(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A train of decaying 200 Hz hits, every 0.25 s.
    fn hits(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = (i % 12_000) as f32 / 48_000.0;
                0.5 * (-t * 20.0).exp() * (std::f32::consts::TAU * 200.0 * i as f32 / 48_000.0).sin()
            })
            .collect()
    }

    fn run(s: ReEnvSettings, x: &[f32]) -> Vec<f32> {
        let mut r = ReEnveloper::default();
        r.set(&s);
        let (mut l, mut rr) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(100).zip(rr.chunks_mut(100)) {
            r.process(a, b);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        l
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = ReEnvSettings { amount: [0.5, -0.5, 1.0], gain_db: [3.0, 0.0, -6.0], ..Default::default() };
        assert_eq!(ReEnvSettings::from_floats(&s.to_floats()), s);
        let w = ReEnvSettings::from_floats(&[1.0, 5.0, 6.0, 0.0, 0.0, 0.0, 9.0]);
        assert_eq!((w.low, w.high, w.amount[0]), (30.0, 45.0, 1.0));
        assert_eq!(reshape_gain(1.0, 0.5, 0.0), 1.0);
        assert!(reshape_gain(1.0, 0.5, 1.0) > 3.9 && reshape_gain(1.0, 0.5, -1.0) < 0.26);
    }

    #[test]
    fn expanding_sharpens_hits_and_compressing_holds_their_tails() {
        let x = hits(96_000);
        let tail_over_peak = |y: &[f32]| {
            // The last hit: its first 5 ms against 150..200 ms in.
            let at = 7 * 12_000;
            let top = |a: usize, b: usize| y[at + a..at + b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            top(7200, 9600) / top(0, 480)
        };
        let flat = tail_over_peak(&run(ReEnvSettings::default(), &x));
        let all = |a: f32| ReEnvSettings { amount: [a; 3], ..Default::default() };
        assert!(tail_over_peak(&run(all(1.0), &x)) < 0.5 * flat);
        assert!(tail_over_peak(&run(all(-1.0), &x)) > 1.5 * flat);
        // At rest, it is the input through an allpass: the same level.
        let y = run(ReEnvSettings::default(), &x);
        let rms = |a: &[f32]| (a.iter().map(|v| v * v).sum::<f32>() / a.len() as f32).sqrt();
        assert!((rms(&y[12_000..]) / rms(&x[12_000..]) - 1.0).abs() < 0.05);
    }
}
