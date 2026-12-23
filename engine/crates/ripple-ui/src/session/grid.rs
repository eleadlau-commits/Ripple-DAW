//! Drawing the Session View and reading the pointer over it, as the page lays it out
//! (session.js render, paint; lite.css .ses-*): the bar of buttons at the top, the track names
//! (sticky), the slots scene by scene with the scene launch column at the right (sticky), each
//! column's stop button at the foot (sticky), and the clip or scene properties under it. Only
//! the cells on screen are drawn: 64 tracks by 64 scenes cost a screenful.

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Pos2, Rect, Response, Role, Sense, Shape,
    Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo,
};

use super::model::{Col, Model};
use super::{props, Cx, Editing, Session, SlotDrag, Target, Who};
use crate::arrange::menus::{self, Answer, Item, Menu, MenuKind};
use crate::session::clock;
use crate::tokens as t;
use crate::widgets;

/// The grid's geometry this frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Geo {
    /// Where the slots scroll (under the names, over the stop buttons, left of the scenes).
    body: Rect,
    cw: f32,
    pitch: f32,
    cols: usize,
    scenes: usize,
    sx: f32,
    sy: f32,
}

impl Geo {
    fn col_x(&self, c: usize) -> f32 {
        self.body.min.x + c as f32 * self.cw - self.sx
    }
    fn row_y(&self, r: usize) -> f32 {
        self.body.min.y + r as f32 * self.pitch - self.sy
    }
    fn cell(&self, c: usize, r: usize) -> Rect {
        Rect::from_min_size(
            pos2(self.col_x(c), self.row_y(r)),
            vec2(self.cw - t::SES_GAP, t::SES_ROW_H),
        )
    }
    /// The cell under a point in the body: (column, scene).
    pub(super) fn at(&self, p: Pos2) -> Option<(usize, usize)> {
        if !self.body.contains(p) {
            return None;
        }
        let c = ((p.x - self.body.min.x + self.sx) / self.cw).floor();
        let r = ((p.y - self.body.min.y + self.sy) / self.pitch).floor();
        (c >= 0.0 && r >= 0.0 && (c as usize) < self.cols && (r as usize) < self.scenes)
            .then_some((c as usize, r as usize))
    }
    fn visible_cols(&self) -> std::ops::Range<usize> {
        let a = (self.sx / self.cw).floor().max(0.0) as usize;
        let b = ((self.sx + self.body.width()) / self.cw).ceil() as usize + 1;
        a.min(self.cols)..b.min(self.cols)
    }
    fn visible_rows(&self) -> std::ops::Range<usize> {
        let a = (self.sy / self.pitch).floor().max(0.0) as usize;
        let b = ((self.sy + self.body.height()) / self.pitch).ceil() as usize + 1;
        a.min(self.scenes)..b.min(self.scenes)
    }
}

fn info(resp: &Response, role: Role, label: &str, value: Option<String>, selected: Option<bool>) {
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(role, true, label);
        i.current_text_value = value.clone();
        i.selected = selected;
        i
    });
    if let Some(s) = selected {
        resp.ctx
            .accesskit_node_builder(resp.id, |b| b.set_selected(s));
    }
}

/// `a` mixed `k` of the way to `b`.
fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// A colour greyed and darkened (a stopped track's clips: saturate(0.45) brightness(0.85)).
fn stopped(c: Color32) -> Color32 {
    let y = (0.3 * c.r() as f32 + 0.59 * c.g() as f32 + 0.11 * c.b() as f32) as u8;
    let g = mix(c, Color32::from_gray(y), 0.55);
    Color32::from_rgb(
        (g.r() as f32 * 0.85) as u8,
        (g.g() as f32 * 0.85) as u8,
        (g.b() as f32 * 0.85) as u8,
    )
}

/// Whether a blink is lit now (session.js ses-blink: 0.36 s steps).
fn blink(ui: &Ui) -> bool {
    let time = ui.input(|i| i.time);
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(60));
    (time / 0.36).floor() as i64 % 2 == 0
}

fn triangle(p: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    p.add(Shape::convex_polygon(
        vec![
            c + vec2(-r * 0.6, -r),
            c + vec2(r, 0.0),
            c + vec2(-r * 0.6, r),
        ],
        color,
        Stroke::NONE,
    ));
}

fn square(p: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    p.rect_filled(
        Rect::from_center_size(c, vec2(2.0 * r, 2.0 * r)),
        1.0,
        color,
    );
}

/// How far round its loop a playing clip is: a ring round its ▶ (Live's playing position).
fn ring(p: &egui::Painter, c: Pos2, r: f32, phase: f32, color: Color32) {
    p.circle_stroke(c, r, Stroke::new(1.0, color.gamma_multiply(0.25)));
    let n = (phase * 32.0).ceil().max(1.0) as usize;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a =
                -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * phase * i as f32 / n as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(2.0, color)));
}

/// The whole Session View in `ui`'s space.
pub(super) fn show(s: &mut Session, ui: &mut Ui, cx: &mut Cx<'_>, enabled: bool) {
    let rect = ui.max_rect();
    s.rect = rect;
    ui.painter().rect_filled(rect, 0.0, t::BG);
    let m = s.model(cx.mirror);
    if m.scenes.is_empty() {
        return;
    }
    // A press in the grid gives it the keyboard; one elsewhere takes it back.
    if let Some(p) = ui.input(|i| {
        i.pointer
            .any_pressed()
            .then(|| i.pointer.press_origin())
            .flatten()
    }) {
        s.focused = rect.contains(p);
    }
    // The selection kept on the grid.
    s.sel.scene = s.sel.scene.min(m.scenes.len() - 1);
    if !s.sel.scene_col && m.col(s.sel.lane).is_none() {
        s.sel.lane = m.cols.first().map_or(0, |c| c.lane);
    }
    let top = Rect::from_min_size(rect.min, vec2(rect.width(), t::SES_TOP_H));
    // N7f: a slot with takes shows their lanes under its properties.
    let takes_h = if s.sel.scene_col {
        0.0
    } else {
        super::takes::height(m.slot(s.sel.lane, s.sel.scene).map_or(0, |x| x.takes))
    };
    let takes_h = takes_h.min((rect.height() - t::SES_PROPS_H - t::SES_TOP_H - 80.0).max(0.0));
    let props_r = Rect::from_min_max(
        pos2(rect.min.x, rect.max.y - t::SES_PROPS_H - takes_h),
        rect.max,
    );
    s.takes_rect = (takes_h > 0.0)
        .then(|| Rect::from_min_max(pos2(rect.min.x, props_r.min.y + t::SES_PROPS_H), rect.max));
    let grid_r = Rect::from_min_max(pos2(rect.min.x, top.max.y), pos2(rect.max.x, props_r.min.y));
    top_bar(s, ui, top, cx, &m, enabled);
    grid(s, ui, grid_r, cx, &m, enabled);
    props::show(s, ui, props_r, cx, &m);
    // An open menu.
    if let Some((mut menu, target)) = s.menu.take() {
        match menus::show(ui.ctx(), &mut menu) {
            Answer::Open => s.menu = Some((menu, target)),
            Answer::Closed => {}
            Answer::Picked(id) => picked(s, cx, &m, target, id),
        }
    }
    if s.play.any_active() || cx.tr.playing {
        ui.ctx().request_repaint();
    }
}

fn top_bar(s: &mut Session, ui: &mut Ui, r: Rect, cx: &mut Cx<'_>, m: &Model, enabled: bool) {
    ui.painter().rect_filled(r, 0.0, t::PANEL);
    ui.painter()
        .hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, t::LINE));
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(r.shrink2(vec2(12.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut child;
    if !enabled {
        ui.disable();
    }
    ui.spacing_mut().item_spacing.x = 8.0;
    ui.label(
        egui::RichText::new("SESSION")
            .font(t::small())
            .color(t::MUTED)
            .strong(),
    );
    if widgets::button(ui, "Stop all clips", "Stop all clips", true)
        .on_hover_text("Stop all clips (at the next bar)")
        .clicked()
    {
        s.stop_all_clips(cx, m);
    }
    if widgets::toggle(
        ui,
        "Back to Arrangement",
        "Back to Arrangement",
        s.play.any_active(),
        t::SES_BACK,
    )
    .on_hover_text("Back to Arrangement: every track plays the arrangement again")
    .clicked()
    {
        s.back_to_arrangement(cx);
    }
    if widgets::toggle(
        ui,
        "Record the Session into the Arrangement",
        "Record to Arrangement",
        s.arr.is_some(),
        t::RECORD,
    )
    .on_hover_text("Record the Session into the Arrangement (Shift+F9): what plays is written as clips at their places")
    .clicked()
    {
        s.toggle_arrangement_record(cx, m);
    }
    // The global launch quantisation (the page keeps it in the transport bar).
    let q = clock_name(&m.quant);
    let (qr, _) = ui.allocate_exact_size(vec2(96.0, 18.0), Sense::hover());
    let chip = widgets::menu_chip(
        ui,
        qr,
        Id::unique("ses-global-quant"),
        "Global quantisation",
        &q,
        true,
    )
    .on_hover_text("Global launch quantisation: where clips and scenes start while playing");
    if chip.clicked() {
        let items = ripple_song::session::LAUNCH_QUANTS
            .iter()
            .map(|x| Item::toggle(x, clock_name(x), *x == m.quant))
            .collect();
        open_menu(
            s,
            "Global quantisation menu",
            items,
            chip.rect.left_bottom(),
            Target::Quant,
        );
    }
    // N7f: the record length (Fixed Length) and Takes.
    if let Some(at) = s.rec.ui(ui) {
        let items = s.rec.items();
        open_menu(s, "Record length menu", items, at, Target::RecLen);
    }
    ui.label(
        egui::RichText::new("Drag a clip from the arrangement onto a slot · Enter launches · 0 stops · Tab: arrangement")
            .font(t::small())
            .color(t::QUIET),
    );
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if widgets::button(ui, "Insert a scene", "+ Scene", true)
            .on_hover_text("Insert a scene below the selected one (Ctrl+I)")
            .clicked()
        {
            s.insert_scene(cx);
        }
    });
}

/// A launch quantisation as people read it (session.js QUANT_NAMES).
pub(super) fn clock_name(q: &str) -> String {
    match q {
        "none" => "None".into(),
        "global" => "Global".into(),
        "1" => "1 Bar".into(),
        x if !x.contains('/') => format!("{x} Bars"),
        x => x.into(),
    }
}

pub(super) fn open_menu(
    s: &mut Session,
    name: &'static str,
    items: Vec<Item>,
    pos: Pos2,
    target: Target,
) {
    s.menu = Some((
        Menu {
            kind: MenuKind::Named(name),
            items,
            pos,
            fresh: true,
        },
        target,
    ));
}

fn grid(s: &mut Session, ui: &mut Ui, r: Rect, cx: &mut Cx<'_>, m: &Model, enabled: bool) {
    let pitch = t::SES_ROW_H + t::SES_GAP;
    let ncols = m.cols.len();
    let avail = r.width() - t::SES_SCENE_W - 2.0;
    let cw = (avail / ncols.max(1) as f32).max(t::SES_COL_W + t::SES_GAP);
    let body = Rect::from_min_max(
        pos2(r.min.x, r.min.y + pitch),
        pos2(r.max.x - t::SES_SCENE_W, r.max.y - pitch),
    );
    // Scroll: the wheel down, Shift+wheel or a trackpad sideways.
    let content = vec2(ncols as f32 * cw, m.scenes.len() as f32 * pitch);
    if enabled && ui.rect_contains_pointer(r) {
        let d = ui.input(|i| {
            let mut d = i.smooth_scroll_delta;
            if i.modifiers.shift && d.x == 0.0 {
                d = vec2(d.y, 0.0);
            }
            d
        });
        s.scroll -= d;
    }
    s.scroll.x = s.scroll.x.clamp(0.0, (content.x - body.width()).max(0.0));
    s.scroll.y = s.scroll.y.clamp(0.0, (content.y - body.height()).max(0.0));
    let g = Geo {
        body,
        cw,
        pitch,
        cols: ncols,
        scenes: m.scenes.len(),
        sx: s.scroll.x,
        sy: s.scroll.y,
    };
    s.geo = Some(g);
    let pos = cx.tr.position;
    let lit = blink(ui);
    let hovering_drag = s.drag.as_ref().is_some_and(|d| d.moved)
        || s.browser_drag
        || (!s.full && cx.view.arrange.moving_clip().is_some());
    s.hot = if hovering_drag {
        ui.input(|i| i.pointer.hover_pos())
            .and_then(|p| g.at(p))
            .filter(|(c, _)| !m.cols[*c].group)
            .map(|(c, r)| (m.cols[c].lane, r))
    } else {
        None
    };

    // ---- The slots ----
    let clip = ui.painter().clip_rect().intersect(body);
    let painter = ui.painter().with_clip_rect(clip);
    let mut slot_ui = ui.new_child(UiBuilder::new().max_rect(body));
    slot_ui.set_clip_rect(clip);
    let mut playing_scenes = vec![false; m.scenes.len()];
    let mut queued_scenes = vec![false; m.scenes.len()];
    for (lane, st) in &s.play.lanes {
        if let Some(p) = &st.playing {
            if let Some(i) = m.scene_index(&p.scene) {
                playing_scenes[i] = true;
            }
        }
        if let Some(q) = st.queued.as_ref().filter(|q| !q.auto) {
            if let Some(i) = q.scene.as_deref().and_then(|sc| m.scene_index(sc)) {
                queued_scenes[i] = true;
            }
        }
        let _ = lane;
    }
    for c in g.visible_cols() {
        let col = &m.cols[c];
        let lanes = m.lanes_of(col.lane);
        let in_session = lanes.iter().any(|l| {
            s.play
                .get(*l)
                .is_some_and(|x| x.active || x.playing.is_some())
        });
        let none_playing = !lanes
            .iter()
            .any(|l| s.play.get(*l).is_some_and(|x| x.playing.is_some()));
        for row in g.visible_rows() {
            let cell = g.cell(c, row);
            slot(
                s,
                &mut slot_ui,
                &painter,
                cx,
                m,
                col,
                &lanes,
                row,
                cell,
                clip,
                pos,
                lit,
                in_session && none_playing,
            );
        }
    }

    // ---- The names (sticky at the top) ----
    let heads = Rect::from_min_max(r.min, pos2(body.max.x, r.min.y + pitch));
    let hp = ui.painter().with_clip_rect(heads.intersect(ui.clip_rect()));
    for c in g.visible_cols() {
        let col = &m.cols[c];
        let hr = Rect::from_min_size(
            pos2(g.col_x(c), heads.min.y),
            vec2(cw - t::SES_GAP, t::SES_ROW_H),
        );
        head(s, ui, &hp, cx, m, col, hr, heads);
    }
    let corner = Rect::from_min_max(pos2(body.max.x, r.min.y), pos2(r.max.x, r.min.y + pitch));
    ui.painter().rect_filled(corner, 0.0, t::PANEL);
    ui.painter().text(
        pos2(corner.min.x + 10.0, corner.center().y),
        Align2::LEFT_CENTER,
        "SCENES",
        t::small(),
        t::MUTED,
    );

    // ---- The scenes (sticky at the right) ----
    let scenes_r = Rect::from_min_max(pos2(body.max.x, body.min.y), pos2(r.max.x, body.max.y));
    let sp = ui
        .painter()
        .with_clip_rect(scenes_r.intersect(ui.clip_rect()));
    let mut scene_ui = ui.new_child(UiBuilder::new().max_rect(scenes_r));
    scene_ui.set_clip_rect(scenes_r.intersect(ui.clip_rect()));
    for row in g.visible_rows() {
        let sr = Rect::from_min_size(
            pos2(scenes_r.min.x, g.row_y(row)),
            vec2(t::SES_SCENE_W, t::SES_ROW_H),
        );
        scene(
            s,
            &mut scene_ui,
            &sp,
            cx,
            m,
            row,
            sr,
            playing_scenes[row],
            queued_scenes[row] && lit,
        );
    }

    // ---- The stop buttons (sticky at the foot) ----
    let foot = Rect::from_min_max(pos2(r.min.x, body.max.y), r.max);
    ui.painter().rect_filled(foot, 0.0, t::BG);
    let fp = ui.painter().with_clip_rect(foot.intersect(ui.clip_rect()));
    let mut foot_ui = ui.new_child(UiBuilder::new().max_rect(foot));
    foot_ui.set_clip_rect(foot.intersect(ui.clip_rect()));
    for c in g.visible_cols() {
        let col = &m.cols[c];
        let x = g.col_x(c);
        if x + cw < foot.min.x || x > body.max.x {
            continue;
        }
        let br = Rect::from_center_size(
            pos2(x + (cw - t::SES_GAP) / 2.0, foot.center().y),
            vec2(26.0, 20.0),
        );
        if !body.x_range().contains(br.center().x) {
            continue;
        }
        let lanes = m.lanes_of(col.lane);
        let live = lanes.iter().any(|l| {
            s.play
                .get(*l)
                .is_some_and(|x| x.playing.is_some() || x.queued.is_some())
        });
        let stopping = lanes.iter().any(|l| s.play.stopping(*l));
        let resp = foot_ui.interact(br, Id::unique(("ses-stop", col.lane)), Sense::click());
        info(
            &resp,
            Role::Button,
            &format!("Stop {}", col.name),
            None,
            None,
        );
        let fg = if stopping && lit {
            t::SES_PLAY
        } else if live {
            t::TEXT
        } else {
            t::QUIET
        };
        fp.rect(
            br,
            CornerRadius::same(t::RADIUS_CHIP),
            if resp.hovered() { t::PANEL_2 } else { t::PANEL },
            Stroke::new(1.0, t::LINE),
            StrokeKind::Inside,
        );
        square(&fp, br.center(), 4.0, fg);
        if resp
            .on_hover_text(format!("Stop {}'s clip (0)", col.name))
            .clicked()
        {
            s.focused = true;
            s.stop_track(cx, m, col.lane);
        }
    }
    let all = Rect::from_min_max(pos2(body.max.x, foot.min.y), foot.max);
    let ar = Rect::from_center_size(all.center(), vec2(70.0, 20.0));
    let resp = foot_ui.interact(ar, Id::unique("ses-stop-all"), Sense::click());
    info(&resp, Role::Button, "Stop all clips (scenes)", None, None);
    fp.rect(
        ar,
        CornerRadius::same(t::RADIUS_CHIP),
        if resp.hovered() { t::PANEL_2 } else { t::PANEL },
        Stroke::new(1.0, t::LINE),
        StrokeKind::Inside,
    );
    fp.text(
        ar.center(),
        Align2::CENTER_CENTER,
        "Stop all",
        t::small(),
        t::TEXT,
    );
    if resp.on_hover_text("Stop all clips").clicked() {
        s.stop_all_clips(cx, m);
    }

    // ---- Drags let go ----
    let released = ui.input(|i| i.pointer.primary_released());
    if let Some(d) = s.drag.clone() {
        let moved = ui.input(|i| {
            i.pointer
                .press_origin()
                .zip(i.pointer.hover_pos())
                .is_some_and(|(a, b)| (a - b).length() >= 4.0)
        });
        if moved && !d.moved {
            s.drag = Some(SlotDrag {
                moved: true,
                ..d.clone()
            });
        }
        if moved || d.moved {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if released || !ui.input(|i| i.pointer.primary_down()) {
            s.drag = None;
            if let (true, Some((lane, row))) = (d.moved || moved, s.hot) {
                if (lane, row) != (d.lane, d.scene) {
                    let copy = ui.input(|i| i.modifiers.command || i.modifiers.alt);
                    if let Some(id) = m.scenes.get(d.scene).map(|x| x.id.clone()) {
                        s.copy_slot(cx, m, (d.lane, &id), (lane, row), !copy);
                    }
                }
            }
        }
    }
    // An arrangement clip let go over a slot: a copy goes in; the clip stays put.
    if !s.full && released {
        if let (Some(id), Some((lane, row))) =
            (cx.view.arrange.moving_clip().map(String::from), s.hot)
        {
            cx.view.arrange.cancel_drag();
            s.drop_clip(cx, m, &id, lane, row);
            s.focused = true;
        }
    }
    // A Gate or Repeat button let go anywhere.
    let held = s.held.contains_key(&Who::Pointer);
    if held && (released || !ui.input(|i| i.pointer.primary_down())) {
        s.release(cx, m, Who::Pointer);
    }
}

#[allow(clippy::too_many_arguments)]
fn slot(
    s: &mut Session,
    ui: &mut Ui,
    p: &egui::Painter,
    cx: &mut Cx<'_>,
    m: &Model,
    col: &Col,
    lanes: &[usize],
    row: usize,
    cell: Rect,
    clip: Rect,
    pos: f64,
    lit: bool,
    stopped_now: bool,
) {
    let sc = &m.scenes[row];
    let slot = if col.group {
        None
    } else {
        m.slot(col.lane, row)
    };
    let filled = m.filled(col, row);
    let playing = lanes.iter().any(|l| s.play.playing(*l, &sc.id));
    let queued = lanes.iter().any(|l| s.play.queued(*l, &sc.id));
    let selected = !s.sel.scene_col && s.sel.lane == col.lane && s.sel.scene == row;
    let hot = s.hot == Some((col.lane, row));
    let label = format!("{} {}", col.name, sc.label(row));
    // The body: select, drag, double-click, right-click.
    let body = ui.interact(
        cell.intersect(clip),
        Id::unique(("ses-slot", col.lane, row)),
        Sense::click_and_drag(),
    );
    crate::midimap::mark_resp(ui, &body, || format!("slot:{}:{}", col.lane, sc.id));
    info(
        &body,
        Role::Button,
        &format!("Slot {label}"),
        Some(match (slot, filled) {
            (Some(x), _) => x.name.clone(),
            (None, true) => "Clips".into(),
            _ => "Empty".into(),
        }),
        Some(selected),
    );
    // The ▶ (or ■ on an empty slot), on top.
    let go = Rect::from_center_size(pos2(cell.min.x + 14.0, cell.center().y), vec2(20.0, 20.0));
    let go_resp = ui.interact(
        go.intersect(clip),
        Id::unique(("ses-go", col.lane, row)),
        Sense::click(),
    );
    info(
        &go_resp,
        Role::Button,
        &if filled {
            format!("Launch {label}")
        } else {
            format!("Stop {} at {}", col.name, sc.label(row))
        },
        None,
        None,
    );
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    if pressed && go_resp.hovered() {
        s.focused = true;
        s.select(cx, m, col.lane, row, false);
        s.press(cx, m, col.lane, row, Who::Pointer);
    } else if pressed && body.hovered() {
        s.focused = true;
        s.select(cx, m, col.lane, row, false);
        if slot.is_some() {
            s.drag = Some(SlotDrag {
                lane: col.lane,
                scene: row,
                moved: false,
            });
        }
    }
    if body.double_clicked() {
        if slot.is_some() {
            s.edit_clip(cx, m, col.lane, row);
        } else if !filled {
            s.new_clip(cx, m, col.lane, row);
        }
    }
    if body.secondary_clicked() {
        s.select(cx, m, col.lane, row, false);
        let mut items = Vec::new();
        if filled {
            items.push(Item::new("launch", "Launch"));
        }
        items.push(Item::new("stop", "Stop track"));
        items.push(Item::Sep);
        if slot.is_some() {
            items.push(Item::new("rename", "Rename"));
            items.push(Item::new("edit", "Edit clip"));
            items.push(Item::new("duplicate", "Duplicate"));
            items.push(Item::new("copy", "Copy"));
        } else if !col.group && (col.ret || col.instrument) {
            items.push(Item::new(
                "new",
                if col.ret {
                    "New envelope clip"
                } else {
                    "New MIDI clip"
                },
            ));
        }
        if s.clipboard.is_some() && !col.group {
            items.push(Item::new("paste", "Paste"));
        }
        if slot.is_some() {
            items.push(Item::Sep);
            items.push(Item::new("delete", "Delete"));
        }
        let at = body.interact_pointer_pos().unwrap_or(cell.center());
        open_menu(s, "Slot menu", items, at, Target::Slot(col.lane, row));
    }
    if !ui.is_rect_visible(cell) {
        return;
    }
    // Its look.
    let (mut fill, mut line) = if filled {
        let k = if col.group {
            0.12
        } else if body.hovered() {
            0.30
        } else {
            0.22
        };
        // No outline at rest (a stroke round every slot is most of the grid's vertices).
        (mix(t::SLOT_FULL, col.color, k), Color32::TRANSPARENT)
    } else if col.ret {
        (t::SLOT_RET, Color32::TRANSPARENT)
    } else {
        (
            t::SLOT,
            if body.hovered() {
                t::SLOT_HOVER
            } else {
                Color32::TRANSPARENT
            },
        )
    };
    if filled && stopped_now {
        fill = stopped(fill);
    }
    if hot {
        fill = mix(t::SLOT_FULL, t::ACCENT, 0.18);
        line = t::ACCENT;
    } else if playing {
        line = t::SES_PLAY;
    } else if queued {
        line = t::SES_PLAY.gamma_multiply(0.55);
    }
    if selected {
        line = t::TEXT;
    }
    p.rect(
        cell,
        CornerRadius::same(5),
        fill,
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    let gc = go.center();
    if go_resp.hovered() {
        p.rect_filled(go, 4.0, Color32::from_white_alpha(20));
    }
    if filled {
        let fg = if playing || (queued && lit) {
            t::SES_PLAY
        } else if queued {
            t::MUTED
        } else {
            t::TEXT
        };
        if queued && lit {
            p.rect_filled(go, 4.0, t::SES_PLAY.gamma_multiply(0.18));
        }
        triangle(p, gc, 4.5, fg);
    } else if body.hovered() || go_resp.hovered() || selected {
        square(p, gc, 3.0, t::MUTED.gamma_multiply(0.6));
    }
    // Its name.
    let name = match slot {
        Some(x) => x.name.as_str(),
        None if filled => "…",
        None => "",
    };
    if !name.is_empty() {
        let g = widgets::elided(ui, name, cell.width() - 36.0, t::TEXT);
        p.galley(
            pos2(cell.min.x + 28.0, cell.center().y - g.size().y / 2.0),
            g,
            t::TEXT,
        );
    }
    // Where its loop has got to: a ring round the ▶ and the bar at its foot.
    if playing {
        let ph = lanes
            .iter()
            .filter_map(|l| s.play.get(*l)?.playing.as_ref())
            .find(|x| x.scene == sc.id)
            .and_then(|x| {
                if cx.tr.playing {
                    clock::phase(x.base, x.loop_start, x.len, pos)
                } else {
                    Some(0.0)
                }
            })
            .unwrap_or(0.0) as f32;
        ring(p, gc, 8.5, ph, t::SES_PLAY);
        let bar = Rect::from_min_size(
            pos2(cell.min.x, cell.max.y - 3.0),
            vec2(cell.width() * ph, 3.0),
        );
        p.rect_filled(bar, 0.0, t::SES_PLAY);
    }
    // A name being typed.
    if let Some(Editing::Clip { lane, scene, .. }) = &s.editing {
        if (*lane, *scene) == (col.lane, row) {
            edit_field(
                s,
                ui,
                cell.shrink2(vec2(26.0, 4.0)).translate(vec2(10.0, 0.0)),
                cx,
                m,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn head(
    s: &mut Session,
    ui: &mut Ui,
    p: &egui::Painter,
    cx: &mut Cx<'_>,
    m: &Model,
    col: &Col,
    r: Rect,
    clip: Rect,
) {
    let resp = ui.interact(
        r.intersect(clip),
        Id::unique(("ses-head", col.lane)),
        Sense::click(),
    );
    let selected = !s.sel.scene_col && s.sel.lane == col.lane;
    let lanes = m.lanes_of(col.lane);
    let ss: Vec<_> = lanes.iter().filter_map(|l| s.play.get(*l)).collect();
    let in_session = ss.iter().any(|x| x.active || x.playing.is_some());
    let stopped_now = in_session && !ss.iter().any(|x| x.playing.is_some());
    let state = if stopped_now {
        "STOPPED"
    } else if ss.iter().any(|x| x.playing.is_some()) {
        "SESSION"
    } else {
        ""
    };
    info(
        &resp,
        Role::Button,
        &format!("Column {}", col.name),
        (!state.is_empty()).then(|| state.to_string()),
        Some(selected),
    );
    if resp.clicked() {
        s.focused = true;
        let scene = s.sel.scene;
        s.select(cx, m, col.lane, scene, false);
    }
    p.rect_filled(r, 0.0, if col.group { t::SES_GROUP } else { t::PANEL });
    p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, t::LINE));
    p.rect_filled(
        Rect::from_min_size(
            pos2(r.min.x + 8.0, r.min.y + 6.0),
            vec2(4.0, r.height() - 12.0),
        ),
        2.0,
        col.color,
    );
    let mut w = r.width() - 26.0;
    if !state.is_empty() {
        let sg =
            ui.painter()
                .layout_no_wrap(state.into(), egui::FontId::proportional(9.0), t::SES_BACK);
        w -= sg.size().x + 6.0;
        p.galley(
            pos2(
                r.max.x - 8.0 - sg.size().x,
                r.center().y - sg.size().y / 2.0,
            ),
            sg,
            t::SES_BACK,
        );
    }
    let fg = if stopped_now { t::MUTED } else { t::TEXT };
    let g = widgets::elided(ui, &col.name, w, fg);
    p.galley(pos2(r.min.x + 18.0, r.center().y - g.size().y / 2.0), g, fg);
    if selected {
        p.hline(r.x_range(), r.max.y - 1.0, Stroke::new(2.0, t::ACCENT));
    }
}

#[allow(clippy::too_many_arguments)]
fn scene(
    s: &mut Session,
    ui: &mut Ui,
    p: &egui::Painter,
    cx: &mut Cx<'_>,
    m: &Model,
    row: usize,
    r: Rect,
    playing: bool,
    queued_lit: bool,
) {
    let sc = &m.scenes[row];
    let label = sc.label(row);
    let selected = s.sel.scene_col && s.sel.scene == row;
    let body = ui.interact(r, Id::unique(("ses-scene", row)), Sense::click());
    crate::midimap::mark_resp(ui, &body, || format!("scene:{}", sc.id));
    info(
        &body,
        Role::Button,
        &format!("Scene {label}"),
        sc.bpm.map(|b| format!("{b} bpm")),
        Some(selected),
    );
    let go = Rect::from_center_size(pos2(r.max.x - 16.0, r.center().y), vec2(20.0, 20.0));
    let go_resp = ui
        .interact(go, Id::unique(("ses-scene-go", row)), Sense::click())
        .on_hover_text(
            "Launch the scene (Enter): every track plays its slot; empty slots stop their track",
        );
    info(
        &go_resp,
        Role::Button,
        &format!("Launch scene {label}"),
        None,
        None,
    );
    if go_resp.clicked() {
        s.focused = true;
        s.select(cx, m, s.sel.lane, row, true);
        s.launch_scene(cx, m, row, None);
    } else if body.clicked() {
        s.focused = true;
        s.select(cx, m, s.sel.lane, row, true);
    }
    if body.double_clicked() {
        s.rename_scene(m, row);
    }
    if body.secondary_clicked() {
        s.select(cx, m, s.sel.lane, row, true);
        let items = vec![
            Item::new("launch-scene", "Launch scene"),
            Item::Sep,
            Item::new("rename-scene", "Rename"),
            Item::new("insert-scene", "Insert scene"),
            Item::new("duplicate-scene", "Duplicate"),
            Item::new("delete-scene", "Delete"),
        ];
        let at = body.interact_pointer_pos().unwrap_or(r.center());
        open_menu(s, "Scene menu", items, at, Target::Scene(row));
    }
    p.rect_filled(r, 0.0, t::PANEL);
    p.vline(r.min.x + 0.5, r.y_range(), Stroke::new(1.0, t::LINE));
    if selected {
        p.rect_stroke(r, 0.0, Stroke::new(1.0, t::TEXT), StrokeKind::Inside);
    }
    let mut text = label;
    if let Some(b) = sc.bpm {
        text = format!("{text} · {b} bpm");
    }
    if let Some(b) = sc.beats {
        text = format!("{text} · {}/{}", b, sc.unit);
    }
    let g = widgets::elided(ui, &text, r.width() - 40.0, t::TEXT);
    p.galley(
        pos2(r.min.x + 10.0, r.center().y - g.size().y / 2.0),
        g,
        t::TEXT,
    );
    if go_resp.hovered() {
        p.rect_filled(go, 4.0, Color32::from_white_alpha(20));
    }
    if queued_lit {
        p.rect_filled(go, 4.0, t::SES_PLAY.gamma_multiply(0.18));
    }
    let fg = if playing || queued_lit {
        t::SES_PLAY
    } else {
        t::TEXT
    };
    triangle(p, go.center(), 4.5, fg);
    if let Some(Editing::Scene { index, .. }) = &s.editing {
        if *index == row {
            edit_field(
                s,
                ui,
                r.shrink2(vec2(6.0, 4.0)).with_max_x(r.max.x - 30.0),
                cx,
                m,
            );
        }
    }
}

/// The name being typed (a scene's or a clip's), over its cell: Enter or a click away keeps
/// it, Escape lets it go.
fn edit_field(s: &mut Session, ui: &mut Ui, r: Rect, cx: &mut Cx<'_>, m: &Model) {
    let Some(ed) = s.editing.as_mut() else {
        return;
    };
    let text = match ed {
        Editing::Scene { text, .. } | Editing::Clip { text, .. } => text,
    };
    let mut child = ui.new_child(UiBuilder::new().max_rect(r));
    let resp = child.add(
        egui::TextEdit::singleline(text)
            .desired_width(r.width())
            .font(t::small()),
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Name"));
    if std::mem::take(&mut s.focus_edit) {
        resp.request_focus();
    }
    let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    let done = if escape {
        Some(false)
    } else if resp.lost_focus() || (enter && resp.has_focus()) {
        Some(true)
    } else {
        None
    };
    let Some(keep) = done else { return };
    let ed = s.editing.take().expect("editing");
    if !keep {
        return;
    }
    match ed {
        Editing::Scene { index, text } => {
            if let Some(sc) = m.scenes.get(index) {
                if text.trim() != sc.name {
                    cx.apply(
                        "Rename scene",
                        super::obj(&[
                            ("cmd", "renameScene".into()),
                            ("id", sc.id.as_str().into()),
                            ("name", text.as_str().into()),
                        ]),
                    );
                }
            }
        }
        Editing::Clip { lane, scene, text } => s.rename_clip(cx, m, lane, scene, &text),
    }
}

/// Runs a menu's picked item.
fn picked(s: &mut Session, cx: &mut Cx<'_>, m: &Model, target: Target, id: &'static str) {
    match target {
        Target::RecLen => s.rec.picked(id),
        Target::Quant => {
            cx.apply(
                "Global quantisation",
                super::obj(&[("cmd", "setSessionQuant".into()), ("quant", id.into())]),
            );
        }
        Target::Slot(lane, row) => match id {
            "launch" => {
                if let Some(id) = m.scenes.get(row).map(|x| x.id.clone()) {
                    s.launch_slot(cx, m, lane, &id);
                }
            }
            "stop" => s.stop_track(cx, m, lane),
            "rename" => {
                if let Some(x) = m.slot(lane, row) {
                    s.editing = Some(Editing::Clip {
                        lane,
                        scene: row,
                        text: x.name.clone(),
                    });
                    s.focus_edit = true;
                }
            }
            "edit" => s.edit_clip(cx, m, lane, row),
            "duplicate" => s.duplicate_slot(cx, m, lane, row),
            "copy" => {
                s.clipboard = m.scenes.get(row).map(|x| (lane, x.id.clone()));
                cx.status("Copied the clip");
            }
            "paste" => {
                if let Some((from, id)) = s.clipboard.clone() {
                    s.copy_slot(cx, m, (from, &id), (lane, row), false);
                }
            }
            "new" => s.new_clip(cx, m, lane, row),
            "delete" => s.clear_slot(cx, m, lane, row),
            _ => {}
        },
        Target::Scene(row) => match id {
            "launch-scene" => s.launch_scene(cx, m, row, None),
            "rename-scene" => s.rename_scene(m, row),
            "insert-scene" => {
                s.sel.scene = row;
                s.insert_scene(cx);
            }
            "duplicate-scene" => s.duplicate_scene(cx, m, row),
            "delete-scene" => s.delete_scene(cx, m, row),
            _ => {}
        },
        Target::Field(key) => props::picked(s, cx, m, key, id),
    }
}
