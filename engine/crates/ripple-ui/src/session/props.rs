//! The clip properties under the grid (session.js renderProps): the selected slot's name, launch
//! settings (mode, quantisation, Legato, velocity), follow action (on, linked or its own time,
//! A and B with their chances and jump scenes), loop length and gain; or the selected scene's
//! tempo, meter and follow action. Each change is one `updateSlot`, `setSceneTempo` or
//! `setSceneFollow`.

use egui::{pos2, vec2, Id, Key, Rect, Sense, Stroke, Ui, UiBuilder, WidgetInfo};
use ripple_song::json::{Obj, Value};

use super::clock;
use super::grid::{clock_name, open_menu};
use super::model::{Kind, Model};
use super::{obj, Cx, Session, Target};
use crate::arrange::menus::Item;
use crate::tokens as t;
use crate::widgets;

/// Rows 0..255 as menu ids (a jump's scene).
fn row_ids() -> &'static [&'static str] {
    static IDS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| {
        (0..256)
            .map(|i| &*Box::leak(i.to_string().into_boxed_str()))
            .collect()
    })
}

/// session.js FOLLOW_NAMES.
fn follow_name(a: &str) -> &'static str {
    match a {
        "stop" => "Stop",
        "again" => "Play Again",
        "previous" => "Previous",
        "next" => "Next",
        "first" => "First",
        "last" => "Last",
        "any" => "Any",
        "other" => "Other",
        "jump" => "Jump",
        _ => "No Action",
    }
}

fn mode_name(m: &str) -> &'static str {
    match m {
        "gate" => "Gate",
        "toggle" => "Toggle",
        "repeat" => "Repeat",
        _ => "Trigger",
    }
}

/// A caption beside a control (drawn, not a widget: the control carries the name).
fn caption(ui: &mut Ui, text: &str) {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), t::small(), t::MUTED);
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, t::MUTED);
}

/// A text field committed on Enter or a click away (Escape lets the typing go): the text, when
/// it changed.
fn field(
    s: &mut Session,
    ui: &mut Ui,
    key: &str,
    label: &str,
    current: &str,
    width: f32,
) -> Option<String> {
    caption(ui, label);
    let mut text = match &s.field {
        Some((k, b)) if k == key => b.clone(),
        _ => current.to_string(),
    };
    let resp = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(Id::unique(("ses-field", key)))
            .desired_width(width)
            .font(t::small()),
    );
    let shown = text.clone();
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(egui::Role::TextInput, true, label);
        i.current_text_value = Some(shown.clone());
        i
    });
    let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    if resp.has_focus() {
        s.field = Some((key.to_string(), text.clone()));
    }
    if resp.lost_focus() || (enter && resp.has_focus()) {
        if s.field.as_ref().is_some_and(|(k, _)| k == key) {
            s.field = None;
        }
        if resp.has_focus() {
            resp.surrender_focus();
        }
        if !escape && text.trim() != current {
            return Some(text.trim().to_string());
        }
    }
    None
}

/// A menu's chip.
fn chip(
    s: &mut Session,
    ui: &mut Ui,
    key: &'static str,
    name: &str,
    text: &str,
    items: Vec<Item>,
    width: f32,
) {
    let (r, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
    let resp = widgets::menu_chip(ui, r, Id::unique(("ses-chip", key)), name, text, true);
    if resp.clicked() {
        open_menu(
            s,
            "Clip property menu",
            items,
            resp.rect.left_bottom(),
            Target::Field(key),
        );
    }
}

fn check(ui: &mut Ui, name: &str, text: &str, on: bool) -> bool {
    widgets::toggle(ui, name, text, on, t::ACCENT).clicked()
}

fn num(v: Option<&Value>, d: f64) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(d)
}

pub(super) fn show(s: &mut Session, ui: &mut Ui, r: Rect, cx: &mut Cx<'_>, m: &Model) {
    ui.painter().rect_filled(r, 0.0, t::PANEL);
    ui.painter()
        .hline(r.x_range(), r.min.y + 0.5, Stroke::new(1.0, t::LINE));
    // A field whose widget went (the selection moved) lets its typing go.
    if s.field.is_some() && ui.memory(|mem| mem.focused().is_none()) {
        s.field = None;
    }
    let inner = r.shrink2(vec2(12.0, 6.0));
    let row1 = Rect::from_min_size(inner.min, vec2(inner.width(), 24.0));
    let row2 = Rect::from_min_size(
        pos2(inner.min.x, inner.min.y + 28.0),
        vec2(inner.width(), 24.0),
    );
    let mut a = ui.new_child(
        UiBuilder::new()
            .max_rect(row1)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let mut b = ui.new_child(
        UiBuilder::new()
            .max_rect(row2)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    for u in [&mut a, &mut b] {
        u.spacing_mut().item_spacing.x = 6.0;
        u.set_clip_rect(r.intersect(ui.clip_rect()));
    }
    let bar = m.bar();
    let sel = s.sel;
    let Some(sc) = m.scenes.get(sel.scene).cloned() else {
        return;
    };
    if sel.scene_col {
        scene_props(s, &mut a, &mut b, cx, m, &sc, sel.scene, bar);
        return;
    }
    let col = m.col(sel.lane).cloned();
    let Some(slot) = m.slot(sel.lane, sel.scene).cloned() else {
        let who = col.as_ref().map_or("Track".to_string(), |c| c.name.clone());
        let hint = match &col {
            Some(c) if c.group => "A group's slots launch its tracks' clips",
            Some(c) if c.ret => "Double-click for an envelope clip: it moves this return's devices and mixer while it plays",
            Some(c) if c.instrument => "Drag a clip here from the arrangement (Ctrl+Shift+F splits the view), or double-click for a MIDI clip",
            _ => "Drag a clip here from the arrangement (Ctrl+Shift+F splits the view)",
        };
        a.label(egui::RichText::new(format!("{who} · empty slot")).strong());
        a.label(egui::RichText::new(hint).font(t::small()).color(t::MUTED));
        return;
    };
    let lane = sel.lane;
    let id = sc.id.clone();
    let upd = |cx: &mut Cx<'_>, label: &str, changes: Obj| {
        cx.apply(
            label,
            obj(&[
                ("cmd", "updateSlot".into()),
                ("lane", Value::Num(lane as f64)),
                ("scene", id.as_str().into()),
                ("changes", Value::Obj(changes)),
            ]),
        );
    };
    // Row 1: the name and the launch settings.
    let ui = &mut a;
    if let Some(c) = &col {
        let (sw, _) = ui.allocate_exact_size(vec2(4.0, 16.0), Sense::hover());
        ui.painter().rect_filled(sw, 2.0, c.color);
    }
    if let Some(n) = field(s, ui, "name", "Clip", &slot.name, 140.0) {
        if !n.is_empty() {
            upd(cx, "Rename clip", obj(&[("name", n.into())]));
        }
    }
    let kind = match slot.kind {
        Kind::Midi => format!("MIDI · {} notes", slot.notes),
        Kind::Env => "Envelope clip".into(),
        Kind::Audio => "Audio".into(),
    };
    ui.label(egui::RichText::new(kind).font(t::small()).color(t::QUIET));
    widgets::vrule(ui);
    caption(ui, "Launch");
    let modes = ripple_song::session::LAUNCH_MODES
        .iter()
        .map(|x| Item::toggle(x, mode_name(x), *x == slot.mode))
        .collect();
    chip(
        s,
        ui,
        "mode",
        "Launch mode",
        mode_name(&slot.mode),
        modes,
        72.0,
    );
    let mut qs = vec![Item::toggle(
        "global",
        format!("Global ({})", clock_name(&m.quant)),
        slot.quant == "global",
    )];
    qs.extend(
        ripple_song::session::LAUNCH_QUANTS
            .iter()
            .map(|x| Item::toggle(x, clock_name(x), *x == slot.quant)),
    );
    let qt = if slot.quant == "global" {
        format!("Global ({})", clock_name(&m.quant))
    } else {
        clock_name(&slot.quant)
    };
    chip(s, ui, "quant", "Launch quantisation", &qt, qs, 96.0);
    if check(ui, "Legato", "Legato", slot.legato) {
        upd(
            cx,
            "Legato",
            obj(&[(
                "launch",
                Value::Obj(obj(&[("legato", Value::Bool(!slot.legato))])),
            )]),
        );
    }
    let vel = format!("{}", (slot.velocity * 100.0).round());
    if let Some(v) = field(s, ui, "velocity", "Vel %", &vel, 34.0) {
        if let Ok(v) = v.parse::<f64>() {
            upd(
                cx,
                "Launch velocity",
                obj(&[(
                    "launch",
                    Value::Obj(obj(&[(
                        "velocity",
                        Value::Num((v / 100.0).clamp(0.0, 1.0)),
                    )])),
                )]),
            );
        }
    }
    widgets::vrule(ui);
    caption(ui, "Loop");
    if let Some(v) = field(
        s,
        ui,
        "loop",
        "Loop length",
        &clock::fmt_bbs(slot.beats, bar),
        50.0,
    ) {
        match clock::parse_bbs(&v, bar) {
            Some(b) if b > 0.0 => upd(cx, "Loop length", obj(&[("loop", Value::Num(b))])),
            _ => cx.status("A loop length is bars.beats.sixteenths: 2, 1.2 or 0.3.2"),
        }
    }
    // The clip's envelopes (session.js renderProps' Envelopes button, Alt+E).
    let envs = slot
        .value
        .get("envelopes")
        .and_then(Value::as_obj)
        .map_or(0, |o| o.len());
    let text = if envs == 0 {
        "Envelopes".to_string()
    } else if num(slot.value.get("envLoop"), 0.0) > 0.0 {
        format!("Envelopes · {envs} unlinked")
    } else {
        format!("Envelopes · {envs}")
    };
    if widgets::button(ui, "Clip envelopes", &text, true)
        .on_hover_text("Clip envelopes that loop with the clip (Alt+E)")
        .clicked()
    {
        cx.out.push(if slot.kind == Kind::Midi {
            // A MIDI slot opens in the roll: its envelopes are Alt+E's on the selected slot.
            crate::arrange::Action::Run("clip-envelopes".into())
        } else {
            crate::arrange::Action::OpenClip(super::slot_clip_id(lane, &id))
        });
    }
    if slot.kind == Kind::Audio {
        let g = num(slot.value.get("gain"), 1.0);
        let db = format!("{:.1}", 20.0 * g.max(1e-4).log10());
        if let Some(v) = field(s, ui, "gain", "Gain dB", &db, 40.0) {
            if let Ok(d) = v.parse::<f64>() {
                upd(
                    cx,
                    "Clip gain",
                    obj(&[("gain", Value::Num(10f64.powf(d.clamp(-70.0, 12.0) / 20.0)))]),
                );
            }
        }
    }
    // Row 2: the follow action.
    let ui = &mut b;
    let f = slot.follow().clone();
    let on = f.get("on") == Some(&Value::Bool(true));
    let linked = f.get("linked") != Some(&Value::Bool(false));
    let follow = |cx: &mut Cx<'_>, changes: Obj| {
        upd(cx, "Follow action", obj(&[("follow", Value::Obj(changes))]))
    };
    if check(ui, "Follow action", "Follow", on) {
        follow(cx, obj(&[("on", Value::Bool(!on))]));
    }
    let lk = vec![
        Item::toggle("linked", "Linked", linked),
        Item::toggle("unlinked", "Unlinked", !linked),
    ];
    chip(
        s,
        ui,
        "linked",
        "Follow action linked",
        if linked { "Linked" } else { "Unlinked" },
        lk,
        72.0,
    );
    if linked {
        let times = format!("{}", num(f.get("times"), 1.0));
        if let Some(v) = field(s, ui, "times", "× loop", &times, 30.0) {
            if let Ok(n) = v.parse::<f64>() {
                follow(cx, obj(&[("times", Value::Num(n))]));
            }
        }
    } else {
        let time = clock::fmt_bbs(num(f.get("time"), 4.0), bar);
        if let Some(v) = field(s, ui, "time", "After", &time, 50.0) {
            match clock::parse_bbs(&v, bar) {
                Some(b) if b > 0.0 => follow(cx, obj(&[("time", Value::Num(b))])),
                _ => cx.status("A follow time is bars.beats.sixteenths"),
            }
        }
    }
    for (w, key, jkey, ckey) in [
        ("A", "a", "jumpA", "chanceA"),
        ("B", "b", "jumpB", "chanceB"),
    ] {
        caption(ui, w);
        let cur = f
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("none")
            .to_string();
        let items = ripple_song::session::FOLLOW_ACTIONS
            .iter()
            .map(|x| Item::toggle(x, follow_name(x), *x == cur))
            .collect();
        let fk: &'static str = if w == "A" { "a" } else { "b" };
        chip(
            s,
            ui,
            fk,
            &format!("Follow action {w}"),
            follow_name(&cur),
            items,
            84.0,
        );
        if cur == "jump" {
            let to = f.get(jkey).and_then(Value::as_str).unwrap_or("");
            let shown = m
                .scene_index(to)
                .map_or("Scene…".to_string(), |i| m.scenes[i].label(i));
            let items = m
                .scenes
                .iter()
                .enumerate()
                .take(256)
                .map(|(i, x)| Item::toggle(row_ids()[i], x.label(i), x.id == to))
                .collect();
            let jk: &'static str = if w == "A" { "jumpA" } else { "jumpB" };
            chip(s, ui, jk, &format!("Jump {w} to"), &shown, items, 70.0);
        }
        let ch = format!("{}", num(f.get(ckey), 0.0));
        let fkey: &'static str = if w == "A" { "chanceA" } else { "chanceB" };
        if let Some(v) = field(s, ui, fkey, &format!("Chance {w} %"), &ch, 30.0) {
            if let Ok(n) = v.parse::<f64>() {
                follow(cx, obj(&[(fkey, Value::Num(n))]));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scene_props(
    s: &mut Session,
    a: &mut Ui,
    b: &mut Ui,
    cx: &mut Cx<'_>,
    m: &Model,
    sc: &super::model::Scene,
    i: usize,
    bar: f64,
) {
    let id = sc.id.clone();
    a.label(egui::RichText::new(format!("Scene {} properties", sc.label(i))).strong());
    a.label(
        egui::RichText::new("Launching it sets the song's tempo and meter when they are set here (empty: unchanged)")
            .font(t::small())
            .color(t::MUTED),
    );
    let tempo = |cx: &mut Cx<'_>, changes: Obj| {
        cx.apply(
            "Scene tempo",
            obj(&[
                ("cmd", "setSceneTempo".into()),
                ("id", id.as_str().into()),
                ("changes", Value::Obj(changes)),
            ]),
        );
    };
    let ui = b;
    let bpm = sc.bpm.map(|x| format!("{x}")).unwrap_or_default();
    if let Some(v) = field(s, ui, "bpm", "Scene tempo", &bpm, 50.0) {
        if v.is_empty() {
            tempo(cx, obj(&[("bpm", Value::Null)]));
        } else if let Ok(x) = v.parse::<f64>() {
            tempo(cx, obj(&[("bpm", Value::Num(x))]));
        }
    }
    let meter = sc
        .beats
        .map(|x| format!("{x}/{}", sc.unit))
        .unwrap_or_default();
    if let Some(v) = field(s, ui, "meter", "Scene meter", &meter, 40.0) {
        if v.is_empty() {
            tempo(cx, obj(&[("beats", Value::Null)]));
        } else if let Some((beats, unit)) = clock::parse_meter(&v) {
            tempo(
                cx,
                obj(&[("beats", Value::Num(beats)), ("unit", Value::Num(unit))]),
            );
        } else {
            cx.status("A meter is written 7/8, 3/4…");
        }
    }
    widgets::vrule(ui);
    let f = &sc.follow;
    let follow = |cx: &mut Cx<'_>, changes: Obj| {
        cx.apply(
            "Scene follow action",
            obj(&[
                ("cmd", "setSceneFollow".into()),
                ("id", sc.id.as_str().into()),
                ("changes", Value::Obj(changes)),
            ]),
        );
    };
    if check(ui, "Scene follow action", "Follow", f.on) {
        follow(cx, obj(&[("on", Value::Bool(!f.on))]));
    }
    if let Some(v) = field(s, ui, "ftime", "After", &clock::fmt_bbs(f.time, bar), 50.0) {
        match clock::parse_bbs(&v, bar) {
            Some(x) if x > 0.0 => follow(cx, obj(&[("time", Value::Num(x))])),
            _ => cx.status("A follow time is bars.beats.sixteenths"),
        }
    }
    for (w, cur, chance) in [("A", &f.a, f.chance_a), ("B", &f.b, f.chance_b)] {
        caption(ui, w);
        let items = ripple_song::session::SCENE_FOLLOWS
            .iter()
            .map(|x| Item::toggle(x, follow_name(x), x == cur))
            .collect();
        let key: &'static str = if w == "A" { "fa" } else { "fb" };
        chip(
            s,
            ui,
            key,
            &format!("Scene follow action {w}"),
            follow_name(cur),
            items,
            84.0,
        );
        let ckey: &'static str = if w == "A" { "fca" } else { "fcb" };
        if let Some(v) = field(
            s,
            ui,
            ckey,
            &format!("Scene chance {w} %"),
            &format!("{chance}"),
            30.0,
        ) {
            if let Ok(n) = v.parse::<f64>() {
                let k = if w == "A" { "chanceA" } else { "chanceB" };
                follow(cx, obj(&[(k, Value::Num(n))]));
            }
        }
    }
    let _ = m;
}

/// A property menu's pick.
pub(super) fn picked(
    s: &mut Session,
    cx: &mut Cx<'_>,
    m: &Model,
    key: &'static str,
    id: &'static str,
) {
    let sel = s.sel;
    let Some(sc) = m.scenes.get(sel.scene) else {
        return;
    };
    if sel.scene_col {
        let k = if key == "fa" { "a" } else { "b" };
        cx.apply(
            "Scene follow action",
            obj(&[
                ("cmd", "setSceneFollow".into()),
                ("id", sc.id.as_str().into()),
                ("changes", Value::Obj(obj(&[(k, id.into())]))),
            ]),
        );
        return;
    }
    let (label, changes) = match key {
        "mode" => (
            "Launch mode",
            obj(&[("launch", Value::Obj(obj(&[("mode", id.into())])))]),
        ),
        "quant" => (
            "Launch quantisation",
            obj(&[("launch", Value::Obj(obj(&[("quant", id.into())])))]),
        ),
        "linked" => (
            "Follow action",
            obj(&[(
                "follow",
                Value::Obj(obj(&[("linked", Value::Bool(id == "linked"))])),
            )]),
        ),
        "a" | "b" => (
            "Follow action",
            obj(&[("follow", Value::Obj(obj(&[(key, id.into())])))]),
        ),
        "jumpA" | "jumpB" => {
            let Some(to) = id.parse::<usize>().ok().and_then(|i| m.scenes.get(i)) else {
                return;
            };
            (
                "Follow action",
                obj(&[("follow", Value::Obj(obj(&[(key, to.id.as_str().into())])))]),
            )
        }
        _ => return,
    };
    cx.apply(
        label,
        obj(&[
            ("cmd", "updateSlot".into()),
            ("lane", Value::Num(sel.lane as f64)),
            ("scene", sc.id.as_str().into()),
            ("changes", Value::Obj(changes)),
        ]),
    );
}
