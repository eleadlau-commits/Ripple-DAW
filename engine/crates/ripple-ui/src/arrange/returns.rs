//! The return tracks and the master under the arrangement (the page's createReturnRows): a row
//! each with its colour, letter and name, mute and solo, volume and pan; in automation mode a
//! lane on the song's time scale with the envelope its picker shows (retlanes.js), edited as a
//! track's. Hidden (`setReturnsHidden`, saved with the song: E's ask, Ctrl+Alt+Shift+H), a foot
//! says so and shows them again.

use egui::WidgetInfo;
use egui::{pos2, vec2, Align2, CornerRadius, Id, Rect, Role, Sense, Stroke, StrokeKind, Ui};
use ripple_song::json::Value;

use super::envelope::{self, Lane};
use super::head::{self, HeadCtx, Which};
use super::{obj, Action, Arrange, Drag};
use crate::automation::{self, env::Band, LanePaint, MASTER_LANE, RETURN_LANE};
use crate::tokens as t;

/// A row's height (lite.css `.ret-row`: the name, mute and solo on the first line, volume
/// and pan under them), and in automation mode (`--track-h`: the lane's picker a third line).
pub const ROW_H: f32 = 50.0;
pub const AUTO_ROW_H: f32 = 72.0;
/// The lines' middles below a row's top.
const LINE1: f32 = 14.0;
const LINE2: f32 = 35.0;
/// The foot that shows hidden returns again.
pub const FOOT_H: f32 = 22.0;
/// N7d: the strip between the returns and the master: "+ Return track", a hint, "Hide
/// returns" (the page's returns foot).
pub const ADD_H: f32 = 30.0;

/// One row: a return or the master, as ripple-song reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct RetRow {
    pub lane: usize,
    pub letter: String,
    pub name: String,
    pub color: egui::Color32,
    pub gain: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// What its lane says (mixer.js createReturnRows): its devices in order ("Reverb",
    /// "EQ › Compressor › Limiter": the page's arrows in a glyph the UI's font has; a plug-in
    /// by its name), or "No devices".
    pub chain: String,
}

/// A chain's devices by name, in order (mixer.js: `deviceName`, a plug-in by the name its
/// slot holds), or "No devices".
pub fn chain_text(devices: &[Value], plugins: &[Value]) -> String {
    let names: Vec<String> = devices
        .iter()
        .filter_map(|d| {
            if ripple_song::devices::kind_of(d) == "plugin" {
                let slot = d.get("slot").and_then(Value::as_f64);
                plugins
                    .iter()
                    .find(|p| p.get("slot").and_then(Value::as_f64) == slot)
                    .and_then(|p| p.get("name").and_then(Value::as_str))
                    .filter(|n| !n.is_empty())
                    .map(String::from)
            } else {
                Some(crate::automation::device_name(d))
            }
        })
        .collect();
    if names.is_empty() {
        "No devices".into()
    } else {
        names.join(" › ")
    }
}

/// The rows of a song: its returns (ripple-song `song_returns`, as lite.js returnsOf) and the
/// master.
pub fn rows_of(song: &ripple_song::Song) -> Vec<RetRow> {
    let mut out: Vec<RetRow> = ripple_song::devices::song_returns(song)
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let f = &r.fields;
            let n = |k: &str, d: f64| f.get(k).and_then(Value::as_f64).unwrap_or(d);
            let b = |k: &str| f.get(k) == Some(&Value::Bool(true));
            RetRow {
                lane: RETURN_LANE + i,
                letter: ((b'A' + i as u8) as char).to_string(),
                name: f
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Return")
                    .to_string(),
                color: f
                    .get("color")
                    .and_then(Value::as_str)
                    .and_then(t::parse_hex)
                    .unwrap_or(t::ACCENT),
                gain: n("gain", 1.0),
                pan: n("pan", 0.0),
                mute: b("mute"),
                solo: b("solo"),
                chain: chain_text(&r.owner.devices, &r.owner.plugins),
            }
        })
        .collect();
    let master = song.room().get("master");
    let master_chain = ripple_song::devices::song_master(song)
        .map(|m| chain_text(&m.owner.devices, &[]))
        .unwrap_or_else(|_| "No devices".into());
    out.push(RetRow {
        lane: MASTER_LANE,
        letter: String::new(),
        name: "Master".into(),
        color: t::TEXT,
        gain: master
            .and_then(|m| m.get("gain"))
            .and_then(Value::as_f64)
            .unwrap_or(1.0),
        pan: 0.0,
        mute: false,
        solo: false,
        chain: master_chain,
    });
    out
}

/// The strip's height for a song (0 when it has no returns and isn't in automation mode).
pub fn height(a: &Arrange, rows: usize, hidden: bool, max: f32) -> f32 {
    if hidden {
        return FOOT_H;
    }
    let h = if a.auto.on { AUTO_ROW_H } else { ROW_H };
    (rows as f32 * h + ADD_H).min(max)
}

/// The strip in `area` (the heads' column to `head_r`, the lanes to its right).
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    a: &mut Arrange,
    rows: &[RetRow],
    hidden: bool,
    area: Rect,
    head_r: f32,
    ctx: &HeadCtx<'_>,
    out: &mut Vec<Action>,
) {
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::ZERO, t::PANEL);
    p.hline(
        area.x_range(),
        area.min.y + 0.5,
        Stroke::new(1.0, t::RULER_LINE),
    );
    if hidden {
        let r = Rect::from_min_size(area.min + vec2(t::PAD, 3.0), vec2(220.0, FOOT_H - 6.0));
        let resp = ui.interact(r, Id::unique("returns-show"), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Show return tracks"));
        p.text(
            r.left_center(),
            Align2::LEFT_CENTER,
            "Return tracks hidden · Show",
            t::small(),
            if resp.hovered() { t::TEXT } else { t::MUTED },
        );
        if ctx.enabled && resp.clicked() {
            out.push(Action::Apply(obj(&[
                ("cmd", "setReturnsHidden".into()),
                ("hidden", Value::Bool(false)),
                ("label", "Show return tracks".into()),
            ])));
        }
        return;
    }
    let row_h = if a.auto.on { AUTO_ROW_H } else { ROW_H };
    let time = a.time;
    let xs = move |t: f64| head_r + time.x(t) as f32;
    // N7d: "+ Return track" and "Hide returns" above the master.
    let returns = rows.iter().filter(|r| r.lane != MASTER_LANE).count();
    add_strip(
        ui,
        Rect::from_min_size(
            pos2(area.min.x, area.min.y + returns as f32 * row_h),
            vec2(area.width(), ADD_H),
        )
        .intersect(area),
        returns,
        ctx.enabled,
        out,
    );
    for (i, r) in rows.iter().enumerate() {
        let below = if r.lane == MASTER_LANE { ADD_H } else { 0.0 };
        let top = area.min.y + i as f32 * row_h + below;
        if top >= area.max.y {
            break;
        }
        let row = Rect::from_min_max(pos2(area.min.x, top), pos2(area.max.x, top + row_h));
        let head_rect = Rect::from_min_max(row.min, pos2(head_r, row.max.y));
        let lane_rect = Rect::from_min_max(pos2(head_r, row.min.y), row.max);
        let clip = row.intersect(area);
        p.hline(row.x_range(), row.max.y - 0.5, Stroke::new(1.0, t::LINE));
        p.vline(head_r - 0.5, row.y_range(), Stroke::new(1.0, t::LINE));
        let rr = ui.interact(
            head_rect.intersect(area),
            Id::unique(("ret-row", r.lane)),
            Sense::click(),
        );
        // A click on a return's or the master's head lets the clips and time selected go
        // (as a track's head does).
        if ctx.enabled && rr.clicked() {
            a.sel.clear();
            // Its chain shows in the device panel.
            a.row = Some(r.lane);
        }
        // N7a: a return's own menu (Delete return track); not the master's.
        if ctx.enabled && rr.secondary_clicked() && r.lane < crate::automation::MASTER_LANE {
            if let Some(p) = rr.interact_pointer_pos() {
                a.row = Some(r.lane);
                super::menus::open(
                    a,
                    super::menus::MenuKind::Return { lane: r.lane },
                    super::menus::return_items(),
                    p,
                );
            }
        }
        if a.row == Some(r.lane) {
            p.rect_filled(head_rect.intersect(area), CornerRadius::ZERO, t::SELECTED);
        }
        rr.widget_info(|| {
            WidgetInfo::labeled(
                Role::Row,
                true,
                if r.lane == MASTER_LANE {
                    "Master".to_string()
                } else {
                    format!("Return {} {}", r.letter, r.name)
                },
            )
        });
        p.rect_filled(
            Rect::from_min_size(row.min, vec2(t::STRIP_W, row_h - 1.0)),
            CornerRadius::ZERO,
            r.color,
        );
        let y = top + LINE1;
        let label = if r.letter.is_empty() {
            r.name.clone()
        } else {
            format!("{} {}", r.letter, r.name)
        };
        // The first line: the name (cut with an ellipsis only when it can't fit, as the page's
        // `.name`), mute and solo at the right (a return's).
        let name_x = row.min.x + t::STRIP_W + 8.0;
        let buttons_w = if r.lane == MASTER_LANE {
            0.0
        } else {
            24.0 * 2.0
        };
        let name_w = (head_r - 8.0 - buttons_w - 4.0 - name_x).max(0.0);
        let galley = elided_body(ui, &label, name_w);
        // The name as shown, for the screen reader (and the tests: never cut at the default
        // head width).
        let nr = Rect::from_min_size(pos2(name_x, y - 8.0), vec2(galley.size().x.max(1.0), 16.0));
        let text = shown(&galley);
        ui.interact(
            nr.intersect(clip),
            Id::unique(("ret-name", r.lane)),
            Sense::hover(),
        )
        .widget_info(|| {
            // A cell named "Name", its value the text as drawn (the row keeps the name a
            // screen reader and the tests find it by).
            let mut i = WidgetInfo::labeled(Role::Cell, true, "Name");
            i.current_text_value = Some(text.clone());
            i
        });
        p.with_clip_rect(clip)
            .galley(pos2(name_x, y - galley.size().y / 2.0), galley, t::TEXT);
        let mut x = head_r - 8.0;
        if r.lane != MASTER_LANE {
            for (name, on, col, glyph, key) in [
                ("Solo", r.solo, t::SOLO, "S", "solo"),
                ("Mute", r.mute, t::MUTE, "M", "mute"),
            ] {
                let br = Rect::from_min_max(pos2(x - 20.0, y - 8.0), pos2(x, y + 8.0));
                let b = ui.interact(
                    br.intersect(clip),
                    Id::unique(("ret-btn", name, r.lane)),
                    Sense::click(),
                );
                b.widget_info(|| {
                    let mut i = WidgetInfo::labeled(Role::Button, true, name);
                    i.selected = Some(on);
                    i
                });
                crate::midimap::mark_resp(ui, &b, || format!("track:{}:{key}", r.lane));
                let (fill, fg) = if on {
                    (col, t::ON_ACCENT)
                } else {
                    (t::PANEL_2, t::MUTED)
                };
                p.rect(
                    br,
                    CornerRadius::same(t::RADIUS_CHIP),
                    fill,
                    Stroke::new(1.0, t::LINE),
                    StrokeKind::Inside,
                );
                p.text(br.center(), Align2::CENTER_CENTER, glyph, t::small(), fg);
                if ctx.enabled && b.clicked() {
                    let label = match (key, on) {
                        ("mute", false) => "Mute return",
                        ("mute", true) => "Unmute return",
                        (_, false) => "Solo return",
                        _ => "Unsolo return",
                    };
                    out.push(Action::Apply(head::set_mixer(
                        r.lane,
                        key,
                        Value::Bool(!on),
                        label,
                    )));
                }
                x -= 24.0;
            }
        }
        // The second line: volume, then pan (a return's), under the name (`.ret-head .knobs`).
        let y2 = top + LINE2;
        let vx = name_x + t::HEAD_VOL_W / 2.0;
        head::mixer_knob(
            ui,
            a,
            r.lane,
            Which::Volume,
            r.gain,
            pos2(vx, y2),
            clip,
            ctx,
            out,
        );
        if r.lane != MASTER_LANE {
            head::mixer_knob(
                ui,
                a,
                r.lane,
                Which::Pan,
                r.pan,
                pos2(vx + (t::HEAD_VOL_W + t::HEAD_PAN_W) / 2.0 + 6.0, y2),
                clip,
                ctx,
                out,
            );
        }
        // Out of automation mode the lane names the chain (`.ret-lane`): the colour fading
        // out over its first part, the devices in order.
        if !a.auto.on {
            lane_chain(&ui.painter_at(lane_rect.intersect(area)), lane_rect, r);
            ui.interact(
                lane_rect.intersect(area),
                Id::unique(("ret-chain", r.lane)),
                Sense::hover(),
            )
            .widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::Cell, true, "Chain");
                i.current_text_value = Some(r.chain.clone());
                i
            });
        }
        if !a.auto.on {
            continue;
        }
        // Automation mode: the picker under the name, the lane to the right.
        let saved = a.auto.saved(ctx.song, ctx.version, r.lane);
        let pr = Rect::from_min_max(
            pos2(row.min.x + t::STRIP_W + 8.0, top + 50.0),
            pos2(head_r - 8.0, top + 66.0),
        );
        head::picker_button(ui, a, r.lane, saved, pr, clip, ctx.enabled);
        let key = a.auto.key(r.lane).to_string();
        let stored = a.auto.points(ctx.song, ctx.version, r.lane, &key);
        let points = match &a.auto.drag {
            Some(d) if d.lane == r.lane && d.key == key => d.points.clone(),
            _ => stored.to_vec(),
        };
        let band = Band::of_row(lane_rect.min.y, lane_rect.max.y);
        let lr = ui.interact(
            lane_rect.intersect(area),
            Id::unique(("ret-lane", r.lane)),
            Sense::click_and_drag(),
        );
        lr.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Canvas, true, "Automation lane");
            i.current_text_value = Some(format!("{}: {} points", label, points.len()));
            i
        });
        let l = Lane {
            lane: r.lane,
            key: &key,
            band,
            points: &stored,
        };
        let time_at = move |x: f32| time.time((x - lane_rect.min.x) as f64);
        let (alt, shift, now) = ui.input(|i| (i.modifiers.alt, i.modifiers.shift, i.time));
        if ctx.enabled {
            if lr.drag_started() {
                if let Some(o) = ui.input(|i| i.pointer.press_origin()) {
                    let tt = a.env_time(time_at(o.x), alt);
                    envelope::press(a, &l, &xs, o, tt, alt);
                }
            }
            if lr.dragged() && a.drag == Some(Drag::Envelope) {
                if let Some(q) = ui.input(|i| i.pointer.interact_pos()) {
                    let tt = a.env_time(time_at(q.x), alt);
                    envelope::drag_to(a, &band, tt, q.y, shift);
                }
            }
            if lr.drag_stopped() {
                envelope::release(a, out);
            }
            if lr.clicked() {
                if let Some(q) = lr.interact_pointer_pos() {
                    let tt = a.env_time(time_at(q.x), alt);
                    envelope::click(a, &l, &xs, q, tt, alt, now, out);
                }
            }
            if lr.double_clicked() {
                if let Some(q) = lr.interact_pointer_pos() {
                    envelope::double_click(a, &l, &xs, q, now, out);
                }
            }
        }
        let saved = a.auto.saved(ctx.song, ctx.version, r.lane);
        let name = automation::auto_name(saved, &key);
        let hot = match (a.auto.hot, &a.auto.drag) {
            (_, Some(d)) if d.lane == r.lane => match d.how {
                automation::DragHow::Point(i) => Some(i),
                _ => None,
            },
            (Some((l, i)), _) if l == r.lane => Some(i),
            _ => None,
        };
        let static_v = automation::static_value(saved, &key, r.gain, r.pan);
        automation::paint_lane(
            &ui.painter_at(lane_rect.intersect(area)),
            lane_rect,
            xs,
            time_at,
            &LanePaint {
                key: &key,
                band,
                points: &points,
                static_value: static_v,
                overridden: a.auto.overridden(r.lane, &key),
                hot,
                name: &name,
                playhead: ctx.playhead,
            },
        );
    }
}

/// The strip between the returns and the master (the page's returns foot): "+ Return track"
/// (Ctrl+Alt+T: a reverb), a hint, and "Hide returns" (Ctrl+Alt+Shift+H) at its right.
fn add_strip(ui: &mut Ui, r: Rect, returns: usize, enabled: bool, out: &mut Vec<Action>) {
    if r.height() <= 0.0 {
        return;
    }
    let p = ui.painter_at(r);
    p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, t::LINE));
    let can_add = returns < crate::trackfx::MAX_RETURNS;
    let y = r.center().y;
    let font = t::small();
    let chip = |text: &str, x: f32, right: bool| {
        let g = ui
            .painter()
            .layout_no_wrap(text.to_string(), font.clone(), t::TEXT);
        let w = g.size().x + 16.0;
        let min = if right { x - w } else { x };
        Rect::from_min_size(pos2(min, y - 10.0), vec2(w, 20.0))
    };
    let add_r = chip("+ Return track", r.min.x + 8.0, false);
    let add = ui.interact(
        add_r.intersect(r),
        Id::unique("returns-add"),
        if can_add {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    add.widget_info(|| WidgetInfo::labeled(Role::Button, enabled && can_add, "Add return track"));
    let add = add.on_hover_text(if can_add {
        "Insert a return track with a reverb (Ctrl+Alt+T); Insert a return track (delay) is in the palette"
    } else {
        "8 return tracks is the most"
    });
    let hide_r = chip("Hide returns", r.max.x - 8.0, true);
    let hide = ui.interact(
        hide_r.intersect(r),
        Id::unique("returns-hide"),
        Sense::click(),
    );
    hide.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, "Hide returns"));
    let hide = hide.on_hover_text(
        "Hide the return tracks here and in the mixer; they still play (Ctrl+Alt+Shift+H)",
    );
    for (rect, text, resp, on) in [
        (add_r, "+ Return track", &add, can_add),
        (hide_r, "Hide returns", &hide, true),
    ] {
        p.rect(
            rect,
            CornerRadius::same(t::RADIUS_FIELD),
            if resp.hovered() && on {
                t::PANEL_2
            } else {
                t::PANEL
            },
            Stroke::new(1.0, t::LINE),
            StrokeKind::Inside,
        );
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            font.clone(),
            if on { t::TEXT } else { t::QUIET },
        );
    }
    let hint = Rect::from_min_max(
        pos2(add_r.max.x + 10.0, r.min.y),
        pos2(hide_r.min.x - 10.0, r.max.y),
    );
    if hint.width() > 40.0 {
        p.with_clip_rect(hint).text(
            pos2(hint.min.x, y),
            Align2::LEFT_CENTER,
            "Return tracks: send to them from a track's Sends, or in the mixer (Ctrl+Alt+M)",
            font.clone(),
            t::QUIET,
        );
    }
    if enabled && can_add && add.clicked() {
        out.push(Action::Run("add-return".into()));
    }
    if enabled && hide.clicked() {
        out.push(Action::Run("returns-shown".into()));
    }
}

/// One line of the head's body text cut to `width` with an ellipsis (the page's
/// `text-overflow: ellipsis`).
fn elided_body(ui: &Ui, text: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), t::body(), t::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

/// A return's or the master's lane out of automation mode (lite.css `.ret-lane`): its colour
/// at 10% fading out by 40% of the way, and its chain in muted 11 px text.
fn lane_chain(p: &egui::Painter, r: Rect, row: &RetRow) {
    if r.width() <= 0.0 {
        return;
    }
    let c = row.color;
    let from = egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 26);
    let mid = pos2(r.min.x + r.width() * 0.4, r.max.y);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.left_top(), from);
    mesh.colored_vertex(pos2(mid.x, r.min.y), egui::Color32::TRANSPARENT);
    mesh.colored_vertex(mid, egui::Color32::TRANSPARENT);
    mesh.colored_vertex(r.left_bottom(), from);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(mesh);
    p.with_clip_rect(r.intersect(p.clip_rect())).text(
        pos2(r.min.x + 12.0, r.center().y),
        Align2::LEFT_CENTER,
        &row.chain,
        t::small(),
        t::MUTED,
    );
}

/// The text a galley shows (cut, it ends in the ellipsis).
fn shown(g: &egui::Galley) -> String {
    g.rows
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| g.chr))
        .collect()
}
