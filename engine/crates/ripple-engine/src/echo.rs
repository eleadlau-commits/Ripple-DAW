//! Echo: a tape-style stereo delay. Two delay lines (free in ms or synced to the tempo, the right
//! linked to the left or set on its own), stereo, ping-pong or mid/side; a high pass and a
//! resonant low pass in the feedback loop; wow (a slow drift of the tape speed) and flutter (a
//! fast wobble with a little randomness) on the read heads; tape saturation in the loop, so
//! feedback past 100% blooms instead of blowing up; hiss; a small reverb in the loop or after
//! it; and ducking, which turns the echoes down while the dry sound plays.
//!
//! Sources (published descriptions; no code was copied):
//! * the read heads use 4-point Hermite interpolation (Niemitalo, "Polynomial Interpolators for
//!   High-Quality Resampling of Oversampled Audio", 2001), and a changing delay time glides,
//!   which repitches the echoes as a tape machine does;
//! * the loop filters are the zero-delay-feedback state-variable filter ([`crate::effects::Svf`],
//!   after Andrew Simper's "Linear Trapezoidal Integrated SVF", Cytomic, 2013);
//! * the reverb is a four-line feedback delay network with a Householder matrix (Jot & Chaigne,
//!   "Digital delay networks for designing artificial reverberators", AES 1991), fed through two
//!   Schroeder allpasses for diffusion;
//! * the wow and flutter rates and depths follow the typical figures for tape transports given in
//!   Välimäki, Bilbao, Smith, Abel, Pakarinen & Berners, "Virtual analog effects" (in DAFX, 2nd
//!   ed., Wiley 2011), section 12.4.

use crate::effects::{soft_clip, svf_g, svf_k, Clock, FilterKind, Svf, SvfCoefs};
use crate::fx::{db_to_gain, fast_db, fast_gain};
use crate::fx2::{flush, read_ring, Noise};
use crate::SAMPLE_RATE;

const FS: f32 = SAMPLE_RATE as f32;
/// The tape: a power of two, a little over five seconds.
pub const TAPE: usize = 1 << 18;
/// The longest delay time, frames (room left for the wow and flutter).
pub const ECHO_MAX: f32 = (TAPE - 2048) as f32;
/// How many numbers [`EchoSettings::from_floats`] reads.
pub const ECHO_FLOATS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EchoSettings {
    pub on: bool,
    /// The times are note values of the tempo (`beats_*`), not ms.
    pub sync: bool,
    pub beats_l: f32,
    pub beats_r: f32,
    pub ms_l: f32,
    pub ms_r: f32,
    /// The right time follows the left.
    pub link: bool,
    /// 0..1.1: past 1 the tape saturates and holds the echoes.
    pub feedback: f32,
    /// Into the tape, dB (drives the saturation).
    pub input_db: f32,
    /// 0 stereo, 1 ping-pong, 2 mid/side.
    pub mode: u32,
    /// The loop's high pass and low pass (Hz), and the low pass's resonance 0..1.
    pub hp: f32,
    pub lp: f32,
    pub res: f32,
    /// Wow and flutter 0..1, and the wow's rate (Hz).
    pub wow: f32,
    pub flutter: f32,
    pub rate: f32,
    /// Tape hiss 0..1.
    pub noise: f32,
    /// The reverb's level 0..1, its decay 0..1, and whether it sits in the loop (else after it).
    pub reverb: f32,
    pub decay: f32,
    pub reverb_loop: bool,
    /// Ducking 0..1, and how fast the echoes come back (ms).
    pub duck: f32,
    pub duck_release: f32,
    /// The echoes' stereo width 0..2.
    pub width: f32,
    pub mix: f32,
    pub output_db: f32,
}

impl Default for EchoSettings {
    fn default() -> Self {
        Self {
            on: false,
            sync: true,
            beats_l: 0.75,
            beats_r: 0.75,
            ms_l: 375.0,
            ms_r: 375.0,
            link: true,
            feedback: 0.45,
            input_db: 0.0,
            mode: 0,
            hp: 80.0,
            lp: 8000.0,
            res: 0.1,
            wow: 0.15,
            flutter: 0.1,
            rate: 0.6,
            noise: 0.0,
            reverb: 0.0,
            decay: 0.5,
            reverb_loop: false,
            duck: 0.0,
            duck_release: 250.0,
            width: 1.0,
            mix: 0.35,
            output_db: 0.0,
        }
    }
}

impl EchoSettings {
    /// on, sync, beats L, beats R, ms L, ms R, link, feedback, input (dB), mode (stereo
    /// ping-pong mid/side), high pass, low pass, resonance, wow, flutter, rate (Hz), noise,
    /// reverb, decay, reverb in loop, duck, duck release (ms), width, mix, output (dB).
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < ECHO_FLOATS {
            return None;
        }
        let b = |i: usize| v[i] != 0.0;
        Some(Self {
            on: b(0),
            sync: b(1),
            beats_l: v[2].clamp(1.0 / 64.0, 8.0),
            beats_r: v[3].clamp(1.0 / 64.0, 8.0),
            ms_l: v[4].clamp(1.0, 5000.0),
            ms_r: v[5].clamp(1.0, 5000.0),
            link: b(6),
            feedback: v[7].clamp(0.0, 1.1),
            input_db: v[8].clamp(-24.0, 24.0),
            mode: (v[9].max(0.0) as u32).min(2),
            hp: v[10].clamp(20.0, 4000.0),
            lp: v[11].clamp(200.0, 20_000.0),
            res: v[12].clamp(0.0, 1.0),
            wow: v[13].clamp(0.0, 1.0),
            flutter: v[14].clamp(0.0, 1.0),
            rate: v[15].clamp(0.05, 10.0),
            noise: v[16].clamp(0.0, 1.0),
            reverb: v[17].clamp(0.0, 1.0),
            decay: v[18].clamp(0.0, 1.0),
            reverb_loop: b(19),
            duck: v[20].clamp(0.0, 1.0),
            duck_release: v[21].clamp(10.0, 3000.0),
            width: v[22].clamp(0.0, 2.0),
            mix: v[23].clamp(0.0, 1.0),
            output_db: v[24].clamp(-36.0, 12.0),
        })
    }

    /// The left and right delay times, frames, at this tempo (`frames_per_beat`).
    pub fn times(&self, frames_per_beat: f64) -> [f32; 2] {
        let one = |beats: f32, ms: f32| {
            let f = if self.sync {
                beats as f64 * frames_per_beat
            } else {
                ms as f64 * 0.001 * FS as f64
            };
            (f as f32).clamp(8.0, ECHO_MAX)
        };
        let l = one(self.beats_l, self.ms_l);
        let r = if self.link {
            l
        } else {
            one(self.beats_r, self.ms_r)
        };
        [l, r]
    }
}

/// How many frames the echoes take to fall 60 dB with this feedback and delay time (the first
/// echo's delay at least; capped at a minute when the tape holds them).
pub fn echo_tail(feedback: f32, delay: f32) -> u64 {
    let fb = feedback.clamp(0.0, 0.999) as f64;
    let repeats = if fb < 1e-3 {
        1.0
    } else {
        1.0 + (1e-3f64).ln() / fb.ln()
    };
    ((repeats * delay as f64) as u64).min(60 * SAMPLE_RATE as u64)
}

/// How much ducking turns the echoes down for a dry level (linear peak): from -40 dBFS up to
/// full level it reaches `duck` × 30 dB.
pub fn duck_gain(duck: f32, level: f32) -> f32 {
    if duck <= 0.0 {
        return 1.0;
    }
    let db = fast_db(level.max(1e-6));
    let share = ((db + 40.0) / 40.0).clamp(0.0, 1.0);
    fast_gain(-30.0 * duck * share)
}

/// A sine for the heads' LFOs at phase `p` (cycles, 0..2).
#[inline]
fn lfo_sine(p: f32) -> f32 {
    crate::wavetable::fast_sine((p.fract() * 4_294_967_296.0) as u32)
}

// ---- The reverb ----

const VERB_LINES: [usize; 4] = [1557, 1867, 2203, 2633];
const VERB_AP: [usize; 2] = [142, 379];
const VERB_LEN: usize = 4096;
const AP_LEN: usize = 512;

/// A small FDN reverb, all wet, for the echoes.
#[derive(Debug, Clone)]
pub struct EchoVerb {
    lines: Vec<[f32; VERB_LEN]>,
    ap: Vec<[f32; AP_LEN]>,
    pos: usize,
    ap_pos: usize,
    lp: [f32; 4],
    gains: [f32; 4],
}

impl Default for EchoVerb {
    fn default() -> Self {
        Self {
            lines: vec![[0.0; VERB_LEN]; 4],
            ap: vec![[0.0; AP_LEN]; 2],
            pos: 0,
            ap_pos: 0,
            lp: [0.0; 4],
            gains: [0.0; 4],
        }
    }
}

impl EchoVerb {
    /// The decay (0..1) as a reverb time from 0.3 to 6 s.
    pub fn rt60(decay: f32) -> f32 {
        0.3 * 20f32.powf(decay.clamp(0.0, 1.0))
    }

    fn set(&mut self, decay: f32) {
        let rt = Self::rt60(decay);
        for (g, &len) in self.gains.iter_mut().zip(VERB_LINES.iter()) {
            *g = 10f32.powf(-3.0 * len as f32 / (rt * FS));
        }
    }

    /// One frame in (mono), two out.
    #[inline]
    fn tick(&mut self, x: f32) -> (f32, f32) {
        // Diffusion: two Schroeder allpasses (g 0.6).
        let mut v = x;
        for (k, &len) in VERB_AP.iter().enumerate() {
            let buf = &mut self.ap[k];
            let d = buf[(self.ap_pos + AP_LEN - len) & (AP_LEN - 1)];
            let w = v + 0.6 * d;
            buf[self.ap_pos] = w;
            v = d - 0.6 * w;
        }
        self.ap_pos = (self.ap_pos + 1) & (AP_LEN - 1);
        let mut out = [0.0f32; 4];
        for (k, &len) in VERB_LINES.iter().enumerate() {
            let o = self.lines[k][(self.pos + VERB_LEN - len) & (VERB_LEN - 1)];
            // Damping: a gentle low pass in each line.
            self.lp[k] += 0.45 * (o - self.lp[k]);
            out[k] = self.lp[k] * self.gains[k];
        }
        // Householder: each line gets every other line, mixed losslessly.
        let sum = 0.5 * (out[0] + out[1] + out[2] + out[3]);
        for (k, o) in out.iter().enumerate() {
            self.lines[k][self.pos] = o - sum + v;
        }
        self.pos = (self.pos + 1) & (VERB_LEN - 1);
        for l in &mut self.lp {
            flush(l);
        }
        (out[0] + out[2], out[1] + out[3])
    }
}

/// The tape and the reverb: about 2 MB, made on the control side the first time Echo is on.
#[derive(Debug, Clone)]
pub struct EchoTape {
    tape: [Vec<f32>; 2],
    verb: EchoVerb,
}

impl Default for EchoTape {
    fn default() -> Self {
        Self {
            tape: [vec![0.0; TAPE], vec![0.0; TAPE]],
            verb: EchoVerb::default(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Echo {
    s: EchoSettings,
    mem: Option<Box<EchoTape>>,
    write: usize,
    /// The delay times in use (frames), gliding to the settings'.
    time: [f32; 2],
    /// Gains in use: input, wet, dry.
    gains: [f32; 3],
    hp: [Svf; 2],
    lp: [Svf; 2],
    phase: [f32; 2],
    jitter: [f32; 2],
    noise: Noise,
    env: f32,
    fresh: bool,
}

impl Echo {
    pub fn on(&self) -> bool {
        self.s.on
    }

    fn gains(s: &EchoSettings) -> [f32; 3] {
        let out = db_to_gain(s.output_db);
        [db_to_gain(s.input_db), s.mix * out, (1.0 - s.mix) * out]
    }

    pub fn set(&mut self, s: &EchoSettings) {
        if s.on && !self.s.on {
            self.fresh = true;
            self.gains = Self::gains(s);
        }
        self.s = *s;
        if let Some(m) = &mut self.mem {
            m.verb.set(s.decay);
        }
    }

    pub fn give(&mut self, mem: Box<EchoTape>) -> Option<Box<EchoTape>> {
        let old = self.mem.replace(mem);
        self.fresh = true;
        if let Some(m) = &mut self.mem {
            m.verb.set(self.s.decay);
        }
        old
    }

    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        if !self.s.on || self.mem.is_none() || self.s.mix <= 0.0 {
            return 0;
        }
        let [l, r] = self.s.times(frames_per_beat);
        let verb = if self.s.reverb > 0.0 {
            (EchoVerb::rt60(self.s.decay) * FS) as u64
        } else {
            0
        };
        echo_tail(self.s.feedback, l.max(r)) + verb
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clock: &Clock) {
        let Some(m) = &mut self.mem else { return };
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        let target = s.times(clock.frames_per_beat);
        if self.fresh {
            self.time = target;
            self.fresh = false;
        }
        let to = Self::gains(&s);
        let from = self.gains;
        // Coefficients for the block: the loop filters are fixed while it runs.
        let hp = SvfCoefs::new(svf_g(s.hp), svf_k(0.0));
        let lp = SvfCoefs::new(svf_g(s.lp), svf_k(s.res * 0.85));
        // A changed time glides over about 150 ms: the tape speeds up or slows down.
        let glide = 1.0 / (0.15 * FS);
        let wow_depth = s.wow * 0.0025 * FS; // up to 2.5 ms
        let flutter_depth = s.flutter * 0.0003 * FS; // up to 0.3 ms
        let wow_step = s.rate / FS;
        let flutter_step = (s.rate * 7.3 + 4.0).min(14.0) / FS;
        let hiss = s.noise * 0.004;
        let duck_rel = (-1.0 / (s.duck_release * 0.001 * FS)).exp();
        let feedback = s.feedback;
        let verb_amt = s.reverb;
        let mask = TAPE - 1;
        let EchoTape { tape, verb } = &mut **m;
        let [tl, tr] = tape;
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let g = |k: usize| from[k] + (to[k] - from[k]) * t;
            let (dry_l, dry_r) = (left[i], right[i]);
            // Ducking follows the dry sound's peak (fast attack).
            let peak = dry_l.abs().max(dry_r.abs());
            self.env = if peak > self.env {
                peak
            } else {
                peak + duck_rel * (self.env - peak)
            };
            let (mut in_l, mut in_r) = (dry_l * g(0), dry_r * g(0));
            if s.mode == 2 {
                (in_l, in_r) = (0.5 * (in_l + in_r), 0.5 * (in_l - in_r));
            }
            // The heads: wow (sine), flutter (a faster sine with a little noise), the right a
            // quarter cycle on.
            let mut heads = [0.0f32; 2];
            for c in 0..2 {
                self.time[c] += (target[c] - self.time[c]) * glide.min(1.0);
                let w = lfo_sine(self.phase[0] + 0.25 * c as f32);
                let f = lfo_sine(self.phase[1] + 0.31 * c as f32);
                if flutter_depth > 0.0 {
                    self.jitter[c] += 0.002 * (self.noise.sample() - self.jitter[c]);
                }
                let d = self.time[c]
                    + wow_depth * (1.0 + w)
                    + flutter_depth * (1.0 + f + 4.0 * self.jitter[c]);
                let buf = if c == 0 { &*tl } else { &*tr };
                heads[c] = read_ring(buf, self.write, d.clamp(4.0, (TAPE - 8) as f32));
            }
            self.phase[0] = (self.phase[0] + wow_step).fract();
            self.phase[1] = (self.phase[1] + flutter_step).fract();
            // The loop filters colour every echo.
            let mut fb = [0.0f32; 2];
            for c in 0..2 {
                let x = self.hp[c].tick(&hp, FilterKind::HighPass, heads[c]);
                fb[c] = self.lp[c].tick(&lp, FilterKind::LowPass, x);
            }
            if verb_amt > 0.0 && s.reverb_loop {
                let (rl, rr) = verb.tick(0.5 * (fb[0] + fb[1]));
                fb[0] += verb_amt * (rl * 0.7 - 0.3 * fb[0]);
                fb[1] += verb_amt * (rr * 0.7 - 0.3 * fb[1]);
            }
            let hiss_l = if hiss > 0.0 {
                hiss * self.noise.sample()
            } else {
                0.0
            };
            let hiss_r = if hiss > 0.0 {
                hiss * self.noise.sample()
            } else {
                0.0
            };
            // Tape saturation: a soft curve on what goes back on the tape.
            let back_l = soft_clip(fb[0] * feedback);
            let back_r = soft_clip(fb[1] * feedback);
            let (wl, wr) = if s.mode == 1 {
                (0.5 * (in_l + in_r) + back_r, back_l)
            } else {
                (in_l + back_l, in_r + back_r)
            };
            tl[self.write] = wl + hiss_l;
            tr[self.write] = wr + hiss_r;
            self.write = (self.write + 1) & mask;
            // What comes out: the filtered echoes, with the reverb after them if it isn't in
            // the loop, at the width asked for.
            let (mut el, mut er) = (fb[0], fb[1]);
            if s.mode == 2 {
                (el, er) = (el + er, el - er);
            }
            if verb_amt > 0.0 && !s.reverb_loop {
                let (rl, rr) = verb.tick(0.5 * (el + er));
                el += verb_amt * rl * 0.7;
                er += verb_amt * rr * 0.7;
            }
            let mid = 0.5 * (el + er);
            let side = 0.5 * (el - er) * s.width;
            let duck = duck_gain(s.duck, self.env);
            let wet = g(1) * duck;
            left[i] = dry_l * g(2) + (mid + side) * wet;
            right[i] = dry_r * g(2) + (mid - side) * wet;
        }
        self.gains = to;
        for f in self.hp.iter_mut().chain(self.lp.iter_mut()) {
            f.flush();
        }
        flush(&mut self.env);
        for j in &mut self.jitter {
            flush(j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo(s: EchoSettings) -> Echo {
        let mut e = Echo::default();
        e.give(Box::default());
        e.set(&s);
        e
    }

    fn plain() -> EchoSettings {
        EchoSettings {
            on: true,
            wow: 0.0,
            flutter: 0.0,
            hp: 20.0,
            lp: 20_000.0,
            res: 0.0,
            mix: 1.0,
            feedback: 0.0,
            ..Default::default()
        }
    }

    /// An impulse through, in blocks of 128; the left and right outputs.
    fn impulse(e: &mut Echo, frames: usize, clock: &Clock) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; frames];
        let mut r = vec![0.0f32; frames];
        l[0] = 0.5;
        r[0] = 0.5;
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            e.process(a, b, clock);
        }
        (l, r)
    }

    fn peak_at(x: &[f32]) -> usize {
        x.iter()
            .enumerate()
            .fold(
                (0, 0.0f32),
                |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
            )
            .0
    }

    #[test]
    fn synced_echo_lands_on_the_beat() {
        // 120 bpm: a beat is 24,000 frames; a dotted eighth 18,000.
        let clock = Clock {
            playing: true,
            quarters: 0.0,
            frames_per_beat: 24_000.0,
        };
        let mut e = echo(EchoSettings {
            beats_l: 1.0,
            ..plain()
        });
        let (l, _) = impulse(&mut e, 30_000, &clock);
        let at = peak_at(&l);
        assert!((at as i64 - 24_000).abs() <= 2, "the echo came at {at}");
        let mut e = echo(EchoSettings {
            beats_l: 0.75,
            ..plain()
        });
        let (l, _) = impulse(&mut e, 30_000, &clock);
        assert!((peak_at(&l) as i64 - 18_000).abs() <= 2);
        // At 90 bpm a beat is 32,000 frames.
        let slow = Clock {
            frames_per_beat: 32_000.0,
            ..clock
        };
        let mut e = echo(EchoSettings {
            beats_l: 1.0,
            ..plain()
        });
        let (l, _) = impulse(&mut e, 40_000, &slow);
        assert!((peak_at(&l) as i64 - 32_000).abs() <= 2);
    }

    #[test]
    fn free_time_feedback_and_ping_pong() {
        let clock = Clock::STOPPED;
        let mut e = echo(EchoSettings {
            sync: false,
            ms_l: 100.0,
            feedback: 0.5,
            mode: 1,
            ..plain()
        });
        let (l, r) = impulse(&mut e, 20_000, &clock);
        // Ping-pong: the first echo on the left at 4,800, the second on the right at 9,600.
        assert!((peak_at(&l[..7000]) as i64 - 4800).abs() <= 2);
        assert!((peak_at(&r[..12_000]) as i64 - 9600).abs() <= 2);
        assert!(r[4790..4810].iter().all(|v| v.abs() < 1e-3));
        let first = l[4795..4806].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let second = r[9595..9606].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(
            second < first * 0.6 && second > first * 0.3,
            "{first} {second}"
        );
    }

    #[test]
    fn saturated_feedback_stays_bounded_and_ducking_ducks() {
        let clock = Clock::STOPPED;
        let mut e = echo(EchoSettings {
            sync: false,
            ms_l: 30.0,
            feedback: 1.1,
            noise: 1.0,
            wow: 1.0,
            flutter: 1.0,
            reverb: 1.0,
            reverb_loop: true,
            ..plain()
        });
        let mut l = vec![0.0f32; 96_000];
        let mut r = vec![0.0f32; 96_000];
        for (i, v) in l.iter_mut().enumerate().take(4800) {
            *v = (i as f32 * 0.05).sin() * 0.8;
        }
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            e.process(a, b, &clock);
        }
        assert!(l
            .iter()
            .chain(r.iter())
            .all(|v| v.is_finite() && v.abs() < 8.0));
        assert!(
            l[90_000..].iter().any(|v| v.abs() > 0.01),
            "the tape holds the echoes"
        );
        assert_eq!(duck_gain(0.0, 1.0), 1.0);
        assert!((duck_gain(1.0, 1.0) / db_to_gain(-30.0) - 1.0).abs() < 0.01);
        assert_eq!(duck_gain(1.0, 0.001), 1.0);
        assert!(echo_tail(0.5, 1000.0) > 9000 && echo_tail(0.5, 1000.0) < 12_000);
        assert_eq!(echo_tail(1.1, 48_000.0), 60 * 48_000);
    }

    #[test]
    fn settings_read_from_floats() {
        let mut v = [0.0f32; ECHO_FLOATS];
        v[0] = 1.0;
        v[7] = 5.0;
        v[9] = 7.0;
        let s = EchoSettings::from_floats(&v).unwrap();
        assert!(s.on && s.feedback == 1.1 && s.mode == 2 && s.beats_l == 1.0 / 64.0);
        assert!(EchoSettings::from_floats(&v[..10]).is_none());
    }
}
