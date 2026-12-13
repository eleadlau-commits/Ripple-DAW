//! The page's `route` message (core/lite.js routeOf): a track's Audio From, MIDI From and To,
//! crossfader side and its sidechains' sources, as engine commands. Only the parts given
//! change, so a return can send just its crossfader side.

use ripple_engine::{Command, Side, Tap};
use serde::Deserialize;

#[derive(Debug, Deserialize, Default, Clone, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Route {
    pub track: usize,
    /// The lane it records and monitors (a track, `RETURN_LANE + r`, `MASTER_TRACK`), -1 none.
    pub from: Option<i64>,
    /// 0 pre FX, 1 post FX, 2 post mixer.
    pub tap: Option<u32>,
    /// W1: with `from` a track, the extra output of its instrument plug-in it hears (0: outs
    /// 3-4), -1 the track itself. Sent with `from` (absent then: the track itself).
    pub out: Option<i64>,
    pub midi_from: Option<i64>,
    pub midi_to: Option<i64>,
    /// 0 none, 1 A, 2 B.
    pub side: Option<u32>,
    /// Each of its sidechains' sources (up to `routing::SIDECHAINS` × `KEY_SOURCES`), -1 for
    /// none; its compressors and gates name the one they hear in their numbers.
    pub keys: Option<Vec<Vec<i64>>>,
    /// Where each sidechain listens: 0 pre FX, 1 post FX, 2 post mixer (the default).
    pub key_taps: Vec<u32>,
}

fn lane(v: i64) -> Option<usize> {
    usize::try_from(v).ok()
}

impl Route {
    /// The engine commands it stands for.
    pub fn commands(&self) -> Vec<Command> {
        let track = self.track;
        let mut out = Vec::new();
        if let Some(from) = self.from {
            let tap = Tap::from_code(self.tap.unwrap_or(2));
            out.push(Command::SetAudioFrom {
                track,
                from: lane(from).map(|l| (l, tap)),
            });
            out.push(Command::SetPluginOut {
                track,
                out: self.out.and_then(|k| usize::try_from(k).ok()),
            });
        }
        if let Some(from) = self.midi_from {
            out.push(Command::SetMidiFrom {
                track,
                from: lane(from),
            });
        }
        if let Some(to) = self.midi_to {
            out.push(Command::SetMidiTo {
                track,
                to: lane(to),
            });
        }
        if let Some(side) = self.side {
            let side = match side {
                1 => Some(Side::A),
                2 => Some(Side::B),
                _ => None,
            };
            out.push(Command::SetCrossfade { track, side });
        }
        let keys = self.keys.iter().flatten();
        for (key, list) in keys.take(ripple_engine::routing::SIDECHAINS).enumerate() {
            let tap = Tap::from_code(self.key_taps.get(key).copied().unwrap_or(2));
            for index in 0..ripple_engine::routing::KEY_SOURCES {
                out.push(Command::SetSidechainSource {
                    track,
                    key,
                    index,
                    source: list.get(index).copied().and_then(lane),
                    tap,
                });
            }
        }
        out
    }
}

/// The punch locators from the page (frames, below 0 off).
pub fn punch(start: f64, end: f64) -> Command {
    let at = |v: f64| (v >= 0.0).then_some(v as u64);
    Command::SetPunch {
        start: at(start),
        end: at(end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_message_becomes_its_commands() {
        let r: Route = serde_json::from_str(
            r#"{"track":3,"from":65535,"tap":1,"midiFrom":-1,"midiTo":2,"side":1,"keys":[[0,1,-1],[-1,-1,-1]],"keyTaps":[1]}"#,
        )
        .unwrap();
        let c = r.commands();
        assert!(matches!(
            c[0],
            Command::SetAudioFrom {
                track: 3,
                from: Some((ripple_engine::MASTER_TRACK, Tap::PostFx))
            }
        ));
        assert!(matches!(c[1], Command::SetPluginOut { out: None, .. }));
        let c = &c[1..];
        assert!(matches!(c[1], Command::SetMidiFrom { from: None, .. }));
        assert!(matches!(c[2], Command::SetMidiTo { to: Some(2), .. }));
        assert!(matches!(
            c[3],
            Command::SetCrossfade {
                side: Some(Side::A),
                ..
            }
        ));
        assert!(matches!(
            c[5],
            Command::SetSidechainSource {
                key: 0,
                index: 1,
                source: Some(1),
                tap: Tap::PostFx,
                ..
            }
        ));
        assert!(matches!(
            c[8],
            Command::SetSidechainSource {
                key: 1,
                index: 1,
                source: None,
                tap: Tap::PostMixer,
                ..
            }
        ));
        assert_eq!(c.len(), 10);
        // An instrument's outs 3-4 on track 0 (W1).
        let r: Route = serde_json::from_str(r#"{"track":2,"from":0,"tap":2,"out":0}"#).unwrap();
        let c = r.commands();
        assert!(matches!(
            c[1],
            Command::SetPluginOut {
                track: 2,
                out: Some(0)
            }
        ));
        // A return's crossfader side alone.
        let r: Route = serde_json::from_str(r#"{"track":4096,"side":2}"#).unwrap();
        assert_eq!(r.commands().len(), 1);
        assert!(matches!(
            punch(-1.0, 480.0),
            Command::SetPunch {
                start: None,
                end: Some(480)
            }
        ));
    }
}
