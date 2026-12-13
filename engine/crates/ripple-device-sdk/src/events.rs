//! What reaches a device besides its sound: notes and controllers ([`NoteEvent`]), where the
//! block is on the beat for MIDI effects ([`FxClock`]), and samples ([`Sample`]).

/// How far a note's own pitch bend (MPE) reaches, semitones either way.
pub const NOTE_BEND_RANGE: f32 = 48.0;

/// What a [`NoteEvent`] is: a note, or a MIDI controller moving.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventKind {
    #[default]
    Note,
    /// A control change: `pitch` is the controller number (0..128), `velocity` its value 0..1
    /// (the MIDI value over 127).
    Cc,
    /// Pitch bend: `velocity` is -1..1, full down to full up (0 the centre).
    Bend,
    /// Channel pressure (aftertouch): `velocity` 0..1.
    Pressure,
    /// A note's own pitch bend (MPE, [`mpe`]): `pitch` is the note, `velocity` semitones
    /// (±[`NOTE_BEND_RANGE`]).
    NoteBend,
    /// A note's own slide (MPE's timbre): `pitch` is the note, `velocity` 0..1.
    NoteSlide,
    /// A note's own pressure (polyphonic aftertouch): `pitch` is the note, `velocity` 0..1.
    NotePressure,
}

impl EventKind {
    /// Its number across the engine's boundaries (wasm, the desktop's messages): 0 a CC, 1 pitch
    /// bend, 2 channel pressure, 3 a note's bend, 4 its slide, 5 its pressure.
    pub fn from_code(code: u32) -> Option<EventKind> {
        match code {
            0 => Some(EventKind::Cc),
            1 => Some(EventKind::Bend),
            2 => Some(EventKind::Pressure),
            3 => Some(EventKind::NoteBend),
            4 => Some(EventKind::NoteSlide),
            5 => Some(EventKind::NotePressure),
            _ => None,
        }
    }

    /// A value brought into the kind's range.
    pub fn clamp(self, value: f32) -> f32 {
        match self {
            EventKind::Bend => value.clamp(-1.0, 1.0),
            EventKind::NoteBend => value.clamp(-NOTE_BEND_RANGE, NOTE_BEND_RANGE),
            _ => value.clamp(0.0, 1.0),
        }
    }
}

/// A note starting or ending inside a block, or a controller moving (`kind`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteEvent {
    /// The frame inside the block.
    pub at: u32,
    /// A note-on (false for a note-off and for every controller).
    pub on: bool,
    /// The note, or the controller number of a CC.
    pub pitch: u8,
    /// A note's velocity 0..1, or the controller's value (see [`EventKind`]).
    pub velocity: f32,
    pub kind: EventKind,
    /// The MPE channel a note (or its own expression) was played on, plus one; 0 for none
    /// (every note of a clip). A note is (channel, pitch): two fingers on one pitch on two
    /// channels sound, bend and end apart (M21 referee bug 3).
    pub channel: u8,
}

impl NoteEvent {
    pub fn note(at: u32, on: bool, pitch: u8, velocity: f32) -> Self {
        Self {
            at,
            on,
            pitch,
            velocity,
            kind: EventKind::Note,
            channel: 0,
        }
    }

    pub fn control(at: u32, kind: EventKind, number: u8, value: f32) -> Self {
        Self {
            at,
            on: false,
            pitch: number,
            velocity: value,
            kind,
            channel: 0,
        }
    }

    /// The same event, played on MPE channel `channel` (plus one; 0: none).
    pub fn on_channel(self, channel: u8) -> Self {
        Self { channel, ..self }
    }

    pub fn is_note(&self) -> bool {
        self.kind == EventKind::Note
    }
}

/// Where the block is on the beat, for the arpeggiator and Note Length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxClock {
    /// The engine's clock at the block's first frame (frames made since it started: it runs on
    /// while the transport is stopped).
    pub clock: u64,
    /// Quarter notes at the block's first frame: the song's beat while rolling, else a beat
    /// that runs with the clock.
    pub quarters: f64,
    /// Frames a quarter note.
    pub beat: f64,
    pub rolling: bool,
    pub frames: usize,
}

/// Audio held in memory, planar stereo at [`crate::STANDARD_RATE`].
#[derive(Debug, Default)]
pub struct Sample {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Sample {
    /// A stereo sample; a mono source is given as the same data for both sides.
    pub fn new(left: Vec<f32>, right: Vec<f32>) -> Self {
        assert_eq!(
            left.len(),
            right.len(),
            "both channels must be the same length"
        );
        Self { left, right }
    }

    pub fn frames(&self) -> u64 {
        self.left.len() as u64
    }
}
