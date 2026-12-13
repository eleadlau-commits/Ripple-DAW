//! Grain Delay: a delay whose echoes are cut into short grains, each played at its own pitch
//! and from a slightly different time.
//!
//! The input goes into a tape (a ring). `frequency` times a second a grain starts: it reads the
//! tape `time` back (ms, or a note value of the tempo), plus up to `spray` ms at random, for two
//! grain periods under a Hann window, so grains overlap by half and sum to a steady level
//! (constant overlap-add; e.g. U. Zölzer (ed.), *DAFX*, 2nd ed., Wiley 2011, ch. 7, "Time-segment
//! processing"). Each grain's read head moves at its pitch ratio (`pitch`, plus up to an octave
//! at random with `random`); a grain that reads faster than the tape is written starts further
//! back so it never overtakes the write head. The echoes feed back into the tape (softly
//! clipped). Granular synthesis in general: C. Roads, *Microsound* (MIT Press, 2001).
//!
//! The read heads use 4-point Hermite interpolation ([`crate::fx2::read_ring`]); the window is a
//! cosine made by a two-term recurrence (no per-sample `sin`). The tape is made with the device;
//! nothing is allocated while it runs.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{soft_clip, Clock};
use crate::fx2::{flush, read_ring, Noise};
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::interp::ring_for;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 24;
/// How many numbers its settings take.
pub const FLOATS: usize = GRAIN_DELAY_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/grainDelay.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 24,
    key: "grainDelay",
    name: "Grain Delay",
    role: Role::Audio,
    about: "A delay cut into small grains, each one transposed. Pitch sets the shift, Random and Spray add chaos, and Frequency how many grains there are. Feedback builds rising or falling clouds.",
    fields: &[
        Field::flag("on", "On", false),
        Field::flag("sync", "Sync", false),
        Field::linear("beats", "Beats", 0.125, 2.0, 0.5, ""),
        Field::log("time", "Time", 1.0, 2000.0, 100.0, "ms")
            .param("Grain Delay time"),
        Field::log("freq", "Frequency", 1.0, 150.0, 60.0, "Hz")
            .param("Grain Delay frequency"),
        Field::linear("pitch", "Pitch", -36.0, 12.0, 0.0, "st")
            .param("Grain Delay pitch"),
        Field::linear("random", "Random pitch", 0.0, 1.0, 0.0, "")
            .param("Grain Delay random pitch"),
        Field::linear("spray", "Spray", 0.0, 500.0, 20.0, "ms")
            .param("Grain Delay spray"),
        Field::linear("feedback", "Feedback", 0.0, 0.95, 0.3, "")
            .param("Grain Delay feedback"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 0.5, "")
            .param("Grain Delay dry/wet"),
    ],
    presets: &[
        ("Shimmer", &[("pitch", Value::Num(12.0)), ("spray", Value::Num(30.0)), ("feedback", Value::Num(0.6)), ("freq", Value::Num(40.0)), ("mix", Value::Num(0.35))]),
        ("Octave Down Cloud", &[("pitch", Value::Num(-12.0)), ("spray", Value::Num(200.0)), ("random", Value::Num(0.1)), ("freq", Value::Num(20.0)), ("feedback", Value::Num(0.4))]),
        ("Granular Smear", &[("time", Value::Num(250.0)), ("spray", Value::Num(500.0)), ("random", Value::Num(0.4)), ("freq", Value::Num(100.0))]),
        ("Synced Sparkle", &[("sync", Value::Flag(true)), ("beats", Value::Num(0.75)), ("pitch", Value::Num(7.0)), ("random", Value::Num(0.2)), ("feedback", Value::Num(0.5))]),
    ],
    round_trip: Some(|v| {
        GrainDelaySettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "grainDelay", FLOATS, Role::Audio, |m| {
    Box::new(GrainDelayUnit(Box::new(GrainDelay::at_rate(m.sample_rate))))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Grain Delay: its tape made with it.
pub struct GrainDelayUnit(Box<GrainDelay>);

/// A new Grain Delay at the standard rate (control side: allocates).
pub fn grain_delay_unit() -> Box<dyn Unit> {
    Box::new(GrainDelayUnit(Box::default()))
}

impl Unit for GrainDelayUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = GrainDelaySettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, frames_per_beat: f64) -> u64 {
        self.0.tail(frames_per_beat)
    }
}

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`GrainDelaySettings::from_floats`] reads.
pub const GRAIN_DELAY_FLOATS: usize = 10;
/// The tape, frames per channel (a power of two, about 5.5 s).
pub const TAPE: usize = 1 << 18;
/// Grains that can sound at once (two overlap; room for a spare).
const GRAINS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainDelaySettings {
    pub on: bool,
    pub sync: bool,
    /// The delay: beats when synced (1/32 note .. 2 beats), ms otherwise (1..2000).
    pub beats: f32,
    pub ms: f32,
    /// Grains a second (1..150).
    pub freq: f32,
    /// Semitones (-36..12), and random pitch 0..1 (up to an octave either way).
    pub pitch: f32,
    pub random: f32,
    /// Random extra delay per grain, ms (0..500).
    pub spray: f32,
    pub feedback: f32,
    pub mix: f32,
}

impl Default for GrainDelaySettings {
    fn default() -> Self {
        Self {
            on: false,
            sync: false,
            beats: 0.5,
            ms: 100.0,
            freq: 60.0,
            pitch: 0.0,
            random: 0.0,
            spray: 20.0,
            feedback: 0.3,
            mix: 0.5,
        }
    }
}

impl GrainDelaySettings {
    /// on, sync, beats, ms, frequency (Hz), pitch (st), random pitch, spray (ms), feedback, mix.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < GRAIN_DELAY_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            sync: v[1] != 0.0,
            beats: v[2].clamp(0.125, 2.0),
            ms: v[3].clamp(1.0, 2000.0),
            freq: v[4].clamp(1.0, 150.0),
            pitch: v[5].clamp(-36.0, 12.0),
            random: v[6].clamp(0.0, 1.0),
            spray: v[7].clamp(0.0, 500.0),
            feedback: v[8].clamp(0.0, 0.95),
            mix: v[9].clamp(0.0, 1.0),
        })
    }

    pub fn to_floats(&self) -> [f32; GRAIN_DELAY_FLOATS] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            b(self.sync),
            self.beats,
            self.ms,
            self.freq,
            self.pitch,
            self.random,
            self.spray,
            self.feedback,
            self.mix,
        ]
    }

    /// The delay in frames at this tempo, at the standard rate.
    pub fn delay(&self, frames_per_beat: f64) -> f32 {
        self.delay_at(frames_per_beat, SAMPLE_RATE as f32)
    }

    /// [`GrainDelaySettings::delay`] at sample rate `fs`.
    pub fn delay_at(&self, frames_per_beat: f64, fs: f32) -> f32 {
        if self.sync {
            (self.beats as f64 * frames_per_beat) as f32
        } else {
            self.ms * 0.001 * fs
        }
    }
}

/// Where a grain `len` frames long, read at `rate`, starts (frames back from the write head) so
/// that it is `delay` back on average and never closer than `margin`: the head moves by
/// `(1 - rate)` a frame.
pub fn grain_start(delay: f32, rate: f32, len: f32, margin: f32) -> f32 {
    // Centred on the delay: half the travel either side.
    let travel = (rate - 1.0) * len;
    (delay + 0.5 * travel).max(margin + travel.max(0.0))
}

/// One grain: its age and length (frames), its read heads' distances back (per channel) and
/// rate, and its window's cosine recurrence.
#[derive(Debug, Clone, Copy, Default)]
struct Grain {
    on: bool,
    age: f32,
    len: f32,
    back: [f32; 2],
    rate: f32,
    /// cos(2π age / len) now and a frame ago, and 2 cos(2π / len).
    c0: f32,
    c1: f32,
    k: f32,
}

/// The tape.
#[derive(Debug, Clone)]
pub struct GrainTape {
    buf: [Box<[f32]>; 2],
}

impl Default for GrainTape {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl GrainTape {
    /// The tape for sample rate `fs` ([`TAPE`]'s time; allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let len = ring_for(TAPE, fs);
        Self {
            buf: [
                vec![0.0; len].into_boxed_slice(),
                vec![0.0; len].into_boxed_slice(),
            ],
        }
    }
}

#[derive(Debug)]
pub struct GrainDelay {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: GrainDelaySettings,
    tape: Box<GrainTape>,
    write: usize,
    grains: [Grain; GRAINS],
    /// Cycles to the next grain.
    clock: f32,
    fb: [f32; 2],
    noise: Noise,
}

impl Default for GrainDelay {
    fn default() -> Self {
        Self::new()
    }
}

impl GrainDelay {
    /// A new Grain Delay with its tape, at the standard rate (allocates: control side).
    pub fn new() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }

    /// A new Grain Delay for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: GrainDelaySettings::default(),
            tape: Box::new(GrainTape::at_rate(fs)),
            write: 0,
            grains: [Grain::default(); GRAINS],
            clock: 1.0,
            fb: [0.0; 2],
            noise: Noise(0x3c6e_f372),
        }
    }

    pub fn set(&mut self, s: &GrainDelaySettings) {
        self.s = *s;
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        if !self.s.on || self.s.mix <= 0.0 {
            return 0;
        }
        let fs = self.fs;
        let d = self.s.delay_at(frames_per_beat, fs) + self.s.spray * 0.001 * fs + 2.0 * fs / self.s.freq;
        // Echoes until they are 60 dB down.
        let repeats = if self.s.feedback > 0.0 {
            (-3.0 / self.s.feedback.log10()).min(200.0)
        } else {
            1.0
        };
        (d * (repeats + 1.0)) as u64
    }

    fn spawn(&mut self, delay: f32) {
        let s = self.s;
        let Some(g) = self.grains.iter_mut().find(|g| !g.on) else {
            return;
        };
        let fs = self.fs;
        let tape = self.tape.buf[0].len();
        let len = (2.0 * fs / s.freq).max(16.0);
        let semis = s.pitch + 12.0 * s.random * self.noise.sample();
        let rate = (semis / 12.0).exp2();
        let spray = s.spray * 0.001 * fs;
        let mut back = [0.0; 2];
        for b in &mut back {
            let d = delay + spray * 0.5 * (self.noise.sample() + 1.0);
            *b =
                grain_start(d, rate, len, 4.0).min((tape - 8) as f32 - len * (1.0 - rate).max(0.0));
        }
        let w = std::f32::consts::TAU / len;
        *g = Grain {
            on: true,
            age: 0.0,
            len,
            back,
            rate,
            c0: 1.0,
            c1: w.cos(),
            k: 2.0 * w.cos(),
        };
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let fs = self.fs;
        let delay = s.delay_at(clock.frames_per_beat, fs).clamp(1.0, 2.0 * fs);
        let step = s.freq / fs;
        let (dry, wet) = (1.0 - s.mix, s.mix);
        let mask = self.tape.buf[0].len() - 1;
        for i in 0..left.len().min(right.len()) {
            self.clock += step;
            if self.clock >= 1.0 {
                self.clock -= 1.0;
                self.spawn(delay);
            }
            let (xl, xr) = (left[i], right[i]);
            let w = self.write;
            self.tape.buf[0][w] = xl + self.fb[0];
            self.tape.buf[1][w] = xr + self.fb[1];
            let mut out = [0.0f32; 2];
            for g in self.grains.iter_mut().filter(|g| g.on) {
                // Hann: (1 - cos) / 2.
                let win = 0.5 - 0.5 * g.c0;
                for (c, o) in out.iter_mut().enumerate() {
                    *o += win * read_ring(&self.tape.buf[c], w, g.back[c]);
                    g.back[c] += 1.0 - g.rate;
                }
                let next = g.k * g.c0 - g.c1;
                g.c1 = g.c0;
                g.c0 = next;
                g.age += 1.0;
                if g.age >= g.len {
                    g.on = false;
                }
            }
            self.write = (w + 1) & mask;
            self.fb = [
                soft_clip(out[0] * s.feedback),
                soft_clip(out[1] * s.feedback),
            ];
            left[i] = xl * dry + out[0] * wet;
            right[i] = xr * dry + out[1] * wet;
        }
        for v in &mut self.fb {
            flush(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(s: GrainDelaySettings, input: &[f32]) -> Vec<f32> {
        let mut g = GrainDelay::new();
        g.set(&s);
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            g.process(bl, br, &Clock::STOPPED);
        }
        l
    }

    #[test]
    fn grains_start_where_they_never_overtake_the_tape() {
        // Unpitched: on the delay.
        assert_eq!(grain_start(1000.0, 1.0, 800.0, 4.0), 1000.0);
        // An octave up moves 800 frames closer over its life: it starts 400 further back.
        assert_eq!(grain_start(1000.0, 2.0, 800.0, 4.0), 1400.0);
        assert_eq!(grain_start(10.0, 2.0, 800.0, 4.0), 804.0);
        // An octave down drifts back: it starts 200 closer.
        assert_eq!(grain_start(1000.0, 0.5, 800.0, 4.0), 800.0);
    }

    #[test]
    fn an_unpitched_grain_delay_is_a_plain_delay() {
        let s = GrainDelaySettings {
            on: true,
            ms: 50.0,
            spray: 0.0,
            feedback: 0.0,
            mix: 1.0,
            freq: 40.0,
            ..Default::default()
        };
        // A steady level comes out at the same level (the windows sum to one) once grains run.
        let out = play(s, &vec![0.5; 24_000]);
        for &x in &out[6000..24_000] {
            assert!((x - 0.5).abs() < 0.01, "{x}");
        }
        // A click comes out 50 ms later.
        let mut input = vec![0.0; 24_000];
        input[12_000] = 1.0;
        let out = play(s, &input);
        let (at, peak) =
            out.iter().enumerate().fold(
                (0, 0.0f32),
                |b, (i, &x)| if x.abs() > b.1 { (i, x.abs()) } else { b },
            );
        assert_eq!(at, 12_000 + 2400);
        assert!((peak - 1.0).abs() < 0.05, "{peak}");
    }

    /// Upward zero crossings a second of a 48 kHz signal.
    fn freq_of(x: &[f32]) -> f32 {
        let ups = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f32 * FS / x.len() as f32
    }

    #[test]
    fn pitch_moves_the_echoes() {
        let sine: Vec<f32> = (0..48_000)
            .map(|i| (std::f32::consts::TAU * 220.0 * i as f32 / FS).sin())
            .collect();
        let s = GrainDelaySettings {
            on: true,
            ms: 30.0,
            spray: 0.0,
            feedback: 0.0,
            mix: 1.0,
            freq: 20.0,
            pitch: 12.0,
            ..Default::default()
        };
        let out = play(s, &sine);
        let f = freq_of(&out[12_000..48_000]);
        assert!((f - 440.0).abs() < 25.0, "{f}");
        let out = play(GrainDelaySettings { pitch: -12.0, ..s }, &sine);
        let f = freq_of(&out[12_000..48_000]);
        assert!((f - 110.0).abs() < 12.0, "{f}");
    }

    #[test]
    fn feedback_rings_on_and_dies_away() {
        let s = GrainDelaySettings {
            on: true,
            ms: 20.0,
            feedback: 0.6,
            mix: 1.0,
            ..Default::default()
        };
        let mut input = vec![0.0; 96_000];
        for x in &mut input[..480] {
            *x = 0.5;
        }
        let out = play(s, &input);
        let energy = |a: &[f32]| a.iter().map(|x| x * x).sum::<f32>();
        assert!(energy(&out[4000..8000]) > 1e-3);
        assert!(energy(&out[90_000..]) < 1e-6);
        assert!(out.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let s = GrainDelaySettings {
            on: true,
            sync: true,
            pitch: -7.0,
            ..Default::default()
        };
        assert_eq!(GrainDelaySettings::from_floats(&s.to_floats()), Some(s));
    }
}
