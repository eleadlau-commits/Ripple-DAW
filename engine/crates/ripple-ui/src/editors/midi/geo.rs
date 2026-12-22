//! The piano roll's plain numbers, tested without a screen: the grid at a zoom (the
//! arrangement's rule, view.js gridUnit, in the clip's beats), its name, the controller lanes
//! (core/lite.js laneInfo, CC_LANES), and the clip's span on the song's beats.

use ripple_song::tempo::TempoMap;

use crate::arrange::grid::Meter;

/// The roll's grid step (quarter notes) at `ppb` points a beat around song beat `b`: the
/// arrangement's rule (view.js gridUnit) so both views share Ctrl+1 / Ctrl+2: the meter's beat
/// halved while lines stay `min_px` apart (down to a sixteenth of it), or bars doubled.
pub fn grid_step(meter: &Meter, b: f64, ppb: f64, min_px: f64) -> f64 {
    let bar = meter.bar_at(b.max(0.0));
    let q = 4.0 / bar.unit;
    if q * ppb >= min_px {
        let mut step = 1.0;
        while (step / 2.0) * q * ppb >= min_px * 2.0 && step > 1.0 / 16.0 {
            step /= 2.0;
        }
        return step * q;
    }
    let mut bars = 1.0;
    while bars * bar.beats * ppb < min_px && bars < 1e6 {
        bars *= 2.0;
    }
    bars * bar.beats
}

/// Snaps song beat `b` to the grid `step` counted from its bar's first beat (a 7/8 bar's
/// eighths start on its downbeat).
pub fn snap_song_beat(meter: &Meter, b: f64, step: f64) -> f64 {
    let bar = meter.bar_at(b.max(0.0));
    if step >= bar.beats - 1e-9 {
        let k = ((b - bar.b0) / step).round();
        return bar.b0 + k * step;
    }
    let k = ((b - bar.b0) / step).round();
    (bar.b0 + k * step).min(bar.b0 + bar.beats)
}

/// pianoroll.js gridName: "1/16", "1/8T", "1 bar" for a step in quarter notes.
pub fn grid_name(g: f64) -> String {
    if g >= 4.0 - 1e-9 {
        let bars = g / 4.0;
        return if (bars - bars.round()).abs() < 1e-9 {
            format!("{} bar", bars.round())
        } else {
            format!("{bars:.2} bar")
        };
    }
    let n = (4.0 / g).round() as i64;
    if n > 0 && n & (n - 1) == 0 {
        format!("1/{n}")
    } else {
        format!("1/{}T", n / 3 * 2)
    }
}

/// A MIDI clip's place on the song's beats: its beat 0 is song beat `base`; it plays
/// `beats` from `offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub base: f64,
    pub offset: f64,
    pub beats: f64,
}

impl Span {
    /// A clip at `at` seconds, `len` seconds long, `offset` beats into its notes.
    pub fn of(map: &TempoMap, at: f64, len: f64, offset: f64) -> Span {
        let b0 = map.beat_at(at.max(0.0));
        Span {
            base: b0 - offset,
            offset,
            beats: (map.beat_at(at.max(0.0) + len.max(0.0)) - b0).max(0.0),
        }
    }
    pub fn end(&self) -> f64 {
        self.offset + self.beats
    }
    /// The clip's length in seconds were it to end at clip beat `end` (its start kept).
    pub fn len_to(&self, map: &TempoMap, end: f64) -> f64 {
        let at = map.time_at(self.base + self.offset);
        (map.time_at(self.base + end) - at).max(0.05)
    }
}

/// A controller lane (lite.js laneInfo): its name, short name, range and where it rests.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneInfo {
    pub key: String,
    pub name: String,
    pub short: String,
    /// The engine's kind: 0 a CC, 1 pitch bend, 2 pressure.
    pub kind: u8,
    pub number: u32,
    pub min: f64,
    pub max: f64,
}

/// lite.js CC_LANES: the common lanes first in the lane menu.
pub const COMMON_LANES: [(&str, &str); 6] = [
    ("bend", "Pitch Bend"),
    ("cc1", "Mod Wheel (CC 1)"),
    ("cc7", "Volume (CC 7)"),
    ("cc11", "Expression (CC 11)"),
    ("cc64", "Sustain (CC 64)"),
    ("press", "Channel Pressure"),
];

fn cc_name(n: u32) -> Option<&'static str> {
    Some(match n {
        0 => "Bank Select",
        1 => "Mod Wheel",
        2 => "Breath",
        4 => "Foot",
        5 => "Portamento Time",
        7 => "Volume",
        8 => "Balance",
        10 => "Pan",
        11 => "Expression",
        64 => "Sustain",
        65 => "Portamento",
        66 => "Sostenuto",
        67 => "Soft Pedal",
        71 => "Resonance",
        74 => "Cutoff",
        _ => return None,
    })
}

pub fn lane_info(key: &str) -> Option<LaneInfo> {
    let info = |name: &str, short: &str, kind, number, min, max| LaneInfo {
        key: key.to_string(),
        name: name.into(),
        short: short.into(),
        kind,
        number,
        min,
        max,
    };
    match key {
        "bend" => return Some(info("Pitch Bend", "Bend", 1, 0, -8192.0, 8191.0)),
        "press" => return Some(info("Channel Pressure", "Pressure", 2, 0, 0.0, 127.0)),
        _ => {}
    }
    let d = key.strip_prefix("cc")?;
    if d.is_empty() || d.len() > 3 || !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = d.parse().ok()?;
    if n > 127 {
        return None;
    }
    let name = match cc_name(n) {
        Some(k) => format!("{k} (CC {n})"),
        None => format!("CC {n}"),
    };
    Some(info(&name, &format!("CC {n}"), 0, n, 0.0, 127.0))
}

/// A lane's text for a value: a bend in semitones, a pedal on or off, the rest as numbers.
pub fn lane_text(info: &LaneInfo, v: f64) -> String {
    if info.kind == 1 {
        let st = v / 8192.0 * 2.0;
        return format!("{}{st:.2} st", if v > 0.0 { "+" } else { "" });
    }
    if info.kind == 0 && (64..=69).contains(&info.number) {
        return format!("{v} ({})", if v >= 64.0 { "on" } else { "off" });
    }
    format!("{v}")
}

/// The lanes' keys as `'static` strings for menu items (`cc0`..`cc127`, then bend, press).
pub fn lane_key(key: &str) -> Option<&'static str> {
    static KEYS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    let keys = KEYS.get_or_init(|| {
        let mut v: Vec<&'static str> = (0..128)
            .map(|n| &*Box::leak(format!("cc{n}").into_boxed_str()))
            .collect();
        v.push("bend");
        v.push("press");
        v
    });
    keys.iter().copied().find(|k| *k == key)
}

/// A lane's points made valid (lite.js lanePoints): in time order, in range.
pub fn lane_points(list: &[(f64, f64)], info: &LaneInfo) -> Vec<(f64, f64)> {
    let mut out: Vec<(usize, (f64, f64))> = list
        .iter()
        .filter(|(t, v)| t.is_finite() && v.is_finite())
        .map(|(t, v)| {
            (
                ((t * 10000.0).round() / 10000.0).max(0.0),
                v.round().clamp(info.min, info.max),
            )
        })
        .enumerate()
        .collect();
    out.sort_by(|a, b| a.1 .0.total_cmp(&b.1 .0).then(a.0.cmp(&b.0)));
    out.into_iter().map(|x| x.1).take(4000).collect()
}

/// A lane's value at `t` (the steps the engine plays: lite.js laneValueAt, lines joined).
pub fn lane_value_at(pts: &[(f64, f64)], t: f64) -> f64 {
    match pts.iter().rposition(|p| p.0 <= t) {
        None => pts.first().map_or(0.0, |p| p.1),
        Some(i) => pts[i].1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn meter(sig: &str) -> Meter {
        Meter::of_room(&parse(&format!(r#"{{"tempo":{{"bpm":120,{sig}}}}}"#)).unwrap())
    }

    #[test]
    fn the_grid_follows_the_zoom_as_the_arrangement() {
        let m = meter(r#""beats":4"#);
        // Halved while the half is at least twice the spacing: 40 points a beat keeps beats,
        // 120 goes to sixteenths (30 pt).
        assert_eq!(grid_step(&m, 0.0, 40.0, 14.0), 1.0);
        assert_eq!(grid_step(&m, 0.0, 120.0, 14.0), 0.25);
        // Wide: down to a sixteenth of the beat at most.
        assert_eq!(grid_step(&m, 0.0, 10_000.0, 14.0), 1.0 / 16.0);
        // Narrow: bars, doubled.
        assert_eq!(grid_step(&m, 0.0, 2.0, 14.0), 8.0);
        assert_eq!(snap_song_beat(&m, 1.2, 0.5), 1.0);
        assert_eq!(snap_song_beat(&m, 1.3, 0.5), 1.5);
    }

    #[test]
    fn names_grids() {
        assert_eq!(grid_name(0.25), "1/16");
        assert_eq!(grid_name(1.0), "1/4");
        assert_eq!(grid_name(1.0 / 3.0), "1/8T");
        assert_eq!(grid_name(4.0), "1 bar");
        assert_eq!(grid_name(8.0), "2 bar");
    }

    #[test]
    fn a_clip_on_the_song_beats() {
        let m = meter(r#""beats":4"#);
        // At 120 bpm a beat is half a second: a clip at 2 s, 2 s long, 1 beat in.
        let s = Span::of(&m.map, 2.0, 2.0, 1.0);
        assert_eq!((s.base, s.beats, s.end()), (3.0, 4.0, 5.0));
        assert!((s.len_to(&m.map, 3.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn lanes_are_named_and_ranged() {
        let b = lane_info("bend").unwrap();
        assert_eq!((b.min, b.max, b.kind), (-8192.0, 8191.0, 1));
        assert_eq!(lane_info("cc74").unwrap().name, "Cutoff (CC 74)");
        assert_eq!(lane_info("cc99").unwrap().name, "CC 99");
        assert!(lane_info("cc128").is_none() && lane_info("x").is_none());
        assert_eq!(lane_text(&b, 4096.0), "+1.00 st");
        assert_eq!(lane_text(&lane_info("cc64").unwrap(), 127.0), "127 (on)");
        assert_eq!(lane_key("cc5"), Some("cc5"));
        let pts = lane_points(&[(1.0, 300.0), (0.5, 10.4)], &lane_info("cc1").unwrap());
        assert_eq!(pts, vec![(0.5, 10.0), (1.0, 127.0)]);
        assert_eq!(lane_value_at(&pts, 0.7), 10.0);
        assert_eq!(lane_value_at(&pts, 0.1), 10.0);
    }
}
