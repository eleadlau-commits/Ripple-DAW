//! Clip envelopes and per-note expression as the engine plays them, ported from the page:
//! core/arrange.js `loopPoints`, `playedAutomation`, `envLoopSeconds` and `clipEnvelopeFrames`
//! (unlinked), core/lite.js `valueAt` and `noteExprSteps`. Pure arithmetic on points
//! `[t, value, curve]` (a missing curve is 0, as the page's `c || 0`); the sync wires it up.

use ripple_song::js::{clamp, to_number, truthy};
use ripple_song::json::{Obj, Value};
use ripple_song::tempo::TempoMap;

/// core/arrange.js EPS.
const EPS: f64 = 1e-6;
/// core/lite.js STEP_S: a ramp's steps between expression points, about this many seconds.
const STEP_S: f64 = 0.005;
/// The engine's curve strength (dsp::CURVE_K, lite.js CURVE_K).
const CURVE_K: f64 = 6.0;

/// One point: time, value, curve (0 straight).
pub type Point = [f64; 3];

/// A saved list of points `[[t, v, curve?]]` as [`Point`]s (those without two numbers left out).
pub fn points_of(v: Option<&Value>) -> Vec<Point> {
    v.and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let p = p.as_arr()?;
                    let c = p.get(2).filter(|c| truthy(Some(c)));
                    Some([
                        to_number(p.first()),
                        to_number(p.get(1)),
                        c.map_or(0.0, |c| to_number(Some(c))),
                    ])
                })
                .collect()
        })
        .unwrap_or_default()
}

/// core/lite.js curveShape.
fn curve_shape(u: f64, c: f64) -> f64 {
    if u.is_nan() || u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let c = if c.is_nan() { 0.0 } else { c };
    let k = CURVE_K * clamp(c, -1.0, 1.0);
    if k.abs() < 1e-4 {
        return u;
    }
    (1.0 - (-k * u).exp()) / (1.0 - (-k).exp())
}

/// core/lite.js valueAt: lines (or curves) between points, flat before and after; none
/// without points.
pub fn value_at(points: &[Point], t: f64) -> Option<f64> {
    let first = points.first()?;
    if t <= first[0] {
        return Some(first[1]);
    }
    let last = points[points.len() - 1];
    if t >= last[0] {
        return Some(last[1]);
    }
    let (mut lo, mut i) = (1usize, points.len() - 1);
    while lo < i {
        let m = (lo + i) >> 1;
        if points[m][0] <= t {
            lo = m + 1;
        } else {
            i = m;
        }
    }
    let ([ta, va, c], [tb, vb, _]) = (points[i - 1], points[i]);
    Some(va + (vb - va) * curve_shape((t - ta) / (tb - ta), c))
}

/// core/arrange.js loopPoints: what is in [0, len) of `points` comes round every `len`, over
/// [from, to), cut there with the values at the edges.
pub fn loop_points(points: &[Point], len: f64, from: f64, to: f64) -> Vec<Point> {
    // (`!(len > 0)`, `!(to > from)`: NaN counts as no.)
    if points.is_empty() || len.is_nan() || len <= 0.0 || to.is_nan() || from.is_nan() || to <= from
    {
        return Vec::new();
    }
    let inside: Vec<Point> = points
        .iter()
        .filter(|p| p[0] >= 0.0 && p[0] < len - EPS)
        .copied()
        .collect();
    let v0 = value_at(points, 0.0).unwrap_or(0.0);
    let v_end = value_at(points, len - EPS).unwrap_or(0.0);
    let mut out: Vec<Point> = Vec::new();
    let mut k = (from / len).floor();
    while k * len < to {
        let s = k * len;
        if !out.is_empty() {
            out.push([s - EPS, v_end, 0.0]);
        }
        if inside.first().is_none_or(|p| p[0] > EPS) {
            out.push([s, v0, 0.0]);
        }
        for p in &inside {
            out.push([s + p[0], p[1], p[2]]);
        }
        k += 1.0;
    }
    let a = value_at(&out, from).unwrap_or(0.0);
    let b = value_at(&out, to).unwrap_or(0.0);
    let mut cut = vec![[from, a, 0.0]];
    cut.extend(
        out.iter()
            .filter(|p| p[0] > from + EPS && p[0] < to - EPS)
            .copied(),
    );
    cut.push([to, b, 0.0]);
    cut
}

/// core/arrange.js ms.
fn ms(t: f64) -> f64 {
    ripple_song::js::round(t * 1000.0) / 1000.0
}

/// A MIDI clip as playedAutomation reads it (lite.js midiView's fields): where it plays
/// (seconds), its offset in beats, its unlinked loop (beats, 0 linked) and its envelopes at
/// beats of the clip, keys as the track names its devices now (lite.js resolveKey).
#[derive(Clone, Debug, Default)]
pub struct EnvClip {
    pub at: f64,
    pub len: f64,
    pub beat_offset: f64,
    pub env_loop: f64,
    pub envelopes: Obj,
}

/// core/arrange.js envSeconds for a MIDI clip: an envelope point's beat (of the clip) on the
/// time scale.
fn env_seconds(c: &EnvClip, x: f64, tm: &TempoMap) -> f64 {
    tm.time_at(tm.beat_at(c.at) + x - c.beat_offset)
}

/// core/arrange.js playedAutomation: a track's automation for `key` (seconds) as it plays,
/// within each of its MIDI clips that has an envelope for `key` the clip's instead (looped
/// every `env_loop` beats when unlinked), stepping back to the track's own at the clip's end.
/// `points` as they are when no clip has one.
pub fn played_automation(
    points: &[Point],
    key: &str,
    clips: &[EnvClip],
    tm: &TempoMap,
) -> Vec<Point> {
    let mut with: Vec<(&EnvClip, Vec<Point>)> = clips
        .iter()
        .filter_map(|c| {
            let p = points_of(c.envelopes.get(key));
            (!p.is_empty()).then_some((c, p))
        })
        .collect();
    if with.is_empty() {
        return points.to_vec();
    }
    // (A stable sort, as the page's.)
    with.sort_by(|x, y| {
        x.0.at
            .partial_cmp(&y.0.at)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out: Vec<Point> = points.to_vec();
    for (c, pts) in with {
        let (s, e) = (c.at, c.at + c.len);
        let b0 = c.beat_offset;
        let span = tm.beat_at(e) - tm.beat_at(s);
        let src = if c.env_loop > 0.0 {
            loop_points(&pts, c.env_loop, b0, b0 + span)
        } else {
            pts
        };
        let env: Vec<Point> = src
            .iter()
            .map(|p| [env_seconds(c, p[0], tm), p[1], p[2]])
            .collect();
        let own = |t: f64| value_at(&env, t).unwrap_or(0.0);
        let track = |t: f64| value_at(&out, t);
        let mut next: Vec<Point> = out.iter().filter(|p| p[0] < s - EPS).copied().collect();
        if let Some(v) = track(s) {
            next.push([s, v, 0.0]);
        }
        next.push([s, own(s), 0.0]);
        next.extend(
            env.iter()
                .filter(|p| p[0] > s + EPS && p[0] < e - EPS)
                .copied(),
        );
        next.push([e, own(e), 0.0]);
        if let Some(v) = track(e) {
            next.push([e, v, 0.0]);
        }
        next.extend(out.iter().filter(|p| p[0] > e + EPS).copied());
        out = next;
    }
    out.into_iter().map(|p| [ms(p[0]), p[1], p[2]]).collect()
}

/// core/arrange.js envLoopSeconds: an unlinked envelope's length in seconds for a clip at `at`
/// (its `env_loop` beats at the tempo where the clip starts); 0 when linked.
pub fn env_loop_seconds(at: f64, env_loop: f64, tm: &TempoMap) -> f64 {
    if env_loop.is_nan() || env_loop <= 0.0 {
        return 0.0;
    }
    tm.time_at(tm.beat_at(at) + env_loop) - at
}

/// core/lite.js NOTE_EXPR: a note's expression keys with the engine's kind codes.
const NOTE_EXPR: [(&str, f64); 3] = [("bend", 3.0), ("slide", 4.0), ("pressure", 5.0)];

/// Whether a note has any expression (MPE) of its own.
pub fn has_expr(n: &Value) -> bool {
    NOTE_EXPR.iter().any(|(k, _)| {
        n.get(k)
            .and_then(Value::as_arr)
            .is_some_and(|a| !a.is_empty())
    })
}

/// core/lite.js noteExprSteps: the notes' expression as engine steps [t (beats from `offset`,
/// times `beat`), kind code, pitch, value], ramps between points in steps of about STEP_S,
/// inside the notes and the span [0, len) beats.
pub fn note_expr_steps(notes: &[Value], offset: f64, len: f64, beat: f64) -> Vec<[f64; 4]> {
    let mut out = Vec::new();
    for n in notes {
        let (nt, nd, p) = (
            to_number(n.get("t")),
            to_number(n.get("d")),
            to_number(n.get("p")),
        );
        for (key, code) in NOTE_EXPR {
            let pts = points_of(n.get(key));
            if pts.is_empty() {
                continue;
            }
            let mut push = |t: f64, v: f64| {
                let b = nt + t.min(nd) - offset;
                if b >= 0.0 && b < len && t <= nd {
                    out.push([b * beat, code, p, v]);
                }
            };
            for i in 0..pts.len() {
                let [t, v, _] = pts[i];
                push(t, v);
                let Some(&[nt0, nv, _]) = pts.get(i + 1) else {
                    continue;
                };
                if nv == v || nt0 <= t {
                    continue;
                }
                let steps =
                    ripple_song::js::round(((nt0 - t) * beat) / STEP_S).clamp(1.0, 64.0) as usize;
                for k in 1..steps {
                    let kf = k as f64 / steps as f64;
                    push(t + (nt0 - t) * kf, v + (nv - v) * kf);
                }
            }
        }
    }
    out
}

/// Controller steps and expression steps as one list in time order (a stable sort, as the
/// page's `[...controls, ...expr].sort`).
pub fn with_expr(mut controls: Vec<[f64; 4]>, expr: Vec<[f64; 4]>) -> Vec<[f64; 4]> {
    if expr.is_empty() {
        return controls;
    }
    controls.extend(expr);
    controls.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    controls
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn steady(bpm: f64) -> TempoMap {
        let room = parse(&format!(r#"{{"tempo":{{"bpm":{bpm}}}}}"#)).unwrap();
        TempoMap::of_room(room.as_obj().unwrap())
    }

    #[test]
    fn values_between_points_as_the_page_reads_them() {
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [2.0, 0.0, 1.0],
            [3.0, 1.0, 0.0],
        ];
        assert_eq!(value_at(&[], 1.0), None);
        assert_eq!(value_at(&p, -1.0), Some(0.0));
        assert_eq!(value_at(&p, 0.5), Some(0.5));
        assert_eq!(value_at(&p, 9.0), Some(1.0));
        // A curved segment bends (lite.js curveShape).
        let v = value_at(&p, 2.5).unwrap();
        assert!(v > 0.5 && v < 1.0, "{v}");
    }

    #[test]
    fn an_unlinked_envelope_comes_round() {
        // Up over one beat, every 2 beats, over 0..5.
        let out = loop_points(&[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]], 2.0, 0.0, 5.0);
        assert_eq!(out.first(), Some(&[0.0, 0.0, 0.0]));
        assert_eq!(out.last().map(|p| p[0]), Some(5.0));
        // Each time round starts at 0 straight after the last one's end (EPS before).
        assert!(out
            .iter()
            .any(|p| (p[0] - (2.0 - EPS)).abs() < 1e-12 && p[1] == 1.0));
        assert!(out.iter().any(|p| p[0] == 2.0 && p[1] == 0.0));
        assert!(out.iter().any(|p| p[0] == 5.0 && (p[1] - 1.0).abs() < 1e-9));
        assert!(loop_points(&[], 2.0, 0.0, 1.0).is_empty());
        assert!(loop_points(&[[0.0, 1.0, 0.0]], 0.0, 0.0, 1.0).is_empty());
    }

    #[test]
    fn a_midi_clips_envelope_takes_the_tracks_place_while_it_plays() {
        let tm = steady(120.0);
        let env = parse(r#"{"gain":[[0,0.2],[2,0.8]]}"#).unwrap();
        let clip = EnvClip {
            at: 1.0,
            len: 2.0,
            envelopes: env.as_obj().unwrap().clone(),
            ..Default::default()
        };
        let track = [[0.0, 1.0, 0.0], [4.0, 1.0, 0.0]];
        let out = played_automation(&track, "gain", std::slice::from_ref(&clip), &tm);
        // The track's value up to 1 s, the clip's from there (beat 2 is 1 s on at 120), back.
        assert_eq!(
            out,
            vec![
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
                [1.0, 0.2, 0.0],
                [2.0, 0.8, 0.0],
                [3.0, 0.8, 0.0],
                [3.0, 1.0, 0.0],
                [4.0, 1.0, 0.0]
            ]
        );
        // Another key: the track's own, as it is.
        assert_eq!(
            played_automation(&track, "pan", std::slice::from_ref(&clip), &tm),
            track.to_vec()
        );
        // Unlinked every beat: it comes round each half second.
        let c = EnvClip {
            env_loop: 1.0,
            ..clip
        };
        let out = played_automation(&[], "gain", &[c], &tm);
        assert!(out.iter().any(|p| p[0] == 1.5 && p[1] == 0.2), "{out:?}");
        assert!(out.iter().any(|p| p[0] == 2.5 && p[1] == 0.2), "{out:?}");
        assert_eq!(env_loop_seconds(1.0, 2.0, &tm), 1.0);
        assert_eq!(env_loop_seconds(1.0, 0.0, &tm), 0.0);
    }

    #[test]
    fn a_notes_expression_ramps_in_steps() {
        let n =
            parse(r#"[{"p":60,"t":1,"d":1,"v":100,"bend":[[0,0],[0.5,2]],"pressure":[[0,0.5]]}]"#)
                .unwrap();
        let notes = n.as_arr().unwrap();
        assert!(has_expr(&notes[0]));
        let steps = note_expr_steps(notes, 0.0, 4.0, 0.5);
        // The bend's first point at beat 1 (0.5 s), ramping to 2 semitones over 0.25 s in 50
        // steps of 5 ms; the pressure's one point.
        assert_eq!(steps[0], [0.5, 3.0, 60.0, 0.0]);
        assert_eq!(steps.iter().filter(|s| s[1] == 3.0).count(), 51);
        assert!(steps.iter().any(|s| s == &[0.5, 5.0, 60.0, 0.5]));
        // Outside the span: nothing.
        assert!(note_expr_steps(notes, 2.0, 4.0, 0.5).is_empty());
        let both = with_expr(vec![[0.6, 0.0, 7.0, 1.0]], steps);
        assert!(both.windows(2).all(|w| w[0][0] <= w[1][0]));
    }
}
