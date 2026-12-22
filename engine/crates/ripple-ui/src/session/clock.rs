//! The Session View's timing, as session.js and core/lite.js work it out (each function names
//! the one it ports): launch quantisation lines on the song's tempo map, where a launch lands,
//! how far round its loop a clip is, a scene's follow action, and lengths as Live writes them
//! (bars.beats.sixteenths). Frames are at 48 kHz throughout; nothing here reads the song.

use ripple_song::json::Value;

use crate::arrange::grid::Meter;
use crate::bridge::RATE;

/// lite.js quantBeats: a launch quantisation's grid in beats (quarter notes), with `bar` beats
/// to a bar; None for none (or an unknown one: 'global' is resolved first).
pub fn quant_beats(q: &str, bar: f64) -> Option<f64> {
    if q == "none" || !ripple_song::session::LAUNCH_QUANTS.contains(&q) {
        return None;
    }
    let Some(rest) = q.strip_prefix("1/") else {
        return q.parse::<f64>().ok().map(|n| n * bar);
    };
    let triplet = rest.ends_with('T');
    let d: f64 = rest.trim_end_matches('T').parse().ok()?;
    Some((4.0 / d) * if triplet { 2.0 / 3.0 } else { 1.0 })
}

/// Quarter notes in the song's first bar (lite.js barQuarters of its tempo).
pub fn bar_beats(m: &Meter) -> f64 {
    m.map.sigs.first().map_or(4.0, |s| s.beats)
}

fn frame_of(m: &Meter, b: f64) -> f64 {
    (m.map.time_at(b) * RATE).round().max(0.0)
}

/// session.js nextLine: the first line of quantisation `quant` at or after `frame`; None for
/// none. Whole bars count the map's bars (time signatures included); shorter values count
/// beats from the song's start.
pub fn next_line(frame: f64, quant: &str, m: &Meter) -> Option<f64> {
    let q = quant_beats(quant, bar_beats(m))?;
    let b = m.map.beat_at(frame / RATE) - 1e-9;
    if !quant.contains('/') {
        let n: f64 = quant.parse().ok()?;
        let mut bar = m.bar_at(b.max(0.0)).bar;
        if frame_of(m, m.bar_beat(bar)) < frame {
            bar += 1.0;
        }
        let bar = (bar / n).ceil() * n;
        return Some(frame_of(m, m.bar_beat(bar)));
    }
    Some(frame_of(m, (b / q).ceil() * q))
}

/// session.js launchAt: where a launch (or a stop) asked for at playhead `pos` happens: the
/// next line of `quant` while the transport rolls, now when it is stopped. A line past the
/// loop's end is never reached (the playhead wraps first), so it lands on the loop's last
/// frame.
pub fn launch_at(pos: f64, playing: bool, quant: &str, m: &Meter, lp: Option<(f64, f64)>) -> u64 {
    let at = if playing {
        next_line(pos, quant, m)
    } else {
        None
    };
    let Some(at) = at else {
        return pos.round().max(0.0) as u64;
    };
    if let Some((s, e)) = lp {
        if e > s && pos < e && at >= e {
            return (e - 1.0).max(0.0) as u64;
        }
    }
    at as u64
}

/// session.js phaseOfPlaying: how far round its loop a clip is at `pos` (0..1): from the time
/// round the engine said it was in (`loop_start`, `len`), else counted from `base`; None
/// before it.
pub fn phase(base: f64, loop_start: Option<f64>, len: f64, pos: f64) -> Option<f64> {
    if len <= 0.0 {
        return None;
    }
    if let Some(ls) = loop_start.filter(|ls| pos >= *ls) {
        let into = pos - ls;
        return Some(if into < len {
            into / len
        } else {
            (into % len) / len
        });
    }
    if pos < base {
        return None;
    }
    Some(((pos - base) % len) / len)
}

/// session.js repeatQuant: Repeat's lines as the engine takes them: [kind (0 none: a
/// sixteenth, 1 bars, 2 beats), value].
pub fn repeat_quant(quant: &str, bar: f64) -> [f64; 2] {
    match quant_beats(quant, bar) {
        None => [0.0, 0.0],
        Some(b) if quant.contains('/') => [2.0, b],
        Some(_) => [1.0, quant.parse().unwrap_or(1.0)],
    }
}

/// A scene's follow action as saved (lite.js sceneFollowOf).
#[derive(Clone, Debug, PartialEq)]
pub struct SceneFollow {
    pub on: bool,
    /// Beats after the scene launches.
    pub time: f64,
    pub a: String,
    pub b: String,
    pub chance_a: f64,
    pub chance_b: f64,
}

impl SceneFollow {
    pub fn of(v: Option<&Value>) -> SceneFollow {
        let o = ripple_song::session::scene_follow_of(v);
        let s = |k: &str| {
            o.get(k)
                .and_then(Value::as_str)
                .unwrap_or("none")
                .to_string()
        };
        let n = |k: &str| o.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        SceneFollow {
            on: o.get("on") == Some(&Value::Bool(true)),
            time: n("time"),
            a: s("a"),
            b: s("b"),
            chance_a: n("chanceA"),
            chance_b: n("chanceB"),
        }
    }
}

/// lite.js sceneFollowTarget: which scene a scene's follow action launches: Some(index), -1
/// to stop, None for nothing. `r` (0..1) is the dice for the chances, `r2` for Any and Other.
pub fn scene_follow_target(
    f: &SceneFollow,
    index: usize,
    count: usize,
    r: f64,
    r2: f64,
) -> Option<i64> {
    if !f.on || count == 0 {
        return None;
    }
    let total = f.chance_a + f.chance_b;
    if total <= 0.0 {
        return None;
    }
    let action = if r * total < f.chance_a { &f.a } else { &f.b };
    let (i, n) = (index as i64, count as i64);
    let pick = |k: i64| ((r2 * k as f64).floor() as i64).min(k - 1);
    Some(match action.as_str() {
        "stop" => -1,
        "again" => i,
        "previous" => (i - 1 + n) % n,
        "next" => (i + 1) % n,
        "first" => 0,
        "last" => n - 1,
        "any" => pick(n),
        "other" if n < 2 => i,
        "other" => (i + 1 + pick(n - 1).min(n - 2)) % n,
        _ => return None,
    })
}

/// session.js fmtBBS: beats as Live writes a length: bars.beats.sixteenths, `bar` beats to a
/// bar.
pub fn fmt_bbs(b: f64, bar: f64) -> String {
    let s = (b * 4.0).round() as i64;
    let per = (bar * 4.0).round().max(1.0) as i64;
    let bars = s.div_euclid(per);
    let beats = (s - bars * per).div_euclid(4);
    format!("{bars}.{beats}.{}", s.rem_euclid(4))
}

/// session.js parseBBS: bars.beats.sixteenths (any can be left off: "2" is two bars) back to
/// beats, or None.
pub fn parse_bbs(text: &str, bar: f64) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut n = [0.0; 3];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        n[i] = p.parse().ok()?;
    }
    Some(n[0] * bar + n[1] + n[2] / 4.0)
}

/// lite.js parseMeter: '7/8', '7', '7 8' to (beats, unit), or None.
pub fn parse_meter(text: &str) -> Option<(f64, f64)> {
    let t = text.trim();
    let mut it = t
        .split(|c: char| c == '/' || c.is_whitespace())
        .filter(|s| !s.is_empty());
    let beats: f64 = it.next()?.parse().ok()?;
    let unit: f64 = match it.next() {
        Some(u) => u.parse().ok()?,
        None => 4.0,
    };
    if it.next().is_some() || !(1.0..=32.0).contains(&beats) || beats.fract() != 0.0 {
        return None;
    }
    [1.0, 2.0, 4.0, 8.0, 16.0, 32.0]
        .contains(&unit)
        .then_some((beats, unit))
}

/// A length in beats as the page's tooltip writes it (session.js fmtBeats): "2 bars 1 beat".
pub fn fmt_beats(b: f64, bar: f64) -> String {
    let bars = (b / bar + 1e-9).floor();
    let rest = b - bars * bar;
    let mut out = String::new();
    if bars > 0.0 {
        out.push_str(&format!("{bars} bar{}", if bars == 1.0 { "" } else { "s" }));
    }
    if rest > 1e-9 {
        if !out.is_empty() {
            out.push(' ');
        }
        let r = (rest * 100.0).round() / 100.0;
        out.push_str(&format!("{r} beat{}", if r == 1.0 { "" } else { "s" }));
    }
    if out.is_empty() {
        "0 beats".into()
    } else {
        out
    }
}

/// A small dice (xorshift) for follow actions the UI decides (scenes'): the engine has its
/// own for clips'.
#[derive(Clone, Debug)]
pub struct Dice(u64);

impl Default for Dice {
    fn default() -> Self {
        Dice(0x9e37_79b9_7f4a_7c15)
    }
}

impl Dice {
    pub fn seeded(seed: u64) -> Dice {
        Dice(seed.max(1))
    }
    /// 0..1.
    pub fn roll(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn meter(tempo: &str) -> Meter {
        Meter::of_room(&parse(&format!(r#"{{"tempo":{tempo}}}"#)).unwrap())
    }

    #[test]
    fn quantisations_in_beats() {
        assert_eq!(quant_beats("1", 4.0), Some(4.0));
        assert_eq!(quant_beats("2", 3.0), Some(6.0));
        assert_eq!(quant_beats("1/4", 4.0), Some(1.0));
        assert_eq!(quant_beats("1/8T", 4.0), Some(1.0 / 3.0));
        assert_eq!(quant_beats("1/16", 4.0), Some(0.25));
        assert_eq!(quant_beats("none", 4.0), None);
        assert_eq!(quant_beats("global", 4.0), None);
    }

    #[test]
    fn launches_land_on_the_next_line_while_playing_and_now_when_stopped() {
        let m = meter(r#"{"bpm":120}"#);
        // A bar at 120 bpm in 4/4: 2 s, 96000 frames.
        assert_eq!(next_line(1.0, "1", &m), Some(96000.0));
        assert_eq!(next_line(96000.0, "1", &m), Some(96000.0));
        assert_eq!(next_line(96001.0, "2", &m), Some(192000.0));
        assert_eq!(next_line(100.0, "1/4", &m), Some(24000.0));
        assert_eq!(next_line(100.0, "none", &m), None);
        assert_eq!(launch_at(100.0, true, "1", &m, None), 96000);
        assert_eq!(launch_at(100.0, false, "1", &m, None), 100);
        assert_eq!(launch_at(100.0, true, "none", &m, None), 100);
        // Past the loop's end: on its last frame, as the loop comes round.
        assert_eq!(
            launch_at(50000.0, true, "4", &m, Some((0.0, 96000.0))),
            95999
        );
    }

    #[test]
    fn bars_follow_the_time_signatures() {
        // 3/4 at 120: a bar is 1.5 s; from bar 3 (counted from 1) 7/8.
        let m = meter(r#"{"bpm":120,"beats":3,"sigs":[{"bar":3,"beats":7,"unit":8}]}"#);
        assert_eq!(next_line(1.0, "1", &m), Some(72000.0));
        assert_eq!(next_line(72001.0, "1", &m), Some(144000.0));
        // Bar 3 lasts 3.5 quarters (1.75 s).
        assert_eq!(next_line(144001.0, "1", &m), Some(228000.0));
    }

    #[test]
    fn a_loop_phase_from_the_engine_or_the_launch() {
        assert_eq!(phase(1000.0, None, 100.0, 999.0), None);
        assert_eq!(phase(1000.0, None, 100.0, 1050.0), Some(0.5));
        assert_eq!(phase(1000.0, None, 100.0, 1125.0), Some(0.25));
        assert_eq!(phase(1000.0, Some(2000.0), 100.0, 2010.0), Some(0.1));
        assert_eq!(phase(0.0, None, 0.0, 10.0), None);
    }

    #[test]
    fn repeat_lines() {
        assert_eq!(repeat_quant("1", 4.0), [1.0, 1.0]);
        assert_eq!(repeat_quant("1/8", 4.0), [2.0, 0.5]);
        assert_eq!(repeat_quant("none", 4.0), [0.0, 0.0]);
    }

    #[test]
    fn scene_follow_actions_pick_a_scene() {
        let f = |a: &str| SceneFollow {
            on: true,
            time: 4.0,
            a: a.into(),
            b: "none".into(),
            chance_a: 100.0,
            chance_b: 0.0,
        };
        assert_eq!(scene_follow_target(&f("next"), 3, 4, 0.5, 0.5), Some(0));
        assert_eq!(scene_follow_target(&f("previous"), 0, 4, 0.5, 0.5), Some(3));
        assert_eq!(scene_follow_target(&f("stop"), 1, 4, 0.5, 0.5), Some(-1));
        assert_eq!(scene_follow_target(&f("last"), 1, 4, 0.5, 0.5), Some(3));
        assert_eq!(scene_follow_target(&f("any"), 1, 4, 0.5, 0.99), Some(3));
        assert_eq!(scene_follow_target(&f("other"), 1, 4, 0.5, 0.0), Some(2));
        assert_eq!(scene_follow_target(&f("other"), 0, 1, 0.5, 0.0), Some(0));
        assert_eq!(scene_follow_target(&f("none"), 1, 4, 0.5, 0.5), None);
        let mut off = f("next");
        off.on = false;
        assert_eq!(scene_follow_target(&off, 1, 4, 0.5, 0.5), None);
        // B by its chance.
        let mut ab = f("next");
        ab.b = "first".into();
        ab.chance_a = 50.0;
        ab.chance_b = 50.0;
        assert_eq!(scene_follow_target(&ab, 2, 4, 0.75, 0.0), Some(0));
        assert_eq!(scene_follow_target(&ab, 2, 4, 0.25, 0.0), Some(3));
    }

    #[test]
    fn lengths_as_bars_beats_sixteenths() {
        assert_eq!(fmt_bbs(4.0, 4.0), "1.0.0");
        assert_eq!(fmt_bbs(5.25, 4.0), "1.1.1");
        assert_eq!(fmt_bbs(3.5, 3.0), "1.0.2");
        assert_eq!(parse_bbs("2", 4.0), Some(8.0));
        assert_eq!(parse_bbs("1.1.1", 4.0), Some(5.25));
        assert_eq!(parse_bbs("0.3", 4.0), Some(3.0));
        assert_eq!(parse_bbs("x", 4.0), None);
        assert_eq!(parse_bbs("1..2", 4.0), None);
        assert_eq!(fmt_beats(4.0, 4.0), "1 bar");
        assert_eq!(fmt_beats(9.0, 4.0), "2 bars 1 beat");
        assert_eq!(fmt_beats(0.0, 4.0), "0 beats");
    }

    #[test]
    fn meters_from_text() {
        assert_eq!(parse_meter("7/8"), Some((7.0, 8.0)));
        assert_eq!(parse_meter("3"), Some((3.0, 4.0)));
        assert_eq!(parse_meter("5 16"), Some((5.0, 16.0)));
        assert_eq!(parse_meter("7/7"), None);
        assert_eq!(parse_meter("0"), None);
        assert_eq!(parse_meter(""), None);
    }

    #[test]
    fn the_dice_rolls_between_zero_and_one() {
        let mut d = Dice::seeded(7);
        for _ in 0..1000 {
            let x = d.roll();
            assert!((0.0..1.0).contains(&x));
        }
    }
}
