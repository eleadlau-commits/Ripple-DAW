//! Editing clips on the arrangement, as the page does (app.js startDrag and the clip commands,
//! view.js grab and boxed; arrange-ui.js consolidate):
//!
//! - a press on a clip picks what it grabs ([`grab`]): its fade handles (the small squares at
//!   its top corners), its edges (trim) or its body; Shift (or Ctrl) a click adds it to the
//!   selection or takes it out; a press on empty space drags a box that selects the clips it
//!   touches and makes the time selection across the tracks it covers;
//! - a body dragged moves the selected clips, along the grid (Alt: off the grid) and across
//!   tracks; Alt+Shift (or Ctrl) drags a copy; an edge trims; a fade handle fades, or where
//!   two audio clips meet drags their crossfade;
//! - the commands: Delete, Select all, Split (Ctrl+E), Duplicate (Ctrl+D), Cut, Copy and Paste
//!   (at the playhead, on the focused track), the arrows nudge the selected clips (a beat,
//!   Shift a bar) and move them a track up or down, Consolidate (Ctrl+J: MIDI clips), the
//!   grid narrower and wider (Ctrl+1, Ctrl+2) and Snap (Ctrl+4), Punch-In and Punch-Out.
//!
//! Every change is a ripple-song command (`moveClip`, `copyClip`, `resizeClip`, `fadeClip`,
//! `setCrossfade`, `splitClip`, `removeClip`, `consolidateMidi`, `updateMidi`, `updateItem`),
//! several as one `batch`: one undo step each. While a drag is under way nothing changes in the
//! song: the canvas draws the clips where they would land ([`shown`], [`paint_moving`]).

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use egui::{pos2, CornerRadius, Painter, Pos2, Rect, Response, Stroke, StrokeKind, Ui};
use ripple_song::json::Value;
use ripple_song::Song;

use super::clips::{self, ClipFrame, ClipPainter, ClipView, Entry, Index};
use super::select::{Pick, TimeSel};
use super::{obj, Action, Arrange, Drag};
use crate::mirror::TrackRow;
use crate::tokens as t;

/// view.js EDGE_PX, HANDLE_PX: how near an edge trims, how big a fade handle is.
pub const EDGE_PX: f32 = 6.0;
pub const HANDLE_PX: f32 = 8.0;

/// What a press on a clip grabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Body,
    Start,
    End,
    FadeIn,
    FadeOut,
}

/// view.js grab: on a clip drawn from `x0` to `x1` whose fades end at `fx0` and `fx1`, its top
/// at `top`, what a press at (`x`, `y`) grabs.
pub fn part_at(x0: f32, x1: f32, fx0: f32, fx1: f32, top: f32, x: f32, y: f32) -> Part {
    if y - top < HANDLE_PX + 2.0 && x1 - x0 > 4.0 * HANDLE_PX {
        if (x - (x0 + HANDLE_PX / 2.0).max(fx0)).abs() <= HANDLE_PX / 2.0 + 1.0 {
            return Part::FadeIn;
        }
        if (x - (x1 - HANDLE_PX / 2.0).min(fx1)).abs() <= HANDLE_PX / 2.0 + 1.0 {
            return Part::FadeOut;
        }
    }
    if x1 - x0 > 3.0 * EDGE_PX {
        if x - x0 <= EDGE_PX {
            return Part::Start;
        }
        if x1 - x <= EDGE_PX {
            return Part::End;
        }
    }
    Part::Body
}

/// A clip's place and fades as drawn (s).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub at: f64,
    pub len: f64,
    pub offset: f64,
    pub fade_in: f64,
    pub fade_out: f64,
}

impl Shape {
    pub fn of(e: &Entry) -> Shape {
        Shape {
            at: e.at,
            len: e.len,
            offset: e.offset,
            fade_in: e.fade_in,
            fade_out: e.fade_out,
        }
    }
}

/// app.js shape: a clip as it would be with one edge or fade dragged to time `t` (the limits
/// core/lite.js keeps). `length` is how much audio it can show (MIDI: no end). A MIDI clip's
/// start goes back to the timeline's start at most (its notes before it come back as the
/// command reads them).
pub fn shape(k: Shape, length: f64, midi: bool, part: Part, t: f64) -> Shape {
    match part {
        Part::Start => {
            let lo = if midi { 0.0 } else { k.at - k.offset };
            let at = t.min(k.at + k.len - 0.01).max(lo);
            let d = at - k.at;
            Shape {
                at,
                offset: if midi { k.offset } else { k.offset + d },
                len: k.len - d,
                fade_in: k.fade_in.min(k.len - d),
                ..k
            }
        }
        Part::End => {
            let len = (t - k.at).min(length - k.offset).max(0.01);
            Shape {
                len,
                fade_out: k.fade_out.min(len),
                ..k
            }
        }
        Part::FadeIn => Shape {
            fade_in: (t - k.at).min(k.len - k.fade_out).max(0.0),
            ..k
        },
        Part::FadeOut => Shape {
            fade_out: (k.at + k.len - t).min(k.len - k.fade_in).max(0.0),
            ..k
        },
        Part::Body => k,
    }
}

/// arrange.js crossfadeNeighbours for one lane's clips (in time order, as the index keeps
/// them): for each audio clip, the clip before it that reaches it (the one ending last).
pub fn neighbours(list: &[Entry]) -> Vec<Option<usize>> {
    let audio: Vec<usize> = (0..list.len()).filter(|&i| !list[i].is_midi()).collect();
    let mut out = vec![None; list.len()];
    let mut best: Option<usize> = None;
    let mut k = 0;
    for &j in &audio {
        let c = &list[j];
        while k < audio.len() && list[audio[k]].at < c.at - 0.0005 {
            let i = audio[k];
            k += 1;
            let e = list[i].end();
            let better = match best {
                None => true,
                Some(b) => e > list[b].end() || (e == list[b].end() && i < b),
            };
            if better {
                best = Some(i);
            }
        }
        if let Some(b) = best {
            if list[b].end() >= c.at - 0.0005 {
                out[j] = Some(b);
            }
        }
    }
    out
}

/// app.js xfadeTarget: the clip whose crossfade a fade handle of clip `i` drags (it at its
/// start when a clip meets it there, or at its end the clip it meets), and how long that
/// crossfade can be (arrange.js maxCrossfade).
pub fn xfade_target(list: &[Entry], i: usize, part: Part) -> Option<(usize, f64)> {
    let c = list.get(i)?;
    if c.is_midi() {
        return None;
    }
    let n = neighbours(list);
    let b = match part {
        Part::FadeIn => n[i].map(|_| i)?,
        Part::FadeOut => (0..list.len())
            .find(|&k| n[k] == Some(i) && (list[k].at - c.end()).abs() < 0.0015 + list[k].xfade)?,
        _ => return None,
    };
    let a = n[b]?;
    Some((b, list[b].len.min(list[a].len).max(0.0)))
}

/// What a press started.
#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    /// Empty space (Shift held: a box adds to the selection).
    Empty { shift: bool },
    /// A clip's part; `ctrl`: a click toggles it, a drag copies; `copy`: Alt+Shift.
    Clip {
        e: Box<Entry>,
        part: Part,
        ctrl: bool,
        copy: bool,
    },
    /// Done at the press (Shift-click on a clip).
    Done,
}

/// The clips being moved: where they started, and the one grabbed.
#[derive(Debug)]
pub struct Moving {
    pub anchor: Entry,
    /// The time under the pointer when it was grabbed.
    pub t0: f64,
    pub copy: bool,
    pub clips: Vec<Entry>,
    pub ids: HashSet<String>,
    min_at: f64,
    min_lane: usize,
    max_lane: usize,
}

impl PartialEq for Moving {
    fn eq(&self, o: &Moving) -> bool {
        std::ptr::eq(self, o)
    }
}

/// The lanes' place on the screen and how far down they are scrolled.
#[derive(Clone, Copy, Debug)]
pub struct Geo {
    pub lanes: Rect,
    pub scroll_y: f32,
}

impl Geo {
    pub fn row_at(&self, a: &Arrange, y: f32) -> Option<usize> {
        a.rows.at(y - self.lanes.min.y + self.scroll_y)
    }
    pub fn row_rect(&self, a: &Arrange, r: usize) -> Rect {
        let (top, bottom) = a.rows.span(r);
        Rect::from_min_max(
            pos2(self.lanes.min.x, self.lanes.min.y + top - self.scroll_y),
            pos2(self.lanes.max.x, self.lanes.min.y + bottom - self.scroll_y),
        )
    }
    pub fn x(&self, a: &Arrange, t: f64) -> f32 {
        self.lanes.min.x + a.time.x(t) as f32
    }
    pub fn t(&self, a: &Arrange, x: f32) -> f64 {
        a.time.time((x - self.lanes.min.x) as f64)
    }
}

/// The clip under `p` and what a press there grabs (MIDI clips have no fades: their handles
/// are the body's).
pub fn grab(a: &Arrange, g: Geo, p: Pos2) -> Option<(usize, usize, Part)> {
    let r = g.row_at(a, p.y)?;
    let lane = *a.rows.lanes.get(r)?;
    let index = a.index.as_ref()?;
    let list = index.lanes.get(lane)?;
    let t = g.t(a, p.x);
    let tol = 1.0 / a.time.pps;
    let i = list
        .iter()
        .enumerate()
        .rev()
        .find(|(_, e)| t >= e.at - tol && t <= e.end() + tol)?
        .0;
    let e = &list[i];
    let rr = g.row_rect(a, r);
    let part = part_at(
        g.x(a, e.at),
        g.x(a, e.end()),
        g.x(a, e.at + e.fade_in),
        g.x(a, e.end() - e.fade_out),
        rr.min.y + 2.0,
        p.x,
        p.y,
    );
    let part = match part {
        Part::FadeIn | Part::FadeOut if e.is_midi() => Part::Body,
        p => p,
    };
    Some((lane, i, part))
}

fn entry(a: &Arrange, lane: usize, i: usize) -> Option<Entry> {
    a.index.as_ref()?.lanes.get(lane)?.get(i).cloned()
}

/// The selected clips, as the index has them.
pub fn selected(a: &Arrange) -> Vec<Entry> {
    match &a.index {
        Some(ix) if !a.sel.clips.is_empty() => ix
            .all()
            .filter(|e| a.sel.clips.contains(&e.id))
            .cloned()
            .collect(),
        _ => Vec::new(),
    }
}

/// The selection's span: the time selection, else the selected clips' (app.js selectionSpan).
pub fn selection_span(a: &Arrange) -> Option<(f64, f64)> {
    if let Some(s) = a.sel.time.filter(TimeSel::is_range) {
        return Some((s.start, s.end));
    }
    span(&selected(a))
}

/// The selected clips' span.
pub fn span_of_selected(a: &Arrange) -> Option<(f64, f64)> {
    span(&selected(a))
}

fn span(cs: &[Entry]) -> Option<(f64, f64)> {
    if cs.is_empty() {
        return None;
    }
    let a = cs.iter().map(|c| c.at).fold(f64::INFINITY, f64::min);
    let b = cs.iter().map(|c| c.end()).fold(f64::NEG_INFINITY, f64::max);
    Some((a, b))
}

/// Several commands as one undo step (one alone as itself).
pub fn batch(label: &str, mut cmds: Vec<Value>) -> Value {
    if cmds.len() == 1 {
        let mut c = cmds.pop().expect("one");
        if let Value::Obj(o) = &mut c {
            o.insert("label", Value::from(label));
        }
        return c;
    }
    obj(&[
        ("cmd", "batch".into()),
        ("cmds", Value::Arr(cmds)),
        ("label", label.into()),
    ])
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        one.into()
    } else {
        many.into()
    }
}

/// The ids of the clips a command answered (a clip, or a batch's list of them).
pub fn answered_ids(v: &Value) -> Vec<String> {
    let id = |x: &Value| match x.get("id") {
        Some(Value::Str(s)) => Some(s.clone()),
        Some(Value::Null) | None => None,
        Some(v) => Some(v.to_json()),
    };
    match v {
        Value::Arr(list) => list.iter().filter_map(id).collect(),
        v => id(v).into_iter().collect(),
    }
}

// ---- The pointer over the lanes ----

/// Presses, drags, clicks and right-clicks on the lanes (`resp`: their widget).
#[allow(clippy::too_many_arguments)]
pub(super) fn pointer(
    ui: &Ui,
    a: &mut Arrange,
    focus: &mut usize,
    resp: &Response,
    g: Geo,
    n: usize,
    free: bool,
    out: &mut Vec<Action>,
) {
    let (pressed, mods) = ui.input(|i| (i.pointer.primary_pressed(), i.modifiers));
    if pressed && resp.hovered() {
        if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
            a.press = Some(press_at(a, focus, g, p, mods));
        }
    }
    if resp.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin());
        if let (Some(press), Some(p)) = (a.press.clone(), origin) {
            start_drag(a, g, p, press, n);
        }
    }
    if resp.dragged() {
        if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            update_drag(a, focus, g, p, n, free);
        }
    }
    if resp.drag_stopped() {
        finish_drag(a, focus, n, out);
        a.press = None;
    }
    if resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            click(ui, a, focus, g, p, free, out);
        }
        a.press = None;
    }
    // A double-click on a clip opens its editor in the bottom panel.
    if resp.double_clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            if let Some((lane, i, _)) = grab(a, g, p) {
                if let Some(e) = entry(a, lane, i) {
                    out.push(Action::OpenClip(e.id.clone()));
                }
            } else if let Some(r) = a.rows.at(p.y - g.lanes.min.y + g.scroll_y) {
                // On empty space: a new MIDI clip there (an instrument track's: app.js dblclick).
                let lane = a.rows.lanes[r];
                let t = a.time.time((p.x - g.lanes.min.x) as f64);
                out.push(Action::NewMidiClip(lane, t));
            }
        }
    }
    if resp.secondary_clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            if let Some((lane, i, _)) = grab(a, g, p) {
                let Some(e) = entry(a, lane, i) else { return };
                if !a.sel.clips.contains(&e.id) {
                    a.sel.only(&e.id);
                    a.sel.time = None;
                }
                let mut items =
                    super::menus::clip_items(a.sel.clips.len(), !a.clipboard.is_empty());
                if !e.is_midi() {
                    let range = a.sel.time.is_some_and(|t| t.is_range());
                    items.extend(super::menus::stem_items(a.sel.clips.len(), range));
                }
                super::menus::open(a, super::menus::MenuKind::Clip { id: e.id }, items, p);
            }
        }
    }
    // Show what a press would grab.
    if a.drag.is_none() {
        if let Some(p) = resp.hover_pos() {
            if let Some((_, _, part)) = grab(a, g, p) {
                ui.ctx().set_cursor_icon(match part {
                    Part::Body => egui::CursorIcon::Grab,
                    Part::Start | Part::End => egui::CursorIcon::ResizeHorizontal,
                    Part::FadeIn | Part::FadeOut => egui::CursorIcon::ResizeColumn,
                });
            }
        }
    } else if matches!(a.drag, Some(Drag::Move { .. })) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

fn press_at(a: &mut Arrange, focus: &mut usize, g: Geo, p: Pos2, mods: egui::Modifiers) -> Press {
    let Some((lane, i, part)) = grab(a, g, p) else {
        return Press::Empty { shift: mods.shift };
    };
    let Some(e) = entry(a, lane, i) else {
        return Press::Done;
    };
    if part == Part::Body && mods.shift && !mods.alt {
        // Shift-click adds or takes away a clip.
        a.sel.toggle(&e.id);
        return Press::Done;
    }
    let ctrl = part == Part::Body && mods.command && !mods.alt;
    if !ctrl && !a.sel.clips.contains(&e.id) {
        // A clip not yet selected: it alone, and the time selection lets go.
        a.sel.only(&e.id);
        a.sel.time = None;
    }
    if part != Part::Body {
        a.pick(focus, e.lane, Pick::Only);
    }
    Press::Clip {
        e: Box::new(e),
        part,
        ctrl,
        copy: mods.alt && mods.shift,
    }
}

fn start_drag(a: &mut Arrange, g: Geo, p: Pos2, press: Press, n: usize) {
    match press {
        Press::Empty { shift } => {
            let base = if shift {
                a.sel.clips.clone()
            } else {
                BTreeSet::new()
            };
            a.drag = Some(Drag::Box {
                t0: g.t(a, p.x),
                y0: p.y - g.lanes.min.y + g.scroll_y,
                base: Arc::new(base),
            });
        }
        Press::Clip {
            e,
            part,
            ctrl,
            copy,
        } => match part {
            Part::Body => {
                if ctrl {
                    a.sel.clips.insert(e.id.clone());
                }
                let clips = selected(a);
                if clips.is_empty() || n == 0 {
                    return;
                }
                let m = Moving {
                    t0: g.t(a, p.x),
                    copy: copy || ctrl,
                    ids: clips.iter().map(|c| c.id.clone()).collect(),
                    min_at: clips.iter().map(|c| c.at).fold(f64::INFINITY, f64::min),
                    min_lane: clips.iter().map(|c| c.lane).min().unwrap_or(0),
                    max_lane: clips.iter().map(|c| c.lane).max().unwrap_or(0),
                    clips,
                    anchor: *e,
                };
                a.drag = Some(Drag::Move {
                    m: Arc::new(m),
                    dt: 0.0,
                    dl: 0,
                });
            }
            Part::FadeIn | Part::FadeOut => {
                let list = a.index.as_ref().and_then(|ix| ix.lanes.get(e.lane));
                let i = list.and_then(|l| l.iter().position(|x| x.id == e.id));
                let target = list.zip(i).and_then(|(l, i)| {
                    xfade_target(l, i, part).map(|(b, most)| (l[b].clone(), most))
                });
                a.drag = Some(match target {
                    Some((b, most)) => Drag::Xfade {
                        b: Box::new(b),
                        most,
                        value: None,
                    },
                    None => Drag::Edge {
                        e,
                        part,
                        value: None,
                    },
                });
            }
            _ => {
                a.drag = Some(Drag::Edge {
                    e,
                    part,
                    value: None,
                })
            }
        },
        Press::Done => {}
    }
}

fn update_drag(a: &mut Arrange, focus: &mut usize, g: Geo, p: Pos2, n: usize, free: bool) {
    let Some(drag) = a.drag.take() else { return };
    let t = g.t(a, p.x);
    a.drag = Some(match drag {
        Drag::Box { t0, y0, base } => {
            boxed(a, focus, g, p, t0, y0, &base, free);
            Drag::Box { t0, y0, base }
        }
        Drag::Move { m, .. } => {
            let mut dt = a.snap(m.anchor.at + (t - m.t0), free) - m.anchor.at;
            dt = dt.max(-m.min_at);
            let last = a.rows.lanes.last().copied().unwrap_or(0);
            let y = p.y.clamp(g.lanes.min.y, g.lanes.max.y - 1.0);
            let under = g
                .row_at(a, y)
                .map_or(last, |r| a.rows.lanes[r])
                .min(n.saturating_sub(1));
            let dl = (under as i64 - m.anchor.lane as i64)
                .max(-(m.min_lane as i64))
                .min(n as i64 - 1 - m.max_lane as i64);
            Drag::Move { m, dt, dl }
        }
        Drag::Edge { e, part, .. } => {
            let v = if matches!(part, Part::FadeIn | Part::FadeOut) {
                t
            } else {
                a.snap(t, free)
            };
            Drag::Edge {
                e,
                part,
                value: Some(v),
            }
        }
        Drag::Xfade { b, most, .. } => {
            let v = (2.0 * (t - b.at).abs()).clamp(0.0, most);
            Drag::Xfade {
                b,
                most,
                value: Some(v),
            }
        }
        d => d,
    });
}

/// A box from (`t0`, `y0`: the time and the rows' height where it began) to `p`: the clips it
/// touches selected (with `base`), the time selection across the tracks it covers.
#[allow(clippy::too_many_arguments)]
fn boxed(
    a: &mut Arrange,
    focus: &mut usize,
    g: Geo,
    p: Pos2,
    t0: f64,
    y0: f32,
    base: &BTreeSet<String>,
    free: bool,
) {
    if a.rows.is_empty() {
        return;
    }
    let last = a.rows.len() - 1;
    let row0 = a.rows.at(y0).unwrap_or(last);
    let y1 = p.y.clamp(g.lanes.min.y, g.lanes.max.y - 1.0);
    let row1 = g.row_at(a, y1).unwrap_or(last);
    let t1 = g.t(a, p.x);
    let (ta, tb) = (t0.min(t1), t0.max(t1));
    let (r0, r1) = (row0.min(row1), row0.max(row1));
    let lanes_in = a.rows.lanes_between(r0, r1);
    let mut clips = base.clone();
    if let Some(ix) = &a.index {
        for &l in &lanes_in {
            clips.extend(ix.in_window(l, ta, tb).map(|e| e.id.clone()));
        }
    }
    a.sel.clips = clips;
    let (sa, sb) = (a.snap(ta, free), a.snap(tb, free));
    a.sel.time = Some(TimeSel {
        start: sa,
        end: sb.max(sa),
        first: a.rows.lanes[r0],
        last: a.rows.lanes[r1],
    });
    a.sel.lanes = lanes_in.into_iter().collect();
    a.sel.anchor = a.rows.lanes[row0];
    *focus = a.rows.lanes[row0];
}

fn finish_drag(a: &mut Arrange, focus: &mut usize, n: usize, out: &mut Vec<Action>) {
    let Some(drag) = a.drag.take() else { return };
    match drag {
        Drag::Move { m, dt, dl } => {
            if dt == 0.0 && dl == 0 {
                a.pick(focus, m.anchor.lane, Pick::Only);
                return;
            }
            let k = m.clips.len();
            let cmds = m
                .clips
                .iter()
                .map(|c| {
                    obj(&[
                        ("cmd", if m.copy { "copyClip" } else { "moveClip" }.into()),
                        ("id", c.id.as_str().into()),
                        ("at", Value::Num(c.at + dt)),
                        ("lane", Value::Num((c.lane as i64 + dl) as f64)),
                    ])
                })
                .collect();
            let label = if m.copy {
                plural(k, "Copy clip", "Copy clips")
            } else {
                plural(k, "Move clip", "Move clips")
            };
            if m.copy {
                a.select_made = true;
            }
            out.push(Action::Apply(batch(&label, cmds)));
            let lane = (m.anchor.lane as i64 + dl).clamp(0, n as i64 - 1) as usize;
            a.pick(focus, lane, Pick::Only);
        }
        Drag::Edge {
            e,
            part,
            value: Some(v),
        } => {
            let cmd = match part {
                Part::Start | Part::End => obj(&[
                    ("cmd", "resizeClip".into()),
                    ("id", e.id.as_str().into()),
                    (
                        "edge",
                        if part == Part::Start { "start" } else { "end" }.into(),
                    ),
                    ("t", Value::Num(v)),
                    ("label", "Trim clip".into()),
                ]),
                _ => {
                    let k = shape(Shape::of(&e), e.length, e.is_midi(), part, v);
                    obj(&[
                        ("cmd", "fadeClip".into()),
                        ("id", e.id.as_str().into()),
                        ("fadeIn", Value::Num(k.fade_in)),
                        ("fadeOut", Value::Num(k.fade_out)),
                        ("label", "Fade".into()),
                    ])
                }
            };
            out.push(Action::Apply(cmd));
        }
        Drag::Xfade {
            b, value: Some(v), ..
        } => {
            out.push(Action::Apply(obj(&[
                ("cmd", "setCrossfade".into()),
                ("id", b.id.as_str().into()),
                ("seconds", Value::Num(v)),
                ("label", "Crossfade".into()),
            ])));
        }
        _ => {}
    }
}

fn click(
    ui: &Ui,
    a: &mut Arrange,
    focus: &mut usize,
    g: Geo,
    p: Pos2,
    free: bool,
    out: &mut Vec<Action>,
) {
    let mods = super::canvas::click_modifiers(ui);
    match a.press.clone() {
        Some(Press::Clip { e, ctrl, .. }) => {
            if ctrl {
                a.sel.toggle(&e.id);
            }
            a.pick(focus, e.lane, if ctrl { Pick::Toggle } else { Pick::Only });
        }
        Some(Press::Done) => {}
        _ => {
            let t1 = a.snap(g.t(a, p.x), free);
            match (mods.shift, a.sel.time) {
                // Shift extends the time selection to here.
                (true, Some(s)) => {
                    let lane = g.row_at(a, p.y).map(|r| a.rows.lanes[r]).unwrap_or(s.last);
                    a.sel.time = Some(TimeSel {
                        start: s.start.min(t1),
                        end: s.end.max(t1),
                        first: s.first.min(lane),
                        last: s.last.max(lane),
                    });
                }
                _ => {
                    // A plain click on empty space: deselect, pick the track, move the
                    // playhead there.
                    a.sel.time = None;
                    if !mods.shift {
                        a.sel.clips.clear();
                    }
                    if let Some(r) = g.row_at(a, p.y) {
                        let how = if mods.command {
                            Pick::Toggle
                        } else if mods.shift {
                            Pick::Run
                        } else {
                            Pick::Only
                        };
                        let lane = a.rows.lanes[r];
                        a.pick(focus, lane, how);
                    }
                    out.push(Action::Seek(t1));
                }
            }
        }
    }
}

// ---- Drawing what a drag would do ----

/// How the canvas draws a clip while a drag is under way.
pub enum Shown {
    /// Where it is.
    Normal,
    /// Being moved (drawn where it would land instead).
    Hidden,
    /// An edge or fade dragged.
    Shaped(Shape),
}

pub(super) fn shown(drag: &Option<Drag>, e: &Entry) -> Shown {
    match drag {
        Some(Drag::Move { m, .. }) if !m.copy && m.ids.contains(&e.id) => Shown::Hidden,
        Some(Drag::Edge {
            e: d,
            part,
            value: Some(v),
        }) if d.id == e.id => Shown::Shaped(shape(Shape::of(e), e.length, e.is_midi(), *part, *v)),
        _ => Shown::Normal,
    }
}

/// The clips being moved, where they would land (those on rows `vis` within `t0..t1`).
#[allow(clippy::too_many_arguments)]
pub fn paint_moving(
    a: &Arrange,
    p: &Painter,
    painter: &mut dyn ClipPainter,
    tracks: &[TrackRow],
    song: &Song,
    g: Geo,
    vis: std::ops::Range<usize>,
    (t0, t1): (f64, f64),
) {
    let Some(Drag::Move { m, dt, dl }) = &a.drag else {
        return;
    };
    let index = a.index.as_ref();
    for c in &m.clips {
        let lane = (c.lane as i64 + dl).max(0) as usize;
        let at = c.at + dt;
        if at > t1 || at + c.len < t0 {
            continue;
        }
        let Some(r) = a.rows.row(lane).filter(|r| vis.contains(r)) else {
            continue;
        };
        let Some(tr) = tracks.get(lane) else { continue };
        let rr = g.row_rect(a, r);
        let area = rr.intersect(g.lanes);
        if area.height() <= 0.0 {
            continue;
        }
        let rect = Rect::from_min_max(
            pos2(g.x(a, at), rr.min.y),
            pos2(g.x(a, at + c.len), rr.max.y - 1.0),
        );
        // The saved clip (the index's own), so the painter finds it.
        let src = index
            .and_then(|ix| ix.find(c.lane, &c.id))
            .map(|e| e.src)
            .unwrap_or(c.src);
        let cv = ClipView {
            id: &c.id,
            kind: c.kind,
            lane: c.lane,
            at,
            len: c.len,
            offset: c.offset,
            name: &c.name,
            color: tr.color,
            muted: tr.mute,
            frozen: tr.frozen,
            folded: false,
            selected: true,
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            source: clips::source(song, src),
        };
        let frame = ClipFrame {
            rect,
            clip: area,
            pps: a.time.pps,
            song,
        };
        painter.paint(&p.with_clip_rect(area), &cv, &frame);
    }
}

/// The box being dragged and a crossfade being dragged, over the clips.
pub fn paint_overlay(a: &Arrange, p: &Painter, g: Geo, pointer: Option<Pos2>) {
    match &a.drag {
        Some(Drag::Box { t0, y0, .. }) => {
            let Some(q) = pointer else { return };
            let start = pos2(g.x(a, *t0), g.lanes.min.y + y0 - g.scroll_y);
            let r = Rect::from_two_pos(start, q).intersect(g.lanes);
            p.rect(
                r,
                CornerRadius::ZERO,
                t::BOX,
                Stroke::new(1.0, t::BOX_LINE),
                StrokeKind::Inside,
            );
        }
        Some(Drag::Xfade {
            b, value: Some(v), ..
        }) => {
            let Some(r) = a.rows.row(b.lane) else { return };
            let rr = g.row_rect(a, r);
            let band = Rect::from_x_y_ranges(
                g.x(a, b.at - v / 2.0)..=g.x(a, b.at + v / 2.0).max(g.x(a, b.at - v / 2.0) + 1.0),
                rr.min.y + 2.0..=rr.max.y - 3.0,
            );
            p.rect_filled(band.intersect(g.lanes), CornerRadius::ZERO, t::XFADE_DRAG);
        }
        _ => {}
    }
}

// ---- The commands ----

/// Split (Ctrl+E): the selected clips at the playhead, or with none there the clip under it
/// on the focused track (Ableton's).
pub fn split(a: &mut Arrange, t: f64, focus: usize) -> Vec<Action> {
    let inside = |c: &Entry| t > c.at && t < c.end();
    let mut cs: Vec<Entry> = selected(a).into_iter().filter(inside).collect();
    if cs.is_empty() {
        cs = a
            .index
            .as_ref()
            .and_then(|ix| ix.lanes.get(focus))
            .map(|l| l.iter().filter(|c| inside(c)).cloned().collect())
            .unwrap_or_default();
    }
    if cs.is_empty() {
        return vec![Action::Status("Nothing under the playhead to split".into())];
    }
    a.select_made = true;
    let cmds = cs
        .iter()
        .map(|c| {
            obj(&[
                ("cmd", "splitClip".into()),
                ("id", c.id.as_str().into()),
                ("t", Value::Num(t)),
            ])
        })
        .collect();
    vec![Action::Apply(batch("Split", cmds))]
}

/// Duplicate (Ctrl+D): the selection right after itself, as a block.
pub fn duplicate(a: &mut Arrange) -> Vec<Action> {
    let cs = selected(a);
    let Some((from, to)) = span(&cs) else {
        return vec![Action::Status("Select clips to duplicate".into())];
    };
    let len = to - from;
    a.select_made = true;
    let cmds = cs
        .iter()
        .map(|c| {
            obj(&[
                ("cmd", "copyClip".into()),
                ("id", c.id.as_str().into()),
                ("at", Value::Num(c.at + len)),
            ])
        })
        .collect();
    vec![Action::Apply(batch("Duplicate", cmds))]
}

/// Copy (Ctrl+C): the selected clips, each by where it sits from the first and the top one.
pub fn copy(a: &mut Arrange) -> Vec<Action> {
    let cs = selected(a);
    let Some((from, _)) = span(&cs) else {
        return vec![Action::Status("Select clips to copy".into())];
    };
    let top = cs.iter().map(|c| c.lane).min().unwrap_or(0);
    a.clipboard = cs
        .iter()
        .map(|c| (c.id.clone(), c.at - from, c.lane - top))
        .collect();
    vec![Action::Status(if cs.len() > 1 {
        format!("Copied {} clips", cs.len())
    } else {
        "Copied a clip".into()
    })]
}

/// Delete (Delete, Backspace): the selected clips (recordings go to the bin).
pub fn delete(a: &mut Arrange) -> Vec<Action> {
    let ids: Vec<String> = a.sel.clips.iter().cloned().collect();
    a.sel.clear();
    if ids.is_empty() {
        return Vec::new();
    }
    let cmds = ids
        .iter()
        .map(|id| obj(&[("cmd", "removeClip".into()), ("id", id.as_str().into())]))
        .collect();
    vec![Action::Apply(batch("Delete clips", cmds))]
}

/// Paste (Ctrl+V): the copied clips at the playhead, the top one on the focused track.
pub fn paste(a: &mut Arrange, song: &Song, t: f64, focus: usize, n: usize) -> Vec<Action> {
    let index = a.index.as_ref();
    let exists = |id: &str| {
        index.is_some_and(|ix| ix.by_id(id).is_some())
            || song
                .items()
                .iter()
                .any(|i| i.get("id").and_then(Value::as_str) == Some(id))
    };
    let clip: Vec<(String, f64, usize)> = a
        .clipboard
        .iter()
        .filter(|k| exists(&k.0))
        .cloned()
        .collect();
    if clip.is_empty() {
        return vec![Action::Status(
            "Nothing to paste: copy clips first (Ctrl+C)".into(),
        )];
    }
    a.select_made = true;
    let cmds = clip
        .iter()
        .map(|(id, dt, dl)| {
            obj(&[
                ("cmd", "copyClip".into()),
                ("id", id.as_str().into()),
                ("at", Value::Num(t + dt)),
                (
                    "lane",
                    Value::Num((focus + dl).min(n.saturating_sub(1)) as f64),
                ),
            ])
        })
        .collect();
    vec![Action::Apply(batch("Paste", cmds))]
}

/// The arrows with clips selected: nudge them a beat (Shift: a bar) along, never before the
/// start (app.js nudge). None when no clip is selected (the playhead moves).
pub fn nudge(a: &mut Arrange, now: f64, dir: f64, bar: bool) -> Option<Vec<Action>> {
    let cs = selected(a);
    if cs.is_empty() {
        return None;
    }
    let m = a.meter.as_ref()?;
    let step = if bar { m.bar_len(now) } else { m.beat_len(now) };
    let min_at = cs.iter().map(|c| c.at).fold(f64::INFINITY, f64::min);
    let dt = (dir * step).max(-min_at);
    let cmds = cs
        .iter()
        .map(|c| {
            obj(&[
                ("cmd", "moveClip".into()),
                ("id", c.id.as_str().into()),
                ("at", Value::Num(c.at + dt)),
            ])
        })
        .collect();
    Some(vec![Action::Apply(batch("Nudge", cmds))])
}

/// Up and Down with clips selected: they go a track up or down (app.js shiftLane). None when
/// no clip is selected (the focus moves).
pub fn shift_lane(a: &mut Arrange, focus: &mut usize, dir: i64, n: usize) -> Option<Vec<Action>> {
    let cs = selected(a);
    if cs.is_empty() || n == 0 {
        return None;
    }
    let lo = cs.iter().map(|c| c.lane).min().unwrap_or(0) as i64;
    let hi = cs.iter().map(|c| c.lane).max().unwrap_or(0) as i64;
    let dl = dir.max(-lo).min(n as i64 - 1 - hi);
    if dl == 0 {
        return Some(Vec::new());
    }
    *focus = (*focus as i64 + dl).clamp(0, n as i64 - 1) as usize;
    a.sel.lanes.clear();
    a.sel.lanes.insert(*focus);
    let cmds = cs
        .iter()
        .map(|c| {
            obj(&[
                ("cmd", "moveClip".into()),
                ("id", c.id.as_str().into()),
                ("lane", Value::Num((c.lane as i64 + dl) as f64)),
            ])
        })
        .collect();
    Some(vec![Action::Apply(batch("Move to track", cmds))])
}

/// What Consolidate takes: the range and its clips (the selected clips, or those the time
/// selection covers). None with nothing selected.
pub fn consolidate_pick(a: &Arrange) -> Option<((f64, f64), Vec<Entry>)> {
    let (range, picked): (Option<(f64, f64)>, Vec<Entry>) =
        match (a.sel.time.filter(TimeSel::is_range), &a.index) {
            (Some(s), Some(ix)) => (
                Some((s.start, s.end)),
                a.rows
                    .lanes
                    .iter()
                    .filter(|l| s.covers(**l))
                    .flat_map(|&l| ix.in_window(l, s.start, s.end).cloned())
                    .collect(),
            ),
            _ => {
                let cs = selected(a);
                (span(&cs), cs)
            }
        };
    range.map(|r| (r, picked))
}

/// Consolidate (Ctrl+J): on each track, the selected MIDI clips (or those the time selection
/// covers) become one clip over the range. Audio clips are rendered (N7d: the Workspace's
/// `consolidate_audio`, which runs first when there are any).
pub fn consolidate(a: &mut Arrange) -> Vec<Action> {
    let Some(((ra, rb), picked)) = consolidate_pick(a) else {
        return vec![Action::Status(
            "Select clips or a time range to consolidate".into(),
        )];
    };
    let mut lanes: Vec<usize> = picked
        .iter()
        .filter(|c| c.is_midi())
        .map(|c| c.lane)
        .collect();
    lanes.sort_unstable();
    lanes.dedup();
    let audio = picked.iter().any(|c| !c.is_midi());
    let mut out = Vec::new();
    if !lanes.is_empty() {
        let cmds = lanes
            .iter()
            .map(|&l| {
                let ids = picked
                    .iter()
                    .filter(|c| c.lane == l && c.is_midi())
                    .map(|c| Value::from(c.id.as_str()))
                    .collect();
                obj(&[
                    ("cmd", "consolidateMidi".into()),
                    ("ids", Value::Arr(ids)),
                    ("a", Value::Num(ra)),
                    ("b", Value::Num(rb)),
                ])
            })
            .collect();
        a.select_made = true;
        a.sel.time = None;
        out.push(Action::Apply(batch("Consolidate", cmds)));
    }
    if lanes.is_empty() && !audio {
        out.push(Action::Status("Nothing to consolidate there".into()));
    }
    out
}

/// A clip's index entry by id (tests, the menus).
pub fn find<'a>(index: &'a Index, id: &str) -> Option<&'a Entry> {
    index.by_id(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrange::clips::{ClipKind, Src};

    fn e(id: &str, at: f64, len: f64) -> Entry {
        Entry {
            id: id.into(),
            kind: ClipKind::Audio,
            lane: 0,
            at,
            len,
            offset: 1.0,
            name: id.into(),
            src: Src::Item(0),
            fade_in: 0.0,
            fade_out: 0.0,
            xfade: 0.0,
            length: 20.0,
        }
    }

    #[test]
    fn grabs_handles_edges_and_the_body() {
        // A clip from 100 to 300 px, its top at 10.
        let p = |x, y| part_at(100.0, 300.0, 100.0, 300.0, 10.0, x, y);
        assert_eq!(p(104.0, 12.0), Part::FadeIn);
        assert_eq!(p(296.0, 12.0), Part::FadeOut);
        assert_eq!(p(102.0, 40.0), Part::Start);
        assert_eq!(p(298.0, 40.0), Part::End);
        assert_eq!(p(200.0, 12.0), Part::Body);
        // A long fade in: its handle at its end.
        assert_eq!(
            part_at(100.0, 300.0, 180.0, 300.0, 10.0, 180.0, 12.0),
            Part::FadeIn
        );
        // A narrow clip has only a body.
        assert_eq!(
            part_at(100.0, 115.0, 100.0, 115.0, 10.0, 101.0, 40.0),
            Part::Body
        );
    }

    #[test]
    fn shapes_as_the_page() {
        let k = Shape::of(&e("a", 2.0, 4.0));
        // Its start back no further than its recording's start (offset 1 s).
        let s = shape(k, 20.0, false, Part::Start, 0.0);
        assert_eq!((s.at, s.offset, s.len), (1.0, 0.0, 5.0));
        let s = shape(k, 20.0, false, Part::Start, 3.0);
        assert_eq!((s.at, s.offset, s.len), (3.0, 2.0, 3.0));
        // Its end no further than the audio there is.
        let s = shape(k, 20.0, false, Part::End, 50.0);
        assert_eq!(s.len, 19.0);
        let s = shape(k, 20.0, false, Part::FadeIn, 3.5);
        assert_eq!(s.fade_in, 1.5);
        let s = shape(Shape { fade_in: 1.5, ..k }, 20.0, false, Part::FadeOut, 3.0);
        assert_eq!(s.fade_out, 2.5, "no further than the fade in");
        // MIDI: its start to the timeline's start, its end anywhere.
        let s = shape(k, f64::INFINITY, true, Part::Start, 0.0);
        assert_eq!((s.at, s.len), (0.0, 6.0));
        assert_eq!(shape(k, f64::INFINITY, true, Part::End, 50.0).len, 48.0);
    }

    #[test]
    fn crossfades_where_clips_meet() {
        let list = vec![e("a", 0.0, 2.0), e("b", 2.0, 3.0), e("c", 8.0, 1.0)];
        assert_eq!(neighbours(&list), vec![None, Some(0), None]);
        // b's fade in and a's fade out both drag b's crossfade, as long as the shorter clip.
        assert_eq!(xfade_target(&list, 1, Part::FadeIn), Some((1, 2.0)));
        assert_eq!(xfade_target(&list, 0, Part::FadeOut), Some((1, 2.0)));
        // c meets nothing: its handles fade.
        assert_eq!(xfade_target(&list, 2, Part::FadeIn), None);
        assert_eq!(xfade_target(&list, 1, Part::FadeOut), None);
    }

    #[test]
    fn batches_and_answers() {
        let one = batch("Split", vec![obj(&[("cmd", "splitClip".into())])]);
        assert_eq!(one.get("label"), Some(&Value::from("Split")));
        let two = batch("Split", vec![Value::Null, Value::Null]);
        assert_eq!(two.get("cmd"), Some(&Value::from("batch")));
        let v = Value::Arr(vec![
            obj(&[("id", "x1".into())]),
            Value::Null,
            obj(&[("id", "x2".into())]),
        ]);
        assert_eq!(answered_ids(&v), vec!["x1", "x2"]);
        assert_eq!(answered_ids(&obj(&[("id", "y".into())])), vec!["y"]);
    }
}
