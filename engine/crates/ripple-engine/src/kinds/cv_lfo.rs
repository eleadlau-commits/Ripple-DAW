//! CV LFO (code 114): the LFO modulator's seven waves (`modulators.rs`), free in hertz or on
//! the song's beat, worked out every frame and sent to an interface output as a control
//! voltage: `offset + level × wave`, the wave bipolar (-1..1) or unipolar (0..1). Its value
//! also drives its mappings as the LFO's does, so one device can move a modular and a Ripple
//! parameter together.
//!
//! As Max for Live's CV LFO (CV Tools, studied through Ableton's public pages only).

use ripple_device_sdk::{Check, Field, Manifest, Value};
use super::cv_io::{self, board_slot, board_write, out_channel};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::effects::synced_phase;
use crate::fx2::Noise;
use crate::instrument::InstrumentInfo;
use crate::modulators::{lfo_value, lfo_wave, LfoSettings, LFO_N};

/// Its code: saved by the page in songs (`core/devices/cv-lfo.js`). Never change it.
pub const CODE: u16 = 114;
pub const FLOATS: usize = LFO_N + 5;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cvLfo.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 114,
    key: "cvLfo",
    name: "CV LFO",
    role: crate::chain::Role::Audio,
    about: "An LFO sent to an interface output as a control voltage, to move a modular synth. It runs free in hertz or on the song’s beat, with seven waves, a level and an offset. Its value can also move mapped controls. Desktop app only.",
    fields: &[
        Field::flag("on", "On", true),
        Field::choice("wave", "Wave", &["sine", "triangle", "sawUp", "sawDown", "square", "random", "smooth"], 0),
        Field::flag("sync", "Sync", false),
        Field::log("rate", "Rate", 0.01, 40.0, 1.0, "Hz")
            .param("CV LFO rate"),
        Field::linear("beats", "Beats", 0.0625, 64.0, 1.0, ""),
        Field::linear("amount", "Amount", 0.0, 1.0, 1.0, "%")
            .param("CV LFO amount"),
        Field::linear("offset", "Phase", 0.0, 1.0, 0.0, "%")
            .param("CV LFO phase"),
        Field::linear("jitter", "Jitter", 0.0, 1.0, 0.0, "%")
            .param("CV LFO jitter"),
        Field::linear("smooth", "Smooth", 0.0, 1.0, 0.0, "%")
            .param("CV LFO smooth"),
        Field::flag("invert", "Invert", false),
        Field::linear("level", "Level", 0.0, 10.0, 5.0, "V")
            .param("CV LFO level"),
        Field::linear("cvOffset", "Offset", -10.0, 10.0, 0.0, "V")
            .param("CV LFO offset"),
        Field::flag("bipolar", "Bipolar", true),
        Field::int("out", "Out", 0.0, 32.0, 0.0),
    ],
    presets: &[
        ("Slow Sine", &[("wave", Value::Name("sine")), ("rate", Value::Num(0.2)), ("level", Value::Num(5.0)), ("out", Value::Num(3.0))]),
        ("Synced Triangle", &[("wave", Value::Name("triangle")), ("sync", Value::Flag(true)), ("beats", Value::Num(4.0)), ("level", Value::Num(5.0)), ("bipolar", Value::Flag(false)), ("out", Value::Num(3.0))]),
        ("Sample and Hold", &[("wave", Value::Name("random")), ("sync", Value::Flag(true)), ("beats", Value::Num(0.25)), ("level", Value::Num(3.0)), ("out", Value::Num(3.0))]),
        ("Drifting Random", &[("wave", Value::Name("smooth")), ("rate", Value::Num(0.5)), ("jitter", Value::Num(0.5)), ("smooth", Value::Num(0.3)), ("level", Value::Num(2.0)), ("out", Value::Num(3.0))]),
    ],
    check: Check {
        card: "cv-lfo",
        heard: &[],
    },
    round_trip: Some(|v| CvLfoSettings::from_floats(v).map(|s| s.to_floats().to_vec()).unwrap_or_default()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "cvLfo", FLOATS, Role::Audio, |m| {
    Box::new(CvLfoUnit::at_rate(m.max_block, m.sample_rate))
})
.manifest(&MANIFEST)
.modulator()
.bench("CV LFO (smooth random, synced)", || {
    CvLfoSettings {
        lfo: LfoSettings {
            on: true,
            wave: 6,
            sync: true,
            beats: 0.5,
            smooth: 0.2,
            ..Default::default()
        },
        out: 3,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CvLfoSettings {
    pub lfo: LfoSettings,
    /// Volts at the wave's peak, 0..10.
    pub level: f32,
    /// Volts added, -10..10.
    pub offset: f32,
    /// The wave swings -1..1 (else 0..1).
    pub bipolar: bool,
    pub out: u8,
    pub slot: f32,
}

impl Default for CvLfoSettings {
    fn default() -> Self {
        Self {
            lfo: LfoSettings {
                on: true,
                ..LfoSettings::default()
            },
            level: 5.0,
            offset: 0.0,
            bipolar: true,
            out: 0,
            slot: 0.0,
        }
    }
}

impl CvLfoSettings {
    /// The LFO's numbers, then level, offset, bipolar, out, board slot.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < FLOATS {
            return None;
        }
        let k = LFO_N;
        Some(Self {
            lfo: LfoSettings::from_floats(v)?,
            level: v[k].clamp(0.0, 10.0),
            offset: v[k + 1].clamp(-10.0, 10.0),
            bipolar: v[k + 2] != 0.0,
            out: out_channel(v[k + 3]),
            slot: v[k + 4],
        })
    }

    pub fn to_floats(&self) -> [f32; FLOATS] {
        let mut v = [0.0; FLOATS];
        v[..LFO_N].copy_from_slice(&self.lfo.to_floats());
        v[LFO_N..].copy_from_slice(&[
            self.level,
            self.offset,
            self.bipolar as u32 as f32,
            self.out as f32,
            self.slot,
        ]);
        v
    }
}

/// The voltage for a wave value (-1..1, its invert already taken).
pub fn lfo_volts(s: &CvLfoSettings, wave: f32) -> f32 {
    let w = wave * s.lfo.amount;
    let w = if s.bipolar { w } else { 0.5 + 0.5 * w };
    s.offset + s.level * w
}

pub struct CvLfoUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: CvLfoSettings,
    phase: f64,
    held: [f32; 2],
    wobble: f32,
    noise: Noise,
    /// The smoothed wave (-1..1, inverted when asked).
    wave: f32,
    buf: Vec<f32>,
}

impl CvLfoUnit {
    pub fn new(max_block: usize) -> Self {
        Self::at_rate(max_block, crate::SAMPLE_RATE as f32)
    }

    /// The same, at sample rate `fs`.
    pub fn at_rate(max_block: usize, fs: f32) -> Self {
        Self {
            fs,
            s: CvLfoSettings::default(),
            phase: 0.0,
            held: [0.0; 2],
            wobble: 1.0,
            noise: Noise(0x5eed_cafe),
            wave: 0.0,
            buf: vec![0.0; max_block],
        }
    }

    /// One block of volts into its buffer.
    pub fn render(&mut self, n: usize, clock: &crate::effects::Clock) -> &[f32] {
        let s = self.s;
        let l = s.lfo;
        let n = n.min(self.buf.len());
        let fpb = clock.frames_per_beat.max(1.0);
        let synced = l.sync && clock.playing;
        let step = if l.sync {
            1.0 / (l.beats.max(1.0 / 64.0) as f64 * fpb)
        } else {
            l.hz.max(0.0) as f64 / self.fs as f64
        };
        let smooth = cv_io::slew_step_at(500.0 * l.smooth, self.fs);
        for (i, o) in self.buf[..n].iter_mut().enumerate() {
            let was = self.phase;
            self.phase = if synced {
                synced_phase(clock.quarters + i as f64 / fpb, l.beats)
            } else {
                (self.phase + step * self.wobble as f64).rem_euclid(1.0)
            };
            if self.phase < was {
                self.held = [self.held[1], self.noise.sample()];
                self.wobble = 1.0 + 0.5 * l.jitter * self.noise.sample();
            }
            let p = ((self.phase + l.offset as f64).rem_euclid(1.0)) as f32;
            let w = lfo_wave(l.wave, p, self.held[0], self.held[1]);
            let w = if l.invert { -w } else { w };
            self.wave += (w - self.wave) * smooth;
            *o = lfo_volts(&s, self.wave);
        }
        &self.buf[..n]
    }
}

impl Unit for CvLfoUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = CvLfoSettings::from_floats(&clean::<FLOATS>(v)) {
            self.s = s;
        }
    }
    fn always(&self) -> bool {
        self.s.lfo.on && self.s.out != 0
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        if !self.s.lfo.on {
            return;
        }
        let s = self.s;
        let last = self.render(l.len(), &ctx.clock).last().copied();
        let n = l.len().min(self.buf.len());
        if s.out != 0 {
            for x in &mut self.buf[..n] {
                *x = cv_io::volts_to_sample(*x);
            }
            cv_io::send(ctx.io, s.out, &self.buf[..n]);
        }
        if let Some(slot) = board_slot(s.slot) {
            board_write(slot, 0, last.unwrap_or(0.0));
        }
    }
    fn modulation(&self) -> Option<f32> {
        // As the LFO's: the wave (its invert already in it) across the mappings.
        let l = LfoSettings {
            invert: false,
            ..self.s.lfo
        };
        l.on.then(|| lfo_value(&l, self.wave))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Clock;

    #[test]
    fn settings_round_trip() {
        let s = CvLfoSettings {
            level: 2.0,
            offset: -1.0,
            bipolar: false,
            out: 4,
            slot: 3.0,
            ..Default::default()
        };
        assert_eq!(CvLfoSettings::from_floats(&s.to_floats()), Some(s));
    }

    #[test]
    fn a_square_swings_between_its_levels() {
        let mut u = CvLfoUnit::new(48_000);
        let mut s = CvLfoSettings::default();
        s.lfo.wave = 4;
        s.lfo.hz = 10.0;
        s.level = 5.0;
        s.offset = 1.0;
        u.set(&s.to_floats());
        let v = u.render(48_000, &Clock::STOPPED).to_vec();
        let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        assert!((hi - 6.0).abs() < 1e-4 && (lo + 4.0).abs() < 1e-4, "{lo} {hi}");
        // Ten cycles a second: ten rising edges.
        let rises = v.windows(2).filter(|w| w[0] < 0.0 && w[1] > 0.0).count();
        assert!((9..=10).contains(&rises), "{rises}");
        s.bipolar = false;
        u.set(&s.to_floats());
        let v = u.render(48_000, &Clock::STOPPED).to_vec();
        let lo = v.iter().copied().fold(f32::MAX, f32::min);
        assert!((lo - 1.0).abs() < 1e-4, "{lo}");
    }

    #[test]
    fn synced_it_follows_the_beat() {
        let mut u = CvLfoUnit::new(4096);
        let mut s = CvLfoSettings::default();
        s.lfo.wave = 2; // saw up
        s.lfo.sync = true;
        s.lfo.beats = 1.0;
        u.set(&s.to_floats());
        let clock = Clock {
            playing: true,
            quarters: 0.5,
            frames_per_beat: 24_000.0,
        };
        let v = u.render(16, &clock);
        // Half a beat into a one-beat saw: its middle.
        assert!(v[0].abs() < 0.01, "{}", v[0]);
    }
}
