//! Recording on the audio interface, as both desktop UIs need it (the page in the desktop app,
//! and the native UI on ripple-bridge): the interface's inputs by name, what a track records
//! from, and why a recording that ended came back empty (gaps-found 5 and 7).
//!
//! - **Names**: the interface's inputs are named after its driver ("Scarlett In 1", "Scarlett
//!   In 1+2"), or by the driver's own channel names where the audio layer reports them (cpal
//!   doesn't yet: ASIO's `ASIOGetChannelInfo` names stay inside asio-sys, so `names` is empty
//!   on today's app and the driver's name is used).
//! - **Choices**: each input alone (mono) and each odd/even pair (stereo), as Live's Audio From
//!   lists them.
//! - **Notes**: a take that came back with nothing was dropped without a word before; now the
//!   reason is said (no inputs open, an input past the interface's, the record ring full).

use serde_json::{json, Value};

/// A short name for the interface from its driver's: "Focusrite USB ASIO" is "Focusrite",
/// "ASIO4ALL v2" is "ASIO4ALL", "Scarlett 2i2 USB" is "Scarlett 2i2". Empty for none.
pub fn short_device(driver: &str) -> String {
    const NOISE: [&str; 6] = ["asio", "usb", "driver", "audio", "(64-bit)", "(x64)"];
    let words: Vec<&str> = driver
        .split_whitespace()
        .filter(|w| !NOISE.contains(&w.to_lowercase().as_str()))
        .filter(|w| !is_version(w))
        .collect();
    let short = words.join(" ");
    if short.is_empty() {
        // Nothing left but noise ("USB Audio ASIO Driver"): the driver's first word.
        driver.split_whitespace().next().unwrap_or("").to_string()
    } else {
        short
    }
}

/// "v2", "v2.15", "2.0": a version, not a name.
fn is_version(w: &str) -> bool {
    let w = w.strip_prefix(['v', 'V']).unwrap_or(w);
    !w.is_empty()
        && w.chars().all(|c| c.is_ascii_digit() || c == '.')
        && w.contains(|c: char| c.is_ascii_digit())
}

/// The name of an input (0-based `channel`; with `stereo` the pair from it): the driver's own
/// channel names where given ("Mic 1", "Inst 2"), else "<device> In 1" / "<device> In 1+2".
pub fn input_name(device: &str, names: &[String], channel: usize, stereo: bool) -> String {
    let own = |c: usize| names.get(c).map(|n| n.trim()).filter(|n| !n.is_empty());
    let short = short_device(device);
    let prefix = if short.is_empty() {
        String::new()
    } else {
        format!("{short} ")
    };
    if stereo {
        match (own(channel), own(channel + 1)) {
            (Some(a), Some(b)) => format!("{a} + {b}"),
            _ => format!("{prefix}In {}+{}", channel + 1, channel + 2),
        }
    } else {
        match own(channel) {
            Some(a) => a.to_string(),
            None => format!("{prefix}In {}", channel + 1),
        }
    }
}

/// One input a track can record from.
#[derive(Debug, Clone, PartialEq)]
pub struct InputChoice {
    pub channel: usize,
    pub stereo: bool,
    pub name: String,
}

/// Every input of an interface with `channels` inputs: each alone, then each pair 1+2, 3+4...
/// (an odd last one stays mono only).
pub fn input_choices(device: &str, names: &[String], channels: usize) -> Vec<InputChoice> {
    let mono = (0..channels).map(|c| InputChoice {
        channel: c,
        stereo: false,
        name: input_name(device, names, c, false),
    });
    let pairs = (0..channels / 2).map(|p| InputChoice {
        channel: 2 * p,
        stereo: true,
        name: input_name(device, names, 2 * p, true),
    });
    mono.chain(pairs).collect()
}

/// The interface's inputs for a UI: `{ device, channels, list: [{ channel, stereo, name }] }`.
pub fn inputs_json(device: &str, names: &[String], channels: usize) -> Value {
    let list: Vec<Value> = input_choices(device, names, channels)
        .into_iter()
        .map(|c| json!({ "channel": c.channel, "stereo": c.stereo, "name": c.name }))
        .collect();
    json!({ "device": short_device(device), "channels": channels, "list": list })
}

/// What a recording that just ended lost, as counted by the engine since the last hand-out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TakeReport {
    /// Blocks lost because the record ring was full.
    pub dropped: u64,
    /// Blocks armed tracks couldn't record: their input isn't on the interface.
    pub missed: u64,
}

/// An armed track's input as the engine was last told: (track, channel, stereo).
pub type ArmedInput = (usize, usize, bool);

/// Why a recording lost audio, in words for the person, or None when nothing was lost.
/// `inputs` is how many inputs the interface has open (0: opened without them); `armed` the
/// armed tracks recording the interface.
pub fn take_note(
    r: TakeReport,
    device: &str,
    inputs: usize,
    armed: &[ArmedInput],
    names: &[String],
) -> Option<String> {
    if r.missed > 0 {
        if inputs == 0 {
            return Some(format!(
                "Nothing was recorded: {} is open without its inputs. Pick it again in Audio settings (another program may be using it)",
                if device.is_empty() { "the audio interface" } else { device }
            ));
        }
        let past: Vec<String> = armed
            .iter()
            .filter(|(_, c, st)| c + usize::from(*st) >= inputs)
            .map(|&(t, c, st)| {
                format!(
                    "track {} listens to {}",
                    t + 1,
                    input_name(device, names, c, st)
                )
            })
            .collect();
        let what = if past.is_empty() {
            "an armed track's input isn't on the interface".to_string()
        } else {
            past.join(", ")
        };
        let n = if inputs == 1 { "input" } else { "inputs" };
        return Some(format!(
            "Nothing was recorded from a missing input: {what}, and the interface has {inputs} {n}. Pick another input on the track"
        ));
    }
    if r.dropped > 0 {
        return Some(format!(
            "{} blocks of the recording were lost (the computer fell behind saving them)",
            r.dropped
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_named_short() {
        assert_eq!(short_device("Focusrite USB ASIO"), "Focusrite");
        assert_eq!(short_device("ASIO4ALL v2"), "ASIO4ALL");
        assert_eq!(short_device("Scarlett 2i2 USB"), "Scarlett 2i2");
        assert_eq!(
            short_device("Yamaha Steinberg USB ASIO"),
            "Yamaha Steinberg"
        );
        assert_eq!(short_device("USB Audio ASIO Driver"), "USB");
        assert_eq!(short_device(""), "");
    }

    #[test]
    fn inputs_are_named_after_the_interface_or_the_drivers_own_names() {
        assert_eq!(
            input_name("Scarlett 2i2 USB", &[], 0, false),
            "Scarlett 2i2 In 1"
        );
        assert_eq!(
            input_name("Scarlett 2i2 USB", &[], 0, true),
            "Scarlett 2i2 In 1+2"
        );
        assert_eq!(input_name("", &[], 2, true), "In 3+4");
        let own = vec!["Mic 1".to_string(), "Inst 2".to_string()];
        assert_eq!(input_name("Focusrite USB ASIO", &own, 1, false), "Inst 2");
        assert_eq!(
            input_name("Focusrite USB ASIO", &own, 0, true),
            "Mic 1 + Inst 2"
        );
        // Past the names it has: the interface's own numbering.
        assert_eq!(
            input_name("Focusrite USB ASIO", &own, 2, false),
            "Focusrite In 3"
        );
    }

    #[test]
    fn choices_are_each_input_then_each_pair() {
        let c = input_choices("Focusrite USB ASIO", &[], 3);
        let names: Vec<&str> = c.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Focusrite In 1",
                "Focusrite In 2",
                "Focusrite In 3",
                "Focusrite In 1+2"
            ]
        );
        assert!(c[3].stereo && c[3].channel == 0);
        assert!(input_choices("X", &[], 0).is_empty());
        let j = inputs_json("Focusrite USB ASIO", &[], 2);
        assert_eq!(j["channels"], 2);
        assert_eq!(j["list"][2]["name"], "Focusrite In 1+2");
    }

    #[test]
    fn a_take_that_lost_audio_says_why() {
        let none = TakeReport::default();
        assert_eq!(take_note(none, "Focusrite USB ASIO", 2, &[], &[]), None);
        let missed = TakeReport {
            dropped: 0,
            missed: 40,
        };
        let no_inputs = take_note(missed, "Focusrite USB ASIO", 0, &[(1, 0, false)], &[]).unwrap();
        assert!(no_inputs.contains("open without its inputs"), "{no_inputs}");
        let past = take_note(
            missed,
            "Focusrite USB ASIO",
            2,
            &[(1, 2, false), (0, 0, false)],
            &[],
        )
        .unwrap();
        assert!(past.contains("track 2 listens to Focusrite In 3"), "{past}");
        assert!(!past.contains("track 1 "), "{past}");
        // A pair whose second half is past the interface's last input.
        let pair = take_note(missed, "Focusrite USB ASIO", 1, &[(0, 0, true)], &[]).unwrap();
        assert!(
            pair.contains("Focusrite In 1+2") && pair.contains("has 1 input."),
            "{pair}"
        );
        let dropped = TakeReport {
            dropped: 3,
            missed: 0,
        };
        assert!(take_note(dropped, "", 2, &[], &[])
            .unwrap()
            .starts_with("3 blocks"));
    }
}
