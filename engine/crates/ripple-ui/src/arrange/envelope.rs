//! The pointer on an automation lane (the page's startAuto), for a track's lane and a return's
//! or the master's row alike: a press on a point drags it (Shift: only its value), on the line
//! between two drags the line up or down (Alt: bends it into a curve), elsewhere adds a point
//! there (on the grid; Alt: off it) and drags it; a click adds one; a double-click on a point
//! deletes it. The gesture's points are drawn as it goes and written once, at its end, as one
//! `setAutomation`.

use egui::Pos2;

use super::{Action, Arrange, Drag};
use crate::automation::env::{self, Band, Grab, Point};
use crate::automation::{self, keys, shapes, DragHow, EnvDrag};

/// Draw Mode's cell at `t`: the grid at this zoom (s).
fn grid_seconds(a: &Arrange, t: f64) -> f64 {
    a.meter
        .as_ref()
        .map_or(0.5, |m| m.grid_seconds(t, a.time.pps, a.grid_px))
}

/// One lane as the pointer sees it.
pub struct Lane<'a> {
    pub lane: usize,
    pub key: &'a str,
    pub band: Band,
    pub points: &'a [Point],
}

/// What a press at `p` would grab.
pub fn grab(l: &Lane<'_>, xs: &impl Fn(f64) -> f32, p: Pos2) -> Option<Grab> {
    env::grab(l.points, &l.band, l.key, xs, p.x, p.y)
}

/// A drag starts at `p` (`t` its time, snapped unless Alt): the gesture is the arrangement's.
pub fn press(a: &mut Arrange, l: &Lane<'_>, xs: &impl Fn(f64) -> f32, p: Pos2, t: f64, alt: bool) {
    let base = l.points.to_vec();
    let g = grab(l, xs, p);
    // The lane takes the keys, its insert marker at the point pressed or where (autokeys.js).
    let at = match g {
        Some(Grab::Point(i)) => base[i][0],
        _ => t,
    };
    keys::pressed(&mut a.auto, l.lane, l.key, at, None, &base);
    // Draw Mode: steps on the grid, one a cell under the pointer (not on a point).
    if a.auto.draw_mode && !matches!(g, Some(Grab::Point(_))) {
        let grid = grid_seconds(a, t);
        let points = shapes::paint_step(&base, t, grid, l.band.value(l.key, p.y), l.key);
        a.auto.drag = Some(EnvDrag {
            lane: l.lane,
            key: l.key.to_string(),
            base: base.clone(),
            points,
            how: DragHow::Paint(grid),
            added: true,
            y0: p.y,
        });
        a.drag = Some(Drag::Envelope);
        return;
    }
    let (how, points, added) = match g {
        Some(Grab::Segment(i)) if alt => (DragHow::Curve(i), base.clone(), false),
        Some(Grab::Segment(i)) => (DragHow::Segment(i), base.clone(), false),
        Some(Grab::Point(i)) => (DragHow::Point(i), base.clone(), false),
        None => {
            let (pts, i) = env::add_point(&base, t, l.band.value(l.key, p.y));
            (DragHow::Point(i), pts, true)
        }
    };
    a.auto.drag = Some(EnvDrag {
        lane: l.lane,
        key: l.key.to_string(),
        // A point added by the press is dragged from where it was added.
        base: points.clone(),
        points,
        how,
        added,
        y0: p.y,
    });
    a.drag = Some(Drag::Envelope);
}

/// The drag moved to `y`, time `t` (snapped unless Alt); Shift keeps a point's time.
pub fn drag_to(a: &mut Arrange, band: &Band, t: f64, y: f32, shift: bool) {
    if let Some(d) = a.auto.drag.as_mut() {
        d.points = automation::dragged(d, band, t, y, shift);
    }
}

/// The drag let go: written as one step.
pub fn release(a: &mut Arrange, out: &mut Vec<Action>) {
    if let Some(d) = a.auto.drag.take() {
        if d.points != d.base || d.added {
            let label = match d.how {
                DragHow::Curve(_) => "Curve automation",
                DragHow::Paint(_) => "Draw automation",
                _ if d.added => "Add automation point",
                _ => "Automation",
            };
            out.push(Action::Apply(automation::set_command(
                d.lane, &d.key, &d.points, label,
            )));
        }
    }
    if a.drag == Some(Drag::Envelope) {
        a.drag = None;
    }
}

/// A click (no drag) at `p`: a point added there, unless it is on the envelope's points or
/// line; the lane takes the keys (Alt on a point: that breakpoint selected, as Live's); in Draw
/// Mode one step drawn. `now`: egui's time, so a double-click's second click doesn't delete
/// what the first added.
#[allow(clippy::too_many_arguments)]
pub fn click(
    a: &mut Arrange,
    l: &Lane<'_>,
    xs: &impl Fn(f64) -> f32,
    p: Pos2,
    t: f64,
    alt: bool,
    now: f64,
    out: &mut Vec<Action>,
) {
    let g = grab(l, xs, p);
    match g {
        Some(Grab::Point(i)) if alt && !a.auto.draw_mode => {
            keys::pressed(
                &mut a.auto,
                l.lane,
                l.key,
                l.points[i][0],
                Some(i),
                l.points,
            );
            return;
        }
        Some(Grab::Point(i)) => {
            keys::pressed(&mut a.auto, l.lane, l.key, l.points[i][0], None, l.points)
        }
        _ => keys::pressed(&mut a.auto, l.lane, l.key, t, None, l.points),
    }
    if a.auto.draw_mode && !matches!(g, Some(Grab::Point(_))) {
        let grid = grid_seconds(a, t);
        let pts = shapes::paint_step(l.points, t, grid, l.band.value(l.key, p.y), l.key);
        out.push(Action::Apply(automation::set_command(
            l.lane,
            l.key,
            &pts,
            "Draw automation",
        )));
        return;
    }
    if g.is_some() {
        return;
    }
    let (pts, _) = env::add_point(l.points, t, l.band.value(l.key, p.y));
    a.auto.added_at = Some(now);
    out.push(Action::Apply(automation::set_command(
        l.lane,
        l.key,
        &pts,
        "Add automation point",
    )));
}

/// A double-click at `p`: the point there deleted.
pub fn double_click(
    a: &mut Arrange,
    l: &Lane<'_>,
    xs: &impl Fn(f64) -> f32,
    p: Pos2,
    now: f64,
    out: &mut Vec<Action>,
) {
    // The first click of this double-click added the point: it stays.
    if a.auto.added_at.is_some_and(|at| now - at < 0.5) {
        a.auto.added_at = None;
        return;
    }
    if let Some(Grab::Point(i)) = grab(l, xs, p) {
        out.push(Action::Apply(automation::set_command(
            l.lane,
            l.key,
            &env::delete_point(l.points, i),
            "Delete automation point",
        )));
    }
}

impl Arrange {
    /// The time a press on an envelope at `t` means: on the grid (Alt: off it); in Draw Mode
    /// the time itself (its cell is the grid's).
    pub(crate) fn env_time(&self, t: f64, free: bool) -> f64 {
        if self.auto.draw_mode {
            t.max(0.0)
        } else {
            self.snap(t, free)
        }
    }
}
