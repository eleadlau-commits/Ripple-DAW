//! A rack's macros (macros-ui.js, Live 13's): as many as the rack shows (− and +, 1 to 32),
//! each a knob the engine hears as it turns, with Map; Rand, Store and the stored variations.
//!
//! Mapping a parameter inside the rack to a macro, two ways (both `mapMacro`, again
//! `unmapMacro`):
//! - right-click its knob: "Map to Macro N" for each macro shown (checked: the one that maps
//!   it; picking it again unmaps) — [`knob_hooks`], which the panel's own knobs call too;
//! - Map on a macro, then click knobs inside the rack (Map again when done).
//!
//! While a macro's Map is on, its mappings are listed under the macros: each with its Min and
//! Max (the range the macro sweeps it over, `setMacroMap`) and × to take it out.
//!
//! A macro's right-click: Rename… (a field under the macros; Enter keeps it, `setMacro` with
//! its name; Escape leaves it).
//!
//! N7f: a mapping's curve (Curve: -1..1, a power curve or an S-curve, drawn beside it;
//! `setMacroMap` with `curve` and `shape`), and a macro dragged by its grip (six dots) onto another
//! moves it there (`moveMacro`; its Map follows it).

use egui::{Id, Ui};
use ripple_bridge::LiveTarget;
use ripple_song::Value;

use super::model::{self, command, list, macro_count, n, s, text};
use super::{Act, Cx, Mapping};
use crate::arrange::menus::Item;
use crate::knob::Turn;
use crate::widgets::{self, KnobSpec};

/// The engine's target for macro `i` of `rack` turned live.
pub fn macro_target(lane: usize, rack: &str, i: usize) -> LiveTarget {
    LiveTarget::Device {
        lane,
        device: rack.to_string(),
        field: format!("macros.{i}.value"),
    }
}

/// The macros, their tools and (while mapping) the mapping list.
pub fn panel(ui: &mut Ui, cx: &mut Cx<'_>, r: &Value) {
    let rack = model::id(r).to_string();
    let lane = cx.lane;
    let count = macro_count(r);
    let macros = list(r, "macros");
    let on = cx
        .state
        .mapping
        .as_ref()
        .filter(|m| m.lane == lane && m.rack == rack)
        .map(|m| m.macro_);
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            if widgets::button(ui, "Fewer macros", "−", count > 1).clicked() {
                cx.apply(command(
                    "setMacroCount",
                    "Fewer macros",
                    vec![("lane", n(lane as f64)), ("rack", s(&rack)), ("count", n((count - 1) as f64))],
                ));
            }
            ui.label(
                egui::RichText::new(format!("{count} macro{}", if count == 1 { "" } else { "s" }))
                    .font(crate::tokens::small())
                    .color(crate::tokens::MUTED),
            );
            if widgets::button(ui, "More macros", "+", count < model::MACROS).clicked() {
                cx.apply(command(
                    "setMacroCount",
                    "More macros",
                    vec![("lane", n(lane as f64)), ("rack", s(&rack)), ("count", n((count + 1) as f64))],
                ));
            }
            if widgets::button(ui, "Randomize macros", "Rand", true).clicked() {
                let mut seed = (ui.input(|i| i.time) * 1e6) as u64 | 1;
                let random: Vec<Value> = (0..model::MACROS)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        n((seed >> 11) as f64 / (1u64 << 53) as f64)
                    })
                    .collect();
                cx.apply(command(
                    "randomizeMacros",
                    "Randomize macros",
                    vec![("lane", n(lane as f64)), ("rack", s(&rack)), ("random", Value::Arr(random))],
                ));
            }
            let vars = list(r, "variations");
            if widgets::button(ui, "Store variation", "Store", vars.len() < 16).clicked() {
                cx.apply(command(
                    "storeVariation",
                    "Store variation",
                    vec![("lane", n(lane as f64)), ("rack", s(&rack))],
                ));
            }
            for (i, v) in vars.iter().enumerate() {
                let name = text(v, "name").to_string();
                if widgets::button(ui, &format!("Recall {name}"), &name, true).clicked() {
                    cx.apply(command(
                        "recallVariation",
                        &format!("Recall {name}"),
                        vec![("lane", n(lane as f64)), ("rack", s(&rack)), ("index", n(i as f64))],
                    ));
                }
                if widgets::button(ui, &format!("Delete {name}"), "×", true).clicked() {
                    cx.apply(command(
                        "deleteVariation",
                        "Delete variation",
                        vec![("lane", n(lane as f64)), ("rack", s(&rack)), ("index", n(i as f64))],
                    ));
                }
            }
        });
        // Rows of eight knobs, each with its Map and its grip.
        let mut cells: Vec<(usize, egui::Rect)> = Vec::new();
        for row in (0..count).collect::<Vec<_>>().chunks(8) {
            ui.horizontal(|ui| {
                for &i in row {
                    let m = macros.get(i).cloned().unwrap_or(Value::Null);
                    let cell = ui.vertical(|ui| {
                        macro_knob(ui, cx, r, &rack, i, &m);
                        ui.horizontal(|ui| {
                        grip(ui, cx, &rack, i, &m);
                        let maps = list(&m, "maps").len();
                        let label = if maps > 0 { format!("Map {maps}") } else { "Map".into() };
                        let name = format!("Map {}", macro_name(&m, i));
                        if widgets::toggle(ui, &name, &label, on == Some(i), crate::tokens::MONITOR)
                            .on_hover_text(if on == Some(i) {
                                "Click knobs inside the rack to map them (again: unmap); click Map again when done"
                            } else {
                                "Map this macro to parameters inside the rack (or right-click a knob there)"
                            })
                            .clicked()
                        {
                            cx.state.mapping = if on == Some(i) {
                                None
                            } else {
                                Some(Mapping {
                                    lane,
                                    rack: rack.clone(),
                                    macro_: i,
                                })
                            };
                        }
                        });
                    });
                    cells.push((i, cell.response.rect));
                }
            });
        }
        drop_macro(ui, cx, &rack, &cells);
        if let Some(i) = on {
            map_list(ui, cx, r, &rack, i);
        }
        rename_row(ui, cx, &rack);
    });
    macro_menu_ui(ui.ctx(), cx, &rack);
}

/// The field a macro is renamed in, while one is.
fn rename_row(ui: &mut Ui, cx: &mut Cx<'_>, rack: &str) {
    let lane = cx.lane;
    let Some((l, r, i, mut text)) = cx.state.renaming.clone() else {
        return;
    };
    if l != lane || r != rack {
        return;
    }
    let mut done = None;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("Macro {} name", i + 1))
                .font(crate::tokens::small())
                .color(crate::tokens::MUTED),
        );
        let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(140.0));
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Macro name"));
        let id = Id::unique(("macro-rename", lane, rack, i));
        if ui.data(|d| d.get_temp::<bool>(id)).is_none() {
            field.request_focus();
            ui.data_mut(|d| d.insert_temp(id, true));
        }
        let (enter, esc) = ui.input(|k| {
            (
                k.key_pressed(egui::Key::Enter),
                k.key_pressed(egui::Key::Escape),
            )
        });
        if esc {
            done = Some(None);
        } else if enter || field.lost_focus() {
            done = Some(Some(text.clone()));
        }
        if done.is_some() {
            ui.data_mut(|d| d.remove::<bool>(id));
        }
    });
    match done {
        None => cx.state.renaming = Some((l, r, i, text)),
        Some(name) => {
            cx.state.renaming = None;
            let name = name.map(|n| n.trim().chars().take(40).collect::<String>());
            if let Some(n) = name.filter(|n| !n.is_empty()) {
                cx.apply(rename(lane, rack, i, &n));
            }
        }
    }
}

/// The command that names macro `i` of `rack`.
pub fn rename(lane: usize, rack: &str, i: usize, name: &str) -> Value {
    command(
        "setMacro",
        "Rename macro",
        vec![
            ("lane", n(lane as f64)),
            ("rack", s(rack)),
            ("macro", n(i as f64)),
            ("changes", model::obj(vec![("name", s(name))])),
        ],
    )
}

/// A macro's menu: Rename….
fn macro_menu_ui(ctx: &egui::Context, cx: &mut Cx<'_>, rack: &str) {
    let Some((what, picked)) = cx.state.menu_pick(ctx, &format!("macro\u{1f}{rack}\u{1f}")) else {
        return;
    };
    let Some(i) = what
        .rsplit('\u{1f}')
        .next()
        .and_then(|x| x.parse::<usize>().ok())
    else {
        return;
    };
    if picked == "rename" {
        let name = model::find(cx.devices, rack)
            .and_then(|r| list(r, "macros").get(i).map(|m| macro_name(m, i)))
            .unwrap_or_else(|| format!("Macro {}", i + 1));
        cx.state.renaming = Some((cx.lane, rack.to_string(), i, name));
    }
}

/// Macro `i`'s name ("Macro 3" unless renamed).
pub fn macro_name(m: &Value, i: usize) -> String {
    match text(m, "name") {
        "" => format!("Macro {}", i + 1),
        x => x.to_string(),
    }
}

fn macro_knob(ui: &mut Ui, cx: &mut Cx<'_>, _r: &Value, rack: &str, i: usize, m: &Value) {
    let name = macro_name(m, i);
    let v = model::num(m, "value", 0.0);
    let mut k = KnobSpec::new(&name, name.clone(), v, (0.0, 1.0));
    k.reset = 0.0;
    k.text = format!("{}%", (v * 100.0).round());
    let pct = |v: f64| format!("{}%", (v * 100.0).round());
    k.fmt = Some(&pct);
    let (resp, turn) = widgets::knob_cell(ui, Id::unique(("macro", cx.lane, rack, i)), &k);
    if resp.secondary_clicked() {
        cx.state.open_menu(
            format!("macro\u{1f}{rack}\u{1f}{i}"),
            "Macro menu",
            vec![Item::new("rename", "Rename…")],
            resp.interact_pointer_pos().unwrap_or(resp.rect.center()),
        );
    }
    let target = macro_target(cx.lane, rack, i);
    match turn {
        Turn::None => {}
        Turn::Moved(v) => cx.push(Act::live(target, v)),
        Turn::Done(v) => {
            cx.apply(command(
                "setMacro",
                &name,
                vec![
                    ("lane", n(cx.lane as f64)),
                    ("rack", s(rack)),
                    ("macro", n(i as f64)),
                    ("changes", model::obj(vec![("value", n(v))])),
                ],
            ));
            cx.push(Act::end_live(target));
        }
    }
}

/// lite.js macroCurve: where a macro at `x` (0..1) puts a mapping between its Min and Max.
/// `amount` -1..1 (0 a straight line) bends it by an exponent 8^amount; an S-curve (`s`)
/// bends each half, mirrored about the middle.
pub fn macro_curve(x: f64, amount: f64, s_curve: bool) -> f64 {
    let v = if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if amount == 0.0 || !amount.is_finite() {
        return v;
    }
    let e = 8f64.powf(amount.clamp(-1.0, 1.0));
    if !s_curve {
        return v.powf(e);
    }
    if v < 0.5 {
        0.5 * (2.0 * v).powf(e)
    } else {
        1.0 - 0.5 * (2.0 - 2.0 * v).powf(e)
    }
}

/// A macro's grip: dragged onto another macro, it moves there.
fn grip(ui: &mut Ui, cx: &mut Cx<'_>, rack: &str, i: usize, m: &Value) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(14.0, 18.0), egui::Sense::drag());
    let name = macro_name(m, i);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Move {name}"))
    });
    let resp = resp.on_hover_text(format!("Drag {name} onto another macro to move it there"));
    let lit = resp.hovered() || resp.dragged();
    let colour = if lit {
        crate::tokens::TEXT
    } else {
        crate::tokens::MUTED
    };
    for row in 0..3 {
        for col in 0..2 {
            let p = r.center() + egui::vec2(col as f32 * 4.0 - 2.0, row as f32 * 4.0 - 4.0);
            ui.painter().circle_filled(p, 1.0, colour);
        }
    }
    if resp.drag_started() {
        cx.state.macro_drag = Some((cx.lane, rack.to_string(), i));
    }
    if resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

/// A grip let go over another macro of the same rack: `moveMacro` (its Map follows it).
fn drop_macro(ui: &mut Ui, cx: &mut Cx<'_>, rack: &str, cells: &[(usize, egui::Rect)]) {
    let Some((l, r, from)) = cx.state.macro_drag.clone() else {
        return;
    };
    if l != cx.lane || r != rack {
        return;
    }
    let (pos, down) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
    let over = pos.and_then(|p| cells.iter().find(|(_, c)| c.contains(p)).map(|c| c.0));
    if let Some(to) = over.filter(|t| *t != from) {
        if let Some((_, c)) = cells.iter().find(|c| c.0 == to) {
            ui.painter().rect_stroke(
                c.expand(1.0),
                egui::CornerRadius::same(crate::tokens::RADIUS_CHIP),
                egui::Stroke::new(1.5, crate::tokens::ACCENT),
                egui::StrokeKind::Outside,
            );
        }
    }
    if down {
        return;
    }
    cx.state.macro_drag = None;
    let Some(to) = over.filter(|t| *t != from) else {
        return;
    };
    if let Some(m) = cx.state.mapping.as_mut() {
        if m.lane == cx.lane && m.rack == rack && m.macro_ == from {
            m.macro_ = to;
        }
    }
    cx.apply(move_cmd(cx.lane, rack, from, to));
}

/// The command that moves macro `from` of `rack` to `to`.
pub fn move_cmd(lane: usize, rack: &str, from: usize, to: usize) -> Value {
    command(
        "moveMacro",
        "Move macro",
        vec![
            ("lane", n(lane as f64)),
            ("rack", s(rack)),
            ("from", n(from as f64)),
            ("to", n(to as f64)),
        ],
    )
}

/// A small drawing of a mapping's curve (macro across, the parameter up).
fn curve_drawing(ui: &mut Ui, amount: f64, s_curve: bool, name: &str) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(40.0, 24.0), egui::Sense::hover());
    resp.widget_info(|| {
        let mut w = egui::WidgetInfo::labeled(egui::Role::Image, true, format!("{name} curve"));
        w.value = Some(amount);
        w
    });
    let p = ui.painter();
    p.rect_filled(r, egui::CornerRadius::same(2), crate::tokens::SUNKEN);
    let pts: Vec<egui::Pos2> = (0..=20)
        .map(|i| {
            let x = i as f64 / 20.0;
            let y = macro_curve(x, amount, s_curve);
            egui::pos2(
                r.min.x + 1.0 + x as f32 * (r.width() - 2.0),
                r.max.y - 1.0 - y as f32 * (r.height() - 2.0),
            )
        })
        .collect();
    p.add(egui::Shape::line(
        pts,
        egui::Stroke::new(1.5, crate::tokens::ACCENT),
    ));
}

/// The mapped parameters of macro `mi`, each with × to unmap it.
fn map_list(ui: &mut Ui, cx: &mut Cx<'_>, r: &Value, rack: &str, mi: usize) {
    let m = list(r, "macros").get(mi).cloned().unwrap_or(Value::Null);
    let maps = list(&m, "maps");
    if maps.is_empty() {
        ui.label(
            egui::RichText::new(format!(
                "{}: click knobs inside the rack to map them",
                macro_name(&m, mi)
            ))
            .font(crate::tokens::small())
            .color(crate::tokens::MUTED),
        );
        return;
    }
    for p in maps {
        let (device, field) = (text(p, "device"), text(p, "field"));
        let what = model::find(cx.devices, device)
            .map(crate::automation::device_name)
            .unwrap_or_else(|| device.to_string());
        let range = map_range(cx.devices, rack, device, field, p);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("{what} {field}"))
                    .font(crate::tokens::small())
                    .color(crate::tokens::TEXT),
            );
            for end in ["min", "max"] {
                let v = model::num(p, end, if end == "min" { range.0 } else { range.1 });
                let label = if end == "min" { "Min" } else { "Max" };
                let mut k = KnobSpec::new(label, format!("{what} {field} {label}"), v, range);
                k.reset = if end == "min" { range.0 } else { range.1 };
                k.text = fmt_end(v);
                let id = Id::unique(("macro-map-end", cx.lane, rack, mi, device, field, end));
                if let (_, Turn::Done(v)) = widgets::knob_cell(ui, id, &k) {
                    cx.apply(set_map(cx.lane, rack, mi, device, field, end, v));
                }
            }
            // N7f: its curve, drawn beside it, and its shape.
            let curve = model::num(p, "curve", 0.0);
            let s_curve = text(p, "shape") == "s";
            let mut k = KnobSpec::new("Curve", format!("{what} {field} Curve"), curve, (-1.0, 1.0));
            k.reset = 0.0;
            k.text = curve_text(curve);
            let ct = |v: f64| curve_text(v);
            k.fmt = Some(&ct);
            let id = Id::unique(("macro-map-curve", cx.lane, rack, mi, device, field));
            if let (_, Turn::Done(v)) = widgets::knob_cell(ui, id, &k) {
                cx.apply(set_map_value(
                    cx.lane,
                    rack,
                    mi,
                    device,
                    field,
                    "Map curve",
                    "curve",
                    n((v * 100.0).round() / 100.0),
                ));
            }
            curve_drawing(ui, curve, s_curve, &format!("{what} {field}"));
            let shape_name = format!("{what} {field} shape");
            if widgets::toggle(
                ui,
                &shape_name,
                if s_curve { "S" } else { "Pow" },
                s_curve,
                crate::tokens::ACCENT,
            )
            .on_hover_text(if s_curve {
                "An S-curve (the bend on both halves): click for a power curve"
            } else {
                "A power curve: click for an S-curve"
            })
            .clicked()
            {
                cx.apply(set_map_value(
                    cx.lane,
                    rack,
                    mi,
                    device,
                    field,
                    "Map shape",
                    "shape",
                    if s_curve { Value::Null } else { s("s") },
                ));
            }
            if widgets::button(ui, &format!("Unmap {what} {field}"), "×", true).clicked() {
                cx.apply(unmap(cx.lane, rack, mi, device, field));
            }
        });
    }
}

/// The range a mapping's Min and Max cover (macros-ui.js rangeOf): the parameter's own, 0..1
/// for a plug-in's, -1..1 for another macro (a modulation).
fn map_range(devices: &[Value], rack: &str, device: &str, field: &str, p: &Value) -> (f64, f64) {
    if device == rack {
        return (-1.0, 1.0);
    }
    if field.starts_with("param:") {
        return (0.0, 1.0);
    }
    let kind = model::find(devices, device).map(model::kind).unwrap_or("");
    let sp = super::spec::spec(kind);
    match sp.controls.iter().find(|c| c.key == field) {
        Some(c) => (c.min, c.max),
        None => {
            let (a, b) = (model::num(p, "min", 0.0), model::num(p, "max", 1.0));
            (a.min(b), a.max(b).max(a.min(b) + 1e-6))
        }
    }
}

/// A mapping's end as read out (macros-ui.js fmt).
fn fmt_end(v: f64) -> String {
    if v.abs() >= 100.0 {
        format!("{}", v.round())
    } else {
        let t = format!("{v:.2}");
        t.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// A curve's amount as read out (macros-ui.js: "Linear", "+40%").
fn curve_text(v: f64) -> String {
    if v.abs() < 0.005 {
        "Linear".into()
    } else {
        format!("{}{}%", if v > 0.0 { "+" } else { "" }, (v * 100.0).round())
    }
}

/// The command that sets one of a mapping's values (`curve`, `shape`).
#[allow(clippy::too_many_arguments)]
pub fn set_map_value(
    lane: usize,
    rack: &str,
    mi: usize,
    device: &str,
    field: &str,
    label: &str,
    key: &str,
    v: Value,
) -> Value {
    command(
        "setMacroMap",
        label,
        vec![
            ("lane", n(lane as f64)),
            ("rack", s(rack)),
            ("macro", n(mi as f64)),
            ("device", s(device)),
            ("field", s(field)),
            ("changes", model::obj(vec![(key, v)])),
        ],
    )
}

/// The command that sets a mapping's `end` ("min" or "max") to `v`.
pub fn set_map(
    lane: usize,
    rack: &str,
    mi: usize,
    device: &str,
    field: &str,
    end: &str,
    v: f64,
) -> Value {
    command(
        "setMacroMap",
        &format!("Map {end}"),
        vec![
            ("lane", n(lane as f64)),
            ("rack", s(rack)),
            ("macro", n(mi as f64)),
            ("device", s(device)),
            ("field", s(field)),
            ("changes", model::obj(vec![(end, n(v))])),
        ],
    )
}

fn map(lane: usize, rack: &str, mi: usize, device: &str, field: &str) -> Value {
    command(
        "mapMacro",
        "Map macro",
        vec![
            ("lane", n(lane as f64)),
            ("rack", s(rack)),
            ("macro", n(mi as f64)),
            ("device", s(device)),
            ("field", s(field)),
        ],
    )
}

fn unmap(lane: usize, rack: &str, mi: usize, device: &str, field: &str) -> Value {
    command(
        "unmapMacro",
        "Unmap macro",
        vec![
            ("lane", n(lane as f64)),
            ("rack", s(rack)),
            ("macro", n(mi as f64)),
            ("device", s(device)),
            ("field", s(field)),
        ],
    )
}

/// The menu's `what` for a knob's mapping menu.
fn menu_what(rack: &str, device: &str, field: &str) -> String {
    format!("map\u{1f}{rack}\u{1f}{device}\u{1f}{field}")
}

/// What a knob of `device`'s `field` (a device inside a rack of the owner) does besides
/// turning: a right-click opens its "Map to Macro N" menu; a click while a macro of its rack
/// is mapping maps it there (again: unmaps it). Whether the press was taken. The panel's own
/// knobs call this with their response.
pub fn knob_hooks(cx: &mut Cx<'_>, resp: &egui::Response, device: &str, field: &str) -> bool {
    let Some(r) = model::rack_holding(cx.devices, device) else {
        return false;
    };
    let rack = model::id(r).to_string();
    if resp.secondary_clicked() {
        let at = model::mapped_by(r, device, field);
        let items = (0..macro_count(r))
            .map(|i| {
                let m = list(r, "macros").get(i).cloned().unwrap_or(Value::Null);
                Item::toggle(
                    super::IDX[i],
                    format!("Map to {}", macro_name(&m, i)),
                    at == Some(i),
                )
            })
            .collect();
        cx.state.open_menu(
            menu_what(&rack, device, field),
            "Knob menu",
            items,
            resp.interact_pointer_pos().unwrap_or(resp.rect.center()),
        );
        return true;
    }
    if resp.clicked() {
        if let Some(m) = cx
            .state
            .mapping
            .clone()
            .filter(|m| m.lane == cx.lane && m.rack == rack)
        {
            let has = list(r, "macros").get(m.macro_).is_some_and(|x| {
                list(x, "maps")
                    .iter()
                    .any(|p| text(p, "device") == device && text(p, "field") == field)
            });
            cx.apply(if has {
                unmap(cx.lane, &rack, m.macro_, device, field)
            } else {
                map(cx.lane, &rack, m.macro_, device, field)
            });
            return true;
        }
    }
    false
}

/// Draws the mapping menu if one of `rack`'s knobs opened it, and maps what is picked: the
/// macro that maps it already unmaps it; another maps it there (a parameter has one macro).
pub fn menu_ui(ctx: &egui::Context, cx: &mut Cx<'_>, rack: &str) {
    let Some((what, picked)) = cx.state.menu_pick(ctx, &format!("map\u{1f}{rack}\u{1f}")) else {
        return;
    };
    let mut parts = what.split('\u{1f}').skip(2);
    let device = parts.next().unwrap_or("").to_string();
    let field = parts.next().unwrap_or("").to_string();
    let Ok(mi) = picked.parse::<usize>() else {
        return;
    };
    let Some(r) = model::find(cx.devices, rack) else {
        return;
    };
    match model::mapped_by(r, &device, &field) {
        Some(was) if was == mi => cx.apply(unmap(cx.lane, rack, mi, &device, &field)),
        Some(was) => {
            let lane = cx.lane;
            cx.apply(command(
                "batch",
                "Map macro",
                vec![(
                    "cmds",
                    Value::Arr(vec![
                        unmap(lane, rack, was, &device, &field),
                        map(lane, rack, mi, &device, &field),
                    ]),
                )],
            ));
        }
        None => cx.apply(map(cx.lane, rack, mi, &device, &field)),
    }
}

#[cfg(test)]
mod curve_tests {
    use super::*;

    #[test]
    fn the_curve_bends_as_lite_js_does() {
        assert_eq!(macro_curve(0.5, 0.0, false), 0.5);
        assert!(
            (macro_curve(0.5, 1.0 / 3.0, false) - 0.25).abs() < 1e-12,
            "8^(1/3) = 2"
        );
        assert!((macro_curve(0.5, -1.0 / 3.0, false) - 0.5f64.sqrt()).abs() < 1e-12);
        // An S-curve meets the middle and mirrors about it.
        assert!((macro_curve(0.5, 0.7, true) - 0.5).abs() < 1e-12);
        let a = macro_curve(0.25, 0.5, true);
        let b = macro_curve(0.75, 0.5, true);
        assert!((a + b - 1.0).abs() < 1e-12);
        assert_eq!(macro_curve(2.0, 0.3, false), 1.0);
        assert_eq!(macro_curve(f64::NAN, 0.3, false), 0.0);
        assert_eq!(curve_text(0.0), "Linear");
        assert_eq!(curve_text(0.4), "+40%");
        assert_eq!(curve_text(-0.25), "-25%");
    }
}
