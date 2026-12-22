//! The maths of MIDI mapping (core/lite.js and app/web/lite/midimap.js, ported and tested): a
//! mapping as saved, what its target is, where a controller's value takes a control (takeover
//! modes, relative encoders), the glide, and the names people read.
//!
//! The song's side (adding, changing and removing mappings, setting a value as its knob does)
//! is ripple-song's (`addMapping`, `updateMapping`, `unmapTarget`, `setStaticValue`).

use ripple_bridge::ControlKind;
use ripple_song::json::{Obj, Value};

use crate::automation::env;
use crate::knob;
use crate::mixer::fader;

/// lite.js TAKEOVERS, in order.
pub const TAKEOVERS: [(&str, &str); 3] = [
    ("none", "None"),
    ("pickup", "Pick-up"),
    ("scale", "Value scaling"),
];
/// lite.js ENCODERS, in order.
pub const ENCODERS: [(&str, &str); 4] = [
    ("abs", "Absolute"),
    ("twos", "Relative (2's comp.)"),
    ("sign", "Relative (sign-mag.)"),
    ("offset", "Relative (offset)"),
];
/// lite.js ENCODER_STEP: one encoder step's travel.
pub const ENCODER_STEP: f64 = 1.0 / 128.0;
/// midimap.js GLIDE_S: the glide's time constant.
pub const GLIDE_S: f64 = 0.02;
/// midimap.js SETTLE_MS: a controller resting this long has made its undo step.
pub const SETTLE_S: f64 = 0.5;

/// lite.js TRANSPORT's names.
const TRANSPORT: [(&str, &str); 11] = [
    ("play", "Play"),
    ("stop", "Stop"),
    ("record", "Record"),
    ("loop", "Loop"),
    ("metronome", "Metronome"),
    ("punchin", "Punch-In"),
    ("punchout", "Punch-Out"),
    ("boxup", "Session box up"),
    ("boxdown", "Session box down"),
    ("boxleft", "Session box left"),
    ("boxright", "Session box right"),
];

/// One mapping as saved (lite.js mappingOf, through ripple-song's `midi_map_of`).
#[derive(Clone, Debug, PartialEq)]
pub struct Mapping {
    pub kind: ControlKind,
    /// 0..15, -1 any.
    pub channel: i32,
    pub number: u8,
    pub target: String,
    pub min: f64,
    pub max: f64,
    pub device: Option<String>,
    /// "none", "pickup" or "scale".
    pub takeover: String,
    /// "abs" or a relative encoder's kind.
    pub encoder: String,
}

impl Mapping {
    pub fn of_obj(o: &Obj) -> Option<Mapping> {
        let s = |k: &str| o.get(k).and_then(Value::as_str);
        let n = |k: &str| o.get(k).and_then(Value::as_f64);
        Some(Mapping {
            kind: ControlKind::of_name(s("type")?)?,
            channel: n("channel").unwrap_or(-1.0) as i32,
            number: n("number").unwrap_or(0.0).clamp(0.0, 127.0) as u8,
            target: s("target")?.to_string(),
            min: n("min").unwrap_or(0.0),
            max: n("max").unwrap_or(1.0),
            device: s("device").map(String::from),
            takeover: s("takeover").unwrap_or("none").to_string(),
            encoder: s("encoder").unwrap_or("abs").to_string(),
        })
    }

    /// lite.js mapHears.
    pub fn hears(&self, kind: ControlKind, channel: u8, number: u8, device: Option<&str>) -> bool {
        self.kind == kind
            && (kind == ControlKind::Bend || self.number == number)
            && (self.channel < 0 || self.channel == channel as i32)
            && (self.device.is_none() || device.is_none() || self.device.as_deref() == device)
    }

    pub fn relative(&self) -> bool {
        self.encoder != "abs"
    }
}

/// The song's mappings (room.midiMap, made valid).
pub fn maps_of(room: &Value) -> Vec<Mapping> {
    match room.as_obj() {
        Some(r) => ripple_song::cmd::mapping::midi_map_of(r)
            .iter()
            .filter_map(Mapping::of_obj)
            .collect(),
        None => Vec::new(),
    }
}

/// What a target names (lite.js targetParts).
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A track's or a return's control: an automation key, or mute, solo, arm.
    Track {
        lane: usize,
        key: String,
    },
    /// "gain" or "crossfader".
    Master(String),
    Transport(String),
    Scene(String),
    Slot {
        lane: usize,
        scene: String,
    },
}

impl Target {
    pub fn parse(target: &str) -> Option<Target> {
        ripple_song::cmd::mapping::target_kind(target)?;
        let p: Vec<&str> = target.split(':').collect();
        Some(match p[0] {
            "track" => Target::Track {
                lane: p.get(1)?.parse().ok()?,
                key: p[2..].join(":"),
            },
            "slot" => Target::Slot {
                lane: p.get(1)?.parse().ok()?,
                scene: p[2..].join(":"),
            },
            "scene" => Target::Scene(p[1..].join(":")),
            "transport" => Target::Transport(p.get(1)?.to_string()),
            "master" => Target::Master(p.get(1)?.to_string()),
            _ => return None,
        })
    }

    /// A fader, knob or send (a CC moves it along min..max); else a button.
    pub fn continuous(&self) -> bool {
        match self {
            Target::Track { key, .. } => !matches!(key.as_str(), "mute" | "solo" | "arm"),
            Target::Master(_) => true,
            _ => false,
        }
    }
}

/// Whether a target is continuous (lite.js targetKind 'continuous').
pub fn continuous(target: &str) -> bool {
    ripple_song::cmd::mapping::target_kind(target) == Some("continuous")
}

/// lite.js encoderSteps.
pub fn encoder_steps(encoder: &str, raw: f64) -> f64 {
    let raw = raw.round().clamp(0.0, 127.0) as i32;
    (match encoder {
        "twos" => {
            if raw < 64 {
                raw
            } else {
                raw - 128
            }
        }
        "sign" => {
            if raw & 64 != 0 {
                -(raw & 63)
            } else {
                raw & 63
            }
        }
        "offset" => raw - 64,
        _ => 0,
    }) as f64
}

/// lite.js mapPosition.
pub fn map_position(m: &Mapping, v: f64) -> f64 {
    m.min + (m.max - m.min) * v.clamp(0.0, 1.0)
}

fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// lite.js takeoverPosition: where a controller's move (`v`, its last `prev`) takes a control
/// at `cur`, or None for not at all.
pub fn takeover_position(m: &Mapping, v: f64, prev: Option<f64>, cur: Option<f64>) -> Option<f64> {
    if m.relative() {
        let steps = encoder_steps(&m.encoder, (v * 127.0).round());
        let dir = if m.max - m.min == 0.0 {
            1.0
        } else {
            sign(m.max - m.min)
        };
        let c = cur.unwrap_or(m.min);
        return Some((c + steps * ENCODER_STEP * dir).clamp(m.min.min(m.max), m.min.max(m.max)));
    }
    let goal = map_position(m, v);
    let Some(cur) = cur else { return Some(goal) };
    if m.takeover == "none" {
        return Some(goal);
    }
    let near = (goal - cur).abs() <= 0.01;
    if m.takeover == "pickup" {
        if near {
            return Some(goal);
        }
        let was = map_position(m, prev?);
        return (sign(was - cur) != sign(goal - cur)).then_some(goal);
    }
    // Value scaling, in the mapping's own range.
    let Some(prev) = prev else {
        return near.then_some(goal);
    };
    if near {
        return Some(goal);
    }
    let span = m.max - m.min;
    if span.abs() < 1e-9 {
        return Some(goal);
    }
    let u = ((cur - m.min) / span).clamp(0.0, 1.0);
    let next = if v > prev {
        if prev >= 1.0 {
            1.0
        } else {
            u + ((v - prev) * (1.0 - u)) / (1.0 - prev)
        }
    } else if v < prev {
        if prev <= 0.0 {
            0.0
        } else {
            u - ((prev - v) * u) / prev
        }
    } else {
        return None;
    };
    Some(m.min + span * next.clamp(0.0, 1.0))
}

/// midimap.js glide: the next position from `cur` towards `goal` over `dt` seconds.
pub fn glide(cur: f64, goal: f64, dt: f64) -> f64 {
    let next = cur + (goal - cur) * (1.0 - (-dt / GLIDE_S).exp());
    if (goal - next).abs() < 0.005 {
        goal
    } else {
        next
    }
}

/// lite.js noteName (60 is C3).
pub fn note_name(n: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[(n % 12) as usize], (n / 12) as i32 - 2)
}

/// lite.js messageName: "CC 7", "Note C3", "Pitch bend", with its channel.
pub fn message_name(m: &Mapping) -> String {
    let what = match m.kind {
        ControlKind::Cc => format!("CC {}", m.number),
        ControlKind::Bend => "Pitch bend".into(),
        ControlKind::Note => format!("Note {}", note_name(m.number)),
    };
    if m.channel < 0 {
        what
    } else {
        format!("{what} · Ch {}", m.channel + 1)
    }
}

/// Is `key` a send (sendA..sendH)?
fn is_send(key: &str) -> bool {
    key.len() == 5 && key.starts_with("send") && (b'A'..=b'H').contains(&key.as_bytes()[4])
}

/// app.js posOf: a value as a position along its control's travel (volumes as the mixer's
/// fader, sends with the same law up to 0 dB, the rest as their automation lanes draw them).
pub fn pos_of(key: &str, v: f64) -> f64 {
    if key == "gain" {
        return fader::fader_pos(knob::to_db(v));
    }
    if is_send(key) {
        return v.max(0.0).powf(0.25).min(1.0);
    }
    env::auto_y(key, v)
}

/// app.js valueOf: the value at a position.
pub fn value_of(key: &str, pos: f64) -> f64 {
    if key == "gain" {
        return knob::from_db(fader::fader_db(pos));
    }
    if is_send(key) {
        return pos.powi(4);
    }
    env::auto_value(key, pos)
}

/// app.js control.text: what a position reads as.
pub fn text_of(target: &Target, pos: f64) -> String {
    match target {
        Target::Master(k) if k == "crossfader" => format!("{}", (pos * 200.0 - 100.0).round()),
        Target::Master(_) => knob::db_text(fader::fader_db(pos)),
        Target::Track { key, .. } if key == "gain" => knob::db_text(fader::fader_db(pos)),
        Target::Track { key, .. } if key == "pan" => knob::pan_text(value_of("pan", pos) * 50.0),
        Target::Track { key, .. } if is_send(key) => {
            let g = value_of(key, pos);
            if g <= 0.0 {
                "-inf".into()
            } else {
                knob::db_text(knob::to_db(g))
            }
        }
        Target::Track { key, .. } => env::value_text(key, value_of(key, pos)),
        _ => String::new(),
    }
}

/// The name of a transport action.
pub fn transport_name(a: &str) -> &'static str {
    TRANSPORT
        .iter()
        .find(|(k, _)| *k == a)
        .map_or("", |(_, n)| n)
}

/// A takeover's or an encoder's name.
pub fn option_name(list: &[(&str, &'static str)], k: &str) -> &'static str {
    list.iter()
        .find(|(x, _)| *x == k)
        .map_or(list[0].1, |x| x.1)
}

/// The next option round the list (the table's chips cycle).
pub fn next_option<'a>(list: &[(&'a str, &str)], k: &str) -> &'a str {
    let i = list.iter().position(|(x, _)| *x == k).unwrap_or(0);
    list[(i + 1) % list.len()].0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(min: f64, max: f64, takeover: &str, encoder: &str) -> Mapping {
        Mapping {
            kind: ControlKind::Cc,
            channel: -1,
            number: 7,
            target: "track:0:gain".into(),
            min,
            max,
            device: None,
            takeover: takeover.into(),
            encoder: encoder.into(),
        }
    }

    #[test]
    fn encoders_read_as_lite_js() {
        assert_eq!(encoder_steps("twos", 1.0), 1.0);
        assert_eq!(encoder_steps("twos", 127.0), -1.0);
        assert_eq!(encoder_steps("sign", 65.0), -1.0);
        assert_eq!(encoder_steps("sign", 3.0), 3.0);
        assert_eq!(encoder_steps("offset", 66.0), 2.0);
        assert_eq!(encoder_steps("abs", 66.0), 0.0);
        // A relative encoder steps from where the control is, inside its range.
        let r = m(0.0, 1.0, "none", "twos");
        let up = takeover_position(&r, 1.0 / 127.0, None, Some(0.5)).unwrap();
        assert!((up - (0.5 + ENCODER_STEP)).abs() < 1e-9);
        assert_eq!(
            takeover_position(&r, 64.0 / 127.0, None, Some(0.01)),
            Some(0.0)
        );
    }

    #[test]
    fn takeover_modes_as_live() {
        // None: a jump.
        assert_eq!(
            takeover_position(&m(0.0, 1.0, "none", "abs"), 0.9, None, Some(0.1)),
            Some(0.9)
        );
        // Pick-up: nothing until the knob reaches the control, then with it.
        let p = m(0.0, 1.0, "pickup", "abs");
        assert_eq!(takeover_position(&p, 0.2, None, Some(0.5)), None);
        assert_eq!(takeover_position(&p, 0.3, Some(0.2), Some(0.5)), None);
        assert_eq!(takeover_position(&p, 0.6, Some(0.3), Some(0.5)), Some(0.6));
        assert_eq!(takeover_position(&p, 0.505, None, Some(0.5)), Some(0.505));
        // Value scaling: the control moves the same way, meeting the knob at the ends.
        let s = m(0.0, 1.0, "scale", "abs");
        assert_eq!(takeover_position(&s, 0.2, None, Some(0.5)), None);
        let next = takeover_position(&s, 0.6, Some(0.2), Some(0.5)).unwrap();
        assert!((next - 0.75).abs() < 1e-9, "{next}");
        assert_eq!(takeover_position(&s, 1.0, Some(0.6), Some(0.75)), Some(1.0));
        // A range turned upside down.
        assert_eq!(map_position(&m(1.0, 0.0, "none", "abs"), 0.25), 0.75);
    }

    #[test]
    fn the_glide_closes_in_and_lands() {
        let mut x = 0.0;
        let mut frames = 0;
        while x != 1.0 {
            x = glide(x, 1.0, 1.0 / 60.0);
            frames += 1;
            assert!(frames < 20);
        }
        assert!(frames > 1, "it glides, not jumps");
    }

    #[test]
    fn names_and_targets_read_as_the_page() {
        let mut a = m(0.0, 1.0, "none", "abs");
        assert_eq!(message_name(&a), "CC 7");
        a.channel = 1;
        assert_eq!(message_name(&a), "CC 7 · Ch 2");
        a.kind = ControlKind::Note;
        a.number = 60;
        assert_eq!(message_name(&a), "Note C3 · Ch 2");
        a.kind = ControlKind::Bend;
        a.channel = -1;
        assert_eq!(message_name(&a), "Pitch bend");
        assert!(a.hears(ControlKind::Bend, 3, 99, Some("Any")));
        a.device = Some("Keys".into());
        assert!(!a.hears(ControlKind::Bend, 3, 0, Some("Pads")));
        assert!(a.hears(ControlKind::Bend, 3, 0, None));

        assert_eq!(
            Target::parse("track:2:gain"),
            Some(Target::Track {
                lane: 2,
                key: "gain".into()
            })
        );
        assert!(Target::parse("track:2:gain").unwrap().continuous());
        assert!(!Target::parse("track:2:mute").unwrap().continuous());
        assert_eq!(
            Target::parse("slot:1:scene-3"),
            Some(Target::Slot {
                lane: 1,
                scene: "scene-3".into()
            })
        );
        assert_eq!(
            Target::parse("transport:play"),
            Some(Target::Transport("play".into()))
        );
        assert_eq!(Target::parse("transport:dance"), None);
        assert_eq!(
            Target::parse("master:gain"),
            Some(Target::Master("gain".into()))
        );
        assert_eq!(transport_name("punchin"), "Punch-In");
        assert_eq!(next_option(&TAKEOVERS, "scale"), "none");
        assert_eq!(option_name(&ENCODERS, "twos"), "Relative (2's comp.)");
    }

    #[test]
    fn positions_go_both_ways() {
        for (k, v) in [("gain", 1.0), ("sendA", 0.25), ("pan", -0.5)] {
            let p = pos_of(k, v);
            assert!((value_of(k, p) - v).abs() < 1e-6, "{k}");
        }
        assert_eq!(text_of(&Target::Master("crossfader".into()), 0.5), "0");
        assert_eq!(
            text_of(
                &Target::Track {
                    lane: 0,
                    key: "pan".into()
                },
                0.0
            ),
            "L50"
        );
    }
}
