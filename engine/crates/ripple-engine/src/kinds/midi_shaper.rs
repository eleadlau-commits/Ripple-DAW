//! MIDI Shaper: a MIDI effect that draws a shape over time and sends it on, as Live 12's MIDI
//! modulator of that name. Its breakpoints, rate (Hz or synced), amount, phase and smoothing are
//! the Shaper modulator's ([`crate::modulators`]); what is new is that it sits among a track's
//! MIDI effects and can follow the notes: Free runs on its own (synced to the song while it
//! plays), Retrigger starts the shape again at each note, One Shot plays it once per note and
//! holds its end. Its value drives its mappings exactly as a modulator's does (any device
//! parameter on the track, a plug-in's parameters), and can also go to the instrument as a MIDI
//! control change (a CC number, or none). The notes pass through untouched.
//!
//! Sources: the behaviour follows the "MIDI Shaper" section of Ableton's public Live 12 manual
//! (no code); the curve is a piecewise-linear breakpoint envelope ([`shape_at`]).

use ripple_device_sdk::{Check, Field, Manifest, Saved};
use crate::chain::{clean, KindInfo, Role, Unit};
use crate::effects::synced_phase;
use crate::instrument::InstrumentInfo;
use crate::midifx::FxClock;
use crate::modulators::{shape_at, smoothing_at, ShaperSettings, SHAPER_N};
use crate::{EventKind, NoteEvent};

/// Its code: saved by the page in songs (`core/devices/midi-shaper.js` has the same). Never
/// change it.
pub const CODE: u16 = 38;
pub const FLOATS: usize = MIDI_SHAPER_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiShaper.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 38,
    key: "midiShaper",
    name: "MIDI Shaper",
    role: crate::chain::Role::Midi,
    about: "A MIDI effect that draws a shape over time and uses it to move other controls. It runs free, starts again with each note, or plays once per note. Map it to any parameter on the track, or send it to the instrument as a MIDI CC. The notes pass through.",
    fields: &[
        Field::flag("on", "On", false),
        Field::flag("sync", "Sync", true).saved(Saved::Truthy),
        Field::log("rate", "Rate", 0.01, 40.0, 1.0, "Hz")
            .param("MIDI Shaper rate"),
        Field::linear("beats", "Beats", 0.0625, 64.0, 4.0, ""),
        Field::linear("amount", "Amount", 0.0, 1.0, 1.0, "%")
            .param("MIDI Shaper amount"),
        Field::linear("offset", "Phase", 0.0, 1.0, 0.0, "%")
            .param("MIDI Shaper phase"),
        Field::linear("count", "Count", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("smooth", "Smooth", 0.0, 1.0, 0.0, ""),
        Field::choice("trigger", "Trigger", &["free", "retrigger", "oneShot"], 1),
        Field::int("cc", "Cc", 0.0, 127.0, 0.0),
    ],
    check: Check {
        card: "midi-shaper",
        heard: &[],
    },
    // No round trip: the page's `floats` puts the drawn points (the shaper's numbers past
    // `smooth`) between these fields and the last ones, so the layout is not the struct's order.
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiShaper", FLOATS, Role::Midi, |m| {
    Box::new(MidiShaperUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)
.modulator()];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// The Shaper's numbers, then the trigger and the CC number.
pub const MIDI_SHAPER_FLOATS: usize = SHAPER_N + 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Trigger {
    /// Runs on its own (on the song's beat when synced and playing).
    #[default]
    Free,
    /// Starts again at each note.
    Retrigger,
    /// Plays once per note and holds its end.
    OneShot,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MidiShaperSettings {
    pub shape: ShaperSettings,
    pub trigger: Trigger,
    /// The control change it sends (1..=127), or 0: none.
    pub cc: u8,
}

impl Default for MidiShaperSettings {
    fn default() -> Self {
        Self {
            shape: ShaperSettings {
                on: true,
                ..ShaperSettings::default()
            },
            trigger: Trigger::Free,
            cc: 0,
        }
    }
}

impl MidiShaperSettings {
    pub fn to_floats(&self) -> [f32; MIDI_SHAPER_FLOATS] {
        let mut v = [0.0; MIDI_SHAPER_FLOATS];
        v[..SHAPER_N].copy_from_slice(&self.shape.to_floats());
        v[SHAPER_N] = self.trigger as u32 as f32;
        v[SHAPER_N + 1] = self.cc as f32;
        v
    }

    pub fn from_floats(v: &[f32]) -> Option<Self> {
        let shape = ShaperSettings::from_floats(v)?;
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Some(Self {
            shape,
            trigger: match at(SHAPER_N).round() as i32 {
                1 => Trigger::Retrigger,
                2 => Trigger::OneShot,
                _ => Trigger::Free,
            },
            cc: at(SHAPER_N + 1).round().clamp(0.0, 127.0) as u8,
        })
    }
}

/// How far along a cycle one frame moves it: `hz` free, or one cycle in `beats` quarters of
/// `beat` frames when synced.
pub fn cycle_step(sync: bool, hz: f32, beats: f32, beat: f64) -> f64 {
    cycle_step_at(sync, hz, beats, beat, crate::SAMPLE_RATE as f64)
}

/// [`cycle_step`] at sample rate `fs`.
pub fn cycle_step_at(sync: bool, hz: f32, beats: f32, beat: f64, fs: f64) -> f64 {
    if sync {
        1.0 / (beats.max(1.0 / 64.0) as f64 * beat.max(1.0))
    } else {
        hz.max(0.0) as f64 / fs
    }
}

/// The value a shape gives at `phase` (0..1, `offset` added) for an `amount`: around 0.5.
pub fn shaper_value(s: &ShaperSettings, phase: f64) -> f32 {
    let p = ((phase + s.offset as f64).rem_euclid(1.0)) as f32;
    let y = shape_at(&s.points[..s.count], p);
    (0.5 + s.amount * (y - 0.5)).clamp(0.0, 1.0)
}

#[derive(Debug, Clone)]
pub struct MidiShaperUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: MidiShaperSettings,
    /// Where in its cycle it is (a one-shot past 1 has finished).
    phase: f64,
    value: f32,
    /// The last CC value sent (none yet: 255).
    sent: u8,
}

impl Default for MidiShaperUnit {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: MidiShaperSettings::default(),
            phase: 0.0,
            value: 0.5,
            sent: 255,
        }
    }
}

impl MidiShaperUnit {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    /// Moves on by one block of `clock.frames`, restarting at the notes in `events`.
    fn step(&mut self, events: &[NoteEvent], clock: &FxClock) {
        let s = self.s;
        let n = clock.frames;
        let step = cycle_step_at(s.shape.sync, s.shape.hz, s.shape.beats, clock.beat, self.fs as f64);
        let last_on = events
            .iter()
            .filter(|e| e.on && e.kind == EventKind::Note)
            .map(|e| e.at as usize)
            .next_back();
        match (s.trigger, last_on) {
            (Trigger::Free, _) => {
                self.phase = if s.shape.sync && clock.rolling {
                    synced_phase(clock.quarters + n as f64 / clock.beat.max(1.0), s.shape.beats)
                } else {
                    (self.phase + step * n as f64).rem_euclid(1.0)
                };
            }
            (_, Some(at)) => self.phase = step * (n - at.min(n)) as f64,
            (Trigger::Retrigger, None) => self.phase = (self.phase + step * n as f64).rem_euclid(1.0),
            (Trigger::OneShot, None) => self.phase = (self.phase + step * n as f64).min(1.0),
        }
        if s.trigger == Trigger::Retrigger {
            self.phase = self.phase.rem_euclid(1.0);
        }
        // A one-shot holds its last point.
        let p = if s.trigger == Trigger::OneShot && self.phase >= 1.0 {
            1.0 - 1e-6
        } else {
            self.phase.min(1.0)
        };
        let target = shaper_value(&s.shape, p);
        self.value += (target - self.value) * smoothing_at(500.0 * s.shape.smooth, n, self.fs);
    }
}

impl Unit for MidiShaperUnit {
    fn set(&mut self, v: &[f32]) {
        let was = self.s.trigger;
        if let Some(s) = MidiShaperSettings::from_floats(&clean::<FLOATS>(v)) {
            self.s = s;
        }
        if self.s.trigger == Trigger::OneShot && was != Trigger::OneShot {
            // A one-shot waits for a note.
            self.phase = 1.0;
        }
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        _spare: &mut Vec<NoteEvent>,
        _scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        self.step(events, clock);
        if self.s.cc > 0 {
            let v = (self.value * 127.0).round() as u8;
            if v != self.sent && events.len() < events.capacity() {
                self.sent = v;
                events.insert(
                    0,
                    NoteEvent {
                        at: 0,
                        on: false,
                        pitch: self.s.cc,
                        velocity: v as f32 / 127.0,
                        kind: EventKind::Cc,
                        channel: 0,
                    },
                );
            }
        }
    }
    fn midi_active(&self) -> bool {
        self.s.shape.on
    }
    fn midi_busy(&self) -> bool {
        self.s.shape.on && !(self.s.trigger == Trigger::OneShot && self.phase >= 1.0)
    }
    fn midi_reset(&mut self) {
        if self.s.trigger == Trigger::OneShot {
            self.phase = 1.0;
        }
    }
    fn modulation(&self) -> Option<f32> {
        self.s.shape.on.then_some(self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(frames: usize) -> FxClock {
        FxClock {
            clock: 0,
            quarters: 0.0,
            beat: 24_000.0,
            rolling: false,
            frames,
        }
    }

    fn ramp(trigger: Trigger) -> MidiShaperUnit {
        let mut shape = ShaperSettings {
            on: true,
            sync: true,
            beats: 1.0,
            count: 2,
            ..ShaperSettings::default()
        };
        shape.points[0] = (0.0, 0.0);
        shape.points[1] = (1.0, 1.0);
        let mut u = MidiShaperUnit::default();
        u.set(
            &MidiShaperSettings {
                shape,
                trigger,
                cc: 0,
            }
            .to_floats(),
        );
        u
    }

    fn run(u: &mut MidiShaperUnit, notes: &[(u32, bool)], frames: usize) -> Vec<NoteEvent> {
        let mut ev = Vec::with_capacity(64);
        for &(at, on) in notes {
            ev.push(NoteEvent::note(at, on, 60, 0.8));
        }
        let mut spare = Vec::with_capacity(64);
        let mut scratch = [NoteEvent::note(0, false, 0, 0.0); 64];
        u.midi(&mut ev, &mut spare, &mut scratch, &clock(frames));
        ev
    }

    #[test]
    fn settings_round_trip() {
        let s = MidiShaperSettings {
            trigger: Trigger::OneShot,
            cc: 74,
            ..Default::default()
        };
        assert_eq!(MidiShaperSettings::from_floats(&s.to_floats()), Some(s));
        assert!(MidiShaperSettings::from_floats(&[0.0; 3]).is_none());
        assert!((cycle_step(true, 1.0, 1.0, 24_000.0) - 1.0 / 24_000.0).abs() < 1e-12);
    }

    #[test]
    fn free_runs_and_notes_pass_through() {
        let mut u = ramp(Trigger::Free);
        let ev = run(&mut u, &[(5, true)], 12_000);
        assert_eq!(ev.len(), 1);
        assert!((u.modulation().unwrap() - 0.5).abs() < 0.01);
        run(&mut u, &[], 6000);
        assert!((u.modulation().unwrap() - 0.75).abs() < 0.01);
        assert!(u.midi_busy());
    }

    #[test]
    fn retrigger_and_one_shot_follow_the_notes() {
        let mut u = ramp(Trigger::Retrigger);
        run(&mut u, &[], 18_000);
        assert!(u.modulation().unwrap() > 0.7);
        // A note at frame 100 of a 128 block: 28 frames in.
        run(&mut u, &[(100, true)], 128);
        assert!(u.modulation().unwrap() < 0.01);
        let mut u = ramp(Trigger::OneShot);
        assert!(!u.midi_busy(), "waits for a note");
        run(&mut u, &[(0, true)], 12_000);
        assert!((u.modulation().unwrap() - 0.5).abs() < 0.01);
        run(&mut u, &[], 24_000);
        // Held at its end.
        assert!(u.modulation().unwrap() > 0.99);
        assert!(!u.midi_busy());
    }

    #[test]
    fn it_sends_a_cc_when_asked() {
        let mut u = ramp(Trigger::Free);
        let mut s = MidiShaperSettings::from_floats(&{
            let mut v = MidiShaperSettings::default().to_floats();
            v[SHAPER_N + 1] = 1.0;
            v
        })
        .unwrap();
        s.shape = u.s.shape;
        u.set(&s.to_floats());
        let ev = run(&mut u, &[(3, true)], 6000);
        assert_eq!(ev.len(), 2);
        assert_eq!((ev[0].kind, ev[0].pitch, ev[0].at), (EventKind::Cc, 1, 0));
        assert!((ev[0].velocity - 0.25).abs() < 0.01);
        // The same value again: nothing new.
        let mut v = u.s.to_floats();
        v[4] = 0.0; // amount 0: holds 0.5
        u.set(&v);
        run(&mut u, &[], 64);
        let ev = run(&mut u, &[], 64);
        assert!(ev.is_empty());
    }
}
