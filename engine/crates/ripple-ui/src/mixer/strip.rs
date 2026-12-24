//! One channel strip, top to bottom as the page's (mixer.js strip): its name (click: its
//! devices show below; the group it plays into along its top), Performance Impact, In/Out
//! (Audio or MIDI From, the tap, Audio To, Live's monitor switch, MIDI To, Track Delay), the
//! sends (a row per return, so they line up across strips; dials or sliders; P: before the
//! fader), pan, the fader with its meter, the volume, the track activator (its number: lit
//! while it plays), Solo and Arm (the master's Unsolo), and the crossfader's A and B (the
//! master's crossfader).

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Id, Rect, Response, Role, Sense, Stroke};
use egui::{StrokeKind, Ui, WidgetInfo};
use ripple_song::json::Value;
use ripple_song::{Obj, Song};

use super::fader::{self, Level, ValueBox};
use super::model::{self, Choice, Input, Kind, Model, Strip, LETTERS, SEND_KEYS};
use super::view::{self, MixView};
use super::{Route, RouteMenu};
use crate::arrange::select::Pick;
use crate::arrange::{obj, Action, Arrange, LiveTarget};
use crate::automation::{self, env, MASTER_LANE};
use crate::knob::{self, Turn};
use crate::tokens as t;

/// What a strip reads and where it writes what it asks.
pub(crate) struct Cx<'a> {
    pub a: &'a mut Arrange,
    pub selected: &'a mut usize,
    pub model: &'a Model,
    pub song: &'a Song,
    pub version: u64,
    pub playhead: f64,
    pub recording: bool,
    pub enabled: bool,
    /// The interface's pairs past 1/2.
    pub ext: u32,
    /// N7f: Cue Out, this computer's (0: 1/2).
    pub cue: u8,
    /// Link Audio is offered (the desktop engine).
    pub link: bool,
    pub inputs: &'a [Input],
    pub out: Vec<Action>,
    /// The sections drawn this frame (a right-click finds the one under it).
    pub sections: Vec<(Rect, &'static str)>,
}

/// What the strips keep between frames.
#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    /// A control held: (lane, key, value as the song takes it), until the song has it.
    pub held: Option<(usize, &'static str, f64)>,
    /// The Track Delay being typed: (lane, text).
    pub delay_edit: Option<(usize, String)>,
    pub route: Option<RouteMenu>,
    /// N7f: a Cue Out picked from its menu, for the mixer's look to keep.
    pub cue_pick: Option<u8>,
    /// N7f: what the Device Slots asked (the Workspace does it), and a slot being dragged:
    /// (lane, device, the row it would land before).
    pub slot_acts: Vec<super::slots::SlotAct>,
    pub slot_drag: Option<(usize, String, Option<usize>)>,
}

/// A row's height in In/Out and the sends.
const ROW: f32 = 20.0;
const NAME_H: f32 = 30.0;
const GAP: f32 = 4.0;
/// The shortest fader (the page's MIN_TRAVEL).
const MIN_TRAVEL: f32 = 60.0;

/// Where the parts of every strip go (the same for all, so the rows line up).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    impact: Option<f32>,
    /// N7f: Device Slots: where, and how many rows.
    slots: Option<(f32, usize)>,
    io: Option<(f32, usize)>,
    sends: Option<(f32, usize)>,
    pan: f32,
    fader: (f32, f32),
    vol: f32,
    buttons: f32,
    xfade: Option<f32>,
}

/// How many In/Out rows a strip has.
fn io_rows(s: &Strip) -> usize {
    match s.kind {
        // N7f: Cue Out under Audio To (with an interface of more than two outputs).
        Kind::Master => 3,
        Kind::Return(_) | Kind::Group => 3,
        Kind::Track if s.instrument => 5,
        Kind::Track => 4 + usize::from(!model::taps(s).is_empty()),
    }
}

impl Layout {
    pub fn of(v: &MixView, m: &Model, loads: bool, height: f32) -> Layout {
        let mut y = NAME_H + GAP;
        let impact = (v.shows("impact") && loads).then(|| {
            let at = y;
            y += 8.0 + GAP;
            at
        });
        let slots = v.shows("slots").then(|| {
            let rows = super::slots::rows(m);
            let at = y;
            y += rows as f32 * super::slots::ROW_H + 4.0 + GAP;
            (at, rows)
        });
        let io = v.shows("io").then(|| {
            let rows = m
                .tracks
                .iter()
                .filter(|s| !s.hidden)
                .chain(m.returns.iter())
                .chain(m.master.iter())
                .map(io_rows)
                .max()
                .unwrap_or(2);
            let at = y;
            y += rows as f32 * ROW + GAP;
            (at, rows)
        });
        let sends = (v.shows("sends") && !m.returns.is_empty() && !m.returns_hidden).then(|| {
            let at = y;
            y += m.returns.len() as f32 * ROW + GAP + 2.0;
            (at, m.returns.len())
        });
        let pan = y;
        y += ROW + GAP;
        // From the foot up: the crossfader, the buttons, the volume; the fader takes the rest.
        let mut foot = height - 6.0;
        let xfade = v.shows("xfade").then(|| {
            foot -= 18.0;
            let at = foot;
            foot -= GAP;
            at
        });
        foot -= 22.0;
        let buttons = foot;
        foot -= GAP + 18.0;
        let vol = foot;
        foot -= GAP;
        let fader = (y, (foot - y).max(MIN_TRAVEL + fader::THUMB.y));
        Layout {
            impact,
            slots,
            io,
            sends,
            pan,
            fader,
            vol,
            buttons,
            xfade,
        }
    }
}

/// A chip's look (a route's menu, a button): its text, hovered, lit in `color`.
pub(crate) fn chip_paint(
    ui: &Ui,
    rect: Rect,
    clip: Rect,
    text: &str,
    hot: bool,
    on: bool,
    color: Color32,
) {
    let p = ui.painter().with_clip_rect(clip);
    let (fill, stroke, fg) = if on {
        (color, color, t::ON_ACCENT)
    } else if hot {
        (t::PANEL_2, t::LINE_HOVER, t::TEXT)
    } else {
        (t::PANEL_2, t::LINE, t::MUTED)
    };
    p.rect(
        rect,
        CornerRadius::same(t::RADIUS_CHIP + 1),
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    if text == "●" {
        // Arm's dot, drawn (not every font has the glyph).
        p.circle_filled(rect.center(), 4.0, if on { fg } else { t::RECORD });
        return;
    }
    // A narrow chip (the monitor switch's) keeps its text whole where it can.
    let pad = if rect.width() < 32.0 { 2.0 } else { 6.0 };
    let g = crate::widgets::elided(ui, text, rect.width() - pad, fg);
    p.galley(
        pos2(
            rect.center().x - g.size().x / 2.0,
            rect.center().y - g.size().y / 2.0,
        ),
        g,
        fg,
    );
}

/// A button on a strip: its AccessKit name, lit (`on`) in `color`.
#[allow(clippy::too_many_arguments)]
fn button(
    ui: &mut Ui,
    rect: Rect,
    clip: Rect,
    id: Id,
    name: &str,
    text: &str,
    on: bool,
    color: Color32,
    enabled: bool,
) -> Response {
    let r = ui.interact(
        rect.intersect(clip),
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    r.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Button, enabled, name);
        i.selected = Some(on);
        i
    });
    r.ctx.accesskit_node_builder(r.id, |b| b.set_selected(on));
    chip_paint(ui, rect, clip, text, r.hovered() && enabled, on, color);
    r
}

/// A route's chip: what is chosen, and a caret; clicked, its menu.
#[allow(clippy::too_many_arguments)]
fn route_chip(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    st: &mut State,
    rect: Rect,
    clip: Rect,
    lane: usize,
    which: Route,
    name: &str,
    text: &str,
) {
    let id = Id::unique(("mixer-route", lane, which as u8));
    let r = ui.interact(rect.intersect(clip), id, Sense::click());
    r.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::ComboBox, cx.enabled, name);
        i.current_text_value = Some(text.to_string());
        i
    });
    // Its tooltip only while no route menu is open (it would sit over the menu).
    let r = if st.route.is_none() {
        crate::widgets::hover_text(r, || format!("{name}: {text}"))
    } else {
        r
    };
    let p = ui.painter().with_clip_rect(clip);
    p.rect(
        rect,
        CornerRadius::same(t::RADIUS_CHIP + 1),
        t::SUNKEN,
        Stroke::new(1.0, if r.hovered() { t::LINE_HOVER } else { t::LINE }),
        StrokeKind::Inside,
    );
    let g = crate::widgets::elided(ui, text, rect.width() - 16.0, t::TEXT);
    p.galley(
        pos2(rect.min.x + 4.0, rect.center().y - g.size().y / 2.0),
        g,
        t::TEXT,
    );
    crate::widgets::caret(&p, pos2(rect.max.x - 6.0, rect.center().y), t::MUTED);
    if cx.enabled && r.clicked() {
        let same = st
            .route
            .as_ref()
            .is_some_and(|m| m.lane == lane && m.which == which);
        st.route = (!same).then(|| RouteMenu {
            lane,
            which,
            at: rect.left_bottom(),
            fresh: true,
        });
    }
}

/// A row's small label on the left ("In", "Out").
fn row_label(ui: &Ui, rect: Rect, text: &str) {
    ui.painter().text(
        pos2(rect.min.x, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        t::tiny(),
        t::MUTED,
    );
}

/// The command that sets a strip's mixer field(s).
fn set_cmd(s: &Strip, changes: Obj, label: &str) -> Value {
    let mut c = Obj::new();
    match s.kind {
        Kind::Master => {
            c.insert("cmd", "setMaster");
        }
        Kind::Return(r) => {
            c.insert("cmd", "setReturn");
            c.insert("index", Value::Num(r as f64));
        }
        _ => {
            c.insert("cmd", "setTrack");
            c.insert("lane", Value::Num(s.lane as f64));
        }
    }
    c.insert("changes", Value::Obj(changes));
    c.insert("label", label);
    Value::Obj(c)
}

fn one(k: &str, v: Value) -> Obj {
    let mut o = Obj::new();
    o.insert(k, v);
    o
}

/// A control's value as shown: held by hand, else its envelope's where the song plays, else
/// as set; and whether it is automated, overridden, being written.
struct Shown {
    value: f64,
    points: std::rc::Rc<Vec<env::Point>>,
    overridden: bool,
}

fn shown(cx: &mut Cx<'_>, st: &State, lane: usize, key: &'static str, set: f64) -> Shown {
    let points = cx.a.auto.points(cx.song, cx.version, lane, key);
    let overridden = cx.a.auto.overridden(lane, key);
    let writing = cx.a.auto.writing(lane, key);
    let value = match st.held {
        Some((l, k, v)) if l == lane && k == key => v,
        _ if writing => cx.a.auto.written_value(lane, key).unwrap_or(set),
        _ if !points.is_empty() && !overridden && !writing => {
            env::value_at(&points, cx.playhead).unwrap_or(set)
        }
        _ => set,
    };
    Shown {
        value,
        points,
        overridden,
    }
}

/// A control moved to `u` (as the song takes it; `done`: let go): heard live, written as
/// automation while recording with the Automation Arm on, an automated one overridden, and
/// let go, its command (`commit`) as one undo step. The heads' knobs' rules (head.rs).
#[allow(clippy::too_many_arguments)]
fn turned(
    cx: &mut Cx<'_>,
    st: &mut State,
    lane: usize,
    key: &'static str,
    sh: &Shown,
    u: f64,
    done: bool,
    target: LiveTarget,
    name: &str,
    commit: impl FnOnce(f64) -> Value,
) {
    let c = automation::rec::Control {
        lane,
        key,
        points: &sh.points,
        shown: sh.value,
        playhead: cx.playhead,
        recording: cx.recording,
        target: Some(target.clone()),
        name,
    };
    match cx.a.auto.turned(&c, u, done, 0.0, &mut cx.out) {
        automation::rec::Outcome::Held => st.held = Some((lane, key, u)),
        automation::rec::Outcome::Written | automation::rec::Outcome::Latched => st.held = None,
        automation::rec::Outcome::Commit => {
            st.held = None;
            cx.out.push(Action::Apply(commit(u)));
            cx.out.push(Action::EndLive(target));
        }
    }
}

/// Picks the strip: a track's devices show below (and it is the focused track); a return's
/// or the master's chain shows.
fn select(cx: &mut Cx<'_>, s: &Strip) {
    cx.a.sel.clear();
    match s.kind {
        Kind::Track | Kind::Group => {
            cx.a.row = None;
            cx.a.pick(cx.selected, s.lane, Pick::Only);
        }
        _ => cx.a.row = Some(s.lane),
    }
}

fn is_selected(cx: &Cx<'_>, s: &Strip) -> bool {
    match s.kind {
        Kind::Track | Kind::Group => cx.a.row.is_none() && *cx.selected == s.lane,
        _ => cx.a.row == Some(s.lane),
    }
}

/// Draws strip `s` in `rect` (clipped to `clip`) and reads its controls.
#[allow(clippy::too_many_arguments)]
pub(crate) fn strip(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    st: &mut State,
    mv: &mut MixView,
    s: &Strip,
    rect: Rect,
    clip: Rect,
    lay: &Layout,
    levels: &[Level],
    load: Option<f32>,
) {
    let enabled = cx.enabled;
    let lane = s.lane;
    let sel = is_selected(cx, s);
    let label = s.label();
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), NAME_H));
    let hr = ui.interact(
        head.intersect(clip),
        Id::unique(("mixer-strip", lane)),
        Sense::click(),
    );
    hr.widget_info(|| WidgetInfo::labeled(Role::Group, true, &label));
    hr.ctx
        .accesskit_node_builder(hr.id, |b| b.set_selected(sel));
    let hr = crate::widgets::hover_text(hr, || format!("{}: click to show its devices", s.title()));
    if enabled && hr.clicked() {
        select(cx, s);
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .id_salt(("mixer-strip-ui", lane))
            .accessibility_parent(hr.id),
    );
    let ui = &mut child;
    let p = ui.painter().with_clip_rect(clip);
    let face = match s.kind {
        _ if sel => t::STRIP_SEL,
        Kind::Group => t::STRIP_GROUP,
        Kind::Master => t::STRIP_MASTER,
        _ => t::STRIP,
    };
    p.rect(
        rect,
        CornerRadius::same(t::RADIUS_STRIP),
        face,
        Stroke::new(
            1.0,
            if sel {
                s.color.gamma_multiply(0.7)
            } else {
                t::LINE
            },
        ),
        StrokeKind::Inside,
    );
    // The name, on its colour; the group it plays into along the top.
    let name_bg = Rect::from_min_max(
        rect.min + vec2(1.0, 1.0),
        pos2(rect.max.x - 1.0, head.max.y),
    );
    p.rect_filled(
        name_bg,
        CornerRadius {
            nw: t::RADIUS_STRIP - 1,
            ne: t::RADIUS_STRIP - 1,
            sw: 0,
            se: 0,
        },
        s.color.gamma_multiply(0.14),
    );
    if let Some(g) = s.group_color {
        p.rect_filled(
            Rect::from_min_size(rect.min + vec2(4.0, 1.0), vec2(rect.width() - 8.0, 3.0)),
            CornerRadius::same(1),
            g,
        );
    }
    p.rect_filled(
        Rect::from_min_size(rect.min + vec2(6.0, 7.0), vec2(rect.width() - 12.0, 3.0)),
        CornerRadius::same(1),
        s.color,
    );
    let g = crate::widgets::elided(ui, &s.title(), rect.width() - 12.0, t::TEXT);
    p.galley(pos2(rect.min.x + 6.0, rect.min.y + 13.0), g, t::TEXT);
    p.hline(
        rect.min.x + 1.0..=rect.max.x - 1.0,
        head.max.y,
        Stroke::new(1.0, t::LINE),
    );

    let x0 = rect.min.x + 6.0;
    let x1 = rect.max.x - 6.0;
    let inner_w = x1 - x0;
    let y = |dy: f32| rect.min.y + dy;

    // Performance Impact.
    if let (Some(at), Some(ld)) = (lay.impact, load) {
        let r = Rect::from_min_max(pos2(x0, y(at)), pos2(x1, y(at) + 8.0));
        cx.sections.push((r.expand(2.0), "impact"));
        if r.intersects(clip) {
            fader::impact(ui, r, Id::unique(("mixer-impact", lane)), ld);
        }
    }

    // N7f: Device Slots.
    if let Some((at, rows)) = lay.slots {
        let sec = Rect::from_min_max(
            pos2(x0, y(at)),
            pos2(x1, y(at) + rows as f32 * super::slots::ROW_H + 4.0),
        );
        cx.sections.push((sec, "slots"));
        if sec.intersects(clip) {
            super::slots::show(ui, cx, st, s, sec, clip, rows);
        }
    }

    // In/Out.
    if let Some((at, rows)) = lay.io {
        let sec = Rect::from_min_max(pos2(x0, y(at)), pos2(x1, y(at) + rows as f32 * ROW));
        cx.sections.push((sec, "io"));
        io(ui, cx, st, mv, s, sec, clip);
    }

    // The sends.
    if let Some((at, n)) = lay.sends {
        let sec = Rect::from_min_max(pos2(x0, y(at)), pos2(x1, y(at) + n as f32 * ROW + 2.0));
        cx.sections.push((sec, "sends"));
        p.hline(x0..=x1, sec.min.y, Stroke::new(1.0, t::LANE_SEP));
        for (r, ret) in cx.model.returns.iter().enumerate().take(n) {
            if !s.sends_to(r) {
                continue;
            }
            let ry = sec.min.y + 2.0 + r as f32 * ROW;
            let row = Rect::from_min_max(pos2(x0, ry + 1.0), pos2(x1, ry + ROW - 2.0));
            if row.intersects(clip) {
                send(ui, cx, st, mv, s, r, ret, row, clip);
            }
        }
    }

    // Pan.
    if s.kind != Kind::Master {
        let r = Rect::from_min_max(
            pos2(x0 + 4.0, y(lay.pan)),
            pos2(x1 - 4.0, y(lay.pan) + 18.0),
        );
        if r.intersects(clip) {
            let sh = shown(cx, st, lane, "pan", s.pan);
            let p50 = sh.value * 50.0;
            let text = knob::pan_text(p50);
            let b = ValueBox {
                name: "Pan",
                value: p50,
                min: -50.0,
                max: 50.0,
                reset: 0.0,
                per_point: 0.5,
                sideways: true,
                text: &text,
                fill: None,
                color: s.color,
                automated: !sh.points.is_empty(),
                overridden: sh.overridden,
            };
            let (pr, turn) = fader::value_box(
                ui,
                r.intersect(clip),
                Id::unique(("mixer-pan", lane)),
                &b,
                enabled,
            );
            crate::midimap::mark_resp(ui, &pr, || format!("track:{lane}:pan"));
            let (u, done) = match turn {
                Turn::None => (None, false),
                Turn::Moved(v) => (Some(v), false),
                Turn::Done(v) => (Some(v), true),
            };
            if let Some(v) = u {
                let u = (v.round() / 50.0).clamp(-1.0, 1.0);
                let label = if matches!(s.kind, Kind::Return(_)) {
                    "Return pan"
                } else {
                    "Pan"
                };
                turned(
                    cx,
                    st,
                    lane,
                    "pan",
                    &sh,
                    u,
                    done,
                    LiveTarget::Pan(lane),
                    "Pan",
                    |u| set_cmd(s, one("pan", Value::Num(u)), label),
                );
            }
        }
    }

    // The fader, its meter, the volume.
    let sh = shown(cx, st, lane, "gain", s.gain);
    let db = knob::to_db(sh.value);
    let (fy, fh) = lay.fader;
    let fr = Rect::from_min_size(pos2(rect.center().x - 28.0, y(fy)), vec2(56.0, fh));
    let target = if s.kind == Kind::Master {
        LiveTarget::MasterGain
    } else {
        LiveTarget::Gain(lane)
    };
    let vol_label = match s.kind {
        Kind::Master => "Master volume",
        Kind::Return(_) => "Return volume",
        _ => "Volume",
    };
    let mut gain_turn = Turn::None;
    if fr.intersects(clip) {
        let (fresp, t1) = fader::fader(
            ui,
            fr,
            Id::unique(("mixer-fader", lane)),
            "Volume",
            db,
            levels,
            !sh.points.is_empty(),
            sh.overridden,
            enabled,
        );
        crate::midimap::mark_resp(ui, &fresp, || {
            if s.kind == Kind::Master {
                "master:gain".into()
            } else {
                format!("track:{lane}:gain")
            }
        });
        gain_turn = t1;
    }
    // The meter for AccessKit: the louder channel, dB.
    {
        let lv = levels
            .iter()
            .map(|l| l.peak.level)
            .fold(crate::meter::FLOOR_DB, f32::max);
        let mr = Rect::from_min_size(pos2(fr.center().x + 6.0, fr.min.y), vec2(10.0, fh));
        let m = ui.interact(
            mr.intersect(clip),
            Id::unique(("mixer-meter", lane)),
            Sense::hover(),
        );
        m.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Meter, true, "Level");
            i.value = Some(lv as f64);
            i.current_text_value = Some(if lv <= crate::meter::FLOOR_DB {
                "silent".into()
            } else {
                format!("{lv:.1} dB")
            });
            i
        });
    }
    let vr = Rect::from_min_max(
        pos2(x0 + 4.0, y(lay.vol)),
        pos2(x1 - 4.0, y(lay.vol) + 18.0),
    );
    if vr.intersects(clip) {
        let text = knob::db_text(db);
        let b = ValueBox {
            name: "Volume value",
            value: db,
            min: -70.0,
            max: fader::FADER_MAX_DB,
            reset: 0.0,
            per_point: 0.25,
            sideways: false,
            text: &text,
            fill: None,
            color: s.color,
            automated: !sh.points.is_empty(),
            overridden: sh.overridden,
        };
        let (_, t2) = fader::value_box(
            ui,
            vr.intersect(clip),
            Id::unique(("mixer-vol", lane)),
            &b,
            enabled,
        );
        if t2 != Turn::None {
            gain_turn = t2;
        }
    }
    let (u, done) = match gain_turn {
        Turn::None => (None, false),
        Turn::Moved(v) => (Some(v), false),
        Turn::Done(v) => (Some(v), true),
    };
    if let Some(v) = u {
        let u = knob::from_db(v);
        turned(cx, st, lane, "gain", &sh, u, done, target, "Volume", |u| {
            set_cmd(s, one("gain", Value::Num(u)), vol_label)
        });
    }

    // The buttons.
    let br = Rect::from_min_max(pos2(x0, y(lay.buttons)), pos2(x1, y(lay.buttons) + 22.0));
    if br.intersects(clip) {
        buttons(ui, cx, s, br, clip);
    }

    // The crossfader: A and B, or the master's crossfader.
    if let Some(at) = lay.xfade {
        let r = Rect::from_min_max(pos2(x0, y(at)), pos2(x1, y(at) + 18.0));
        cx.sections.push((r, "xfade"));
        if r.intersects(clip) {
            xfade(ui, cx, st, s, r, clip);
        }
    }
    let _ = inner_w;
}

/// The In/Out rows.
#[allow(clippy::too_many_arguments)]
fn io(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    st: &mut State,
    mv: &mut MixView,
    s: &Strip,
    sec: Rect,
    clip: Rect,
) {
    let lane = s.lane;
    let mut ry = sec.min.y;
    let mut next = || {
        let r = Rect::from_min_max(pos2(sec.min.x, ry + 1.0), pos2(sec.max.x, ry + ROW - 2.0));
        ry += ROW;
        r
    };
    let value_r = |r: Rect| Rect::from_min_max(pos2(r.min.x + 22.0, r.min.y), r.max);
    let m = cx.model;
    // In.
    let r = next();
    row_label(ui, r, if s.instrument { "MIDI" } else { "In" });
    let text = model::input_text(m, s, cx.inputs);
    if s.kind == Kind::Track {
        let name = if s.instrument {
            "MIDI From"
        } else {
            "Audio From"
        };
        route_chip(ui, cx, st, value_r(r), clip, lane, Route::In, name, &text);
    } else {
        static_text(ui, value_r(r), clip, &text);
    }
    // The tap.
    if s.kind == Kind::Track && !model::taps(s).is_empty() {
        let r = next();
        route_chip(
            ui,
            cx,
            st,
            value_r(r),
            clip,
            lane,
            Route::Tap,
            "Audio From tap",
            model::tap_text(s),
        );
    }
    // Out.
    let r = next();
    row_label(ui, r, "Out");
    let text = model::output_text(m, s);
    let routable = match s.kind {
        Kind::Track | Kind::Group => true,
        Kind::Return(_) => cx.ext > 0 || s.ext_out > 0,
        Kind::Master => false,
    };
    if routable {
        route_chip(
            ui,
            cx,
            st,
            value_r(r),
            clip,
            lane,
            Route::Out,
            "Audio To",
            &text,
        );
    } else {
        static_text(ui, value_r(r), clip, &text);
    }
    // N7f: the master's Cue Out (mixer.js: where previews and the metronome play; this
    // computer's setting), with an interface of more than two outputs.
    if s.kind == Kind::Master && cx.ext > 0 {
        let r = next();
        row_label(ui, r, "Cue");
        let text = model::cue_text(cx.cue);
        route_chip(
            ui,
            cx,
            st,
            value_r(r),
            clip,
            lane,
            Route::Cue,
            "Cue Out",
            &text,
        );
    }
    // Live's monitor switch.
    if s.can_monitor() {
        let r = next();
        // The whole row (it has no label): In, Auto and Off whole, not cut short.
        // Shares of the row by how long each word is.
        let mut x = r.min.x;
        for (mode, text, share) in [
            ("in", "In", 0.28),
            ("auto", "Auto", 0.4),
            ("off", "Off", 0.32),
        ] {
            let w = r.width() * share;
            let br = Rect::from_min_size(pos2(x, r.min.y), vec2(w - 1.0, r.height()));
            x += w;
            let on = s.monitor == mode;
            let name = format!("Monitor {text}");
            let b = button(
                ui,
                br,
                clip,
                Id::unique(("mixer-monitor", lane, mode)),
                &name,
                text,
                on,
                t::MONITOR,
                cx.enabled,
            );
            if cx.enabled && b.clicked() && !on {
                cx.out.push(Action::Apply(set_cmd(
                    s,
                    one("monitor", mode.into()),
                    "Monitor",
                )));
                cx.out.push(Action::Listen(lane));
            }
        }
    }
    // MIDI To.
    if s.kind == Kind::Track && s.instrument {
        let r = next();
        row_label(ui, r, "To");
        let text = match s.midi_to.and_then(|l| m.tracks.get(l)) {
            Some(x) => format!("{} {}", x.lane + 1, x.name),
            // "Own instrument" (the menu says it whole); the chip has room for "Own".
            None => "Own".into(),
        };
        route_chip(
            ui,
            cx,
            st,
            value_r(r),
            clip,
            lane,
            Route::MidiTo,
            "MIDI To",
            &text,
        );
    }
    // Track Delay.
    if s.kind != Kind::Master {
        let r = next();
        row_label(ui, r, "Dly");
        delay(ui, cx, st, mv, s, value_r(r), clip);
    }
}

fn static_text(ui: &Ui, r: Rect, clip: Rect, text: &str) {
    let g = crate::widgets::elided(ui, text, r.width(), t::MUTED);
    ui.painter().with_clip_rect(clip).galley(
        pos2(r.min.x + 2.0, r.center().y - g.size().y / 2.0),
        g,
        t::MUTED,
    );
}

/// The Track Delay field and its unit (ms or samples: this computer's setting). Enter or
/// leaving the field sets it (`setTrackDelay`, one undo step), Escape puts it back, Up and
/// Down step it (Shift: ten times as much).
#[allow(clippy::too_many_arguments)]
fn delay(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    st: &mut State,
    mv: &mut MixView,
    s: &Strip,
    r: Rect,
    clip: Rect,
) {
    let lane = s.lane;
    let unit_w = 24.0;
    let fr = Rect::from_min_max(r.min, pos2(r.max.x - unit_w - 2.0, r.max.y));
    let ur = Rect::from_min_max(pos2(r.max.x - unit_w, r.min.y), r.max);
    let samples = mv.samples;
    let shown = view::delay_text(s.delay, samples);
    if fr.intersects(clip) {
        let editing = st.delay_edit.as_ref().is_some_and(|(l, _)| *l == lane);
        let mut text = match &st.delay_edit {
            Some((l, t)) if *l == lane => t.clone(),
            _ => shown.clone(),
        };
        let id = Id::unique(("mixer-delay", lane));
        // N7d: the text field only where it can be typed in (pointed at, focused, being
        // typed); else its look, drawn, which a click or Tab turns into the field.
        let over = ui.rect_contains_pointer(fr.intersect(clip));
        let focused = ui.memory(|m| m.has_focus(id));
        if !(editing || over || focused) {
            let idle = ui.interact(fr.intersect(clip), id.with("idle"), Sense::click());
            idle.widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::TextInput, cx.enabled, "Track Delay");
                i.current_text_value = Some(shown.clone());
                i
            });
            if idle.has_focus() || idle.clicked() {
                ui.memory_mut(|m| m.request_focus(id));
                ui.ctx().request_repaint();
            }
            let v = ui.visuals();
            let w = &v.widgets.inactive;
            let p = ui.painter().with_clip_rect(clip);
            p.rect(
                fr,
                w.corner_radius,
                v.text_edit_bg_color(),
                w.bg_stroke,
                StrokeKind::Inside,
            );
            p.text(
                pos2(fr.min.x + 2.0 + 2.0, fr.center().y),
                Align2::LEFT_CENTER,
                &shown,
                t::tiny_mono(),
                v.text_color(),
            );
        } else {
            let mut field_ui = ui.new_child(egui::UiBuilder::new().max_rect(fr.intersect(clip)));
            let resp = field_ui.add_sized(
                fr.size(),
                egui::TextEdit::singleline(&mut text)
                    .id(id)
                    .font(t::tiny_mono())
                    .margin(egui::Margin::symmetric(2, 1)),
            );
            resp.widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::TextInput, cx.enabled, "Track Delay");
                i.current_text_value = Some(text.clone());
                i
            });
            let resp = crate::widgets::hover_text(resp, || {
                format!(
            "Track Delay: heard later (+) or earlier (-) than the other tracks, {}. Up/Down step it",
            if samples { "in samples" } else { "in milliseconds" }
        )
            });
            if resp.has_focus() {
                let (up, down, shift, esc, enter) = ui.input_mut(|i| {
                    let shift = i.modifiers.shift;
                    let m = i.modifiers;
                    (
                        i.consume_key(m, egui::Key::ArrowUp),
                        i.consume_key(m, egui::Key::ArrowDown),
                        shift,
                        i.key_pressed(egui::Key::Escape),
                        i.key_pressed(egui::Key::Enter),
                    )
                });
                let _ = enter;
                if up || down {
                    let step = if samples { 1.0 } else { 0.1 } * if shift { 10.0 } else { 1.0 };
                    let now: f64 = text.trim().parse().unwrap_or(0.0);
                    let v = now + if up { step } else { -step };
                    text = if samples {
                        format!("{}", v.round())
                    } else {
                        format!("{:.2}", (v * 100.0).round() / 100.0)
                    };
                }
                if esc {
                    st.delay_edit = None;
                    ui.memory_mut(|m| m.surrender_focus(id));
                    return;
                }
                st.delay_edit = Some((lane, text.clone()));
            } else if editing && resp.lost_focus() {
                // Enter, a click elsewhere or Tab: set it.
                st.delay_edit = None;
                if let Some(ms) = view::parse_delay(&text, samples) {
                    if (ms - s.delay).abs() > 1e-9 {
                        cx.out.push(Action::Apply(obj(&[
                            ("cmd", "setTrackDelay".into()),
                            ("lane", Value::Num(lane as f64)),
                            ("ms", Value::Num(ms)),
                            ("label", "Track Delay".into()),
                        ])));
                    }
                }
            } else if editing {
                st.delay_edit = None;
            }
        }
    }
    let unit = if samples { "smp" } else { "ms" };
    let b = button(
        ui,
        ur,
        clip,
        Id::unique(("mixer-delay-unit", lane)),
        if samples {
            "Show Track Delays in milliseconds"
        } else {
            "Show Track Delays in samples"
        },
        unit,
        false,
        t::ACCENT,
        cx.enabled,
    );
    if cx.enabled && b.clicked() {
        mv.samples = !mv.samples;
    }
}

/// One send: its letter, its level (a dial or a slider), P (before the fader).
#[allow(clippy::too_many_arguments)]
fn send(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    st: &mut State,
    mv: &MixView,
    s: &Strip,
    r: usize,
    ret: &Strip,
    row: Rect,
    clip: Rect,
) {
    let lane = s.lane;
    let key = SEND_KEYS[r];
    row_label(ui, row, LETTERS[r]);
    let sh = shown(cx, st, lane, key, s.sends[r]);
    let db = if sh.value > 0.0 {
        knob::to_db(sh.value).max(-70.0)
    } else {
        -70.0
    };
    let text = if db <= -70.0 {
        "-inf".to_string()
    } else {
        format!("{db:.1}")
    };
    let top = fader::fader_pos(0.0);
    let br = Rect::from_min_max(
        pos2(row.min.x + 12.0, row.min.y),
        pos2(row.max.x - 20.0, row.max.y),
    );
    let name = format!("Send {} {}", LETTERS[r], ret.name);
    let b = if mv.sliders {
        let pos = fader::fader_pos(db);
        ValueBox {
            name: &name,
            value: pos,
            min: 0.0,
            max: top,
            reset: 0.0,
            // Across the slider is the whole travel.
            per_point: top / br.width().max(20.0) as f64,
            sideways: true,
            text: &text,
            fill: Some((pos / top) as f32),
            color: s.color,
            automated: !sh.points.is_empty(),
            overridden: sh.overridden,
        }
    } else {
        ValueBox {
            name: &name,
            value: db,
            min: -70.0,
            max: 0.0,
            reset: -70.0,
            per_point: 0.25,
            sideways: false,
            text: &text,
            fill: None,
            color: s.color,
            automated: !sh.points.is_empty(),
            overridden: sh.overridden,
        }
    };
    let (sr, turn) = fader::value_box(
        ui,
        br.intersect(clip),
        Id::unique(("mixer-send", lane, r)),
        &b,
        cx.enabled,
    );
    crate::midimap::mark_resp(ui, &sr, || format!("track:{lane}:{key}"));
    let (v, done) = match turn {
        Turn::None => (None, false),
        Turn::Moved(v) => (Some(v), false),
        Turn::Done(v) => (Some(v), true),
    };
    if let Some(v) = v {
        let db = if mv.sliders { fader::fader_db(v) } else { v };
        let u = if db <= -70.0 {
            0.0
        } else {
            knob::from_db(db).min(1.0)
        };
        let sends = s.sends;
        turned(
            cx,
            st,
            lane,
            key,
            &sh,
            u,
            done,
            LiveTarget::Send { lane, send: r },
            "The send",
            move |u| {
                let mut list = sends;
                list[r] = u;
                set_cmd(
                    s,
                    one(
                        "sends",
                        Value::Arr(list.iter().map(|x| Value::Num(*x)).collect()),
                    ),
                    "Send",
                )
            },
        );
    }
    // P: before the fader.
    let pr = Rect::from_min_max(pos2(row.max.x - 17.0, row.min.y), row.max);
    let pre = s.sends_pre[r];
    let name = format!("Send {} before the fader", LETTERS[r]);
    let pb = button(
        ui,
        pr,
        clip,
        Id::unique(("mixer-pre", lane, r)),
        &name,
        "P",
        pre,
        t::ACTIVATOR,
        cx.enabled,
    );
    if cx.enabled && pb.clicked() {
        let mut list = s.sends_pre;
        list[r] = !pre;
        cx.out.push(Action::Apply(set_cmd(
            s,
            one(
                "sendsPre",
                Value::Arr(list.iter().map(|x| Value::Bool(*x)).collect()),
            ),
            "Send pre/post",
        )));
    }
}

/// The track activator (its number, lit while it plays), Solo, Arm; the master's Unsolo.
fn buttons(ui: &mut Ui, cx: &mut Cx<'_>, s: &Strip, r: Rect, clip: Rect) {
    let lane = s.lane;
    let en = cx.enabled;
    if s.kind == Kind::Master {
        let soloed = cx.model.soloed;
        let b = button(
            ui,
            r,
            clip,
            Id::unique("mixer-unsolo"),
            "Unsolo all",
            "Unsolo",
            soloed,
            t::MUTE,
            en && soloed,
        );
        let b = crate::widgets::hover_text(b, || {
            String::from(if soloed {
                "Unsolo all: take every track's and return's solo off (one undo step)"
            } else {
                "Unsolo all: nothing is soloed"
            })
        });
        if en && soloed && b.clicked() {
            cx.out.push(Action::Run("unsolo-all".into()));
        }
        return;
    }
    let arm = s.can_arm();
    let n = if arm { 3.0 } else { 2.0 };
    let w = (r.width() - (n - 1.0) * 3.0) / n;
    let at =
        |i: f32| Rect::from_min_size(pos2(r.min.x + i * (w + 3.0), r.min.y), vec2(w, r.height()));
    let ret = matches!(s.kind, Kind::Return(_));
    let number = match s.kind {
        Kind::Return(i) => LETTERS[i].to_string(),
        _ => (lane + 1).to_string(),
    };
    let b = button(
        ui,
        at(0.0),
        clip,
        Id::unique(("mixer-on", lane)),
        "Track on",
        &number,
        !s.mute,
        t::ACTIVATOR,
        en,
    );
    crate::midimap::mark_resp(ui, &b, || format!("track:{lane}:mute"));
    let b = crate::widgets::hover_text(b, || String::from("Track on or off (mute)"));
    if en && b.clicked() {
        let label = match (ret, s.mute) {
            (true, false) => "Mute return",
            (true, true) => "Unmute return",
            (false, false) => "Mute",
            (false, true) => "Unmute",
        };
        cx.out.push(Action::Apply(set_cmd(
            s,
            one("mute", Value::Bool(!s.mute)),
            label,
        )));
    }
    let b = button(
        ui,
        at(1.0),
        clip,
        Id::unique(("mixer-solo", lane)),
        "Solo",
        "S",
        s.solo,
        t::MUTE,
        en,
    );
    crate::midimap::mark_resp(ui, &b, || format!("track:{lane}:solo"));
    if en && b.clicked() {
        let label = match (ret, s.solo) {
            (true, false) => "Solo return",
            (true, true) => "Unsolo return",
            (false, false) => "Solo",
            (false, true) => "Unsolo",
        };
        cx.out.push(Action::Apply(set_cmd(
            s,
            one("solo", Value::Bool(!s.solo)),
            label,
        )));
    }
    if arm {
        let on = cx.a.armed.contains(&lane);
        let b = button(
            ui,
            at(2.0),
            clip,
            Id::unique(("mixer-arm", lane)),
            "Arm",
            "●",
            on,
            t::RECORD,
            en,
        );
        crate::midimap::mark_resp(ui, &b, || format!("track:{lane}:arm"));
        let b = crate::widgets::hover_text(b, || String::from("Arm for recording"));
        if en && b.clicked() {
            if on {
                cx.a.armed.remove(&lane);
            } else {
                cx.a.armed.insert(lane);
            }
            cx.out.push(Action::Arm(lane, !on));
        }
    }
}

/// A and B (the crossfader's sides), or the master's crossfader.
fn xfade(ui: &mut Ui, cx: &mut Cx<'_>, st: &mut State, s: &Strip, r: Rect, clip: Rect) {
    let lane = s.lane;
    if s.kind == Kind::Master {
        let v = match st.held {
            Some((MASTER_LANE, "crossfader", v)) => v,
            _ => cx.model.crossfader,
        };
        let text = if v.abs() < 0.005 {
            "A | B".to_string()
        } else if v < 0.0 {
            format!("A {:.0}", -v * 100.0)
        } else {
            format!("B {:.0}", v * 100.0)
        };
        let b = ValueBox {
            name: "Crossfader",
            value: v,
            min: -1.0,
            max: 1.0,
            reset: 0.0,
            per_point: 2.0 / r.width().max(20.0) as f64,
            sideways: true,
            text: &text,
            fill: Some(((v + 1.0) / 2.0) as f32),
            color: t::XFADE,
            automated: false,
            overridden: false,
        };
        let (xr, turn) = fader::value_box(
            ui,
            r.intersect(clip),
            Id::unique("mixer-crossfader"),
            &b,
            cx.enabled,
        );
        crate::midimap::mark_resp(ui, &xr, || "master:crossfader".into());
        match turn {
            Turn::None => {}
            Turn::Moved(v) => {
                st.held = Some((MASTER_LANE, "crossfader", v));
                cx.out.push(Action::Live(LiveTarget::Crossfader, v));
            }
            Turn::Done(v) => {
                st.held = None;
                cx.out.push(Action::Live(LiveTarget::Crossfader, v));
                cx.out.push(Action::Apply(set_cmd(
                    s,
                    one("crossfader", Value::Num((v * 100.0).round() / 100.0)),
                    "Crossfader",
                )));
                cx.out.push(Action::EndLive(LiveTarget::Crossfader));
            }
        }
        return;
    }
    let w = (r.width() - 3.0) / 2.0;
    for (i, side) in ["A", "B"].into_iter().enumerate() {
        let br = Rect::from_min_size(
            pos2(r.min.x + i as f32 * (w + 3.0), r.min.y),
            vec2(w, r.height()),
        );
        let on = s.xfade.as_deref() == Some(side);
        let name = format!("Crossfader {side}");
        let b = button(
            ui,
            br,
            clip,
            Id::unique(("mixer-xf", lane, side)),
            &name,
            side,
            on,
            t::XFADE,
            cx.enabled,
        );
        let b = crate::widgets::hover_text(b, || {
            if on {
                format!("On the crossfader's {side} side (click: neither)")
            } else {
                format!("Put it on the crossfader's {side} side")
            }
        });
        if cx.enabled && b.clicked() {
            let v = if on { Value::Null } else { side.into() };
            cx.out.push(Action::Apply(set_cmd(
                s,
                one("xfade", v),
                "Crossfade assign",
            )));
        }
    }
}

/// The open route menu: its choices in a list (scrolled when long); a pick runs its command.
pub(crate) fn route_menu(ui: &mut Ui, cx: &mut Cx<'_>, st: &mut State) {
    let Some(rm) = st.route.clone() else {
        return;
    };
    let Some(s) = cx.model.strip(rm.lane) else {
        st.route = None;
        return;
    };
    let choices: Vec<Choice> = match rm.which {
        Route::In if s.instrument => model::midi_from(cx.model, s),
        Route::In => model::audio_from(cx.model, s, cx.inputs, cx.link),
        Route::Tap => model::taps(s),
        Route::Out => model::audio_to(cx.model, s, cx.ext),
        Route::MidiTo => model::midi_to(cx.model, s),
        Route::Cue => model::cue_choices(cx.ext, cx.cue),
    };
    let mut pick = None;
    // Keyed by what it lists: an Area keeps the size it had, and a longer list in it would
    // reach past what takes the pointer.
    let area = egui::Area::new(Id::unique((
        "mixer-route-menu",
        rm.lane,
        rm.which as u8,
        choices.len(),
    )))
    .fixed_pos(rm.at)
    .order(egui::Order::Foreground)
    .show(ui.ctx(), |ui| {
        egui::Frame::new()
            .fill(t::PANEL)
            .stroke(Stroke::new(1.0, t::MENU_LINE))
            .corner_radius(CornerRadius::same(t::RADIUS_MENU))
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.set_min_width(170.0);
                let r = ui.interact(
                    ui.max_rect(),
                    Id::unique("mixer-route-list"),
                    Sense::hover(),
                );
                r.widget_info(|| WidgetInfo::labeled(Role::Menu, true, "Route menu"));
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (i, c) in choices.iter().enumerate() {
                            let b = ui.add_sized(
                                [ui.available_width().max(160.0), t::MENU_ITEM_H - 2.0],
                                egui::Button::selectable(
                                    c.on,
                                    egui::RichText::new(&c.text).font(t::small()),
                                ),
                            );
                            b.widget_info(|| {
                                let mut w = WidgetInfo::labeled(Role::MenuItemRadio, true, &c.text);
                                w.selected = Some(c.on);
                                w
                            });
                            if b.clicked() {
                                pick = Some(i);
                            }
                        }
                    });
            });
    });
    let fresh = std::mem::take(
        &mut st
            .route
            .as_mut()
            .map(|m| &mut m.fresh)
            .cloned()
            .unwrap_or(false),
    );
    if let Some(r) = st.route.as_mut() {
        r.fresh = false;
    }
    if let Some(i) = pick {
        st.route = None;
        let c = &choices[i];
        if rm.which == Route::Cue {
            st.cue_pick = c
                .changes
                .get("cue")
                .and_then(|v| v.as_f64())
                .map(|k| k as u8);
        } else if !c.on {
            cx.out
                .push(Action::Apply(set_cmd(s, c.changes.clone(), c.label)));
            if rm.which == Route::In || rm.which == Route::Tap {
                cx.out.push(Action::Listen(s.lane));
            }
        }
    } else if (!fresh && area.response.clicked_elsewhere())
        || ui.input(|i| i.key_pressed(egui::Key::Escape))
    {
        st.route = None;
    }
}
