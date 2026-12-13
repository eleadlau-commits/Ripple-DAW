//! Ripple's built-in instrument: a polyphonic subtractive synth. Two band-limited oscillators and
//! a sub, a resonant low-pass (state-variable, Andrew Simper's form) with its own envelope, and an
//! amplitude envelope. Sixteen voices, all made up front; nothing allocates once it exists.

use crate::SAMPLE_RATE;

const FS: f32 = SAMPLE_RATE as f32;
pub const VOICES: usize = 16;
/// Filter coefficients are worked out once per this many frames.
const CONTROL: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Triangle,
    Saw,
    Square,
}

impl Wave {
    pub fn from_index(i: u32) -> Wave {
        match i {
            0 => Wave::Sine,
            1 => Wave::Triangle,
            3 => Wave::Square,
            _ => Wave::Saw,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Adsr {
    pub attack_ms: f32,
    pub decay_ms: f32,
    /// 0..1
    pub sustain: f32,
    pub release_ms: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SynthSettings {
    pub osc1: Wave,
    pub osc2: Wave,
    /// Osc 2's pitch against osc 1: semitones, then cents.
    pub osc2_semis: f32,
    pub osc2_cents: f32,
    /// Osc 2's level against osc 1, 0..1.
    pub osc2_mix: f32,
    /// A sine an octave down, 0..1.
    pub sub: f32,
    pub cutoff: f32,
    /// 0..1; near 1 it rings.
    pub resonance: f32,
    /// How far the filter envelope opens the cutoff, in octaves (may be negative).
    pub filter_env: f32,
    /// How much velocity opens the filter, in octaves at full velocity.
    pub velocity_filter: f32,
    pub amp: Adsr,
    pub filter: Adsr,
    pub gain_db: f32,
}

impl Default for SynthSettings {
    fn default() -> Self {
        Self {
            osc1: Wave::Saw,
            osc2: Wave::Saw,
            osc2_semis: 0.0,
            osc2_cents: 7.0,
            osc2_mix: 0.5,
            sub: 0.0,
            cutoff: 2400.0,
            resonance: 0.2,
            filter_env: 2.0,
            velocity_filter: 1.0,
            amp: Adsr {
                attack_ms: 3.0,
                decay_ms: 300.0,
                sustain: 0.7,
                release_ms: 250.0,
            },
            filter: Adsr {
                attack_ms: 2.0,
                decay_ms: 400.0,
                sustain: 0.2,
                release_ms: 300.0,
            },
            gain_db: -12.0,
        }
    }
}

/// The pitch of a MIDI note, Hz (A4 = note 69 = 440 Hz).
pub fn note_hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

/// PolyBLEP: the correction that takes the alias out of a jump at phase 0 (dt: phase step).
#[inline]
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// One sample of a band-limited wave at phase `t` (0..1) stepping `dt` per sample. The
/// triangle integrates a square, so it carries its own state.
#[inline]
fn osc(wave: Wave, t: f32, dt: f32, tri: &mut f32) -> f32 {
    match wave {
        Wave::Sine => (t * std::f32::consts::TAU).sin(),
        Wave::Saw => 2.0 * t - 1.0 - blep(t, dt),
        Wave::Square => {
            let mut s = if t < 0.5 { 1.0 } else { -1.0 };
            s += blep(t, dt);
            let t2 = if t >= 0.5 { t - 0.5 } else { t + 0.5 };
            s - blep(t2, dt)
        }
        Wave::Triangle => {
            let mut s = if t < 0.5 { 1.0 } else { -1.0 };
            s += blep(t, dt);
            let t2 = if t >= 0.5 { t - 0.5 } else { t + 0.5 };
            s -= blep(t2, dt);
            // A leaky integrator keeps it centred.
            *tri = dt * 4.0 * s + (1.0 - dt * 0.01) * *tri;
            *tri
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Env {
    pub(crate) stage: Stage,
    pub(crate) level: f32,
}

/// Rates for one envelope, per sample.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Rates {
    pub(crate) attack: f32,
    pub(crate) decay: f32,
    pub(crate) release: f32,
    pub(crate) sustain: f32,
}

fn pole(ms: f32, fs: f32) -> f32 {
    // Reaches about -60 dB in `ms`.
    let frames = (ms.max(0.1) * 0.001 * fs).max(1.0);
    (-6.9 / frames).exp()
}

impl Rates {
    pub(crate) fn of(a: &Adsr) -> Rates {
        Self::at(a, FS)
    }

    /// The steps of `a` at sample rate `fs`.
    pub(crate) fn at(a: &Adsr, fs: f32) -> Rates {
        Rates {
            attack: 1.0 / (a.attack_ms.max(0.1) * 0.001 * fs),
            decay: pole(a.decay_ms, fs),
            release: pole(a.release_ms, fs),
            sustain: a.sustain.clamp(0.0, 1.0),
        }
    }
}

impl Env {
    pub(crate) const IDLE: Env = Env {
        stage: Stage::Idle,
        level: 0.0,
    };

    #[inline]
    pub(crate) fn next(&mut self, r: &Rates) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.level += r.attack;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level = r.sustain + (self.level - r.sustain) * r.decay;
                if (self.level - r.sustain).abs() < 1e-4 {
                    self.level = r.sustain;
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => self.level = r.sustain,
            Stage::Release => {
                self.level *= r.release;
                if self.level < 1e-4 {
                    *self = Env::IDLE;
                }
            }
        }
        self.level
    }
}

/// What a MIDI controller does to a built-in instrument: pitch bend (±[`dsp::BEND_RANGE`]
/// semitones), the mod wheel (CC 1: vibrato) and the sustain pedal (CC 64: note-offs wait
/// until it is let go).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Controls {
    /// -1..1.
    pub bend: f32,
    /// The mod wheel, 0..1.
    pub modulation: f32,
    pub sustain: bool,
    /// The vibrato's phase, cycles.
    phase: f32,
}

/// The longest stretch one pitch is held for while the vibrato sways.
pub(crate) const SWAY: usize = 64;

impl Controls {
    /// Applies a controller (`kind` as [`crate::EventKind`], `value` in its range). Returns
    /// true when the sustain pedal was just let go: the notes it held are to be released.
    pub fn set(&mut self, kind: crate::EventKind, number: u8, value: f32) -> bool {
        match kind {
            crate::EventKind::Bend => self.bend = value.clamp(-1.0, 1.0),
            crate::EventKind::Cc if number == 1 => self.modulation = value.clamp(0.0, 1.0),
            crate::EventKind::Cc if number == 64 => {
                let was = self.sustain;
                self.sustain = value >= 0.5;
                return was && !self.sustain;
            }
            // Reset all controllers.
            crate::EventKind::Cc if number == 121 => {
                let was = self.sustain;
                *self = Controls::default();
                return was;
            }
            _ => {}
        }
        false
    }

    /// Whether the pitch is left alone (no bend, no vibrato).
    pub fn still(&self) -> bool {
        self.bend == 0.0 && self.modulation == 0.0
    }

    /// The pitch ratio for the next `n` frames (at most [`SWAY`] while the vibrato sways),
    /// moving the vibrato on.
    pub fn ratio(&mut self, n: usize) -> f32 {
        self.ratio_at(n, FS)
    }

    /// [`Controls::ratio`] at sample rate `fs`.
    pub fn ratio_at(&mut self, n: usize, fs: f32) -> f32 {
        let semis = crate::dsp::bend_semitones(self.bend, self.modulation, self.phase);
        if self.modulation > 0.0 {
            self.phase += n as f32 * crate::dsp::VIBRATO_HZ / fs;
            self.phase -= self.phase.floor();
        }
        crate::dsp::semitone_ratio(semis)
    }
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    /// The MPE channel it was played on, plus one (0: none); with `note`, which note it is.
    ch: u8,
    velocity: f32,
    /// Held (no note-off yet).
    gate: bool,
    /// Let go while the sustain pedal was down: released when it comes up.
    pedal: bool,
    /// When it started, for stealing the oldest.
    age: u64,
    phase: [f32; 3],
    tri: [f32; 2],
    amp: Env,
    filt: Env,
    /// The filter's two integrator states.
    ic: [f32; 2],
    /// Its own expression (MPE).
    x: crate::mpe::Expr,
}

impl Voice {
    const IDLE: Voice = Voice {
        note: 0,
        ch: 0,
        velocity: 0.0,
        gate: false,
        pedal: false,
        age: 0,
        phase: [0.0; 3],
        tri: [0.0; 2],
        amp: Env::IDLE,
        filt: Env::IDLE,
        ic: [0.0; 2],
        x: crate::mpe::Expr::REST,
    };

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }
}

/// A polyphonic synth for one track.
#[derive(Debug, Clone)]
pub struct Synth {
    s: SynthSettings,
    amp: Rates,
    filt: Rates,
    gain: f32,
    ratio2: f32,
    voices: [Voice; VOICES],
    clock: u64,
    /// The channel of the note being played or moved now (MPE, plus one; 0: none), set
    /// around each call ([`crate::instrument::Instrument::set_channel`]).
    pub(crate) ch: u8,
    controls: Controls,
}

impl Default for Synth {
    fn default() -> Self {
        let mut s = Self {
            s: SynthSettings::default(),
            amp: Rates::default(),
            filt: Rates::default(),
            gain: 0.0,
            ratio2: 1.0,
            voices: [Voice::IDLE; VOICES],
            clock: 0,
            ch: 0,
            controls: Controls::default(),
        };
        s.set(&SynthSettings::default());
        s
    }
}

impl Synth {
    pub fn set(&mut self, s: &SynthSettings) {
        self.s = *s;
        self.s.resonance = s.resonance.clamp(0.0, 0.98);
        self.amp = Rates::of(&s.amp);
        self.filt = Rates::of(&s.filter);
        self.gain = crate::fx::db_to_gain(s.gain_db);
        self.ratio2 = 2f32.powf((s.osc2_semis + s.osc2_cents / 100.0) / 12.0);
    }

    /// Whether any voice still sounds (held or releasing).
    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        self.clock += 1;
        // The same note again retriggers its voice; else a free one; else the quietest
        // released one; else the oldest.
        let i = self
            .voices
            .iter()
            .position(|v| v.active() && v.note == note && v.ch == self.ch)
            .or_else(|| self.voices.iter().position(|v| !v.active()))
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.gate)
                    .min_by(|a, b| a.1.amp.level.total_cmp(&b.1.amp.level))
                    .map(|(i, _)| i)
            })
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.age)
                    .map_or(0, |(i, _)| i)
            });
        let v = &mut self.voices[i];
        let fresh = !v.active();
        v.note = note;
        v.ch = self.ch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.amp.stage = Stage::Attack;
        v.filt.stage = Stage::Attack;
        v.x = crate::mpe::Expr::REST;
        if fresh {
            *v = Voice {
                phase: [0.0; 3],
                tri: [0.0; 2],
                ic: [0.0; 2],
                amp: Env {
                    stage: Stage::Attack,
                    level: 0.0,
                },
                filt: Env {
                    stage: Stage::Attack,
                    level: 0.0,
                },
                ..*v
            };
        }
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        for v in &mut self.voices {
            if v.gate && v.note == note && v.ch == self.ch {
                if held {
                    v.pedal = true;
                    continue;
                }
                v.gate = false;
                v.amp.stage = Stage::Release;
                v.filt.stage = Stage::Release;
            }
        }
    }

    /// A MIDI controller: pitch bend, the mod wheel, the sustain pedal.
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        if crate::mpe::per_note(kind) {
            for v in self
                .voices
                .iter_mut()
                .filter(|v| v.active() && v.note == number && v.ch == self.ch)
            {
                v.x.set(kind, value);
            }
            return;
        }
        if self.controls.set(kind, number, value) {
            for v in &mut self.voices {
                if v.gate && v.pedal {
                    v.gate = false;
                    v.pedal = false;
                    v.amp.stage = Stage::Release;
                    v.filt.stage = Stage::Release;
                }
            }
        }
    }

    /// The controllers as they stand.
    pub fn controls(&self) -> &Controls {
        &self.controls
    }

    /// Bend, mod wheel and pedal back to rest (the transport stopped or jumped).
    pub fn reset_controls(&mut self) {
        self.control(crate::EventKind::Cc, 121, 0.0);
    }

    /// Lets every held note go (stop, seek, a loop's wrap).
    pub fn release_all(&mut self) {
        for v in &mut self.voices {
            v.pedal = false;
            if v.active() {
                v.gate = false;
                v.amp.stage = Stage::Release;
                v.filt.stage = Stage::Release;
            }
        }
    }

    /// Adds the voices into `left` and `right`. Returns whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if self.controls.still() {
            return self.render(left, right, 1.0);
        }
        // Bent, or swaying: a pitch for each short stretch.
        let mut any = false;
        let step = if self.controls.modulation > 0.0 {
            SWAY
        } else {
            left.len().max(1)
        };
        for (l, r) in left.chunks_mut(step).zip(right.chunks_mut(step)) {
            let ratio = self.controls.ratio(l.len());
            any |= self.render(l, r, ratio);
        }
        any
    }

    /// Adds the voices, every pitch times `ratio`.
    fn render(&mut self, left: &mut [f32], right: &mut [f32], ratio: f32) -> bool {
        let s = self.s;
        let k = 2.0 - 2.0 * s.resonance; // damping
        let mut any = false;
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            any = true;
            let f1 = note_hz(v.note as f32 + v.x.bend) * ratio;
            let dt = [f1 / FS, f1 * self.ratio2 / FS, f1 * 0.5 / FS];
            let level = self.gain * (0.3 + 0.7 * v.velocity) * v.x.gain();
            let base = s.cutoff.ln()
                + (s.velocity_filter * v.velocity + v.x.octaves()) * std::f32::consts::LN_2;
            let n = left.len();
            let mut i = 0;
            while i < n {
                let end = (i + CONTROL).min(n);
                // The filter's coefficients for this stretch, from its envelope.
                let fenv = v.filt.level;
                let fc = (base + s.filter_env * fenv * std::f32::consts::LN_2)
                    .exp()
                    .clamp(20.0, FS * 0.45);
                let g = (std::f32::consts::PI * fc / FS).tan();
                let a1 = 1.0 / (1.0 + g * (g + k));
                let a2 = g * a1;
                let a3 = g * a2;
                for j in i..end {
                    let a = v.amp.next(&self.amp);
                    v.filt.next(&self.filt);
                    let mut x =
                        osc(s.osc1, v.phase[0], dt[0], &mut v.tri[0]) * (1.0 - s.osc2_mix * 0.5);
                    x += osc(s.osc2, v.phase[1], dt[1], &mut v.tri[1]) * s.osc2_mix;
                    if s.sub > 0.0 {
                        x += (v.phase[2] * std::f32::consts::TAU).sin() * s.sub;
                    }
                    for (p, d) in v.phase.iter_mut().zip(dt) {
                        *p += d;
                        if *p >= 1.0 {
                            *p -= 1.0;
                        }
                    }
                    // State-variable low-pass (trapezoidal integration).
                    let v3 = x - v.ic[1];
                    let v1 = a1 * v.ic[0] + a2 * v3;
                    let v2 = v.ic[1] + a2 * v.ic[0] + a3 * v3;
                    v.ic[0] = 2.0 * v1 - v.ic[0];
                    v.ic[1] = 2.0 * v2 - v.ic[1];
                    let y = v2 * a * level;
                    left[j] += y;
                    right[j] += y;
                    if !v.active() {
                        break;
                    }
                }
                if !v.active() {
                    break;
                }
                i = end;
            }
            if !v.ic[0].is_finite() || !v.ic[1].is_finite() {
                *v = Voice::IDLE;
            }
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(s: &mut Synth, frames: usize) -> Vec<f32> {
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            s.process(a, b);
        }
        l
    }

    /// The strongest frequency in `x`, by counting upward zero crossings.
    fn pitch(x: &[f32]) -> f32 {
        let crossings = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f32 * FS / x.len() as f32
    }

    #[test]
    fn a4_is_440() {
        assert!((note_hz(69.0) - 440.0).abs() < 1e-3);
        assert!((note_hz(81.0) - 880.0).abs() < 1e-2);
    }

    #[test]
    fn a_note_sounds_at_its_pitch_and_dies_after_release() {
        let mut s = Synth::default();
        s.set(&SynthSettings {
            osc1: Wave::Sine,
            osc2_mix: 0.0,
            cutoff: 18_000.0,
            filter_env: 0.0,
            ..Default::default()
        });
        s.note_on(69, 1.0);
        let out = render(&mut s, 48_000);
        let p = pitch(&out[4800..]);
        assert!((p - 440.0).abs() < 3.0, "{p}");
        assert!(out[24_000..].iter().any(|x| x.abs() > 0.05));
        s.note_off(69);
        render(&mut s, 48_000);
        assert!(!s.active(), "released and gone");
    }

    #[test]
    fn the_filter_darkens_a_saw() {
        let energy_above = |cutoff: f32| {
            let mut s = Synth::default();
            s.set(&SynthSettings {
                osc2_mix: 0.0,
                cutoff,
                filter_env: 0.0,
                velocity_filter: 0.0,
                resonance: 0.0,
                ..Default::default()
            });
            s.note_on(45, 1.0);
            let out = render(&mut s, 24_000);
            // The first difference stands in for the high end.
            out.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>()
        };
        assert!(energy_above(300.0) < energy_above(8000.0) * 0.2);
    }

    #[test]
    fn sixteen_voices_then_the_oldest_is_stolen() {
        let mut s = Synth::default();
        for n in 0..VOICES as u8 {
            s.note_on(40 + n, 0.8);
        }
        assert_eq!(s.voices.iter().filter(|v| v.gate).count(), VOICES);
        s.note_on(100, 0.8);
        assert!(s.voices.iter().any(|v| v.note == 100));
        assert!(!s.voices.iter().any(|v| v.note == 40), "the oldest went");
        // The same note again uses its own voice.
        s.note_on(100, 0.5);
        assert_eq!(s.voices.iter().filter(|v| v.note == 100).count(), 1);
        s.release_all();
        assert!(s.voices.iter().all(|v| !v.gate));
    }

    #[test]
    fn velocity_zero_is_a_note_off() {
        let mut s = Synth::default();
        s.note_on(60, 1.0);
        s.note_on(60, 0.0);
        assert!(s.voices.iter().all(|v| !v.gate));
    }

    fn sine() -> Synth {
        let mut s = Synth::default();
        s.set(&SynthSettings {
            osc1: Wave::Sine,
            osc2_mix: 0.0,
            cutoff: 18_000.0,
            filter_env: 0.0,
            ..Default::default()
        });
        s
    }

    #[test]
    fn a_pitch_bend_moves_the_note_two_semitones() {
        let mut s = sine();
        s.note_on(69, 1.0);
        s.control(crate::EventKind::Bend, 0, 1.0);
        let out = render(&mut s, 48_000);
        let want = 440.0 * 2f32.powf(2.0 / 12.0);
        let p = pitch(&out[4800..]);
        assert!((p - want).abs() < 3.0, "{p} for {want}");
        s.control(crate::EventKind::Bend, 0, -0.5);
        let out = render(&mut s, 48_000);
        let p = pitch(&out[4800..]);
        let want = 440.0 * 2f32.powf(-1.0 / 12.0);
        assert!((p - want).abs() < 3.0, "{p} for {want}");
        s.reset_controls();
        assert!(s.controls().still());
    }

    #[test]
    fn the_mod_wheel_sways_the_pitch() {
        let mut s = sine();
        s.note_on(69, 1.0);
        s.control(crate::EventKind::Cc, 1, 1.0);
        let out = render(&mut s, 48_000);
        // Pitch over 20 ms windows: it moves up and down around 440 Hz.
        let pitches: Vec<f32> = out[4800..].chunks(960).map(pitch).collect();
        let (lo, hi) = pitches
            .iter()
            .fold((f32::MAX, 0f32), |(a, b), &p| (a.min(p), b.max(p)));
        assert!(lo < 432.0 && hi > 448.0, "{lo}..{hi}");
        let mean = pitch(&out[4800..]);
        assert!((mean - 440.0).abs() < 4.0, "{mean}");
    }

    #[test]
    fn the_sustain_pedal_holds_notes_until_it_is_let_go() {
        let mut s = sine();
        s.control(crate::EventKind::Cc, 64, 1.0);
        s.note_on(60, 1.0);
        s.note_off(60);
        render(&mut s, 24_000);
        assert!(s.voices.iter().any(|v| v.gate), "held by the pedal");
        // The same key again while held takes its own voice back.
        s.note_on(60, 1.0);
        s.note_off(60);
        assert_eq!(s.voices.iter().filter(|v| v.gate).count(), 1);
        s.control(crate::EventKind::Cc, 64, 0.0);
        assert!(s.voices.iter().all(|v| !v.gate), "let go with the pedal");
        render(&mut s, 48_000);
        assert!(!s.active());
        // Without the pedal a note-off ends the note at once.
        s.note_on(62, 1.0);
        s.note_off(62);
        assert!(s.voices.iter().all(|v| !v.gate));
    }
}
