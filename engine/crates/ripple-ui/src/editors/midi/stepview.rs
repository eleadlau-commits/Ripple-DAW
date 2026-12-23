//! The step sequencer view of a MIDI clip (Live 13's Step Sequencer), in the notes' place
//! (Steps in the roll's bar, or Alt+S), as the page's stepseq.js. Every edit writes ordinary
//! notes into the clip (`steps::apply`) and keeps the pattern as the clip's `seq`: one
//! `updateMidi`, one undo step.
//!
//! Click a step to turn it on or off, drag across to paint; click a lane's name to show its
//! steps in the parameter lane underneath and drag the bars there to set Velocity, Chance,
//! Length, Repeat, Offset, Velocity range or (melodic) Pitch. Each lane has its own length,
//! rate, direction and swing (lanes of different lengths drift: polymeter), and turns round
//! with ◂ ▸. Drum mode has a lane per drum; melodic one lane with a pitch a step, held to the
//! clip's scale when it is on. A clip of notes converts to steps (notes off the grid stay
//! notes); To notes drops the pattern and keeps every note.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Id, Pos2, Rect, Role, Sense, Stroke, Ui};
use egui::{StrokeKind, WidgetInfo};
use ripple_song::json::{Obj, Value};

use super::notes::{self, note_name};
use super::steps::{self, Hit, Seq};
use super::{open_menu, update, Roll, Which};
use crate::arrange::menus::Item;
use crate::arrange::Action;
use crate::tokens as t;
use crate::widgets;

const BAR_H: f32 = 26.0;
const HEAD_W: f32 = 324.0;
const ROW_H: f32 = 22.0;
const PARAM_H: f32 = 70.0;

/// General MIDI drum names (what a Drum Rack's first pads play).
fn gm(p: i32) -> Option<&'static str> {
    Some(match p {
        35 => "Kick 2",
        36 => "Kick",
        37 => "Side Stick",
        38 => "Snare",
        39 => "Clap",
        40 => "Snare 2",
        41 => "Low Tom",
        42 => "Closed Hat",
        43 => "Tom",
        44 => "Pedal Hat",
        45 => "Tom 2",
        46 => "Open Hat",
        47 => "Mid Tom",
        48 => "High Tom",
        49 => "Crash",
        50 => "High Tom 2",
        51 => "Ride",
        _ => return None,
    })
}

/// The view's state: the pattern while dragged, the lane picked, the parameter shown.
#[derive(Clone, Debug)]
pub struct StepView {
    draft: Option<(Seq, Seq)>,
    pub focus: usize,
    pub param: &'static str,
    paint_on: Option<bool>,
    last_pitch: Option<i32>,
    /// The grid's place and the columns as drawn last (for tests).
    pub grid: Rect,
    pub cols: usize,
    pub order: Vec<usize>,
    pub bars: Rect,
    /// The lane a lane menu is for.
    menu_lane: usize,
}

impl Default for StepView {
    fn default() -> StepView {
        StepView {
            draft: None,
            focus: 0,
            param: "v",
            paint_on: None,
            last_pitch: None,
            grid: Rect::NOTHING,
            cols: 16,
            order: Vec::new(),
            bars: Rect::NOTHING,
            menu_lane: 0,
        }
    }
}

impl Roll {
    fn seq_span(&self) -> (f64, f64) {
        self.clip
            .as_ref()
            .map_or((0.0, 4.0), |c| (c.span.offset, c.span.beats))
    }

    /// The pattern the clip has (less steps deleted as notes).
    pub fn saved_seq(&self) -> Option<Seq> {
        let s = Seq::of(self.seq.as_ref())?;
        let (from, len) = self.seq_span();
        Some(steps::reconcile(&s, &self.notes, from, len))
    }

    /// The pattern shown: the one dragged, the clip's, or for a clip with no notes a new one
    /// (saved with the first step).
    pub fn pattern(&self) -> Option<Seq> {
        if let Some((d, _)) = &self.steps.draft {
            return Some(d.clone());
        }
        self.clip.as_ref()?;
        if let Some(s) = self.saved_seq() {
            return Some(s);
        }
        if !self.notes.is_empty() {
            return None;
        }
        let sc = self.scale();
        Some(Seq::new(
            !self.drums,
            16,
            0.25,
            60 + if sc.on { sc.root } else { 0 },
        ))
    }

    /// The pattern changed: its notes into the clip, and it kept as `seq` (None: dropped).
    fn save_seq(&mut self, label: &str, seq: Option<&Seq>, notes: Vec<notes::Note>) -> Vec<Action> {
        let Some(id) = self.id.clone() else {
            return Vec::new();
        };
        self.notes = notes;
        self.sel.clear();
        let mut ch = Obj::new();
        ch.insert(
            "notes",
            Value::Arr(self.notes.iter().map(notes::Note::to_value).collect()),
        );
        ch.insert("seq", seq.map_or(Value::from(""), Seq::to_value));
        self.seq = seq.map(Seq::to_value);
        vec![update(&id, ch, label)]
    }

    fn edit_seq(&mut self, label: &str, f: impl FnOnce(&Seq) -> Seq) -> Vec<Action> {
        let Some(s) = self.pattern() else {
            return Vec::new();
        };
        let next = f(&s);
        if next == s && self.seq.is_some() {
            return Vec::new();
        }
        let (from, len) = self.seq_span();
        let before = self.saved_seq();
        let notes = steps::apply(&self.notes, before.as_ref(), Some(&next), from, len);
        self.save_seq(label, Some(&next), notes)
    }

    /// Notes to steps (Live 13's convert): `melodic` None picks.
    pub fn convert_to_steps(&mut self, melodic: Option<bool>) -> Vec<Action> {
        if self.clip.is_none() {
            return Vec::new();
        }
        let (from, len) = self.seq_span();
        let seq = steps::from_notes(&self.notes, from, len, 0.25, melodic);
        let notes = steps::apply(&self.notes, Some(&seq), Some(&seq), from, len);
        self.save_seq("Notes to steps", Some(&seq), notes)
    }

    /// Drops the pattern, keeping its notes.
    pub fn steps_to_notes(&mut self) -> Vec<Action> {
        if self.seq.is_none() {
            return Vec::new();
        }
        let notes = self.notes.clone();
        self.save_seq("Steps to notes", None, notes)
    }

    /// A lane's name: the track's pad, else the General MIDI drum, else the note.
    pub fn lane_name(&self, s: &Seq, p: i32) -> String {
        if s.melodic {
            return "Melodic".into();
        }
        if let Some(pads) = self.clip.as_ref().and_then(|c| c.pads.as_ref()) {
            if let Some((_, n)) = pads.iter().find(|(q, n)| *q == p && !n.is_empty()) {
                return n.clone();
            }
        }
        gm(p).map_or_else(|| note_name(p), String::from)
    }

    /// A new step's settings: melodic steps take the last pitch set, on the scale.
    fn new_hit(&self, s: &Seq, lane: usize) -> Hit {
        let mut h = Hit::new(0, 100);
        if s.melodic {
            let sc = self.scale();
            let p = self.steps.last_pitch.unwrap_or(s.lanes[lane].p);
            h.p = Some(if sc.on {
                notes::snap_to_scale(p, &sc)
            } else {
                p
            });
        }
        h
    }

    /// Where step `k` of lane `li` is drawn (its middle; for tests).
    pub fn step_pos(&self, li: usize, k: usize) -> Option<Pos2> {
        let v = &self.steps;
        let row = v.order.iter().position(|x| *x == li)?;
        let w = (v.grid.width() - HEAD_W) / v.cols.max(1) as f32;
        Some(pos2(
            v.grid.min.x + HEAD_W + (k as f32 + 0.5) * w,
            v.grid.min.y + (row as f32 + 0.5) * ROW_H,
        ))
    }

    /// Where the parameter bar of step `k` is, at `share` of its height (for tests).
    pub fn param_pos(&self, k: usize, share: f32) -> Pos2 {
        let v = &self.steps;
        let w = (v.bars.width() - HEAD_W) / v.cols.max(1) as f32;
        pos2(
            v.bars.min.x + HEAD_W + (k as f32 + 0.5) * w,
            v.bars.max.y - 4.0 - share * (v.bars.height() - 8.0),
        )
    }
}

/// The lane menus' ids.
pub const RATE_IDS: [&str; 6] = ["r0", "r1", "r2", "r3", "r4", "r5"];
pub const COUNT_IDS: [&str; 7] = ["c8", "c16", "c24", "c32", "c48", "c64", "c128"];

/// The step view's menus: what was picked.
pub(super) fn picked(r: &mut Roll, which: Which, id: &str) -> Vec<Action> {
    let li = r.steps.menu_lane;
    let rate = |id: &str| {
        RATE_IDS
            .iter()
            .position(|x| *x == id)
            .map(|i| steps::STEP_RATES[i])
    };
    let count = |id: &str| {
        COUNT_IDS
            .iter()
            .position(|x| *x == id)
            .map(|i| steps::STEP_COUNTS[i])
    };
    match which {
        Which::SeqMode => {
            let melodic = id == "melodic";
            r.steps.focus = 0;
            r.edit_seq("Step mode", |s| steps::set_mode(s, melodic))
        }
        Which::SeqSteps => match count(id) {
            Some(n) => r.edit_seq("Step count", |s| steps::set_all(s, Some(n), None)),
            None => Vec::new(),
        },
        Which::SeqRate => match rate(id) {
            Some(x) => r.edit_seq("Step rate", |s| steps::set_all(s, None, Some(x))),
            None => Vec::new(),
        },
        Which::SeqParam => {
            if let Some(p) = steps::PARAMS.iter().find(|p| p.key == id) {
                r.steps.param = p.key;
            }
            Vec::new()
        }
        Which::SeqLaneRate => match rate(id) {
            Some(x) => r.edit_seq("Lane rate", |s| steps::set_lane(s, li, |l| l.rate = x)),
            None => Vec::new(),
        },
        Which::SeqLaneSteps => match count(id) {
            Some(n) => r.edit_seq("Lane length", |s| steps::set_lane(s, li, |l| l.steps = n)),
            None => Vec::new(),
        },
        Which::SeqLaneDir => match steps::STEP_DIRS.iter().find(|d| **d == id) {
            Some(d) => r.edit_seq("Lane direction", |s| steps::set_lane(s, li, |l| l.dir = d)),
            None => Vec::new(),
        },
        Which::SeqLanePitch => {
            let Some(p) = id.strip_prefix('n').and_then(|x| x.parse::<i32>().ok()) else {
                return Vec::new();
            };
            // A drum lane's note can't be another lane's (stepseq.js).
            r.edit_seq("Step lane note", |s| {
                if !s.melodic && s.lanes.iter().enumerate().any(|(i, l)| i != li && l.p == p) {
                    s.clone()
                } else {
                    steps::set_lane(s, li, |l| l.p = p)
                }
            })
        }
        Which::SeqLaneSwing => {
            let sw: f64 = id.trim_start_matches("sw").parse().unwrap_or(0.0) / 100.0;
            r.edit_seq("Lane swing", |s| steps::set_lane(s, li, |l| l.swing = sw))
        }
        _ => Vec::new(),
    }
}

/// The lane note menu's ids (`n0`..`n127`).
pub fn pitch_id(p: i32) -> &'static str {
    static IDS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    let ids = IDS.get_or_init(|| {
        (0..128)
            .map(|n| &*Box::leak(format!("n{n}").into_boxed_str()))
            .collect()
    });
    ids[p.clamp(0, 127) as usize]
}

/// Swing's menu ids.
pub const SWING_IDS: [&str; 6] = ["sw0", "sw20", "sw40", "sw60", "sw80", "sw100"];

/// The step view in `canvas` (the notes' place).
pub fn show(ui: &mut Ui, r: &mut Roll, canvas: Rect, beat: Option<f64>, out: &mut Vec<Action>) {
    let p = ui.painter_at(canvas);
    p.rect_filled(canvas, CornerRadius::ZERO, t::SUNKEN);
    let bar = Rect::from_min_size(canvas.min, vec2(canvas.width(), BAR_H));
    let s = r.pattern();
    // The bar: mode, steps, rate, what the bars edit, + Lane, To notes.
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 0.0))),
        |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(egui::RichText::new("Steps").font(t::small()).strong());
                let on = s.is_some();
                let mode = s
                    .as_ref()
                    .map_or("Drum", |s| if s.melodic { "Melodic" } else { "Drum" });
                let rr = super::chip_rect(ui, 76.0);
                if widgets::menu_chip(ui, rr, Id::unique("seq-mode"), "Step mode", mode, on)
                    .clicked()
                {
                    let m = s.as_ref().is_some_and(|s| s.melodic);
                    open_menu(
                        r,
                        Which::SeqMode,
                        vec![
                            Item::toggle("drum", "Drum", !m),
                            Item::toggle("melodic", "Melodic", m),
                        ],
                        rr,
                    );
                }
                let same_len = s.as_ref().and_then(|s| {
                    let n = s.lanes[0].steps;
                    s.lanes.iter().all(|l| l.steps == n).then_some(n)
                });
                let text = same_len.map_or("—".into(), |n| format!("{n} steps"));
                let rr = super::chip_rect(ui, 84.0);
                if widgets::menu_chip(
                    ui,
                    rr,
                    Id::unique("seq-steps"),
                    "Every lane's length",
                    &text,
                    on,
                )
                .clicked()
                {
                    let items = steps::STEP_COUNTS
                        .iter()
                        .zip(COUNT_IDS)
                        .map(|(n, id)| Item::toggle(id, format!("{n} steps"), same_len == Some(*n)))
                        .collect();
                    open_menu(r, Which::SeqSteps, items, rr);
                }
                let same_rate = s.as_ref().and_then(|s| {
                    let x = s.lanes[0].rate;
                    s.lanes.iter().all(|l| l.rate == x).then_some(x)
                });
                let rname = |x: f64| {
                    steps::STEP_RATES
                        .iter()
                        .position(|y| (y - x).abs() < 1e-9)
                        .map_or("—", |i| steps::RATE_NAMES[i])
                };
                let rr = super::chip_rect(ui, 64.0);
                if widgets::menu_chip(
                    ui,
                    rr,
                    Id::unique("seq-rate"),
                    "Every lane's rate",
                    same_rate.map_or("—", rname),
                    on,
                )
                .clicked()
                {
                    let items = steps::STEP_RATES
                        .iter()
                        .zip(RATE_IDS)
                        .enumerate()
                        .map(|(i, (x, id))| {
                            Item::toggle(id, steps::RATE_NAMES[i], same_rate == Some(*x))
                        })
                        .collect();
                    open_menu(r, Which::SeqRate, items, rr);
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Edit").font(t::small()).color(t::MUTED));
                let melodic = s.as_ref().is_some_and(|s| s.melodic);
                if !melodic && r.steps.param == "p" {
                    r.steps.param = "v";
                }
                let rr = super::chip_rect(ui, 90.0);
                if widgets::menu_chip(
                    ui,
                    rr,
                    Id::unique("seq-param"),
                    "What the bars set",
                    steps::param(r.steps.param).name,
                    on,
                )
                .clicked()
                {
                    let items = steps::PARAMS
                        .iter()
                        .filter(|p| p.key != "p" || melodic)
                        .map(|p| Item::toggle(p.key, p.name, p.key == r.steps.param))
                        .collect();
                    open_menu(r, Which::SeqParam, items, rr);
                }
                let can_add = s
                    .as_ref()
                    .is_some_and(|s| !s.melodic && s.lanes.len() < steps::MAX_LANES);
                if widgets::button(ui, "Add a drum lane", "+ Lane", can_add).clicked() {
                    out.extend(r.edit_seq("Add step lane", steps::add_lane));
                }
                ui.add_space(8.0);
                if widgets::button(ui, "Steps to notes", "To notes", r.seq.is_some()).clicked() {
                    out.extend(r.steps_to_notes());
                }
            });
        },
    );
    let body = Rect::from_min_max(pos2(canvas.min.x, bar.max.y), canvas.max);
    let Some(s) = s else {
        // A clip of notes: convert it.
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(Rect::from_min_size(
                body.min + vec2(12.0, 12.0),
                vec2(body.width() - 24.0, 24.0),
            )),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        egui::RichText::new("This clip is notes.")
                            .font(t::small())
                            .color(t::MUTED),
                    );
                    if widgets::toggle(ui, "Convert to steps", "Convert to steps", true, t::ACCENT)
                        .clicked()
                    {
                        out.extend(r.convert_to_steps(None));
                    }
                    if widgets::button(ui, "Convert as drum lanes", "As drum lanes", true).clicked()
                    {
                        out.extend(r.convert_to_steps(Some(false)));
                    }
                    if widgets::button(ui, "Convert as melodic", "As melodic", true).clicked() {
                        out.extend(r.convert_to_steps(Some(true)));
                    }
                });
            },
        );
        return;
    };
    r.steps.focus = r.steps.focus.min(s.lanes.len() - 1);
    let cols = s.lanes.iter().map(|l| l.steps).max().unwrap_or(16);
    let mut order: Vec<usize> = (0..s.lanes.len()).collect();
    order.sort_by(|a, b| s.lanes[*b].p.cmp(&s.lanes[*a].p));
    let grid_h = (order.len() as f32 * ROW_H)
        .min(body.height() - PARAM_H - 24.0)
        .max(ROW_H);
    let grid = Rect::from_min_size(body.min + vec2(0.0, 4.0), vec2(body.width(), grid_h));
    let bars = Rect::from_min_size(
        pos2(body.min.x, grid.max.y + 18.0),
        vec2(body.width(), PARAM_H),
    );
    r.steps.grid = grid;
    r.steps.bars = bars;
    r.steps.cols = cols;
    r.steps.order = order.clone();
    let cw = (grid.width() - HEAD_W) / cols as f32;
    // The steps playing now.
    let now: Vec<(usize, usize)> = match beat {
        Some(b) => {
            let (from, len) = r.seq_span();
            if b >= from && b < from + len {
                s.lanes
                    .iter()
                    .enumerate()
                    .map(|(li, l)| {
                        let j = ((b - from) / l.rate + 1e-6).floor() as usize;
                        (li, steps::step_index(j, l.steps, l.dir))
                    })
                    .collect()
            } else {
                Vec::new()
            }
        }
        None => Vec::new(),
    };
    // Each lane: its head, then its steps.
    for (row, &li) in order.iter().enumerate() {
        let lane = &s.lanes[li];
        let y = grid.min.y + row as f32 * ROW_H;
        if y > grid.max.y {
            break;
        }
        let head = Rect::from_min_size(pos2(grid.min.x, y), vec2(HEAD_W, ROW_H - 2.0));
        if li == r.steps.focus {
            p.rect_filled(head, CornerRadius::same(2), t::PANEL_2);
        }
        lane_head(ui, r, &s, li, head, out);
        let mut mesh = egui::Mesh::default();
        for k in 0..cols {
            let cell = Rect::from_min_size(
                pos2(grid.min.x + HEAD_W + k as f32 * cw + 1.0, y + 1.0),
                vec2(cw - 2.0, ROW_H - 4.0),
            );
            let h = lane.hit(k);
            let fill = if k >= lane.steps {
                t::PANEL.gamma_multiply(0.5)
            } else if let Some(h) = h {
                t::ACCENT.gamma_multiply(0.35 + 0.65 * h.v as f32 / 127.0)
            } else if k % 4 == 0 {
                t::PANEL_2
            } else {
                t::PANEL
            };
            mesh.add_colored_rect(cell, fill);
            if now.contains(&(li, k)) {
                mesh.add_colored_rect(
                    Rect::from_min_size(
                        cell.left_bottom() - vec2(0.0, 2.0),
                        vec2(cell.width(), 2.0),
                    ),
                    Color32::WHITE,
                );
            }
            if h.is_some_and(|h| h.c.is_some_and(|c| c < 1.0)) {
                mesh.add_colored_rect(
                    Rect::from_min_size(cell.min, vec2(cell.width(), 2.0)),
                    t::MONITOR,
                );
            }
        }
        p.add(egui::Shape::mesh(mesh));
        for k in 0..lane.steps.min(cols) {
            let Some(h) = lane.hit(k) else { continue };
            let c = pos2(
                grid.min.x + HEAD_W + (k as f32 + 0.5) * cw,
                y + ROW_H / 2.0 - 1.0,
            );
            let text = if s.melodic {
                note_name(h.p.unwrap_or(lane.p))
            } else if h.r.unwrap_or(1) > 1 {
                format!("x{}", h.r.unwrap_or(1))
            } else {
                continue;
            };
            if cw >= 18.0 {
                p.text(c, Align2::CENTER_CENTER, text, t::tiny(), t::ON_ACCENT);
            }
        }
    }
    // The grid's pointer: click a step, drag across to paint.
    let cells = Rect::from_min_max(pos2(grid.min.x + HEAD_W, grid.min.y), grid.max);
    let resp = ui.interact(cells, Id::unique("seq-grid"), Sense::click_and_drag());
    let on_count: usize = s.lanes.iter().map(|l| l.hits.len()).sum();
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Grid, true, "Step sequencer");
        i.current_text_value = Some(format!("{} lanes, {on_count} steps on", s.lanes.len()));
        i
    });
    let at = |pos: Pos2| -> Option<(usize, usize)> {
        let row = ((pos.y - grid.min.y) / ROW_H).floor();
        let k = ((pos.x - cells.min.x) / cw).floor();
        if row < 0.0 || k < 0.0 {
            return None;
        }
        let li = *order.get(row as usize)?;
        let k = k as usize;
        (k < s.lanes[li].steps).then_some((li, k))
    };
    let (pressed, down, released, pos) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer.interact_pos(),
        )
    });
    let origin = ui.input(|i| i.pointer.press_origin());
    if pressed && r.menu.is_none() {
        if let Some((li, k)) = origin.filter(|o| cells.contains(*o)).and_then(at) {
            let on = s.lanes[li].hit(k).is_none();
            r.steps.focus = li;
            r.steps.paint_on = Some(on);
            let h = r.new_hit(&s, li);
            let next = steps::set_step(&s, li, k, on, &h);
            r.steps.draft = Some((next, s.clone()));
        }
    }
    if down {
        if let (Some(on), Some((li, k))) = (r.steps.paint_on, pos.and_then(at)) {
            if let Some((d, _)) = r.steps.draft.clone() {
                let h = r.new_hit(&d, li);
                let next = steps::set_step(&d, li, k, on, &h);
                if next != d {
                    if let Some(x) = &mut r.steps.draft {
                        x.0 = next;
                    }
                }
            }
        }
    }
    // The parameter lane: the focused lane's steps as bars.
    let lane = &s.lanes[r.steps.focus];
    let prm = steps::param(r.steps.param);
    p.text(
        pos2(bars.min.x + 8.0, bars.min.y - 9.0),
        Align2::LEFT_CENTER,
        format!(
            "{} · {}",
            prm.name,
            if s.melodic {
                "melodic".to_string()
            } else {
                r.lane_name(&s, lane.p)
            }
        ),
        t::small(),
        t::MUTED,
    );
    let bcells = Rect::from_min_max(pos2(bars.min.x + HEAD_W, bars.min.y), bars.max);
    p.rect_filled(bcells, CornerRadius::ZERO, t::PANEL);
    let mut mesh = egui::Mesh::default();
    for k in 0..lane.steps.min(cols) {
        let Some(h) = lane.hit(k) else { continue };
        let v = prm.of(lane, h);
        let share = prm.share(v) as f32;
        let x0 = bcells.min.x + k as f32 * cw + 2.0;
        let full = bcells.height() - 8.0;
        let (y0, y1) = if prm.min < 0.0 {
            let mid = bcells.max.y - 4.0 - full / 2.0;
            let y = bcells.max.y - 4.0 - share * full;
            (y.min(mid), y.max(mid))
        } else {
            (bcells.max.y - 4.0 - share * full, bcells.max.y - 4.0)
        };
        mesh.add_colored_rect(
            Rect::from_min_max(pos2(x0, y0), pos2(x0 + cw - 4.0, y1.max(y0 + 1.0))),
            t::ACCENT.gamma_multiply(0.7),
        );
    }
    p.add(egui::Shape::mesh(mesh));
    let presp = ui.interact(bcells, Id::unique("seq-bars"), Sense::click_and_drag());
    let prm_name = prm.name;
    presp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, format!("Steps' {prm_name}")));
    let set_param = |r: &mut Roll, pos: Pos2| {
        let Some((d, _)) = r.steps.draft.clone() else {
            return;
        };
        let k = ((pos.x - bcells.min.x) / cw).floor();
        let li = r.steps.focus;
        let Some(lane) = d.lanes.get(li) else { return };
        if k < 0.0 || k as usize >= lane.steps || lane.hit(k as usize).is_none() {
            return;
        }
        let share = ((bcells.max.y - 4.0 - pos.y) / (bcells.height() - 8.0)) as f64;
        let v = prm.value(share);
        let lp = lane.p;
        let mut pitch = None;
        let next = steps::set_hit(&d, li, k as usize, |h| {
            prm.set(lp, h, v);
            pitch = h.p;
        });
        if prm.key == "p" {
            let sc = r.scale();
            let p = pitch.unwrap_or(lp);
            let p = if sc.on {
                notes::snap_to_scale(p, &sc)
            } else {
                p
            };
            r.steps.last_pitch = Some(p);
            let next = steps::set_hit(&next, li, k as usize, |h| h.p = Some(p));
            if let Some(x) = &mut r.steps.draft {
                x.0 = next;
            }
            return;
        }
        if let Some(x) = &mut r.steps.draft {
            x.0 = next;
        }
    };
    if pressed && r.menu.is_none() {
        if let Some(o) = origin.filter(|o| bcells.contains(*o)) {
            r.steps.draft = Some((s.clone(), s.clone()));
            r.steps.paint_on = None;
            set_param(r, o);
        }
    }
    if down && r.steps.draft.is_some() && r.steps.paint_on.is_none() {
        if let Some(pos) = pos {
            set_param(r, pos);
        }
    }
    if released {
        if let Some((d, base)) = r.steps.draft.take() {
            let painted = r.steps.paint_on.take().is_some();
            if d != base || r.seq.is_none() && painted {
                let label = if painted {
                    "Steps".to_string()
                } else {
                    format!("Step {}", prm.name.to_lowercase())
                };
                out.extend(r.edit_seq(&label, |_| d.clone()));
            }
        }
    }
    p.rect_stroke(
        bcells,
        CornerRadius::ZERO,
        Stroke::new(1.0, t::LINE),
        StrokeKind::Inside,
    );
}

/// A lane's head: its name (picks it for the bars), length, rate, direction, swing, ◂ ▸ ×.
fn lane_head(ui: &mut Ui, r: &mut Roll, s: &Seq, li: usize, head: Rect, out: &mut Vec<Action>) {
    let lane = &s.lanes[li];
    let name = r.lane_name(s, lane.p);
    let mut x = head.min.x + 4.0;
    let y = head.center().y - 9.0;
    let mut place = |w: f32| {
        let rr = Rect::from_min_size(pos2(x, y), vec2(w, 18.0));
        x += w + 3.0;
        rr
    };
    let nr = place(62.0);
    let resp = ui.interact(nr, Id::unique(("seq-name", li)), Sense::click());
    let nm = name.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Lane {nm}")));
    let g = widgets::elided(
        ui,
        &name,
        60.0,
        if li == r.steps.focus {
            t::TEXT
        } else {
            t::MUTED
        },
    );
    ui.painter()
        .galley(pos2(nr.min.x, nr.center().y - g.size().y / 2.0), g, t::TEXT);
    if resp.clicked() {
        r.steps.focus = li;
    }
    let pr = place(36.0);
    let what = if s.melodic { "home pitch" } else { "note" };
    if widgets::menu_chip(
        ui,
        pr,
        Id::unique(("seq-pitch", li)),
        &format!("{name}: {what}"),
        &note_name(lane.p),
        true,
    )
    .clicked()
    {
        r.steps.menu_lane = li;
        let items = (0..128)
            .rev()
            .map(|p| Item::toggle(pitch_id(p), note_name(p), p == lane.p))
            .collect();
        open_menu(r, Which::SeqLanePitch, items, pr);
    }
    let lr = place(40.0);
    if widgets::menu_chip(
        ui,
        lr,
        Id::unique(("seq-len", li)),
        &format!("{name}: length"),
        &lane.steps.to_string(),
        true,
    )
    .clicked()
    {
        r.steps.menu_lane = li;
        let items = steps::STEP_COUNTS
            .iter()
            .zip(COUNT_IDS)
            .map(|(n, id)| Item::toggle(id, format!("{n} steps"), lane.steps == *n))
            .collect();
        open_menu(r, Which::SeqLaneSteps, items, lr);
    }
    let rr = place(46.0);
    let rname = steps::STEP_RATES
        .iter()
        .position(|y| (y - lane.rate).abs() < 1e-9)
        .map_or("—", |i| steps::RATE_NAMES[i]);
    if widgets::menu_chip(
        ui,
        rr,
        Id::unique(("seq-lrate", li)),
        &format!("{name}: rate"),
        rname,
        true,
    )
    .clicked()
    {
        r.steps.menu_lane = li;
        let items = steps::STEP_RATES
            .iter()
            .zip(RATE_IDS)
            .enumerate()
            .map(|(i, (v, id))| {
                Item::toggle(id, steps::RATE_NAMES[i], (v - lane.rate).abs() < 1e-9)
            })
            .collect();
        open_menu(r, Which::SeqLaneRate, items, rr);
    }
    let dr = place(28.0);
    let di = steps::STEP_DIRS
        .iter()
        .position(|d| *d == lane.dir)
        .unwrap_or(0);
    if widgets::menu_chip(
        ui,
        dr,
        Id::unique(("seq-dir", li)),
        &format!("{name}: direction"),
        steps::DIR_NAMES[di],
        true,
    )
    .clicked()
    {
        r.steps.menu_lane = li;
        let items = steps::STEP_DIRS
            .iter()
            .zip(steps::DIR_NAMES)
            .zip(["Forward", "Backward", "Back and forth"])
            .map(|((d, g), n)| Item::toggle(d, format!("{g} {n}"), *d == lane.dir))
            .collect();
        open_menu(r, Which::SeqLaneDir, items, dr);
    }
    let sr = place(36.0);
    let sw = format!("{}%", (lane.swing * 100.0).round());
    if widgets::menu_chip(
        ui,
        sr,
        Id::unique(("seq-swing", li)),
        &format!("{name}: swing"),
        &sw,
        true,
    )
    .clicked()
    {
        r.steps.menu_lane = li;
        let items = SWING_IDS
            .iter()
            .map(|id| {
                let v: f64 = id.trim_start_matches("sw").parse().unwrap_or(0.0);
                Item::toggle(
                    id,
                    format!("Swing {v}%"),
                    (lane.swing * 100.0 - v).abs() < 0.5,
                )
            })
            .collect();
        open_menu(r, Which::SeqLaneSwing, items, sr);
    }
    let small = |ui: &mut Ui, rr: Rect, id: &str, name: String, glyph: &str| {
        widgets::head_button(ui, rr, Id::unique((id, li)), &name, glyph, false).clicked()
    };
    if small(
        ui,
        place(14.0),
        "seq-rotl",
        format!("{name}: turn earlier"),
        "‹",
    ) {
        out.extend(r.edit_seq("Rotate lane", |x| steps::rotate(x, li, -1)));
    }
    if small(
        ui,
        place(14.0),
        "seq-rotr",
        format!("{name}: turn later"),
        "›",
    ) {
        out.extend(r.edit_seq("Rotate lane", |x| steps::rotate(x, li, 1)));
    }
    let remove = !s.melodic && s.lanes.len() > 1 && lane.hits.is_empty();
    let what = if remove { "remove" } else { "clear" };
    if small(ui, place(14.0), "seq-del", format!("{name}: {what}"), "×") {
        if remove {
            out.extend(r.edit_seq("Remove lane", |x| steps::remove_lane(x, li)));
        } else {
            out.extend(r.edit_seq("Clear lane", |x| steps::clear_lane(x, li)));
        }
    }
}
