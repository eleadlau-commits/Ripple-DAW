//! Beat Repeat: catches a piece of the sound on the beat and repeats it.
//!
//! Every `interval` (a note value of the song, moved on by `offset` sixteenths) it may trigger,
//! with `chance`. A trigger starts capturing the input and, for `gate` sixteenths, plays it back
//! in slices `grid` long: the first slice is the sound as it comes in (being captured), each
//! later one starts the capture again from its beginning. `variation` makes the slices shorter
//! by random halvings, once per trigger or for every slice; `pitch` plays the repeats lower
//! (read more slowly), and `pitch decay` takes each one lower than the last; `decay` turns each
//! repeat down. The repeats pass a band-pass filter and a volume, and are mixed with the input
//! (Mix), replace it while they play (Insert) or are all that is heard (Gate). Repeat, held,
//! repeats now, without the interval or the chance.
//!
//! The capture buffer is made with the device (on the control side), long enough for four beats
//! at 45 bpm; nothing is allocated while it runs. Each slice fades in and out over 2 ms (shorter
//! for very short slices) and the input's level glides when Insert takes it away, so cuts don't
//! click. The band-pass is the zero-delay-feedback state-variable filter
//! ([`crate::effects::Svf`]).

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{svf_k, Clock, FilterKind, Svf, SvfCoefs};
use crate::fx::db_to_gain;
use crate::fx2::Noise;
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::interp::{ring_for, scale_frames};
use ripple_dsp::svf::svf_g_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 23;
/// How many numbers its settings take.
pub const FLOATS: usize = BEAT_REPEAT_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/beatRepeat.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 23,
    key: "beatRepeat",
    name: "Beat Repeat",
    role: Role::Audio,
    about: "Grabs a slice of the sound and repeats it, for stutters and fills. Interval and Offset set when it catches, Grid the slice length, and Chance how often it happens. Pitch and filter can drop with each repeat.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("interval", "Interval", 0.125, 16.0, 4.0, ""),
        Field::int("offset", "Offset", 0.0, 15.0, 8.0),
        Field::linear("grid", "Grid", 0.125, 4.0, 0.25, ""),
        Field::linear("variation", "Variation", 0.0, 10.0, 0.0, "")
            .param("Beat Repeat variation"),
        Field::flag("auto", "Auto", false),
        Field::linear("chance", "Chance", 0.0, 1.0, 1.0, "")
            .param("Beat Repeat chance"),
        Field::int("gate", "Gate", 1.0, 64.0, 8.0),
        Field::linear("pitch", "Pitch", -48.0, 0.0, 0.0, "st")
            .param("Beat Repeat pitch"),
        Field::linear("pitchDecay", "Pitch decay", 0.0, 1.0, 0.0, ""),
        Field::flag("filter", "Filter", false),
        Field::log("freq", "Filter", 50.0, 18000.0, 1000.0, "Hz")
            .param("Beat Repeat filter"),
        Field::linear("width", "Width", 0.5, 9.0, 5.0, ""),
        Field::linear("volume", "Volume", -36.0, 6.0, 0.0, "dB")
            .param("Beat Repeat volume"),
        Field::linear("decay", "Decay", 0.0, 1.0, 0.0, "")
            .param("Beat Repeat decay"),
        Field::choice("mixMode", "Mix mode", &["mix", "insert", "gate"], 0),
        Field::flag("repeat", "Repeat", false).param("Beat Repeat repeat"),
    ],
    param_order: &["chance", "variation", "pitch", "decay", "freq", "volume", "repeat"],
    presets: &[
        ("Stutter Fill", &[("interval", Value::Num(4.0)), ("offset", Value::Num(12.0)), ("grid", Value::Num(0.125)), ("gate", Value::Num(4.0)), ("mixMode", Value::Name("insert"))]),
        ("Halftime Repeats", &[("grid", Value::Num(0.5)), ("pitch", Value::Num(-12.0)), ("pitchDecay", Value::Num(0.3)), ("gate", Value::Num(8.0)), ("mixMode", Value::Name("insert"))]),
        ("Glitch Variation", &[("interval", Value::Num(1.0)), ("offset", Value::Num(2.0)), ("chance", Value::Num(0.4)), ("variation", Value::Num(6.0)), ("auto", Value::Flag(true)), ("gate", Value::Num(2.0)), ("mixMode", Value::Name("insert"))]),
        ("Filtered Roll", &[("grid", Value::Num(0.25)), ("decay", Value::Num(0.3)), ("filter", Value::Flag(true)), ("freq", Value::Num(2000.0)), ("width", Value::Num(2.0)), ("gate", Value::Num(16.0))]),
    ],
    round_trip: Some(|v| {
        BeatRepeatSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "beatRepeat", FLOATS, Role::Audio, |m| {
    Box::new(BeatRepeatUnit(Box::new(BeatRepeat::at_rate(m.sample_rate))))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Beat Repeat: its capture buffers made with it.
pub struct BeatRepeatUnit(Box<BeatRepeat>);

/// A new Beat Repeat at the standard rate (control side: allocates).
pub fn beat_repeat_unit() -> Box<dyn Unit> {
    Box::new(BeatRepeatUnit(Box::default()))
}

impl Unit for BeatRepeatUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = BeatRepeatSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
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

/// How many numbers [`BeatRepeatSettings::from_floats`] reads.
pub const BEAT_REPEAT_FLOATS: usize = 17;
/// The capture buffer, frames per channel (about 5.5 s).
pub const CAPTURE: usize = 1 << 18;
/// The longest fade at a slice's ends, frames (2 ms).
const FADE: f32 = 96.0;

/// How the repeats meet the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepeatMix {
    /// The input always, with the repeats over it.
    #[default]
    Mix,
    /// The input, except while repeats play.
    Insert,
    /// Only the repeats.
    Gate,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatRepeatSettings {
    pub on: bool,
    /// Beats between chances to trigger (0.125: a 1/32 note .. 16: four bars).
    pub interval: f32,
    /// Sixteenths the triggers are moved on by, 0..15.
    pub offset: f32,
    /// A slice, beats (1/32 note .. one bar).
    pub grid: f32,
    /// Random halvings of the grid, 0..10, drawn once per trigger or (`auto`) every slice.
    pub variation: f32,
    pub auto: bool,
    /// The chance a trigger repeats, 0..1.
    pub chance: f32,
    /// How long a trigger repeats, sixteenths (1..64).
    pub gate: f32,
    /// The repeats' pitch, semitones (-48..0), and how much lower each next one goes (0..1).
    pub pitch: f32,
    pub pitch_decay: f32,
    /// The band-pass on the repeats: on, centre (Hz), width (octaves).
    pub filter: bool,
    pub freq: f32,
    pub width: f32,
    /// The repeats' level (dB) and how much quieter each next one is (0..1).
    pub volume_db: f32,
    pub decay: f32,
    pub mix: RepeatMix,
    /// Held: repeat now, whatever the interval and chance.
    pub repeat: bool,
}

impl Default for BeatRepeatSettings {
    fn default() -> Self {
        Self {
            on: false,
            interval: 4.0,
            offset: 8.0,
            grid: 0.25,
            variation: 0.0,
            auto: false,
            chance: 1.0,
            gate: 8.0,
            pitch: 0.0,
            pitch_decay: 0.0,
            filter: false,
            freq: 1000.0,
            width: 5.0,
            volume_db: 0.0,
            decay: 0.0,
            mix: RepeatMix::Mix,
            repeat: false,
        }
    }
}

impl BeatRepeatSettings {
    /// on, interval (beats), offset (16ths), grid (beats), variation, variation every slice,
    /// chance, gate (16ths), pitch (st), pitch decay, filter on, freq (Hz), width (octaves),
    /// volume (dB), decay, mix mode (mix insert gate), repeat.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < BEAT_REPEAT_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            interval: v[1].clamp(0.125, 16.0),
            offset: v[2].clamp(0.0, 15.0).round(),
            grid: v[3].clamp(0.125, 4.0),
            variation: v[4].clamp(0.0, 10.0),
            auto: v[5] != 0.0,
            chance: v[6].clamp(0.0, 1.0),
            gate: v[7].clamp(1.0, 64.0).round(),
            pitch: v[8].clamp(-48.0, 0.0),
            pitch_decay: v[9].clamp(0.0, 1.0),
            filter: v[10] != 0.0,
            freq: v[11].clamp(50.0, 18_000.0),
            width: v[12].clamp(0.5, 9.0),
            volume_db: v[13].clamp(-36.0, 6.0),
            decay: v[14].clamp(0.0, 1.0),
            mix: match v[15] as u32 {
                1 => RepeatMix::Insert,
                2 => RepeatMix::Gate,
                _ => RepeatMix::Mix,
            },
            repeat: v[16] >= 0.5,
        })
    }

    pub fn to_floats(&self) -> [f32; BEAT_REPEAT_FLOATS] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            self.interval,
            self.offset,
            self.grid,
            self.variation,
            b(self.auto),
            self.chance,
            self.gate,
            self.pitch,
            self.pitch_decay,
            b(self.filter),
            self.freq,
            self.width,
            self.volume_db,
            self.decay,
            self.mix as u32 as f32,
            b(self.repeat),
        ]
    }
}

/// The first trigger at or after beat `from`: triggers fall every `interval` beats, moved on by
/// `offset` sixteenths.
pub fn next_trigger(from: f64, interval: f32, offset: f32) -> f64 {
    let i = interval.max(1.0 / 64.0) as f64;
    let off = (offset as f64 / 4.0).rem_euclid(i);
    off + ((from - off) / i - 1e-9).ceil() * i
}

/// Repeat `k`'s (1, 2, ...) pitch in semitones: `pitch`, then lower by up to 3 semitones a
/// repeat with `decay`, never below -48. The first slice (0) is the sound itself.
pub fn repeat_semis(k: u32, pitch: f32, decay: f32) -> f32 {
    if k == 0 {
        return 0.0;
    }
    (pitch - 3.0 * decay * (k - 1) as f32).max(-48.0)
}

/// Repeat `k`'s level from `decay`: each one (1 - decay) of the last.
pub fn repeat_gain(k: u32, decay: f32) -> f32 {
    (1.0 - decay).powi(k as i32)
}

/// A slice's fade in and out at `t` frames into a slice `len` long, at the standard rate.
#[inline]
pub fn slice_window(t: f32, len: f32) -> f32 {
    slice_window_with(t, len, FADE)
}

/// [`slice_window`] with the longest fade `fade` frames ([`FADE`]'s time at the device's rate).
#[inline]
pub fn slice_window_with(t: f32, len: f32, fade: f32) -> f32 {
    let f = fade.min(len * 0.25).max(1.0);
    (t / f).min((len - t) / f).clamp(0.0, 1.0)
}

/// The capture buffers.
#[derive(Debug, Clone)]
pub struct Capture {
    buf: [Box<[f32]>; 2],
}

impl Default for Capture {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Capture {
    /// The buffers for sample rate `fs` ([`CAPTURE`]'s time; allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let len = ring_for(CAPTURE, fs);
        Self {
            buf: [
                vec![0.0; len].into_boxed_slice(),
                vec![0.0; len].into_boxed_slice(),
            ],
        }
    }
}

/// What is repeating now.
#[derive(Debug, Clone, Copy, Default)]
struct Run {
    on: bool,
    /// Frames since the trigger, and how long it lasts (frames; infinite while Repeat holds).
    t: f32,
    gate: f32,
    /// The grid at the trigger (the capture's length) and the current slice's start, length,
    /// index, read speed and level.
    grid: f32,
    start: f32,
    len: f32,
    k: u32,
    rate: f32,
    gain: f32,
    /// Started by Repeat (it ends when Repeat lets go).
    manual: bool,
}

#[derive(Debug)]
pub struct BeatRepeat {
    /// The sample rate, Hz (from the device's context), and [`FADE`] at it (frames).
    fs: f32,
    fade: f32,
    s: BeatRepeatSettings,
    cap: Box<Capture>,
    run: Run,
    /// The last trigger's beat (so a trigger on a block's edge counts once).
    last: f64,
    /// The input's level now (Insert and Gate turn it down).
    dry: f32,
    filter: [[Svf; 2]; 2],
    noise: Noise,
    /// Just turned on: the input's level starts where the mode wants it.
    fresh: bool,
}

impl Default for BeatRepeat {
    fn default() -> Self {
        Self::new()
    }
}

impl BeatRepeat {
    /// A new Beat Repeat with its capture buffers, at the standard rate (allocates: control
    /// side).
    pub fn new() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }

    /// A new Beat Repeat for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            fade: scale_frames(FADE as f64, fs) as f32,
            s: BeatRepeatSettings::default(),
            cap: Box::new(Capture::at_rate(fs)),
            run: Run::default(),
            last: f64::NEG_INFINITY,
            dry: 1.0,
            filter: [[Svf::default(); 2]; 2],
            noise: Noise(0x1234_5679),
            fresh: true,
        }
    }

    pub fn set(&mut self, s: &BeatRepeatSettings) {
        self.s = *s;
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    /// Whether it is repeating now.
    pub fn repeating(&self) -> bool {
        self.run.on
    }

    /// Frames it may go on repeating after its input stops, at this tempo.
    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        if !self.s.on {
            return 0;
        }
        (self.s.gate as f64 / 4.0 * frames_per_beat) as u64
    }

    /// A slice length for this grid (frames), shortened by the variation.
    fn slice_len(&mut self, grid: f32) -> f32 {
        let most = (self.s.variation * 0.4).round() as u32;
        let halvings = if most == 0 {
            0
        } else {
            let r = 0.5 * (self.noise.sample() + 1.0);
            ((r * (most + 1) as f32) as u32).min(most)
        };
        (grid / (1u32 << halvings) as f32).max(32.0)
    }

    fn start(&mut self, frames_per_beat: f64, manual: bool) {
        let fpb = frames_per_beat as f32;
        let grid = (self.s.grid * fpb).clamp(32.0, (self.cap.buf[0].len() - 4) as f32);
        let len = self.slice_len(grid);
        self.run = Run {
            on: true,
            t: 0.0,
            gate: if manual {
                f32::INFINITY
            } else {
                self.s.gate * 0.25 * fpb
            },
            grid,
            start: 0.0,
            len,
            k: 0,
            rate: 1.0,
            gain: 1.0,
            manual,
        };
    }

    /// The next slice of the run.
    fn next_slice(&mut self) {
        let r = self.run;
        let len = if self.s.auto {
            self.slice_len(r.grid)
        } else {
            r.len
        };
        let k = r.k + 1;
        self.run.start = r.start + r.len;
        self.run.len = len;
        self.run.k = k;
        self.run.rate = (repeat_semis(k, self.s.pitch, self.s.pitch_decay) / 12.0).exp2();
        self.run.gain = repeat_gain(k, self.s.decay);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        if !self.s.on {
            self.run.on = false;
            self.fresh = true;
            return;
        }
        let s = self.s;
        if self.fresh {
            self.dry = if s.mix == RepeatMix::Gate { 0.0 } else { 1.0 };
            self.fresh = false;
        }
        let n = left.len().min(right.len());
        let fpb = clock.frames_per_beat.max(1.0);
        // Repeat held starts a run now; let go, it ends one it started.
        if s.repeat && !(self.run.on && self.run.manual) {
            self.start(fpb, true);
        }
        if !s.repeat && self.run.manual {
            self.run.on = false;
        }
        // The stopped song repeats nothing but what Repeat holds.
        if !clock.playing && self.run.on && !self.run.manual {
            self.run.on = false;
        }
        // Where this block's trigger falls, if it has one.
        let mut trigger = usize::MAX;
        if clock.playing && !s.repeat {
            let b = next_trigger(clock.quarters, s.interval, s.offset);
            let at = ((b - clock.quarters) * fpb).round();
            if at < n as f64 && (b - self.last).abs() > 1e-6 {
                trigger = at.max(0.0) as usize;
                self.last = b;
            }
        }
        let (lo, hi) = {
            let half = (0.5 * s.width).exp2();
            (s.freq / half, (s.freq * half).min(0.45 * self.fs))
        };
        let hp = SvfCoefs::new(svf_g_at(lo, self.fs), svf_k(0.1));
        let lp = SvfCoefs::new(svf_g_at(hi, self.fs), svf_k(0.1));
        let volume = db_to_gain(s.volume_db);
        let fade = self.fade;
        let dry_step = 1.0 / fade;
        for i in 0..n {
            if i == trigger && 0.5 * (self.noise.sample() + 1.0) < s.chance {
                self.start(fpb, false);
            }
            let (xl, xr) = (left[i], right[i]);
            let mut wl = 0.0;
            let mut wr = 0.0;
            if self.run.on {
                let r = &mut self.run;
                // Capture the first grid of the run.
                if r.t < r.grid {
                    let w = r.t as usize;
                    self.cap.buf[0][w] = xl;
                    self.cap.buf[1][w] = xr;
                }
                if r.t - r.start >= r.len {
                    self.next_slice();
                }
                let r = &mut self.run;
                let within = r.t - r.start;
                // Mix: the first slice is the input itself, already heard.
                let heard = r.k > 0 || s.mix != RepeatMix::Mix;
                if heard {
                    let pos = (within * r.rate).min(r.t).min(r.grid - 2.0).max(0.0);
                    let j = pos as usize;
                    let f = pos - j as f32;
                    let rd = |b: &[f32]| b[j] + (b[j + 1] - b[j]) * f;
                    let mut g = r.gain * volume;
                    // The first slice runs on from the input without a fade in.
                    if r.k > 0 {
                        g *= slice_window_with(within, r.len, fade);
                    } else {
                        g *= ((r.len - within) / fade.min(r.len * 0.25)).clamp(0.0, 1.0);
                    }
                    g *= ((r.gate - r.t) / fade).clamp(0.0, 1.0);
                    wl = rd(&self.cap.buf[0]) * g;
                    wr = rd(&self.cap.buf[1]) * g;
                }
                r.t += 1.0;
                if r.t >= r.gate {
                    r.on = false;
                }
            }
            if s.filter {
                for (c, w) in [&mut wl, &mut wr].into_iter().enumerate() {
                    let [a, b] = &mut self.filter[c];
                    let h = a.tick(&hp, FilterKind::HighPass, *w);
                    *w = b.tick(&lp, FilterKind::LowPass, h);
                    // Ringing out between runs must not crawl into denormals.
                    a.flush();
                    b.flush();
                }
            }
            let want = match s.mix {
                RepeatMix::Mix => 1.0,
                RepeatMix::Insert => {
                    if self.run.on {
                        0.0
                    } else {
                        1.0
                    }
                }
                RepeatMix::Gate => 0.0,
            };
            self.dry += (want - self.dry).clamp(-dry_step, dry_step);
            left[i] = xl * self.dry + wl;
            right[i] = xr * self.dry + wr;
        }
        for f in self.filter.iter_mut().flatten() {
            f.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPB: f64 = 24_000.0; // 120 bpm

    /// Runs `frames` of a ramp (frame i is i / 1e6) from bar one, playing, in blocks of 128.
    fn run(s: BeatRepeatSettings, frames: usize) -> Vec<f32> {
        let mut b = BeatRepeat::new();
        b.set(&s);
        let input: Vec<f32> = (0..frames).map(|i| i as f32 * 1e-6).collect();
        let mut l = input.clone();
        let mut r = input;
        let mut at = 0;
        while at < frames {
            let end = (at + 128).min(frames);
            let clock = Clock {
                playing: true,
                quarters: at as f64 / FPB,
                frames_per_beat: FPB,
            };
            b.process(&mut l[at..end], &mut r[at..end], &clock);
            at = end;
        }
        assert_eq!(l, r);
        l
    }

    #[test]
    fn triggers_fall_on_the_interval_moved_by_the_offset() {
        assert_eq!(next_trigger(0.0, 4.0, 8.0), 2.0);
        assert_eq!(next_trigger(2.0, 4.0, 8.0), 2.0);
        assert_eq!(next_trigger(2.001, 4.0, 8.0), 6.0);
        assert_eq!(next_trigger(0.3, 1.0, 0.0), 1.0);
        assert_eq!(next_trigger(5.1, 0.5, 1.0), 5.25);
    }

    #[test]
    fn repeats_go_lower_and_quieter() {
        assert_eq!(repeat_semis(0, -12.0, 1.0), 0.0);
        assert_eq!(repeat_semis(1, -12.0, 1.0), -12.0);
        assert_eq!(repeat_semis(3, -12.0, 1.0), -18.0);
        assert_eq!(repeat_semis(40, -12.0, 1.0), -48.0);
        assert_eq!(repeat_gain(0, 0.5), 1.0);
        assert_eq!(repeat_gain(2, 0.5), 0.25);
    }

    #[test]
    fn slices_repeat_the_capture_on_the_grid() {
        // A trigger every bar on beat 2 (offset 4 sixteenths), sixteenth slices, one beat long,
        // only the repeats heard.
        let s = BeatRepeatSettings {
            on: true,
            interval: 4.0,
            offset: 4.0,
            grid: 0.25,
            gate: 4.0,
            mix: RepeatMix::Gate,
            ..Default::default()
        };
        let out = run(s, 60_000);
        let trig = 24_000; // beat 1 (the second beat)
        let slice = 6_000;
        // Before the trigger: silence (Gate).
        assert!(out[..trig - 200].iter().all(|&x| x.abs() < 1e-9));
        // Each slice, past its fades, plays the frames captured from the trigger.
        for k in 0..4 {
            for j in [200, 1000, 3000, 5800] {
                let got = out[trig + k * slice + j];
                let want = (trig + j) as f32 * 1e-6;
                assert!(
                    (got - want).abs() < 1e-6,
                    "slice {k} frame {j}: {got} {want}"
                );
            }
        }
        // The gate is over after one beat.
        assert!(out[trig + 4 * slice + 200..]
            .iter()
            .all(|&x| x.abs() < 1e-9));
    }

    #[test]
    fn insert_keeps_the_input_outside_the_repeats() {
        let s = BeatRepeatSettings {
            on: true,
            interval: 4.0,
            offset: 4.0,
            grid: 0.5,
            gate: 4.0,
            mix: RepeatMix::Insert,
            ..Default::default()
        };
        let out = run(s, 60_000);
        assert!((out[10_000] - 0.01).abs() < 1e-7);
        // In the second slice: the first slice again.
        assert!((out[24_000 + 12_000 + 500] - (24_000 + 500) as f32 * 1e-6).abs() < 1e-6);
        // After: the input.
        assert!((out[50_000] - 0.05).abs() < 1e-6);
    }

    #[test]
    fn mix_adds_the_repeats_over_the_input() {
        let s = BeatRepeatSettings {
            on: true,
            interval: 4.0,
            offset: 4.0,
            grid: 0.5,
            gate: 4.0,
            ..Default::default()
        };
        let out = run(s, 50_000);
        // The first slice is the input only (not doubled).
        assert!((out[24_000 + 500] - 24_500e-6).abs() < 1e-6);
        let at = 24_000 + 12_000 + 500;
        assert!((out[at] - (at as f32 * 1e-6 + 24_500e-6)).abs() < 1e-6);
    }

    #[test]
    fn pitch_reads_the_repeats_slower() {
        let s = BeatRepeatSettings {
            on: true,
            interval: 4.0,
            offset: 4.0,
            grid: 0.5,
            gate: 8.0,
            pitch: -12.0,
            mix: RepeatMix::Gate,
            ..Default::default()
        };
        let out = run(s, 60_000);
        // Half speed in the second slice: 4000 frames in, it reads 2000 frames into the capture.
        let got = out[24_000 + 12_000 + 4000];
        assert!((got - 26_000e-6).abs() < 1e-6, "{got}");
    }

    #[test]
    fn no_chance_no_repeats() {
        let s = BeatRepeatSettings {
            on: true,
            chance: 0.0,
            mix: RepeatMix::Gate,
            ..Default::default()
        };
        let out = run(s, 100_000);
        assert!(out.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn repeat_held_repeats_now_and_stops_when_let_go() {
        let mut b = BeatRepeat::new();
        let mut s = BeatRepeatSettings {
            on: true,
            repeat: true,
            grid: 0.25,
            mix: RepeatMix::Gate,
            ..Default::default()
        };
        b.set(&s);
        let clock = Clock {
            playing: false,
            ..Clock::STOPPED
        };
        let mut l = vec![1.0; 128];
        let mut r = vec![1.0; 128];
        b.process(&mut l, &mut r, &clock);
        assert!(b.repeating());
        assert!(l[100] > 0.5);
        s.repeat = false;
        b.set(&s);
        b.process(&mut l, &mut r, &clock);
        assert!(!b.repeating());
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let s = BeatRepeatSettings {
            on: true,
            mix: RepeatMix::Insert,
            filter: true,
            auto: true,
            ..Default::default()
        };
        assert_eq!(BeatRepeatSettings::from_floats(&s.to_floats()), Some(s));
    }
}
