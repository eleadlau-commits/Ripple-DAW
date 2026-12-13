//! MPE Control: a MIDI effect that reshapes a controller's per-note expression (MPE) and makes
//! one of its dimensions a modulator. Pressure and Slide each go through a curve into a range
//! (Min and Max; Max below Min turns it upside down); Bend is scaled (0 to 2 times, or turned
//! round below 0). The notes and their reshaped expression go on to the instrument. Its
//! modulator follows the last-moved note's Pressure, Slide or Bend (as 0..1, after reshaping),
//! smoothed, and drives its mappings as a modulator does (so a slide can open a filter on any
//! device), and can also be sent on as a controller.
//!
//! Sources: the behaviour follows Ableton's "MPE Control" device as Live 12 Suite's public
//! documentation describes it, and the MIDI Association's "MIDI Polyphonic Expression" 1.0
//! specification (2018) for what the three dimensions are (no code).

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::kinds::expression_control::{shape, ModOut};
use crate::midifx::FxClock;
use crate::mpe::BEND_RANGE;
use crate::{EventKind, NoteEvent};

/// Its code: saved by the page in songs (`core/devices/mpe-control.js` has the same). Never
/// change it.
pub const CODE: u16 = 43;
pub const FLOATS: usize = MPE_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/mpeControl.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 43,
    key: "mpeControl",
    name: "MPE Control",
    role: crate::chain::Role::Midi,
    about: "Reshapes each note’s own expression on its way to the instrument: a curve and a range for MPE pressure and slide, and a scale for each note’s bend. It is also a modulator: the latest note’s expression can move mapped controls or send a CC.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("pressCurve", "Pressure curve", -1.0, 1.0, 0.0, "")
            .param("MPE Control pressure curve"),
        Field::linear("pressMin", "Pressure min", 0.0, 1.0, 0.0, "%")
            .param("MPE Control pressure min"),
        Field::linear("pressMax", "Pressure max", 0.0, 1.0, 1.0, "%")
            .param("MPE Control pressure max"),
        Field::linear("slideCurve", "Slide curve", -1.0, 1.0, 0.0, "")
            .param("MPE Control slide curve"),
        Field::linear("slideMin", "Slide min", 0.0, 1.0, 0.0, "%")
            .param("MPE Control slide min"),
        Field::linear("slideMax", "Slide max", 0.0, 1.0, 1.0, "%")
            .param("MPE Control slide max"),
        Field::linear("bend", "Bend", -2.0, 2.0, 1.0, "")
            .param("MPE Control bend"),
        Field::choice("source", "Source", &["pressure", "slide", "bend"], 1),
        Field::linear("smooth", "Smooth", 0.0, 2000.0, 10.0, ""),
        Field::int("cc", "Cc", 0.0, 127.0, 0.0),
    ],
    presets: &[
        ("Gentle Pressure", &[("pressCurve", Value::Num(-0.5))]),
        ("Slide Half Range", &[("slideMin", Value::Num(0.25)), ("slideMax", Value::Num(0.75))]),
        ("No Bend", &[("bend", Value::Num(0.0))]),
        ("Inverted Slide", &[("slideMin", Value::Num(1.0)), ("slideMax", Value::Num(0.0))]),
    ],
    check: Check {
        card: "mpe-control",
        heard: &[],
    },
    round_trip: Some(|v| MpeSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "mpeControl", FLOATS, Role::Midi, |m| {
    Box::new(MpeControlUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)
.modulator()];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

pub const MPE_FLOATS: usize = 11;

/// Which dimension drives its modulator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dimension {
    Pressure,
    #[default]
    Slide,
    Bend,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MpeSettings {
    pub on: bool,
    /// Pressure's curve (-1..1) and range.
    pub press_curve: f32,
    pub press_min: f32,
    pub press_max: f32,
    pub slide_curve: f32,
    pub slide_min: f32,
    pub slide_max: f32,
    /// Bend times this (-2..2).
    pub bend: f32,
    pub source: Dimension,
    pub smooth_ms: f32,
    /// The controller it sends (1..127), or 0: none.
    pub cc: u8,
}

impl Default for MpeSettings {
    fn default() -> Self {
        Self {
            on: true,
            press_curve: 0.0,
            press_min: 0.0,
            press_max: 1.0,
            slide_curve: 0.0,
            slide_min: 0.0,
            slide_max: 1.0,
            bend: 1.0,
            source: Dimension::Slide,
            smooth_ms: 10.0,
            cc: 0,
        }
    }
}

impl MpeSettings {
    /// on, pressure curve, min, max, slide curve, min, max, bend scale, source (pressure slide
    /// bend), smoothing (ms), CC.
    pub fn to_floats(&self) -> [f32; MPE_FLOATS] {
        [
            self.on as u32 as f32,
            self.press_curve,
            self.press_min,
            self.press_max,
            self.slide_curve,
            self.slide_min,
            self.slide_max,
            self.bend,
            self.source as u32 as f32,
            self.smooth_ms,
            self.cc as f32,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let unit = |i| at(i).clamp(0.0, 1.0);
        Self {
            on: at(0) >= 0.5,
            press_curve: at(1).clamp(-1.0, 1.0),
            press_min: unit(2),
            press_max: unit(3),
            slide_curve: at(4).clamp(-1.0, 1.0),
            slide_min: unit(5),
            slide_max: unit(6),
            bend: at(7).clamp(-2.0, 2.0),
            source: match at(8).round() as i32 {
                0 => Dimension::Pressure,
                2 => Dimension::Bend,
                _ => Dimension::Slide,
            },
            smooth_ms: at(9).clamp(0.0, 2000.0),
            cc: at(10).round().clamp(0.0, 127.0) as u8,
        }
    }
}

/// An expression event reshaped: its new value, and (for the modulator) its dimension and value
/// as 0..1.
pub fn reshape(s: &MpeSettings, e: &NoteEvent) -> Option<(f32, Dimension, f32)> {
    match e.kind {
        EventKind::NotePressure | EventKind::Pressure => {
            let v = shape(e.velocity, s.press_curve, s.press_min, s.press_max);
            Some((v, Dimension::Pressure, v))
        }
        EventKind::NoteSlide => {
            let v = shape(e.velocity, s.slide_curve, s.slide_min, s.slide_max);
            Some((v, Dimension::Slide, v))
        }
        EventKind::NoteBend => {
            let v = (e.velocity * s.bend).clamp(-BEND_RANGE, BEND_RANGE);
            Some((v, Dimension::Bend, 0.5 + 0.5 * v / BEND_RANGE))
        }
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct MpeControlUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: MpeSettings,
    target: f32,
    out: ModOut,
}

impl MpeControlUnit {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

}

impl Default for MpeControlUnit {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: Default::default(),
            target: Default::default(),
            out: Default::default(),
        }
    }
}

impl Unit for MpeControlUnit {
    fn set(&mut self, v: &[f32]) {
        let s = MpeSettings::from_floats(&clean::<FLOATS>(v));
        if s.source != self.s.source {
            self.target = if s.source == Dimension::Bend { 0.5 } else { 0.0 };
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
        let s = self.s;
        for e in events.iter_mut() {
            if let Some((v, dim, m)) = reshape(&s, e) {
                e.velocity = v;
                if dim == s.source {
                    self.target = m;
                }
            }
        }
        self.out.glide_at(self.target, s.smooth_ms, clock.frames, self.fs);
        self.out.send(s.cc, events);
    }
    fn midi_active(&self) -> bool {
        self.s.on
    }
    fn midi_busy(&self) -> bool {
        self.s.on && (self.target - self.out.value).abs() > 1e-4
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
    fn settings_round_trip() {
        let s = MpeSettings { source: Dimension::Bend, bend: -0.5, slide_max: 0.3, ..Default::default() };
        assert_eq!(MpeSettings::from_floats(&s.to_floats()), s);
    }

    #[test]
    fn a_slide_is_reshaped_and_drives_the_modulator() {
        let mut u = MpeControlUnit::default();
        u.set(&MpeSettings { slide_min: 0.2, slide_max: 0.6, smooth_ms: 0.0, ..Default::default() }.to_floats());
        let out = run(
            &mut u,
            &[NoteEvent::note(0, true, 60, 0.8), NoteEvent::control(10, EventKind::NoteSlide, 60, 0.5)],
        );
        // 0.5 into 0.2..0.6 is 0.4, sent on and driving the modulator.
        assert!((out[1].velocity - 0.4).abs() < 1e-6);
        assert!((u.modulation().unwrap() - 0.4).abs() < 1e-6);
        // A bend doubled; not the source, so the modulator stays.
        u.set(&MpeSettings { bend: 2.0, slide_min: 0.2, slide_max: 0.6, smooth_ms: 0.0, ..Default::default() }.to_floats());
        let out = run(&mut u, &[NoteEvent::control(0, EventKind::NoteBend, 60, 1.5)]);
        assert!((out[0].velocity - 3.0).abs() < 1e-6);
        assert!((u.modulation().unwrap() - 0.4).abs() < 1e-6);
    }
}
