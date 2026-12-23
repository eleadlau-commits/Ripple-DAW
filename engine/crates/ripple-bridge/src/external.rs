//! The External devices' numbers (core/devices/external-fx.js, external-instrument.js) and
//! the CV devices' and MIDI Monitor's board slots (core/devices/cv-card.js): what the page
//! sends the engine for them, ported so a song with them plays the same on ripple-bridge.

use ripple_song::js::{clamp, round, to_number, truthy};
use ripple_song::json::Value;
use std::collections::HashMap;

/// ripple_engine::external::MAX_LATENCY (200 ms at 48 kHz).
pub const MAX_LATENCY: f64 = 9600.0;
pub const GAIN_MIN: f64 = -70.0;
pub const GAIN_MAX: f64 = 24.0;
/// cv_io.rs BOARD_SLOTS.
pub const BOARD_SLOTS: u32 = 32;

fn num(v: Option<&Value>, d: f64) -> f64 {
    match v {
        None | Some(Value::Null) => d,
        Some(x) => {
            let n = to_number(Some(x));
            if n.is_finite() {
                n
            } else {
                d
            }
        }
    }
}

/// external-fx.js channelOf: a choice ("3/4" a pair from channel 3, "3" one) as (first
/// channel from 0, a pair), or None.
pub fn channel_of(v: Option<&Value>) -> Option<(u32, bool)> {
    let s = v?.as_str()?;
    let (a, b) = match s.split_once('/') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let digits = |x: &str| (1..=2).contains(&x.len()) && x.bytes().all(|c| c.is_ascii_digit());
    if !digits(a) || b.is_some_and(|b| !digits(b)) {
        return None;
    }
    let a: u32 = a.parse().ok()?;
    if !(1..=32).contains(&a) {
        return None;
    }
    if let Some(b) = b {
        let b: u32 = b.parse().ok()?;
        if b != a + 1 || a % 2 != 1 {
            return None;
        }
    }
    Some((a - 1, b.is_some()))
}

/// channelFloats: first channel (-1 none) and whether it is a pair.
pub fn channel_floats(v: Option<&Value>) -> [f64; 2] {
    match channel_of(v) {
        Some((c, pair)) => [c as f64, if pair { 1.0 } else { 0.0 }],
        None => [-1.0, 1.0],
    }
}

/// keyOf: FNV-1a of a string's UTF-8 bytes, never 0.
pub fn key_of(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h.max(1)
}

/// keyFloats: a key as two numbers of 16 bits.
pub fn key_floats(k: u32) -> [f64; 2] {
    [(k >> 16) as f64, (k & 0xffff) as f64]
}

/// A device's song-unique key: its uid, else its id (cv-card.js slotKey).
pub fn device_key(d: &Value) -> &str {
    let s = |k: &str| d.get(k).and_then(Value::as_str).filter(|x| !x.is_empty());
    s("uid").or_else(|| s("id")).unwrap_or("")
}

/// externalFxFloats: External Audio Effect's numbers (ExternalFxSettings::from_floats),
/// `v` its layout's (on, audioTo ×2, audioFrom ×2, gainOut, gainIn, mix, invert, latency).
pub fn external_fx_floats(d: &Value, v: &[f64]) -> Vec<f64> {
    let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
    let mut out = vec![if truthy(d.get("on")) { 1.0 } else { 0.0 }];
    out.extend(channel_floats(d.get("audioTo")));
    out.extend(channel_floats(d.get("audioFrom")));
    out.extend((5..10).map(at));
    out.extend(key_floats(key_of(device_key(d))));
    out
}

/// externalInstrumentFloats(externalInstrumentOf(s), id): External Instrument's numbers
/// (ExternalInstrumentSettings::from_floats); `id` its holder's key (none for the track's
/// instrument itself).
pub fn external_instrument_floats(s: &Value, id: Option<&str>) -> Vec<f64> {
    let midi_to = s
        .get("midiTo")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty() && m.chars().count() <= 200);
    let mut out = Vec::with_capacity(9);
    out.extend(midi_to.map_or([0.0, 0.0], |m| key_floats(key_of(m))));
    out.push(clamp(round(num(s.get("channel"), 1.0)), 1.0, 16.0) - 1.0);
    out.extend(channel_floats(s.get("audioFrom")));
    out.push(clamp(num(s.get("gain"), 0.0), GAIN_MIN, GAIN_MAX));
    out.push(clamp(round(num(s.get("latency"), 0.0)), 0.0, MAX_LATENCY));
    out.extend(
        id.filter(|i| !i.is_empty())
            .map_or([0.0, 0.0], |i| key_floats(key_of(i))),
    );
    out
}

/// The board slots the CV devices and MIDI Monitors show their readings on (cv-card.js
/// boardSlot, reserveSlot): one per device by its key, kept while the sync lives; readings
/// take them from the top down, a slot an instrument's settings name is held for it.
#[derive(Clone, Debug, Default)]
pub struct Board {
    slots: HashMap<String, u32>,
}

const SAVED: &str = "saved:";

impl Board {
    /// The slot of the device with key `key`, taken the first time; 0 when all are taken.
    pub fn slot(&mut self, key: &str) -> u32 {
        if key.is_empty() {
            return 0;
        }
        if let Some(s) = self.slots.get(key) {
            return *s;
        }
        for k in 0..BOARD_SLOTS {
            let s = BOARD_SLOTS - k;
            if !self.slots.values().any(|v| *v == s) {
                self.slots.insert(key.to_string(), s);
                return s;
            }
        }
        0
    }

    /// A slot saved in an instrument's settings (CV Instrument's), held so no other device is
    /// handed it.
    pub fn reserve(&mut self, slot: f64) {
        if slot.is_nan() || slot <= 0.0 || self.slots.values().any(|v| *v as f64 == slot) {
            return;
        }
        let s = slot as u32;
        self.slots.insert(format!("{SAVED}{s}"), s);
    }

    /// The slot a device was given, if any (a native UI reads its readings there).
    pub fn of(&self, key: &str) -> Option<u32> {
        self.slots.get(key).copied()
    }
}

/// The kinds whose last number is their board slot.
pub fn reads_board(kind: &str) -> bool {
    matches!(
        kind,
        "cvUtility"
            | "cvLfo"
            | "cvShaper"
            | "cvEnvFollower"
            | "cvIn"
            | "cvClockIn"
            | "cvClockOut"
            | "midiMonitor"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    #[test]
    fn channels_and_keys_read_as_the_page_reads_them() {
        let v = |s: &str| Value::from(s);
        assert_eq!(channel_of(Some(&v("3/4"))), Some((2, true)));
        assert_eq!(channel_of(Some(&v("5"))), Some((4, false)));
        assert_eq!(channel_of(Some(&v("4/5"))), None);
        assert_eq!(channel_of(Some(&v("33"))), None);
        assert_eq!(channel_of(Some(&v("0"))), None);
        assert_eq!(channel_of(None), None);
        assert_eq!(channel_floats(None), [-1.0, 1.0]);
        // FNV-1a ("a": 0xe40c292c).
        assert_eq!(key_of("a"), 0xe40c_292c);
        assert_eq!(key_floats(0xe40c_292c), [0xe40c as f64, 0x292c as f64]);
        let d = parse(r#"{"kind":"externalFx","id":"externalFx","uid":"u7","on":true,"audioTo":"3/4","audioFrom":"1"}"#).unwrap();
        let f = external_fx_floats(&d, &[1.0, 0.0, 0.0, 0.0, 0.0, -3.0, 2.0, 0.5, 1.0, 120.0]);
        assert_eq!(&f[..5], &[1.0, 2.0, 1.0, 0.0, 0.0]);
        assert_eq!(&f[5..10], &[-3.0, 2.0, 0.5, 1.0, 120.0]);
        assert_eq!(&f[10..], &key_floats(key_of("u7")));
        let s =
            parse(r#"{"midiTo":"Synth","channel":3,"audioFrom":"1/2","gain":-80,"latency":99999}"#)
                .unwrap();
        let f = external_instrument_floats(&s, None);
        assert_eq!(f.len(), 9);
        assert_eq!(f[2], 2.0);
        assert_eq!(&f[3..5], &[0.0, 1.0]);
        assert_eq!(f[5], GAIN_MIN);
        assert_eq!(f[6], MAX_LATENCY);
        assert_eq!(&f[7..], &[0.0, 0.0]);
    }

    #[test]
    fn board_slots_go_from_the_top_and_keep_a_saved_one() {
        let mut b = Board::default();
        b.reserve(31.0);
        assert_eq!(b.slot("a"), 32);
        assert_eq!(b.slot("b"), 30, "31 is held for an instrument's settings");
        assert_eq!(b.slot("a"), 32, "kept");
        assert_eq!(b.slot(""), 0);
        for i in 0..40 {
            b.slot(&format!("x{i}"));
        }
        assert_eq!(b.slot("late"), 0, "all taken");
    }
}
