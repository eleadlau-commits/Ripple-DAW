//! The clip view's waveform: the whole recording on the song's bars and beats (its rendered
//! audio: through the warp map), the clip's Start and End markers on the ruler, its warp
//! markers in the strip at the top, its fades, the envelope shown, the playhead.
//!
//! Drawn with the clip painters (`clips::ClipPainter::paint_wave`: the overview's mesh, kept
//! while the zoom and the clip stay), so a 10-minute recording with 200 markers costs what a
//! screenful of columns does. Pointer: a marker's handle drags (snapped to the grid, Alt free),
//! a click selects it, a double-click deletes it; a double-click on the waveform adds one; the
//! Start and End markers drag the clip's trim; with an envelope shown, a click on the waveform
//! adds a point, a point drags, a double-click deletes it. Ctrl+wheel (or a pinch) zooms round
//! the pointer, the wheel scrolls.

use std::hash::{Hash, Hasher};

use egui::{pos2, vec2, Align2, Id, Pos2, Rect, Role, Sense, Shape, Stroke, Ui, WidgetInfo};
use ripple_song::Value;

use super::model::{self, ClipInfo, EnvPoint};
use super::{clip_cmd, env_cmd, ClipView, WaveDrag};
use crate::arrange::grid::GRID_PX;
use crate::arrange::Action;
use crate::bridge::{Transport, RATE};
use crate::clips::geom::WARP_H;
use crate::clips::style as st;
use crate::clips::{AudioClip, TimeX};
use crate::mirror::Mirror;
use crate::tokens as t;

/// A point's or a marker's handle is this close (points).
const HIT: f32 = 6.0;

/// The areas the waveform is drawn in.
#[derive(Clone, Copy, Debug)]
pub struct Areas {
    pub ruler: Rect,
    pub strip: Rect,
    pub body: Rect,
}

impl Areas {
    pub fn of(r: Rect) -> Areas {
        let ruler = Rect::from_min_size(r.min, vec2(r.width(), t::CLIP_RULER_H));
        let strip = Rect::from_min_size(pos2(r.min.x, ruler.max.y), vec2(r.width(), WARP_H + 2.0));
        let body = Rect::from_min_max(pos2(r.min.x, strip.max.y), r.max);
        Areas { ruler, strip, body }
    }
}

fn hash_map(c: &ClipInfo, map: &[[f64; 2]]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    c.media.hash(&mut h);
    c.gain.to_bits().hash(&mut h);
    for p in map {
        p[0].to_bits().hash(&mut h);
        p[1].to_bits().hash(&mut h);
    }
    h.finish()
}

/// The whole recording as a clip for the painters (from its rendered second 0).
fn whole(c: &ClipInfo, map: Vec<[f64; 2]>) -> AudioClip {
    let length = map.last().map_or(c.length, |p| p[0]).max(c.length);
    let mut a = AudioClip {
        id: "clip-view".into(),
        lane: c.lane,
        at: 0.0,
        len: length,
        offset: 0.0,
        length,
        media: c.media.clone(),
        raw: c.raw,
        gain: c.gain as f32,
        name: c.name.clone(),
        reversed: c.reversed,
        warp_on: c.warp_on,
        ..AudioClip::default()
    };
    a.wave_key = hash_map(c, &map);
    a.map = map;
    a
}

/// Transients show from this zoom (points a second; app.js HIT_PPS).
pub const HIT_PPS: f64 = 120.0;
/// How near a transient a new warp marker snaps to it (points).
const HIT_SNAP_PX: f32 = 6.0;

/// Draws the waveform in `r` and reads the pointer on it.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    r: Rect,
    cv: &mut ClipView,
    c: &ClipInfo,
    mirror: &Mirror,
    tr: Transport,
    enabled: bool,
    out: &mut Vec<Action>,
) {
    cv.wave_rect = r;
    let a = Areas::of(r);
    let meter = cv.meter(mirror);
    let length = c.length.max(0.01);
    if cv.fit {
        let span = length * 1.04;
        cv.pps = model::fit_pps(span, r.width());
        cv.u0 = -length * 0.02;
    }
    let tx = TimeX::new(r.min.x, cv.u0, cv.pps);

    // ---- Zoom and scroll ----
    let hover = ui.rect_contains_pointer(r);
    if hover && enabled {
        let (zoom, scroll, pointer) =
            ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta, i.pointer.hover_pos()));
        if zoom != 1.0 {
            let x = pointer.map_or(r.width() / 2.0, |p| p.x - r.min.x);
            let (u0, pps) = model::zoom_round(cv.u0, cv.pps, zoom as f64, x);
            cv.u0 = u0;
            cv.pps = pps;
            cv.fit = false;
        } else {
            let d = if scroll.x != 0.0 { scroll.x } else { scroll.y };
            if d != 0.0 {
                cv.u0 -= d as f64 / cv.pps;
                cv.fit = false;
            }
        }
    }
    let tx = if cv.fit {
        tx
    } else {
        TimeX::new(r.min.x, cv.u0, cv.pps)
    };

    let free = ui.input(|i| i.modifiers.alt);
    let pps = cv.pps;
    let snap = |t: f64| {
        if free {
            t.max(0.0)
        } else {
            meter.snap(t, pps, GRID_PX)
        }
    };
    // ---- The waveform's own gestures (behind the handles) ----
    let body_resp = ui.interact(
        a.body,
        Id::unique("clip-view-wave"),
        Sense::click_and_drag(),
    );
    body_resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Image, enabled, "Clip waveform");
        i.current_text_value = Some(c.name.clone());
        i
    });
    let tm = &meter.map;
    let x_of_s = |s: f64| tx.x(c.u_of_s(s));
    let env_key = cv.env_key;
    let env_y = |v: f64, key: &str| {
        a.body.bottom() - 6.0 - (a.body.height() - 12.0) * model::env_y(key, v) as f32
    };
    let env_v = |y: f32, key: &str| {
        model::env_value(
            key,
            ((a.body.bottom() - 6.0 - y) / (a.body.height() - 12.0)) as f64,
        )
    };
    // The point's recording second at x (unlinked: inside its loop).
    let env_s = |x: f32| {
        let s = c.s_of_u(tx.t(x)).max(0.0);
        match c.env_loop_seconds() {
            Some(l) if l > 0.0 => s.rem_euclid(l),
            _ => s,
        }
    };
    let now = ui.input(|i| i.time);
    // N7f: the recording's transients (found once, off the UI thread): ticks in the strip
    // once zoomed in (app.js HIT_PPS), where a new warp marker snaps to.
    let hits = cv.hits_for(c, mirror);
    let ticks = cv.pps >= HIT_PPS;
    let near_hit = |x: f32| -> Option<f64> {
        let hs = hits.as_ref()?;
        let mut best = None;
        let mut bd = HIT_SNAP_PX;
        for &h in hs.iter() {
            let d = (x_of_s(h) - x).abs();
            if d < bd {
                bd = d;
                best = Some(h);
            }
        }
        best
    };
    // A double-click on a tick in the strip: a warp marker on the transient.
    if enabled && ticks && (c.warp_on || !c.markers.is_empty() || hits.is_some()) {
        let sr = ui.interact(a.strip, Id::unique("clip-view-strip"), Sense::click());
        sr.widget_info(|| WidgetInfo::labeled(Role::Canvas, enabled, "Transients"));
        if sr.double_clicked() {
            if let Some(s) = sr.interact_pointer_pos().and_then(|p| near_hit(p.x)) {
                if s > 0.0 && s < c.raw {
                    out.push(clip_cmd(
                        c,
                        "addWarpMarker",
                        "Add warp marker",
                        vec![("s", Value::Num((s * 1e5).round() / 1e5))],
                    ));
                }
            }
        }
    }
    if enabled {
        if let Some(key) = env_key {
            let pts = c.envelope(key).to_vec();
            let hit = |p: Pos2| {
                pts.iter()
                    .position(|q| (pos2(x_of_s(q.s), env_y(q.v, key)) - p).length() <= HIT + 1.0)
            };
            if body_resp.drag_started() {
                if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                    let (i, list) = match hit(p) {
                        Some(i) => (i, pts.clone()),
                        None => add_point(&pts, env_s(p.x), env_v(p.y, key)),
                    };
                    cv.sel_point = Some(i);
                    cv.drag = Some(WaveDrag::Point { i, pts: list });
                }
            }
            if body_resp.dragged() {
                if let (Some(WaveDrag::Point { i, pts: list }), Some(p)) =
                    (cv.drag.as_mut(), ui.input(|i| i.pointer.interact_pos()))
                {
                    let i = *i;
                    let lo = if i > 0 { list[i - 1].s } else { 0.0 };
                    let hi = list.get(i + 1).map_or(f64::INFINITY, |q| q.s);
                    list[i].s = env_s(p.x).clamp(lo, hi);
                    list[i].v = env_v(p.y, key);
                }
            }
            if body_resp.drag_stopped() {
                if let Some(WaveDrag::Point { pts: list, .. }) = cv.drag.take() {
                    out.push(env_cmd(c, key, &list, "Clip envelope"));
                }
            }
            if body_resp.double_clicked() {
                if let Some(i) = body_resp.interact_pointer_pos().and_then(hit) {
                    if now - cv.added_at > 0.5 {
                        let mut list = pts.clone();
                        list.remove(i);
                        cv.sel_point = None;
                        out.push(env_cmd(c, key, &list, "Delete envelope point"));
                    }
                }
            } else if body_resp.clicked() {
                if let Some(p) = body_resp.interact_pointer_pos() {
                    match hit(p) {
                        Some(i) => cv.sel_point = Some(i),
                        None => {
                            let (i, list) = add_point(&pts, env_s(p.x), env_v(p.y, key));
                            cv.sel_point = Some(i);
                            cv.added_at = now;
                            out.push(env_cmd(c, key, &list, "Clip envelope"));
                        }
                    }
                }
                cv.sel_marker = None;
            }
        } else if body_resp.double_clicked() {
            // A warp marker where the waveform was double-clicked (on a transient there,
            // N7f).
            if let Some(p) = body_resp.interact_pointer_pos() {
                let s = near_hit(p.x).unwrap_or_else(|| c.s_of_u(tx.t(p.x)));
                if s > 0.0 && s < c.raw {
                    out.push(clip_cmd(
                        c,
                        "addWarpMarker",
                        "Add warp marker",
                        vec![("s", Value::Num((s * 1e5).round() / 1e5))],
                    ));
                }
            }
        } else if body_resp.clicked() {
            cv.sel_marker = None;
            // A click moves the playhead there (Live's clip view).
            if let Some(p) = body_resp.interact_pointer_pos() {
                out.push(Action::Seek(c.t_of_u(tx.t(p.x)).max(0.0)));
            }
        }
    }

    // ---- The warp markers' handles ----
    let mut marker_u: Vec<f64> = (0..c.markers.len())
        .map(|i| c.marker_u(i).unwrap_or(0.0))
        .collect();
    let mut map = None;
    if let Some(WaveDrag::Marker { i, b, .. }) = &cv.drag {
        map = Some(c.map_with_marker(tm, *i, *b));
        if let Some(u) = marker_u.get_mut(*i) {
            *u = c.u_of_t(c.t_of_beat(tm, *b));
        }
    }
    let shown = |x: f32| x >= r.min.x - HIT && x <= r.max.x + HIT;
    if c.warp_on || !c.markers.is_empty() {
        for (i, &u) in marker_u.iter().enumerate() {
            let x = tx.x(u);
            if !shown(x) {
                continue;
            }
            let hr = Rect::from_center_size(
                pos2(x, a.strip.center().y),
                vec2(HIT * 2.0, a.strip.height()),
            );
            let resp = ui.interact(
                hr,
                Id::unique(("clip-view-marker", i)),
                Sense::click_and_drag(),
            );
            let selected = cv.sel_marker == Some(i);
            resp.widget_info(|| {
                let mut w =
                    WidgetInfo::labeled(Role::Button, enabled, format!("Warp marker {}", i + 1));
                w.selected = Some(selected);
                w
            });
            if !enabled {
                continue;
            }
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if resp.drag_started() {
                let (lo, hi) = c.marker_limits(i);
                cv.sel_marker = Some(i);
                cv.drag = Some(WaveDrag::Marker {
                    i,
                    b: c.markers[i].1,
                    lo,
                    hi,
                });
            }
            if resp.dragged() {
                if let (Some(WaveDrag::Marker { b, lo, hi, .. }), Some(p)) =
                    (cv.drag.as_mut(), ui.input(|i| i.pointer.interact_pos()))
                {
                    let t = snap(c.t_of_u(tx.t(p.x)));
                    *b = c.beat_of_t(tm, t).clamp(*lo, *hi);
                }
            }
            if resp.drag_stopped() {
                if let Some(WaveDrag::Marker { i, b, .. }) = cv.drag.take() {
                    if (b - c.markers[i].1).abs() > 1e-9 {
                        out.push(clip_cmd(
                            c,
                            "moveWarpMarker",
                            "Move warp marker",
                            vec![
                                ("i", Value::Num(i as f64)),
                                ("b", Value::Num((b * 1e5).round() / 1e5)),
                            ],
                        ));
                    }
                }
            }
            if resp.double_clicked() {
                cv.sel_marker = None;
                out.push(clip_cmd(
                    c,
                    "removeWarpMarker",
                    "Delete warp marker",
                    vec![("i", Value::Num(i as f64))],
                ));
            } else if resp.clicked() {
                cv.sel_marker = Some(i);
                cv.sel_point = None;
            }
        }
    }

    // ---- The Start and End markers (on the ruler) ----
    let mut start_u = c.offset;
    let mut end_u = c.end_u();
    if let Some(WaveDrag::Edge { start, t }) = &cv.drag {
        if *start {
            start_u = c.u_of_t(*t);
        } else {
            end_u = c.u_of_t(*t);
        }
    }
    for (start, u) in [(true, start_u), (false, end_u)] {
        let x = tx.x(u);
        let hr = Rect::from_min_size(
            pos2(if start { x } else { x - 12.0 }, a.ruler.min.y + 2.0),
            vec2(12.0, a.ruler.height() - 2.0),
        );
        let name = if start {
            "Clip start marker"
        } else {
            "Clip end marker"
        };
        let resp = ui.interact(hr, Id::unique((name, 0)), Sense::drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Slider, enabled, name));
        if !enabled {
            continue;
        }
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if resp.dragged() {
            if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                let mut t = snap(c.t_of_u(tx.t(p.x)));
                // Within the recording, and never past the other marker.
                let (lo, hi) = if start {
                    (c.t_of_u(0.0), c.t_of_u(end_u) - 0.01)
                } else {
                    (c.t_of_u(start_u) + 0.01, c.t_of_u(c.length))
                };
                t = t.clamp(lo.min(hi), hi.max(lo));
                cv.drag = Some(WaveDrag::Edge { start, t });
            }
        }
        if resp.drag_stopped() {
            if let Some(WaveDrag::Edge { start, t }) = cv.drag.take() {
                out.push(clip_cmd(
                    c,
                    "resizeClip",
                    "Trim clip",
                    vec![
                        ("edge", if start { "start" } else { "end" }.into()),
                        ("t", Value::Num(t)),
                    ],
                ));
            }
        }
    }

    // ---- Drawing ----
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, t::SUNKEN);
    p.rect_filled(a.ruler, 0.0, t::RULER);
    // Bars and beats.
    let (t0, t1) = (c.t_of_u(tx.t(r.min.x)), c.t_of_u(tx.t(r.max.x)));
    let mut lines = std::mem::take(&mut cv.lines);
    meter.lines_into(t0.max(0.0), t1.max(0.0), cv.pps, GRID_PX, &mut lines);
    let mut last_label = f32::NEG_INFINITY;
    for l in &lines {
        let x = tx.x(c.u_of_t(l.t)).round() + 0.5;
        p.vline(
            x,
            a.strip.min.y..=a.body.max.y,
            Stroke::new(1.0, if l.bar { t::GRID_BAR } else { t::GRID_BEAT }),
        );
        if l.bar && x - last_label > 28.0 {
            p.text(
                pos2(x + 3.0, a.ruler.center().y),
                Align2::LEFT_CENTER,
                l.n.to_string(),
                t::small(),
                t::MUTED,
            );
            last_label = x;
        }
    }
    cv.lines = lines;
    p.hline(r.x_range(), a.ruler.max.y, Stroke::new(1.0, t::RULER_LINE));
    // The waveform, then what the clip doesn't play shaded.
    // The whole recording as a clip: made again only when the clip changed (or while a
    // marker is dragged, from the map it would have).
    let key = hash_map(c, &c.map) as usize;
    let wave = match map {
        Some(m) => whole(c, m),
        None => match cv.whole.take() {
            Some((k, w)) if k == key => w,
            _ => whole(c, c.map.clone()),
        },
    };
    let color = cv.color;
    let painter = cv.painter(mirror);
    painter.begin_frame();
    painter.paint_wave(&p, a.body, tx, &wave, color);
    if cv.drag.is_none() {
        cv.whole = Some((key, wave));
    }
    let (xs, xe) = (tx.x(start_u), tx.x(end_u));
    let full = Rect::from_min_max(pos2(r.min.x, a.strip.min.y), r.max);
    if xs > full.min.x {
        p.rect_filled(
            Rect::from_min_max(full.min, pos2(xs.min(full.max.x), full.max.y)),
            0.0,
            t::OUTSIDE,
        );
    }
    if xe < full.max.x {
        p.rect_filled(
            Rect::from_min_max(pos2(xe.max(full.min.x), full.min.y), full.max),
            0.0,
            t::OUTSIDE,
        );
    }
    // Fades, over the part it plays.
    let played = AudioClip {
        at: start_u,
        len: (end_u - start_u).max(0.0),
        fade_in: c.fade_in,
        fade_out: c.fade_out,
        ..AudioClip::default()
    };
    crate::clips::paint_fades(&p, a.body, tx, &played);
    // Start and End: flags on the ruler, a line down.
    for (start, x) in [(true, xs), (false, xe)] {
        if !shown(x) {
            continue;
        }
        p.vline(x, a.ruler.min.y..=r.max.y, Stroke::new(1.0, t::CLIP_MARK));
        let tri = if start {
            vec![
                pos2(x, a.ruler.min.y + 3.0),
                pos2(x + 9.0, a.ruler.min.y + 8.0),
                pos2(x, a.ruler.min.y + 13.0),
            ]
        } else {
            vec![
                pos2(x, a.ruler.min.y + 3.0),
                pos2(x - 9.0, a.ruler.min.y + 8.0),
                pos2(x, a.ruler.min.y + 13.0),
            ]
        };
        p.add(Shape::convex_polygon(tri, t::CLIP_MARK, Stroke::NONE));
    }
    // The transients' ticks (N7f; timeline.js drawWarp's hits).
    if ticks {
        if let Some(hs) = hits.as_ref() {
            for &h in hs.iter() {
                let x = x_of_s(h).round() + 0.5;
                if x < r.min.x || x > r.max.x {
                    continue;
                }
                p.vline(
                    x,
                    (a.strip.min.y + 3.0)..=(a.strip.max.y - 3.0),
                    Stroke::new(1.0, st::WARP_LINE.gamma_multiply(0.6)),
                );
            }
        }
    }
    // Warp markers.
    if c.warp_on || !c.markers.is_empty() {
        for (i, &u) in marker_u.iter().enumerate() {
            let x = tx.x(u).round();
            if !shown(x) {
                continue;
            }
            let on = cv.sel_marker == Some(i);
            let line = if !c.warp_on {
                t::QUIET
            } else if on {
                st::WARP_HOT
            } else {
                st::WARP_LINE
            };
            p.vline(
                x + 0.5,
                a.strip.min.y..=a.body.max.y,
                Stroke::new(1.0, line),
            );
            let k = if on { 5.0 } else { 4.0 };
            p.rect_filled(
                Rect::from_min_max(
                    pos2(x - k, a.strip.min.y + 1.0),
                    pos2(x + k + 1.0, a.strip.max.y - 1.0),
                ),
                1.0,
                if !c.warp_on {
                    t::QUIET
                } else if on {
                    st::WARP_HOT
                } else {
                    st::WARP
                },
            );
        }
    }
    // The envelope shown.
    if let Some(key) = env_key {
        let list: Vec<EnvPoint> = match &cv.drag {
            Some(WaveDrag::Point { pts, .. }) => pts.clone(),
            _ => c.envelope(key).to_vec(),
        };
        paint_envelope(&p, a.body, &list, key, c, &x_of_s, &env_y, cv.sel_point);
    }
    // The playhead, where the clip plays it.
    let ph = c.u_of_t(tr.position / RATE);
    let x = tx.x(ph);
    if x >= r.min.x && x <= r.max.x {
        p.vline(x, r.y_range(), Stroke::new(1.0, t::TEXT));
    }
}

/// `pts` with a point at (`s`, `v`) added in order: its index and the list.
fn add_point(pts: &[EnvPoint], s: f64, v: f64) -> (usize, Vec<EnvPoint>) {
    let mut list = pts.to_vec();
    let i = list.partition_point(|q| q.s <= s);
    list.insert(
        i,
        EnvPoint {
            s,
            v,
            rest: Vec::new(),
        },
    );
    (i, list)
}

#[allow(clippy::too_many_arguments)]
fn paint_envelope(
    p: &egui::Painter,
    body: Rect,
    list: &[EnvPoint],
    key: &str,
    c: &ClipInfo,
    x_of_s: &dyn Fn(f64) -> f32,
    y_of: &dyn Fn(f64, &str) -> f32,
    sel: Option<usize>,
) {
    let stroke = Stroke::new(1.5, t::ENVELOPE);
    if list.is_empty() {
        let y = y_of(model::env_default(key), key);
        let mut x = body.min.x;
        while x < body.max.x {
            p.hline(x..=(x + 4.0).min(body.max.x), y, stroke);
            x += 8.0;
        }
        return;
    }
    let mut pts: Vec<Pos2> = Vec::with_capacity(list.len() + 2);
    pts.push(pos2(body.min.x, y_of(list[0].v, key)));
    for q in list {
        pts.push(pos2(x_of_s(q.s), y_of(q.v, key)));
    }
    pts.push(pos2(body.max.x, y_of(list[list.len() - 1].v, key)));
    // Unlinked: the loop's repeats, greyed.
    if let Some(l) = c.env_loop_seconds().filter(|l| *l > 0.0) {
        let faint = Stroke::new(1.0, t::ENVELOPE.gamma_multiply(0.35));
        let inside: Vec<&EnvPoint> = list.iter().filter(|q| q.s < l).collect();
        for k in 1..256 {
            let x = x_of_s(k as f64 * l);
            if x > body.max.x {
                break;
            }
            p.vline(x, body.y_range(), faint);
            let rep: Vec<Pos2> = inside
                .iter()
                .map(|q| pos2(x_of_s(q.s + k as f64 * l), y_of(q.v, key)))
                .collect();
            if rep.len() > 1 {
                p.add(Shape::line(rep, faint));
            }
        }
    }
    p.add(Shape::line(pts, stroke));
    for (i, q) in list.iter().enumerate() {
        let c = pos2(x_of_s(q.s), y_of(q.v, key));
        let on = sel == Some(i);
        p.circle_filled(c, if on { 5.0 } else { 3.5 }, t::ENVELOPE);
        if on {
            p.text(
                c + vec2(8.0, -8.0),
                Align2::LEFT_BOTTOM,
                model::env_text(key, q.v),
                t::small(),
                t::TEXT,
            );
        }
    }
}
