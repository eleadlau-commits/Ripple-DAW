//! MPE input (N7e), as the page's (mpe.js, midi-input.js): with MPE on (`mpe-input`, kept on
//! this computer as the page's `ripple-lite:mpe`) the desktop's MIDI inputs play each member
//! channel's bend, slide (CC 74) and pressure as that note's own expression (ripple-native
//! mpe.rs does the playing; a controller that sends its MPE Configuration Message is MPE
//! anyway), and recording writes it into each note (`x`: core/lite.js NOTE_EXPR). A note
//! played by MPE keeps its channel plus one (`id`) from note-on to note-off, so two fingers on
//! one pitch are two notes, each with its own expression.
//!
//! The arithmetic (mpe.js attachExpression and thin) is plain and tested; ripple-song's
//! `recordMidi` and `recordSlot` turn the seconds into beats (mpe.js exprInBeats).

use ripple_song::json::{Obj, Value};

use crate::app::Workspace;

/// The Prefs key (the page's localStorage `ripple-lite:mpe`).
pub const PREFS: &str = "mpe";
/// The most points a note keeps of each kind (core/lite.js keeps 512).
pub const KEEP: usize = 512;

/// A note's own expression played: `kind` 3 bend (semitones), 4 slide, 5 pressure (0..1), on
/// pitch `p`, at song second `t`, from the note with MPE id `id` (0: any of that pitch).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExprEvent {
    pub kind: u8,
    pub p: u8,
    pub value: f32,
    pub t: f64,
    pub id: u8,
}

/// The song's name of an expression kind (midi-input.js EXPR_KEY).
pub fn key_of(kind: u8) -> Option<&'static str> {
    match kind {
        3 => Some("bend"),
        4 => Some("slide"),
        5 => Some("pressure"),
        _ => None,
    }
}

/// A note's expression: each kind's points, [seconds from its start, value].
pub type Expr = Vec<(&'static str, Vec<[f64; 2]>)>;

/// mpe.js thin: equal neighbours dropped (a run keeps its ends), at most `keep` points spread
/// evenly in time (the first and last kept).
pub fn thin(pts: &[[f64; 2]], keep: usize) -> Vec<[f64; 2]> {
    let n = pts.len();
    let out: Vec<[f64; 2]> = pts
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            *i == 0 || *i == n - 1 || !(pts[i - 1][1] == p[1] && pts[i + 1][1] == p[1])
        })
        .map(|(_, p)| *p)
        .collect();
    if out.len() <= keep || keep < 2 {
        return out;
    }
    let (t0, t1) = (out[0][0], out[out.len() - 1][0]);
    let step = (t1 - t0) / (keep - 1) as f64;
    let mut kept = Vec::with_capacity(keep);
    let mut next = t0;
    for (i, p) in out.iter().enumerate() {
        if p[0] + 1e-12 >= next || i == out.len() - 1 {
            kept.push(*p);
            next = p[0] + step;
        }
        if kept.len() == keep - 1 {
            break;
        }
    }
    kept.push(out[out.len() - 1]);
    kept
}

/// mpe.js attachExpression: each note's expression from the events of its pitch (and its MPE
/// id, when it has one) played while it was held, in seconds from its start; `shift` is taken
/// off the events' times first (notes counted from a clip's start). One entry per note.
pub fn attach_expression(
    notes: &[super::notes::Note],
    events: &[ExprEvent],
    shift: f64,
) -> Vec<Expr> {
    let eps = 1e-6;
    let mut sorted: Vec<ExprEvent> = events.to_vec();
    sorted.sort_by(|a, b| a.t.total_cmp(&b.t));
    notes
        .iter()
        .map(|n| {
            let mut x: Expr = Vec::new();
            for e in sorted.iter().filter(|e| e.p == n.p) {
                if n.id != 0 && e.id != n.id {
                    continue;
                }
                let t = e.t - shift;
                if t < n.t - eps || t > n.t + n.d + eps {
                    continue;
                }
                let Some(key) = key_of(e.kind) else {
                    continue;
                };
                let at = (t - n.t).max(0.0);
                let i = match x.iter().position(|(k, _)| *k == key) {
                    Some(i) => i,
                    None => {
                        x.push((key, Vec::new()));
                        x.len() - 1
                    }
                };
                let pts = &mut x[i].1;
                match pts.last_mut() {
                    Some(last) if (last[0] - at).abs() < eps => last[1] = e.value as f64,
                    _ => pts.push([at, e.value as f64]),
                }
            }
            x.into_iter()
                .map(|(k, p)| (k, thin(&p, KEEP)))
                .filter(|(_, p)| !p.is_empty())
                .collect()
        })
        .collect()
}

/// A note's `x` as the song's commands take it, or None when it has none.
pub fn expr_value(x: &Expr) -> Option<Value> {
    if x.is_empty() {
        return None;
    }
    let mut o = Obj::new();
    for (k, pts) in x {
        o.insert(
            *k,
            Value::Arr(
                pts.iter()
                    .map(|p| Value::Arr(vec![Value::Num(p[0]), Value::Num(p[1])]))
                    .collect(),
            ),
        );
    }
    Some(Value::Obj(o))
}

/// What `mpe-input` says (app.js).
pub fn toast(on: bool) -> &'static str {
    if on {
        "MPE input on: each note's channel bends, slides (CC 74) and presses that note only, and is recorded into it. A controller that sends its MPE configuration is MPE anyway"
    } else {
        "MPE input off: a channel's bend and pressure play the whole track (an MPE controller that sends its configuration stays MPE)"
    }
}

impl Workspace {
    /// `mpe-input`: on or off for every MIDI input, kept on this computer.
    pub(crate) fn toggle_mpe(&mut self) {
        let on = !self.record.mpe;
        self.set_mpe(on);
        self.prefs.set(PREFS, Some(Value::Bool(on)));
        self.status = toast(on).into();
    }

    /// MPE on or off (the setting), told to the MIDI inputs.
    pub fn set_mpe(&mut self, on: bool) {
        self.record.mpe = on;
        self.bridge.set_mpe(on);
    }

    /// Whether the inputs play MPE now: the setting, or a controller that configured itself.
    pub fn mpe_active(&self) -> bool {
        self.record.mpe || self.bridge.mpe()
    }

    /// midi-input.js nativeId: the MPE id of a note the app's input played on `channel`.
    pub(crate) fn mpe_id(&self, channel: u8) -> u8 {
        if channel < 16 && self.mpe_active() {
            channel + 1
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::notes::Note;
    use super::*;

    fn note(p: u8, t: f64, d: f64, id: u8) -> Note {
        Note {
            p,
            t,
            d,
            v: 100,
            id,
        }
    }
    fn ev(kind: u8, p: u8, value: f32, t: f64, id: u8) -> ExprEvent {
        ExprEvent {
            kind,
            p,
            value,
            t,
            id,
        }
    }

    #[test]
    fn each_finger_keeps_its_own_expression() {
        // Two fingers on C4, on channels 2 and 3: each bends its own way.
        let notes = [note(60, 1.0, 1.0, 2), note(60, 1.0, 1.0, 3)];
        let evs = [
            ev(3, 60, 0.5, 1.0, 2),
            ev(3, 60, -1.0, 1.25, 3),
            ev(3, 60, 1.0, 1.5, 2),
            ev(4, 60, 0.25, 1.5, 3),
            // Outside the notes: dropped.
            ev(3, 60, 2.0, 2.5, 2),
            ev(3, 62, 2.0, 1.5, 2),
        ];
        let x = attach_expression(&notes, &evs, 0.0);
        assert_eq!(x[0], vec![("bend", vec![[0.0, 0.5], [0.5, 1.0]])]);
        assert_eq!(
            x[1],
            vec![("bend", vec![[0.25, -1.0]]), ("slide", vec![[0.5, 0.25]])]
        );
        // A note without an id takes its pitch's, as before.
        let x = attach_expression(&[note(62, 1.0, 1.0, 0)], &evs, 0.0);
        assert_eq!(x[0], vec![("bend", vec![[0.5, 2.0]])]);
        // Counted from a clip's start.
        let x = attach_expression(&[note(60, 0.0, 1.0, 2)], &evs, 1.0);
        assert_eq!(x[0][0].1[0], [0.0, 0.5]);
        let v = expr_value(&x[0]).unwrap();
        assert_eq!(v.to_json(), r#"{"bend":[[0,0.5],[0.5,1]]}"#);
        assert!(expr_value(&Vec::new()).is_none());
    }

    #[test]
    fn thin_drops_runs_and_keeps_at_most_keep() {
        let pts = [[0.0, 1.0], [0.1, 1.0], [0.2, 1.0], [0.3, 2.0]];
        assert_eq!(thin(&pts, 512), vec![[0.0, 1.0], [0.2, 1.0], [0.3, 2.0]]);
        let many: Vec<[f64; 2]> = (0..2000).map(|i| [i as f64 / 1000.0, i as f64]).collect();
        let t = thin(&many, 512);
        assert!(t.len() <= 512 && t.len() > 450, "{}", t.len());
        assert_eq!(t[0], many[0]);
        assert_eq!(*t.last().unwrap(), *many.last().unwrap());
    }

    #[test]
    fn kinds_are_named_as_the_song_names_them() {
        assert_eq!(key_of(3), Some("bend"));
        assert_eq!(key_of(4), Some("slide"));
        assert_eq!(key_of(5), Some("pressure"));
        assert_eq!(key_of(1), None);
    }
}
