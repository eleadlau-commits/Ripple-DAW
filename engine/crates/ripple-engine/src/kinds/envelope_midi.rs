//! Envelope MIDI: a MIDI effect that plays an ADSR envelope with the notes and uses it as a
//! modulator: Attack rises to the top, Decay falls to Sustain while notes are held, Release
//! falls to nothing when the last one ends. Velocity sets how much the note's velocity scales
//! it; Retrigger starts it again from nothing at each note (off: a note played while others are
//! held carries on from where it is, legato). Its value drives its mappings as a modulator does,
//! and can also be sent on as a controller. The notes pass through.
//!
//! Sources: the behaviour follows Ableton's "Envelope MIDI" device as Live 12 Suite's public
//! documentation describes it (no code); the stages are the usual linear attack and exponential
//! decay and release (the decay and release times are to within 1%).

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::kinds::expression_control::ModOut;
use crate::midifx::FxClock;
use crate::NoteEvent;

/// Its code: saved by the page in songs (`core/devices/envelope-midi.js` has the same). Never
/// change it.
pub const CODE: u16 = 45;
pub const FLOATS: usize = ENV_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/envelopeMidi.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 45,
    key: "envelopeMidi",
    name: "Envelope MIDI",
    role: crate::chain::Role::Midi,
    about: "An ADSR envelope that the notes start and release, used to move other controls. Map it to any parameter on the track, or send it as a CC. Velocity scales it by how hard a note is played, and Retrigger starts it again on every note. The notes pass through.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("attack", "Attack", 0.0, 20000.0, 10.0, "ms")
            .param("Envelope MIDI attack")
            .param_log(true),
        Field::log("decay", "Decay", 1.0, 20000.0, 300.0, "ms")
            .param("Envelope MIDI decay"),
        Field::linear("sustain", "Sustain", 0.0, 1.0, 0.5, "%")
            .param("Envelope MIDI sustain"),
        Field::log("release", "Release", 1.0, 20000.0, 400.0, "ms")
            .param("Envelope MIDI release"),
        Field::linear("velocity", "Velocity", 0.0, 1.0, 0.0, ""),
        Field::flag("retrigger", "Retrigger", true),
        Field::int("cc", "Cc", 0.0, 127.0, 0.0),
    ],
    presets: &[
        ("Pluck", &[("attack", Value::Num(1.0)), ("decay", Value::Num(200.0)), ("sustain", Value::Num(0.0)), ("release", Value::Num(150.0))]),
        ("Swell", &[("attack", Value::Num(800.0)), ("decay", Value::Num(500.0)), ("sustain", Value::Num(1.0)), ("release", Value::Num(1200.0))]),
        ("Velocity Pluck", &[("attack", Value::Num(1.0)), ("decay", Value::Num(350.0)), ("sustain", Value::Num(0.1)), ("velocity", Value::Num(1.0))]),
        ("Slow Fade", &[("attack", Value::Num(2000.0)), ("sustain", Value::Num(1.0)), ("release", Value::Num(4000.0))]),
    ],
    check: Check {
        card: "envelope-midi",
        heard: &[],
    },
    round_trip: Some(|v| EnvSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "envelopeMidi", FLOATS, Role::Midi, |m| {
    Box::new(EnvelopeMidiUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)
.modulator()];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub const ENV_FLOATS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvSettings {
    pub on: bool,
    pub attack_ms: f32,
    pub decay_ms: f32,
    pub sustain: f32,
    pub release_ms: f32,
    /// 0..1: how much the velocity scales it.
    pub velocity: f32,
    pub retrigger: bool,
    /// The controller it sends (1..127), or 0: none.
    pub cc: u8,
}

impl Default for EnvSettings {
    fn default() -> Self {
        Self {
            on: true,
            attack_ms: 10.0,
            decay_ms: 300.0,
            sustain: 0.5,
            release_ms: 400.0,
            velocity: 0.0,
            retrigger: true,
            cc: 0,
        }
    }
}

impl EnvSettings {
    /// on, attack, decay, sustain, release (ms), velocity, retrigger, CC.
    pub fn to_floats(&self) -> [f32; ENV_FLOATS] {
        [
            self.on as u32 as f32,
            self.attack_ms,
            self.decay_ms,
            self.sustain,
            self.release_ms,
            self.velocity,
            self.retrigger as u32 as f32,
            self.cc as f32,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            attack_ms: at(1).clamp(0.0, 20_000.0),
            decay_ms: at(2).clamp(1.0, 20_000.0),
            sustain: at(3).clamp(0.0, 1.0),
            release_ms: at(4).clamp(1.0, 20_000.0),
            velocity: at(5).clamp(0.0, 1.0),
            retrigger: at(6) >= 0.5,
            cc: at(7).round().clamp(0.0, 127.0) as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    #[default]
    Idle,
    Attack,
    Decay,
    Release,
}

/// The envelope: its stage and level (0..1).
#[derive(Debug, Clone, Copy, Default)]
pub struct Adsr {
    pub stage: Stage,
    pub level: f32,
}

impl Adsr {
    /// Moves on `n` frames at sample rate `fs`.
    pub fn run(&mut self, s: &EnvSettings, mut n: f32, fs: f32) {
        // A fall to within 1% over `ms`: e^-4.6.
        let fall = |ms: f32, n: f32| (-4.6 * n / (ms * 0.001 * fs)).exp();
        while n > 0.0 {
            match self.stage {
                Stage::Idle => return,
                Stage::Attack => {
                    let frames = s.attack_ms * 0.001 * fs;
                    let need = (1.0 - self.level) * frames;
                    if frames <= 0.0 || need <= n {
                        n -= need.max(0.0);
                        self.level = 1.0;
                        self.stage = Stage::Decay;
                    } else {
                        self.level += n / frames;
                        n = 0.0;
                    }
                }
                Stage::Decay => {
                    self.level = s.sustain + (self.level - s.sustain) * fall(s.decay_ms, n);
                    n = 0.0;
                }
                Stage::Release => {
                    self.level *= fall(s.release_ms, n);
                    if self.level < 1e-4 {
                        self.level = 0.0;
                        self.stage = Stage::Idle;
                    }
                    n = 0.0;
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct EnvelopeMidiUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: EnvSettings,
    env: Adsr,
    held: u32,
    down: [bool; 128],
    vel: f32,
    out: ModOut,
}

impl Default for EnvelopeMidiUnit {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: EnvSettings::default(),
            env: Adsr::default(),
            held: 0,
            down: [false; 128],
            vel: 1.0,
            out: ModOut::default(),
        }
    }
}

impl EnvelopeMidiUnit {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    /// The envelope's value now, velocity applied.
    fn value(&self) -> f32 {
        self.env.level * (1.0 - self.s.velocity + self.s.velocity * self.vel)
    }
}

impl Unit for EnvelopeMidiUnit {
    fn set(&mut self, v: &[f32]) {
        self.s = EnvSettings::from_floats(&clean::<FLOATS>(v));
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        _spare: &mut Vec<NoteEvent>,
        _scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        let s = self.s;
        let mut pos = 0u32;
        for e in events.iter().filter(|e| e.is_note()) {
            self.env.run(&s, e.at.saturating_sub(pos) as f32, self.fs);
            pos = pos.max(e.at);
            let i = e.pitch as usize & 127;
            if e.on {
                if !self.down[i] {
                    self.down[i] = true;
                    self.held += 1;
                }
                if s.retrigger || self.held == 1 || self.env.stage == Stage::Idle {
                    if s.retrigger {
                        self.env.level = 0.0;
                    }
                    self.env.stage = Stage::Attack;
                    self.vel = e.velocity;
                }
            } else if self.down[i] {
                self.down[i] = false;
                self.held -= 1;
                if self.held == 0 {
                    self.env.stage = Stage::Release;
                }
            }
        }
        self.env.run(&s, (clock.frames as u32).saturating_sub(pos) as f32, self.fs);
        // The envelope itself is the motion: no extra smoothing beyond a block.
        self.out.glide_at(self.value(), 0.0, clock.frames, self.fs);
        self.out.send(s.cc, events);
    }
    fn midi_active(&self) -> bool {
        self.s.on
    }
    fn midi_busy(&self) -> bool {
        self.s.on && self.env.stage != Stage::Idle
    }
    fn midi_reset(&mut self) {
        self.held = 0;
        self.down = [false; 128];
        if self.env.stage != Stage::Idle {
            self.env.stage = Stage::Release;
        }
        self.out.resend();
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then_some(self.out.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(u: &mut EnvelopeMidiUnit, frames: usize, ev: &[NoteEvent]) -> f32 {
        let mut events = Vec::with_capacity(64);
        events.extend_from_slice(ev);
        let mut spare = Vec::with_capacity(64);
        let mut scratch = [NoteEvent::note(0, false, 0, 0.0); 64];
        let c = FxClock { clock: 0, quarters: 0.0, beat: 24_000.0, rolling: true, frames };
        u.midi(&mut events, &mut spare, &mut scratch, &c);
        u.modulation().unwrap()
    }

    #[test]
    fn settings_round_trip() {
        let s = EnvSettings { attack_ms: 0.0, cc: 74, retrigger: false, ..Default::default() };
        assert_eq!(EnvSettings::from_floats(&s.to_floats()), s);
    }

    #[test]
    fn it_rises_falls_to_sustain_and_releases() {
        let mut u = EnvelopeMidiUnit::default();
        u.set(&EnvSettings { attack_ms: 100.0, decay_ms: 100.0, sustain: 0.5, release_ms: 100.0, ..Default::default() }.to_floats());
        assert_eq!(block(&mut u, 128, &[]), 0.0);
        // Half the attack: half way up.
        let v = block(&mut u, 2400, &[NoteEvent::note(0, true, 60, 1.0)]);
        assert!((v - 0.5).abs() < 0.01, "{v}");
        let v = block(&mut u, 2400 + 9600, &[]);
        assert!((v - 0.5).abs() < 0.02, "at sustain: {v}");
        assert!(u.midi_busy());
        let v = block(&mut u, 4800, &[NoteEvent::note(0, false, 60, 0.0)]);
        assert!(v < 0.01, "released: {v}");
        block(&mut u, 4800, &[]);
        assert!(!u.midi_busy());
    }

    #[test]
    fn velocity_scales_it_and_legato_carries_on() {
        let mut u = EnvelopeMidiUnit::default();
        let s = EnvSettings { attack_ms: 0.0, sustain: 1.0, velocity: 1.0, retrigger: false, ..Default::default() };
        u.set(&s.to_floats());
        let v = block(&mut u, 128, &[NoteEvent::note(0, true, 60, 0.5)]);
        assert!((v - 0.5).abs() < 0.01);
        // A second note while the first is held: legato, the level stays.
        let v = block(&mut u, 128, &[NoteEvent::note(0, true, 64, 1.0)]);
        assert!((v - 0.5).abs() < 0.01, "{v}");
    }
}
