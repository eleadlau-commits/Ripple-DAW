//! The Audio Effect Rack, the Instrument Rack and the MIDI Effect Rack (devices.js rackCard,
//! racks-ui.js zonedRack): the macros, the chains (each with its name, Mute and Solo, volume
//! and pan; an Instrument or MIDI Effect Rack's with its key, velocity or chain-select zone and
//! Round Robin), "+ Chain", and a chain's devices.
//!
//! An Audio Effect Rack shows every chain with its devices; the others show the chain list and
//! the selected chain's devices beside it (Live's layout). A device inside a chain is drawn
//! here as a small card of its parameters (the registry's, from core/lite.js) whose knobs a
//! macro maps; the panel's own cards take its place when they come.

use egui::{Id, Ui};
use ripple_bridge::LiveTarget;
use ripple_song::Value;

use super::model::{self, command, id, list, n, num, obj, s, text};
use super::widgets::{self, KnobSpec, ZoneTurn};
use super::{macros, Act, Cx};
use crate::knob::{db_text, from_db, to_db, Turn};
use crate::tokens as t;

/// The engine's target for a field of a rack's chain (`chains.2.volume`) or a Drum Rack's
/// return (`returns.0.pan`), turned live.
pub fn chain_target(lane: usize, rack: &str, sub: &str, ci: usize, field: &str) -> LiveTarget {
    LiveTarget::Device {
        lane,
        device: rack.to_string(),
        field: format!("{sub}.{ci}.{field}"),
    }
}

/// An Audio Effect, Instrument or MIDI Effect Rack's card.
pub fn card(ui: &mut Ui, cx: &mut Cx<'_>, r: &Value) {
    let rack = id(r).to_string();
    let name = match text(r, "name") {
        "" => crate::automation::device_name(r),
        x => x.to_string(),
    };
    let on = r.get("on") != Some(&Value::Bool(false));
    let (toggled, _) = widgets::card(
        ui,
        Id::unique(("rack", cx.lane, &rack)),
        &name,
        Some(on),
        |ui| {
            ui.horizontal_top(|ui| {
                macros::panel(ui, cx, r);
                ui.separator();
                if model::kind(r) == "rack" {
                    parallel_chains(ui, cx, r, &rack);
                } else {
                    zoned_chains(ui, cx, r, &rack);
                }
            });
        },
    );
    if toggled {
        cx.apply(set_device(
            cx.lane,
            &rack,
            "Rack on/off",
            vec![("on", Value::Bool(!on))],
        ));
    }
    macros::menu_ui(ui.ctx(), cx, &rack);
}

pub(crate) fn set_device(lane: usize, id: &str, label: &str, changes: Vec<(&str, Value)>) -> Value {
    command(
        "setDevice",
        label,
        vec![
            ("lane", n(lane as f64)),
            ("id", s(id)),
            ("changes", obj(changes)),
        ],
    )
}

fn set_chain(
    lane: usize,
    rack: &str,
    ci: usize,
    label: &str,
    changes: Vec<(&str, Value)>,
) -> Value {
    command(
        "setRackChain",
        label,
        vec![
            ("lane", n(lane as f64)),
            ("rack", s(rack)),
            ("index", n(ci as f64)),
            ("changes", obj(changes)),
        ],
    )
}

/// The volume and pan knobs of a chain (`sub`: "chains") or a Drum Rack return ("returns"),
/// heard as they turn, committed by `commit(label, field, value)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn vol_pan(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    rack: &str,
    sub: &str,
    ci: usize,
    c: &Value,
    who: &str,
    commit: &dyn Fn(&str, &str, f64) -> Value,
) {
    let db = to_db(num(c, "volume", 1.0));
    let mut k = KnobSpec::new("Vol", format!("{who} volume"), db, (-70.0, 6.0));
    k.reset = 0.0;
    k.text = db_text(db);
    k.fmt = Some(&db_text);
    let (_, turn) = widgets::knob_cell(ui, Id::unique((sub, cx.lane, rack, ci, "vol")), &k);
    let target = chain_target(cx.lane, rack, sub, ci, "volume");
    match turn {
        Turn::None => {}
        Turn::Moved(v) => cx.push(Act::live(target, from_db(v))),
        Turn::Done(v) => {
            cx.apply(commit(&format!("{who} volume"), "volume", from_db(v)));
            cx.push(Act::end_live(target));
        }
    }
    let pan = num(c, "pan", 0.0) * 50.0;
    let mut k = KnobSpec::new("Pan", format!("{who} pan"), pan, (-50.0, 50.0));
    k.reset = 0.0;
    k.text = crate::knob::pan_text(pan);
    k.fmt = Some(&crate::knob::pan_text);
    k.sideways = true;
    k.centred = true;
    let (_, turn) = widgets::knob_cell(ui, Id::unique((sub, cx.lane, rack, ci, "pan")), &k);
    let target = chain_target(cx.lane, rack, sub, ci, "pan");
    match turn {
        Turn::None => {}
        Turn::Moved(v) => cx.push(Act::live(target, v / 50.0)),
        Turn::Done(v) => {
            cx.apply(commit(&format!("{who} pan"), "pan", v / 50.0));
            cx.push(Act::end_live(target));
        }
    }
}

/// A chain's name, its Mute (lit while heard, as Live's activator) and Solo.
fn mute_solo(ui: &mut Ui, cx: &mut Cx<'_>, rack: &str, ci: usize, c: &Value, who: &str) {
    let mute = model::flag(c, "mute");
    let solo = model::flag(c, "solo");
    if widgets::toggle(ui, &format!("{who} on"), "M", !mute, t::MUTE)
        .on_hover_text(if mute {
            "Muted: click to hear it"
        } else {
            "Mute this chain"
        })
        .clicked()
    {
        cx.apply(set_chain(
            cx.lane,
            rack,
            ci,
            "Chain mute",
            vec![("mute", Value::Bool(!mute))],
        ));
    }
    if widgets::toggle(ui, &format!("{who} solo"), "S", solo, t::SOLO)
        .on_hover_text("Solo this chain (only soloed chains are heard)")
        .clicked()
    {
        cx.apply(set_chain(
            cx.lane,
            rack,
            ci,
            "Chain solo",
            vec![("solo", Value::Bool(!solo))],
        ));
    }
}

fn chain_name(c: &Value, ci: usize) -> String {
    match text(c, "name") {
        "" => format!("Chain {}", ci + 1),
        x => x.to_string(),
    }
}

fn remove_chain(cx: &mut Cx<'_>, rack: &str, ci: usize, label: &str) {
    cx.apply(command(
        "removeRackChain",
        label,
        vec![
            ("lane", n(cx.lane as f64)),
            ("rack", s(rack)),
            ("index", n(ci as f64)),
        ],
    ));
}

/// An Audio Effect Rack: its chains side by side, each with its devices.
fn parallel_chains(ui: &mut Ui, cx: &mut Cx<'_>, r: &Value, rack: &str) {
    let chains = list(r, "chains");
    ui.vertical(|ui| {
        for (ci, c) in chains.iter().enumerate() {
            let who = chain_name(c, ci);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&who).font(t::body()).color(t::TEXT));
                let lane = cx.lane;
                let rk = rack.to_string();
                vol_pan(ui, cx, rack, "chains", ci, c, &who, &|label, k, v| {
                    set_chain(lane, &rk, ci, label, vec![(k, n(v))])
                });
                mute_solo(ui, cx, rack, ci, c, &who);
                if chains.len() > 1
                    && widgets::button(ui, &format!("Remove {who}"), "×", true).clicked()
                {
                    remove_chain(cx, rack, ci, "Remove chain");
                }
            });
            chain_devices(ui, cx, list(c, "devices"));
        }
        if chains.len() < model::RACK_CHAINS
            && r.get("split").is_none_or(Value::is_null)
            && widgets::button(ui, "Add chain", "+ Chain", true)
                .on_hover_text("Add a chain that runs beside the others (up to eight)")
                .clicked()
        {
            cx.apply(command(
                "addRackChain",
                "Add chain",
                vec![("lane", n(cx.lane as f64)), ("rack", s(rack))],
            ));
        }
    });
}

/// An Instrument or MIDI Effect Rack: the zone tabs and Round Robin, the chain list with each
/// chain's zone, then the selected chain's Chain Select and devices.
fn zoned_chains(ui: &mut Ui, cx: &mut Cx<'_>, r: &Value, rack: &str) {
    let midi = model::kind(r) == "midiRack";
    let key = (cx.lane, rack.to_string());
    let chains = list(r, "chains");
    let sel = cx
        .state
        .chain
        .get(&key)
        .copied()
        .unwrap_or(0)
        .min(chains.len().saturating_sub(1));
    let tab = cx.state.zone_tab.get(&key).copied().unwrap_or("key");
    let selector = num(r, "selector", 0.0);
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            for (k, label, hint) in [
                ("key", "Key", "Key zones: the notes each chain plays"),
                ("vel", "Vel", "Velocity zones: how hard a note must be for each chain"),
                ("sel", "Chain", "Chain-select zones: the chains the Chain Selector picks"),
            ] {
                if widgets::toggle(ui, &format!("{label} zones"), label, tab == k, t::ACCENT)
                    .on_hover_text(hint)
                    .clicked()
                {
                    cx.state.zone_tab.insert(key.clone(), k);
                }
            }
            let rr = model::flag(r, "roundRobin");
            if widgets::toggle(ui, "Round Robin", "RR", rr, t::ACCENT)
                .on_hover_text("Round Robin: each note to the next chain in turn, in place of the chain selector")
                .clicked()
            {
                cx.apply(set_device(cx.lane, rack, "Round Robin", vec![("roundRobin", Value::Bool(!rr))]));
            }
        });
        for (ci, c) in chains.iter().enumerate() {
            let who = chain_name(c, ci);
            ui.horizontal(|ui| {
                let picked = ci == sel;
                if widgets::toggle(ui, &format!("Show {who}"), &who, picked, t::ACCENT)
                    .on_hover_text("Show this chain's devices")
                    .clicked()
                {
                    cx.state.chain.insert(key.clone(), ci);
                }
                let (lo, hi) = if tab == "vel" { (1.0, 127.0) } else { (0.0, 127.0) };
                let z = widgets::Zone::of(c.get(tab), lo, hi);
                let shown_sel = (tab == "sel").then_some(selector);
                let zone_name = format!("{who} {tab} zone");
                match widgets::zone_bar(ui, Id::unique(("zone", cx.lane, rack, ci, tab)), &zone_name, z, shown_sel) {
                    ZoneTurn::None => {}
                    ZoneTurn::Moved(q) => {
                        // Heard as it moves: the zone's numbers, live.
                        for (f, v) in [("lo", q.lo), ("hi", q.hi), ("fadeLo", q.fade_lo), ("fadeHi", q.fade_hi)] {
                            let target = chain_target(cx.lane, rack, "chains", ci, &format!("{tab}.{f}"));
                            cx.push(Act::live(target, v));
                        }
                    }
                    ZoneTurn::Done(q) => {
                        cx.apply(set_chain(cx.lane, rack, ci, "Zone", vec![(tab, q.to_value())]));
                        cx.push(Act::end_live(chain_target(cx.lane, rack, "chains", ci, tab)));
                    }
                }
                mute_solo(ui, cx, rack, ci, c, &who);
                if !midi {
                    let lane = cx.lane;
                    let rk = rack.to_string();
                    vol_pan(ui, cx, rack, "chains", ci, c, &who, &|label, k, v| {
                        set_chain(lane, &rk, ci, label, vec![(k, n(v))])
                    });
                }
                if chains.len() > 1 && widgets::button(ui, &format!("Remove {who}"), "×", true).clicked() {
                    cx.state.chain.insert(key.clone(), ci.saturating_sub(1));
                    remove_chain(cx, rack, ci, "Remove chain");
                }
            });
        }
        let most = model::INST_CHAINS;
        if chains.len() < most
            && widgets::button(ui, "Add chain", "+ Chain", true)
                .on_hover_text(if midi { "Add a chain" } else { "Add a chain with a Synth" })
                .clicked()
        {
            cx.state.chain.insert(key.clone(), chains.len());
            let add = command(
                "addRackChain",
                "Add chain",
                vec![("lane", n(cx.lane as f64)), ("rack", s(rack))],
            );
            cx.apply(if midi {
                add
            } else {
                let synth = command(
                    "insertDevice",
                    "Add chain",
                    vec![
                        ("lane", n(cx.lane as f64)),
                        ("kind", s("synth")),
                        ("into", obj(vec![("rack", s(rack)), ("chain", n(chains.len() as f64))])),
                    ],
                );
                command("batch", "Add chain", vec![("cmds", Value::Arr(vec![add, synth]))])
            });
        }
        // The chain selector picks chains by their chain-select zones.
        let mut k = KnobSpec::new("Chain Select", "Chain Select".into(), selector, (0.0, 127.0));
        k.text = format!("{}", selector.round());
        let (_, turn) = widgets::knob_cell(ui, Id::unique(("selector", cx.lane, rack)), &k);
        let target = LiveTarget::Device {
            lane: cx.lane,
            device: rack.to_string(),
            field: "selector".into(),
        };
        match turn {
            Turn::None => {}
            Turn::Moved(v) => cx.push(Act::live(target, v.round())),
            Turn::Done(v) => {
                cx.apply(set_device(cx.lane, rack, "Chain Selector", vec![("selector", n(v.round()))]));
                cx.push(Act::end_live(target));
            }
        }
    });
    if let Some(c) = chains.get(sel) {
        ui.separator();
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(chain_name(c, sel))
                    .font(t::small())
                    .color(t::MUTED),
            );
            if let Some(p) = c.get("plugin").filter(|p| !p.is_null()) {
                ui.label(
                    egui::RichText::new(format!("VST3: {}", text(p, "name")))
                        .font(t::small())
                        .color(t::TEXT),
                );
            } else if !midi && model::chain_instrument(c).is_none() {
                ui.label(
                    egui::RichText::new("No instrument")
                        .font(t::small())
                        .color(t::MUTED),
                );
            }
            chain_devices(ui, cx, list(c, "devices"));
        });
    }
}

/// A chain's devices in a row: a rack inside is its own card, any other device a card of its
/// parameters.
pub(crate) fn chain_devices(ui: &mut Ui, cx: &mut Cx<'_>, devices: &[Value]) {
    ui.horizontal_wrapped(|ui| {
        for d in devices {
            if matches!(
                model::kind(d),
                "rack" | "instrumentRack" | "midiRack" | "drumRack"
            ) {
                super::card(ui, cx, d);
            } else {
                inner_card(ui, cx, d);
            }
        }
    });
}

/// The parameters a small card shows: the kind's own (its top-level numbers), eight at most.
fn shown_params(d: &Value) -> Vec<(&'static str, String, f64, f64, &'static str, bool)> {
    let Some(k) = crate::automation::env::kind(model::kind(d)) else {
        return Vec::new();
    };
    let prefix = format!("{} ", k.1);
    k.2.iter()
        .filter(|p| !p.0.contains('.') && d.get(p.0).and_then(Value::as_f64).is_some())
        .take(8)
        .map(|p| {
            let label = p.1.strip_prefix(&prefix).unwrap_or(p.1).to_string();
            (p.0, label, p.2, p.3, p.4, p.5)
        })
        .collect()
}

/// A device inside a rack's chain: its name, on, × and a knob per parameter; a knob's
/// right-click maps it to a macro.
pub(crate) fn inner_card(ui: &mut Ui, cx: &mut Cx<'_>, d: &Value) {
    let did = id(d).to_string();
    let name = crate::automation::device_name(d);
    let on = d.get("on") != Some(&Value::Bool(false));
    let lane = cx.lane;
    let rack = model::rack_holding(cx.devices, &did).cloned();
    let (toggled, _) = widgets::card(ui, Id::unique(("dev", lane, &did)), &name, Some(on), |ui| {
        ui.horizontal(|ui| {
            for (field, label, min, max, unit, log) in shown_params(d) {
                let v = num(d, field, min);
                let mut k = KnobSpec::new(&label, format!("{name} {label}"), v, (min, max));
                k.reset = v;
                k.text = if unit.is_empty() {
                    format!("{v:.2}")
                } else {
                    format!(
                        "{} {unit}",
                        if v.abs() >= 100.0 {
                            format!("{v:.0}")
                        } else {
                            format!("{v:.2}")
                        }
                    )
                };
                k.mapped = rack
                    .as_ref()
                    .is_some_and(|r| model::mapped_by(r, &did, field).is_some());
                let _ = log;
                let (resp, turn) =
                    widgets::knob_cell(ui, Id::unique(("param", lane, &did, field)), &k);
                if macros::knob_hooks(cx, &resp, &did, field) {
                    continue;
                }
                let target = LiveTarget::Device {
                    lane,
                    device: did.clone(),
                    field: field.to_string(),
                };
                match turn {
                    Turn::None => {}
                    Turn::Moved(v) => cx.push(Act::live(target, v)),
                    Turn::Done(v) => {
                        cx.apply(set_device(lane, &did, &name, vec![(field, n(v))]));
                        cx.push(Act::end_live(target));
                    }
                }
            }
            if widgets::button(ui, &format!("Remove {name}"), "×", true).clicked() {
                cx.apply(command(
                    "deleteDevice",
                    &format!("Delete {name}"),
                    vec![("lane", n(lane as f64)), ("id", s(&did))],
                ));
            }
        });
    });
    if toggled {
        cx.apply(set_device(
            lane,
            &did,
            &format!("{name} on/off"),
            vec![("on", Value::Bool(!on))],
        ));
    }
}
