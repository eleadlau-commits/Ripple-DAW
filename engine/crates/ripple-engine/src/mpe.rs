//! Per-note expression (MPE, "MIDI Polyphonic Expression", MMA RP-053): each note's own pitch
//! bend, slide and pressure, drawn in the piano roll and carried as controller events whose
//! number is the note's pitch ([`crate::EventKind::NoteBend`] and the rest). The built-in
//! synths keep one [`Expr`] per voice; a VST3 plug-in gets them as note expression events.

use crate::EventKind;

/// The furthest a note's own bend reaches, semitones each way (MPE's default range).
pub const BEND_RANGE: f32 = ripple_device_sdk::NOTE_BEND_RANGE;

/// How far a full slide opens a built-in synth's filter, octaves.
pub const SLIDE_OCTAVES: f32 = 3.0;

/// How much louder full pressure makes a note (a gain of 1 + this).
pub const PRESSURE_GAIN: f32 = 0.5;

/// One note's expression.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Expr {
    /// Semitones, ±[`BEND_RANGE`].
    pub bend: f32,
    /// 0..1 (MPE's CC 74, "timbre").
    pub slide: f32,
    /// 0..1 (polyphonic aftertouch).
    pub pressure: f32,
}

impl Expr {
    pub const REST: Expr = Expr {
        bend: 0.0,
        slide: 0.0,
        pressure: 0.0,
    };

    /// Takes a per-note event's value; false (and nothing changes) for any other kind.
    pub fn set(&mut self, kind: EventKind, value: f32) -> bool {
        match kind {
            EventKind::NoteBend => self.bend = value.clamp(-BEND_RANGE, BEND_RANGE),
            EventKind::NoteSlide => self.slide = value.clamp(0.0, 1.0),
            EventKind::NotePressure => self.pressure = value.clamp(0.0, 1.0),
            _ => return false,
        }
        true
    }

    /// The filter's shift, octaves.
    pub fn octaves(&self) -> f32 {
        self.slide * SLIDE_OCTAVES
    }

    /// The note's gain from its pressure.
    pub fn gain(&self) -> f32 {
        1.0 + self.pressure * PRESSURE_GAIN
    }
}

/// Whether `kind` is a per-note expression (its number is a note's pitch).
pub fn per_note(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::NoteBend | EventKind::NoteSlide | EventKind::NotePressure
    )
}

/// A VST3 note expression value (0..1) for a per-note event: tuning is ±120 semitones around
/// 0.5 (Steinberg's `kTuningTypeID`), brightness and pressure are as they are.
pub fn vst3_value(kind: EventKind, value: f32) -> f64 {
    match kind {
        EventKind::NoteBend => (0.5 + value as f64 / 240.0).clamp(0.0, 1.0),
        _ => (value as f64).clamp(0.0, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expression_takes_only_its_own_kinds() {
        let mut x = Expr::REST;
        assert!(x.set(EventKind::NoteBend, 60.0));
        assert_eq!(x.bend, BEND_RANGE);
        assert!(x.set(EventKind::NoteSlide, 0.5));
        assert!(x.set(EventKind::NotePressure, 2.0));
        assert!(!x.set(EventKind::Bend, 0.3));
        assert_eq!(x.octaves(), 1.5);
        assert_eq!(x.gain(), 1.0 + PRESSURE_GAIN);
        assert!(per_note(EventKind::NoteSlide) && !per_note(EventKind::Pressure));
        assert_eq!(vst3_value(EventKind::NoteBend, 0.0), 0.5);
        assert_eq!(vst3_value(EventKind::NoteBend, 12.0), 0.55);
        assert_eq!(vst3_value(EventKind::NotePressure, 0.25), 0.25);
    }
}
