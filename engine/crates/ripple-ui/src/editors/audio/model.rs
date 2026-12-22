//! What the clip view reads of an audio clip ([`ClipInfo`], from the mirror through
//! ripple-song's own `clip_of` and `warp_of`), and the arithmetic it draws and edits with, in
//! plain numbers so it is tested without a screen.
//!
//! The view's axis is the clip's rendered audio (`u`, seconds from the recording's start as the
//! song plays it: through the warp map when warped), so a second of it is a second of the song:
//! `t = at + u - offset`. A recording's own second `s` sits at `u = map⁻¹(s)`.

use ripple_song::cmd::clips::{active_take, clip_of, lerp_map, warp_time_map, Warp};
use ripple_song::js::truthy;
use ripple_song::lite::{clip_envelopes_of, warp_of};
use ripple_song::tempo::TempoMap;
use ripple_song::time::tempo_of;
use ripple_song::{Obj, Song, Value};

/// The warp modes (lite.js WARP_MODES) and their names (devices.js WARP_NAMES).
pub const MODES: [(&str, &str); 6] = [
    ("beats", "Beats"),
    ("tones", "Tones"),
    ("complex", "Complex"),
    ("repitch", "Re-Pitch"),
    ("complexpro", "Complex Pro"),
    ("texture", "Texture"),
];

/// The envelopes an audio clip has (clipenv.js envKeys for an arrangement clip).
pub const ENVELOPES: [(&str, &str); 2] = [("gain", "Clip volume"), ("pan", "Clip pan")];

/// Two warp markers stay this many beats apart (ripple-song warpDrag's gap).
pub const MARKER_GAP: f64 = 1.0 / 64.0;

/// An envelope's point: where (the recording's second), its value, and what else it keeps (a
/// curve), written back as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvPoint {
    pub s: f64,
    pub v: f64,
    pub rest: Vec<Value>,
}

/// An audio clip as the clip view shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipInfo {
    pub id: String,
    /// The item's id as saved (the commands name it so).
    pub id_value: Value,
    pub lane: usize,
    /// On the time scale (s), and its length there.
    pub at: f64,
    pub len: f64,
    /// Where it starts in its rendered audio, and that audio's whole length (s).
    pub offset: f64,
    pub length: f64,
    /// The recording's own length (s), and the rendered audio's length over it.
    pub raw: f64,
    pub stretch: f64,
    /// [rendered second, recording second].
    pub map: Vec<[f64; 2]>,
    pub media: String,
    pub mime: String,
    pub name: String,
    /// The take it plays and how many it has.
    pub take_name: String,
    pub takes: usize,
    pub reversed: bool,
    /// Linear, 0..4.
    pub gain: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    pub warp_on: bool,
    pub bpm: f64,
    pub mode: String,
    /// Beats' transient envelope, Complex Pro's formants, Texture's grain and flux (0..100).
    pub envelope: f64,
    pub formants: f64,
    pub grain: f64,
    pub flux: f64,
    /// Semitones, to the hundredth (Transpose and Detune).
    pub transpose: f64,
    /// (recording second, beat from the recording's start), in order.
    pub markers: Vec<(f64, f64)>,
    /// The song's beat where the recording's beat 0 falls (warped clips).
    pub beat0: f64,
    /// Its envelopes by key (`gain`, `pan`), points on the recording's seconds.
    pub envelopes: Vec<(String, Vec<EnvPoint>)>,
    /// An unlinked envelope's length in beats (None: linked).
    pub env_loop: Option<f64>,
    /// The song's tempo (its first), for an unlinked envelope's length.
    pub song_bpm: f64,
    /// Its groove's id when it has one.
    pub groove: Option<String>,
}

fn id_text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        v => v.to_json(),
    }
}

fn num(v: Option<&Value>, d: f64) -> f64 {
    match v {
        Some(Value::Num(x)) if x.is_finite() => *x,
        _ => d,
    }
}

impl ClipInfo {
    /// The audio clip `id` of the song, if it is one on the time scale.
    pub fn read(song: &Song, id: &str) -> Option<ClipInfo> {
        let item = song
            .items()
            .iter()
            .find(|i| i.get("id").is_some_and(|v| id_text(v) == id))?;
        let empty = Obj::new();
        let room = song.room().as_obj().unwrap_or(&empty);
        ClipInfo::of_item(item, room)
    }

    /// An item as the clip view shows it (None: not an audio clip on the time scale).
    pub fn of_item(item: &Value, room: &Obj) -> Option<ClipInfo> {
        if truthy(item.get("binned")) {
            return None;
        }
        let c = clip_of(item, room)?;
        let w = warp_of(Some(item));
        let take = active_take(item);
        let ts = |k: &str| take.and_then(|t| t.get(k)).and_then(Value::as_str);
        let name = item
            .get("text")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| ts("name"))
            .unwrap_or("Recording");
        let trim_start = num(item.get("trim").and_then(|t| t.get("start")), 0.0).clamp(0.0, c.raw);
        let tm = TempoMap::of_room(room);
        let beat0 = if c.warp.on {
            tm.beat_at(c.at) - c.warp.beat(trim_start)
        } else {
            tm.beat_at(c.at)
        };
        let wn = |k: &str, d: f64| num(w.get(k), d);
        let envelopes = clip_envelopes_of(item.get("envelopes"))
            .iter()
            .map(|(k, list)| {
                let pts = list
                    .as_arr()
                    .map(|a| {
                        a.iter()
                            .filter_map(|p| {
                                let p = p.as_arr()?;
                                Some(EnvPoint {
                                    s: num(p.first(), 0.0),
                                    v: num(p.get(1), 0.0),
                                    rest: p.iter().skip(2).cloned().collect(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                (k.clone(), pts)
            })
            .collect();
        let env_loop = match item.get("envLoop") {
            Some(Value::Num(x)) if x.is_finite() && *x > 0.0 => {
                Some((x.clamp(1.0 / 16.0, 1024.0) * 1000.0).round() / 1000.0)
            }
            _ => None,
        };
        let song_bpm = num(tempo_of(room.get("tempo")).get("bpm"), 120.0);
        Some(ClipInfo {
            id: id_text(&c.id),
            id_value: c.id.clone(),
            lane: c.lane.max(0.0) as usize,
            at: c.at,
            len: c.len,
            offset: c.offset,
            length: c.length,
            raw: c.raw,
            stretch: c.stretch,
            map: c.map.clone(),
            media: ts("media").unwrap_or("").to_string(),
            mime: ts("mime").unwrap_or("audio/wav").to_string(),
            name: name.chars().take(80).collect(),
            take_name: ts("name").unwrap_or("").to_string(),
            takes: item
                .get("takes")
                .and_then(Value::as_arr)
                .map_or(0, |a| a.len()),
            reversed: truthy(item.get("reversed")),
            gain: num(item.get("gain"), 1.0).clamp(0.0, 4.0),
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            warp_on: c.warp.on,
            bpm: c.warp.bpm,
            mode: w
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("tones")
                .to_string(),
            envelope: wn("envelope", 100.0),
            formants: wn("formants", 100.0),
            grain: wn("grain", 40.0),
            flux: wn("flux", 0.0),
            transpose: wn("transpose", 0.0),
            markers: c.warp.markers.clone(),
            beat0,
            envelopes,
            env_loop,
            song_bpm,
            groove: item.get("groove").and_then(Value::as_str).map(String::from),
        })
    }

    /// The rendered second where the recording's second `s` plays.
    pub fn u_of_s(&self, s: f64) -> f64 {
        lerp_map(&self.map, s, 1, 0)
    }
    /// The recording's second at rendered second `u`.
    pub fn s_of_u(&self, u: f64) -> f64 {
        lerp_map(&self.map, u, 0, 1)
    }
    /// The song's time at rendered second `u`, and back.
    pub fn t_of_u(&self, u: f64) -> f64 {
        self.at + u - self.offset
    }
    pub fn u_of_t(&self, t: f64) -> f64 {
        t - self.at + self.offset
    }
    /// Where the clip ends in its rendered audio.
    pub fn end_u(&self) -> f64 {
        self.offset + self.len
    }
    /// Warp marker `i`'s rendered second.
    pub fn marker_u(&self, i: usize) -> Option<f64> {
        self.markers.get(i).map(|m| self.u_of_s(m.0))
    }
    /// The beats warp marker `i` may move between (ripple-song warpDrag's lo and hi).
    pub fn marker_limits(&self, i: usize) -> (f64, f64) {
        let lo = i
            .checked_sub(1)
            .and_then(|k| self.markers.get(k))
            .map_or(f64::NEG_INFINITY, |m| m.1 + MARKER_GAP);
        let hi = self
            .markers
            .get(i + 1)
            .map_or(f64::INFINITY, |m| m.1 - MARKER_GAP);
        (lo, hi)
    }
    /// The recording's beat at the song's time `t` (where a marker dragged there goes).
    pub fn beat_of_t(&self, tm: &TempoMap, t: f64) -> f64 {
        tm.beat_at(t) - self.beat0
    }
    /// The song's time at the recording's beat `b`.
    pub fn t_of_beat(&self, tm: &TempoMap, b: f64) -> f64 {
        tm.time_at(self.beat0 + b)
    }
    /// The warp map with marker `i` moved to beat `b` (what a drag shows before it lets go).
    pub fn map_with_marker(&self, tm: &TempoMap, i: usize, b: f64) -> Vec<[f64; 2]> {
        let mut w = Warp {
            on: true,
            bpm: self.bpm,
            markers: self.markers.clone(),
        };
        if let Some(m) = w.markers.get_mut(i) {
            m.1 = b;
        }
        warp_time_map(&w, self.raw, tm, self.beat0)
    }
    /// Whether the mode shifts pitch on its own (devices.js: Transpose in Beats, Complex,
    /// Complex Pro and Texture; Tones and Re-Pitch have none).
    pub fn transposable(&self) -> bool {
        transposable(&self.mode)
    }
    /// An envelope's points (none: empty).
    pub fn envelope(&self, key: &str) -> &[EnvPoint] {
        self.envelopes
            .iter()
            .find(|(k, _)| k == key)
            .map_or(&[], |(_, p)| p.as_slice())
    }
    /// An unlinked envelope's length in the recording's seconds (clipenv.js envLoopUnits).
    pub fn env_loop_seconds(&self) -> Option<f64> {
        let l = self.env_loop?;
        Some(l * 60.0 / self.song_bpm.max(1.0) / self.stretch.max(1e-9))
    }
    /// The clip's length in beats of the song's tempo, to a quarter (an envelope unlinked
    /// starts there: clipenv.js).
    pub fn len_beats(&self) -> f64 {
        ((self.len / (60.0 / self.song_bpm.max(1.0))) * 4.0)
            .round()
            .max(1.0)
            / 4.0
    }
}

/// Whether a mode has Transpose and Detune.
pub fn transposable(mode: &str) -> bool {
    matches!(mode, "beats" | "complex" | "complexpro" | "texture")
}

/// A mode's name.
pub fn mode_name(mode: &str) -> &'static str {
    MODES
        .iter()
        .find(|(k, _)| *k == mode)
        .map_or("Tones", |(_, n)| n)
}

/// A transposition (semitones, to the hundredth) as Live's Transpose and Detune: whole
/// semitones and cents (-50..50).
pub fn split_transpose(tr: f64) -> (f64, f64) {
    let semis = tr.round();
    let cents = ((tr - semis) * 100.0).round();
    (semis, cents)
}

/// Transpose and Detune as the song keeps them: semitones to the hundredth, -48..48.
pub fn join_transpose(semis: f64, cents: f64) -> f64 {
    ((semis.round() + cents.round() / 100.0).clamp(-48.0, 48.0) * 100.0).round() / 100.0
}

/// Where an envelope's value sits, 0 (bottom) to 1 (top): volume on a dB scale from -60 dB to
/// the clip's own level, pan from left to right (clipenv.js envY).
pub fn env_y(key: &str, v: f64) -> f64 {
    if key == "gain" {
        if v <= 0.0 {
            0.0
        } else {
            ((20.0 * v.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
        }
    } else {
        (v.clamp(-1.0, 1.0) + 1.0) / 2.0
    }
}

/// And back (clipenv.js envValue).
pub fn env_value(key: &str, y: f64) -> f64 {
    let y = y.clamp(0.0, 1.0);
    if key == "gain" {
        if y <= 0.001 {
            0.0
        } else {
            (10f64.powf((y * 60.0 - 60.0) / 20.0) * 10000.0).round() / 10000.0
        }
    } else {
        ((y * 2.0 - 1.0) * 1000.0).round() / 1000.0
    }
}

/// A value as the envelope's readout says it (clipenv.js envText).
pub fn env_text(key: &str, v: f64) -> String {
    if key == "gain" {
        if v <= 0.0 {
            "-inf dB".into()
        } else {
            format!("{:.1} dB", 20.0 * v.log10())
        }
    } else if v == 0.0 {
        "C".into()
    } else {
        format!(
            "{}{}",
            (v.abs() * 50.0).round(),
            if v < 0.0 { "L" } else { "R" }
        )
    }
}

/// The value an envelope with no points plays (the clip's own: 0 dB, centre).
pub fn env_default(key: &str) -> f64 {
    if key == "gain" {
        1.0
    } else {
        0.0
    }
}

/// An envelope's points as the song keeps them ([s, v, ...]).
pub fn env_value_list(pts: &[EnvPoint]) -> Value {
    Value::Arr(
        pts.iter()
            .map(|p| {
                let mut a = vec![
                    Value::Num((p.s.max(0.0) * 1e6).round() / 1e6),
                    Value::Num(p.v),
                ];
                a.extend(p.rest.iter().cloned());
                Value::Arr(a)
            })
            .collect(),
    )
}

/// Texture's grain size readout (stretch.rs texture_grain: 10 ms at 0, 250 ms at 100).
pub fn grain_ms(v: f64) -> f64 {
    (10.0 * 25f64.powf(v / 100.0)).round()
}

/// A length as `m:ss.mmm`.
pub fn length_text(s: f64) -> String {
    let s = s.max(0.0);
    let ms = (s * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", ms / 60_000, (ms / 1000) % 60, ms % 1000)
}

/// A fade's readout.
pub fn ms_text(s: f64) -> String {
    if s < 1.0 {
        format!("{} ms", (s * 1000.0).round())
    } else {
        format!("{s:.2} s")
    }
}

/// The signed semitones readout (`+3 st`).
pub fn st_text(v: f64) -> String {
    format!("{}{} st", if v > 0.0 { "+" } else { "" }, v.round())
}

/// The signed cents readout (`-12 ct`).
pub fn ct_text(v: f64) -> String {
    format!("{}{} ct", if v > 0.0 { "+" } else { "" }, v.round())
}

/// The zoom (points a second) that shows `seconds` across `width` points, within the view's
/// limits.
pub fn fit_pps(seconds: f64, width: f32) -> f64 {
    (width.max(10.0) as f64 / seconds.max(0.01)).clamp(MIN_PPS, MAX_PPS)
}

/// The closest and widest zoom (points a second).
pub const MIN_PPS: f64 = 0.05;
pub const MAX_PPS: f64 = 4000.0;

/// The left edge's rendered second after zooming by `factor` round the point at `x` (points
/// from the left), keeping what was under it there.
pub fn zoom_round(u0: f64, pps: f64, factor: f64, x: f32) -> (f64, f64) {
    let next = (pps * factor).clamp(MIN_PPS, MAX_PPS);
    let under = u0 + x as f64 / pps;
    (under - x as f64 / next, next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn song() -> Song {
        let mut s = Song::new_song("Clip view", 1_765_000_000_000.0, 1);
        s.apply(
            &parse(r#"{"cmd":"addClip","lane":0,"at":2,"media":"m-a","seconds":8,"text":"Loop","warp":{"on":true,"bpm":120}}"#)
                .unwrap(),
        )
        .unwrap();
        s
    }

    fn first(s: &Song) -> ClipInfo {
        let id = s
            .items()
            .iter()
            .find(|i| i.get("at").is_some())
            .and_then(|i| i.get("id"))
            .map(id_text)
            .unwrap();
        ClipInfo::read(s, &id).unwrap()
    }

    #[test]
    fn reads_a_warped_clip() {
        let s = song();
        let c = first(&s);
        assert!(c.warp_on);
        assert_eq!(c.bpm, 120.0);
        assert_eq!(c.mode, "tones");
        assert_eq!(c.at, 2.0);
        assert!((c.len - 8.0).abs() < 1e-9);
        assert_eq!(c.media, "m-a");
        // At 120 bpm the song plays it as recorded: u and s agree.
        assert!((c.u_of_s(3.0) - 3.0).abs() < 1e-9);
        assert!((c.t_of_u(c.u_of_t(5.5)) - 5.5).abs() < 1e-12);
        // Beat 0 of the recording is the song's beat 4 (2 s at 120 bpm).
        assert!((c.beat0 - 4.0).abs() < 1e-9);
    }

    #[test]
    fn marker_limits_and_preview() {
        let mut s = song();
        let c = first(&s);
        for sec in [2.0, 4.0, 6.0] {
            let cmd = format!(
                r#"{{"cmd":"addWarpMarker","id":{},"s":{sec}}}"#,
                c.id_value.to_json()
            );
            s.apply(&parse(&cmd).unwrap()).unwrap();
        }
        let c = first(&s);
        // The first marker added puts one on the recording's start too.
        assert_eq!(c.markers.len(), 4);
        assert_eq!(c.markers[0].0, 0.0);
        let (lo, hi) = c.marker_limits(2);
        assert!((lo - (c.markers[1].1 + MARKER_GAP)).abs() < 1e-12);
        assert!((hi - (c.markers[3].1 - MARKER_GAP)).abs() < 1e-12);
        assert_eq!(c.marker_limits(0).0, f64::NEG_INFINITY);
        assert_eq!(c.marker_limits(3).1, f64::INFINITY);
        // Moving the middle marker a beat later: the recording's 4 s now plays a half second
        // later.
        let tm = TempoMap::of_room(s.room().as_obj().unwrap());
        let map = c.map_with_marker(&tm, 2, c.markers[2].1 + 1.0);
        assert!((lerp_map(&map, 4.0, 1, 0) - 4.5).abs() < 1e-6);
    }

    #[test]
    fn transpose_and_detune() {
        assert_eq!(split_transpose(3.25), (3.0, 25.0));
        assert_eq!(split_transpose(-1.3), (-1.0, -30.0));
        assert_eq!(split_transpose(2.6), (3.0, -40.0));
        assert_eq!(join_transpose(3.0, 25.0), 3.25);
        assert_eq!(join_transpose(-1.0, -30.0), -1.3);
        assert_eq!(join_transpose(48.0, 50.0), 48.0);
        assert!(transposable("beats") && !transposable("tones") && !transposable("repitch"));
        assert_eq!(mode_name("complexpro"), "Complex Pro");
    }

    #[test]
    fn envelope_scales_round_trip() {
        assert_eq!(env_y("gain", 1.0), 1.0);
        assert_eq!(env_y("gain", 0.0), 0.0);
        assert!((env_y("gain", 0.5) - (1.0 - 6.0206 / 60.0)).abs() < 1e-3);
        assert_eq!(env_value("gain", 1.0), 1.0);
        assert_eq!(env_value("gain", 0.0), 0.0);
        assert_eq!(env_value("pan", 0.5), 0.0);
        assert_eq!(env_value("pan", 1.0), 1.0);
        assert_eq!(env_text("gain", 0.0), "-inf dB");
        assert_eq!(env_text("gain", 1.0), "0.0 dB");
        assert_eq!(env_text("pan", -0.5), "25L");
        assert_eq!(env_text("pan", 0.0), "C");
        let pts = vec![EnvPoint {
            s: 1.5,
            v: 0.5,
            rest: vec![Value::Num(0.3)],
        }];
        assert_eq!(env_value_list(&pts).to_json(), "[[1.5,0.5,0.3]]");
    }

    #[test]
    fn readouts_and_zoom() {
        assert_eq!(length_text(600.0), "10:00.000");
        assert_eq!(length_text(61.5), "1:01.500");
        assert_eq!(ms_text(0.25), "250 ms");
        assert_eq!(ms_text(1.5), "1.50 s");
        assert_eq!(grain_ms(0.0), 10.0);
        assert_eq!(grain_ms(100.0), 250.0);
        assert_eq!(st_text(3.0), "+3 st");
        assert_eq!(ct_text(-12.0), "-12 ct");
        assert_eq!(fit_pps(10.0, 1000.0), 100.0);
        let (u0, pps) = zoom_round(0.0, 100.0, 2.0, 500.0);
        assert_eq!(pps, 200.0);
        assert!((u0 + 500.0 / 200.0 - 5.0).abs() < 1e-12);
    }
}
