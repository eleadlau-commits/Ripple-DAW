//! Auto Filter (code 8, a round-one device): a state-variable filter (Andrew Simper's
//! zero-delay-feedback SVF, [`ripple_dsp::svf`]) whose cutoff an LFO (free in Hz or on the
//! song's beat) and an envelope follower move, with drive and dry/wet. Its cutoff, LFO rate and
//! follower times are worked out at the device's sample rate. The track's built-in chain runs
//! the same [`AutoFilter`] (`crate::effects::AutoFilter`).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::devices::Device;
use crate::effects::{
    effect_of, flush, glide, short_tail, soft_clip, svf_k, Clock, Effect, FilterKind, Lfo,
    Shape, Svf, SvfCoefs, CTRL,
};
use crate::fx::{db_to_gain, fast_db};
use crate::instrument::InstrumentInfo;
use ripple_dsp::lfo::lfo_step_at;
use ripple_dsp::smooth::coef_ms_at;
use ripple_dsp::svf::svf_g_at;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 8;
/// How many numbers its settings take.
pub const FLOATS: usize = 15;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/autoFilter.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 8,
    key: "autoFilter",
    name: "Auto Filter",
    role: Role::Audio,
    about: "A resonant filter (low pass, high pass, band pass or notch) that can move by itself. An LFO sweeps it, free or on the beat, and an envelope follower opens it as the sound gets louder. Drive adds grit.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("type", "Type", &["lowpass", "highpass", "bandpass", "notch"], 0),
        Field::log("cutoff", "Cutoff", 20.0, 20000.0, 2000.0, "Hz")
            .param("Auto Filter cutoff"),
        Field::linear("resonance", "Resonance", 0.0, 1.0, 0.3, "")
            .param("Auto Filter resonance"),
        Field::linear("drive", "Drive", 0.0, 24.0, 0.0, "dB")
            .param("Auto Filter drive"),
        Field::linear("lfoAmount", "LFO amount", 0.0, 1.0, 0.0, "")
            .param("Auto Filter LFO amount"),
        Field::choice("lfoShape", "Lfo shape", &["sine", "triangle", "sawUp", "sawDown", "square", "random"], 0),
        Field::flag("lfoSync", "Lfo sync", false),
        Field::log("lfoRate", "LFO rate", 0.01, 40.0, 1.0, "Hz")
            .param("Auto Filter LFO rate"),
        Field::linear("lfoBeats", "Lfo beats", 0.0625, 16.0, 1.0, ""),
        Field::linear("lfoStereo", "Lfo stereo", 0.0, 360.0, 0.0, ""),
        Field::linear("envAmount", "Envelope", -1.0, 1.0, 0.0, "")
            .param("Auto Filter envelope"),
        Field::linear("envAttack", "Env attack", 0.1, 1000.0, 5.0, ""),
        Field::linear("envRelease", "Env release", 1.0, 3000.0, 200.0, ""),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, "")
            .param("Auto Filter dry/wet"),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "autoFilter", FLOATS, Role::Audio, |m| {
    Box::new(AutoFilterUnit {
        dev: AutoFilter::at_rate(m.sample_rate),
        on: false,
    })
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Auto Filter: the numbers [`Effect::from_floats`] reads for it.
pub struct AutoFilterUnit {
    dev: AutoFilter,
    on: bool,
}

impl Unit for AutoFilterUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::AutoFilter(s)) = effect_of(Device::AutoFilter, v) {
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

/// The envelope follower's level as a share 0..1: -48 dBFS and below is 0, full level 1.
pub fn env_share(level: f32) -> f32 {
    ((fast_db(level) + 48.0) / 48.0).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoFilterSettings {
    pub on: bool,
    pub kind: FilterKind,
    /// Hz, 20..20000.
    pub cutoff: f32,
    /// 0..1.
    pub resonance: f32,
    /// Gain into a soft clip before the filter, dB (0: none).
    pub drive_db: f32,
    /// How far the LFO moves the cutoff, 0..1 (±4 octaves).
    pub lfo_amount: f32,
    pub lfo_shape: Shape,
    /// The LFO follows the song's tempo: one cycle every `lfo_beats` beats.
    pub lfo_sync: bool,
    /// Hz, when not synced.
    pub lfo_rate: f32,
    pub lfo_beats: f32,
    /// How far the right channel's LFO runs ahead, degrees (0..360).
    pub lfo_stereo: f32,
    /// How far the sound's own level moves the cutoff, -1..1 (±4 octaves at full level).
    pub env_amount: f32,
    pub env_attack_ms: f32,
    pub env_release_ms: f32,
    /// How much of the filtered sound is heard, 0..1.
    pub mix: f32,
}

impl Default for AutoFilterSettings {
    fn default() -> Self {
        Self {
            on: false,
            kind: FilterKind::LowPass,
            cutoff: 2000.0,
            resonance: 0.3,
            drive_db: 0.0,
            lfo_amount: 0.0,
            lfo_shape: Shape::Sine,
            lfo_sync: false,
            lfo_rate: 1.0,
            lfo_beats: 1.0,
            lfo_stereo: 0.0,
            env_amount: 0.0,
            env_attack_ms: 5.0,
            env_release_ms: 200.0,
            mix: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AutoFilter {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    pub(crate) s: AutoFilterSettings,
    pub(crate) svf: [Svf; 2],
    lfo: Lfo,
    /// The cutoff in use per channel, log2 Hz (it glides to where it is sent).
    oct: [f32; 2],
    /// The follower's level (a gain).
    env: f32,
    attack: f32,
    release: f32,
    mix: f32,
}

/// How far the cutoff glides each control step towards where it is going (about 5 ms), at
/// sample rate `fs`.
fn cutoff_glide(fs: f32) -> f32 {
    (-(CTRL as f32) / (0.005 * fs)).exp()
}

impl Default for AutoFilter {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl AutoFilter {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: AutoFilterSettings::default(),
            svf: Default::default(),
            lfo: Lfo::default(),
            oct: [0.0; 2],
            env: 0.0,
            attack: 0.0,
            release: 0.0,
            mix: 0.0,
        }
    }

    pub fn set(&mut self, s: &AutoFilterSettings) {
        if s.on && !self.s.on {
            *self = AutoFilter::at_rate(self.fs);
            self.oct = [s.cutoff.clamp(20.0, 20_000.0).log2(); 2];
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
        self.attack = coef_ms_at(s.env_attack_ms, self.fs);
        self.release = coef_ms_at(s.env_release_ms, self.fs);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        self.lfo.begin(s.lfo_sync, s.lfo_beats, clock);
        let step = lfo_step_at(s.lfo_sync, s.lfo_rate, s.lfo_beats, clock.frames_per_beat, self.fs);
        let k = svf_k(s.resonance);
        let base = s.cutoff.clamp(20.0, 20_000.0).log2();
        let lfo_oct = s.lfo_amount.clamp(0.0, 1.0) * 4.0;
        let env_oct = s.env_amount.clamp(-1.0, 1.0) * 4.0;
        let offset = (s.lfo_stereo.clamp(0.0, 360.0) / 360.0) as f64;
        let drive = (s.drive_db > 0.01).then(|| db_to_gain(s.drive_db));
        let glide_to = cutoff_glide(self.fs);
        let (mix_from, mix_to) = (self.mix, s.mix.clamp(0.0, 1.0));
        let kind = s.kind;
        let mut i = 0;
        while i < n {
            let end = (i + CTRL).min(n);
            let lfo = if lfo_oct > 0.0 {
                self.lfo.tick(s.lfo_shape, offset, step * (end - i) as f64)
            } else {
                [0.0; 2]
            };
            let env = if env_oct != 0.0 {
                env_share(self.env)
            } else {
                0.0
            };
            let mut c = [SvfCoefs::new(0.0, k); 2];
            for (ch, coefs) in c.iter_mut().enumerate() {
                let target = base + lfo[ch] * lfo_oct + env * env_oct;
                self.oct[ch] = target + glide_to * (self.oct[ch] - target);
                *coefs = SvfCoefs::new(svf_g_at(self.oct[ch].exp2(), self.fs), k);
            }
            for j in i..end {
                let (xl, xr) = (left[j], right[j]);
                if env_oct != 0.0 {
                    let x = xl.abs().max(xr.abs());
                    let a = if x > self.env {
                        self.attack
                    } else {
                        self.release
                    };
                    self.env = x + a * (self.env - x);
                }
                let (il, ir) = match drive {
                    Some(g) => (soft_clip(xl * g), soft_clip(xr * g)),
                    None => (xl, xr),
                };
                let yl = self.svf[0].tick(&c[0], kind, il);
                let yr = self.svf[1].tick(&c[1], kind, ir);
                let m = glide(mix_from, mix_to, j, n);
                left[j] = xl + (yl - xl) * m;
                right[j] = xr + (yr - xr) * m;
            }
            i = end;
        }
        self.mix = mix_to;
        for f in &mut self.svf {
            f.flush();
        }
        flush(&mut self.env);
        for o in &mut self.oct {
            if !o.is_finite() {
                *o = base;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_cutoff_holds_in_hz_at_every_rate() {
        // On, low pass at 1 kHz, a little resonance, nothing moving it, all wet.
        let mut v = [0.0; FLOATS];
        v[0] = 1.0;
        v[2] = 1000.0;
        v[3] = 0.3;
        v[9] = 1.0;
        v[13] = 200.0;
        v[12] = 5.0;
        v[14] = 1.0;
        for fs in RATES {
            let pass = db(kind_gain(CODE, fs, &v, 200.0));
            let at = db(kind_gain(CODE, fs, &v, 1000.0));
            let stop = db(kind_gain(CODE, fs, &v, 8000.0));
            assert!(pass.abs() < 0.5, "{fs}: {pass}");
            assert!((at + 3.0).abs() < 1.5, "{fs}: {at}");
            assert!(stop < -30.0, "{fs}: {stop}");
        }
    }
}
