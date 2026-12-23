//! Notes played, as recording and Capture MIDI write them down (the page's capture.js and
//! midi-input.js: passes, punch, held notes, controllers into lanes, Capture's tempo). Plain
//! arithmetic on plain values, tested; what becomes of them in the song is ripple-song's
//! (`recordMidi`, `captureLoop`, `captureSlots`, `recordSlot`).

/// A note event played: pitch, velocity (0 an off), the song second the playhead was on, and
/// seconds on a steady clock; `id` an MPE note's channel plus one (0: not MPE), so two fingers
/// on one pitch are two notes (midi-input.js noteKey).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoteEvent {
    pub p: u8,
    pub v: u8,
    pub t: f64,
    pub w: f64,
    pub id: u8,
}

/// A controller played: kind (0 a CC, 1 bend -1..1, 2 pressure), number, value, song second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlEvent {
    pub kind: u8,
    pub number: u8,
    pub value: f32,
    pub t: f64,
}

/// A note: pitch, start and length (seconds or beats, as the caller counts), velocity, and
/// the MPE id it was played with (the song's notes don't keep it).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Note {
    pub p: u8,
    pub t: f64,
    pub d: f64,
    pub v: u8,
    pub id: u8,
}

/// capture.js passesOf: note events split into loop passes (a wrap begins a new one: counted
/// from the steady clock with `loop_len` seconds, else a playhead jumping back), each pass's
/// notes in song seconds; a note held over a wrap ends at `loop_end`, or at `to` in the last.
pub fn passes_of(events: &[NoteEvent], loop_end: f64, to: f64, loop_len: f64) -> Vec<Vec<Note>> {
    let mut passes = Vec::new();
    // Held: (pitch, id, start, velocity).
    let mut open: Vec<(u8, u8, f64, u8)> = Vec::new();
    let mut notes: Vec<Note> = Vec::new();
    fn close(open: &mut Vec<(u8, u8, f64, u8)>, notes: &mut Vec<Note>, p: u8, id: u8, at: f64) {
        if let Some(i) = open.iter().position(|o| o.0 == p && o.1 == id) {
            let (p, id, t, v) = open.remove(i);
            notes.push(Note {
                p,
                t,
                d: (at - t).max(0.01),
                v,
                id,
            });
        }
    }
    fn end(
        open: &mut Vec<(u8, u8, f64, u8)>,
        notes: &mut Vec<Note>,
        passes: &mut Vec<Vec<Note>>,
        at: f64,
    ) {
        while let Some(o) = open.first().copied() {
            close(open, notes, o.0, o.1, at);
        }
        let mut n = std::mem::take(notes);
        n.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.p.cmp(&b.p)));
        passes.push(n);
    }
    let mut last: Option<NoteEvent> = None;
    for e in events {
        if let Some(l) = last {
            let wraps = if loop_len > 0.0 && e.w.is_finite() && l.w.is_finite() {
                ((l.t + (e.w - l.w) - e.t) / loop_len).round().max(0.0) as usize
            } else if e.t < l.t - 0.05 {
                1
            } else {
                0
            };
            for _ in 0..wraps {
                end(&mut open, &mut notes, &mut passes, loop_end);
            }
        }
        last = Some(*e);
        close(&mut open, &mut notes, e.p, e.id, e.t);
        if e.v > 0 {
            open.push((e.p, e.id, e.t, e.v));
        }
    }
    let at = to.max(last.map_or(to, |l| l.t));
    end(&mut open, &mut notes, &mut passes, at);
    passes
}

/// lite.js punchNotes: the notes between the punch locators [in, out), cut at out.
pub fn punch_notes(notes: Vec<Note>, punch: (f64, f64)) -> Vec<Note> {
    notes
        .into_iter()
        .filter(|n| n.t >= punch.0 && n.t < punch.1)
        .map(|n| {
            if n.t + n.d > punch.1 {
                Note {
                    d: punch.1 - n.t,
                    ..n
                }
            } else {
                n
            }
        })
        .collect()
}

/// midi-input.js notesFrom: note events into notes from `from` (t counted from it), held ones
/// ending at `to`; notes that began before `from` cut there.
pub fn notes_from(events: &[NoteEvent], from: f64, to: f64) -> Vec<Note> {
    let mut open: Vec<(u8, u8, f64, u8)> = Vec::new();
    let mut out = Vec::new();
    let close = |open: &mut Vec<(u8, u8, f64, u8)>, out: &mut Vec<Note>, p: u8, id: u8, at: f64| {
        if let Some(i) = open.iter().position(|o| o.0 == p && o.1 == id) {
            let (p, id, t, v) = open.remove(i);
            out.push(Note {
                p,
                t: t - from,
                d: (at - t).max(0.01),
                v,
                id,
            });
        }
    };
    for e in events {
        close(&mut open, &mut out, e.p, e.id, e.t);
        if e.v > 0 {
            open.push((e.p, e.id, e.t, e.v));
        }
    }
    while let Some(o) = open.first().copied() {
        close(&mut open, &mut out, o.0, o.1, to);
    }
    let mut kept: Vec<Note> = out
        .into_iter()
        .filter(|n| n.t + n.d > 0.0)
        .map(|n| {
            if n.t < 0.0 {
                Note {
                    d: n.d + n.t,
                    t: 0.0,
                    ..n
                }
            } else {
                n
            }
        })
        .collect();
    kept.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.p.cmp(&b.p)));
    kept
}

/// Switch pedals (sustain, portamento, sostenuto, soft, legato, hold 2) are written as steps.
const SWITCH: [u8; 6] = [64, 65, 66, 67, 68, 69];

/// midi-input.js lanesFrom: controllers into a clip's lanes, `beat(t)` the beats from the
/// clip's start of song second `t`: (lane, [[beats, value]]), CCs and pressure 0..127, a
/// bend -8192..8191; a switch pedal's changes are steps.
pub fn lanes_from(
    events: &[ControlEvent],
    beat: impl Fn(f64) -> f64,
) -> Vec<(String, Vec<[f64; 2]>)> {
    let mut out: Vec<(String, Vec<[f64; 2]>)> = Vec::new();
    for e in events {
        let key = match e.kind {
            1 => "bend".to_string(),
            2 => "press".to_string(),
            _ => format!("cc{}", e.number),
        };
        let v = if e.kind == 1 {
            (e.value as f64 * 8192.0).round().clamp(-8192.0, 8191.0)
        } else {
            (e.value.clamp(0.0, 1.0) as f64 * 127.0).round()
        };
        let t = beat(e.t).max(0.0);
        let i = match out.iter().position(|(k, _)| *k == key) {
            Some(i) => i,
            None => {
                out.push((key, Vec::new()));
                out.len() - 1
            }
        };
        let list = &mut out[i].1;
        let prev = list.last().map(|p| p[1]);
        if prev == Some(v) {
            continue;
        }
        if let (0, Some(pv)) = (e.kind, prev) {
            if SWITCH.contains(&e.number) {
                list.push([t, pv]);
            }
        }
        list.push([t, v]);
    }
    out
}

/// Onsets closer than this (seconds) are one chord.
const CHORD: f64 = 0.03;

/// capture.js onsetsOf: note-on times as onsets, a chord one.
pub fn onsets_of(times: &[f64]) -> Vec<f64> {
    let mut t: Vec<f64> = times.to_vec();
    t.sort_by(f64::total_cmp);
    let mut out: Vec<f64> = Vec::new();
    for x in t {
        if out.last().is_none_or(|l| x - l > CHORD) {
            out.push(x);
        }
    }
    out
}

fn fit(onsets: &[f64], step: f64) -> f64 {
    let t0 = onsets[0];
    let s: f64 = onsets
        .iter()
        .map(|o| {
            let k = (o - t0) / step;
            let d = (k - k.round()).abs() * step;
            (-(d / 0.025).powi(2)).exp()
        })
        .sum();
    s / onsets.len() as f64
}

/// capture.js barsOf: the power-of-two number of bars (1..64) `seconds` fills at `bpm`.
pub fn bars_of(seconds: f64, bpm: f64, beats: f64) -> u32 {
    let bars = seconds / ((60.0 / bpm) * beats);
    let mut n = 1u32;
    while (n as f64) < bars - 0.25 && n < 64 {
        n *= 2;
    }
    n
}

/// capture.js detectTempo: the tempo (80..160) and bars of a phrase played freely (note-on
/// times, seconds), taken as a loop of a power-of-two number of bars of `beats` beats.
pub fn detect_tempo(times: &[f64], beats: f64) -> Option<(f64, u32)> {
    let (lo, hi) = (80.0, 160.0);
    let onsets = onsets_of(times);
    if onsets.len() < 3 {
        return None;
    }
    let mut iois: Vec<f64> = onsets.windows(2).map(|w| w[1] - w[0]).collect();
    iois.sort_by(f64::total_cmp);
    let median = iois[iois.len() / 2];
    let span = onsets[onsets.len() - 1] - onsets[0] + median;
    let mut seeds: Vec<f64> = Vec::new();
    for bars in [1.0, 2.0, 4.0, 8.0, 16.0] {
        seeds.push(bars * beats * 60.0 / span);
    }
    for div in [0.25, 0.5, 1.0, 2.0] {
        seeds.push(60.0 * div / median);
    }
    let mut best: Option<(f64, f64)> = None;
    let mut seen: Vec<f64> = Vec::new();
    for seed in seeds {
        if seen.contains(&seed) {
            continue;
        }
        seen.push(seed);
        if seed < lo * 0.97 || seed > hi * 1.03 {
            continue;
        }
        let mut bpm = (seed * 0.97).max(lo);
        while bpm <= (seed * 1.03).min(hi) {
            let beat = 60.0 / bpm;
            let grid = 0.5 * fit(&onsets, beat)
                + 0.3 * fit(&onsets, beat / 2.0)
                + 0.2 * fit(&onsets, beat / 4.0);
            let bars = span / (beat * beats);
            let l = bars.max(1e-3).log2();
            let length = 1.0 - 2.0 * (l - l.round()).abs();
            let score = grid + 0.35 * length;
            if best.is_none_or(|b| score > b.1) {
                best = Some((bpm, score));
            }
            bpm += 0.05;
        }
    }
    let (bpm, _) = best?;
    let bpm = (bpm * 10.0).round() / 10.0;
    Some((bpm, bars_of(span, bpm, beats)))
}

/// app.js onsetsGap: the middle gap between onsets over 30 ms (seconds; 0.5 without any):
/// how far after its last note a phrase's loop ends.
pub fn onsets_gap(times: &[f64]) -> f64 {
    let mut s = times.to_vec();
    s.sort_by(f64::total_cmp);
    let mut g: Vec<f64> = s
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|g| *g > 0.03)
        .collect();
    if g.is_empty() {
        return 0.5;
    }
    g.sort_by(f64::total_cmp);
    g[g.len() / 2]
}

/// capture.js quantizeBeats: starts on a grid of `grid` beats (0: as played).
pub fn quantize_beats(notes: Vec<Note>, grid: f64) -> Vec<Note> {
    if grid <= 0.0 {
        return notes;
    }
    notes
        .into_iter()
        .map(|n| Note {
            t: ((n.t / grid).round() * grid).max(0.0),
            ..n
        })
        .collect()
}

/// capture.js capturedSpan: from the bar the first note is in to the bar after the last ends
/// (`bar_at(b)` the start and length in beats of the bar beat `b` is in).
pub fn captured_span(notes: &[(f64, f64)], bar_at: impl Fn(f64) -> (f64, f64)) -> (f64, f64) {
    let first = notes.iter().map(|n| n.0).fold(f64::INFINITY, f64::min);
    let last = notes
        .iter()
        .map(|n| n.0 + n.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let (from, _) = bar_at(first);
    let mut to = from;
    while to < last - 1e-6 {
        to += bar_at(to).1;
    }
    (from, to.max(from + bar_at(from).1))
}

/// lite.js REC_QUANTS: the record quantisation's names and grids (beats; 0 as played).
pub const REC_QUANTS: [(&str, f64); 7] = [
    ("none", 0.0),
    ("1/4", 1.0),
    ("1/8", 0.5),
    ("1/8T", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16T", 1.0 / 6.0),
    ("1/32", 0.125),
];

/// midi-input.js COMPUTER_KEYS: A W S E D F T G Y H U J K O L P from C.
pub const COMPUTER_KEYS: &str = "AWSEDFTGYHUJKOLP";

/// The note a computer key plays in the octave from `base` (C).
pub fn key_note(key: char, base: u8) -> Option<u8> {
    let i = COMPUTER_KEYS.find(key.to_ascii_uppercase())?;
    Some(base.saturating_add(i as u8).min(127))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(p: u8, v: u8, t: f64) -> NoteEvent {
        NoteEvent {
            p,
            v,
            t,
            w: f64::NAN,
            id: 0,
        }
    }

    #[test]
    fn notes_close_and_held_ones_end_at_to() {
        let e = [ev(60, 100, 1.0), ev(62, 90, 1.5), ev(60, 0, 2.0)];
        let p = passes_of(&e, 0.0, 3.0, 0.0);
        assert_eq!(p.len(), 1);
        assert_eq!(
            p[0][0],
            Note {
                p: 60,
                t: 1.0,
                d: 1.0,
                v: 100,
                id: 0,
            }
        );
        assert_eq!(
            p[0][1],
            Note {
                p: 62,
                t: 1.5,
                d: 1.5,
                v: 90,
                id: 0,
            }
        );
    }

    #[test]
    fn a_playhead_jumping_back_is_a_new_pass() {
        let e = [
            ev(60, 100, 3.0),
            ev(60, 0, 3.5),
            ev(64, 100, 1.2),
            ev(64, 0, 1.4),
        ];
        let p = passes_of(&e, 4.0, 1.5, 0.0);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0][0].p, 60);
        assert_eq!(p[1][0].p, 64);
    }

    #[test]
    fn a_note_held_over_the_wrap_ends_at_the_loop_end() {
        let e = [ev(60, 100, 3.0), ev(62, 100, 1.1)];
        let p = passes_of(&e, 4.0, 2.0, 0.0);
        assert!((p[0][0].d - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_punch_keeps_what_is_between_its_locators() {
        let n = vec![
            Note {
                p: 1,
                t: 0.5,
                d: 1.0,
                v: 1,
                id: 0,
            },
            Note {
                p: 2,
                t: 1.5,
                d: 2.0,
                v: 1,
                id: 0,
            },
            Note {
                p: 3,
                t: 3.0,
                d: 1.0,
                v: 1,
                id: 0,
            },
        ];
        let k = punch_notes(n, (1.0, 3.0));
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].p, 2);
        assert_eq!(k[0].d, 1.5);
    }

    #[test]
    fn notes_from_counts_from_the_start_and_cuts_before_it() {
        let e = [ev(60, 100, 0.5), ev(60, 0, 1.5), ev(61, 100, 2.0)];
        let n = notes_from(&e, 1.0, 3.0);
        assert_eq!(
            n[0],
            Note {
                p: 60,
                t: 0.0,
                d: 0.5,
                v: 100,
                id: 0,
            }
        );
        assert_eq!(
            n[1],
            Note {
                p: 61,
                t: 1.0,
                d: 1.0,
                v: 100,
                id: 0,
            }
        );
    }

    #[test]
    fn controllers_become_lanes_and_pedals_steps() {
        let c = [
            ControlEvent {
                kind: 0,
                number: 1,
                value: 0.5,
                t: 0.0,
            },
            ControlEvent {
                kind: 0,
                number: 1,
                value: 0.5,
                t: 0.1,
            },
            ControlEvent {
                kind: 0,
                number: 64,
                value: 1.0,
                t: 0.5,
            },
            ControlEvent {
                kind: 0,
                number: 64,
                value: 0.0,
                t: 1.0,
            },
            ControlEvent {
                kind: 1,
                number: 0,
                value: -1.0,
                t: 1.0,
            },
        ];
        let l = lanes_from(&c, |t| t * 2.0);
        assert_eq!(l[0], ("cc1".to_string(), vec![[0.0, 64.0]]));
        assert_eq!(l[1].1, vec![[1.0, 127.0], [2.0, 127.0], [2.0, 0.0]]);
        assert_eq!(l[2], ("bend".to_string(), vec![[2.0, -8192.0]]));
    }

    #[test]
    fn capture_finds_the_tempo_of_eighths_at_120() {
        let times: Vec<f64> = (0..16).map(|i| 0.25 * i as f64 + 10.0).collect();
        let (bpm, bars) = detect_tempo(&times, 4.0).expect("a tempo");
        assert!((bpm - 120.0).abs() < 1.0, "{bpm}");
        assert_eq!(bars, 2);
        assert!(detect_tempo(&[0.0, 1.0], 4.0).is_none());
        assert_eq!(bars_of(4.0, 120.0, 4.0), 2);
        assert_eq!(onsets_of(&[0.0, 0.01, 0.5]), vec![0.0, 0.5]);
        assert!((onsets_gap(&times) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn quantise_span_and_keys() {
        let q = quantize_beats(
            vec![Note {
                p: 1,
                t: 0.9,
                d: 1.0,
                v: 1,
                id: 0,
            }],
            0.5,
        );
        assert_eq!(q[0].t, 1.0);
        let s = captured_span(&[(1.5, 0.5), (5.0, 4.0)], |b| {
            ((b / 4.0).floor() * 4.0, 4.0)
        });
        assert_eq!(s, (0.0, 12.0));
        assert_eq!(key_note('a', 60), Some(60));
        assert_eq!(key_note('K', 60), Some(72));
        assert_eq!(key_note('q', 60), None);
    }
}
