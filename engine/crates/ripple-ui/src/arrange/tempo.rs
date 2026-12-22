//! The tempo lane (Alt+T, or the corner's Tempo button): the song's tempo changes as a curve
//! under the ruler (steps, and ramps as slopes), the bpm at each change and the time
//! signatures where they change, as the page's (app.js startTempo, tempoDouble, editTimeSig;
//! timeline.js drawTempo; view.js tempoRange).
//!
//! A press on a change selects it and a drag moves it (up and down its tempo, Shift finer;
//! along its beat, on the grid); a click elsewhere moves the playhead; a double-click on a
//! change ramps it to the next (or steps again), on the signatures' row types a time signature
//! for that bar, elsewhere adds a change there. With a change selected the arrows step its
//! tempo (Shift: 0.1) and move it a beat, Delete takes it out, Alt+R ramps it. Every edit is a
//! ripple-song command (`addTempoPoint`, `moveTempoPoint`, `removeTempoPoint`,
//! `setTempoRamp`, `setTimeSig`, `removeTimeSig`).

use egui::{pos2, Align2, CornerRadius, Id, Pos2, Rect, Role, Sense, Shape, Stroke, Ui};
use egui::{Vec2, WidgetInfo};
use ripple_song::json::Value;
use ripple_song::Song;

use super::{obj, Action, Arrange};
use crate::bridge::{Transport, RATE};
use crate::mirror::Mirror;
use crate::tokens as t;

/// The lane's height (view.js TEMPO_H).
pub const TEMPO_H: f32 = 64.0;
/// The time signatures' row at the lane's foot.
const SIG_ROW: f32 = 16.0;
/// How near a press must be to a change to grab it (points).
const GRAB: f32 = 8.0;

/// The commands the tempo lane runs.
pub const USABLE: [&str; 9] = [
    "tempo-lane",
    "tempo-change",
    "tempo-ramp",
    "time-sig",
    "tempo-up",
    "tempo-down",
    "tempo-left",
    "tempo-right",
    "tempo-delete",
];

/// One tempo change (lite.js tempoPoints: `i` 0 is the song's own tempo).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub b: f64,
    pub bpm: f64,
    pub ramp: bool,
    pub t: f64,
}

/// The song's tempo changes.
pub fn points(song: &Song) -> Vec<Point> {
    let room = song.room().as_obj().cloned().unwrap_or_default();
    match ripple_song::time::tempo_points(&room) {
        Value::Arr(a) => a
            .iter()
            .map(|p| Point {
                b: p.get("b").and_then(Value::as_f64).unwrap_or(0.0),
                bpm: p.get("bpm").and_then(Value::as_f64).unwrap_or(120.0),
                ramp: ripple_song::js::truthy(p.get("ramp")),
                t: p.get("t").and_then(Value::as_f64).unwrap_or(0.0),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// view.js tempoRange: the bpm range the lane shows for these changes, a little past them.
pub fn range(pts: &[Point]) -> (f64, f64) {
    let lo = pts.iter().map(|p| p.bpm).fold(f64::INFINITY, f64::min);
    let hi = pts.iter().map(|p| p.bpm).fold(f64::NEG_INFINITY, f64::max);
    if !lo.is_finite() {
        return (100.0, 140.0);
    }
    let mid = (lo + hi) / 2.0;
    let half = ((hi - lo) / 2.0 + 10.0).max(20.0);
    let lo = (mid - half).max(10.0);
    (lo, lo + 2.0 * half)
}

/// view.js tempoY: a tempo's height in a lane whose top is `top`.
pub fn y_of(bpm: f64, r: (f64, f64), top: f32) -> f32 {
    top + 6.0 + ((1.0 - (bpm - r.0) / (r.1 - r.0)) as f32) * (TEMPO_H - 12.0)
}

/// view.js tempoAtY: the tempo at a height.
pub fn bpm_at_y(y: f32, r: (f64, f64), top: f32) -> f64 {
    r.0 + (1.0 - ((y - top - 6.0) / (TEMPO_H - 12.0)) as f64) * (r.1 - r.0)
}

/// Beats to a sixteenth (app.js round16).
pub fn round16(b: f64) -> f64 {
    (b * 16.0).round() / 16.0
}

/// A change's tempo kept to the field's range and two decimals.
fn clamp(v: f64) -> f64 {
    crate::transport::clamp_bpm(v)
}

/// A change being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    i: usize,
    b: f64,
    bpm: f64,
    range: (f64, f64),
    moved: bool,
}

/// The lane's state (the view's, not the song's).
#[derive(Clone, Debug)]
pub struct TempoLane {
    /// Showing under the ruler.
    pub shown: bool,
    /// The selected change (0: the song's own tempo).
    pub sel: Option<usize>,
    hot: Option<usize>,
    drag: Option<Drag>,
    /// A change just added gets selected once the song has it (its beat).
    select_at: Option<f64>,
    /// A time signature being typed: its bar (from 0) and the text.
    sig_edit: Option<(f64, String)>,
    focus: bool,
    /// The lane as last drawn, and where each change was drawn (tests aim at them).
    pub rect: Rect,
    pub drawn: Vec<Pos2>,
}

impl Default for TempoLane {
    fn default() -> Self {
        TempoLane {
            shown: false,
            sel: None,
            hot: None,
            drag: None,
            select_at: None,
            sig_edit: None,
            focus: false,
            rect: Rect::NOTHING,
            drawn: Vec::new(),
        }
    }
}

impl TempoLane {
    /// Whether a time signature is being typed (the keys wait).
    pub fn typing(&self) -> bool {
        self.sig_edit.is_some()
    }
}

fn status(s: &str) -> Action {
    Action::Status(s.into())
}

/// The lane's height while it shows.
pub fn height(a: &Arrange) -> f32 {
    if a.tempo.shown {
        TEMPO_H
    } else {
        0.0
    }
}

/// The time signature typed for bar `bar` (from 0): `setTimeSig`, or `removeTimeSig` when
/// emptied (app.js editTimeSig).
fn sig_action(bar: f64, text: &str) -> Option<Action> {
    let bar = bar + 1.0;
    match crate::transport::parse_meter(text) {
        Some((beats, unit)) => Some(Action::Apply(obj(&[
            ("cmd", "setTimeSig".into()),
            ("bar", Value::Num(bar)),
            ("beats", Value::Num(beats as f64)),
            ("unit", Value::Num(unit as f64)),
            ("label", "Time signature".into()),
        ]))),
        None if text.trim().is_empty() && bar > 1.0 => Some(Action::Apply(obj(&[
            ("cmd", "removeTimeSig".into()),
            ("bar", Value::Num(bar)),
            ("label", "Remove time signature".into()),
        ]))),
        None if text.trim().is_empty() => None,
        None => Some(status(
            "A time signature is beats/unit: 7/8, 3/4, 5/16 (1 to 32 over 1, 2, 4, 8 or 16)",
        )),
    }
}

fn add_change(a: &mut Arrange, b: f64, bpm: f64) -> Action {
    a.tempo.select_at = Some(b);
    Action::Apply(obj(&[
        ("cmd", "addTempoPoint".into()),
        ("b", Value::Num(b)),
        ("bpm", Value::Num(bpm)),
        ("label", "Tempo change".into()),
    ]))
}

fn ramp_action(pts: &[Point], i: usize) -> Action {
    if i + 1 >= pts.len() {
        return status("The last tempo stays: add a change after it to ramp to");
    }
    let on = pts[i].ramp;
    Action::Apply(obj(&[
        ("cmd", "setTempoRamp".into()),
        ("i", Value::Num(i as f64)),
        ("ramp", Value::Bool(!on)),
        ("label", if on { "Tempo step" } else { "Tempo ramp" }.into()),
    ]))
}

fn move_action(i: usize, b: Option<f64>, bpm: Option<f64>, label: &str) -> Action {
    let mut f = vec![
        ("cmd", Value::from("moveTempoPoint")),
        ("i", Value::Num(i as f64)),
    ];
    if let Some(b) = b {
        f.push(("b", Value::Num(b)));
    }
    if let Some(bpm) = bpm {
        f.push(("bpm", Value::Num(bpm)));
    }
    f.push(("label", label.into()));
    Action::Apply(obj(&f))
}

/// Runs one of [`USABLE`]: None if it isn't the tempo lane's.
pub fn run(id: &str, a: &mut Arrange, mirror: &Mirror, tr: Transport) -> Option<Vec<Action>> {
    if !USABLE.contains(&id) {
        return None;
    }
    a.refresh(mirror);
    let song = mirror.song();
    let pts = points(song);
    let now = tr.position / RATE;
    let mut out = Vec::new();
    let sel = a.tempo.sel.filter(|i| *i < pts.len());
    match id {
        "tempo-lane" => {
            a.tempo.shown = !a.tempo.shown;
            if !a.tempo.shown {
                a.tempo.sel = None;
                a.tempo.sig_edit = None;
            }
        }
        "tempo-change" => {
            a.tempo.shown = true;
            let m = a.meter.clone().expect("refreshed");
            let b = round16(m.map.beat_at(a.snap(now, false)).max(0.0));
            let bpm = bpm_at(&pts, b);
            out.push(add_change(a, b, (bpm * 100.0).round() / 100.0));
        }
        "time-sig" => {
            a.tempo.shown = true;
            let m = a.meter.clone().expect("refreshed");
            let bar = m.bar_at(m.map.beat_at(now.max(0.0)) + 1e-6);
            a.tempo.sig_edit = Some((bar.bar, format!("{}/{}", bar.count(), bar.unit)));
            a.tempo.focus = true;
        }
        "tempo-ramp" => match sel {
            Some(i) => out.push(ramp_action(&pts, i)),
            None => out.push(status("Select a tempo change first (Alt+T shows them)")),
        },
        "tempo-up" | "tempo-down" => {
            if let Some(i) = sel {
                let step = if a.mods.shift { 0.1 } else { 1.0 };
                let d = if id == "tempo-up" { step } else { -step };
                out.push(move_action(i, None, Some(clamp(pts[i].bpm + d)), "Tempo"));
            }
        }
        "tempo-left" | "tempo-right" => {
            if let Some(i) = sel.filter(|i| *i > 0) {
                let d = if id == "tempo-left" { -1.0 } else { 1.0 };
                out.push(move_action(
                    i,
                    Some(pts[i].b + d),
                    None,
                    "Move tempo change",
                ));
            }
        }
        "tempo-delete" => {
            if let Some(i) = sel.filter(|i| *i > 0) {
                a.tempo.sel = None;
                out.push(Action::Apply(obj(&[
                    ("cmd", "removeTempoPoint".into()),
                    ("i", Value::Num(i as f64)),
                    ("label", "Delete tempo change".into()),
                ])));
            }
        }
        _ => {}
    }
    Some(out)
}

/// The tempo at beat `b` (a ramp's straight in beats).
pub fn bpm_at(pts: &[Point], b: f64) -> f64 {
    let Some(i) = pts.iter().rposition(|p| p.b <= b + 1e-9) else {
        return pts.first().map_or(120.0, |p| p.bpm);
    };
    let p = pts[i];
    match pts.get(i + 1) {
        Some(n) if p.ramp && n.b > p.b => p.bpm + (n.bpm - p.bpm) * (b - p.b) / (n.b - p.b),
        _ => p.bpm,
    }
}

/// Whether a key for a tempo command works now (app.js `when`: a change selected; left, right
/// and delete not on the song's own tempo).
pub fn key_works(a: &Arrange, id: &str) -> bool {
    match a.tempo.sel {
        None => false,
        Some(0) => matches!(id, "tempo-up" | "tempo-down"),
        Some(_) => true,
    }
}

/// Draws the lane in `band` (the lanes' x range, under the ruler) and reads the pointer.
pub(super) fn show(
    ui: &mut Ui,
    a: &mut Arrange,
    song: &Song,
    band: Rect,
    enabled: bool,
    free: bool,
    out: &mut Vec<Action>,
) {
    a.tempo.rect = band;
    let pts = points(song);
    if let Some(b) = a.tempo.select_at.take() {
        a.tempo.sel = pts.iter().position(|p| (p.b - b).abs() < 1e-6);
    }
    if a.tempo.sel.is_some_and(|i| i >= pts.len()) {
        a.tempo.sel = None;
    }
    let meter = a.meter.clone().expect("refreshed");
    let top = band.min.y;
    // While dragged the curve is drawn as it would be.
    let mut shown = pts.clone();
    if let Some(d) = a.tempo.drag {
        if let Some(p) = shown.get_mut(d.i) {
            p.bpm = d.bpm;
            p.b = d.b;
            p.t = meter.map.time_at(d.b);
        }
    }
    let r = a.tempo.drag.map_or_else(|| range(&pts), |d| d.range);
    let time = a.time;
    let xs = |t: f64| band.min.x + time.x(t) as f32;
    let at = |p: &Point| pos2(xs(p.t), y_of(p.bpm, r, top));
    a.tempo.drawn = shown.iter().map(at).collect();
    let near = |pos: Pos2, drawn: &[Pos2]| {
        drawn
            .iter()
            .enumerate()
            .map(|(i, q)| (i, q.distance(pos)))
            .filter(|(_, d)| *d < GRAB)
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(i, _)| i)
    };

    // ---- The pointer ----
    let resp = ui.interact(
        band,
        Id::unique("arrange-tempo-lane"),
        Sense::click_and_drag(),
    );
    let sel_text = a
        .tempo
        .sel
        .and_then(|i| pts.get(i))
        .map(|p| {
            format!(
                "change at {}: {} bpm{}",
                meter.position(p.t),
                crate::transport::bpm_text(p.bpm),
                if p.ramp { ", ramp" } else { "" }
            )
        })
        .unwrap_or_else(|| format!("{} changes", pts.len()));
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Canvas, true, "Tempo changes");
        i.current_text_value = Some(sel_text.clone());
        i
    });
    let drawn = a.tempo.drawn.clone();
    if enabled {
        a.tempo.hot = resp.hover_pos().and_then(|p| near(p, &drawn));
        let fine = ui.input(|i| i.modifiers.shift);
        if resp.drag_started() {
            if let Some(i) = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| near(p, &drawn))
            {
                a.tempo.sel = Some(i);
                a.tempo.drag = Some(Drag {
                    i,
                    b: pts[i].b,
                    bpm: pts[i].bpm,
                    range: range(&pts),
                    moved: false,
                });
            }
        }
        if resp.dragged() {
            if let (Some(d), Some(p)) = (a.tempo.drag.as_mut(), resp.interact_pointer_pos()) {
                let raw = bpm_at_y(p.y, d.range, top);
                d.bpm = clamp(if fine {
                    (raw * 10.0).round() / 10.0
                } else {
                    raw.round()
                });
                if d.i > 0 {
                    let lo = if d.i > 1 {
                        pts[d.i - 1].b + 1.0 / 16.0
                    } else {
                        1.0 / 16.0
                    };
                    let hi = pts.get(d.i + 1).map_or(f64::INFINITY, |n| n.b - 1.0 / 16.0);
                    let tt = time.time((p.x - band.min.x) as f64);
                    let snapped = match free {
                        true => tt.max(0.0),
                        false if a.snap_on => meter.snap(tt, time.pps, a.grid_px),
                        false => tt.max(0.0),
                    };
                    d.b = round16(meter.map.beat_at(snapped)).clamp(lo, hi);
                }
                d.moved = true;
            }
        }
        if resp.drag_stopped() {
            if let Some(d) = a.tempo.drag.take().filter(|d| d.moved) {
                let b = (d.i > 0 && (d.b - pts[d.i].b).abs() > 1e-9).then_some(d.b);
                let bpm = ((d.bpm - pts[d.i].bpm).abs() > 1e-9).then_some(d.bpm);
                if b.is_some() || bpm.is_some() {
                    out.push(move_action(d.i, b, bpm, "Move tempo change"));
                }
            }
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                match near(p, &drawn) {
                    Some(i) => out.push(ramp_action(&pts, i)),
                    None => {
                        let tt = time.time((p.x - band.min.x) as f64);
                        let tt = a.snap(tt, free);
                        if p.y > band.max.y - SIG_ROW {
                            let bar = meter.bar_at(meter.map.beat_at(tt) + 1e-6);
                            a.tempo.sig_edit =
                                Some((bar.bar, format!("{}/{}", bar.count(), bar.unit)));
                            a.tempo.focus = true;
                        } else {
                            let b = round16(meter.map.beat_at(tt).max(0.0));
                            let bpm = clamp(bpm_at_y(p.y, range(&pts), top).round());
                            out.push(add_change(a, b, bpm));
                        }
                    }
                }
            }
        } else if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                a.tempo.sel = near(p, &drawn);
                if a.tempo.sel.is_none() {
                    let tt = time.time((p.x - band.min.x) as f64);
                    out.push(Action::Seek(a.snap(tt, free)));
                }
            }
        }
    }

    // ---- Drawing ----
    let p = ui.painter_at(band);
    p.rect_filled(band, CornerRadius::ZERO, t::RULER);
    p.hline(
        band.x_range(),
        band.max.y - 0.5,
        Stroke::new(1.0, t::RULER_LINE),
    );
    if !shown.is_empty() {
        let mut line = Vec::with_capacity(shown.len() * 4);
        let t0 = time.time(0.0);
        line.push(pos2(
            band.min.x,
            y_of(bpm_at(&shown, meter.map.beat_at(t0.max(0.0))), r, top),
        ));
        for (i, q) in shown.iter().enumerate() {
            let x = xs(q.t);
            if i > 0 && !shown[i - 1].ramp {
                line.push(pos2(x, y_of(shown[i - 1].bpm, r, top)));
            }
            line.push(pos2(x, y_of(q.bpm, r, top)));
            if let Some(n) = shown.get(i + 1).filter(|_| q.ramp) {
                let span = (xs(n.t) - x).abs();
                let k = ((span / 6.0).ceil() as usize).clamp(2, 64);
                for s in 1..=k {
                    let b = q.b + (n.b - q.b) * s as f64 / k as f64;
                    let bpm = q.bpm + (n.bpm - q.bpm) * s as f64 / k as f64;
                    line.push(pos2(xs(meter.map.time_at(b)), y_of(bpm, r, top)));
                }
            }
        }
        let last = shown[shown.len() - 1];
        line.push(pos2(band.max.x, y_of(last.bpm, r, top)));
        // Off-screen points far to the left are dropped (the painter clips the rest).
        line.retain(|q| q.x > band.min.x - 4000.0 && q.x < band.max.x + 4000.0);
        p.add(Shape::line(line, Stroke::new(1.5, t::ACCENT)));
        for (i, q) in shown.iter().enumerate() {
            let c = at(q);
            if c.x < band.min.x - 40.0 || c.x > band.max.x + 6.0 {
                continue;
            }
            let sel = a.tempo.sel == Some(i);
            let hot = a.tempo.hot == Some(i);
            p.circle_filled(
                c,
                if sel || hot { 4.5 } else { 3.5 },
                if sel { t::TEXT } else { t::ACCENT },
            );
            p.text(
                c + Vec2::new(6.0, -5.0),
                Align2::LEFT_BOTTOM,
                format!(
                    "{}{}",
                    (q.bpm * 100.0).round() / 100.0,
                    if q.ramp { " ramp" } else { "" }
                ),
                t::small(),
                if sel { t::TEXT } else { t::MUTED },
            );
        }
    }
    // Time signatures: the song's at its start, then each change at its bar.
    let first = meter.bar_at(0.0);
    let mut sigs = vec![(0.0, first.count(), first.unit)];
    sigs.extend(meter.sig_changes());
    for (st, num, unit) in sigs {
        let x = xs(st).max(band.min.x) + 4.0;
        if x > band.max.x {
            continue;
        }
        p.text(
            pos2(x, band.max.y - SIG_ROW + 2.0),
            Align2::LEFT_TOP,
            format!("{num}/{unit}"),
            t::small(),
            t::MUTE,
        );
    }

    // ---- A time signature being typed ----
    if let Some((bar, mut text)) = a.tempo.sig_edit.take() {
        let x = xs(meter.map.time_at(meter.bar_beat(bar))).clamp(band.min.x, band.max.x - 140.0);
        let mut done: Option<bool> = None;
        egui::Area::new(Id::unique("arrange-time-sig"))
            .fixed_pos(pos2(x + 2.0, band.max.y - 22.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(t::SUNKEN)
                    .stroke(Stroke::new(1.0, t::ACCENT))
                    .corner_radius(CornerRadius::same(t::RADIUS_CHIP))
                    .show(ui, |ui| {
                        let f = ui.add(
                            egui::TextEdit::singleline(&mut text)
                                .desired_width(60.0)
                                .font(t::small()),
                        );
                        f.widget_info(|| {
                            WidgetInfo::text_edit(
                                true,
                                String::new(),
                                text.clone(),
                                "Time signature from this bar",
                            )
                        });
                        let f = f.on_hover_text(format!(
                            "Time signature from bar {} (7/8, 3/4…); empty to remove a change",
                            bar + 1.0
                        ));
                        if std::mem::take(&mut a.tempo.focus) {
                            f.request_focus();
                        } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            done = Some(false);
                        } else if f.lost_focus() {
                            done = Some(true);
                        }
                    });
            });
        match done {
            None => a.tempo.sig_edit = Some((bar, text)),
            Some(false) => {}
            Some(true) => out.extend(sig_action(bar, &text)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(b: f64, bpm: f64, ramp: bool) -> Point {
        Point {
            b,
            bpm,
            ramp,
            t: b / 2.0,
        }
    }

    #[test]
    fn the_scale_is_view_js_tempo_range() {
        assert_eq!(range(&[pt(0.0, 120.0, false)]), (100.0, 140.0));
        assert_eq!(
            range(&[pt(0.0, 100.0, false), pt(4.0, 180.0, false)]),
            (90.0, 190.0)
        );
        let r = (100.0, 140.0);
        let y = y_of(130.0, r, 50.0);
        assert!((bpm_at_y(y, r, 50.0) - 130.0).abs() < 1e-6);
        assert_eq!(y_of(140.0, r, 50.0), 56.0);
    }

    #[test]
    fn a_ramp_is_straight_in_beats() {
        let pts = [pt(0.0, 100.0, true), pt(8.0, 140.0, false)];
        assert_eq!(bpm_at(&pts, 4.0), 120.0);
        assert_eq!(bpm_at(&pts, 10.0), 140.0);
        let steps = [pt(0.0, 100.0, false), pt(8.0, 140.0, false)];
        assert_eq!(bpm_at(&steps, 4.0), 100.0);
        assert_eq!(round16(1.03), 1.0);
    }

    #[test]
    fn time_signatures_typed_become_commands() {
        let Some(Action::Apply(c)) = sig_action(2.0, "7/8") else {
            panic!()
        };
        assert_eq!(c.get("cmd").and_then(Value::as_str), Some("setTimeSig"));
        assert_eq!(c.get("bar").and_then(Value::as_f64), Some(3.0));
        let Some(Action::Apply(c)) = sig_action(2.0, "") else {
            panic!()
        };
        assert_eq!(c.get("cmd").and_then(Value::as_str), Some("removeTimeSig"));
        assert!(sig_action(0.0, "").is_none());
        assert!(matches!(sig_action(0.0, "9/7"), Some(Action::Status(_))));
    }
}
