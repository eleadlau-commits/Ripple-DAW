//! LFO (code 84, a modulator): a wave (the Auto Filter's six, and a smooth random one) free in
//! Hz or on the song's beat, with jitter, smoothing and invert; its value (0..1, once a block)
//! drives its mappings as a rack's macro does ([`crate::modulators`]). Its rate and smoothing
//! read the sample rate from the context each block.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::effects::Shape;
use crate::fx2::Noise;
use crate::instrument::InstrumentInfo;
use crate::modulators::{advance, smoothing_at};

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const LFO: u16 = 84;
/// How many numbers its settings take.
pub const LFO_N: usize = 10;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/lfo.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 84,
    key: "lfo",
    name: "LFO",
    role: Role::Audio,
    about: "An LFO that moves other controls. Pick a wave, a rate (free or on the beat) and an amount, then map it to any parameter on the track or a plug-in’s. Jitter and Smooth roughen or soften it.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("wave", "Wave", &["sine", "triangle", "sawUp", "sawDown", "square", "random", "smooth"], 0),
        Field::flag("sync", "Sync", false),
        Field::log("rate", "Rate", 0.01, 40.0, 1.0, "Hz")
            .param("LFO rate"),
        Field::linear("beats", "Beats", 0.0625, 64.0, 1.0, ""),
        Field::linear("amount", "Amount", 0.0, 1.0, 1.0, "")
            .param("LFO amount"),
        Field::linear("offset", "Offset", 0.0, 1.0, 0.0, "")
            .param("LFO offset"),
        Field::linear("jitter", "Jitter", 0.0, 1.0, 0.0, "")
            .param("LFO jitter"),
        Field::linear("smooth", "Smooth", 0.0, 1.0, 0.0, "")
            .param("LFO smooth"),
        Field::flag("invert", "Invert", false),
    ],
    presets: &[
        ("Slow Sine", &[("wave", Value::Name("sine")), ("rate", Value::Num(0.25)), ("amount", Value::Num(1.0))]),
        ("Eighth Square", &[("wave", Value::Name("square")), ("sync", Value::Flag(true)), ("beats", Value::Num(0.5)), ("amount", Value::Num(0.8))]),
        ("Random Steps", &[("wave", Value::Name("random")), ("sync", Value::Flag(true)), ("beats", Value::Num(0.25)), ("smooth", Value::Num(0.2))]),
    ],
    round_trip: Some(|v| {
        LfoSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(LFO, "lfo", LFO_N, Role::Audio, |_| {
    Box::<LfoUnit>::default()
})
.modulator()
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

// ---- The modulator ----

/// The LFO's waves: the Auto Filter's six, and a smooth random one.
pub const LFO_WAVES: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LfoSettings {
    pub on: bool,
    /// 0 sine, 1 triangle, 2 saw up, 3 saw down, 4 square, 5 random (stepped), 6 smooth random.
    pub wave: u32,
    pub sync: bool,
    pub hz: f32,
    pub beats: f32,
    /// How far it swings, 0..1 (1: across its mappings' whole ranges).
    pub amount: f32,
    /// Where in its cycle it starts, 0..1.
    pub offset: f32,
    /// Random wobble added to its rate each cycle, 0..1.
    pub jitter: f32,
    /// Glides its value, 0..1 (0 to 500 ms).
    pub smooth: f32,
    pub invert: bool,
}

impl Default for LfoSettings {
    fn default() -> Self {
        Self {
            on: false,
            wave: 0,
            sync: false,
            hz: 1.0,
            beats: 1.0,
            amount: 1.0,
            offset: 0.0,
            jitter: 0.0,
            smooth: 0.0,
            invert: false,
        }
    }
}

impl LfoSettings {
    /// on, wave, sync, rate (Hz), beats, amount, offset, jitter, smooth, invert.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < LFO_N {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            wave: (v[1].max(0.0) as u32).min(LFO_WAVES as u32 - 1),
            sync: v[2] != 0.0,
            hz: v[3].clamp(0.01, 40.0),
            beats: v[4].clamp(1.0 / 16.0, 64.0),
            amount: v[5].clamp(0.0, 1.0),
            offset: v[6].clamp(0.0, 1.0),
            jitter: v[7].clamp(0.0, 1.0),
            smooth: v[8].clamp(0.0, 1.0),
            invert: v[9] != 0.0,
        })
    }

    pub fn to_floats(&self) -> [f32; LFO_N] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            self.wave as f32,
            b(self.sync),
            self.hz,
            self.beats,
            self.amount,
            self.offset,
            self.jitter,
            self.smooth,
            b(self.invert),
        ]
    }
}

/// The LFO's wave at `phase` (0..1), -1..1; the random ones read their held levels (`from` the
/// last cycle's, `to` this one's).
pub fn lfo_wave(wave: u32, phase: f32, from: f32, to: f32) -> f32 {
    match wave {
        5 => to,
        6 => {
            // A cosine glide from the last level to this one over the cycle.
            let t = 0.5 - 0.5 * (std::f32::consts::PI * phase).cos();
            from + (to - from) * t
        }
        w => Shape::from_index(w).at(phase, to),
    }
}

/// The LFO's value 0..1 for a wave value -1..1.
pub fn lfo_value(s: &LfoSettings, wave: f32) -> f32 {
    let w = if s.invert { -wave } else { wave };
    (0.5 + 0.5 * s.amount * w).clamp(0.0, 1.0)
}

#[derive(Debug, Clone)]
pub struct LfoUnit {
    s: LfoSettings,
    phase: f64,
    held: [f32; 2],
    /// This cycle's rate factor (the jitter).
    wobble: f32,
    noise: Noise,
    value: f32,
}

impl Default for LfoUnit {
    fn default() -> Self {
        Self {
            s: LfoSettings::default(),
            phase: 0.0,
            held: [0.0; 2],
            wobble: 1.0,
            noise: Noise(0x0bad_cafe),
            value: 0.5,
        }
    }
}

impl Unit for LfoUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = LfoSettings::from_floats(&clean::<LFO_N>(v)) {
            self.s = s;
        }
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        let s = self.s;
        let n = l.len();
        let was = self.phase;
        self.phase = advance(self.phase, s.sync, s.hz * self.wobble, s.beats, n, ctx);
        // A new cycle: new random levels and a new wobble.
        let wrapped = if s.sync && ctx.clock.playing {
            self.phase < was
        } else {
            self.phase < was || n as f64 * s.hz as f64 / ctx.sample_rate as f64 >= 1.0
        };
        if wrapped {
            self.held = [self.held[1], self.noise.sample()];
            self.wobble = 1.0 + 0.5 * s.jitter * self.noise.sample();
        }
        let p = ((self.phase + s.offset as f64).rem_euclid(1.0)) as f32;
        let target = lfo_value(&s, lfo_wave(s.wave, p, self.held[0], self.held[1]));
        self.value += (target - self.value) * smoothing_at(500.0 * s.smooth, n, ctx.sample_rate);
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then_some(self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_rate_holds_in_hz_at_every_rate() {
        // On, a saw up at 2 Hz, free: half way up its cycle a quarter second in, three quarters
        // an eighth later.
        let s = LfoSettings {
            on: true,
            wave: 2,
            hz: 2.0,
            ..Default::default()
        };
        for fs in RATES {
            let mut u = LfoUnit::default();
            u.set(&s.to_floats());
            let c = ctx(fs);
            let n = (fs * 0.25) as usize;
            let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
            blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
            let v = u.modulation().unwrap();
            assert!((v - 0.5).abs() < 0.02, "{fs}: {v}");
            let mut l = vec![0.0; n / 2];
            let mut r = l.clone();
            blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
            let v = u.modulation().unwrap();
            assert!((v - 0.75).abs() < 0.02, "{fs}: {v}");
        }
    }
}
