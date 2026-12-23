//! Automation round 2's commands (app.js's, autokeys.js's): Insert Shape over the time
//! selection (seven of Live 12's shapes), Draw Mode (B), Lock Envelopes, Simplify, Clear All,
//! the Touch/Latch write mode, and editing breakpoints from the keyboard as Live 12.2 does: a
//! lane clicked in automation mode has the keys, with an insert marker and at most one selected
//! breakpoint (Left/Right along the grid, Shift a bar; Alt+Left/Right to the previous or next
//! breakpoint; Enter selects or makes one, and commits; Tab/Shift+Tab; Up/Down its value or the
//! lane above/below; Alt+Up/Down the track's next automated parameter, Shift+Alt any; typing a
//! value; Delete; Escape cancels, then leaves; Ctrl+Z right after selects it again). Each edit is
//! one `setAutomation` (a batch for several lanes), one undo step.

use ripple_song::json::Value;

use super::env::{self, Point};
use super::shapes::{self, SHAPES, VALUE_STEP};
use super::{Auto, Committed, Focus, MASTER_LANE, RETURN_LANE};
use crate::app::Workspace;

/// The commands this file runs.
pub const USABLE: [&str; 29] = [
    "shape-rampUp",
    "shape-rampDown",
    "shape-sine",
    "shape-triangle",
    "shape-square",
    "shape-sawUp",
    "shape-adsr",
    "draw-mode",
    "lock-envelopes",
    "simplify-automation",
    "clear-all-automation",
    "auto-key-left",
    "auto-key-right",
    "auto-key-prev",
    "auto-key-next",
    "auto-key-tab",
    "auto-key-shift-tab",
    "auto-key-enter",
    "auto-key-escape",
    "auto-key-up",
    "auto-key-down",
    "auto-key-param-up",
    "auto-key-param-down",
    "auto-key-any-up",
    "auto-key-any-down",
    "auto-key-delete",
    "auto-key-backspace",
    "auto-key-type",
    "auto-key-undo",
];

pub const EDIT_LABEL: &str = "Edit automation point";
pub const DELETE_LABEL: &str = "Delete automation point";

/// The characters `auto-key-type` takes (autokeys.js DIGITS).
pub const DIGITS: &str = "0123456789.-LRCINFK";

/// The character a key types for `auto-key-type`.
pub fn key_char(k: egui::Key) -> Option<char> {
    use egui::Key::*;
    let c = match k {
        Num0 => '0',
        Num1 => '1',
        Num2 => '2',
        Num3 => '3',
        Num4 => '4',
        Num5 => '5',
        Num6 => '6',
        Num7 => '7',
        Num8 => '8',
        Num9 => '9',
        Period => '.',
        Minus => '-',
        L => 'L',
        R => 'R',
        C => 'C',
        I => 'I',
        N => 'N',
        F => 'F',
        K => 'K',
        _ => return None,
    };
    Some(c)
}

/// The lane's points as stored, or as the pending edit has them.
fn current(f: &Focus, stored: &[Point]) -> Vec<Point> {
    f.points.clone().unwrap_or_else(|| stored.to_vec())
}

/// A press on an automation lane (or a click): the lane takes the keys, its insert marker at
/// `t`, breakpoint `sel` selected (Alt+click on one). The edit pending before is queued as a
/// command (`stored`: the lane's points as saved).
pub fn pressed(a: &mut Auto, lane: usize, key: &str, t: f64, sel: Option<usize>, stored: &[Point]) {
    commit_into_queue(a);
    a.took_keys = true;
    a.focus = Some(Focus {
        lane,
        key: key.to_string(),
        at: t.max(0.0),
        sel: None,
        base: None,
        points: None,
        from: None,
        typed: String::new(),
    });
    if let Some(i) = sel {
        if let Some(f) = a.focus.as_mut() {
            select(f, i, stored);
        }
    }
}

/// The lane lets go of the keys (automation mode left, another place clicked): its pending edit
/// is written.
pub fn blur(a: &mut Auto) {
    commit_into_queue(a);
    a.focus = None;
}

fn commit_into_queue(a: &mut Auto) {
    if let Some(cmd) = a.focus.as_mut().and_then(|f| take_commit(f, EDIT_LABEL)) {
        a.committed = Some(cmd.1);
        a.queued.push(cmd.0);
    }
}

fn select(f: &mut Focus, i: usize, stored: &[Point]) {
    if f.points.is_none() {
        f.base = Some(stored.to_vec());
        f.points = Some(stored.to_vec());
        f.from = Some(i);
    }
    f.sel = Some(i);
    if let Some(p) = f.points.as_ref().and_then(|p| p.get(i)) {
        f.at = p[0];
    }
    f.typed.clear();
}

/// The pending edit as a command (None when it changed nothing), and what Ctrl+Z needs.
fn take_commit(f: &mut Focus, label: &str) -> Option<(Value, Committed)> {
    let points = f.points.take()?;
    let base = f.base.take();
    f.sel = None;
    f.typed.clear();
    if base.as_ref() == Some(&points) {
        return None;
    }
    Some((
        super::set_command(f.lane, &f.key, &points, label),
        Committed {
            lane: f.lane,
            key: f.key.clone(),
            i: f.from,
            label: label.to_string(),
        },
    ))
}

impl Workspace {
    /// The lane the automation commands act on: the master's or a return's row when one is
    /// picked, else the selected track (app.js autoTarget).
    fn auto_target(&self) -> usize {
        self.view
            .arrange
            .row
            .filter(|l| *l >= RETURN_LANE)
            .unwrap_or(self.view.selected)
    }

    fn auto_owner_name(&self, lane: usize) -> &'static str {
        if lane == MASTER_LANE {
            "the master"
        } else if lane >= RETURN_LANE {
            "the return"
        } else {
            "the selected track"
        }
    }

    /// Points of `lane`'s `key` as saved.
    fn auto_stored(&mut self, lane: usize, key: &str) -> Vec<Point> {
        let version = self.mirror.version;
        let song = self.mirror.song();
        self.view
            .arrange
            .auto
            .saved_points(song, version, lane, key)
    }

    fn auto_apply(&mut self, cmd: Value) -> bool {
        match self.apply(cmd) {
            Ok(_) => true,
            Err(e) => {
                self.status = e.to_string();
                false
            }
        }
    }

    /// Each frame: a lane that took the keys takes them from the piano roll (and the roll
    /// clicked takes them back); what the lane queued is applied.
    pub(crate) fn auto_frame(&mut self) {
        let a = &mut self.view.arrange.auto;
        if std::mem::take(&mut a.took_keys) {
            self.roll.focus = false;
        } else if a.focus.is_some() && self.roll.has_keys() {
            blur(a);
        }
        self.auto_queued();
    }

    /// Applies what the lane queued (a focus moved: its pending edit).
    fn auto_queued(&mut self) {
        let q = std::mem::take(&mut self.view.arrange.auto.queued);
        for cmd in q {
            self.auto_apply(cmd);
        }
        // The lane focus is the automation mode's.
        if !self.view.arrange.auto.on && self.view.arrange.auto.focus.is_some() {
            blur(&mut self.view.arrange.auto);
            let q = std::mem::take(&mut self.view.arrange.auto.queued);
            for cmd in q {
                self.auto_apply(cmd);
            }
        }
    }

    /// Whether an `auto-key-*` key does something now (autokeys.js `when`): else the key goes
    /// on to the arrangement's command.
    pub(crate) fn auto_key_works(&mut self, id: &str) -> bool {
        let a = &self.view.arrange.auto;
        let Some(f) = a.focus.clone() else {
            return false;
        };
        if !a.on {
            return false;
        }
        match id {
            "auto-key-type" => f.sel.is_some(),
            "auto-key-delete" | "auto-key-backspace" => {
                let stored = self.auto_stored(f.lane, &f.key);
                f.sel.is_some() || shapes::point_at(&current(&f, &stored), f.at).is_some()
            }
            "auto-key-undo" => {
                let last = self.song().undo_labels().last().cloned();
                self.view.arrange.auto.committed.as_ref().is_some_and(|c| {
                    f.points.is_none() && last.as_deref() == Some(c.label.as_str())
                })
            }
            _ => true,
        }
    }

    /// Runs one of [`USABLE`]; None for another id.
    pub(crate) fn auto_run(&mut self, id: &str) -> Option<()> {
        if !USABLE.contains(&id) {
            return None;
        }
        if let Some(kind) = id.strip_prefix("shape-") {
            self.insert_shape(kind);
            return Some(());
        }
        let shift = self.view.arrange.mods.shift;
        match id {
            "draw-mode" => {
                let a = &mut self.view.arrange.auto;
                a.draw_mode = !a.draw_mode;
                self.status = if a.draw_mode {
                    "Draw Mode on: drag across a lane to draw steps on the grid (B)"
                } else {
                    "Draw Mode off"
                }
                .into();
            }
            "lock-envelopes" => {
                let a = &mut self.view.arrange.auto;
                a.lock = !a.lock;
                self.status = if a.lock {
                    "Lock Envelopes on: automation stays where it is when clips move"
                } else {
                    "Lock Envelopes off: automation moves with its clips"
                }
                .into();
            }
            "auto-write-mode" => {
                let a = &mut self.view.arrange.auto;
                a.latch = !a.latch;
                self.status = if a.latch {
                    "Latch: a touched control keeps writing its last value until playback stops"
                } else {
                    "Touch: writing stops when you let go"
                }
                .into();
            }
            "simplify-automation" => {
                let lane = self.auto_target();
                let key = self.view.arrange.auto.key(lane).to_string();
                let pts = self.auto_stored(lane, &key);
                if pts.len() <= 2 {
                    self.status = "The envelope has nothing to simplify".into();
                    return Some(());
                }
                let next = env::thin(&pts, &key, 0.01);
                let n = next.len();
                if self.auto_apply(super::set_command(lane, &key, &next, "Simplify envelope")) {
                    self.status = format!("Envelope simplified: {} points to {n}", pts.len());
                }
            }
            "clear-all-automation" => {
                let lane = self.auto_target();
                let version = self.mirror.version;
                let song = self.mirror.song();
                let keys = super::automated_keys(self.view.arrange.auto.saved(song, version, lane));
                if keys.is_empty() {
                    self.status = format!("{} has no automation", self.auto_owner_name(lane));
                    return Some(());
                }
                let cmds: Vec<Value> = keys
                    .iter()
                    .map(|k| super::set_command(lane, k, &[], "Clear all automation"))
                    .collect();
                if self.auto_apply(crate::arrange::edit::batch("Clear all automation", cmds)) {
                    self.status = format!("Cleared {}'s automation", self.auto_owner_name(lane));
                }
            }
            "auto-key-left" | "auto-key-right" => {
                let dir = if id == "auto-key-left" { -1.0 } else { 1.0 };
                self.auto_horizontal(dir, shift);
            }
            "auto-key-prev" | "auto-key-next" => {
                self.auto_jump(if id == "auto-key-prev" { -1 } else { 1 })
            }
            "auto-key-tab" | "auto-key-shift-tab" => {
                self.auto_tab(if id == "auto-key-tab" { 1 } else { -1 })
            }
            "auto-key-enter" => self.auto_enter(),
            "auto-key-escape" => self.auto_escape(),
            "auto-key-up" | "auto-key-down" => {
                self.auto_vertical(if id == "auto-key-up" { 1 } else { -1 }, shift)
            }
            "auto-key-param-up" => self.auto_cycle(-1, false),
            "auto-key-param-down" => self.auto_cycle(1, false),
            "auto-key-any-up" => self.auto_cycle(-1, true),
            "auto-key-any-down" => self.auto_cycle(1, true),
            "auto-key-delete" => self.auto_delete(),
            "auto-key-backspace" => {
                let typed = self
                    .view
                    .arrange
                    .auto
                    .focus
                    .as_ref()
                    .is_some_and(|f| !f.typed.is_empty());
                if typed {
                    if let Some(f) = self.view.arrange.auto.focus.as_mut() {
                        f.typed.pop();
                        let t = f.typed.clone();
                        self.status = format!("{}: {t}_", self.auto_focus_name());
                    }
                } else {
                    self.auto_delete();
                }
            }
            "auto-key-type" => {
                let c = self.view.arrange.auto.typed_key.take();
                if let (Some(c), Some(f)) = (c, self.view.arrange.auto.focus.as_mut()) {
                    f.typed.push(c);
                    let t = f.typed.clone();
                    self.status = format!(
                        "{}: {t}_ (Enter sets it, Escape cancels)",
                        self.auto_focus_name()
                    );
                }
            }
            "auto-key-undo" => {
                let c = self.view.arrange.auto.committed.take();
                if let Some(label) = self.song().undo_labels().last().cloned() {
                    if self.undo_once() {
                        self.status = format!("Undid {label}");
                    }
                }
                let (Some(c), Some(f)) = (c, self.view.arrange.auto.focus.clone()) else {
                    return Some(());
                };
                if f.lane != c.lane || f.key != c.key {
                    return Some(());
                }
                let stored = self.auto_stored(f.lane, &f.key);
                if let Some(i) = c.i.filter(|i| *i < stored.len()) {
                    if let Some(f) = self.view.arrange.auto.focus.as_mut() {
                        select(f, i, &stored);
                    }
                    self.auto_say_point();
                }
            }
            _ => {}
        }
        Some(())
    }

    /// Ctrl+Z as the arrangement's undo does it. Whether it undid something.
    fn undo_once(&mut self) -> bool {
        self.run("undo")
    }

    fn auto_focus_name(&mut self) -> String {
        let Some(f) = self.view.arrange.auto.focus.clone() else {
            return String::new();
        };
        let version = self.mirror.version;
        let song = self.mirror.song();
        super::auto_name(self.view.arrange.auto.saved(song, version, f.lane), &f.key)
    }

    /// The selected breakpoint in the status line (autokeys.js select's toast).
    fn auto_say_point(&mut self) {
        let Some(f) = self.view.arrange.auto.focus.clone() else {
            return;
        };
        let Some(p) = f.sel.and_then(|i| f.points.as_ref()?.get(i).copied()) else {
            return;
        };
        self.status = format!(
            "{}: {} at {:.3} s",
            self.auto_focus_name(),
            env::value_text(&f.key, p[1]),
            f.at
        );
    }

    fn auto_select(&mut self, i: usize) {
        let Some(f) = self.view.arrange.auto.focus.clone() else {
            return;
        };
        let stored = self.auto_stored(f.lane, &f.key);
        if let Some(f) = self.view.arrange.auto.focus.as_mut() {
            select(f, i, &stored);
        }
        self.auto_say_point();
    }

    /// The pending edit written (one undo step), or nothing when it changed nothing.
    fn auto_commit(&mut self, label: &str) {
        let Some(c) = self
            .view
            .arrange
            .auto
            .focus
            .as_mut()
            .and_then(|f| take_commit(f, label))
        else {
            return;
        };
        if self.auto_apply(c.0) {
            self.view.arrange.auto.committed = Some(c.1);
        }
    }

    fn auto_horizontal(&mut self, dir: f64, bar: bool) {
        let mirror = &self.mirror;
        let a = &mut self.view.arrange;
        let (pps, px) = (a.time.pps, a.grid_px);
        let m = a.meter(mirror).clone();
        let Some(f) = a.auto.focus.as_mut() else {
            return;
        };
        match (f.sel, f.points.as_mut()) {
            (Some(i), Some(pts)) => {
                let p = pts[i];
                let t = m.grid_move(p[0], dir, pps, px, bar);
                *pts = env::move_point(pts, i, t, p[1]);
                f.at = pts[i][0];
            }
            _ => f.at = m.grid_move(f.at, dir, pps, px, bar),
        }
    }

    fn auto_jump(&mut self, dir: i32) {
        let Some(f) = self.view.arrange.auto.focus.clone() else {
            return;
        };
        let stored = self.auto_stored(f.lane, &f.key);
        let pts = current(&f, &stored);
        let Some(i) = shapes::next_point(&pts, f.at, dir, f.sel) else {
            self.status = if dir > 0 {
                "No breakpoint after the insert marker"
            } else {
                "No breakpoint before the insert marker"
            }
            .into();
            return;
        };
        if f.sel.is_some() {
            return self.auto_select(i);
        }
        if let Some(f) = self.view.arrange.auto.focus.as_mut() {
            f.at = pts[i][0];
        }
    }

    fn auto_tab(&mut self, dir: i32) {
        let Some(f) = self.view.arrange.auto.focus.clone() else {
            return;
        };
        let stored = self.auto_stored(f.lane, &f.key);
        match shapes::next_point(&current(&f, &stored), f.at, dir, f.sel) {
            Some(i) => self.auto_select(i),
            None => {
                self.status = if dir > 0 {
                    "That was the last breakpoint"
                } else {
                    "That was the first breakpoint"
                }
                .into()
            }
        }
    }

    fn auto_enter(&mut self) {
        let Some(f) = self.view.arrange.auto.focus.clone() else {
            return;
        };
        if f.sel.is_some() {
            if !f.typed.is_empty() {
                self.auto_apply_typed();
            }
            return self.auto_commit(EDIT_LABEL);
        }
        let version = self.mirror.version;
        let song = self.mirror.song();
        let saved = self.view.arrange.auto.saved(song, version, f.lane);
        let num = |k: &str, d: f64| {
            saved
                .and_then(|s| s.get(k))
                .and_then(Value::as_f64)
                .unwrap_or(d)
        };
        let fallback = super::static_value(saved, &f.key, num("gain", 1.0), num("pan", 0.0));
        let stored = self.auto_stored(f.lane, &f.key);
        let (pts, i, added) = shapes::enter_at(&stored, f.at, fallback);
        if let Some(f) = self.view.arrange.auto.focus.as_mut() {
            if added {
                f.base = Some(stored.clone());
                f.points = Some(pts);
                f.from = Some(i);
            }
        }
        self.auto_select(i);
    }

    fn auto_apply_typed(&mut self) {
        let Some(f) = self.view.arrange.auto.focus.as_mut() else {
            return;
        };
        let typed = std::mem::take(&mut f.typed);
        match (
            shapes::parse_value(&f.key, &typed),
            f.sel,
            f.points.as_mut(),
        ) {
            (Some(v), Some(i), Some(pts)) => *pts = shapes::set_value(pts, i, &f.key, v),
            (None, ..) => self.status = "That isn't a value".into(),
            _ => {}
        }
    }

    fn auto_escape(&mut self) {
        let a = &mut self.view.arrange.auto;
        let Some(f) = a.focus.as_mut() else { return };
        if f.sel.is_some() {
            f.points = None;
            f.base = None;
            f.sel = None;
            f.typed.clear();
            self.status = "Automation edit cancelled".into();
            return;
        }
        blur(a);
        self.status = "Left the automation lane".into();
    }

    fn auto_vertical(&mut self, dir: i32, fine: bool) {
        let Some(f) = self.view.arrange.auto.focus.clone() else {
            return;
        };
        if let Some(i) = f.sel {
            let step = dir as f64 * VALUE_STEP * if fine { 0.1 } else { 1.0 };
            if let Some(ff) = self.view.arrange.auto.focus.as_mut() {
                ff.typed.clear();
                if let Some(pts) = ff.points.as_mut() {
                    *pts = shapes::step_value(pts, i, &ff.key, step);
                }
            }
            let v = self
                .view
                .arrange
                .auto
                .focus
                .as_ref()
                .and_then(|f| f.points.as_ref()?.get(i).map(|p| p[1]))
                .unwrap_or(0.0);
            self.status = format!("{}: {}", self.auto_focus_name(), env::value_text(&f.key, v));
            return;
        }
        // Up is the lane above: the tracks as shown.
        let shown: Vec<usize> = self
            .view
            .arrange
            .rows()
            .lanes
            .iter()
            .copied()
            .filter(|l| *l < RETURN_LANE)
            .collect();
        let Some(at) = shown.iter().position(|l| *l == f.lane) else {
            return;
        };
        let to = at as i64 - dir as i64;
        if to < 0 || to as usize >= shown.len() {
            return;
        }
        let lane = shown[to as usize];
        let a = &mut self.view.arrange;
        a.pick(
            &mut self.view.selected,
            lane,
            crate::arrange::select::Pick::Only,
        );
        let key = a.auto.key(lane).to_string();
        pressed(&mut a.auto, lane, &key, f.at, None, &[]);
        self.view.reveal_selected = true;
    }

    fn auto_cycle(&mut self, dir: i32, all: bool) {
        let Some(f) = self.view.arrange.auto.focus.clone() else {
            return;
        };
        self.auto_commit(EDIT_LABEL);
        let version = self.mirror.version;
        let song = self.mirror.song();
        let returns = song
            .room()
            .get("returns")
            .and_then(Value::as_arr)
            .map_or(0, Vec::len);
        let a = &mut self.view.arrange.auto;
        let saved = a.saved(song, version, f.lane);
        let keys: Vec<(String, bool)> = super::lane_params(saved, f.lane, returns, &f.key)
            .into_iter()
            .flat_map(|(_, ps)| ps.into_iter().map(|p| (p.key, p.automated)))
            .collect();
        let name_of = |k: &str| super::auto_name(saved, k);
        let key = shapes::cycle_param(&keys, &f.key, dir, all);
        if key == f.key {
            self.status = if all {
                "This track has no other parameter"
            } else {
                "No other automated parameter on this track (Shift+Alt: any parameter)"
            }
            .into();
            return;
        }
        let name = name_of(&key);
        a.set_key(f.lane, &key);
        if let Some(ff) = a.focus.as_mut() {
            ff.key = key;
            ff.points = None;
            ff.base = None;
            ff.sel = None;
        }
        self.status = format!("Automation lane: {name}");
    }

    fn auto_delete(&mut self) {
        let Some(f) = self.view.arrange.auto.focus.clone() else {
            return;
        };
        let stored = self.auto_stored(f.lane, &f.key);
        let pts = current(&f, &stored);
        let Some(i) = f.sel.or_else(|| shapes::point_at(&pts, f.at)) else {
            return;
        };
        if let Some(ff) = self.view.arrange.auto.focus.as_mut() {
            if ff.points.is_none() {
                ff.base = Some(stored.clone());
                ff.from = Some(i);
            }
            ff.points = Some(env::delete_point(&pts, i));
            ff.at = pts[i][0];
        }
        self.auto_commit(DELETE_LABEL);
    }

    /// Insert Shape: `kind` over the time selection on its lanes' shown parameters
    /// (app.js insertAutoShape), one undo step; automation mode comes on.
    fn insert_shape(&mut self, kind: &str) {
        let Some(name) = SHAPES.iter().find(|s| s.0 == kind).map(|s| s.1) else {
            return;
        };
        let n_tracks = self.mirror.tracks().len();
        let sel = self.view.arrange.sel.time;
        let Some(r) = sel.filter(|r| r.end > r.start) else {
            self.status = "Select a time range first (drag across a lane)".into();
            return;
        };
        let mut lanes: Vec<usize> = self.view.arrange.sel.lanes.iter().copied().collect();
        if lanes.is_empty() {
            lanes.push(self.view.selected);
        }
        let mirror = &self.mirror;
        let a = &mut self.view.arrange;
        let (pps, px) = (a.time.pps, a.grid_px);
        let m = a.meter(mirror).clone();
        let period = m
            .beat_len(r.start)
            .min(m.grid_seconds(r.start, pps, px) * 4.0);
        let label = format!("Insert {}", name.to_lowercase());
        let version = self.mirror.version;
        let song = self.mirror.song();
        let mut cmds = Vec::new();
        for lane in lanes {
            if lane >= n_tracks && lane < RETURN_LANE {
                continue;
            }
            let key = self.view.arrange.auto.key(lane).to_string();
            let old = self
                .view
                .arrange
                .auto
                .saved_points(song, version, lane, &key);
            let sh = shapes::shape_points(kind, r.start, r.end, &key, period, 0.0, 1.0);
            let pts = shapes::insert_shape(&old, &sh, r.start, r.end, &key);
            cmds.push(super::set_command(lane, &key, &pts, &label));
        }
        let cmd = match cmds.len() {
            0 => return,
            1 => cmds.remove(0),
            _ => crate::arrange::edit::batch(&label, cmds),
        };
        self.auto_apply(cmd);
        if !self.view.arrange.auto.on {
            self.view.arrange.auto.on = true;
        }
    }
}
