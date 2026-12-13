//! Expression Control: a MIDI effect that turns one of the notes' expressions into a modulator.
//! Its source is the last note's velocity, the mod wheel, pitch bend, pressure (channel or a
//! note's own), key position, a new random value at each note, slide (a note's own or CC 74),
//! expression (CC 11) or the sustain pedal. The value goes through a curve into a range (Min
//! and Max: Max below Min turns it upside down), is smoothed, and drives its mappings as a
//! modulator does (any parameter on the track, a plug-in's), and can also be sent on as a
//! controller. The notes pass through.
//!
//! Sources: the behaviour follows Ableton's "Expression Control" device as Live 12 Suite's
//! public documentation describes it (no code). Also holds [`ModOut`], the smoothing and
//! controller-out shared with Envelope MIDI and MPE Control.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, KindInfo, Role, Unit};
use crate::fx2::Noise;
use crate::instrument::InstrumentInfo;
use crate::midifx::FxClock;
use crate::modulators::smoothing_at;
use crate::{EventKind, NoteEvent};

/// Its code: saved by the page in songs (`core/devices/expression-control.js` has the same).
/// Never change it.
pub const CODE: u16 = 44;
pub const FLOATS: usize = EXPR_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/expressionControl.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 44,
    key: "expressionControl",
    name: "Expression Control",
    role: crate::chain::Role::Midi,
    about: "Turns what you play into a value that moves other controls: velocity, mod wheel, pitch bend, pressure, the key, a random value per note, slide, expression or sustain. A curve shapes it and Min and Max hold it in range. It can also send a CC; the notes pass through.",
    fields: &[
        Field::flag("on", "On", true),
        Field::choice("source", "Source", &["velocity", "modwheel", "bend", "pressure", "key", "random", "slide", "expression", "sustain"], 0),
        Field::linear("curve", "Curve", -1.0, 1.0, 0.0, "")
            .param("Expression Control curve"),
        Field::linear("min", "Min", 0.0, 1.0, 0.0, "%")
            .param("Expression Control min"),
        Field::linear("max", "Max", 0.0, 1.0, 1.0, "%")
            .param("Expression Control max"),
        Field::linear("smooth", "Smooth", 0.0, 2000.0, 20.0, ""),
        Field::int("cc", "Cc", 0.0, 127.0, 0.0),
    ],
    presets: &[
        ("Velocity to Brightness", &[("source", Value::Name("velocity")), ("curve", Value::Num(0.3))]),
        ("Mod Wheel Soft", &[("source", Value::Name("modwheel")), ("curve", Value::Num(-0.4)), ("smooth", Value::Num(60.0))]),
        ("Random Per Note", &[("source", Value::Name("random")), ("min", Value::Num(0.2)), ("max", Value::Num(0.8))]),
        ("Key Tracking", &[("source", Value::Name("key"))]),
    ],
    check: Check {
        card: "expression-control",
        heard: &[],
    },
    round_trip: Some(|v| ExprSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "expressionControl", FLOATS, Role::Midi, |m| {
    Box::new(ExpressionControlUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)
.modulator()];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub const EXPR_FLOATS: usize = 7;

/// What it follows, in the page's order (`core/devices/expression-control.js` EXPR_SOURCES).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    Velocity,
    ModWheel,
    Bend,
    Pressure,
    Key,
    Random,
    Slide,
    Expression,
    Sustain,
}

impl Source {
    pub fn from_index(i: i32) -> Self {
        use Source::*;
        [Velocity, ModWheel, Bend, Pressure, Key, Random, Slide, Expression, Sustain]
            .get(i.max(0) as usize)
            .copied()
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExprSettings {
    pub on: bool,
    pub source: Source,
    /// -1..1: below 0 it rises late, above 0 early.
    pub curve: f32,
    pub min: f32,
    pub max: f32,
    pub smooth_ms: f32,
    /// The controller it sends (1..127), or 0: none.
    pub cc: u8,
}

impl Default for ExprSettings {
    fn default() -> Self {
        Self {
            on: true,
            source: Source::Velocity,
            curve: 0.0,
            min: 0.0,
            max: 1.0,
            smooth_ms: 20.0,
            cc: 0,
        }
    }
}

impl ExprSettings {
    /// on, source, curve, min, max, smoothing (ms), CC.
    pub fn to_floats(&self) -> [f32; EXPR_FLOATS] {
        [
            self.on as u32 as f32,
            self.source as u32 as f32,
            self.curve,
            self.min,
            self.max,
            self.smooth_ms,
            self.cc as f32,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            source: Source::from_index(at(1).round() as i32),
            curve: at(2).clamp(-1.0, 1.0),
            min: at(3).clamp(0.0, 1.0),
            max: at(4).clamp(0.0, 1.0),
            smooth_ms: at(5).clamp(0.0, 2000.0),
            cc: at(6).round().clamp(0.0, 127.0) as u8,
        }
    }
}

/// `x` (0..1) through a curve of -1..1 (0 straight), into `min..max`.
pub fn shape(x: f32, curve: f32, min: f32, max: f32) -> f32 {
    let y = x.clamp(0.0, 1.0).powf((-2.0 * curve.clamp(-1.0, 1.0)).exp2());
    min + (max - min) * y
}

/// A modulator's value as it glides to where its source sets it, and the controller it sends.
#[derive(Debug, Clone, Copy)]
pub struct ModOut {
    pub value: f32,
    /// The last controller value sent (255: none yet).
    sent: u8,
}

impl Default for ModOut {
    fn default() -> Self {
        Self { value: 0.0, sent: 255 }
    }
}

impl ModOut {
    /// Moves a block of `n` frames towards `target`, smoothed over `ms`.
    pub fn glide(&mut self, target: f32, ms: f32, n: usize) {
        self.glide_at(target, ms, n, crate::SAMPLE_RATE as f32);
    }

    /// [`ModOut::glide`] at sample rate `fs`.
    pub fn glide_at(&mut self, target: f32, ms: f32, n: usize, fs: f32) {
        self.value += (target - self.value) * smoothing_at(ms, n, fs);
        if !self.value.is_finite() {
            self.value = target;
        }
    }

    /// Sends the value as controller `cc` (0: none) at the block's start, when it moved.
    pub fn send(&mut self, cc: u8, events: &mut Vec<NoteEvent>) {
        if cc == 0 {
            return;
        }
        let v = (self.value.clamp(0.0, 1.0) * 127.0).round() as u8;
        if v != self.sent && events.len() < events.capacity() {
            self.sent = v;
            events.insert(0, NoteEvent::control(0, EventKind::Cc, cc, v as f32 / 127.0));
        }
    }

    pub fn resend(&mut self) {
        self.sent = 255;
    }
}

#[derive(Debug, Clone)]
pub struct ExpressionControlUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ExprSettings,
    /// The source's raw value now (0..1).
    raw: f32,
    out: ModOut,
    rng: Noise,
}

impl Default for ExpressionControlUnit {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: ExprSettings::default(),
            raw: 0.0,
            out: ModOut::default(),
            rng: Noise(0x1234_5679),
        }
    }
}

impl ExpressionControlUnit {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    /// The source's value an event sets, if it sets one.
    fn read(&mut self, e: &NoteEvent) -> Option<f32> {
        use EventKind as K;
        let cc = |n: u8| (e.kind == K::Cc && e.pitch == n).then_some(e.velocity);
        match self.s.source {
            Source::Velocity => (e.is_note() && e.on).then_some(e.velocity),
            Source::Key => (e.is_note() && e.on).then_some(e.pitch as f32 / 127.0),
            Source::Random => (e.is_note() && e.on).then(|| 0.5 + 0.5 * self.rng.sample()),
            Source::ModWheel => cc(1),
            Source::Expression => cc(11),
            Source::Sustain => cc(64).map(|v| (v >= 0.5) as u32 as f32),
            Source::Bend => (e.kind == K::Bend).then_some(0.5 + 0.5 * e.velocity),
            Source::Pressure => matches!(e.kind, K::Pressure | K::NotePressure).then_some(e.velocity),
            Source::Slide => (e.kind == K::NoteSlide).then_some(e.velocity).or(cc(74)),
        }
    }
}

impl Unit for ExpressionControlUnit {
    fn set(&mut self, v: &[f32]) {
        let s = ExprSettings::from_floats(&clean::<FLOATS>(v));
        if s.source != self.s.source {
            self.raw = if s.source == Source::Bend { 0.5 } else { 0.0 };
        }
        self.s = s;
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        _spare: &mut Vec<NoteEvent>,
        _scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        for e in events.iter() {
            if let Some(v) = self.read(e) {
                self.raw = v.clamp(0.0, 1.0);
            }
        }
        let s = self.s;
        self.out.glide_at(shape(self.raw, s.curve, s.min, s.max), s.smooth_ms, clock.frames, self.fs);
        self.out.send(s.cc, events);
    }
    fn midi_active(&self) -> bool {
        self.s.on
    }
    fn midi_busy(&self) -> bool {
        // While it is still gliding, or has a controller to send.
        let s = self.s;
        s.on && ((shape(self.raw, s.curve, s.min, s.max) - self.out.value).abs() > 1e-4 || s.cc > 0)
    }
    fn midi_reset(&mut self) {
        self.out.resend();
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then_some(self.out.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::midi_pitch::tests::run;

    #[test]
    fn settings_round_trip_and_the_curve() {
        let s = ExprSettings { source: Source::Slide, curve: 0.5, max: 0.4, cc: 7, ..Default::default() };
        assert_eq!(ExprSettings::from_floats(&s.to_floats()), s);
        assert_eq!(Source::from_index(99), Source::Velocity);
        assert!((shape(0.5, 0.0, 0.0, 1.0) - 0.5).abs() < 1e-6);
        assert!(shape(0.5, 1.0, 0.0, 1.0) > 0.8 && shape(0.5, -1.0, 0.0, 1.0) < 0.1);
        assert!((shape(1.0, 0.0, 1.0, 0.0)).abs() < 1e-6, "upside down");
    }

    #[test]
    fn it_follows_its_source_and_sends_it_on() {
        let mut u = ExpressionControlUnit::default();
        u.set(&ExprSettings { smooth_ms: 0.0, ..Default::default() }.to_floats());
        let out = run(&mut u, &[NoteEvent::note(0, true, 60, 0.75)]);
        assert_eq!(out.len(), 1);
        assert!((u.modulation().unwrap() - 0.75).abs() < 1e-6);
        u.set(&ExprSettings { source: Source::ModWheel, smooth_ms: 0.0, cc: 20, ..Default::default() }.to_floats());
        let out = run(&mut u, &[NoteEvent::control(3, EventKind::Cc, 1, 0.25)]);
        assert!((u.modulation().unwrap() - 0.25).abs() < 1e-6);
        assert_eq!((out[0].kind, out[0].pitch, out[0].at), (EventKind::Cc, 20, 0));
        u.set(&ExprSettings { source: Source::Bend, smooth_ms: 0.0, ..Default::default() }.to_floats());
        run(&mut u, &[NoteEvent::control(0, EventKind::Bend, 0, -1.0)]);
        assert!(u.modulation().unwrap().abs() < 1e-6);
    }
}
