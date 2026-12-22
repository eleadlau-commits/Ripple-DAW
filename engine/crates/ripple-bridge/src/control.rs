//! What a native UI needs from the engine side for controllers and sync (N6 surfaces): the
//! messages a MIDI controller sends (for MIDI mapping and control surfaces), which of them a
//! mapping takes (so they aren't also played), MIDI out (a grid controller's lights), MIDI clock
//! out and Ableton Link (ripple-native `sync`, `link`, `clock`).
//!
//! The [`crate::EngineBridge`] methods that carry these have defaults that do nothing, so a
//! bridge without them (the browser's, today) simply has no controllers or Link.
//!
//! MIDI input itself (opening the devices, the notes to tracks) is [`crate::midi_in`]'s: a UI
//! offers each [`crate::MidiIn`] it takes to its controllers as a [`ControlMsg`]
//! ([`ControlMsg::of_midi`]) before recording it, as the page's midi-input.js offers each
//! message to `onMessage`. [`crate::EngineBridge::take_controls`] carries messages that come
//! another way (tests, a bridge with no MIDI input of its own).

/// What kind of controller message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ControlKind {
    /// A control change (`number` the controller).
    Cc,
    /// A note (`number` its pitch; `value` 0 is a release).
    Note,
    /// Pitch bend (`number` 0; `value` -1..1).
    Bend,
}

impl ControlKind {
    /// The song's name for it (`room.midiMap[].type`).
    pub fn name(self) -> &'static str {
        match self {
            ControlKind::Cc => "cc",
            ControlKind::Note => "note",
            ControlKind::Bend => "bend",
        }
    }
    pub fn of_name(s: &str) -> Option<ControlKind> {
        Some(match s {
            "cc" => ControlKind::Cc,
            "note" => ControlKind::Note,
            "bend" => ControlKind::Bend,
            _ => return None,
        })
    }
}

/// One message from a controller, as the page's midi.js hands them to midimap.js: `value`
/// 0..1 (a bend's -1..1), `channel` 0..15, `device` the input's name when known.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlMsg {
    pub kind: ControlKind,
    pub channel: u8,
    pub number: u8,
    pub value: f64,
    pub device: Option<String>,
}

impl ControlMsg {
    /// A CC at `raw` (0..127).
    pub fn cc(channel: u8, number: u8, raw: u8) -> ControlMsg {
        ControlMsg {
            kind: ControlKind::Cc,
            channel,
            number,
            value: raw.min(127) as f64 / 127.0,
            device: None,
        }
    }
    /// A note pressed at `velocity` (0: released).
    pub fn note(channel: u8, pitch: u8, velocity: u8) -> ControlMsg {
        ControlMsg {
            kind: ControlKind::Note,
            channel,
            number: pitch,
            value: velocity.min(127) as f64 / 127.0,
            device: None,
        }
    }
    /// A message from a MIDI input as the controllers see it (midi-input.js `message`): a
    /// note (its velocity 0..1), a CC (0..1) or pitch bend (-1..1); None for channel pressure
    /// and a note's own expression, which only recording takes.
    pub fn of_midi(m: &crate::MidiIn) -> Option<ControlMsg> {
        let (kind, number, value) = match m.kind {
            crate::MidiInKind::Note { pitch, velocity } => {
                (ControlKind::Note, pitch, velocity.min(127) as f64 / 127.0)
            }
            crate::MidiInKind::Control {
                kind: 0,
                number,
                value,
            } => (ControlKind::Cc, number, value.clamp(0.0, 1.0) as f64),
            crate::MidiInKind::Control { kind: 1, value, .. } => {
                (ControlKind::Bend, 0, value.clamp(-1.0, 1.0) as f64)
            }
            crate::MidiInKind::Control { .. } => return None,
        };
        Some(ControlMsg {
            kind,
            channel: m.channel.min(15),
            number,
            value,
            device: Some(m.device.clone()),
        })
    }
    /// From `device`.
    pub fn from(mut self, device: &str) -> ControlMsg {
        self.device = Some(device.to_string());
        self
    }
}

/// A message a mapping takes (the desktop's MIDI path swallows it instead of playing it):
/// `channel` -1 for any, `device` None for any.
#[derive(Clone, Debug, PartialEq)]
pub struct Mapped {
    pub kind: ControlKind,
    pub channel: i8,
    pub number: u8,
    pub device: Option<String>,
}

/// The sync settings the UI chose (the page's sync.js state as it sends it): Link on, its
/// quantum, Start Stop Sync, Arrangement Sync, Follow Only, MIDI clock out and its delay.
#[derive(Clone, Debug, PartialEq)]
pub struct SyncSettings {
    pub link: bool,
    pub quantum: f64,
    pub start_stop: bool,
    pub arrange: bool,
    pub follow_only: bool,
    /// MIDI clock to every MIDI output.
    pub clock_out: bool,
    /// The clock's sync delay, ms (-500..500).
    pub clock_delay_ms: f64,
}

impl Default for SyncSettings {
    fn default() -> Self {
        SyncSettings {
            link: false,
            quantum: 4.0,
            start_stop: true,
            arrange: false,
            follow_only: false,
            clock_out: false,
            clock_delay_ms: 0.0,
        }
    }
}

/// What the sync side says now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SyncState {
    /// Link is on (its thread runs).
    pub link: bool,
    /// The other Link apps in the session.
    pub peers: usize,
    /// The session's tempo.
    pub bpm: f64,
    /// Why Link couldn't run, if it couldn't.
    pub error: Option<String>,
    /// The MIDI outputs found (clock out goes to every one).
    pub outputs: Vec<String>,
    /// MIDI clock is going out.
    pub clock: bool,
}

/// Link's news (ripple-native link.rs `take_events`): the session's tempo, its transport, and
/// (Arrangement Sync) the arrangement's beat to play from.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkEvent {
    Tempo(f64),
    Playing(bool),
    /// Quarter notes from bar one.
    Locate(f64),
}

impl LinkEvent {
    /// The events in one of link.rs's `{ type: 'link', bpm?, playing?, locate? }` (a locate
    /// first: it comes before the start it goes with).
    pub fn of_json(v: &serde_json::Value) -> Vec<LinkEvent> {
        let mut out = Vec::new();
        if let Some(b) = v["bpm"].as_f64().filter(|b| *b > 0.0) {
            out.push(LinkEvent::Tempo(b));
        }
        if let Some(l) = v["locate"].as_f64() {
            out.push(LinkEvent::Locate(l));
        }
        if let Some(p) = v["playing"].as_bool() {
            out.push(LinkEvent::Playing(p));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn link_news_reads_in_order() {
        let v = json!({ "type": "link", "bpm": 128.0, "playing": true, "locate": 16.0 });
        assert_eq!(
            LinkEvent::of_json(&v),
            vec![
                LinkEvent::Tempo(128.0),
                LinkEvent::Locate(16.0),
                LinkEvent::Playing(true)
            ]
        );
        assert!(LinkEvent::of_json(&json!({ "type": "link" })).is_empty());
    }

    #[test]
    fn messages_read_as_the_page_reads_them() {
        let m = ControlMsg::cc(0, 7, 127).from("nanoKONTROL");
        assert_eq!(m.value, 1.0);
        assert_eq!(m.device.as_deref(), Some("nanoKONTROL"));
        assert_eq!(ControlMsg::note(1, 60, 0).value, 0.0);
        assert_eq!(ControlKind::of_name("bend"), Some(ControlKind::Bend));
        assert_eq!(ControlKind::Cc.name(), "cc");
    }

    #[test]
    fn midi_input_reaches_the_controllers_as_the_page_offers_it() {
        use crate::{MidiIn, MidiInKind};
        let m = |kind| MidiIn {
            device: "Launchpad X".into(),
            channel: 2,
            kind,
            t: 0.0,
            wall: 0.0,
        };
        let note = ControlMsg::of_midi(&m(MidiInKind::Note {
            pitch: 81,
            velocity: 127,
        }))
        .unwrap();
        assert_eq!(note, ControlMsg::note(2, 81, 127).from("Launchpad X"));
        let cc = ControlMsg::of_midi(&m(MidiInKind::Control {
            kind: 0,
            number: 21,
            value: 1.0,
        }))
        .unwrap();
        assert_eq!((cc.kind, cc.number, cc.value), (ControlKind::Cc, 21, 1.0));
        let bend = ControlMsg::of_midi(&m(MidiInKind::Control {
            kind: 1,
            number: 0,
            value: -0.5,
        }))
        .unwrap();
        assert_eq!((bend.kind, bend.value), (ControlKind::Bend, -0.5));
        for kind in 2..6 {
            assert!(ControlMsg::of_midi(&m(MidiInKind::Control {
                kind,
                number: 60,
                value: 0.5,
            }))
            .is_none());
        }
    }
}
