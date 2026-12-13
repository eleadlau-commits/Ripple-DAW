//! Reverb (code 6, a round-one device): a stereo Schroeder-Moorer reverb after Freeverb (Jezar
//! at Dreampoint, public domain: its comb and allpass tunings, scaled from 44.1 kHz to the
//! device's sample rate), with pre-delay, damping, width and dry/wet. Its lines ([`Reverb`]) are
//! sized for the rate and made with it, on the control side; a track's built-in Reverb gets the
//! same lines when first switched on ([`crate::effects::Memory`]). The track's built-in chain
//! runs the same [`ReverbFx`] (`crate::effects::ReverbFx`).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{wet_dry, Effect};
use crate::instrument::InstrumentInfo;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 6;
/// How many numbers its settings take.
pub const FLOATS: usize = 6;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/reverb.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 6,
    key: "reverb",
    name: "Reverb",
    role: Role::Audio,
    about: "An algorithmic reverb. Size sets the room, Damping how quickly the highs die away, Width the stereo spread and Pre-delay the gap before it starts. On a return track it is fully wet.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("size", "Size", 0.0, 1.0, 0.7, "")
            .param("Reverb size"),
        Field::linear("damp", "Damping", 0.0, 1.0, 0.4, "")
            .param("Reverb damping"),
        Field::linear("width", "Width", 0.0, 1.0, 1.0, ""),
        Field::linear("predelay", "Predelay", 0.0, 200.0, 20.0, ""),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.3, "")
            .param("Reverb dry/wet"),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "reverb", FLOATS, Role::Audio, |m| {
    Box::new(ReverbUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Reverb: on, size, damp, width, predelay, mix; its lines made with it.
pub struct ReverbUnit(ReverbFx);

impl ReverbUnit {
    /// One running at sample rate `fs`, with its lines (control side).
    pub fn at_rate(fs: f32) -> Self {
        let mut r = ReverbFx::default();
        r.give(Box::new(Reverb::at_rate(fs)));
        Self(r)
    }
}

impl Unit for ReverbUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Reverb(s)) = Effect::from_floats(crate::devices::Device::Reverb, v) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _beat: f64) -> u64 {
        self.0.tail()
    }
}

// ---- The DSP ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbFxSettings {
    pub on: bool,
    pub size: f32,
    pub damp: f32,
    pub width: f32,
    pub predelay_ms: f32,
    /// How much of the reverb is heard, 0..1 (the rest is the dry sound).
    pub mix: f32,
}

impl Default for ReverbFxSettings {
    fn default() -> Self {
        Self {
            on: false,
            size: 0.7,
            damp: 0.4,
            width: 1.0,
            predelay_ms: 20.0,
            mix: 0.3,
        }
    }
}

impl ReverbFxSettings {
    /// A return's: on and all wet.
    pub fn send() -> Self {
        Self {
            on: true,
            mix: 1.0,
            ..Self::default()
        }
    }

    /// The reverb's own settings (what fx.rs's takes).
    pub fn reverb(&self) -> ReverbSettings {
        ReverbSettings {
            size: self.size,
            damp: self.damp,
            width: self.width,
            predelay_ms: self.predelay_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbSettings {
    /// Room size, 0..1.
    pub size: f32,
    /// High-frequency damping, 0..1.
    pub damp: f32,
    /// Stereo width, 0..1.
    pub width: f32,
    /// Pre-delay, ms (up to 200).
    pub predelay_ms: f32,
}

impl Default for ReverbSettings {
    fn default() -> Self {
        Self {
            size: 0.7,
            damp: 0.4,
            width: 1.0,
            predelay_ms: 20.0,
        }
    }
}

// Freeverb's tunings (Jezar at Dreampoint, public domain), at 44.1 kHz; scaled to the rate.
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;

/// The longest pre-delay at sample rate `fs`, frames (200 ms).
fn predelay_max(fs: f32) -> usize {
    fs as usize / 5
}

/// A tuning at 44.1 kHz as frames at sample rate `fs`.
fn scaled(n: usize, fs: f32) -> usize {
    n * fs as usize / 44_100
}

#[derive(Debug, Clone)]
struct Comb {
    buf: Vec<f32>,
    i: usize,
    store: f32,
}

impl Comb {
    fn new(n: usize) -> Self {
        Self {
            buf: vec![0.0; n],
            i: 0,
            store: 0.0,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let y = self.buf[self.i];
        self.store = y * (1.0 - damp) + self.store * damp;
        self.buf[self.i] = x + self.store * feedback;
        self.i += 1;
        if self.i == self.buf.len() {
            self.i = 0;
        }
        y
    }
}

#[derive(Debug, Clone)]
struct Allpass {
    buf: Vec<f32>,
    i: usize,
}

impl Allpass {
    fn new(n: usize) -> Self {
        Self {
            buf: vec![0.0; n],
            i: 0,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let b = self.buf[self.i];
        self.buf[self.i] = x + b * 0.5;
        self.i += 1;
        if self.i == self.buf.len() {
            self.i = 0;
        }
        b - x
    }
}

/// A stereo reverb (Schroeder-Moorer, after Freeverb), all wet.
#[derive(Debug, Clone)]
pub struct Reverb {
    /// The sample rate, Hz, and the pre-delay's line length at it.
    fs: f32,
    pre_max: usize,
    s: ReverbSettings,
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
    pre: [Vec<f32>; 2],
    pre_i: usize,
}

impl Default for Reverb {
    fn default() -> Self {
        Self::new()
    }
}

impl Reverb {
    /// One at the standard rate (its lines made here: on the control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// One running at sample rate `fs`, its lines sized for it.
    pub fn at_rate(fs: f32) -> Self {
        let pre_max = predelay_max(fs);
        let side = |spread: usize| {
            (
                COMBS
                    .iter()
                    .map(|&n| Comb::new(scaled(n + spread, fs)))
                    .collect(),
                ALLPASSES
                    .iter()
                    .map(|&n| Allpass::new(scaled(n + spread, fs)))
                    .collect(),
            )
        };
        let (cl, al) = side(0);
        let (cr, ar) = side(SPREAD);
        Self {
            fs,
            pre_max,
            s: ReverbSettings::default(),
            combs: [cl, cr],
            allpasses: [al, ar],
            pre: [vec![0.0; pre_max], vec![0.0; pre_max]],
            pre_i: 0,
        }
    }

    pub fn set(&mut self, s: &ReverbSettings) {
        self.s = ReverbSettings {
            size: s.size.clamp(0.0, 1.0),
            damp: s.damp.clamp(0.0, 1.0),
            width: s.width.clamp(0.0, 1.0),
            predelay_ms: s.predelay_ms.clamp(0.0, 200.0),
        };
    }

    fn feedback(&self) -> f32 {
        0.7 + 0.28 * self.s.size
    }

    /// How long the tail takes to fade below -90 dB, frames.
    pub fn tail(&self) -> u64 {
        let longest = scaled(COMBS[7] + SPREAD, self.fs) as f64;
        let fb = self.feedback() as f64;
        (longest * (-4.5 / fb.log10()) + self.pre_max as f64) as u64
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let fb = self.feedback();
        let damp = self.s.damp * 0.4;
        let pre_max = self.pre_max;
        let pre = ((self.s.predelay_ms * 0.001 * self.fs) as usize).min(pre_max - 1);
        let w = self.s.width;
        let (wet1, wet2) = ((w / 2.0 + 0.5) * 0.25, ((1.0 - w) / 2.0) * 0.25);
        let n = left.len();
        for i in 0..n {
            // A mono sum feeds both sides, as in Freeverb; the sides differ by their tunings.
            self.pre[0][self.pre_i] = (left[i] + right[i]) * 0.5;
            let r = (self.pre_i + pre_max - pre) % pre_max;
            let x = self.pre[0][r] * 0.3;
            self.pre_i = (self.pre_i + 1) % pre_max;
            let mut out = [0.0f32; 2];
            for (ch, o) in out.iter_mut().enumerate() {
                let mut acc = 0.0;
                for c in &mut self.combs[ch] {
                    acc += c.tick(x, fb, damp);
                }
                for a in &mut self.allpasses[ch] {
                    acc = a.tick(acc);
                }
                *o = acc;
            }
            left[i] = out[0] * wet1 + out[1] * wet2;
            right[i] = out[1] * wet1 + out[0] * wet2;
        }
        // Flush denormals in the damping state.
        for c in self.combs.iter_mut().flatten() {
            if c.store.abs() < 1e-20 || !c.store.is_finite() {
                c.store = 0.0;
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct ReverbFx {
    s: ReverbFxSettings,
    mem: Option<Box<Reverb>>,
    mix: f32,
}

impl ReverbFx {
    pub fn set(&mut self, s: &ReverbFxSettings) {
        if s.on && !self.s.on {
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
        if let Some(r) = &mut self.mem {
            r.set(&s.reverb());
        }
    }

    /// Takes its buffers; gives back any it had.
    pub fn give(&mut self, mem: Box<Reverb>) -> Option<Box<Reverb>> {
        let old = self.mem.replace(mem);
        let s = self.s;
        self.s.on = false;
        self.set(&s);
        old
    }

    pub fn has_memory(&self) -> bool {
        self.mem.is_some()
    }

    /// How long it rings on after its input stops, frames (0 while off).
    pub fn tail(&self) -> u64 {
        match &self.mem {
            Some(r) if self.s.on && self.s.mix > 0.0 => r.tail(),
            _ => 0,
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let Some(r) = &mut self.mem else { return };
        if !self.s.on {
            return;
        }
        let to = self.s.mix.clamp(0.0, 1.0);
        wet_dry(left, right, self.mix, to, |l, r2| r.process(l, r2));
        self.mix = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_predelay_and_tail_hold_in_time_at_every_rate() {
        // On, a mid room, 50 ms pre-delay, all wet.
        let v = [1.0, 0.5, 0.4, 1.0, 50.0, 1.0];
        let mut tails = vec![];
        for fs in RATES {
            let out = kind_impulse(CODE, fs, &v, 0.5);
            // Nothing before the pre-delay and the shortest comb (about 25 ms at any rate).
            let at = first_above(&out, 1e-4).unwrap() as f32 * 1000.0 / fs;
            assert!(at > 70.0 && at < 80.0, "{fs}: {at} ms");
            assert!(out.iter().all(|x| x.is_finite()));
            tails.push(unit(CODE, fs, &v).tail(0.0) as f32 / fs);
        }
        for t in &tails {
            assert!((t - tails[1]).abs() < 0.01 * tails[1], "{tails:?}");
        }
    }
}
