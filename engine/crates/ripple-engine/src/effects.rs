//! A track's modulation, space and band devices: Auto Filter, Chorus, Phaser, the Reverb and
//! Delay, and Multiband Dynamics; a group's and a return's too. Like `devices`, each owns its
//! state, takes its settings as a small `Copy` struct and never allocates once it exists.
//!
//! The Reverb and Delay need far more memory than the rest (a 4 s delay line is 1.5 MB), so a
//! track gets theirs only when one is first switched on: [`crate::Controller::send`] makes it on
//! the control side and hands it over ([`Memory`]) ahead of the settings. Until it arrives the
//! device passes its sound through. A return has both from the start, on and all wet
//! ([`Effects::send`]).

use crate::devices::Device;
use crate::inserts::{
    BandKind, Eq8, Eq8Band, Eq8Settings, Glue, GlueSettings, InsertLimiter, Redux, ReduxSettings,
    EQ8_BANDS,
};
use crate::master::LimiterSettings;
use crate::SAMPLE_RATE;
pub use ripple_dsp::gain::soft_clip;
pub use ripple_dsp::lfo::{lfo_step, synced_phase, Lfo, Shape};
pub use ripple_dsp::svf::{filter_magnitude, svf_g, svf_k, FilterKind, Svf, SvfCoefs};
pub use ripple_dsp::Clock;

#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;
/// Frames between control updates: LFOs, envelopes and filter coefficients move at this rate.
pub(crate) const CTRL: usize = 16;
/// Frames the inserts and the multiband work through at once (their dry copies live on the stack).
pub const CHUNK: usize = 64;

/// Silences values too small to matter, so filter states never go denormal, and recovers from
/// a blow-up.
#[inline]
pub(crate) fn flush(x: &mut f32) {
    if !x.is_finite() || x.abs() < 1e-20 {
        *x = 0.0;
    }
}

/// A gain glided from `from` to `to` across `n` frames, at frame `i` (reaching `to` on the last).
#[inline]
pub(crate) fn glide(from: f32, to: f32, i: usize, n: usize) -> f32 {
    from + (to - from) * ((i + 1) as f32 / n as f32)
}

// ---- The devices ----
//
// Auto Filter, Chorus, Phaser, the Reverb and Delay and Multiband Dynamics are devices in files
// of their own (`crate::kinds::*`, each on its context's sample rate); here under their old
// names for the track's built-in chain (which runs them at the engine's rate) and everything
// else that uses them.

pub use crate::kinds::auto_filter::{env_share, AutoFilter, AutoFilterSettings};
pub use crate::kinds::chorus::{chorus_delay, Chorus, ChorusSettings, CHORUS_LEN};
pub use crate::kinds::delay::{delay_frames, DelayFx, DelayFxSettings};
pub use crate::kinds::multiband::{
    all_pass, all_pass_at, band_gain_db, crossovers, BandSettings, Crossover, Multiband,
    MultibandSettings, LIFT_FLOOR, LIFT_MAX,
};
pub use crate::kinds::phaser::{
    allpass_coef, flanger_delay, Phaser, PhaserMode, PhaserSettings, PHASER_POLES,
};
pub use crate::kinds::reverb::{ReverbFx, ReverbFxSettings};
use crate::kinds::{delay::Delay, reverb::Reverb};

/// Reads a delay line `delay` frames (fractional) behind `write`; `len` is a power of two.
#[inline]
pub fn read_frac(buf: &[f32], write: usize, delay: f32) -> f32 {
    let mask = buf.len() - 1;
    let d = delay.max(1.0);
    let whole = d as usize;
    let frac = d - whole as f32;
    let a = buf[(write.wrapping_sub(whole)) & mask];
    let b = buf[(write.wrapping_sub(whole + 1)) & mask];
    a + (b - a) * frac
}

/// The big buffers a Reverb or Delay needs, made on the control side.
#[derive(Debug)]
pub enum Memory {
    Reverb(Box<Reverb>),
    Delay(Box<Delay>),
}

impl Memory {
    pub fn reverb() -> Memory {
        Memory::Reverb(Box::default())
    }
    pub fn delay() -> Memory {
        Memory::Delay(Box::default())
    }
}

/// Runs an all-wet effect over the block in chunks and mixes it with the dry sound.
pub fn wet_dry(
    left: &mut [f32],
    right: &mut [f32],
    from: f32,
    to: f32,
    mut wet: impl FnMut(&mut [f32], &mut [f32]),
) {
    if from >= 1.0 && to >= 1.0 {
        // All wet (a return's): the effect alone, exactly.
        wet(left, right);
        return;
    }
    let n = left.len();
    let mut dry = [[0.0f32; CHUNK]; 2];
    let mut i = 0;
    while i < n {
        let end = (i + CHUNK).min(n);
        let len = end - i;
        dry[0][..len].copy_from_slice(&left[i..end]);
        dry[1][..len].copy_from_slice(&right[i..end]);
        wet(&mut left[i..end], &mut right[i..end]);
        for j in 0..len {
            let m = glide(from, to, i + j, n);
            left[i + j] = dry[0][j] + (left[i + j] - dry[0][j]) * m;
            right[i + j] = dry[1][j] + (right[i + j] - dry[1][j]) * m;
        }
        i = end;
    }
}

/// The settings of a device that [`Effect::from_floats`] reads, from a kind's numbers (padded
/// with zeros, anything not finite made 0): what the round-one devices' units read.
pub(crate) fn effect_of(device: Device, v: &[f32]) -> Option<Effect> {
    let mut padded = [0.0; crate::chain::FLOATS];
    let n = v.len().min(crate::chain::FLOATS);
    padded[..n].copy_from_slice(&v[..n]);
    for x in padded.iter_mut() {
        if !x.is_finite() {
            *x = 0.0;
        }
    }
    Effect::from_floats(device, &padded)
}

/// How long the modulation effects ring after their input stops at sample rate `fs`, frames
/// (a fifth of a second).
pub fn short_tail(fs: f32) -> u64 {
    fs as u64 / 5
}

// ---- Settings, as one command ----

/// One of these devices' settings, as [`crate::Command::SetTrackEffect`] carries them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    AutoFilter(AutoFilterSettings),
    Chorus(ChorusSettings),
    Phaser(PhaserSettings),
    Reverb(ReverbFxSettings),
    Delay(DelayFxSettings),
    Multiband(MultibandSettings),
    Glue(GlueSettings),
    Limiter(LimiterSettings),
    Eq8(Eq8Settings),
    Redux(ReduxSettings),
}

/// How many numbers [`Effect::from_floats`] reads at most.
pub const EFFECT_FLOATS: usize = 48;

impl Effect {
    pub fn device(&self) -> Device {
        match self {
            Effect::AutoFilter(_) => Device::AutoFilter,
            Effect::Chorus(_) => Device::Chorus,
            Effect::Phaser(_) => Device::Phaser,
            Effect::Reverb(_) => Device::Reverb,
            Effect::Delay(_) => Device::Delay,
            Effect::Multiband(_) => Device::Multiband,
            Effect::Glue(_) => Device::Glue,
            Effect::Limiter(_) => Device::Limiter,
            Effect::Eq8(_) => Device::Eq8,
            Effect::Redux(_) => Device::Redux,
        }
    }

    /// The settings from a list of numbers, the form the page sends (app/web/lite/mixwasm.js
    /// `effectFloats`), in this order; switches are 0 or 1, choices their index:
    ///
    /// * Auto Filter: on, kind (lp hp bp notch), cutoff, resonance, drive, LFO amount, LFO shape
    ///   (sine triangle saw-up saw-down square random), LFO sync, LFO rate (Hz), LFO beats, LFO
    ///   stereo (degrees), envelope amount, envelope attack, envelope release, mix.
    /// * Chorus: on, ensemble, rate, depth, feedback, mix, vibrato.
    /// * Phaser: on, poles, freq, rate, sync, beats, depth, feedback, mix, mode (phaser flanger
    ///   doubler), time (ms).
    /// * Reverb: on, size, damp, width, predelay, mix.
    /// * Delay: on, sync, beats, ms, feedback, ping-pong, tone, mix.
    /// * Multiband: on, low crossover, high crossover, amount, output, then per band (low, mid,
    ///   high) above, ratio, below, below ratio, attack, release, gain.
    /// * Glue: on, threshold, ratio, attack (ms), release (ms, 0 auto), makeup, range, soft clip,
    ///   mix.
    /// * Limiter: on, gain, ceiling, release (ms).
    /// * EQ Eight: on, output (dB), then per band (8): on, kind (low cut 48, low cut 12, low
    ///   shelf, bell, notch, high shelf, high cut 12, high cut 48), freq, gain, Q.
    /// * Redux: on, bits, rate (Hz), mix.
    ///
    /// `None` for another device or too few numbers.
    pub fn from_floats(device: Device, v: &[f32]) -> Option<Effect> {
        let need = match device {
            Device::AutoFilter => 15,
            Device::Chorus | Device::Reverb => 6,
            Device::Phaser => 9,
            Device::Delay => 8,
            Device::Multiband => 26,
            Device::Glue => 9,
            Device::Limiter | Device::Redux => 4,
            Device::Eq8 => 2 + 5 * EQ8_BANDS,
            _ => return None,
        };
        if v.len() < need {
            return None;
        }
        let b = |i: usize| v[i] != 0.0;
        Some(match device {
            Device::AutoFilter => Effect::AutoFilter(AutoFilterSettings {
                on: b(0),
                kind: FilterKind::from_index(v[1] as u32),
                cutoff: v[2],
                resonance: v[3],
                drive_db: v[4],
                lfo_amount: v[5],
                lfo_shape: Shape::from_index(v[6] as u32),
                lfo_sync: b(7),
                lfo_rate: v[8],
                lfo_beats: v[9],
                lfo_stereo: v[10],
                env_amount: v[11],
                env_attack_ms: v[12],
                env_release_ms: v[13],
                mix: v[14],
            }),
            Device::Chorus => Effect::Chorus(ChorusSettings {
                on: b(0),
                ensemble: b(1),
                rate: v[2],
                depth: v[3],
                feedback: v[4],
                mix: v[5],
                // Later numbers: older senders leave them out (or 0).
                vibrato: v.get(6).is_some_and(|&x| x != 0.0),
            }),
            Device::Phaser => Effect::Phaser(PhaserSettings {
                on: b(0),
                poles: v[1].max(0.0) as u32,
                freq: v[2],
                rate: v[3],
                sync: b(4),
                beats: v[5],
                depth: v[6],
                feedback: v[7],
                mix: v[8],
                mode: PhaserMode::from_index(v.get(9).copied().unwrap_or(0.0)),
                time_ms: v
                    .get(10)
                    .copied()
                    .filter(|t| *t > 0.0)
                    .unwrap_or(2.5)
                    .clamp(0.1, 40.0),
            }),
            Device::Reverb => Effect::Reverb(ReverbFxSettings {
                on: b(0),
                size: v[1],
                damp: v[2],
                width: v[3],
                predelay_ms: v[4],
                mix: v[5],
            }),
            Device::Delay => Effect::Delay(DelayFxSettings {
                on: b(0),
                sync: b(1),
                beats: v[2],
                ms: v[3],
                feedback: v[4],
                ping_pong: b(5),
                tone: v[6],
                mix: v[7],
            }),
            Device::Glue => Effect::Glue(GlueSettings {
                on: b(0),
                threshold_db: v[1],
                ratio: v[2],
                attack_ms: v[3],
                release_ms: v[4],
                makeup_db: v[5],
                range_db: v[6],
                soft_clip: b(7),
                mix: v[8],
            }),
            Device::Limiter => Effect::Limiter(LimiterSettings {
                on: b(0),
                gain_db: v[1],
                ceiling_db: v[2],
                release_ms: v[3],
            }),
            Device::Eq8 => Effect::Eq8(Eq8Settings {
                on: b(0),
                output_db: v[1],
                bands: std::array::from_fn(|k| {
                    let o = 2 + 5 * k;
                    Eq8Band {
                        on: b(o),
                        kind: BandKind::from_index(v[o + 1].max(0.0) as u32),
                        freq: v[o + 2],
                        gain_db: v[o + 3],
                        q: v[o + 4],
                    }
                }),
            }),
            Device::Redux => Effect::Redux(ReduxSettings {
                on: b(0),
                bits: v[1],
                rate: v[2],
                mix: v[3],
            }),
            _ => {
                let band = |o: usize| BandSettings {
                    above: v[o],
                    ratio: v[o + 1],
                    below: v[o + 2],
                    below_ratio: v[o + 3],
                    attack_ms: v[o + 4],
                    release_ms: v[o + 5],
                    gain_db: v[o + 6],
                };
                Effect::Multiband(MultibandSettings {
                    on: b(0),
                    low_freq: v[1],
                    high_freq: v[2],
                    amount: v[3],
                    output_db: v[4],
                    bands: [band(5), band(12), band(19)],
                })
            }
        })
    }

    /// Whether it is switched on.
    pub fn on(&self) -> bool {
        match self {
            Effect::AutoFilter(s) => s.on,
            Effect::Chorus(s) => s.on,
            Effect::Phaser(s) => s.on,
            Effect::Reverb(s) => s.on,
            Effect::Delay(s) => s.on,
            Effect::Multiband(s) => s.on,
            Effect::Glue(s) => s.on,
            Effect::Limiter(s) => s.on,
            Effect::Eq8(s) => s.on,
            Effect::Redux(s) => s.on,
        }
    }
}

/// A track's set of these devices (boxed on the track: the chorus's lines are 16 kB).
#[derive(Debug, Default)]
pub struct Effects {
    pub auto_filter: AutoFilter,
    pub chorus: Chorus,
    pub phaser: Phaser,
    pub reverb: ReverbFx,
    pub delay: DelayFx,
    pub multiband: Multiband,
    pub glue: Glue,
    pub limiter: InsertLimiter,
    pub eq8: Eq8,
    pub redux: Redux,
}

impl Effects {
    /// A return's: the reverb and delay with their buffers, on and all wet (made on the control
    /// side, with the engine).
    pub fn send() -> Self {
        let mut e = Self::default();
        e.reverb.give(Box::default());
        e.reverb.set(&ReverbFxSettings::send());
        e.delay.give(Box::default());
        e.delay.set(&DelayFxSettings::send());
        e
    }

    /// Runs one of its devices; false for a device that isn't one of these.
    #[inline]
    pub fn run(&mut self, d: Device, left: &mut [f32], right: &mut [f32], clock: &Clock) -> bool {
        match d {
            Device::AutoFilter => self.auto_filter.process(left, right, clock),
            Device::Chorus => self.chorus.process(left, right),
            Device::Phaser => self.phaser.process(left, right, clock),
            Device::Reverb => self.reverb.process(left, right),
            Device::Delay => self.delay.process(left, right, clock),
            Device::Multiband => self.multiband.process(left, right),
            Device::Glue => self.glue.process(left, right),
            Device::Limiter => self.limiter.process(left, right),
            Device::Eq8 => self.eq8.process(left, right),
            Device::Redux => self.redux.process(left, right),
            _ => return false,
        }
        true
    }

    /// How long the devices in `chain` ring on once their input stops, frames, at this tempo:
    /// the reverb's and the delay's tails, and a little for the filters' and modulation's.
    pub fn tail(&self, chain: &crate::devices::Chain, frames_per_beat: f64) -> u64 {
        let mut t = 0;
        if chain.has(Device::Reverb) {
            t = t.max(self.reverb.tail());
        }
        if chain.has(Device::Delay) {
            t = t.max(self.delay.tail(frames_per_beat));
        }
        let short = (self.auto_filter.s.on && chain.has(Device::AutoFilter))
            || (self.chorus.s.on && chain.has(Device::Chorus))
            || (self.phaser.s.on && chain.has(Device::Phaser));
        if short {
            t = t.max(short_tail(SAMPLE_RATE as f32));
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::{self, Coefs};

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / FS).sin())
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn db(x: f32) -> f32 {
        20.0 * x.log10()
    }

    /// Runs a stereo processor over a mono sine in blocks of 128; the steady part's RMS.
    fn through(freq: f32, mut f: impl FnMut(&mut [f32], &mut [f32])) -> f32 {
        let x = sine(freq, 0.5, 48_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            f(a, b);
        }
        rms(&l[24_000..]) / rms(&x[24_000..])
    }

    #[test]
    fn lfo_shapes_span_minus_one_to_one() {
        for shape in Shape::ALL {
            for i in 0..100 {
                let v = shape.at(i as f32 / 100.0, 0.3);
                assert!((-1.0..=1.0).contains(&v), "{shape:?}");
            }
        }
        assert!(Shape::Sine.at(0.25, 0.0) > 0.999);
        assert_eq!(Shape::Triangle.at(0.5, 0.0), 1.0);
        assert_eq!(Shape::SawUp.at(0.0, 0.0), -1.0);
        assert_eq!(Shape::Square.at(0.75, 0.0), -1.0);
        assert_eq!(Shape::Random.at(0.4, 0.3), 0.3);
        assert_eq!(Shape::from_index(5), Shape::Random);
        assert_eq!(Shape::from_index(99), Shape::Sine);
    }

    #[test]
    fn a_synced_lfo_follows_the_tempo_and_the_song_position() {
        // At 120 bpm a beat is 24000 frames: a 1-beat LFO turns once in 24000 frames, a 1/16
        // (a quarter beat) four times as fast.
        let fpb = 24_000.0;
        assert!((lfo_step(true, 0.0, 1.0, fpb) * 24_000.0 - 1.0).abs() < 1e-12);
        assert!((lfo_step(true, 0.0, 0.25, fpb) * 6_000.0 - 1.0).abs() < 1e-12);
        assert!((lfo_step(false, 2.0, 1.0, fpb) * 24_000.0 - 1.0).abs() < 1e-12);
        // Wherever playback starts, it is where the song says: two beats and a half into a 2-beat
        // cycle is a quarter of the way round.
        assert!((synced_phase(2.5, 2.0) - 0.25).abs() < 1e-12);
        assert!((synced_phase(-0.5, 2.0) - 0.75).abs() < 1e-12);
        let mut lfo = Lfo::default();
        lfo.begin(
            true,
            2.0,
            &Clock {
                playing: true,
                quarters: 2.5,
                frames_per_beat: fpb,
            },
        );
        let v = lfo.tick(Shape::SawUp, 0.25, 0.0);
        assert!((v[0] - -0.5).abs() < 1e-5, "{v:?}");
        assert!(
            v[1].abs() < 1e-5,
            "the right channel a quarter cycle on: {v:?}"
        );
        // Stopped, it runs free from where it was.
        lfo.begin(true, 2.0, &Clock::STOPPED);
        assert!((lfo.tick(Shape::SawUp, 0.0, 0.0)[0] - -0.5).abs() < 1e-5);
    }

    #[test]
    fn random_holds_a_level_for_a_cycle() {
        let mut lfo = Lfo::default();
        let mut seen = Vec::new();
        for _ in 0..40 {
            seen.push(lfo.tick(Shape::Random, 0.0, 0.1)[0]);
        }
        // Ten steps a cycle: the level changes only on the cycle's turn.
        let changes = seen.windows(2).filter(|w| w[0] != w[1]).count();
        assert!((3..=4).contains(&changes), "{changes}");
    }

    #[test]
    fn the_filter_is_3_db_down_at_its_cutoff_and_its_slopes_are_right() {
        // Resonance 0.3 is Q 0.70: each response is -3 dB (or the band-pass 0 dB) at the cutoff.
        let k = svf_k(0.3);
        assert!((1.0 / k - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01);
        let run = |kind: FilterKind, freq: f32| {
            let c = SvfCoefs::new(svf_g(1000.0), k);
            let mut f = Svf::default();
            let x = sine(freq, 0.5, 48_000);
            let y: Vec<f32> = x.iter().map(|v| f.tick(&c, kind, *v)).collect();
            db(rms(&y[24_000..]) / rms(&x[24_000..]))
        };
        for kind in [FilterKind::LowPass, FilterKind::HighPass] {
            let at = run(kind, 1000.0);
            assert!((at - -3.0).abs() < 0.2, "{kind:?} at the cutoff: {at} dB");
        }
        assert!(run(FilterKind::BandPass, 1000.0).abs() < 0.2);
        assert!(run(FilterKind::Notch, 1000.0) < -40.0);
        // 12 dB an octave beyond.
        assert!(run(FilterKind::LowPass, 4000.0) < -22.0);
        assert!(run(FilterKind::HighPass, 250.0) < -22.0);
        assert!(run(FilterKind::LowPass, 100.0).abs() < 0.1);
        // And the curve the page draws agrees.
        let m = filter_magnitude(FilterKind::LowPass, 1000.0, 0.3, 1000.0);
        assert!((db(m) - -3.0).abs() < 0.2);
        assert!(filter_magnitude(FilterKind::Notch, 1000.0, 0.3, 1000.0) < 1e-6);
    }

    #[test]
    fn resonance_peaks_at_the_cutoff() {
        let c = SvfCoefs::new(svf_g(1000.0), svf_k(0.9));
        let mut f = Svf::default();
        let x = sine(1000.0, 0.1, 48_000);
        let y: Vec<f32> = x
            .iter()
            .map(|v| f.tick(&c, FilterKind::LowPass, *v))
            .collect();
        let gain = db(rms(&y[24_000..]) / rms(&x[24_000..]));
        // Q = 1 / (2 - 1.96 * 0.9) = 4.3: about +12.7 dB.
        assert!((gain - 12.7).abs() < 0.5, "{gain}");
    }

    #[test]
    fn the_auto_filter_cuts_glides_and_sweeps() {
        let mut f = AutoFilter::default();
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 500.0,
            ..Default::default()
        });
        let clock = Clock::STOPPED;
        assert!(through(100.0, |l, r| f.process(l, r, &clock)) > 0.95);
        assert!(through(4000.0, |l, r| f.process(l, r, &clock)) < 0.03);
        // Half dry: a cut sound comes back at half its level.
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 500.0,
            mix: 0.5,
            ..Default::default()
        });
        let half = through(8000.0, |l, r| f.process(l, r, &clock));
        assert!((half - 0.5).abs() < 0.02, "{half}");
        // A full LFO on a 4 kHz sine opens and closes the filter: its level swings.
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 1000.0,
            lfo_amount: 1.0,
            lfo_rate: 4.0,
            ..Default::default()
        });
        let x = sine(4000.0, 0.5, 48_000);
        let (mut l, mut r) = (x.clone(), x);
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            f.process(a, b, &clock);
        }
        let windows: Vec<f32> = l.chunks(1200).map(rms).collect();
        let (lo, hi) = windows
            .iter()
            .fold((f32::MAX, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(hi > 0.3 && lo < 0.05, "swing {lo}..{hi}");
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
    }

    #[test]
    fn the_envelope_opens_the_filter_with_the_sound() {
        let mut f = AutoFilter::default();
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 300.0,
            env_amount: 1.0,
            ..Default::default()
        });
        // Loud, the follower opens it about four octaves: 3 kHz gets through.
        let loud = through(3000.0, |l, r| f.process(l, r, &Clock::STOPPED));
        let mut g = AutoFilter::default();
        g.set(&AutoFilterSettings {
            on: true,
            cutoff: 300.0,
            ..Default::default()
        });
        let shut = through(3000.0, |l, r| g.process(l, r, &Clock::STOPPED));
        assert!(loud > 4.0 * shut, "{loud} vs {shut}");
        assert_eq!(env_share(1.0), 1.0);
        assert_eq!(env_share(0.0), 0.0);
    }

    #[test]
    fn drive_bounds_the_level() {
        assert!((soft_clip(0.01) - 0.01).abs() < 1e-4);
        assert_eq!(soft_clip(10.0), 1.0);
        assert_eq!(soft_clip(-10.0), -1.0);
        let mut f = AutoFilter::default();
        f.set(&AutoFilterSettings {
            on: true,
            cutoff: 20_000.0,
            drive_db: 24.0,
            ..Default::default()
        });
        let x = sine(200.0, 0.9, 4800);
        let (mut l, mut r) = (x.clone(), x);
        f.process(&mut l, &mut r, &Clock::STOPPED);
        assert!(peak(&l) < 1.1);
    }

    #[test]
    fn the_chorus_keeps_its_level_and_moves_the_sound() {
        let mut c = Chorus::default();
        c.set(&ChorusSettings {
            on: true,
            mix: 1.0,
            ..Default::default()
        });
        // All wet: a delayed copy of a low tone, at about its level.
        let level = through(220.0, |l, r| c.process(l, r));
        assert!((level - 1.0).abs() < 0.05, "{level}");
        // Half wet, ensemble and feedback: finite, bounded.
        c.set(&ChorusSettings {
            on: true,
            ensemble: true,
            feedback: 0.9,
            depth: 1.0,
            rate: 5.0,
            mix: 0.5,
            vibrato: false,
        });
        let x = sine(3000.0, 0.5, 48_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            c.process(a, b);
        }
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        assert!(peak(&l) < 3.0);
        // The two sides differ: the voices are out of phase.
        assert!(l.iter().zip(&r).any(|(a, b)| (a - b).abs() > 0.01));
        // Its delays stay inside the line.
        assert!(chorus_delay(1.0, 1.0) < (CHORUS_LEN - 2) as f32);
        assert!(chorus_delay(1.0, -1.0) >= 1.0);
    }

    #[test]
    fn vibrato_moves_the_pitch_alike_on_both_sides() {
        let mut c = Chorus::default();
        c.set(&ChorusSettings {
            on: true,
            mix: 1.0,
            vibrato: true,
            depth: 1.0,
            rate: 4.0,
            feedback: 0.9,
            ..Default::default()
        });
        let x = sine(440.0, 0.5, 48_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            c.process(a, b);
        }
        // In step, and no feedback build-up: it is the input, delayed by a wavering amount.
        assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(peak(&l) < 0.55);
        assert!(l
            .iter()
            .zip(&x)
            .skip(4800)
            .any(|(a, b)| (a - b).abs() > 0.1));
        assert_eq!(
            Effect::from_floats(Device::Chorus, &[1.0, 0.0, 1.0, 0.5, 0.0, 1.0, 1.0]),
            Some(Effect::Chorus(ChorusSettings {
                on: true,
                rate: 1.0,
                mix: 1.0,
                vibrato: true,
                ..Default::default()
            }))
        );
    }

    #[test]
    fn the_flanger_combs_and_the_doubler_delays() {
        // Flanger, no sweep, 1 ms, all wet: a notch at 500 Hz (half a cycle late), a peak at 1 kHz.
        let mut p = Phaser::default();
        p.set(&PhaserSettings {
            on: true,
            mode: PhaserMode::Flanger,
            time_ms: 1.0,
            depth: 0.0,
            feedback: 0.0,
            mix: 1.0,
            ..Default::default()
        });
        let clock = Clock::STOPPED;
        let notch = through(500.0, |l, r| p.process(l, r, &clock));
        let peak_ = through(1000.0, |l, r| p.process(l, r, &clock));
        assert!(notch < 0.1 && peak_ > 0.9, "{notch} {peak_}");
        // Doubler: a delayed copy at its level, the two sides differing as it sweeps.
        let mut p = Phaser::default();
        p.set(&PhaserSettings {
            on: true,
            mode: PhaserMode::Doubler,
            time_ms: 20.0,
            mix: 1.0,
            depth: 1.0,
            rate: 2.0,
            ..Default::default()
        });
        let level = through(220.0, |l, r| p.process(l, r, &clock));
        assert!((level - 1.0).abs() < 0.1, "{level}");
        let f = flanger_delay(PhaserMode::Flanger, 40.0, 1.0, 1.0);
        assert!(f < (CHORUS_LEN - 2) as f32);
        assert_eq!(
            Effect::from_floats(
                Device::Phaser,
                &[1.0, 4.0, 800.0, 0.5, 0.0, 4.0, 0.6, 0.3, 0.5, 2.0, 15.0]
            ),
            Some(Effect::Phaser(PhaserSettings {
                on: true,
                mode: PhaserMode::Doubler,
                time_ms: 15.0,
                ..Default::default()
            }))
        );
    }

    #[test]
    fn the_phaser_cuts_notches_that_move() {
        // An allpass passes every frequency at its level.
        let a = allpass_coef(1000.0);
        let (mut z, mut out) = (0.0f32, Vec::new());
        for v in sine(3000.0, 0.5, 9600) {
            let y = a * v + z;
            z = v - a * y;
            out.push(y);
        }
        assert!((rms(&out[4800..]) / (0.5 / 2f32.sqrt()) - 1.0).abs() < 0.01);
        // Two poles, half wet, no sweep: a notch where the chain turns 180°, at the centre.
        let mut p = Phaser::default();
        p.set(&PhaserSettings {
            on: true,
            poles: 2,
            freq: 1000.0,
            depth: 0.0,
            feedback: 0.0,
            mix: 0.5,
            ..Default::default()
        });
        let clock = Clock::STOPPED;
        let notch = through(1000.0, |l, r| p.process(l, r, &clock));
        assert!(notch < 0.05, "{notch}");
        assert!(through(100.0, |l, r| p.process(l, r, &clock)) > 0.9);
        // Swept, with heavy feedback, every pole count stays finite.
        for poles in [2, 6, 12] {
            p.set(&PhaserSettings {
                on: true,
                poles,
                feedback: 0.95,
                depth: 1.0,
                rate: 3.0,
                ..Default::default()
            });
            let x = sine(500.0, 0.5, 9600);
            let (mut l, mut r) = (x.clone(), x);
            for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
                p.process(a, b, &clock);
            }
            assert!(l.iter().all(|v| v.is_finite()) && peak(&l) < 20.0);
        }
    }

    #[test]
    fn crossovers_add_up_flat() {
        // An impulse through the three bands, summed: flat in level at every frequency.
        let mut xo = Crossover::default();
        xo.set(200.0, 2500.0, true);
        let n = 8192;
        let mut sum = vec![0.0f32; n];
        let mut bands = [[[0.0f32; CHUNK]; 2]; 3];
        for c in 0..n / CHUNK {
            let mut x = [0.0f32; CHUNK];
            if c == 0 {
                x[0] = 1.0;
            }
            xo.split(&x, &x, &mut bands);
            for i in 0..CHUNK {
                sum[c * CHUNK + i] = bands[0][0][i] + bands[1][0][i] + bands[2][0][i];
            }
        }
        for f in [30.0, 100.0, 200.0, 700.0, 2500.0, 6000.0, 15_000.0] {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, v) in sum.iter().enumerate() {
                let w = std::f64::consts::TAU * f * i as f64 / FS as f64;
                re += *v as f64 * w.cos();
                im -= *v as f64 * w.sin();
            }
            let mag = (re * re + im * im).sqrt();
            assert!(
                (20.0 * mag.log10()).abs() < 0.05,
                "{f} Hz: {} dB",
                20.0 * mag.log10()
            );
        }
        // Each band is where it should be: -6 dB at its crossover (Linkwitz-Riley).
        let lp = Coefs::low_pass(200.0).magnitude(200.0);
        assert!((db(lp * lp) - -6.02).abs() < 0.05);
        assert_eq!(crossovers(5000.0, 100.0), (2000.0, 3000.0));
    }

    #[test]
    fn the_static_curve_turns_down_above_and_up_below() {
        assert_eq!(band_gain_db(-30.0, -18.0, 4.0, -40.0, 1.0), 0.0);
        assert!((band_gain_db(-6.0, -18.0, 4.0, -40.0, 1.0) - -9.0).abs() < 1e-5);
        assert!((band_gain_db(-50.0, -18.0, 4.0, -40.0, 2.0) - 5.0).abs() < 1e-5);
        // Lifts are capped, and fade out near silence.
        assert_eq!(band_gain_db(-60.0, 0.0, 1.0, -10.0, 100.0), LIFT_MAX);
        assert_eq!(band_gain_db(-90.0, 0.0, 1.0, -10.0, 100.0), 0.0);
    }

    #[test]
    fn multiband_at_unity_is_transparent_in_level_and_compresses_per_band() {
        let mut m = Multiband::default();
        let mut s = MultibandSettings {
            on: true,
            ..Default::default()
        };
        for b in &mut s.bands {
            b.ratio = 1.0;
        }
        m.set(&s);
        for f in [60.0, 1000.0, 8000.0] {
            let g = through(f, |l, r| m.process(l, r));
            assert!((db(g)).abs() < 0.1, "{f} Hz: {} dB", db(g));
        }
        // The high band hard at 10:1 from -30 dB: a loud high tone comes down, a low one doesn't.
        s.bands[2].above = -30.0;
        s.bands[2].ratio = 10.0;
        m.set(&s);
        let high = through(8000.0, |l, r| m.process(l, r));
        let low = through(60.0, |l, r| m.process(l, r));
        assert!(db(high) < -12.0, "{}", db(high));
        assert!(db(low).abs() < 0.2, "{}", db(low));
        // Lifting from below brings a quiet mid tone up.
        s.bands[1].below = -20.0;
        s.bands[1].below_ratio = 2.0;
        m.set(&s);
        let x = sine(1000.0, 0.01, 48_000); // -40 dBFS peak
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            m.process(a, b);
        }
        let lift = db(rms(&l[24_000..]) / rms(&x[24_000..]));
        assert!((8.0..12.0).contains(&lift), "{lift}");
        assert!(m.moves[1] > 8.0);
    }

    #[test]
    fn nothing_goes_denormal_in_silence() {
        let clock = Clock::STOPPED;
        let mut f = AutoFilter::default();
        f.set(&AutoFilterSettings {
            on: true,
            resonance: 0.9,
            ..Default::default()
        });
        let mut p = Phaser::default();
        p.set(&PhaserSettings {
            on: true,
            feedback: 0.9,
            ..Default::default()
        });
        let mut c = Chorus::default();
        c.set(&ChorusSettings {
            on: true,
            feedback: 0.9,
            ..Default::default()
        });
        let mut m = Multiband::default();
        m.set(&MultibandSettings {
            on: true,
            ..Default::default()
        });
        // A burst, then a long silence.
        let mut l = sine(500.0, 0.5, 128);
        let mut r = l.clone();
        for block in 0..3000 {
            if block > 0 {
                l.fill(0.0);
                r.fill(0.0);
            }
            f.process(&mut l, &mut r, &clock);
            p.process(&mut l, &mut r, &clock);
            c.process(&mut l, &mut r);
            m.process(&mut l, &mut r);
        }
        let ok = |x: f32| x == 0.0 || x.is_normal();
        let bad: Vec<f32> = l.iter().chain(&r).copied().filter(|v| !ok(*v)).collect();
        assert!(
            bad.is_empty(),
            "{:?} {:?}",
            &bad[..bad.len().min(4)],
            (f.svf, p.z, c.last)
        );
        assert!(f.svf.iter().all(|s| ok(s.ic1) && ok(s.ic2)));
        assert!(p.z.iter().flatten().all(|z| ok(*z)));
        assert!(c.last.iter().all(|z| ok(*z)));
    }

    #[test]
    fn reverb_and_delay_inserts_pass_dry_until_their_memory_arrives() {
        let clock = Clock::STOPPED;
        let mut r = ReverbFx::default();
        r.set(&ReverbFxSettings {
            on: true,
            mix: 0.5,
            ..Default::default()
        });
        let x = sine(440.0, 0.5, 256);
        let (mut l, mut rr) = (x.clone(), x.clone());
        r.process(&mut l, &mut rr);
        assert_eq!(l, x);
        assert_eq!(r.tail(), 0);
        let Memory::Reverb(mem) = Memory::reverb() else {
            unreachable!()
        };
        assert!(r.give(mem).is_none());
        assert!(r.tail() > 0);
        // An impulse: the dry half at once, the reverb later.
        let mut l = vec![0.0f32; 9600];
        l[0] = 1.0;
        let mut rr = l.clone();
        for (a, b) in l.chunks_mut(128).zip(rr.chunks_mut(128)) {
            r.process(a, b);
        }
        assert!((l[0] - 0.5).abs() < 1e-6);
        assert!(peak(&l[2000..]) > 0.0005);

        // A synced delay at 120 bpm, 1/4: the echo lands a beat (24000 frames) later.
        let mut d = DelayFx::default();
        d.set(&DelayFxSettings {
            on: true,
            beats: 1.0,
            feedback: 0.0,
            ping_pong: false,
            mix: 1.0,
            tone: 20_000.0,
            ..Default::default()
        });
        let Memory::Delay(mem) = Memory::delay() else {
            unreachable!()
        };
        d.give(mem);
        let mut l = vec![0.0f32; 30_000];
        l[0] = 1.0;
        let mut rr = l.clone();
        for (a, b) in l.chunks_mut(128).zip(rr.chunks_mut(128)) {
            d.process(a, b, &clock);
        }
        let at = l
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        assert!((at as i64 - 24_000).abs() <= 1, "{at}");
        assert!(d.tail(24_000.0) >= 24_000);
        assert_eq!(delay_frames(false, 1.0, 250.0, 24_000.0), 12_000.0);
    }

    #[test]
    fn a_returns_reverb_and_delay_sound_as_the_fixed_returns_did() {
        // Older songs' return A ran fx.rs's reverb and B its delay, all wet, at their defaults:
        // the devices a return starts with give the very same samples.
        let clock = Clock::STOPPED;
        let mut e = Effects::send();
        let (mut reverb, mut delay) = (fx::Reverb::new(), fx::Delay::new());
        reverb.set(&fx::ReverbSettings::default());
        delay.set(&fx::DelaySettings::default());
        let x = sine(330.0, 0.5, 4096);
        let (mut l, mut r) = (x.clone(), x.clone());
        let (mut l2, mut r2) = (x.clone(), x.clone());
        for i in (0..x.len()).step_by(128) {
            let j = i + 128;
            e.run(Device::Reverb, &mut l[i..j], &mut r[i..j], &clock);
            e.run(Device::Delay, &mut l[i..j], &mut r[i..j], &clock);
            reverb.process(&mut l2[i..j], &mut r2[i..j]);
            delay.process(&mut l2[i..j], &mut r2[i..j], clock.frames_per_beat);
        }
        assert_eq!((l, r), (l2, r2));
    }

    #[test]
    fn floats_make_each_device() {
        let v: Vec<f32> = (0..EFFECT_FLOATS).map(|i| i as f32).collect();
        for d in [
            Device::AutoFilter,
            Device::Chorus,
            Device::Phaser,
            Device::Reverb,
            Device::Delay,
            Device::Multiband,
        ] {
            let e = Effect::from_floats(d, &v).unwrap();
            assert_eq!(e.device(), d);
            assert!(!e.on()); // v[0] is 0
        }
        assert!(Effect::from_floats(Device::Eq, &v).is_none());
        assert!(Effect::from_floats(Device::Multiband, &v[..10]).is_none());
        let Some(Effect::Multiband(m)) = Effect::from_floats(Device::Multiband, &v) else {
            panic!()
        };
        assert_eq!(m.bands[2].gain_db, 25.0);
        assert_eq!(m.output_db, 4.0);
    }
}
