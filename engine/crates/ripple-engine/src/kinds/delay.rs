//! Delay (code 7, a round-one device): a stereo delay with ping-pong, a darkening tone and
//! dry/wet. Its time follows the song's tempo or is set in ms, and glides when it changes, like
//! tape. Its 4 s of buffers ([`Delay`]) are sized for the device's sample rate and made with it,
//! on the control side; a track's built-in Delay gets the same buffers when first switched on
//! ([`crate::effects::Memory`]). The track's built-in chain runs the same [`DelayFx`]
//! (`crate::effects::DelayFx`).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{wet_dry, Clock, Effect};
use crate::fx::{Biquad, Coefs};
use crate::instrument::InstrumentInfo;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 7;
/// How many numbers its settings take.
pub const FLOATS: usize = 8;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/delay.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 7,
    key: "delay",
    name: "Delay",
    role: Role::Audio,
    about: "A stereo delay on the song’s beat or in milliseconds, with feedback, ping-pong and a tone filter in the loop. On a return track it is fully wet.",
    fields: &[
        Field::flag("on", "On", false),
        Field::flag("sync", "Sync", true),
        Field::linear("beats", "Beats", 0.0625, 4.0, 0.75, ""),
        Field::log("time", "Time", 1.0, 4000.0, 375.0, "ms")
            .param("Delay time"),
        Field::linear("feedback", "Feedback", 0.0, 0.95, 0.35, "")
            .param("Delay feedback"),
        Field::flag("pingPong", "Ping pong", true),
        Field::log("tone", "Tone", 200.0, 20000.0, 6000.0, "Hz")
            .param("Delay tone"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.3, "")
            .param("Delay dry/wet"),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "delay", FLOATS, Role::Audio, |m| {
    Box::new(DelayUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Delay: on, sync, beats, ms, feedback, ping-pong, tone, mix; its buffers made with it.
pub struct DelayUnit(DelayFx);

impl DelayUnit {
    /// One running at sample rate `fs`, with its buffers (control side).
    pub fn at_rate(fs: f32) -> Self {
        let mut d = DelayFx::default();
        d.give(Box::new(Delay::at_rate(fs)));
        Self(d)
    }
}

impl Unit for DelayUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Delay(s)) = Effect::from_floats(crate::devices::Device::Delay, v) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, beat: f64) -> u64 {
        self.0.tail(beat)
    }
}

// ---- The DSP ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelayFxSettings {
    pub on: bool,
    /// The time follows the song's tempo (`beats`), or is `ms`.
    pub sync: bool,
    pub beats: f32,
    pub ms: f32,
    pub feedback: f32,
    pub ping_pong: bool,
    /// The echoes darken above this, Hz.
    pub tone: f32,
    pub mix: f32,
}

impl Default for DelayFxSettings {
    fn default() -> Self {
        Self {
            on: false,
            sync: true,
            beats: 0.75,
            ms: 375.0,
            feedback: 0.35,
            ping_pong: true,
            tone: 6000.0,
            mix: 0.3,
        }
    }
}

impl DelayFxSettings {
    /// A return's: on and all wet.
    pub fn send() -> Self {
        Self {
            on: true,
            mix: 1.0,
            ..Self::default()
        }
    }
}

/// A delay's time in frames: `beats` of the tempo when synced, else `ms` (at the standard rate).
pub fn delay_frames(sync: bool, beats: f32, ms: f32, frames_per_beat: f64) -> f64 {
    delay_frames_at(sync, beats, ms, frames_per_beat, crate::SAMPLE_RATE as f32)
}

/// [`delay_frames`] at sample rate `fs`.
pub fn delay_frames_at(sync: bool, beats: f32, ms: f32, frames_per_beat: f64, fs: f32) -> f64 {
    if sync {
        beats.max(0.0) as f64 * frames_per_beat
    } else {
        ms.max(0.0) as f64 * 0.001 * fs as f64
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelaySettings {
    /// The delay time in beats of the song's tempo.
    pub beats: f32,
    pub feedback: f32,
    /// Echoes alternate left and right.
    pub ping_pong: bool,
    /// The echoes darken above this, Hz.
    pub tone: f32,
}

impl Default for DelaySettings {
    fn default() -> Self {
        Self {
            beats: 0.75,
            feedback: 0.35,
            ping_pong: true,
            tone: 6000.0,
        }
    }
}

/// The longest delay, in frames (4 s) at the standard rate ([`delay_max`] at another).
pub const DELAY_MAX: usize = 4 * crate::SAMPLE_RATE as usize;

/// The longest delay at sample rate `fs`, frames (4 s): [`DELAY_MAX`] at the standard rate.
pub fn delay_max(fs: f32) -> usize {
    4 * fs as usize
}

/// A stereo delay. Its time follows the tempo and glides when it changes, like tape.
#[derive(Debug, Clone)]
pub struct Delay {
    /// The sample rate, Hz, the longest delay at it (frames) and the time's glide per frame
    /// (about 50 ms).
    fs: f32,
    max: usize,
    glide: f32,
    s: DelaySettings,
    buf: [Vec<f32>; 2],
    write: usize,
    /// The delay in use, frames, gliding towards the target.
    time: f32,
    tone: Biquad,
}

impl Default for Delay {
    fn default() -> Self {
        Self::new()
    }
}

impl Delay {
    /// One at the standard rate (its 4 s of buffers made here: on the control side).
    pub fn new() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }

    /// One running at sample rate `fs`, its 4 s of buffers sized for it.
    pub fn at_rate(fs: f32) -> Self {
        let max = delay_max(fs);
        let mut d = Self {
            fs,
            max,
            glide: 1.0 / (fs / 20.0),
            s: DelaySettings::default(),
            buf: [vec![0.0; max + 2], vec![0.0; max + 2]],
            write: 0,
            time: 0.0,
            tone: Biquad::default(),
        };
        d.set(&DelaySettings::default());
        d
    }

    /// The rate it runs at, Hz.
    pub fn sample_rate(&self) -> f32 {
        self.fs
    }

    pub fn set(&mut self, s: &DelaySettings) {
        self.s = *s;
        self.s.feedback = s.feedback.clamp(0.0, 0.95);
        self.tone.set(Coefs::low_pass_at(s.tone, self.fs as f64));
    }

    /// How long the echoes take to fade below -90 dB, frames (for skipping a silent return).
    pub fn tail(&self, beat: f64) -> u64 {
        let t = self.target(beat) as f64;
        let fb = self.s.feedback.max(0.01) as f64;
        (t * (-4.5 / fb.log10()).min(200.0) + t) as u64
    }

    fn target(&self, beat: f64) -> f32 {
        ((self.s.beats.max(0.0) as f64 * beat) as f32).clamp(1.0, (self.max - 1) as f32)
    }

    fn read(buf: &[f32], write: usize, delay: f32) -> f32 {
        let len = buf.len();
        let pos = write as f32 - delay;
        let pos = if pos < 0.0 { pos + len as f32 } else { pos };
        let i = pos as usize;
        let frac = pos - i as f32;
        let a = buf[i % len];
        let b = buf[(i + 1) % len];
        a + (b - a) * frac
    }

    /// Replaces the block with its echoes (a return is all wet). `beat`: frames per beat.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], beat: f64) {
        let target = self.target(beat);
        if self.time == 0.0 {
            self.time = target;
        }
        let len = self.buf[0].len();
        let fb = self.s.feedback;
        let n = left.len();
        for i in 0..n {
            // Glide over about 50 ms: a tape-like pitch bend, never a jump.
            self.time += (target - self.time) * self.glide;
            let dl = Self::read(&self.buf[0], self.write, self.time);
            let dr = Self::read(&self.buf[1], self.write, self.time);
            let (inl, inr) = (left[i], right[i]);
            let (wl, wr) = if self.s.ping_pong {
                // The input enters on the left only; each echo crosses over.
                ((inl + inr) * 0.5 + dr * fb, dl * fb)
            } else {
                (inl + dl * fb, inr + dr * fb)
            };
            self.buf[0][self.write] = wl;
            self.buf[1][self.write] = wr;
            self.write = (self.write + 1) % len;
            left[i] = dl;
            right[i] = dr;
        }
        self.tone.process(left, right);
        for b in &mut self.buf {
            let w = (self.write + len - 1) % len;
            if !b[w].is_finite() {
                b.fill(0.0); // a blow-up: start again (cannot happen with feedback < 1)
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct DelayFx {
    s: DelayFxSettings,
    mem: Option<Box<Delay>>,
    mix: f32,
}

impl DelayFx {
    pub fn set(&mut self, s: &DelayFxSettings) {
        if s.on && !self.s.on {
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
        if let Some(d) = &mut self.mem {
            d.set(&DelaySettings {
                beats: 1.0, // the time is given in frames per "beat" when it runs
                feedback: s.feedback,
                ping_pong: s.ping_pong,
                tone: s.tone,
            });
        }
    }

    pub fn give(&mut self, mem: Box<Delay>) -> Option<Box<Delay>> {
        let old = self.mem.replace(mem);
        let s = self.s;
        self.s.on = false;
        self.set(&s);
        old
    }

    pub fn has_memory(&self) -> bool {
        self.mem.is_some()
    }

    /// How long it rings on after its input stops at this tempo (`frames_per_beat`), frames.
    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        let s = &self.s;
        match &self.mem {
            Some(d) if s.on && s.mix > 0.0 => {
                d.tail(delay_frames_at(s.sync, s.beats, s.ms, frames_per_beat, d.fs).max(1.0))
            }
            _ => 0,
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        let Some(d) = &mut self.mem else { return };
        if !self.s.on {
            return;
        }
        let s = self.s;
        let frames = delay_frames_at(s.sync, s.beats, s.ms, clock.frames_per_beat, d.fs).max(1.0);
        let to = s.mix.clamp(0.0, 1.0);
        wet_dry(left, right, self.mix, to, |l, r| d.process(l, r, frames));
        self.mix = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_time_in_ms_holds_at_every_rate() {
        // On, free (100 ms), no feedback, not ping-pong, bright, all wet.
        let v = [1.0, 0.0, 1.0, 100.0, 0.0, 0.0, 20_000.0, 1.0];
        for fs in RATES {
            let out = kind_impulse(CODE, fs, &v, 0.3);
            let at = first_above(&out, 0.05).unwrap() as f32 * 1000.0 / fs;
            assert!((at - 100.0).abs() < 0.5, "{fs}: {at} ms");
        }
        // Four seconds fit at any rate.
        assert_eq!(Delay::at_rate(96_000.0).buf[0].len(), 4 * 96_000 + 2);
    }
}
