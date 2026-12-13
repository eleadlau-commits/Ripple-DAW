//! Phaser-Flanger (code 10, a round-one device): Live 12's three modes. The Phaser runs 2 to 12
//! first-order allpass stages swept by an LFO (notches spread through the spectrum); the Flanger
//! and the Doubler sweep a short delay. Its sweep, rate and delays are worked out at the
//! device's sample rate and its lines sized for it. The track's built-in chain runs the same
//! [`Phaser`] (`crate::effects::Phaser`).

use ripple_device_sdk::{Field, Manifest, Saved};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::devices::Device;
use crate::effects::{
    effect_of, flush, glide, read_frac, short_tail, Clock, Effect, Lfo, Shape, CHORUS_LEN, CTRL,
};
use crate::instrument::InstrumentInfo;
use ripple_dsp::interp::ring_for;
use ripple_dsp::lfo::lfo_step_at;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 10;
/// How many numbers its settings take.
pub const FLOATS: usize = 11;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/phaser.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 10,
    key: "phaser",
    name: "Phaser",
    role: Role::Audio,
    about: "Sweeps notches through the sound. Mode picks a phaser, a flanger or a doubler; Poles set how many notches, Rate the speed (free or on the beat), and Feedback the intensity.",
    fields: &[
        Field::flag("on", "On", false),
        Field::int("poles", "Poles", 2.0, 12.0, 4.0).saved(Saved::OneOf(&[2.0, 4.0, 6.0, 8.0, 10.0, 12.0])),
        Field::log("freq", "Frequency", 20.0, 18000.0, 800.0, "Hz")
            .param("Phaser frequency"),
        Field::log("rate", "Rate", 0.01, 40.0, 0.5, "Hz")
            .param("Phaser rate"),
        Field::flag("sync", "Sync", false),
        Field::linear("beats", "Beats", 0.0625, 16.0, 4.0, ""),
        Field::linear("depth", "Depth", 0.0, 1.0, 0.6, "")
            .param("Phaser depth"),
        Field::linear("feedback", "Feedback", -0.95, 0.95, 0.3, "")
            .param("Phaser feedback"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "")
            .param("Phaser dry/wet"),
        Field::choice("mode", "Mode", &["phaser", "flanger", "doubler"], 0),
        Field::linear("time", "Time", 0.1, 40.0, 2.5, ""),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "phaser", FLOATS, Role::Audio, |m| {
    Box::new(PhaserUnit {
        dev: Phaser::at_rate(m.sample_rate),
        on: false,
    })
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Phaser-Flanger: on, poles, freq, rate, sync, beats, depth, feedback, mix, mode, time.
pub struct PhaserUnit {
    dev: Phaser,
    on: bool,
}

impl Unit for PhaserUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Phaser(s)) = effect_of(Device::Phaser, v) {
            self.on = s.on;
            self.dev.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        if self.on {
            self.dev.process(l, r, &ctx.clock);
        }
    }
    fn tail(&self, _beat: f64) -> u64 {
        if self.on {
            short_tail(self.dev.fs)
        } else {
            0
        }
    }
}

// ---- The DSP ----

/// The most allpass stages a phaser channel runs.
pub const PHASER_POLES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhaserSettings {
    pub on: bool,
    /// Allpass stages, 2..12 (even): two make one notch.
    pub poles: u32,
    /// The sweep's centre, Hz.
    pub freq: f32,
    /// Hz, when not synced.
    pub rate: f32,
    pub sync: bool,
    pub beats: f32,
    /// How far the sweep goes, 0..1 (±3 octaves).
    pub depth: f32,
    /// -0.95..0.95.
    pub feedback: f32,
    pub mix: f32,
    /// Phaser, Flanger or Doubler (Live 12's Phaser-Flanger modes).
    pub mode: PhaserMode,
    /// Flanger and Doubler: the delay at the sweep's centre, ms (0.1..40).
    pub time_ms: f32,
}

/// The Phaser-Flanger's modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhaserMode {
    /// Allpass stages: notches spread through the spectrum.
    #[default]
    Phaser,
    /// A short delay swept by the LFO, with feedback: notches in a comb, evenly spaced.
    Flanger,
    /// A longer delay (about 10 to 40 ms) gently swept, no feedback: a second player slightly
    /// out of time and tune.
    Doubler,
}

impl PhaserMode {
    pub fn from_index(i: f32) -> Self {
        match i.round() as i32 {
            1 => PhaserMode::Flanger,
            2 => PhaserMode::Doubler,
            _ => PhaserMode::Phaser,
        }
    }
}

impl Default for PhaserSettings {
    fn default() -> Self {
        Self {
            on: false,
            poles: 4,
            freq: 800.0,
            rate: 0.5,
            sync: false,
            beats: 4.0,
            depth: 0.6,
            feedback: 0.3,
            mix: 0.5,
            mode: PhaserMode::Phaser,
            time_ms: 2.5,
        }
    }
}

/// The Flanger's or Doubler's delay, frames, for the LFO at `lfo` (-1..1): the Flanger sweeps
/// from almost nothing to twice its time, the Doubler ±3 ms around its time. Held inside the
/// line ([`CHORUS_LEN`]). At the standard rate.
pub fn flanger_delay(mode: PhaserMode, time_ms: f32, depth: f32, lfo: f32) -> f32 {
    flanger_delay_at(mode, time_ms, depth, lfo, crate::SAMPLE_RATE as f32, CHORUS_LEN)
}

/// [`flanger_delay`] at sample rate `fs`, held inside a line of `len` frames.
pub fn flanger_delay_at(
    mode: PhaserMode,
    time_ms: f32,
    depth: f32,
    lfo: f32,
    fs: f32,
    len: usize,
) -> f32 {
    let t = time_ms.clamp(0.1, 40.0);
    let d = depth.clamp(0.0, 1.0);
    let ms = match mode {
        PhaserMode::Doubler => t.max(8.0) + 3.0 * d * lfo,
        _ => t * (1.0 + 0.95 * d * lfo),
    };
    (ms * 0.001 * fs).clamp(1.0, (len - 4) as f32)
}

/// A first-order allpass's coefficient for a break frequency, at the standard rate.
pub fn allpass_coef(freq: f32) -> f32 {
    allpass_coef_at(freq, crate::SAMPLE_RATE as f32)
}

/// [`allpass_coef`] at sample rate `fs`.
pub fn allpass_coef_at(freq: f32, fs: f32) -> f32 {
    let t = (std::f32::consts::PI * freq.clamp(10.0, 0.45 * fs) / fs).tan();
    (t - 1.0) / (t + 1.0)
}

#[derive(Debug, Clone)]
pub struct Phaser {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    pub(crate) s: PhaserSettings,
    pub(crate) z: [[f32; PHASER_POLES]; 2],
    last: [f32; 2],
    lfo: Lfo,
    mix: f32,
    /// The Flanger's and Doubler's delay lines (made with the device) and where they write.
    line: [Box<[f32]>; 2],
    write: usize,
}

impl Default for Phaser {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Phaser {
    /// One running at sample rate `fs`, its lines sized for it (made here: control side).
    pub fn at_rate(fs: f32) -> Self {
        let len = ring_for(CHORUS_LEN, fs);
        Self {
            fs,
            s: PhaserSettings::default(),
            z: [[0.0; PHASER_POLES]; 2],
            last: [0.0; 2],
            lfo: Lfo::default(),
            mix: 0.0,
            line: [
                vec![0.0; len].into_boxed_slice(),
                vec![0.0; len].into_boxed_slice(),
            ],
            write: 0,
        }
    }

    pub fn set(&mut self, s: &PhaserSettings) {
        if (s.on && !self.s.on) || s.mode != self.s.mode {
            // Starts afresh (in place: nothing is allocated).
            self.z = [[0.0; PHASER_POLES]; 2];
            self.last = [0.0; 2];
            for l in &mut self.line {
                l.fill(0.0);
            }
            if s.on && !self.s.on {
                self.mix = s.mix.clamp(0.0, 1.0);
            }
        }
        self.s = *s;
    }

    /// The Flanger and Doubler: a swept delay (the right side a quarter cycle on).
    fn process_delay(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        let s = self.s;
        let n = left.len();
        self.lfo.begin(s.sync, s.beats, clock);
        let step = lfo_step_at(s.sync, s.rate, s.beats, clock.frames_per_beat, self.fs);
        let fb = if s.mode == PhaserMode::Doubler {
            0.0
        } else {
            s.feedback.clamp(-0.95, 0.95)
        };
        let (mix_from, mix_to) = (self.mix, s.mix.clamp(0.0, 1.0));
        let len = self.line[0].len();
        let mask = len - 1;
        let mut i = 0;
        while i < n {
            let end = (i + CTRL).min(n);
            let lfo = self.lfo.tick(Shape::Sine, 0.25, step * (end - i) as f64);
            let d = [
                flanger_delay_at(s.mode, s.time_ms, s.depth, lfo[0], self.fs, len),
                flanger_delay_at(s.mode, s.time_ms, s.depth, lfo[1], self.fs, len),
            ];
            for j in i..end {
                let m = glide(mix_from, mix_to, j, n);
                for (ch, x) in [&mut left[j], &mut right[j]].into_iter().enumerate() {
                    let v = *x + fb * self.last[ch];
                    self.line[ch][self.write] = if v.abs() < 1e-20 { 0.0 } else { v };
                    let y = read_frac(&self.line[ch], self.write, d[ch]);
                    self.last[ch] = y;
                    // The Flanger sums dry and delayed (its notches); Dry/Wet blends towards it.
                    let wet = if s.mode == PhaserMode::Flanger {
                        0.5 * (*x + y)
                    } else {
                        y
                    };
                    *x += (wet - *x) * m;
                }
                self.write = (self.write + 1) & mask;
            }
            i = end;
        }
        self.mix = mix_to;
        for l in &mut self.last {
            flush(l);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        if self.s.mode != PhaserMode::Phaser {
            self.process_delay(left, right, clock);
            return;
        }
        let s = self.s;
        let n = left.len();
        let poles = ((s.poles.clamp(2, PHASER_POLES as u32) / 2) * 2) as usize;
        self.lfo.begin(s.sync, s.beats, clock);
        let step = lfo_step_at(s.sync, s.rate, s.beats, clock.frames_per_beat, self.fs);
        let depth = s.depth.clamp(0.0, 1.0) * 3.0;
        let centre = s.freq.clamp(20.0, 18_000.0);
        let fb = s.feedback.clamp(-0.95, 0.95);
        let (mix_from, mix_to) = (self.mix, s.mix.clamp(0.0, 1.0));
        let mut i = 0;
        while i < n {
            let end = (i + CTRL).min(n);
            let lfo = self.lfo.tick(Shape::Sine, 0.25, step * (end - i) as f64);
            let a = [
                allpass_coef_at(centre * (depth * lfo[0]).exp2(), self.fs),
                allpass_coef_at(centre * (depth * lfo[1]).exp2(), self.fs),
            ];
            for j in i..end {
                let m = glide(mix_from, mix_to, j, n);
                for (ch, x) in [&mut left[j], &mut right[j]].into_iter().enumerate() {
                    let mut y = *x + fb * self.last[ch];
                    for z in &mut self.z[ch][..poles] {
                        let out = a[ch] * y + *z;
                        *z = y - a[ch] * out;
                        y = out;
                    }
                    self.last[ch] = y;
                    *x += (y - *x) * m;
                }
            }
            i = end;
        }
        self.mix = mix_to;
        for z in self.z.iter_mut().flatten() {
            flush(z);
        }
        for l in &mut self.last {
            flush(l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_notch_and_delays_hold_at_every_rate() {
        for fs in RATES {
            // An allpass stage's break frequency is where it turns the phase 90°.
            let a = allpass_coef_at(1000.0, fs);
            let w = std::f32::consts::TAU * 1000.0 / fs;
            let (re, im) = (a + w.cos(), -w.sin());
            let (dre, dim) = (1.0 + a * w.cos(), -a * w.sin());
            let phase = im.atan2(re) - dim.atan2(dre);
            assert!((phase.abs() - std::f32::consts::FRAC_PI_2).abs() < 0.01, "{fs}");
            // The Doubler at 30 ms, no sweep: 30 ms late at any rate.
            let v = [1.0, 4.0, 800.0, 0.5, 0.0, 4.0, 0.0, 0.0, 1.0, 2.0, 30.0];
            let out = kind_impulse(CODE, fs, &v, 0.1);
            let at = first_above(&out, 0.1).unwrap() as f32 * 1000.0 / fs;
            assert!((at - 30.0).abs() < 0.1, "{fs}: {at} ms");
        }
    }
}
