//! MIDI input for a native UI (N6): the USB class-compliant keyboards and pads the desktop
//! opens itself (ripple-native's [`MidiInputs`], WinMM through `midir`, as ripple-desktop opens
//! them for the page), played straight into the engine on their frames for the armed
//! instrument tracks ([`crate::EngineBridge::set_midi_targets`]), and handed to the UI as
//! [`MidiIn`] events to record ([`crate::EngineBridge::take_midi`]).
//!
//! Off Windows there is no native MIDI: the inputs list none, but [`NativeMidi::feed`] plays a
//! message through the very same path a port's callback takes (the simulated keyboard of the
//! tests, ripple-native's `tests/sim_midi.rs`).

use crate::{MidiClock, MidiIn, MidiInKind, MidiPorts};
use ripple_engine::EventKind;
use ripple_native::audio::{self, Shared};
use ripple_native::midi::{MidiInputs, StampMap};
use ripple_native::Backend;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The events played since the UI last took them (bounded: a UI that never takes them loses
/// the oldest).
type Events = Arc<Mutex<Vec<MidiIn>>>;

/// Events kept at most between two takes.
const KEEP: usize = 8192;

/// The clock messages heard since the UI last took them (bounded as [`Events`]).
type Clocks = Arc<Mutex<Vec<MidiClock>>>;

/// A controller's kind as [`MidiInKind::Control`] numbers it (the page's: 0 a CC, 1 pitch
/// bend, 2 channel pressure; a note's own 3 bend, 4 slide, 5 pressure).
pub fn control_code(kind: EventKind) -> u8 {
    match kind {
        EventKind::Bend => 1,
        EventKind::Pressure => 2,
        EventKind::NoteBend => 3,
        EventKind::NoteSlide => 4,
        EventKind::NotePressure => 5,
        _ => 0,
    }
}

fn push(events: &Events, e: MidiIn) {
    if let Ok(mut v) = events.lock() {
        if v.len() >= KEEP {
            v.drain(..KEEP / 4);
        }
        v.push(e);
    }
}

/// Seconds on the steady clock MIDI is stamped against.
pub fn wall_seconds() -> f64 {
    audio::now_ns() as f64 / 1e9
}

/// The desktop's MIDI inputs, played into the engine and written down for the UI.
pub struct NativeMidi {
    inputs: MidiInputs,
    events: Events,
    clocks: Clocks,
    mapped: Arc<ripple_native::midi::Mapped>,
    /// Each fed device's timestamps ([`NativeMidi::feed`]).
    stamps: HashMap<String, StampMap>,
    /// The outputs there are, as last looked for.
    outputs: Vec<String>,
    error: Option<String>,
    last_refresh: Option<std::time::Instant>,
}

impl NativeMidi {
    /// The inputs on `backend`'s live-note queue (once: None if it was taken), timed against
    /// `clock` (the audio callbacks').
    pub fn start(backend: &mut Backend, clock: Arc<Shared>) -> Option<NativeMidi> {
        let live = backend.live_input()?;
        let events: Events = Default::default();
        let clocks: Clocks = Default::default();
        let mapped = backend.midi_mapped();
        let status = backend.engine_status();
        let beat_clock = clock.clone();
        let (notes, controls) = (events.clone(), events.clone());
        let inputs = MidiInputs::new(
            live,
            backend.midi_targets(),
            backend.midi_mapped(),
            clock,
            Box::new(move |device, channel, pitch, velocity, t| {
                push(
                    &notes,
                    MidiIn {
                        device: device.to_string(),
                        channel,
                        kind: MidiInKind::Note { pitch, velocity },
                        t,
                        wall: wall_seconds(),
                    },
                );
            }),
            Box::new(move |device, channel, kind, number, value| {
                push(
                    &controls,
                    MidiIn {
                        device: device.to_string(),
                        channel,
                        kind: MidiInKind::Control {
                            kind: control_code(kind),
                            number,
                            value,
                        },
                        t: f64::NAN,
                        wall: wall_seconds(),
                    },
                );
            }),
        );
        // MIDI clock in (N7e): written down with the beat the engine was heard on at its
        // stamp while it rolls, as the desktop app hands it to the page.
        let heard = clocks.clone();
        inputs.on_clock(Box::new(move |device, data, t| {
            let beat = beat_clock.clock.read().and_then(|point| {
                let late = beat_clock
                    .out_latency_ns
                    .load(std::sync::atomic::Ordering::Relaxed) as i64;
                let (rolling, beat) = ripple_native::clock::beat_now(&status, &point, t, late);
                rolling.then_some(beat)
            });
            if let Ok(mut v) = heard.lock() {
                if v.len() >= KEEP {
                    v.drain(..KEEP / 4);
                }
                v.push(MidiClock {
                    device: device.to_string(),
                    data: data.to_vec(),
                    t: t as f64 / 1e9,
                    beat,
                });
            }
        }));
        let mut m = NativeMidi {
            inputs,
            events,
            clocks,
            mapped,
            stamps: HashMap::new(),
            outputs: Vec::new(),
            error: None,
            last_refresh: None,
        };
        m.refresh();
        Some(m)
    }

    /// Opens the inputs there are (again when one was plugged in or out) and lists the
    /// outputs. Cheap enough now and then; [`NativeMidi::poll`] calls it every few seconds.
    pub fn refresh(&mut self) {
        self.last_refresh = Some(std::time::Instant::now());
        self.error = self.inputs.refresh().err();
        self.outputs = ripple_native::midi::output_names().unwrap_or_default();
    }

    /// Every UI frame: looks for keyboards plugged in or out every few seconds.
    pub fn poll(&mut self) {
        if self
            .last_refresh
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(3))
        {
            self.refresh();
        }
    }

    /// The events played since the last call.
    pub fn take(&mut self) -> Vec<MidiIn> {
        self.events
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }

    /// The clock messages heard since the last call.
    pub fn take_clock(&mut self) -> Vec<MidiClock> {
        self.clocks
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }

    /// MPE input on or off for every input (a controller that configured itself stays MPE).
    pub fn set_mpe(&mut self, on: bool) {
        self.mapped
            .mpe
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether an input plays MPE: the setting, or a controller that configured itself.
    pub fn mpe(&self) -> bool {
        self.inputs.mpe()
    }

    /// The ports there are.
    pub fn ports(&self) -> MidiPorts {
        MidiPorts {
            inputs: self.inputs.inputs().to_vec(),
            off: self.inputs.off().to_vec(),
            outputs: self.outputs.clone(),
            error: self.error.clone(),
        }
    }

    /// Switches the inputs named in `off` off (and every other on).
    pub fn set_off(&mut self, off: Vec<String>) {
        self.inputs.set_off(off);
        self.refresh();
    }

    /// Plays one MIDI message as if the input named `device` had just sent it (what a port's
    /// callback does with it): the simulated keyboard.
    pub fn feed(&mut self, device: &str, msg: &[u8]) {
        let now = audio::now_ns();
        let map = self.stamps.entry(device.to_string()).or_default();
        self.inputs.feed(device, map, now / 1000, now, msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controllers_are_numbered_as_the_page_numbers_them() {
        assert_eq!(control_code(EventKind::Cc), 0);
        assert_eq!(control_code(EventKind::Bend), 1);
        assert_eq!(control_code(EventKind::Pressure), 2);
        assert_eq!(control_code(EventKind::NoteBend), 3);
        assert_eq!(control_code(EventKind::NoteSlide), 4);
        assert_eq!(control_code(EventKind::NotePressure), 5);
    }

    #[test]
    fn events_kept_are_bounded() {
        let e: Events = Default::default();
        for i in 0..KEEP + 10 {
            push(
                &e,
                MidiIn {
                    device: "k".into(),
                    channel: 0,
                    kind: MidiInKind::Note {
                        pitch: (i % 128) as u8,
                        velocity: 1,
                    },
                    t: 0.0,
                    wall: 0.0,
                },
            );
        }
        assert!(e.lock().unwrap().len() <= KEEP);
    }
}
