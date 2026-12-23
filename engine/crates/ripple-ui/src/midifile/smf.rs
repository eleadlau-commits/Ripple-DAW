//! Standard MIDI Files (the MMA's "Standard MIDI Files 1.0"), a port of the page's
//! `app/web/lite/smf.js`: reading type 0 and 1 into parts of notes and controllers with the
//! file's tempo map and time signatures, and writing type 1 (a conductor track with the tempo
//! map, then a track a part). Plain functions on bytes; `tests` holds smf.test.mjs's cases.
//!
//! Beats are quarter notes from bar one, as the song counts them (core/lite.js).

use ripple_song::js::round;
use ripple_song::json::{Obj, Value};
use ripple_song::tempo::{ramp_beats, TempoMap};

// ---- Reading ----

/// What an event is (smf.js parseSmf's `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    On,
    Off,
    Cc,
    Bend,
    Press,
    Program,
}

/// One channel event: at `tick`, on channel `ch` (0..15); `a` the key, controller, pressure or
/// program (a bend: -8192..8191), `b` the velocity or value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub tick: u64,
    pub kind: Kind,
    pub ch: u8,
    pub a: i32,
    pub b: i32,
}

/// A track chunk: its name (the first Track Name), its events and the tick it ends on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub name: String,
    pub events: Vec<Event>,
    pub end: u64,
}

/// A time signature event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SigEvent {
    pub tick: u64,
    pub num: u32,
    pub den: f64,
}

/// A file read: smf.js parseSmf's `{ format, ppq, smpte, tracks, tempos, sigs }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Smf {
    pub format: u16,
    /// Ticks a quarter note (None for SMPTE time).
    pub ppq: Option<u32>,
    /// SMPTE time: frames a second and ticks a frame.
    pub smpte: Option<(f64, u32)>,
    pub tracks: Vec<Track>,
    /// (tick, microseconds a quarter note).
    pub tempos: Vec<(u64, u32)>,
    pub sigs: Vec<SigEvent>,
}

/// TextDecoder('latin1') is windows-1252: 0x80..0x9F are its own characters.
fn cp1252(b: u8) -> char {
    const HIGH: [u16; 32] = [
        0x20ac, 0x81, 0x201a, 0x192, 0x201e, 0x2026, 0x2020, 0x2021, 0x2c6, 0x2030, 0x160, 0x2039,
        0x152, 0x8d, 0x17d, 0x8f, 0x90, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014,
        0x2dc, 0x2122, 0x161, 0x203a, 0x153, 0x9d, 0x17e, 0x178,
    ];
    if (0x80..0xa0).contains(&b) {
        char::from_u32(HIGH[(b - 0x80) as usize] as u32).unwrap_or(b as char)
    } else {
        b as char
    }
}

/// JS `String.prototype.trim`'s white space (not U+0085, which Rust's trim takes too).
fn js_trim(s: &str) -> &str {
    let ws = |c: char| c.is_whitespace() && c != '\u{85}' || c == '\u{feff}';
    s.trim_matches(ws)
}

/// smf.js parseSmf: a file's tracks, events, tempos and time signatures. An error people can
/// read on a file that isn't one.
pub fn parse_smf(b: &[u8]) -> Result<Smf, String> {
    let byte = |i: usize| b.get(i).copied().unwrap_or(0);
    let tag = |at: usize| -> [u8; 4] { [byte(at), byte(at + 1), byte(at + 2), byte(at + 3)] };
    let u32be = |at: usize| u32::from_be_bytes(tag(at)) as usize;
    let u32le = |at: usize| u32::from_le_bytes(tag(at)) as usize;
    let u16be = |at: usize| u16::from_be_bytes([byte(at), byte(at + 1)]);
    // A RIFF-wrapped file (RMID) holds the SMF in its 'data' chunk.
    let mut at = 0usize;
    if b.len() >= 12 && &tag(0) == b"RIFF" && &tag(8) == b"RMID" {
        at = 12;
        while at + 8 <= b.len() && &tag(at) != b"data" {
            let n = u32le(at + 4);
            at += 8 + n + (n & 1);
        }
        at += 8;
    }
    if at + 14 > b.len() || &tag(at) != b"MThd" {
        return Err("not a MIDI file".into());
    }
    let hlen = u32be(at + 4);
    let format = u16be(at + 8);
    let count = u16be(at + 10) as usize;
    let division = u16be(at + 12);
    if format > 2 {
        return Err(format!("MIDI file type {format} isn't supported"));
    }
    if format == 2 {
        return Err(
            "MIDI file type 2 (independent patterns) isn't supported: save it as type 0 or 1"
                .into(),
        );
    }
    let smpte = (division & 0x8000 != 0).then(|| {
        let fps = -((division >> 8) as u8 as i8 as i32);
        (
            if fps == 29 { 29.97 } else { fps as f64 },
            (division & 0xff) as u32,
        )
    });
    let ppq = smpte
        .is_none()
        .then_some(if division == 0 { 480 } else { division as u32 });
    at += 8 + hlen;
    let mut tracks = Vec::new();
    let mut tempos: Vec<(u64, u32)> = Vec::new();
    let mut sigs: Vec<SigEvent> = Vec::new();
    while at + 8 <= b.len() && tracks.len() < count + 16 {
        let id = tag(at);
        let len = u32be(at + 4);
        let start = at + 8;
        let end = b.len().min(start + len);
        at = start + len;
        if &id != b"MTrk" {
            continue; // an unknown chunk is skipped, as the standard says
        }
        let mut track = Track::default();
        let mut p = start;
        let mut tick = 0u64;
        let mut status = 0u8;
        let vlq = |p: &mut usize| -> u64 {
            let mut v: u64 = 0;
            for _ in 0..4 {
                if *p >= end {
                    break;
                }
                let c = b[*p];
                *p += 1;
                v = (v << 7) | (c & 0x7f) as u64;
                if c & 0x80 == 0 {
                    break;
                }
            }
            v
        };
        while p < end {
            tick += vlq(&mut p);
            if p >= end {
                break;
            }
            let mut s = b[p];
            if s & 0x80 != 0 {
                p += 1;
            } else if status == 0 {
                break;
            } else {
                s = status; // running status
            }
            if s == 0xff {
                let ty = byte(p);
                p += 1;
                let n = vlq(&mut p) as usize;
                let data = &b[p.min(end)..end.min(p + n).max(p.min(end))];
                let d = |i: usize| data.get(i).copied().unwrap_or(0) as u32;
                p += n;
                if ty == 0x2f {
                    break;
                }
                if ty == 0x51 && n >= 3 {
                    tempos.push((tick, (d(0) << 16) | (d(1) << 8) | d(2)));
                } else if ty == 0x58 && n >= 2 {
                    sigs.push(SigEvent {
                        tick,
                        num: d(0),
                        den: 2f64.powi(d(1) as i32),
                    });
                } else if ty == 0x03 && track.name.is_empty() {
                    let text: String = data.iter().map(|&c| cp1252(c)).collect();
                    track.name = js_trim(&text.replace('\0', "")).to_string();
                }
                status = 0;
                continue;
            }
            if s == 0xf0 || s == 0xf7 {
                p += vlq(&mut p) as usize;
                status = 0;
                continue;
            }
            if s >= 0xf1 {
                p += match s {
                    0xf2 => 2,
                    0xf3 | 0xf1 => 1,
                    _ => 0,
                };
                continue;
            }
            status = s;
            let hi = s & 0xf0;
            let ch = s & 0x0f;
            let a = (byte(p) & 0x7f) as i32;
            p += 1;
            let two = hi != 0xc0 && hi != 0xd0;
            let v = if two {
                p += 1;
                (byte(p - 1) & 0x7f) as i32
            } else {
                0
            };
            let ev = |kind, a, b| Event {
                tick,
                kind,
                ch,
                a,
                b,
            };
            match hi {
                0x90 if v > 0 => track.events.push(ev(Kind::On, a, v)),
                0x80 | 0x90 => track.events.push(ev(Kind::Off, a, v)),
                0xb0 => track.events.push(ev(Kind::Cc, a, v)),
                0xe0 => track.events.push(ev(Kind::Bend, ((v << 7) | a) - 8192, 0)),
                0xd0 => track.events.push(ev(Kind::Press, a, 0)),
                0xc0 => track.events.push(ev(Kind::Program, a, 0)),
                _ => {}
            }
        }
        track.end = tick;
        tracks.push(track);
    }
    if tracks.is_empty() {
        return Err("the MIDI file has no tracks".into());
    }
    tempos.sort_by_key(|t| t.0);
    sigs.sort_by_key(|s| s.tick);
    Ok(Smf {
        format,
        ppq,
        smpte,
        tracks,
        tempos,
        sigs,
    })
}

fn round6(x: f64) -> f64 {
    round(x * 1e6) / 1e6
}

/// smf.js roundBpm: a tempo as round as the file allows (the fewest decimals within a part in
/// five million).
pub fn round_bpm(bpm: f64) -> f64 {
    for k in [1.0, 10.0, 100.0, 1000.0] {
        let r = round(bpm * k) / k;
        if (r - bpm).abs() <= bpm * 2e-7 {
            return r;
        }
    }
    bpm
}

/// A tempo point of the song: from beat `b`, `bpm`, gliding to the next when `ramp`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub b: f64,
    pub bpm: f64,
    pub ramp: bool,
}

/// smf.js fileTempo: a file's tempo events (beat, µs a beat) as the song's tempo points, the
/// first at beat 0. Runs of steps within a microsecond are one tempo; four or more evenly
/// spaced steps a quarter beat or shorter on a line are a ramp.
pub fn file_tempo(events: &[(f64, u32)]) -> Vec<Point> {
    let mut evs: Vec<(f64, f64)> = events
        .iter()
        .filter(|e| e.1 > 0)
        .map(|e| (e.0, e.1 as f64))
        .collect();
    evs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if evs.is_empty() || evs[0].0 > 0.0 {
        let u = if evs.first().is_some_and(|e| e.0 > 0.0) {
            evs[0].1
        } else {
            500000.0
        };
        evs.insert(0, (0.0, u));
    }
    struct Run {
        b: f64,
        u0: f64,
        items: Vec<(f64, f64)>,
    }
    let mut runs: Vec<Run> = Vec::new();
    for e in evs {
        match runs.last_mut() {
            Some(r) if (e.1 - r.u0).abs() <= 1.0 => r.items.push(e),
            Some(r) if e.0 == r.b => {
                r.u0 = e.1;
                r.items = vec![e];
            }
            _ => runs.push(Run {
                b: e.0,
                u0: e.1,
                items: vec![e],
            }),
        }
    }
    struct Pt {
        b: f64,
        bpm: f64,
        len: f64,
    }
    let mut pts: Vec<Pt> = runs
        .iter()
        .enumerate()
        .map(|(i, r)| match runs.get(i + 1) {
            None => {
                let exact = 60e6 / r.u0;
                let bpm = [1.0, 10.0, 100.0, 1000.0]
                    .iter()
                    .map(|k| round(exact * k) / k)
                    .find(|x| round(60e6 / x) == r.u0)
                    .unwrap_or(exact);
                Pt {
                    b: r.b,
                    bpm,
                    len: f64::INFINITY,
                }
            }
            Some(next) => {
                let mut us = 0.0;
                for (j, e) in r.items.iter().enumerate() {
                    let to = r.items.get(j + 1).map_or(next.b, |x| x.0);
                    us += e.1 * (to - e.0);
                }
                Pt {
                    b: r.b,
                    bpm: (60e6 * (next.b - r.b)) / us,
                    len: next.b - r.b,
                }
            }
        })
        .collect();
    let mut out: Vec<Point> = Vec::new();
    let mut i = 0;
    while i < pts.len() {
        let h = pts[i].len;
        let mut j = i;
        if h <= 0.25 {
            while j + 1 < pts.len() && (pts[j + 1].len - h).abs() < 1e-6 {
                j += 1;
            }
        }
        if j - i >= 3 {
            // A least-squares line through each step's tempo at its middle.
            let xs: Vec<f64> = (i..=j).map(|q| pts[q].b + h / 2.0).collect();
            let ys: Vec<f64> = (i..=j).map(|q| pts[q].bpm).collect();
            let n = xs.len() as f64;
            let mx = xs.iter().fold(0.0, |a, x| a + x) / n;
            let my = ys.iter().fold(0.0, |a, y| a + y) / n;
            let (mut sxy, mut sxx) = (0.0, 0.0);
            for q in 0..xs.len() {
                sxy += (xs[q] - mx) * (ys[q] - my);
                sxx += (xs[q] - mx).powi(2);
            }
            let k = sxy / sxx;
            let at = |x: f64| my + k * (x - mx);
            if ys.iter().zip(&xs).all(|(y, x)| (y - at(*x)).abs() < 0.01) {
                let end = pts[j].b + h;
                out.push(Point {
                    b: pts[i].b,
                    bpm: round_bpm(at(pts[i].b)),
                    ramp: true,
                });
                let bpm = round_bpm(at(end));
                // The ramp ends on the next tempo; a step to another tempo there stays a step.
                match pts.get_mut(j + 1) {
                    Some(after) if (after.bpm - bpm).abs() <= 0.01 => after.bpm = bpm,
                    _ => out.push(Point {
                        b: end,
                        bpm,
                        ramp: false,
                    }),
                }
                i = j + 1;
                continue;
            }
        }
        out.push(Point {
            b: pts[i].b,
            bpm: round_bpm(pts[i].bpm),
            ramp: false,
        });
        i += 1;
    }
    // The same tempo twice running is one.
    let keep: Vec<bool> = (0..out.len())
        .map(|i| i == 0 || out[i].ramp || out[i - 1].ramp || out[i].bpm != out[i - 1].bpm)
        .collect();
    out.iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(p, _)| Point {
            b: round6(p.b),
            bpm: p.bpm.clamp(20.0, 999.0),
            ramp: p.ramp,
        })
        .collect()
}

// ---- Meters (core/lite.js meterUnit, meterBeats, barQuarters) ----

const METER_UNITS: [f64; 5] = [1.0, 2.0, 4.0, 8.0, 16.0];
/// lite.js meterUnit: 1, 2, 4, 8 or 16, the nearest (none: 4).
pub fn meter_unit(v: f64) -> u32 {
    if v.is_nan() || v <= 0.0 {
        return 4;
    }
    METER_UNITS.iter().fold(4.0, |best: f64, &x| {
        if (x / v).log2().abs() < (best / v).log2().abs() {
            x
        } else {
            best
        }
    }) as u32
}
/// lite.js meterBeats: 1 to 32.
fn meter_beats(v: f64) -> u32 {
    if v.is_nan() {
        return 4;
    }
    round(v).clamp(1.0, 32.0) as u32
}
fn bar_quarters(beats: u32, unit: u32) -> f64 {
    (beats as f64 * 4.0) / unit as f64
}

/// A part of a file: smf.js smfToSong's track.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub channel: u8,
    /// (pitch, beat, length, velocity).
    pub notes: Vec<(i32, f64, f64, i32)>,
    /// Controller lanes in the order first met: (lane, [(beat, value)]).
    pub cc: Vec<(String, Vec<(f64, f64)>)>,
    pub first: f64,
    pub last: f64,
}

/// What a file brings: smf.js smfToSong's `{ tempo, tracks, notes, warnings }`.
#[derive(Clone, Debug, PartialEq)]
pub struct FileSong {
    /// The song's tempo fields (`{bpm, beats, unit, ramp, points, sigs}`), None without any.
    pub tempo: Option<Value>,
    pub tracks: Vec<Part>,
    pub notes: usize,
    pub warnings: Vec<String>,
}

fn obj(fields: Vec<(&str, Value)>) -> Value {
    let mut o = Obj::new();
    for (k, v) in fields {
        o.insert(k, v);
    }
    Value::Obj(o)
}

/// Notes held on one key, first pressed first: (p, t, v).
type Held = std::collections::VecDeque<(i32, f64, i32)>;

/// smf.js smfToSong: a type 0 file's channels become parts of their own; a type 1 file's
/// tracks with notes are its parts.
pub fn smf_to_song(smf: &Smf, file_name: &str) -> FileSong {
    let mut warnings: Vec<String> = Vec::new();
    let beat_of = |tick: u64| -> f64 {
        match (smf.ppq, smf.smpte) {
            (Some(ppq), _) => round6(tick as f64 / ppq as f64),
            (None, Some((fps, tpf))) => round6((tick as f64 / (fps * tpf as f64)) * 2.0),
            _ => 0.0,
        }
    };
    let mut tempo = None;
    if let Some(ppq) = smf
        .ppq
        .filter(|_| !smf.tempos.is_empty() || !smf.sigs.is_empty())
    {
        let ev: Vec<(f64, u32)> = smf
            .tempos
            .iter()
            .map(|t| (t.0 as f64 / ppq as f64, t.1))
            .collect();
        let pts = file_tempo(&ev);
        // Time signatures as they are: bars counted through the signatures before.
        let mut sigs: Vec<Value> = Vec::new();
        let mut sig_bars: Vec<f64> = Vec::new();
        let (mut first, mut bar_at0, mut beat_at0, mut per) = ((4u32, 4u32), 0.0, 0.0, 4.0);
        for s in &smf.sigs {
            let m = (s.num.clamp(1, 32), meter_unit(s.den));
            if m.0 != s.num || m.1 as f64 != s.den {
                warnings.push(format!("{}/{} is kept as {}/{}", s.num, s.den, m.0, m.1));
            }
            let q = bar_quarters(m.0, m.1);
            let b = beat_of(s.tick);
            if b <= 0.0 {
                first = m;
                per = q;
                continue;
            }
            let bars = round((b - beat_at0) / per);
            if ((b - beat_at0) / per - bars).abs() > 1e-6 {
                warnings
                    .push("a time signature off the bar line is moved to the nearest bar".into());
            }
            let bar = bar_at0 + bars;
            beat_at0 += bars * per;
            bar_at0 = bar;
            per = q;
            let mut f = vec![
                ("bar", Value::Num(bar + 1.0)),
                ("beats", Value::Num(m.0 as f64)),
            ];
            if m.1 != 4 {
                f.push(("unit", Value::Num(m.1 as f64)));
            }
            let sig = obj(f);
            if sig_bars.last() == Some(&(bar + 1.0)) {
                *sigs.last_mut().expect("a sig") = sig;
            } else {
                sigs.push(sig);
                sig_bars.push(bar + 1.0);
            }
        }
        let points: Vec<Value> = pts[1..]
            .iter()
            .map(|p| {
                let mut f = vec![("b", Value::Num(p.b)), ("bpm", Value::Num(p.bpm))];
                if p.ramp {
                    f.push(("ramp", Value::Bool(true)));
                }
                obj(f)
            })
            .collect();
        let sigs: Vec<Value> = sigs
            .into_iter()
            .zip(sig_bars)
            .filter(|(_, bar)| *bar >= 2.0)
            .map(|(s, _)| s)
            .collect();
        tempo = Some(obj(vec![
            ("bpm", Value::Num(pts[0].bpm)),
            ("beats", Value::Num(first.0 as f64)),
            ("unit", Value::Num(first.1 as f64)),
            ("ramp", Value::Bool(pts[0].ramp)),
            ("points", Value::Arr(points)),
            ("sigs", Value::Arr(sigs)),
        ]));
    } else if smf.smpte.is_some() {
        warnings.push("SMPTE time: placed at 120 bpm".into());
    }
    // The parts: type 0 by channel, type 1 by track (a track's channels kept together).
    let mut parts: Vec<(String, u8, Vec<Event>)> = Vec::new();
    if smf.format == 0 {
        let t = &smf.tracks[0];
        let mut chans: Vec<u8> = t
            .events
            .iter()
            .filter(|e| e.kind == Kind::On)
            .map(|e| e.ch)
            .collect();
        chans.sort_unstable();
        chans.dedup();
        let base = if t.name.is_empty() {
            file_name
        } else {
            &t.name
        };
        for &ch in &chans {
            let name = if chans.len() > 1 {
                format!("{base} {}", ch + 1)
            } else {
                base.to_string()
            };
            let evs = t.events.iter().filter(|e| e.ch == ch).copied().collect();
            parts.push((name, ch, evs));
        }
    } else {
        for (i, t) in smf.tracks.iter().enumerate() {
            if let Some(on) = t.events.iter().find(|e| e.kind == Kind::On) {
                let name = if t.name.is_empty() {
                    format!("{file_name} {i}")
                } else {
                    t.name.clone()
                };
                parts.push((name, on.ch, t.events.clone()));
            }
        }
    }
    let mut count = 0;
    let mut tracks = Vec::new();
    for (name, channel, events) in parts {
        let mut notes: Vec<(i32, f64, f64, i32)> = Vec::new();
        // Notes held, by channel and key in the order first pressed: (key, [(p, t, v)]).
        let mut open: Vec<(u32, Held)> = Vec::new();
        let mut cc: Vec<(String, Vec<(f64, f64)>)> = Vec::new();
        let end = events.iter().map(|e| e.tick).max().unwrap_or(0);
        let mut put = |lane: String, t: f64, v: f64| {
            let i = match cc.iter().position(|(k, _)| *k == lane) {
                Some(i) => i,
                None => {
                    cc.push((lane, Vec::new()));
                    cc.len() - 1
                }
            };
            let list = &mut cc[i].1;
            let prev = list.last().copied();
            if let Some(p) = prev {
                if p.1 == v {
                    return;
                }
                // Controllers step: the line holds its value until the next one.
                if t > p.0 {
                    list.push((t, p.1));
                }
                if p.0 == t {
                    list.last_mut().expect("a point").1 = v;
                    return;
                }
            }
            list.push((t, v));
        };
        for e in &events {
            let t = beat_of(e.tick);
            match e.kind {
                Kind::On => {
                    let key = e.ch as u32 * 128 + e.a as u32;
                    match open.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, q)) => q.push_back((e.a, t, e.b)),
                        None => open.push((key, [(e.a, t, e.b)].into())),
                    }
                }
                Kind::Off => {
                    let key = e.ch as u32 * 128 + e.a as u32;
                    // First on, first off.
                    if let Some(n) = open
                        .iter_mut()
                        .find(|(k, _)| *k == key)
                        .and_then(|(_, q)| q.pop_front())
                    {
                        let d = (1.0f64 / 64.0).max(round6(beat_of(e.tick) - n.1));
                        notes.push((n.0, n.1, d, n.2.max(1)));
                    }
                }
                Kind::Cc => put(format!("cc{}", e.a), t, e.b as f64),
                Kind::Bend => put("bend".into(), t, e.a as f64),
                Kind::Press => put("press".into(), t, e.a as f64),
                Kind::Program => {}
            }
        }
        // A note never let go ends with its track.
        for (_, q) in &open {
            for n in q {
                let d = (1.0f64 / 64.0).max(round6(beat_of(end) - n.1));
                notes.push((n.0, n.1, d, n.2.max(1)));
            }
        }
        notes.sort_by(|a, b| {
            a.1.partial_cmp(&b.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.0.cmp(&b.0))
        });
        count += notes.len();
        if notes.is_empty() {
            continue;
        }
        let first = notes[0].1;
        let last = notes.iter().fold(first, |m, n| m.max(n.1 + n.2));
        tracks.push(Part {
            name: name.chars().take(60).collect(),
            channel,
            notes,
            cc,
            first,
            last,
        });
    }
    let mut seen = Vec::new();
    for w in warnings {
        if !seen.contains(&w) {
            seen.push(w);
        }
    }
    FileSong {
        tempo,
        tracks,
        notes: count,
        warnings: seen,
    }
}

impl Part {
    /// The part as ripple-song's `importMidi` takes it: `{name, notes, cc, first, last}`.
    pub fn to_value(&self) -> Value {
        let notes = self
            .notes
            .iter()
            .map(|n| {
                obj(vec![
                    ("p", Value::Num(n.0 as f64)),
                    ("t", Value::Num(n.1)),
                    ("d", Value::Num(n.2)),
                    ("v", Value::Num(n.3 as f64)),
                ])
            })
            .collect();
        obj(vec![
            ("name", Value::Str(self.name.clone())),
            ("notes", Value::Arr(notes)),
            ("cc", cc_value(&self.cc)),
            ("first", Value::Num(self.first)),
            ("last", Value::Num(self.last)),
        ])
    }
}

fn cc_value(cc: &[(String, Vec<(f64, f64)>)]) -> Value {
    let mut o = Obj::new();
    for (k, list) in cc {
        let pts = list
            .iter()
            .map(|(t, v)| Value::Arr(vec![Value::Num(*t), Value::Num(*v)]))
            .collect::<Vec<_>>();
        o.insert(k.as_str(), Value::Arr(pts));
    }
    Value::Obj(o)
}

// ---- The song's tempo (core/lite.js tempoOf, tempoMap's sigs, barAt, bpmAt) ----

/// A song's tempo as lite.js tempoOf keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tempo {
    pub bpm: f64,
    pub beats: u32,
    pub unit: u32,
    pub start_offset: f64,
    pub ramp: bool,
    pub points: Vec<Point>,
    /// (bar from 1, beats, unit), from bar 2 on.
    pub sigs: Vec<(i64, u32, u32)>,
}

fn num(v: Option<&Value>, d: f64) -> f64 {
    ripple_song::js::finite(v, d)
}

impl Tempo {
    /// lite.js tempoOf(room) from a room's `tempo` (or a tempo object).
    pub fn of(t: Option<&Value>) -> Tempo {
        let g = |k: &str| t.and_then(|t| t.get(k));
        let beats16 = |b: f64| round(b * 16.0) / 16.0;
        let mut points: Vec<Point> = g("points")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .map(|p| Point {
                        b: beats16(num(p.get("b"), 0.0)),
                        bpm: num(p.get("bpm"), 120.0).clamp(20.0, 999.0),
                        ramp: ripple_song::js::truthy(p.get("ramp")),
                    })
                    .filter(|p| p.b > 0.0)
                    .collect()
            })
            .unwrap_or_default();
        points.sort_by(|a, b| a.b.partial_cmp(&b.b).unwrap_or(std::cmp::Ordering::Equal));
        let points: Vec<Point> = (0..points.len())
            .filter(|&i| i + 1 == points.len() || points[i + 1].b != points[i].b)
            .map(|i| points[i])
            .collect();
        let mut sigs: Vec<(i64, u32, u32)> = g("sigs")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .map(|m| {
                        (
                            round(num(m.get("bar"), 0.0)) as i64,
                            meter_beats(num(m.get("beats"), 4.0)),
                            meter_unit(num(m.get("unit"), 4.0)),
                        )
                    })
                    .filter(|m| m.0 >= 2)
                    .collect()
            })
            .unwrap_or_default();
        sigs.sort_by_key(|m| m.0);
        let sigs = (0..sigs.len())
            .filter(|&i| i + 1 == sigs.len() || sigs[i + 1].0 != sigs[i].0)
            .map(|i| sigs[i])
            .collect();
        Tempo {
            bpm: num(g("bpm"), 120.0).clamp(20.0, 999.0),
            beats: meter_beats(num(g("beats"), 4.0)),
            unit: meter_unit(num(g("unit"), 4.0)),
            start_offset: num(g("startOffset"), 0.0).max(0.0),
            ramp: ripple_song::js::truthy(g("ramp")) && !points.is_empty(),
            points,
            sigs,
        }
    }

    /// As the song keeps it (tempoOf's object).
    pub fn to_value(&self) -> Value {
        let mut f = vec![
            ("bpm", Value::Num(self.bpm)),
            ("beats", Value::Num(self.beats as f64)),
            ("startOffset", Value::Num(self.start_offset)),
        ];
        if self.unit != 4 {
            f.push(("unit", Value::Num(self.unit as f64)));
        }
        if self.ramp {
            f.push(("ramp", Value::Bool(true)));
        }
        if !self.points.is_empty() {
            let pts = self
                .points
                .iter()
                .map(|p| {
                    let mut f = vec![("b", Value::Num(p.b)), ("bpm", Value::Num(p.bpm))];
                    if p.ramp {
                        f.push(("ramp", Value::Bool(true)));
                    }
                    obj(f)
                })
                .collect();
            f.push(("points", Value::Arr(pts)));
        }
        if !self.sigs.is_empty() {
            let sigs = self
                .sigs
                .iter()
                .map(|s| {
                    let mut f = vec![
                        ("bar", Value::Num(s.0 as f64)),
                        ("beats", Value::Num(s.1 as f64)),
                    ];
                    if s.2 != 4 {
                        f.push(("unit", Value::Num(s.2 as f64)));
                    }
                    obj(f)
                })
                .collect();
            f.push(("sigs", Value::Arr(sigs)));
        }
        obj(f)
    }

    /// Its tempo map (ripple-song's, the same arithmetic as lite.js tempoMap).
    pub fn map(&self) -> TempoMap {
        let mut room = Obj::new();
        room.insert("tempo", self.to_value());
        TempoMap::of_room(&room)
    }

    /// The time signature (top, bottom) of the bar beat `b` is in (lite.js barAt's num, unit).
    pub fn meter_at(&self, map: &TempoMap, b: f64) -> (u32, u32) {
        // map.sigs[0] is the song's own; the rest follow tempoOf's sigs that took (a bar after
        // the one before).
        let mut metas = vec![(self.beats, self.unit)];
        let mut last = 0.0;
        for s in &self.sigs {
            let bar = (s.0 - 1) as f64;
            if bar <= last {
                continue;
            }
            last = bar;
            metas.push((s.1, s.2));
        }
        let mut at = 0;
        for (i, s) in map.sigs.iter().enumerate() {
            if s.b <= b {
                at = i;
            }
        }
        metas.get(at).copied().unwrap_or((self.beats, self.unit))
    }
}

/// lite.js barBeatOf: the beat bar `bar` (0 is bar one) starts on.
pub fn bar_beat_of(map: &TempoMap, bar: f64) -> f64 {
    let mut m = map.sigs[0];
    for x in &map.sigs {
        if x.bar <= bar {
            m = *x;
        }
    }
    m.b + (bar - m.bar) * m.beats
}

/// lite.js bpmAt: the tempo at time `t`.
pub fn bpm_at(map: &TempoMap, t: f64) -> f64 {
    let mut s = map.segs[0];
    for x in &map.segs {
        if x.t <= t {
            s = *x;
        }
    }
    if t <= s.t {
        s.bpm
    } else {
        s.bpm + s.k * ramp_beats(s.bpm, s.k, t - s.t)
    }
}

/// lite.js barAt: (b0, beats) of the bar beat `b` is in.
pub fn bar_at(map: &TempoMap, b: f64) -> (f64, f64) {
    let mut m = map.sigs[0];
    for x in &map.sigs {
        if x.b <= b {
            m = *x;
        }
    }
    let n = ((b - m.b) / m.beats + 1e-9).floor();
    (m.b + n * m.beats, m.beats)
}

// ---- Writing ----

fn vlq_bytes(mut v: u64) -> Vec<u8> {
    let mut out = vec![(v & 0x7f) as u8];
    loop {
        v >>= 7;
        if v == 0 {
            break;
        }
        out.insert(0, ((v & 0x7f) | 0x80) as u8);
    }
    out
}

/// An event to write: at `tick`, sorted at one tick by `order` (meta first, then note offs,
/// then the rest, then note ons).
struct Out {
    tick: u64,
    order: u8,
    bytes: Vec<u8>,
}

fn track_chunk(mut events: Vec<Out>, end: u64) -> Vec<u8> {
    events.sort_by_key(|e| (e.tick, e.order));
    let mut body = Vec::new();
    let mut last = 0u64;
    for e in &events {
        body.extend(vlq_bytes(e.tick.saturating_sub(last)));
        body.extend(&e.bytes);
        last = last.max(e.tick);
    }
    body.extend(vlq_bytes(end.saturating_sub(last)));
    body.extend([0xff, 0x2f, 0]);
    let mut out = b"MTrk".to_vec();
    out.extend((body.len() as u32).to_be_bytes());
    out.extend(body);
    out
}

fn text(ty: u8, s: &str) -> Vec<u8> {
    let bytes: Vec<u8> = s.as_bytes().iter().take(127).copied().collect();
    let mut out = vec![0xff, ty];
    out.extend(vlq_bytes(bytes.len() as u64));
    out.extend(bytes);
    out
}

/// Ticks a quarter note in files Workspace writes.
pub const PPQ: u32 = 960;
/// The steps a tempo ramp is written as, beats.
const RAMP_STEP: f64 = 1.0 / 16.0;

/// smf.js tempoEvents: the tempo map as SMF tempo events (beat, µs a beat) up to beat `until`.
/// A ramp becomes steps of 1/16 beat, a steady tempo a step a beat; the rounding is carried
/// into the next step; steps the same as the one before are left out.
pub fn tempo_events(tempo: &Tempo, until: f64) -> Vec<(f64, u32)> {
    let map = tempo.map();
    let mut out: Vec<(f64, u32)> = Vec::new();
    let mut carry = 0.0;
    for (i, s) in map.segs.iter().enumerate() {
        let end = map.segs.get(i + 1).map_or((s.b + 1.0).max(until), |n| n.b);
        let step = if s.k != 0.0 { RAMP_STEP } else { 1.0 };
        let mut b0 = s.b;
        while b0 < end - 1e-9 {
            let b1 = end.min(b0 + step);
            let exact = ((map.time_at(b1) - map.time_at(b0)) * 1e6) / (b1 - b0);
            let u = round(exact + carry / (b1 - b0)).clamp(1.0, 0xffffff as f64);
            out.push((b0, u as u32));
            carry += (exact - u) * (b1 - b0);
            b0 += step;
        }
    }
    let keep: Vec<bool> = (0..out.len())
        .map(|i| i == 0 || out[i].1 != out[i - 1].1)
        .collect();
    out.into_iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(e, _)| e)
        .collect()
}

/// A track to write: smf.js writeSmf's `{ name, channel, notes, cc }`.
#[derive(Clone, Debug, PartialEq)]
pub struct OutTrack {
    pub name: String,
    pub channel: u8,
    /// (pitch, beat, length, velocity).
    pub notes: Vec<(f64, f64, f64, f64)>,
    pub cc: Vec<(String, Vec<(f64, f64)>)>,
}

/// smf.js controllerSteps: a controller lane's lines as the values a MIDI file sends: each
/// point, and between two that differ a value every 1/32 beat where it changes.
pub fn controller_steps(pts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let add = |out: &mut Vec<(f64, f64)>, t: f64, v: f64| {
        let push = match out.last() {
            None => true,
            Some(l) => round(l.1) != round(v) || l.0 == t,
        };
        if push {
            out.push((t, v));
        }
    };
    for (i, &(t, v)) in pts.iter().enumerate() {
        add(&mut out, t, v);
        let Some(&next) = pts.get(i + 1) else {
            continue;
        };
        if next.0 <= t || next.1 == v {
            continue;
        }
        let mut x = t + 1.0 / 32.0;
        while x < next.0 - 1e-9 {
            add(&mut out, x, v + ((next.1 - v) * (x - t)) / (next.0 - t));
            x += 1.0 / 32.0;
        }
    }
    let n = out.len();
    (0..n)
        .filter(|&i| i == n - 1 || out[i + 1].0 != out[i].0)
        .map(|i| out[i])
        .collect()
}

/// smf.js writeSmf: a type 1 file, a conductor track (the name, time signatures and tempo map),
/// then a track a part.
pub fn write_smf(name: &str, tempo: &Tempo, tracks: &[OutTrack]) -> Vec<u8> {
    let tick = |b: f64| round(b * PPQ as f64).max(0.0) as u64;
    let sig_at = |beats: u32, unit: u32| -> Vec<u8> {
        let u = meter_unit(unit as f64);
        vec![
            0xff,
            0x58,
            4,
            beats as u8,
            u.trailing_zeros() as u8,
            (96 / u) as u8,
            8,
        ]
    };
    let mut conductor = vec![
        Out {
            tick: 0,
            order: 0,
            bytes: text(0x03, name),
        },
        Out {
            tick: 0,
            order: 0,
            bytes: sig_at(tempo.beats, tempo.unit),
        },
    ];
    let map = tempo.map();
    for s in &tempo.sigs {
        conductor.push(Out {
            tick: tick(bar_beat_of(&map, (s.0 - 1) as f64)),
            order: 0,
            bytes: sig_at(s.1, s.2),
        });
    }
    let until = tracks
        .iter()
        .flat_map(|t| t.notes.iter().map(|n| n.1 + n.2))
        .fold(0.0, f64::max);
    for (b, u) in tempo_events(tempo, until) {
        conductor.push(Out {
            tick: tick(b),
            order: 0,
            bytes: vec![0xff, 0x51, 3, (u >> 16) as u8, (u >> 8) as u8, u as u8],
        });
    }
    let mut chunks = vec![track_chunk(conductor, 0)];
    for tr in tracks {
        let ch = tr.channel.min(15);
        let mut ev = vec![Out {
            tick: 0,
            order: 0,
            bytes: text(0x03, &tr.name),
        }];
        for n in &tr.notes {
            let on = tick(n.1);
            let off = (on + 1).max(tick(n.1 + n.2));
            let p = round(n.0).clamp(0.0, 127.0) as u8;
            let v = round(n.3).clamp(1.0, 127.0) as u8;
            ev.push(Out {
                tick: on,
                order: 3,
                bytes: vec![0x90 | ch, p, v],
            });
            ev.push(Out {
                tick: off,
                order: 1,
                bytes: vec![0x80 | ch, p, 0],
            });
        }
        for (lane, pts) in &tr.cc {
            let cc_no = lane
                .strip_prefix("cc")
                .filter(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))
                .and_then(|d| d.parse::<u64>().ok());
            for (at, v) in controller_steps(pts) {
                let k = tick(at);
                let bytes = if lane == "bend" {
                    let x = (round(v) + 8192.0).clamp(0.0, 16383.0) as u16;
                    vec![0xe0 | ch, (x & 0x7f) as u8, (x >> 7) as u8]
                } else if lane == "press" {
                    vec![0xd0 | ch, round(v).clamp(0.0, 127.0) as u8]
                } else if let Some(c) = cc_no {
                    vec![
                        0xb0 | ch,
                        (c & 0x7f) as u8,
                        round(v).clamp(0.0, 127.0) as u8,
                    ]
                } else {
                    continue;
                };
                ev.push(Out {
                    tick: k,
                    order: 2,
                    bytes,
                });
            }
        }
        chunks.push(track_chunk(ev, 0));
    }
    let n = chunks.len() as u16;
    let mut out = b"MThd".to_vec();
    out.extend([0, 0, 0, 6, 0, 1]);
    out.extend(n.to_be_bytes());
    out.extend((PPQ as u16).to_be_bytes());
    for c in chunks {
        out.extend(c);
    }
    out
}

// ---- The song's MIDI as parts ----

/// A MIDI clip as the song keeps it (lite.js normMidi's fields smf.js reads).
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: String,
    pub lane: usize,
    pub at: f64,
    pub len: f64,
    pub offset: f64,
    pub name: String,
    /// (pitch, beat, length, velocity).
    pub notes: Vec<(f64, f64, f64, f64)>,
    pub cc: Vec<(String, Vec<(f64, f64)>)>,
}

impl Clip {
    /// From a clip of the room's `midi` (normalised as lite.js normMidi).
    pub fn of(c: &Value) -> Option<Clip> {
        let id = c.get("id")?;
        let id = match id {
            Value::Str(s) => s.clone(),
            Value::Num(n) => ripple_song::json::num_to_string(*n),
            _ => return None,
        };
        let n = ripple_song::lite::norm_midi(c);
        let f = |k: &str| num(n.get(k), 0.0);
        let notes = n
            .get("notes")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .map(|x| {
                        (
                            num(x.get("p"), 60.0),
                            num(x.get("t"), 0.0),
                            num(x.get("d"), 0.0),
                            num(x.get("v"), 100.0),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cc = match n.get("cc") {
            Some(Value::Obj(o)) => o
                .iter()
                .map(|(k, l)| {
                    let pts = l
                        .as_arr()
                        .map(|a| {
                            a.iter()
                                .filter_map(|p| {
                                    let p = p.as_arr()?;
                                    Some((num(p.first(), 0.0), num(p.get(1), 0.0)))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    (k.clone(), pts)
                })
                .collect(),
            _ => Vec::new(),
        };
        Some(Clip {
            id,
            lane: f("lane").max(0.0) as usize,
            at: f("at"),
            len: f("len"),
            offset: f("offset"),
            name: n
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            notes,
            cc,
        })
    }

    /// The room's MIDI clips (lite.js midiClipsOf).
    pub fn all_of(room: &Value) -> Vec<Clip> {
        room.get("midi")
            .and_then(Value::as_arr)
            .map(|a| a.iter().filter_map(Clip::of).collect())
            .unwrap_or_default()
    }
}

/// smf.js clipBeat: the beat a clip's edge (seconds) is on (within a millisecond of a 1/16
/// beat: on it).
pub fn clip_beat(map: &TempoMap, t: f64) -> f64 {
    let b = map.beat_at(t);
    let g = round(b * 16.0) / 16.0;
    if (map.time_at(g) - t).abs() <= 0.0006 {
        g
    } else {
        b
    }
}

/// Controller lanes: (lane, [(beat, value)]).
pub type Controllers = Vec<(String, Vec<(f64, f64)>)>;

/// smf.js clipPart: a clip's notes and controllers on the song's beats as it plays (the notes
/// that start inside it, cut at its end).
pub fn clip_part(
    c: &Clip,
    map: &TempoMap,
) -> (Vec<(f64, f64, f64, f64)>, Controllers) {
    let start = clip_beat(map, c.at);
    let end = clip_beat(map, c.at + c.len);
    let mut notes = Vec::new();
    for n in &c.notes {
        let t = start + (n.1 - c.offset);
        if n.1 < c.offset || t >= end - 1e-9 {
            continue;
        }
        notes.push((n.0, round6(t), round6(n.2.min(end - t)), n.3));
    }
    let mut cc = Vec::new();
    for (lane, list) in &c.cc {
        let pts: Vec<(f64, f64)> = list
            .iter()
            .map(|(t, v)| (round6(start + t - c.offset), *v))
            .filter(|(t, _)| *t >= start - 1e-9 && *t <= end + 1e-9)
            .collect();
        if !pts.is_empty() {
            cc.push((lane.clone(), pts));
        }
    }
    (notes, cc)
}

/// What to export (smf.js midiExport's `what`).
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Clip(String),
    Track(usize),
    Song,
}

/// A track of the song as midiExport reads it: its name and whether it plays a Drum Rack.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub name: String,
    pub drums: bool,
}

/// What to write: smf.js midiExport's `{ name, tempo, tracks }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub name: String,
    pub tempo: Tempo,
    pub tracks: Vec<OutTrack>,
}

/// smf.js midiExport: the clip alone (from its start, at the tempo where it starts), or a
/// track or the song on the song's bars with its tempo map; None with nothing to write.
pub fn midi_export(
    what: &What,
    room: &Value,
    clips: &[Clip],
    tracks: &[TrackInfo],
) -> Option<Export> {
    let tempo = Tempo::of(room.get("tempo"));
    let map = tempo.map();
    let title = room
        .get("title")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled");
    let channel_of = |lane: usize| {
        if tracks.get(lane).is_some_and(|t| t.drums) {
            9
        } else {
            0
        }
    };
    if let What::Clip(id) = what {
        let c = clips.iter().find(|c| &c.id == id)?;
        let (notes, cc) = clip_part(c, &map);
        let start = clip_beat(&map, c.at);
        let shift = |b: f64| round6(b - start);
        let (num, unit) = tempo.meter_at(&map, start);
        let name = if c.name.is_empty() { "MIDI" } else { &c.name };
        return Some(Export {
            name: name.to_string(),
            tempo: Tempo {
                bpm: round(bpm_at(&map, c.at) * 1e4) / 1e4,
                beats: num,
                unit,
                start_offset: 0.0,
                ramp: false,
                points: Vec::new(),
                sigs: Vec::new(),
            },
            tracks: vec![OutTrack {
                name: name.to_string(),
                channel: channel_of(c.lane),
                notes: notes
                    .into_iter()
                    .map(|n| (n.0, shift(n.1), n.2, n.3))
                    .collect(),
                cc: cc
                    .into_iter()
                    .map(|(k, l)| (k, l.into_iter().map(|(t, v)| (shift(t), v)).collect()))
                    .collect(),
            }],
        });
    }
    let lanes: Vec<usize> = match what {
        What::Track(l) => vec![*l],
        _ => {
            let mut l: Vec<usize> = clips.iter().map(|c| c.lane).collect();
            l.sort_unstable();
            l.dedup();
            l
        }
    };
    let mut out = Vec::new();
    for lane in lanes {
        let mut on: Vec<&Clip> = clips.iter().filter(|c| c.lane == lane).collect();
        on.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
        let mut notes = Vec::new();
        let mut cc: Vec<(String, Vec<(f64, f64)>)> = Vec::new();
        for c in on {
            let (n, k) = clip_part(c, &map);
            notes.extend(n);
            for (key, l) in k {
                match cc.iter_mut().find(|(x, _)| *x == key) {
                    Some((_, list)) => list.extend(l),
                    None => cc.push((key, l)),
                }
            }
        }
        notes.sort_by(|a, b| {
            a.1.partial_cmp(&b.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        });
        if notes.is_empty() && cc.is_empty() {
            continue;
        }
        let name = tracks
            .get(lane)
            .map(|t| t.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("Track {}", lane + 1));
        out.push(OutTrack {
            name,
            channel: channel_of(lane),
            notes,
            cc,
        });
    }
    if out.is_empty() {
        return None;
    }
    let name = match what {
        What::Track(_) => format!("{title} {}", out[0].name),
        _ => title.to_string(),
    };
    Some(Export {
        name,
        tempo: Tempo {
            start_offset: 0.0,
            ..tempo
        },
        tracks: out,
    })
}

/// midifile.js exportMidi's file name: what Windows refuses taken out, `.mid` after it.
pub fn file_name(name: &str) -> String {
    let mut s = String::new();
    let mut gap = false;
    for c in name.chars() {
        let bad = "\\/:*?\"<>|".contains(c) || (c as u32) < 0x20 || c.is_whitespace();
        if bad {
            gap = true;
        } else {
            if gap && !s.is_empty() {
                s.push(' ');
            }
            gap = false;
            s.push(c);
        }
    }
    if s.is_empty() {
        s = "MIDI".into();
    }
    format!("{s}.mid")
}

/// midifile.js isMidiFile: by its name.
pub fn is_midi_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [".mid", ".midi", ".smf", ".kar", ".rmi"]
        .iter()
        .any(|e| l.ends_with(e))
}

/// midifile.js importMidi's part name: the file's name without its extension, 60 at most.
pub fn base_name(file: &str) -> String {
    let stem = match file.rfind('.') {
        Some(i)
            if i + 1 < file.len() && file[i + 1..].chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            &file[..i]
        }
        _ => file,
    };
    let s: String = stem.chars().take(60).collect();
    if s.is_empty() {
        "MIDI".into()
    } else {
        s
    }
}
