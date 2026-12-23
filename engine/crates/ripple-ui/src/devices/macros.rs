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
        // Rows of eight knobs, each with its Map.
        for row in (0..count).collect::<Vec<_>>().chunks(8) {
            ui.horizontal(|ui| {
                for &i in row {
                    let m = macros.get(i).cloned().unwrap_or(Value::Null);
                    ui.vertical(|ui| {
                        macro_knob(ui, cx, r, &rack, i, &m);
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
                }
            });
        }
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
