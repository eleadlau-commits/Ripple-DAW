//! A head's second and third rows (the page's fillHead): the volume and pan knobs (following
//! their automation as the song plays; turned by hand they override it, or, with the
//! Automation Arm on while recording, write it), Live's monitor switch (In, Auto, Off), the
//! interface input the track records (gaps-found 7: by name, picked from a menu), and in
//! automation mode the parameter its lane shows. The return tracks' and the master's rows
//! (`returns.rs`) use the same knobs and picker.

use egui::{pos2, vec2, Align2, CornerRadius, Id, Pos2, Rect, Role, Sense, Stroke, StrokeKind};
use egui::{Ui, WidgetInfo};
use ripple_song::json::Value;
use ripple_song::Song;

use super::{obj, Action, Arrange, LiveTarget};
use crate::automation::{self, env};
use crate::knob::{self, Knob, Turn};
use crate::mirror::TrackRow;
use crate::tokens as t;

/// A knob's size.
pub const KNOB: f32 = 20.0;
/// The second row's middle below a head's top, and the third's.
pub const ROW2: f32 = 38.0;
pub const ROW3: f32 = 58.0;

/// What a head reads besides its track.
pub struct HeadCtx<'a> {
    pub song: &'a Song,
    pub version: u64,
    /// The playhead (s).
    pub playhead: f64,
    pub recording: bool,
    pub enabled: bool,
    /// How many return tracks the song has.
    pub returns: usize,
}

/// Which mixer knob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Which {
    Volume,
    Pan,
}

impl Which {
    fn key_name(self) -> &'static str {
        match self {
            Which::Volume => "volume",
            Which::Pan => "pan",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Which::Volume => "gain",
            Which::Pan => "pan",
        }
    }
}

/// The command that sets an owner's mixer field: a track's `setTrack`, a return's
/// `setReturn`, the master's `setMaster`.
pub fn set_mixer(lane: usize, key: &str, v: Value, label: &str) -> Value {
    let changes = obj(&[(key, v)]);
    if lane == automation::MASTER_LANE {
        obj(&[
            ("cmd", "setMaster".into()),
            ("changes", changes),
            ("label", label.into()),
        ])
    } else if lane >= automation::RETURN_LANE {
        obj(&[
            ("cmd", "setReturn".into()),
            ("index", Value::Num((lane - automation::RETURN_LANE) as f64)),
            ("changes", changes),
            ("label", label.into()),
        ])
    } else {
        obj(&[
            ("cmd", "setTrack".into()),
            ("lane", Value::Num(lane as f64)),
            ("changes", changes),
            ("label", label.into()),
        ])
    }
}

fn live_target(lane: usize, which: Which) -> LiveTarget {
    match which {
        Which::Volume if lane == automation::MASTER_LANE => LiveTarget::MasterGain,
        Which::Volume => LiveTarget::Gain(lane),
        Which::Pan => LiveTarget::Pan(lane),
    }
}

/// One of an owner's mixer knobs at `centre`: `set` is its value as set (linear gain, or pan
/// -1..1). Turned, the engine hears it live; let go, its command (or the pass written).
#[allow(clippy::too_many_arguments)]
pub fn mixer_knob(
    ui: &mut Ui,
    a: &mut Arrange,
    lane: usize,
    which: Which,
    set: f64,
    centre: Pos2,
    clip: Rect,
    ctx: &HeadCtx<'_>,
    out: &mut Vec<Action>,
) {
    let key = which.key();
    let points = a.auto.points(ctx.song, ctx.version, lane, key);
    let overridden = a.auto.overridden(lane, key);
    let writing = a
        .auto
        .pass
        .as_ref()
        .is_some_and(|p| p.lane == lane && p.key == key);
    // As shown: held by hand, else the envelope's value where the song plays, else as set.
    let shown = match a.held {
        Some((l, k, v)) if l == lane && k == key => v,
        _ if !points.is_empty() && !overridden && !writing => {
            env::value_at(&points, ctx.playhead).unwrap_or(set)
        }
        _ => set,
    };
    let (name, value, min, max, per, sideways, centred, text) = match which {
        Which::Volume => {
            let db = knob::to_db(shown);
            (
                "Volume",
                db,
                -70.0,
                if lane >= automation::RETURN_LANE {
                    6.0
                } else {
                    12.0
                },
                0.25,
                false,
                false,
                knob::db_text(db),
            )
        }
        Which::Pan => (
            "Pan",
            shown * 50.0,
            -50.0,
            50.0,
            0.5,
            true,
            true,
            knob::pan_text(shown * 50.0),
        ),
    };
    let rect = Rect::from_center_size(centre, vec2(KNOB, KNOB));
    if !clip.intersects(rect) {
        return;
    }
    let k = Knob {
        name,
        value,
        min,
        max,
        reset: 0.0,
        per_point: per,
        sideways,
        centred,
        text,
        automated: !points.is_empty(),
        overridden,
    };
    let (kr, turn) = knob::knob(
        ui,
        rect.intersect(clip),
        Id::unique(("head-knob", lane, key)),
        &k,
        ctx.enabled,
    );
    crate::midimap::mark_resp(ui, &kr, || {
        if lane == automation::MASTER_LANE {
            "master:gain".into()
        } else {
            format!("track:{lane}:{key}")
        }
    });
    let to_song = |v: f64| match which {
        Which::Volume => knob::from_db(v),
        Which::Pan => (v.round() / 50.0).clamp(-1.0, 1.0),
    };
    let target = live_target(lane, which);
    let (u, done) = match turn {
        Turn::None => return,
        Turn::Moved(v) => (to_song(v), false),
        Turn::Done(v) => (to_song(v), true),
    };
    if ctx.recording && a.auto.armed {
        // Written as automation while recording (Live's touch): the envelope stops playing
        // while the hand writes it.
        if !writing {
            a.auto.pass = Some(automation::Pass {
                lane,
                key: key.to_string(),
                before: shown,
                t0: ctx.playhead,
                written: Vec::new(),
            });
            if !points.is_empty() && !overridden {
                out.push(Action::Override(lane, Some(key.into()), true));
            }
        }
        if let Some(p) = a.auto.pass.as_mut() {
            p.written.push((ctx.playhead, u));
        }
    } else if !points.is_empty() && !overridden {
        // Moved by hand: its automation is overridden until Re-enable Automation.
        a.auto.overrides.insert((lane, key.to_string()));
        out.push(Action::Override(lane, Some(key.into()), true));
        out.push(Action::Status(format!(
            "{name} is automated: moving it overrides the automation (Re-enable Automation plays it again)"
        )));
    }
    out.push(Action::Live(target.clone(), u));
    if !done {
        a.held = Some((lane, key, u));
        return;
    }
    a.held = None;
    match a.auto.pass.take() {
        Some(p) if p.lane == lane && p.key == key => {
            let written =
                env::write_pass(&points, &p.written, key, p.t0, ctx.playhead, Some(p.before));
            out.push(Action::Apply(automation::set_command(
                lane,
                key,
                &written,
                "Record automation",
            )));
            if !a.auto.overridden(lane, key) {
                out.push(Action::Override(lane, Some(key.into()), false));
            }
            a.auto.set_key(lane, key);
        }
        other => {
            a.auto.pass = other;
            let label = match (lane, which) {
                (automation::MASTER_LANE, _) => "Master volume".to_string(),
                (l, w) if l >= automation::RETURN_LANE => format!("Return {}", w.key_name()),
                _ => name.to_string(),
            };
            out.push(Action::Apply(set_mixer(lane, key, Value::Num(u), &label)));
        }
    }
    out.push(Action::EndLive(target));
}

/// A small text button (a monitor mode, the input, the picker): lit when `on`.
#[allow(clippy::too_many_arguments)]
pub fn chip(
    ui: &mut Ui,
    rect: Rect,
    clip: Rect,
    id: Id,
    name: &str,
    text: &str,
    on: bool,
    warn: bool,
) -> egui::Response {
    let r = ui.interact(rect.intersect(clip), id, Sense::click());
    r.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Button, true, name);
        i.selected = Some(on);
        i.current_text_value = Some(text.to_string());
        i
    });
    r.ctx.accesskit_node_builder(r.id, |b| b.set_selected(on));
    let p = ui.painter().with_clip_rect(clip);
    let (fill, stroke, fg) = if on {
        (t::MONITOR, t::MONITOR, t::ON_ACCENT)
    } else if r.hovered() {
        (t::PANEL_2, t::LINE_HOVER, t::TEXT)
    } else {
        (t::PANEL_2, if warn { t::RECORD } else { t::LINE }, t::MUTED)
    };
    p.rect(
        rect,
        CornerRadius::same(t::RADIUS_CHIP),
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    p.with_clip_rect(rect.shrink2(vec2(2.0, 0.0)).intersect(clip))
        .text(
            pos2(rect.min.x + 4.0, rect.center().y),
            Align2::LEFT_CENTER,
            text,
            t::small(),
            fg,
        );
    r
}

/// The parameter picker's button (automation mode): the lane's parameter by name.
#[allow(clippy::too_many_arguments)]
pub fn picker_button(
    ui: &mut Ui,
    a: &mut Arrange,
    lane: usize,
    saved: Option<&Value>,
    rect: Rect,
    clip: Rect,
    enabled: bool,
) {
    let key = a.auto.key(lane).to_string();
    let name = automation::auto_name(saved, &key);
    let r = chip(
        ui,
        rect,
        clip,
        Id::unique(("auto-picker", lane)),
        "Automation parameter",
        &name,
        false,
        false,
    );
    // Its menu's arrow.
    let c = pos2(rect.max.x - 8.0, rect.center().y);
    if clip.contains(c) {
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                pos2(c.x - 3.5, c.y - 2.0),
                pos2(c.x + 3.5, c.y - 2.0),
                pos2(c.x, c.y + 2.5),
            ],
            t::MUTED,
            Stroke::NONE,
        ));
    }
    let r = r.on_hover_text("The parameter this lane's automation shows");
    if enabled && r.clicked() {
        a.auto.picker = if a.auto.picker == Some(lane) {
            None
        } else {
            Some(lane)
        };
        a.auto.picker_opened = true;
        a.auto.picker_at = rect.left_bottom();
    }
}

/// A track head's second and third rows.
#[allow(clippy::too_many_arguments)]
pub(super) fn controls(
    ui: &mut Ui,
    a: &mut Arrange,
    tr: &TrackRow,
    rect: Rect,
    clip: Rect,
    x0: f32,
    ctx: &HeadCtx<'_>,
    out: &mut Vec<Action>,
) {
    let lane = tr.lane;
    let h = rect.height();
    if h >= 50.0 {
        let y = rect.min.y + ROW2;
        let mut x = x0 + KNOB / 2.0;
        mixer_knob(
            ui,
            a,
            lane,
            Which::Volume,
            tr.gain,
            pos2(x, y),
            clip,
            ctx,
            out,
        );
        x += KNOB + 6.0;
        mixer_knob(ui, a, lane, Which::Pan, tr.pan, pos2(x, y), clip, ctx, out);
        x += KNOB / 2.0 + 8.0;
        // Live's monitor switch (not on a group).
        if !tr.group {
            for (mode, text) in [("in", "In"), ("auto", "Auto"), ("off", "Off")] {
                let w = if mode == "auto" { 32.0 } else { 24.0 };
                let r = Rect::from_min_size(pos2(x, y - 8.0), vec2(w, 16.0));
                let on = tr.monitor == mode;
                let resp = chip(
                    ui,
                    r,
                    clip,
                    Id::unique(("head-monitor", mode, lane)),
                    &format!("Monitor {text}"),
                    text,
                    on,
                    false,
                );
                if ctx.enabled && resp.clicked() && !on {
                    out.push(Action::Apply(obj(&[
                        ("cmd", "setTrack".into()),
                        ("lane", Value::Num(lane as f64)),
                        ("changes", obj(&[("monitor", mode.into())])),
                        ("label", format!("Monitor {text}").into()),
                    ])));
                    out.push(Action::Listen(lane));
                }
                x += w;
            }
            x += 6.0;
        }
        // What an audio track records: the interface's input by name.
        if !tr.group && !tr.instrument {
            let w = (rect.max.x - 8.0 - x).max(0.0);
            if w >= 28.0 {
                let r = Rect::from_min_size(pos2(x, y - 8.0), vec2(w, 16.0));
                let (text, missing) = match tr.input {
                    Some((ch, st)) => {
                        let known = a.inputs.iter().find(|i| i.channel == ch && i.stereo == st);
                        (
                            known.map_or_else(|| input_name(ch, st), |i| i.name.clone()),
                            !a.inputs.is_empty() && known.is_none(),
                        )
                    }
                    None => ("Other".to_string(), false),
                };
                let resp = chip(
                    ui,
                    r,
                    clip,
                    Id::unique(("head-input", lane)),
                    "Record input",
                    &text,
                    false,
                    missing,
                );
                let resp = resp.on_hover_text(if tr.input.is_none() {
                    "Records another source (Audio From, in the mixer): pick an input to record the audio interface"
                } else if missing {
                    "This input isn't open on the audio interface: pick another, or the driver again in Audio setup"
                } else {
                    "The audio interface's input this track records and monitors"
                });
                if ctx.enabled && resp.clicked() {
                    a.input_menu = if a.input_menu == Some(lane) {
                        None
                    } else {
                        Some(lane)
                    };
                    a.input_menu_opened = true;
                    a.input_at = r.left_bottom();
                }
            }
        }
    }
    if a.auto.on && h >= 68.0 {
        let r = Rect::from_min_max(
            pos2(x0, rect.min.y + ROW3 - 8.0),
            pos2(rect.max.x - 8.0, rect.min.y + ROW3 + 8.0),
        );
        let saved = a.auto.saved(ctx.song, ctx.version, lane);
        picker_button(ui, a, lane, saved, r, clip, ctx.enabled);
    }
}

/// An input's name with no interface open ("In 1", "In 1+2").
pub fn input_name(ch: u16, stereo: bool) -> String {
    if stereo {
        format!("In {}+{}", ch + 1, ch + 2)
    } else {
        format!("In {}", ch + 1)
    }
}

/// The open parameter picker: the lane's parameters in groups (an envelope marked •); a pick
/// shows it on the lane.
pub(super) fn picker_ui(ui: &mut Ui, a: &mut Arrange, ctx: &HeadCtx<'_>) {
    let Some(lane) = a.auto.picker else {
        return;
    };
    if !a.auto.on {
        a.auto.picker = None;
        return;
    }
    let saved = a.auto.saved(ctx.song, ctx.version, lane);
    let current = a.auto.key(lane).to_string();
    let groups = automation::lane_params(saved, lane, ctx.returns, &current);
    let mut pick = None;
    let area = egui::Area::new(Id::unique("auto-picker-menu"))
        .fixed_pos(a.auto.picker_at)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::LINE))
                .corner_radius(CornerRadius::same(t::RADIUS_FIELD))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_min_width(200.0);
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for (group, list) in &groups {
                                ui.label(
                                    egui::RichText::new(group).font(t::small()).color(t::QUIET),
                                );
                                for p in list {
                                    let text = if p.automated {
                                        format!("{} •", p.name)
                                    } else {
                                        p.name.clone()
                                    };
                                    let b = ui.add(egui::Button::selectable(
                                        p.key == current,
                                        egui::RichText::new(text).font(t::small()),
                                    ));
                                    b.widget_info(|| {
                                        WidgetInfo::labeled(Role::Button, true, &p.name)
                                    });
                                    if b.clicked() {
                                        pick = Some(p.key.clone());
                                    }
                                }
                            }
                        });
                });
        });
    let fresh = std::mem::take(&mut a.auto.picker_opened);
    if let Some(k) = pick {
        a.auto.set_key(lane, &k);
        a.auto.picker = None;
    } else if (!fresh && area.response.clicked_elsewhere())
        || ui.input(|i| i.key_pressed(egui::Key::Escape))
    {
        a.auto.picker = None;
    }
}

/// The open record-input menu: each input of the interface alone, then each pair.
pub(super) fn input_menu_ui(
    ui: &mut Ui,
    a: &mut Arrange,
    tracks: &[TrackRow],
    out: &mut Vec<Action>,
) {
    let at = a.input_at;
    let Some(lane) = a.input_menu else {
        return;
    };
    let Some(tr) = tracks.get(lane) else {
        a.input_menu = None;
        return;
    };
    let choices = if a.inputs.is_empty() {
        // No interface open: the first pair's names, to pick ahead of it.
        vec![
            super::InputChoice {
                channel: 0,
                stereo: false,
                name: input_name(0, false),
            },
            super::InputChoice {
                channel: 1,
                stereo: false,
                name: input_name(1, false),
            },
            super::InputChoice {
                channel: 0,
                stereo: true,
                name: input_name(0, true),
            },
        ]
    } else {
        a.inputs.clone()
    };
    let mut pick = None;
    let area = egui::Area::new(Id::unique("head-input-menu"))
        .fixed_pos(at)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::LINE))
                .corner_radius(CornerRadius::same(t::RADIUS_FIELD))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_min_width(160.0);
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for c in &choices {
                                let on = tr.input == Some((c.channel, c.stereo));
                                let b = ui.add(egui::Button::selectable(
                                    on,
                                    egui::RichText::new(&c.name).font(t::small()),
                                ));
                                b.widget_info(|| WidgetInfo::labeled(Role::Button, true, &c.name));
                                if b.clicked() {
                                    pick = Some(c.clone());
                                }
                            }
                        });
                });
        });
    let fresh = std::mem::take(&mut a.input_menu_opened);
    if let Some(c) = pick {
        a.input_menu = None;
        if tr.input != Some((c.channel, c.stereo)) {
            out.push(Action::Apply(obj(&[
                ("cmd", "setTrack".into()),
                ("lane", Value::Num(lane as f64)),
                (
                    "changes",
                    obj(&[(
                        "input",
                        obj(&[
                            ("from", Value::Null),
                            ("out", Value::Null),
                            ("channel", Value::Num(c.channel as f64)),
                            ("stereo", Value::Bool(c.stereo)),
                        ]),
                    )]),
                ),
                ("label", "Audio From".into()),
            ])));
            out.push(Action::Listen(lane));
        }
    } else if (!fresh && area.response.clicked_elsewhere())
        || ui.input(|i| i.key_pressed(egui::Key::Escape))
    {
        a.input_menu = None;
    }
}
