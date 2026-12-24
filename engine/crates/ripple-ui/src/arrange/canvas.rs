//! Drawing the arrangement and reading the pointer over it.
//!
//! Laid out as the page: the heads' column (`HEAD_W`) at the left, under its corner; the ruler
//! (`RULER_H`: the loop strip, the bar numbers, the sections strip) across the top; the lanes
//! under it; thin scroll bars at the right and bottom. Every part a person can act on is a
//! widget with an AccessKit name.

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Modifiers, Rect, Response, Role, Sense,
    Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
};
use ripple_song::json::Value;
use ripple_song::time::loop_of;
use ripple_song::Song;

use super::clips::{self, ClipFrame, ClipPainter, ClipView, TakeFrame};
use super::envelope::{self, Lane};
use super::head::{self, HeadCtx};
use super::layout::TimeView;
use super::menus::{self, LoopState, MenuKind};
use super::returns;
use super::select::{Pick, TimeSel};
use super::{edit, num, obj, sections_of, Action, Arrange, Drag, Editing, LoopDrag};
use crate::app::View;
use crate::automation::{self, env::Band, LanePaint};
use crate::bridge::{Transport, RATE};
use crate::mirror::{Mirror, TrackRow};
use crate::tokens as t;

/// A head's buttons (mute, solo, arm).
const BTN: Vec2 = vec2(20.0, 16.0);
/// The band at a head's foot that drags its height.
const GRIP: f32 = 4.0;
/// The tallest a track is drawn.
const TRACK_H_MAX: f32 = 320.0;

/// Tells AccessKit whether a widget is the selected one.
fn mark_selected(resp: &Response, selected: bool) {
    resp.ctx
        .accesskit_node_builder(resp.id, |b| b.set_selected(selected));
}

/// The modifiers held for this frame's click: the release's own (a click's modifiers travel with
/// it), else those held now.
pub(super) fn click_modifiers(ui: &Ui) -> Modifiers {
    ui.input(|i| {
        i.events
            .iter()
            .rev()
            .find_map(|e| match e {
                egui::Event::PointerButton {
                    pressed: false,
                    modifiers,
                    ..
                } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or(i.modifiers)
    })
}

fn info(resp: &Response, role: Role, label: &str, value: Option<String>) {
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(role, true, label);
        i.current_text_value = value.clone();
        i
    });
}

/// The arrangement in `ui`'s whole space. `enabled`: a dialog is not over it.
pub fn show(
    ui: &mut Ui,
    view: &mut View,
    mirror: &mut Mirror,
    painter: &mut dyn ClipPainter,
    tr: Transport,
    enabled: bool,
) -> Vec<Action> {
    let mut out = Vec::new();
    let a = &mut view.arrange;
    a.select_made = false;
    a.playhead = tr.position / RATE;
    a.refresh(mirror);
    let version = mirror.version;
    let (tracks, song) = mirror.view();
    let n = tracks.len();

    // The focused track is always among the selected ones.
    a.sel.fit(n);
    if n > 0 {
        view.selected = view.selected.min(n - 1);
        if !a.sel.lanes.contains(&view.selected) {
            a.sel.lanes.clear();
            a.sel.lanes.insert(view.selected);
            a.sel.anchor = view.selected;
        }
    }
    a.armed.retain(|l| *l < n);
    let default_h = view.track_h.clamp(t::TRACK_H_MIN, TRACK_H_MAX);
    a.takes.refresh(song, version);
    {
        let heights = &a.heights;
        let takes = &a.takes;
        a.rows.rebuild_with_takes(
            tracks,
            |l| {
                heights
                    .get(&l)
                    .copied()
                    .unwrap_or(default_h)
                    .clamp(t::TRACK_H_MIN, TRACK_H_MAX)
            },
            |l| takes.height(l),
        );
    }

    // A gesture whose widget went away (scrolled off, a dialog over it) ends with the button.
    if ui.input(|i| !i.pointer.any_down() && !i.pointer.any_released()) {
        a.drag = None;
    }

    // ---- Layout ----
    // The return tracks and the master at the foot (hidden: a foot that shows them again).
    let all = ui.max_rect();
    if a.ret_rows.as_ref().is_none_or(|r| r.0 != version) {
        a.ret_rows = Some((version, returns::rows_of(song)));
    }
    let ret_rows = a.ret_rows.as_ref().map(|r| r.1.clone()).unwrap_or_default();
    let ret_hidden = ripple_song::cmd::view::returns_hidden(song.room()) && ret_rows.len() > 1;
    let strip_h = returns::height(a, ret_rows.len(), ret_hidden, all.height() * 0.4);
    let full = Rect::from_min_max(all.min, pos2(all.max.x, all.max.y - strip_h));
    let strip = Rect::from_min_max(pos2(all.min.x, full.max.y), all.max);
    let left = full.min.x;
    let head_r = left + t::HEAD_W.min(full.width() * 0.5);
    let right = full.max.x - t::SCROLLBAR;
    let ruler = Rect::from_min_max(
        pos2(head_r, full.min.y),
        pos2(right, full.min.y + t::RULER_H),
    );
    // The tempo lane, when it shows, between the ruler and the tracks.
    let tempo_band = Rect::from_min_max(
        pos2(head_r, ruler.max.y),
        pos2(right, ruler.max.y + super::tempo::height(a)),
    );
    let lanes = Rect::from_min_max(
        pos2(head_r, tempo_band.max.y),
        pos2(
            right,
            (full.max.y - t::SCROLLBAR).max(tempo_band.max.y + 1.0),
        ),
    );
    let heads = Rect::from_min_max(pos2(left, lanes.min.y), pos2(head_r, lanes.max.y));
    let corner = Rect::from_min_max(full.min, pos2(head_r, tempo_band.max.y));
    a.width = lanes.width();
    a.height = lanes.height();
    a.lanes = lanes;
    // A press on the tracks (their heads or lanes) leaves a return's or the master's row: the
    // device panel shows the track's chain again.
    if enabled
        && ui.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .press_origin()
                    .is_some_and(|o| heads.contains(o) || lanes.contains(o))
        })
    {
        a.row = None;
        a.tempo.sel = None;
    }
    let w = lanes.width() as f64;

    // ---- Vertical scroll: a scroll asked for, the focused track revealed ----
    let total = a.rows.total();
    let max_y = (total - lanes.height() + 24.0).max(0.0);
    if let Some(y) = view.scroll_to.take() {
        view.scroll_y = y;
    }
    if std::mem::take(&mut view.reveal_selected) {
        if let Some(r) = a.rows.row(view.selected) {
            let (top, bottom) = a.rows.span(r);
            if top < view.scroll_y {
                view.scroll_y = top;
            } else if bottom > view.scroll_y + lanes.height() {
                view.scroll_y = bottom - lanes.height();
            }
        }
    }

    // ---- Following the playhead ----
    if tr.playing && !a.was_playing {
        a.follow_paused = false;
    }
    a.was_playing = tr.playing;
    if tr.playing && a.follow && !a.follow_paused && a.drag.is_none() {
        a.time.follow(tr.position / RATE, w);
    }

    // ---- Wheel, trackpad, pinch ----
    let hover = ui.input(|i| i.pointer.hover_pos());
    if enabled {
        if let Some(p) = hover.filter(|p| full.contains(*p)) {
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            if zoom != 1.0 && p.x >= head_r {
                a.time.zoom(zoom as f64, (p.x - lanes.min.x) as f64);
            }
            if scroll.x != 0.0 && p.x >= head_r {
                a.time.scroll_by(-scroll.x as f64);
                if tr.playing {
                    a.follow_paused = true;
                }
            }
            if scroll.y != 0.0 && p.y >= lanes.min.y {
                view.scroll_y -= scroll.y;
            }
        }
    }
    view.scroll_y = view.scroll_y.clamp(0.0, max_y);
    let scroll_y = view.scroll_y;

    // ---- Keys only the canvas has: Shift+Up/Down extend the track selection ----
    if enabled && !a.typing() {
        let (up, down) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::SHIFT, Key::ArrowUp),
                i.consume_key(Modifiers::SHIFT, Key::ArrowDown),
            )
        });
        if let Some(r) = a.rows.row(view.selected).filter(|_| up || down) {
            let next = if up {
                r.saturating_sub(1)
            } else {
                (r + 1).min(a.rows.len() - 1)
            };
            let lane = a.rows.lanes[next];
            let shown = a.rows.lanes.clone();
            a.sel.lanes.clear();
            let anchor = a.sel.anchor;
            a.sel.pick(lane, Pick::Run, &shown);
            a.sel.anchor = anchor;
            view.selected = lane;
            view.reveal_selected = true;
            a.row = None;
        }
    }

    let free = ui.input(|i| i.modifiers.alt);
    // ---- The lanes: a click moves the playhead and picks the track, a drag selects time ----
    let lanes_resp = ui.interact(lanes, Id::unique("arrange-lanes"), Sense::click_and_drag());
    info(
        &lanes_resp,
        Role::Canvas,
        "Arrangement",
        Some(describe_sel(a, song)),
    );
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let time_at = |a: &Arrange, x: f32| a.time.time((x - lanes.min.x) as f64);
    // Automation mode: where a press edits a lane's envelope (below a clip's header band, or on
    // the envelope's points and line inside it: app.js autoLane).
    let time_now = a.time;
    let xs_now = move |t: f64| lanes.min.x + time_now.x(t) as f32;
    let band_of = |a: &Arrange, lane: usize| {
        let r = a.rows.row(lane)?;
        let (top, bottom) = a.rows.span(r);
        Some(Band::of_row(
            lanes.min.y + top - scroll_y,
            lanes.min.y + bottom - scroll_y,
        ))
    };
    let env_at = |a: &mut Arrange, p: egui::Pos2| {
        if !a.auto.on || !lanes.contains(p) {
            return None;
        }
        let r = a.rows.at(p.y - lanes.min.y + scroll_y)?;
        let lane = a.rows.lanes[r];
        let top = lanes.min.y + a.rows.span(r).0 - scroll_y;
        let band = band_of(a, lane)?;
        let key = a.auto.key(lane).to_string();
        let pts = a.auto.points(song, version, lane, &key);
        let on = p.y - top >= automation::CLIP_BAND
            || automation::env::grab(&pts, &band, &key, xs_now, p.x, p.y).is_some();
        on.then_some((lane, key, band, pts))
    };
    if enabled && a.auto.on && a.auto.drag.is_none() {
        a.auto.hot = hover.and_then(|p| {
            let (lane, key, band, pts) = env_at(a, p)?;
            match automation::env::grab(&pts, &band, &key, xs_now, p.x, p.y)? {
                automation::env::Grab::Point(i) => Some((lane, i)),
                _ => None,
            }
        });
    }
    let (shift_now, now) = ui.input(|i| (i.modifiers.shift, i.time));
    // Automation mode: envelope editing wins on the lane (a press there is the envelope's
    // gesture, not a clip's); a clip is still moved by its header band.
    if enabled && lanes_resp.hovered() && ui.input(|i| i.pointer.primary_pressed()) {
        a.env_press = ui
            .input(|i| i.pointer.press_origin())
            .is_some_and(|p| env_at(a, p).is_some());
    }
    let env_gesture = a.env_press || a.drag == Some(Drag::Envelope);
    if enabled && env_gesture {
        if lanes_resp.drag_started() {
            if let Some((p, (lane, key, band, pts))) = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| Some((p, env_at(a, p)?)))
            {
                a.pick(&mut view.selected, lane, Pick::Only);
                let t = a.env_time(time_at(a, p.x), free);
                let l = Lane {
                    lane,
                    key: &key,
                    band,
                    points: &pts,
                };
                envelope::press(a, &l, &xs_now, p, t, free);
            }
        }
        if lanes_resp.dragged() && a.drag == Some(Drag::Envelope) {
            let band = a.auto.drag.as_ref().and_then(|d| band_of(a, d.lane));
            if let (Some(band), Some(p)) = (band, pointer) {
                let t = a.env_time(time_at(a, p.x), free);
                envelope::drag_to(a, &band, t, p.y, shift_now);
            }
        }
        if lanes_resp.drag_stopped() && a.drag == Some(Drag::Envelope) {
            envelope::release(a, &mut out);
        }
        if lanes_resp.clicked() || lanes_resp.double_clicked() {
            if let Some((p, (lane, key, band, pts))) = lanes_resp
                .interact_pointer_pos()
                .and_then(|p| Some((p, env_at(a, p)?)))
            {
                let l = Lane {
                    lane,
                    key: &key,
                    band,
                    points: &pts,
                };
                if lanes_resp.double_clicked() {
                    envelope::double_click(a, &l, &xs_now, p, now, &mut out);
                } else {
                    a.pick(&mut view.selected, lane, Pick::Only);
                    a.sel.time = None;
                    let t = a.env_time(time_at(a, p.x), free);
                    envelope::click(a, &l, &xs_now, p, t, free, now, &mut out);
                }
            }
        }
    }
    let geo = edit::Geo { lanes, scroll_y };
    // N7b: clips being moved, for Lock Envelopes off (their automation goes with them).
    let moving = match &a.drag {
        Some(Drag::Move { m, dt, dl }) if !a.auto.lock => Some((
            m.clips
                .iter()
                .map(|c| automation::shapes::Moved {
                    lane: c.lane,
                    at: c.at,
                    len: c.len,
                })
                .collect::<Vec<_>>(),
            *dt,
            *dl,
            m.copy,
        )),
        _ => None,
    };
    let out_before = out.len();
    // ---- Take lanes (N7b comping): a drag selects a range of a take, a click the comp's
    // stretch under it (app.js startTakeSel) ----
    let take_at = |a: &Arrange, p: egui::Pos2| {
        if !lanes.contains(p) {
            return None;
        }
        let (r, dy) = a.rows.take_at(p.y - lanes.min.y + scroll_y)?;
        Some((a.rows.lanes[r], (dy / t::TAKE_H) as usize))
    };
    if enabled && !env_gesture && lanes_resp.hovered() && ui.input(|i| i.pointer.primary_pressed())
    {
        a.takes.press = ui
            .input(|i| i.pointer.press_origin())
            .is_some_and(|p| take_at(a, p).is_some());
    }
    let take_gesture = enabled && !env_gesture && a.takes.press;
    if take_gesture {
        let start = lanes_resp.drag_started() || lanes_resp.clicked();
        if start {
            if let Some((p, (lane, k))) = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| Some((p, take_at(a, p)?)))
            {
                a.pick(&mut view.selected, lane, Pick::Only);
                a.sel.clear();
                let t0 = time_at(a, p.x);
                let snapped = a.snap(t0, free);
                if a.takes.press(lane, k, t0, snapped).is_some() && lanes_resp.clicked() {
                    a.takes.click(t0);
                }
            }
        }
        if lanes_resp.dragged() && !lanes_resp.clicked() {
            if let Some(p) = lanes_resp.interact_pointer_pos() {
                let tt = a.snap(time_at(a, p.x), free);
                a.takes.drag_to(tt);
            }
        }
        if lanes_resp.drag_stopped() {
            a.takes.drag_end();
        }
        if lanes_resp.drag_stopped() || lanes_resp.clicked() {
            a.takes.press = false;
        }
    }
    if enabled && !env_gesture && !take_gesture {
        if lanes_resp.drag_started() || lanes_resp.clicked() {
            a.takes.sel = None;
        }
        edit::pointer(
            ui,
            a,
            &mut view.selected,
            &lanes_resp,
            geo,
            n,
            free,
            &mut out,
        );
        if lanes_resp.drag_stopped() || lanes_resp.clicked() {
            a.env_press = false;
        }
    }
    if let Some((moves, dt, dl, copy)) = moving.filter(|_| a.drag.is_none()) {
        let n_tracks = tracks.len();
        let env_of = |lane: usize| -> Option<Vec<(String, Vec<automation::env::Point>)>> {
            if lane >= n_tracks {
                return None;
            }
            let mut au = automation::Auto::default();
            let saved = au.saved(song, version, lane);
            Some(
                automation::automated_keys(saved)
                    .into_iter()
                    .map(|k| {
                        let p = automation::envelope(saved, &k);
                        (k, p)
                    })
                    .collect(),
            )
        };
        let sets = automation::shapes::moved_automation(&env_of, &moves, dt, dl, copy);
        if !sets.is_empty() {
            if let Some(Action::Apply(cmd)) = out.get_mut(out_before..).and_then(|o| o.last_mut()) {
                let label = cmd
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("Move clips")
                    .to_string();
                let mut cmds = match cmd.get("cmd").and_then(Value::as_str) {
                    Some("batch") => cmd
                        .get("cmds")
                        .and_then(Value::as_arr)
                        .cloned()
                        .unwrap_or_default(),
                    _ => vec![cmd.clone()],
                };
                cmds.extend(
                    sets.iter()
                        .map(|(l, k, p)| automation::set_command(*l, k, p, &label)),
                );
                *cmd = obj(&[
                    ("cmd", "batch".into()),
                    ("cmds", Value::Arr(cmds)),
                    ("label", label.as_str().into()),
                ]);
            }
        }
    }

    // ---- Drawing the lanes ----
    let p = ui.painter_at(lanes);
    p.rect_filled(lanes, CornerRadius::ZERO, t::BG);
    let vis = a.rows.visible(scroll_y, scroll_y + lanes.height());
    let row_rect = |a: &Arrange, r: usize| {
        let (top, bottom) = a.rows.span(r);
        Rect::from_min_max(
            pos2(lanes.min.x, lanes.min.y + top - scroll_y),
            pos2(lanes.max.x, lanes.min.y + bottom - scroll_y),
        )
    };
    for r in vis.clone() {
        let lane = a.rows.lanes[r];
        let tr_ = &tracks[lane];
        let rr = row_rect(a, r);
        let fill = if a.sel.lanes.contains(&lane) {
            t::LANE_SEL
        } else if tr_.group {
            t::LANE_GROUP
        } else if r % 2 == 0 {
            t::LANE
        } else {
            t::LANE_ALT
        };
        p.rect_filled(rr, CornerRadius::ZERO, fill);
        if a.armed.contains(&lane) {
            p.rect_filled(rr, CornerRadius::ZERO, t::ARMED_LANE);
        }
        p.hline(rr.x_range(), rr.max.y - 0.5, Stroke::new(1.0, t::LANE_SEP));
    }
    // The take lanes' ground under their tracks.
    for r in vis.clone() {
        let n = (a.rows.takes_h(r) / t::TAKE_H).round() as usize;
        if n > 0 {
            let (own, end) = (a.rows.span(r).1, a.rows.full(r).1);
            let area = Rect::from_min_max(
                pos2(lanes.min.x, lanes.min.y + own - scroll_y),
                pos2(lanes.max.x, lanes.min.y + end - scroll_y),
            );
            super::takes::paint_ground(&p, area, n);
        }
    }
    let rows_bottom = (lanes.min.y + a.rows.total() - scroll_y).min(lanes.max.y);
    let (t0, t1) = (a.time.time(0.0), a.time.time(w));
    // The grid.
    let meter = a.meter.clone().expect("refreshed");
    let mut lines = std::mem::take(&mut a.lines);
    meter.lines_into(t0, t1, a.time.pps, a.grid_px, &mut lines);
    for l in &lines {
        let x = lanes.min.x + a.time.x(l.t) as f32;
        p.vline(
            x.round() + 0.5,
            lanes.min.y..=rows_bottom,
            Stroke::new(1.0, if l.bar { t::GRID_BAR } else { t::GRID_BEAT }),
        );
    }
    // The loop's span.
    let room = song.room();
    let lp = room.as_obj().map(loop_of).unwrap_or_default();
    let (ls, le, lon) = match &a.drag {
        Some(Drag::Loop { start, end, .. }) => (*start, *end, true),
        _ => (
            num(lp.get("start")),
            num(lp.get("end")),
            ripple_song::js::truthy(lp.get("on")),
        ),
    };
    let time = a.time;
    let xs = |t: f64| lanes.min.x + time.x(t) as f32;
    if lon && le > ls {
        p.rect_filled(
            Rect::from_x_y_ranges(xs(ls)..=xs(le), lanes.min.y..=rows_bottom),
            CornerRadius::ZERO,
            t::LOOP_LANE,
        );
    }
    // The time selection over its tracks.
    if let Some(s) = a.sel.time.filter(TimeSel::is_range) {
        for r in vis.clone() {
            if s.covers(a.rows.lanes[r]) {
                let rr = row_rect(a, r);
                p.rect_filled(
                    Rect::from_x_y_ranges(
                        xs(s.start)..=xs(s.end).max(xs(s.start) + 1.0),
                        rr.y_range(),
                    ),
                    CornerRadius::ZERO,
                    t::RANGE,
                );
            }
        }
    }
    // The clips: each row's, and on a folded group's row its hidden tracks' too.
    let index = a.index.as_ref().expect("refreshed");
    painter.begin(ui.ctx(), song, version);
    for r in vis.clone() {
        let lane = a.rows.lanes[r];
        let rr = row_rect(a, r);
        let area = rr.intersect(lanes);
        if area.height() <= 0.0 {
            continue;
        }
        let rp = p.with_clip_rect(area);
        let mut l = lane;
        loop {
            let folded = l != lane;
            let tr_ = &tracks[l];
            for e in index.in_window(l, t0, t1) {
                let k = match edit::shown(&a.drag, e) {
                    edit::Shown::Hidden => continue,
                    edit::Shown::Shaped(k) => k,
                    edit::Shown::Normal => edit::Shape::of(e),
                };
                let rect = Rect::from_min_max(
                    pos2(xs(k.at), rr.min.y),
                    pos2(xs(k.at + k.len), rr.max.y - 1.0),
                );
                let cv = ClipView {
                    id: &e.id,
                    kind: e.kind,
                    lane: l,
                    at: k.at,
                    len: k.len,
                    offset: k.offset,
                    name: &e.name,
                    color: tr_.color,
                    muted: tr_.mute,
                    frozen: tr_.frozen,
                    folded,
                    selected: !folded && a.sel.clips.contains(&e.id),
                    fade_in: k.fade_in,
                    fade_out: k.fade_out,
                    source: clips::source(song, e.src),
                };
                let frame = ClipFrame {
                    rect,
                    clip: area,
                    pps: a.time.pps,
                    song,
                };
                painter.paint(&rp, &cv, &frame);
            }
            l += 1;
            if !(tracks[lane].folded
                && l < n
                && tracks[l].hidden
                && a.rows.row_of.get(l) == Some(&r))
            {
                break;
            }
        }
    }
    // The takes on their lanes (dim, the comp's parts bright), the range selected.
    for r in vis.clone() {
        let lane = a.rows.lanes[r];
        let n = (a.rows.takes_h(r) / t::TAKE_H).round() as usize;
        if n == 0 {
            continue;
        }
        let top = lanes.min.y + a.rows.span(r).1 - scroll_y;
        let take_rows: Vec<Rect> = (0..n)
            .map(|k| {
                let y = top + k as f32 * t::TAKE_H;
                Rect::from_min_max(pos2(lanes.min.x, y), pos2(lanes.max.x, y + t::TAKE_H))
            })
            .collect();
        let area = Rect::from_min_max(take_rows[0].min, take_rows[n - 1].max).intersect(lanes);
        if area.height() <= 0.0 {
            continue;
        }
        let rp = p.with_clip_rect(area);
        let tr_ = &tracks[lane];
        let groups: Vec<_> = a.takes.of_lane(lane).cloned().collect();
        painter.paint_takes(
            &rp,
            &groups,
            &take_rows,
            TakeFrame {
                left: lanes.min.x,
                scroll_x: a.time.scroll_x,
                pps: a.time.pps,
                color: tr_.color,
                audible: !tr_.mute && !tr_.resting,
            },
        );
        if let Some(s) = a
            .takes
            .sel
            .as_ref()
            .filter(|s| s.lane == lane && s.take < n)
        {
            super::takes::paint_sel(&rp, top, xs(s.from), xs(s.to), s.take);
        }
    }
    // The clips being moved, where they'd land; the box or crossfade being dragged.
    edit::paint_moving(a, &p, painter, tracks, song, geo, vis.clone(), (t0, t1));
    edit::paint_overlay(a, &p, geo, ui.input(|i| i.pointer.interact_pos()));
    // The time selection's edges over the clips.
    if let Some(s) = a.sel.time {
        for r in vis.clone() {
            if s.covers(a.rows.lanes[r]) {
                let rr = row_rect(a, r);
                for x in [xs(s.start), xs(s.end)] {
                    p.vline(
                        x,
                        rr.y_range(),
                        Stroke::new(1.0, t::TEXT.gamma_multiply(0.6)),
                    );
                }
            }
        }
    }

    // ---- Automation mode: the clips step back, each lane's envelope over them ----
    if a.auto.on {
        let playhead = tr.position / RATE;
        for r in vis.clone() {
            let lane = a.rows.lanes[r];
            let rr = row_rect(a, r);
            let area = rr.intersect(lanes);
            if area.height() <= 0.0 {
                continue;
            }
            automation::shade(&p, area);
            let key = a.auto.key(lane).to_string();
            let stored = a.auto.points(song, version, lane, &key);
            let dragged = a
                .auto
                .drag
                .as_ref()
                .filter(|d| d.lane == lane && d.key == key)
                .cloned();
            let points: &[automation::env::Point] = match &dragged {
                Some(d) => &d.points,
                None => &stored,
            };
            let hot = match dragged.as_ref().map(|d| d.how) {
                Some(automation::DragHow::Point(i)) => Some(i),
                Some(_) => None,
                None => a.auto.hot.filter(|h| h.0 == lane).map(|h| h.1),
            };
            let saved = a.auto.saved(song, version, lane);
            let tr_ = &tracks[lane];
            let lp = LanePaint {
                key: &key,
                band: Band::of_row(rr.min.y, rr.max.y),
                points,
                static_value: automation::static_value(saved, &key, tr_.gain, tr_.pan),
                overridden: a.auto.overridden(lane, &key),
                hot,
                name: &automation::auto_name(saved, &key),
                playhead,
            };
            automation::paint_lane(
                &p.with_clip_rect(area),
                rr,
                xs,
                |x| time.time((x - lanes.min.x) as f64),
                &lp,
            );
            if let Some(f) = a
                .auto
                .focus
                .as_ref()
                .filter(|f| f.lane == lane && f.key == key)
            {
                automation::paint_focus(&p.with_clip_rect(area), rr, xs, &lp.band, f, points);
            }
        }
    }

    // ---- The ruler ----
    ruler_ui(
        ui,
        a,
        &meter,
        &lines,
        song,
        ruler,
        lanes,
        (ls, le, lon),
        enabled,
        free,
        &mut out,
    );
    a.lines = lines;
    if a.tempo.shown && tempo_band.height() > 0.0 {
        super::tempo::show(ui, a, song, tempo_band, enabled, free, &mut out);
    }

    // ---- The playhead, over lanes and ruler ----
    let px = xs(tr.position / RATE);
    if (lanes.min.x..=lanes.max.x).contains(&px) {
        let pp = ui.painter_at(Rect::from_min_max(ruler.min, lanes.max));
        pp.vline(
            px,
            ruler.min.y + t::LOOP_H..=rows_bottom.max(lanes.min.y),
            Stroke::new(1.0, t::ACCENT),
        );
        pp.add(Shape::convex_polygon(
            vec![
                pos2(px - 5.0, ruler.min.y + t::LOOP_H),
                pos2(px + 5.0, ruler.min.y + t::LOOP_H),
                pos2(px, ruler.min.y + t::LOOP_H + 6.0),
            ],
            t::ACCENT,
            Stroke::NONE,
        ));
    }

    // ---- The heads ----
    let hctx = HeadCtx {
        song,
        version,
        playhead: tr.position / RATE,
        recording: tr.recording,
        enabled,
        returns: ret_rows.len().saturating_sub(1),
    };
    // A click on the heads' empty space lets the clips and time selected go.
    let bg = ui.interact(heads, Id::unique("arrange-heads"), Sense::click());
    if enabled && bg.clicked() {
        a.sel.clear();
    }
    let hp = ui.painter_at(heads);
    hp.rect_filled(heads, CornerRadius::ZERO, t::PANEL);
    for r in vis {
        let lane = a.rows.lanes[r];
        let (top, bottom) = a.rows.span(r);
        let rr = Rect::from_min_max(
            pos2(heads.min.x, heads.min.y + top - scroll_y),
            pos2(heads.max.x, heads.min.y + bottom - scroll_y),
        );
        head_ui(
            ui,
            a,
            &mut view.selected,
            &tracks[lane],
            rr,
            heads,
            &hctx,
            &mut out,
        );
        // Its take lanes: a name each; a click selects that whole take (Enter puts it in
        // the comp: app.js take-heads).
        let names = if a.rows.takes_h(r) > 0.0 {
            a.takes.names(lane)
        } else {
            Vec::new()
        };
        for (k, name) in names.iter().enumerate() {
            let y = heads.min.y + bottom - scroll_y + k as f32 * t::TAKE_H;
            let th = Rect::from_min_max(pos2(heads.min.x, y), pos2(heads.max.x, y + t::TAKE_H));
            if !th.intersects(heads) {
                continue;
            }
            let resp = ui.interact(
                th.intersect(heads),
                Id::unique(("take-head", lane, k)),
                Sense::click(),
            );
            let on = a
                .takes
                .sel
                .as_ref()
                .is_some_and(|s| s.lane == lane && s.take == k);
            info(&resp, Role::Button, &format!("{name}, take lane"), None);
            let hpp = hp.with_clip_rect(th.intersect(heads));
            hpp.rect_filled(
                th,
                CornerRadius::ZERO,
                if k % 2 == 1 {
                    t::TAKE_LANE_ALT
                } else {
                    t::TAKE_LANE
                },
            );
            hpp.hline(th.x_range(), th.max.y - 0.5, Stroke::new(1.0, t::LANE_SEP));
            hpp.text(
                pos2(th.min.x + 28.0, th.center().y),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(11.0),
                if on { t::TEXT } else { t::MUTED },
            );
            if enabled && resp.clicked() {
                a.pick(&mut view.selected, lane, Pick::Only);
                a.sel.clear();
                a.takes.pick_take(lane, k);
            }
            resp.on_hover_text(
                "Click to select this take; Enter puts it in the comp, Up and Down pick another",
            );
        }
    }
    hp.vline(
        heads.max.x - 0.5,
        heads.y_range(),
        Stroke::new(1.0, t::LINE),
    );
    track_drag_ui(ui, a, heads, lanes, scroll_y, tracks.len(), &mut out);

    // ---- The return tracks and the master ----
    if strip.height() > 0.0 {
        returns::show(ui, a, &ret_rows, ret_hidden, strip, head_r, &hctx, &mut out);
    }

    // ---- The corner: Follow ----
    corner_ui(ui, a, corner);

    // ---- Scroll bars ----
    scrollbars(ui, a, &mut view.scroll_y, lanes, full, enabled);

    // ---- Names being typed, the colour menu ----
    editing_ui(ui, a, song, tracks, lanes, heads, scroll_y, &mut out);
    colours_ui(ui, a, heads, scroll_y, &mut out);
    head::picker_ui(ui, a, &hctx);
    head::input_menu_ui(ui, a, tracks, &mut out);

    // ---- Ripple's own right-click menu ----
    if let Some(mut m) = a.menu.take() {
        match menus::show(ui.ctx(), &mut m) {
            menus::Answer::Open => a.menu = Some(m),
            menus::Answer::Closed => {}
            menus::Answer::Picked(id) => out.extend(menus::act(a, m.kind, id, song)),
        }
    }
    out
}

/// The Arrangement canvas's value for AccessKit: the time selection, if any.
fn describe_sel(a: &Arrange, _song: &Song) -> String {
    match (a.sel.time, &a.meter) {
        (Some(s), Some(m)) if s.is_range() => format!(
            "time {} to {}, tracks {} to {}",
            m.position(s.start),
            m.position(s.end),
            s.first + 1,
            s.last + 1
        ),
        _ => "no time selection".into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn ruler_ui(
    ui: &mut Ui,
    a: &mut Arrange,
    meter: &super::grid::Meter,
    lines: &[super::grid::Line],
    song: &Song,
    ruler: Rect,
    lanes: Rect,
    (ls, le, lon): (f64, f64, bool),
    enabled: bool,
    free: bool,
    out: &mut Vec<Action>,
) {
    let x0 = lanes.min.x;
    let xs = |a: &Arrange, t: f64| x0 + a.time.x(t) as f32;
    let time_at = |a: &Arrange, x: f32| a.time.time((x - x0) as f64);
    let strip = Rect::from_min_max(ruler.min, pos2(ruler.max.x, ruler.min.y + t::LOOP_H));
    let bars = Rect::from_min_max(
        pos2(ruler.min.x, strip.max.y),
        pos2(ruler.max.x, ruler.min.y + t::SECTION_Y),
    );
    let secs_r = Rect::from_min_max(pos2(ruler.min.x, bars.max.y), ruler.max);
    // The brace shows (and takes presses) when the loop is on or a punch locator is; off and
    // unused, the strip is the ruler's (a click moves the playhead, a drag sets a loop).
    let loop_state = LoopState::of_room(song.room());
    let shown = matches!(a.drag, Some(Drag::Loop { .. })) || menus::loop_shown(&loop_state);

    // The loop strip: drag a new brace, its body to move it, an end to resize; click it to
    // switch it on or off; right-click: the loop's menu.
    let lr = ui.interact(strip, Id::unique("arrange-loop"), Sense::click_and_drag());
    info(
        &lr,
        Role::Button,
        "Loop brace",
        Some(if le > ls {
            format!(
                "{} to {}, {}",
                meter.position(ls),
                meter.position(le),
                if lon { "on" } else { "off" }
            )
        } else {
            "none".into()
        }),
    );
    if enabled {
        if lr.drag_started() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                let (bx0, bx1) = (xs(a, ls), xs(a, le));
                let t = time_at(a, p.x);
                let how = if !shown {
                    LoopDrag::New(a.snap(t, free))
                } else if le > ls && (p.x - bx0).abs() <= 5.0 {
                    LoopDrag::Start
                } else if le > ls && (p.x - bx1).abs() <= 5.0 {
                    LoopDrag::End
                } else if le > ls && p.x > bx0 && p.x < bx1 {
                    LoopDrag::Move(t - ls)
                } else {
                    LoopDrag::New(a.snap(t, free))
                };
                a.drag = Some(Drag::Loop {
                    how,
                    start: ls,
                    end: le,
                });
            }
        }
        if let (Some(Drag::Loop { how, .. }), Some(p), true) = (
            a.drag.clone(),
            ui.input(|i| i.pointer.interact_pos()),
            lr.dragged(),
        ) {
            let t = time_at(a, p.x);
            let (s, e) = match how {
                LoopDrag::New(at) => {
                    let b = a.snap(t, free);
                    (at.min(b), at.max(b))
                }
                LoopDrag::Move(grab) => {
                    let len = le - ls;
                    let s = a.snap(t - grab, free);
                    (s, s + len)
                }
                LoopDrag::Start => (a.snap(t, free).min(le), le),
                LoopDrag::End => (ls, a.snap(t, free).max(ls)),
            };
            a.drag = Some(Drag::Loop {
                how,
                start: s,
                end: e,
            });
        }
        if lr.drag_stopped() {
            if let Some(Drag::Loop { start, end, .. }) = a.drag.take() {
                if end > start {
                    out.push(Action::Apply(obj(&[
                        ("cmd", "setLoop".into()),
                        (
                            "changes",
                            obj(&[
                                ("start", Value::Num(start)),
                                ("end", Value::Num(end)),
                                ("on", Value::Bool(true)),
                            ]),
                        ),
                        ("label", "Set loop".into()),
                    ])));
                }
            }
        }
        if lr.clicked() {
            if let Some(p) = lr.interact_pointer_pos() {
                let t = time_at(a, p.x);
                if !shown {
                    out.push(Action::Seek(a.snap(t, free)));
                } else if le > ls && t >= ls && t <= le {
                    out.push(Action::Apply(obj(&[
                        ("cmd", "setLoop".into()),
                        ("changes", obj(&[("on", Value::Bool(!lon))])),
                        ("label", if lon { "Loop off" } else { "Loop on" }.into()),
                    ])));
                }
            }
        }
    }

    // The bar numbers: a click moves the playhead; a drag down zooms in round where it
    // started, sideways scrolls.
    let br = ui.interact(bars, Id::unique("arrange-ruler"), Sense::click_and_drag());
    info(
        &br,
        Role::Slider,
        "Ruler",
        Some(format!("{:.1} points a second", a.time.pps)),
    );
    if enabled {
        if br.drag_started() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                a.drag = Some(Drag::Ruler {
                    x: (p.x - x0) as f64,
                    view: a.time,
                });
            }
        }
        if let (Some(Drag::Ruler { x, view }), Some(p), Some(o), true) = (
            a.drag.clone(),
            ui.input(|i| i.pointer.interact_pos()),
            ui.input(|i| i.pointer.press_origin()),
            br.dragged(),
        ) {
            let d = p - o;
            let mut v: TimeView = view;
            v.zoom((d.y as f64 * 0.01).exp(), x);
            v.scroll_by(-d.x as f64);
            a.time = v;
        }
        if br.drag_stopped() {
            a.drag = None;
        }
        if br.clicked() {
            if let Some(p) = br.interact_pointer_pos() {
                out.push(Action::Seek(a.snap(time_at(a, p.x), free)));
            }
        }
        // Right-click on the loop bar or the bar numbers: the loop's menu.
        for r in [&lr, &br] {
            if r.secondary_clicked() {
                if let Some(p) = r.interact_pointer_pos() {
                    let at = a.snap(time_at(a, p.x), free);
                    let sel = edit::selection_span(a);
                    let items = menus::loop_items(at, a.playhead, &loop_state, sel);
                    menus::open(a, MenuKind::Loop { at }, items, p);
                }
            }
        }
    }

    // Sections: a band each from its mark to the next. Click one to go there, drag it to move
    // it, double-click to name it; double-click the empty strip to add one.
    let sections = sections_of(song.room());
    let sr = ui.interact(secs_r, Id::unique("arrange-sections"), Sense::click());
    info(
        &sr,
        Role::Group,
        "Sections",
        Some(format!("{} sections", sections.len())),
    );
    if enabled && sr.secondary_clicked() {
        if let Some(p) = sr.interact_pointer_pos() {
            let at = a.snap(time_at(a, p.x), free);
            menus::open(
                a,
                MenuKind::Marker {
                    at,
                    mark: None,
                    next: sections.first().map(|s| s.1),
                },
                menus::marker_items(None, None),
                p,
            );
        }
    }
    if enabled && sr.double_clicked() {
        if let Some(p) = sr.interact_pointer_pos() {
            let t = a.snap(time_at(a, p.x), free);
            a.name_next_section = true;
            out.push(Action::Apply(obj(&[
                ("cmd", "addSection".into()),
                ("t", Value::Num(t)),
                ("name", "Section".into()),
                ("label", "Add section".into()),
            ])));
        }
    }

    // Drawing.
    let p = ui.painter_at(ruler);
    p.rect_filled(ruler, CornerRadius::ZERO, t::RULER);
    p.hline(
        ruler.x_range(),
        ruler.max.y - 0.5,
        Stroke::new(1.0, t::RULER_LINE),
    );
    p.hline(
        ruler.x_range(),
        secs_r.min.y + 0.5,
        Stroke::new(1.0, t::RULER_LINE),
    );
    if le > ls && shown {
        p.rect_filled(
            Rect::from_x_y_ranges(xs(a, ls)..=xs(a, le), strip.min.y + 2.0..=strip.max.y - 2.0),
            CornerRadius::same(2),
            if lon { t::LOOP } else { t::LOOP_OFF },
        );
    }
    if let Some(s) = a.sel.time.filter(TimeSel::is_range) {
        p.rect_filled(
            Rect::from_x_y_ranges(xs(a, s.start)..=xs(a, s.end), bars.y_range()),
            CornerRadius::ZERO,
            t::RANGE_RULER,
        );
    }
    let sigs = meter.sig_changes();
    let mut last_x = f32::NEG_INFINITY;
    for l in lines.iter().filter(|l| l.bar) {
        let x = xs(a, l.t).round();
        p.vline(
            x + 0.5,
            bars.max.y - 10.0..=bars.max.y,
            Stroke::new(1.0, t::RULER_LINE),
        );
        if x - last_x >= 36.0 {
            let sig = sigs.iter().find(|s| (s.0 - l.t).abs() < 1e-6);
            let label = match sig {
                Some((_, up, down)) => format!("{}  {}/{}", l.n, up, down),
                None => l.n.to_string(),
            };
            p.text(
                pos2(x + 4.0, bars.center().y),
                Align2::LEFT_CENTER,
                label,
                t::small(),
                t::MUTED,
            );
            last_x = x;
        }
    }

    // The sections' bands (widgets: a person can act on each).
    let dragged_to = |id: &Value, at: f64, a: &Arrange| match &a.drag {
        Some(Drag::Section { id: d, t, .. }) if d == id => *t,
        _ => at,
    };
    for (i, (id, at, name)) in sections.iter().enumerate() {
        let at = dragged_to(id, *at, a);
        let next = sections
            .get(i + 1)
            .map_or(f64::INFINITY, |s| dragged_to(&s.0, s.1, a));
        let bx0 = xs(a, at);
        let bx1 = if next.is_finite() {
            xs(a, next)
        } else {
            ruler.max.x
        };
        if bx1 < ruler.min.x || bx0 > ruler.max.x {
            continue;
        }
        let band = Rect::from_min_max(
            pos2(bx0.max(ruler.min.x), secs_r.min.y + 1.0),
            pos2(bx1.min(ruler.max.x), secs_r.max.y - 1.0),
        );
        if band.width() < 1.0 {
            continue;
        }
        let key = id.to_json();
        let r = ui.interact(
            band,
            Id::unique(("arrange-section", &key)),
            Sense::click_and_drag(),
        );
        info(
            &r,
            Role::Button,
            &format!("Section {name}"),
            Some(meter.position(at)),
        );
        p.rect_filled(
            band,
            CornerRadius::ZERO,
            if i % 2 == 1 {
                t::SECTION_ALT
            } else {
                t::SECTION
            },
        );
        if bx0 >= ruler.min.x {
            p.rect_filled(
                Rect::from_min_size(pos2(bx0, band.min.y), vec2(2.0, band.height())),
                CornerRadius::ZERO,
                t::SECTION_MARK,
            );
        }
        if band.width() >= 16.0 {
            p.with_clip_rect(band.shrink2(vec2(2.0, 0.0))).text(
                pos2(band.min.x + 6.0, band.center().y),
                Align2::LEFT_CENTER,
                name,
                t::small(),
                t::SECTION_TEXT,
            );
        }
        if !enabled {
            continue;
        }
        if r.drag_started() {
            a.drag = Some(Drag::Section {
                id: id.clone(),
                from: at,
                t: at,
            });
        }
        if r.dragged() {
            if let (Some(Drag::Section { id: d, from, .. }), Some(p), Some(o)) = (
                a.drag.clone(),
                ui.input(|i| i.pointer.interact_pos()),
                ui.input(|i| i.pointer.press_origin()),
            ) {
                let t = a.snap(from + ((p.x - o.x) as f64) / a.time.pps, free);
                a.drag = Some(Drag::Section { id: d, from, t });
            }
        }
        if r.drag_stopped() {
            if let Some(Drag::Section { id, from, t }) = a.drag.take() {
                if t != from {
                    out.push(Action::Apply(obj(&[
                        ("cmd", "moveSection".into()),
                        ("id", id),
                        ("t", Value::Num(t)),
                        ("label", "Move section".into()),
                    ])));
                }
            }
        }
        if r.clicked() {
            out.push(Action::Seek(at));
        }
        if r.double_clicked() {
            a.editing = Some(Editing::Section {
                id: id.clone(),
                text: name.clone(),
            });
            a.focus_edit = true;
        }
        if r.secondary_clicked() {
            if let Some(p) = r.interact_pointer_pos() {
                // The section whose mark or name is under the pointer (its first 90 points).
                let near = p.x - bx0 < 90.0;
                let next = sections.get(i + 1).map(|s| s.1);
                let at_t = a.snap(time_at(a, p.x), free);
                let mark = near.then(|| (id.clone(), at, name.clone()));
                let items = menus::marker_items(near.then_some((name.as_str(), at)), next);
                menus::open(
                    a,
                    MenuKind::Marker {
                        at: at_t,
                        mark,
                        next,
                    },
                    items,
                    p,
                );
            }
        }
    }
}

/// One track's head: its colour strip (click: the colour menu), its name (double-click:
/// rename), a group's fold arrow, mute, solo and arm, and its foot (drag: its height).
#[allow(clippy::too_many_arguments)]
fn head_ui(
    ui: &mut Ui,
    a: &mut Arrange,
    selected: &mut usize,
    tr: &TrackRow,
    rect: Rect,
    heads: Rect,
    ctx: &HeadCtx<'_>,
    out: &mut Vec<Action>,
) {
    let enabled = ctx.enabled;
    let lane = tr.lane;
    let is_sel = a.sel.lanes.contains(&lane);
    let armed = a.armed.contains(&lane);
    let resp = ui.interact(
        rect.intersect(heads),
        Id::unique(("arrange-head", lane)),
        Sense::click_and_drag(),
    );
    // N7a: a head dragged up or down moves its tracks (`track_drag_ui`).
    if enabled && resp.drag_started() && a.drag.is_none() {
        a.drag = Some(Drag::Tracks { lane, to: None });
    }
    let mut label = tr.name.clone();
    if tr.group {
        label.push_str(if tr.folded {
            ", group, folded"
        } else {
            ", group"
        });
    }
    if tr.mute {
        label.push_str(", muted");
    }
    if tr.solo {
        label.push_str(", soloed");
    }
    if armed {
        label.push_str(", armed");
    }
    if tr.frozen {
        label.push_str(", frozen");
    }
    if tr.inactive {
        label.push_str(", switched off");
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, &label));
    mark_selected(&resp, is_sel);
    if enabled && resp.clicked() {
        let mods = click_modifiers(ui);
        // A plain click on a head picks the track alone: the clips and time selected let go.
        if !(mods.shift || mods.command) {
            a.sel.clear();
        }
        let how = if mods.command {
            Pick::Toggle
        } else if mods.shift {
            Pick::Run
        } else {
            Pick::Only
        };
        a.pick(selected, lane, how);
    }
    // N7f: right-click: Contextual Browsing (contextual.js wireTrackHeads): its instrument,
    // or its chain's end.
    if enabled && resp.secondary_clicked() {
        a.contextual = Some(lane);
    }
    if enabled && resp.double_clicked() {
        a.editing = Some(Editing::Track {
            lane,
            text: tr.name.clone(),
        });
        a.focus_edit = true;
    }

    // Drawing.
    let p = ui.painter_at(heads);
    let h = rect.height();
    p.rect_filled(
        rect,
        CornerRadius::ZERO,
        if is_sel { t::SELECTED } else { t::PANEL },
    );
    p.hline(rect.x_range(), rect.max.y - 0.5, Stroke::new(1.0, t::LINE));
    let indent = tr.depth as f32 * t::INDENT;
    let strip = Rect::from_min_size(
        pos2(rect.min.x + indent, rect.min.y),
        vec2(t::STRIP_W, h - 1.0),
    );
    p.rect_filled(strip, CornerRadius::ZERO, tr.color);
    if is_sel {
        p.vline(
            rect.max.x - 1.0,
            rect.y_range(),
            Stroke::new(2.0, t::ACCENT),
        );
    }
    let top = rect.min.y + 14.0f32.min(h / 2.0);
    let mut x = rect.min.x + indent + t::STRIP_W + 8.0;

    // The buttons sit under the row for AccessKit.
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .id_salt(("arrange-head-ui", lane))
            .accessibility_parent(resp.id),
    );
    let c = &mut child;
    // The colour strip: its menu.
    let sr = c.interact(
        strip.expand2(vec2(3.0, 0.0)).intersect(heads),
        Id::unique(("arrange-colour", lane)),
        Sense::click(),
    );
    info(&sr, Role::Button, "Colour", None);
    if enabled && sr.clicked() {
        a.colours = if a.colours == Some(lane) {
            None
        } else {
            Some(lane)
        };
        a.colours_opened = true;
    }
    if tr.group {
        let cr = Rect::from_center_size(pos2(x + 5.0, top), vec2(16.0, 16.0));
        let fr = c.interact(
            cr.intersect(heads),
            Id::unique(("arrange-fold", lane)),
            Sense::click(),
        );
        let name = if tr.folded { "Unfold" } else { "Fold" };
        info(&fr, Role::Button, name, None);
        let col = if fr.hovered() { t::TEXT } else { t::MUTED };
        let cc = cr.center();
        let pts = if tr.folded {
            vec![
                pos2(cc.x - 3.0, cc.y - 5.0),
                pos2(cc.x + 3.0, cc.y),
                pos2(cc.x - 3.0, cc.y + 5.0),
            ]
        } else {
            vec![
                pos2(cc.x - 5.0, cc.y - 3.0),
                pos2(cc.x + 5.0, cc.y - 3.0),
                pos2(cc.x, cc.y + 3.0),
            ]
        };
        p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
        if enabled && fr.clicked() {
            out.push(Action::Apply(obj(&[
                ("cmd", "setTrack".into()),
                ("lane", Value::Num(lane as f64)),
                ("changes", obj(&[("folded", Value::Bool(!tr.folded))])),
                (
                    "label",
                    if tr.folded {
                        "Unfold group"
                    } else {
                        "Fold group"
                    }
                    .into(),
                ),
            ])));
        }
        x += 14.0;
    }
    // Mute, solo, arm at the right.
    let mut bx = rect.max.x - 8.0 - BTN.x;
    let buttons: [(&str, bool, Color32, &str); 3] = [
        ("Arm", armed, t::RECORD, "●"),
        ("Solo", tr.solo, t::SOLO, "S"),
        ("Mute", tr.mute, t::MUTE, "M"),
    ];
    for (name, on, col, glyph) in buttons {
        if name == "Arm" && tr.group {
            bx -= BTN.x + 4.0;
            continue;
        }
        let br = Rect::from_center_size(pos2(bx + BTN.x / 2.0, top), BTN);
        let r = c.interact(
            br.intersect(heads),
            Id::unique(("arrange-btn", name, lane)),
            Sense::click(),
        );
        r.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Button, true, name);
            i.selected = Some(on);
            i
        });
        crate::midimap::mark_resp(c, &r, || format!("track:{lane}:{}", name.to_lowercase()));
        let (fill, stroke, fg) = if on {
            (col, col, t::ON_ACCENT)
        } else if r.hovered() {
            (t::PANEL_2, t::LINE_HOVER, t::TEXT)
        } else {
            (t::PANEL_2, t::LINE, t::MUTED)
        };
        p.rect(
            br,
            CornerRadius::same(t::RADIUS_CHIP),
            fill,
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        if name == "Arm" {
            p.circle_filled(br.center(), 4.0, if on { t::ON_ACCENT } else { fg });
        } else {
            p.text(br.center(), Align2::CENTER_CENTER, glyph, t::small(), fg);
        }
        if enabled && r.clicked() {
            match name {
                "Arm" => {
                    if on {
                        a.armed.remove(&lane);
                    } else {
                        a.armed.insert(lane);
                    }
                    out.push(Action::Arm(lane, !on));
                }
                _ => {
                    let key = if name == "Mute" { "mute" } else { "solo" };
                    let label = match (name, on) {
                        ("Mute", false) => "Mute",
                        ("Mute", true) => "Unmute",
                        (_, false) => "Solo",
                        _ => "Unsolo",
                    };
                    out.push(Action::Apply(obj(&[
                        ("cmd", "setTrack".into()),
                        ("lane", Value::Num(lane as f64)),
                        ("changes", obj(&[(key, Value::Bool(!on))])),
                        ("label", label.into()),
                    ])));
                }
            }
        }
        bx -= BTN.x + 4.0;
    }
    // N7b: frozen (❄, click to unfreeze) and switched off (⏻, click to switch on), as the
    // page's frozen-tag and inactive-tag.
    x += crate::freeze::head_tags(c, &p, tr, pos2(x, top), heads, enabled, out);
    // The name.
    let name_rect =
        Rect::from_min_max(pos2(x, rect.min.y), pos2(bx + BTN.x, rect.max.y)).intersect(heads);
    p.with_clip_rect(name_rect).text(
        pos2(x, top),
        Align2::LEFT_CENTER,
        &tr.name,
        t::body(),
        if tr.resting {
            t::MUTED
        } else if tr.group {
            t::TEXT
        } else {
            t::TEXT.gamma_multiply(0.92)
        },
    );
    // The knobs, monitor, input and (automation mode) the lane's parameter.
    head::controls(
        c,
        a,
        tr,
        rect,
        heads,
        rect.min.x + indent + t::STRIP_W + 8.0,
        ctx,
        out,
    );
    // The foot: drag the height; double-click: back to the rest's.
    let foot = Rect::from_min_max(pos2(rect.min.x, rect.max.y - GRIP), rect.max).intersect(heads);
    if foot.height() > 0.0 {
        let fr = c.interact(
            foot,
            Id::unique(("arrange-height", lane)),
            Sense::click_and_drag(),
        );
        info(&fr, Role::Splitter, "Height", Some(format!("{:.0}", h)));
        if fr.hovered() || fr.dragged() {
            c.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        if enabled {
            if fr.drag_started() {
                a.drag = Some(Drag::Height { lane, h0: h });
            }
            if let (Some(Drag::Height { lane: l, h0 }), true) = (a.drag.clone(), fr.dragged()) {
                if l == lane {
                    let dy = c.input(|i| {
                        i.pointer
                            .interact_pos()
                            .zip(i.pointer.press_origin())
                            .map_or(0.0, |(p, o)| p.y - o.y)
                    });
                    a.heights
                        .insert(lane, (h0 + dy).clamp(t::TRACK_H_MIN, TRACK_H_MAX));
                }
            }
            if fr.drag_stopped() {
                a.drag = None;
            }
            if fr.double_clicked() {
                a.heights.remove(&lane);
            }
        }
    }
}

/// The corner over the heads: Follow (page along with the playhead).
fn corner_ui(ui: &mut Ui, a: &mut Arrange, corner: Rect) {
    let p = ui.painter_at(corner);
    p.rect_filled(corner, CornerRadius::ZERO, t::PANEL);
    p.hline(
        corner.x_range(),
        corner.max.y - 0.5,
        Stroke::new(1.0, t::RULER_LINE),
    );
    p.vline(
        corner.max.x - 0.5,
        corner.y_range(),
        Stroke::new(1.0, t::LINE),
    );
    let br = Rect::from_min_size(corner.min + vec2(t::PAD, 12.0), vec2(64.0, 24.0));
    let r = ui.interact(br, Id::unique("arrange-follow"), Sense::click());
    r.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Button, true, "Follow");
        i.selected = Some(a.follow);
        i
    });
    let r = r.on_hover_text("Follow: page along with the playhead while playing");
    let (fill, fg) = if a.follow {
        (t::ACCENT, t::ON_ACCENT)
    } else if r.hovered() {
        (t::PANEL_2, t::TEXT)
    } else {
        (t::PANEL_2, t::MUTED)
    };
    p.rect(
        br,
        CornerRadius::same(t::RADIUS_FIELD),
        fill,
        Stroke::new(1.0, if a.follow { t::ACCENT } else { t::LINE }),
        StrokeKind::Inside,
    );
    p.text(br.center(), Align2::CENTER_CENTER, "Follow", t::small(), fg);
    if r.clicked() {
        a.follow = !a.follow;
        a.follow_paused = false;
    }
    // The tempo lane's button (the page's heads-top "Tempo").
    let tb = Rect::from_min_size(br.right_top() + vec2(8.0, 0.0), vec2(64.0, 24.0));
    let on = a.tempo.shown;
    let r = ui.interact(tb, Id::unique("arrange-tempo-lane-btn"), Sense::click());
    r.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Button, true, "Tempo lane");
        i.selected = Some(on);
        i
    });
    let r = r.on_hover_text("Tempo lane: tempo changes, ramps and time signatures (Alt+T)");
    let (fill, fg) = if on {
        (t::ACCENT, t::ON_ACCENT)
    } else if r.hovered() {
        (t::PANEL_2, t::TEXT)
    } else {
        (t::PANEL_2, t::MUTED)
    };
    p.rect(
        tb,
        CornerRadius::same(t::RADIUS_FIELD),
        fill,
        Stroke::new(1.0, if on { t::ACCENT } else { t::LINE }),
        StrokeKind::Inside,
    );
    p.text(tb.center(), Align2::CENTER_CENTER, "Tempo", t::small(), fg);
    if r.clicked() {
        a.tempo.shown = !on;
        if on {
            a.tempo.sel = None;
        }
    }
}

/// The scroll bars: sideways under the lanes, down beside them.
fn scrollbars(
    ui: &mut Ui,
    a: &mut Arrange,
    scroll_y: &mut f32,
    lanes: Rect,
    full: Rect,
    enabled: bool,
) {
    let p = ui.painter_at(full);
    // Sideways: the song (and a screen past it) against what shows.
    let shown = a.width as f64 / a.time.pps;
    let end = a.index.as_ref().map_or(0.0, |i| i.end);
    let total = (end * 1.1).max(a.time.scroll_x + shown).max(shown);
    let track = Rect::from_min_max(
        pos2(lanes.min.x, lanes.max.y),
        pos2(lanes.max.x, full.max.y),
    );
    p.rect_filled(track, CornerRadius::ZERO, t::PANEL);
    let tx0 = track.min.x + (a.time.scroll_x / total) as f32 * track.width();
    let tx1 = track.min.x + ((a.time.scroll_x + shown) / total) as f32 * track.width();
    let thumb = Rect::from_min_max(
        pos2(tx0, track.min.y + 2.0),
        pos2(tx1.max(tx0 + 16.0), track.max.y - 2.0),
    );
    let r = ui.interact(track, Id::unique("arrange-hscroll"), Sense::drag());
    info(
        &r,
        Role::ScrollBar,
        "Scroll sideways",
        Some(format!("{:.1} s", a.time.scroll_x)),
    );
    p.rect_filled(
        thumb,
        CornerRadius::same(4),
        if r.dragged() || r.hovered() {
            t::LINE_HOVER
        } else {
            t::LINE
        },
    );
    if enabled && r.dragged() {
        a.time.scroll_x =
            (a.time.scroll_x + r.drag_delta().x as f64 * total / track.width() as f64).max(0.0);
        a.follow_paused = true;
    }
    // Down: the rows.
    let rows = a.rows.total() + 24.0;
    let vtrack = Rect::from_min_max(
        pos2(lanes.max.x, lanes.min.y),
        pos2(full.max.x, lanes.max.y),
    );
    p.rect_filled(vtrack, CornerRadius::ZERO, t::PANEL);
    let h = lanes.height();
    if rows > h {
        let ty0 = vtrack.min.y + *scroll_y / rows * vtrack.height();
        let ty1 = vtrack.min.y + (*scroll_y + h) / rows * vtrack.height();
        let thumb = Rect::from_min_max(
            pos2(vtrack.min.x + 2.0, ty0),
            pos2(vtrack.max.x - 2.0, ty1.max(ty0 + 16.0)),
        );
        let r = ui.interact(vtrack, Id::unique("arrange-vscroll"), Sense::drag());
        info(
            &r,
            Role::ScrollBar,
            "Scroll the tracks",
            Some(format!("{:.0}", *scroll_y)),
        );
        p.rect_filled(
            thumb,
            CornerRadius::same(4),
            if r.dragged() || r.hovered() {
                t::LINE_HOVER
            } else {
                t::LINE
            },
        );
        if enabled && r.dragged() {
            *scroll_y = (*scroll_y + r.drag_delta().y * rows / vtrack.height())
                .clamp(0.0, (rows - h).max(0.0));
        }
    }
}

/// A section's or track's name being typed: Enter keeps it, Escape doesn't; an empty
/// section name deletes the section.
#[allow(clippy::too_many_arguments)]
fn editing_ui(
    ui: &mut Ui,
    a: &mut Arrange,
    song: &Song,
    tracks: &[TrackRow],
    lanes: Rect,
    heads: Rect,
    scroll_y: f32,
    out: &mut Vec<Action>,
) {
    let Some(ed) = a.editing.clone() else {
        return;
    };
    let (pos, width, title, mut text) = match &ed {
        Editing::Section { id, text } => {
            let Some(at) = sections_of(song.room())
                .iter()
                .find(|s| &s.0 == id)
                .map(|s| s.1)
            else {
                a.editing = None;
                return;
            };
            let x = (lanes.min.x + a.time.x(at) as f32).clamp(lanes.min.x, lanes.max.x - 160.0);
            (
                pos2(x, lanes.min.y - (t::RULER_H - t::SECTION_Y) - 2.0),
                160.0,
                "Section name",
                text.clone(),
            )
        }
        Editing::Clip { id, text, .. } => {
            let Some(e) = a.index.as_ref().and_then(|ix| ix.by_id(id)) else {
                a.editing = None;
                return;
            };
            let Some(r) = a.rows.row(e.lane) else {
                a.editing = None;
                return;
            };
            let x = (lanes.min.x + a.time.x(e.at) as f32).clamp(lanes.min.x, lanes.max.x - 200.0);
            let top = lanes.min.y + a.rows.span(r).0 - scroll_y;
            (
                pos2(x, top.clamp(lanes.min.y, lanes.max.y - 24.0)),
                200.0,
                "Clip name",
                text.clone(),
            )
        }
        Editing::Track { lane, text } => {
            let Some(r) = a.rows.row(*lane).filter(|_| *lane < tracks.len()) else {
                a.editing = None;
                return;
            };
            let top = heads.min.y + a.rows.span(r).0 - scroll_y;
            (
                pos2(heads.min.x + 20.0, top + 2.0),
                t::HEAD_W - 90.0,
                "Track name",
                text.clone(),
            )
        }
    };
    let mut done: Option<bool> = None;
    egui::Area::new(Id::unique("arrange-editing"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(t::SUNKEN)
                .stroke(Stroke::new(1.0, t::ACCENT))
                .corner_radius(CornerRadius::same(t::RADIUS_CHIP))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let l =
                            ui.label(egui::RichText::new(title).font(t::small()).color(t::MUTED));
                        let f = ui
                            .add(
                                egui::TextEdit::singleline(&mut text)
                                    .desired_width(width - 70.0)
                                    .font(t::small()),
                            )
                            .labelled_by(l.id);
                        if std::mem::take(&mut a.focus_edit) {
                            f.request_focus();
                        }
                        let (enter, escape) =
                            ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                        if escape {
                            done = Some(false);
                        } else if f.lost_focus() || (enter && f.has_focus()) {
                            done = Some(true);
                        }
                    });
                });
        });
    match done {
        Some(true) => {
            a.editing = None;
            match ed {
                Editing::Section { id, text: was } => {
                    let name = sections_of(song.room())
                        .iter()
                        .find(|s| s.0 == id)
                        .map(|s| s.2.clone())
                        .unwrap_or(was);
                    if text != name {
                        let label = if text.trim().is_empty() {
                            "Delete section"
                        } else {
                            "Rename section"
                        };
                        out.push(Action::Apply(obj(&[
                            ("cmd", "renameSection".into()),
                            ("id", id),
                            ("name", text.into()),
                            ("label", label.into()),
                        ])));
                    }
                }
                Editing::Clip { id, midi, .. } => {
                    let text = text.trim().to_string();
                    let name = a
                        .index
                        .as_ref()
                        .and_then(|ix| ix.by_id(&id))
                        .map(|e| e.name.clone());
                    if !text.is_empty() && name.is_some_and(|n| n != text) {
                        out.push(Action::Apply(if midi {
                            obj(&[
                                ("cmd", "updateMidi".into()),
                                ("id", id.into()),
                                ("changes", obj(&[("name", text.into())])),
                                ("label", "Rename clip".into()),
                            ])
                        } else {
                            obj(&[
                                ("cmd", "updateItem".into()),
                                ("id", id.into()),
                                ("changes", obj(&[("text", text.into())])),
                                ("label", "Rename clip".into()),
                            ])
                        }));
                    }
                }
                Editing::Track { lane, .. } => {
                    let text = text.trim().to_string();
                    if !text.is_empty() && tracks.get(lane).is_some_and(|t| t.name != text) {
                        out.push(Action::Apply(obj(&[
                            ("cmd", "setTrack".into()),
                            ("lane", Value::Num(lane as f64)),
                            ("changes", obj(&[("name", text.into())])),
                            ("label", "Rename track".into()),
                        ])));
                    }
                }
            }
        }
        Some(false) => a.editing = None,
        None => {
            a.editing = Some(match ed {
                Editing::Section { id, .. } => Editing::Section { id, text },
                Editing::Track { lane, .. } => Editing::Track { lane, text },
                Editing::Clip { id, midi, .. } => Editing::Clip { id, midi, text },
            })
        }
    }
}

/// A track's colour menu: the song's track colours (lite.js TRACK_COLORS).
fn colours_ui(ui: &mut Ui, a: &mut Arrange, heads: Rect, scroll_y: f32, out: &mut Vec<Action>) {
    let Some(lane) = a.colours else {
        return;
    };
    let Some(r) = a.rows.row(lane) else {
        a.colours = None;
        return;
    };
    let top = heads.min.y + a.rows.span(r).0 - scroll_y;
    let mut close = false;
    let area = egui::Area::new(Id::unique("arrange-colours"))
        .fixed_pos(pos2(heads.min.x + 12.0, top + 4.0))
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::LINE))
                .corner_radius(CornerRadius::same(t::RADIUS_FIELD))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for hex in ripple_song::lite::TRACK_COLORS {
                            let col = t::parse_hex(hex).unwrap_or(t::ACCENT);
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                            info(&resp, Role::Button, &format!("Colour {hex}"), None);
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(t::RADIUS_CHIP),
                                col,
                                Stroke::new(1.0, if resp.hovered() { t::TEXT } else { t::LINE }),
                                StrokeKind::Inside,
                            );
                            if resp.clicked() {
                                out.push(Action::Apply(obj(&[
                                    ("cmd", "setTrack".into()),
                                    ("lane", Value::Num(lane as f64)),
                                    ("changes", obj(&[("color", hex.into())])),
                                    ("label", "Track colour".into()),
                                ])));
                                close = true;
                            }
                        }
                    });
                });
        });
    let fresh = std::mem::take(&mut a.colours_opened);
    if close
        || (!fresh && area.response.clicked_elsewhere())
        || ui.input(|i| i.key_pressed(Key::Escape))
    {
        a.colours = None;
    }
}

/// N7a (tracks-ui.js dragHead): while a head is dragged a line shows where its tracks go (the
/// row boundary nearest the pointer); let go, they move there (`moveTracks`, one undo step).
fn track_drag_ui(
    ui: &mut Ui,
    a: &mut Arrange,
    heads: Rect,
    lanes: Rect,
    scroll_y: f32,
    n: usize,
    out: &mut Vec<Action>,
) {
    let Some(Drag::Tracks { lane, to }) = a.drag.clone() else {
        return;
    };
    let (down, pos) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos()));
    if !down {
        a.drag = None;
        if let Some(to) = to {
            let picked: Vec<usize> = if a.sel.lanes.contains(&lane) {
                a.sel.lanes.iter().copied().collect()
            } else {
                vec![lane]
            };
            out.push(Action::Apply(super::arranging::move_command(&picked, to)));
        }
        return;
    }
    let (Some(p), false) = (pos, a.rows.is_empty()) else {
        return;
    };
    let y = (p.y - heads.min.y + scroll_y).clamp(0.0, (a.rows.total() - 0.01).max(0.0));
    let r = a.rows.at(y).unwrap_or(a.rows.len() - 1);
    let (top, bottom) = a.rows.span(r);
    let (to, line) = if y < (top + bottom) / 2.0 {
        (a.rows.lanes[r], top)
    } else {
        (a.rows.lanes.get(r + 1).copied().unwrap_or(n), bottom)
    };
    a.drag = Some(Drag::Tracks { lane, to: Some(to) });
    let yy = heads.min.y + line - scroll_y;
    ui.painter().with_clip_rect(heads.union(lanes)).hline(
        heads.min.x..=lanes.max.x,
        yy,
        Stroke::new(2.0, t::ACCENT),
    );
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
}
