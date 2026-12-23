//! The groove pool in the piano roll (N7b), as the page's groovepool.js: the clip's groove (a
//! menu: No groove, the pool's built-in swings, then grooves added), Commit, and ▾ the pool's
//! Global Amount and this groove's Base, Quantize, Timing, Random and Velocity; Extract (this
//! clip's timing as a new groove), Rename, Remove, Import and Export (`.agr`, the desktop's file
//! windows). Every edit is a ripple-song groove command (src/cmd/groove.rs), one undo step.

use std::collections::BTreeSet;

use egui::{pos2, vec2, CornerRadius, Id, Rect, Stroke, Ui};
use ripple_song::json::{Obj, Value};

use super::{open_menu, Roll, Which};
use crate::arrange::menus::Item;
use crate::arrange::Action;
use crate::knob::Turn;
use crate::tokens as t;
use crate::widgets;

/// The most grooves the clip's menu lists.
pub const MAX_LISTED: usize = 64;

/// The menu's ids for the pool's grooves, by place.
pub static ITEM_IDS: [&str; MAX_LISTED] = {
    const fn ids() -> [&'static str; MAX_LISTED] {
        [
            "g0", "g1", "g2", "g3", "g4", "g5", "g6", "g7", "g8", "g9", "g10", "g11", "g12", "g13",
            "g14", "g15", "g16", "g17", "g18", "g19", "g20", "g21", "g22", "g23", "g24", "g25",
            "g26", "g27", "g28", "g29", "g30", "g31", "g32", "g33", "g34", "g35", "g36", "g37",
            "g38", "g39", "g40", "g41", "g42", "g43", "g44", "g45", "g46", "g47", "g48", "g49",
            "g50", "g51", "g52", "g53", "g54", "g55", "g56", "g57", "g58", "g59", "g60", "g61",
            "g62", "g63",
        ]
    }
    ids()
};

/// One groove of the pool as the panel shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    pub base: f64,
    pub quantize: f64,
    pub timing: f64,
    pub random: f64,
    pub velocity: f64,
}

fn cmd(name: &str, label: &str, f: impl FnOnce(&mut Obj)) -> Action {
    let mut o = Obj::new();
    o.insert("cmd", name);
    f(&mut o);
    o.insert("label", label);
    Action::Apply(Value::Obj(o))
}

impl Roll {
    /// A Session slot's clip (no groove of its own yet).
    pub fn is_slot(&self) -> bool {
        self.id
            .as_deref()
            .is_some_and(|id| crate::session::parse_slot_clip_id(id).is_some())
    }

    /// The clip's groove's id, if it has one in the pool.
    pub fn clip_groove(&self) -> Option<String> {
        let id = self.groove.clone()?;
        self.groove_list().iter().any(|g| g.0 == id).then_some(id)
    }

    /// The pool's grooves (id, name), built-in ones first.
    pub fn groove_list(&self) -> Vec<(String, String)> {
        self.pool_shown()
            .1
            .into_iter()
            .map(|g| (g.id, g.name))
            .collect()
    }

    /// The pool's Global Amount and grooves.
    pub fn pool_shown(&self) -> (f64, Vec<Shown>) {
        let v = ripple_song::cmd::groove::list(self.pool.as_ref());
        let amount = v.get("amount").and_then(Value::as_f64).unwrap_or(1.0);
        let list = v
            .get("grooves")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .map(|g| {
                        let n = |k: &str| g.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                        Shown {
                            id: g.get("id").and_then(Value::as_str).unwrap_or("").into(),
                            name: g.get("name").and_then(Value::as_str).unwrap_or("").into(),
                            builtin: matches!(g.get("builtin"), Some(Value::Bool(true))),
                            base: n("base"),
                            quantize: n("quantize"),
                            timing: n("timing"),
                            random: n("random"),
                            velocity: n("velocity"),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        (amount, list)
    }

    /// The clip's groove set (None: no groove).
    pub fn set_groove(&self, groove: Option<&str>) -> Vec<Action> {
        let Some(id) = self.id.clone() else {
            return Vec::new();
        };
        let label = if groove.is_some() {
            "Groove"
        } else {
            "No groove"
        };
        vec![cmd("setClipGroove", label, |o| {
            o.insert("id", id.as_str());
            o.insert("groove", groove.unwrap_or(""));
        })]
    }

    /// The groove picked in the clip's menu (its id there: `none` or `gN`).
    pub fn pick_groove(&self, item: &str) -> Vec<Action> {
        if item == "none" {
            return self.set_groove(None);
        }
        let Some(i) = ITEM_IDS.iter().position(|x| *x == item) else {
            return Vec::new();
        };
        match self.groove_list().get(i) {
            Some((id, _)) => self.set_groove(Some(id)),
            None => Vec::new(),
        }
    }

    /// After Extract or Import: the groove the pool gained goes on the clip.
    pub fn groove_follow(&mut self) -> Vec<Action> {
        let Some(known) = self.groove_known.take() else {
            return Vec::new();
        };
        let now: Vec<String> = self.groove_list().into_iter().map(|g| g.0).collect();
        match now.iter().find(|id| !known.contains(*id)) {
            Some(id) => self.set_groove(Some(id)),
            None => {
                // Not there yet (the command is on its way): keep waiting, a frame or two.
                self.groove_wait += 1;
                if self.groove_wait < 3 {
                    self.groove_known = Some(known);
                }
                Vec::new()
            }
        }
    }

    fn remember_pool(&mut self) {
        self.groove_wait = 0;
        self.groove_known = Some(
            self.groove_list()
                .into_iter()
                .map(|g| g.0)
                .collect::<BTreeSet<String>>(),
        );
    }
}

/// The ▾ panel: the pool's Global Amount and the clip's groove's settings.
pub fn pop(ctx: &egui::Context, r: &mut Roll, out: &mut Vec<Action>) {
    if !r.groove_pop {
        return;
    }
    let (amount, list) = r.pool_shown();
    let cur = r
        .clip_groove()
        .and_then(|id| list.iter().find(|g| g.id == id).cloned());
    let pos = pos2(r.groove_at.max.x - 250.0, r.groove_at.max.y + 4.0);
    let area = egui::Area::new(Id::unique("roll-groove-pop"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::MENU_LINE))
                .corner_radius(CornerRadius::same(t::RADIUS_MENU))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| panel(ui, r, amount, cur.as_ref(), out));
        });
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let pressed_out = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer.press_origin().is_some_and(|p| {
                !area.response.rect.contains(p) && !r.groove_at.contains(p) && r.menu.is_none()
            })
    });
    if (esc && !r.groove_naming) || pressed_out {
        r.groove_pop = false;
    }
}

fn panel(ui: &mut Ui, r: &mut Roll, amount: f64, cur: Option<&Shown>, out: &mut Vec<Action>) {
    ui.set_width(240.0);
    let title = match cur {
        Some(g) => format!("Groove pool · {}", g.name),
        None => "Groove pool (pick a groove for this clip)".into(),
    };
    ui.label(egui::RichText::new(title).font(t::small()).color(t::MUTED));
    // Its name (grooves added to the pool can be renamed).
    if let Some(g) = cur.filter(|g| !g.builtin) {
        if !r.groove_naming {
            r.groove_name = g.name.clone();
        }
        let resp = ui.add(
            egui::TextEdit::singleline(&mut r.groove_name)
                .id(Id::unique("roll-groove-name"))
                .desired_width(220.0)
                .font(t::small()),
        );
        let name = r.groove_name.clone();
        resp.widget_info(|| {
            egui::WidgetInfo::text_edit(true, String::new(), name.clone(), "Groove name")
        });
        r.groove_naming = resp.has_focus();
        if resp.lost_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && !r.groove_name.trim().is_empty()
            && r.groove_name != g.name
        {
            let (id, n) = (g.id.clone(), r.groove_name.clone());
            out.push(cmd("renameGroove", "Rename groove", |o| {
                o.insert("groove", id.as_str());
                o.insert("name", n.as_str());
            }));
        }
    }
    let enabled = cur.is_some();
    ui.horizontal(|ui| {
        if let Some(v) = slider(
            ui,
            &mut r.groove_held,
            "amount",
            "Amount",
            amount,
            (0.0, 1.3),
            true,
        ) {
            out.push(cmd("setGroovePool", "Groove amount", |o| {
                o.insert("amount", v);
            }));
        }
        // Base: a menu.
        let base = cur.map_or(0.25, |g| g.base);
        let name = ripple_song::groove::BASES
            .iter()
            .find(|b| (b.0 - base).abs() < 1e-6)
            .map_or("1/16", |b| b.1);
        let (rect, _) = ui.allocate_exact_size(vec2(112.0, 40.0), egui::Sense::hover());
        if widgets::menu_cell(
            ui,
            rect,
            Id::unique("roll-groove-base"),
            "Groove: Base",
            "Base",
            name,
            enabled,
        )
        .clicked()
        {
            let items = ripple_song::groove::BASES
                .iter()
                .zip(BASE_IDS)
                .map(|(b, id)| Item::toggle(id, b.1, (b.0 - base).abs() < 1e-6))
                .collect();
            let at = Rect::from_min_size(rect.min + vec2(0.0, 18.0), vec2(rect.width(), 18.0));
            open_menu(r, Which::GrooveBase, items, at);
        }
    });
    let g = cur.cloned();
    let gv = |f: fn(&Shown) -> f64| g.as_ref().map_or(0.0, f);
    let mut set = |k: &'static str, v: f64| {
        if let Some(g) = &g {
            let id = g.id.clone();
            out.push(cmd("setGroovePool", "Groove", |o| {
                o.insert("groove", id.as_str());
                let mut ch = Obj::new();
                ch.insert(k, v);
                o.insert("changes", Value::Obj(ch));
            }));
        }
    };
    ui.horizontal(|ui| {
        if let Some(v) = slider(
            ui,
            &mut r.groove_held,
            "quantize",
            "Quantize",
            gv(|g| g.quantize),
            (0.0, 1.0),
            enabled,
        ) {
            set("quantize", v);
        }
        if let Some(v) = slider(
            ui,
            &mut r.groove_held,
            "timing",
            "Timing",
            gv(|g| g.timing),
            (0.0, 1.0),
            enabled,
        ) {
            set("timing", v);
        }
    });
    ui.horizontal(|ui| {
        if let Some(v) = slider(
            ui,
            &mut r.groove_held,
            "random",
            "Random",
            gv(|g| g.random),
            (0.0, 1.0),
            enabled,
        ) {
            set("random", v);
        }
        if let Some(v) = slider(
            ui,
            &mut r.groove_held,
            "velocity",
            "Velocity",
            gv(|g| g.velocity),
            (-1.0, 1.0),
            enabled,
        ) {
            set("velocity", v);
        }
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let multi_or_slot = r.multi.is_some() || r.is_slot();
        if widgets::button(ui, "Extract groove", "Extract", !multi_or_slot).clicked() {
            if let Some(id) = r.id.clone() {
                r.remember_pool();
                out.push(cmd("extractGroove", "Extract groove", |o| {
                    o.insert("id", id.as_str());
                }));
            }
        }
        let desktop = cfg!(windows);
        if widgets::button(ui, "Import a groove file", "Import…", desktop).clicked() {
            import(r, out);
        }
        if widgets::button(ui, "Export the groove", "Export", desktop && enabled).clicked() {
            if let Some(g) = &cur {
                export(r, &g.id, &g.name, out);
            }
        }
        let removable = cur.is_some_and(|g| !g.builtin);
        if widgets::button(ui, "Remove groove", "Remove", removable).clicked() {
            if let Some(g) = cur {
                let id = g.id.clone();
                out.push(cmd("removeGroove", "Remove groove", |o| {
                    o.insert("groove", id.as_str());
                }));
            }
        }
    });
}

/// A slider of the panel: what it was let go at (a drag shows where it is meanwhile).
fn slider(
    ui: &mut Ui,
    held: &mut Option<(&'static str, f64)>,
    key: &'static str,
    label: &str,
    v: f64,
    (lo, hi): (f64, f64),
    on: bool,
) -> Option<f64> {
    let shown = match *held {
        Some((k, x)) if k == key => x,
        _ => v,
    };
    let text = format!("{}%", (shown * 100.0).round());
    let name = format!("Groove: {label}");
    let (rect, _) = ui.allocate_exact_size(vec2(112.0, 40.0), egui::Sense::hover());
    let cell = widgets::Cell {
        name: &name,
        label,
        norm: ((shown - lo) / (hi - lo)).clamp(0.0, 1.0),
        reset: ((if key == "amount" { 1.0 } else { 0.0 }) - lo) / (hi - lo),
        text: &text,
        step: 0.01 / (hi - lo),
        automated: false,
        overridden: false,
        enabled: on,
        mapped: false,
    };
    let (_, turn) = widgets::slider(ui, rect, Id::unique(("roll-groove", key)), &cell);
    match turn {
        Turn::Moved(n) => {
            *held = Some((key, lo + n * (hi - lo)));
            None
        }
        Turn::Done(n) => {
            *held = None;
            Some(((lo + n * (hi - lo)) * 100.0).round() / 100.0)
        }
        Turn::None => None,
    }
}

/// Base's menu ids, as groove::BASES.
pub const BASE_IDS: [&str; 6] = ["base-0", "base-1", "base-2", "base-3", "base-4", "base-5"];

/// The Base picked in its menu.
pub fn pick_base(r: &Roll, item: &str) -> Vec<Action> {
    let Some(i) = BASE_IDS.iter().position(|x| *x == item) else {
        return Vec::new();
    };
    let Some(g) = r.clip_groove() else {
        return Vec::new();
    };
    let b = ripple_song::groove::BASES[i].0;
    vec![cmd("setGroovePool", "Groove", |o| {
        o.insert("groove", g.as_str());
        let mut ch = Obj::new();
        ch.insert("base", b);
        o.insert("changes", Value::Obj(ch));
    })]
}

#[cfg(windows)]
fn import(r: &mut Roll, out: &mut Vec<Action>) {
    let Some(p) = rfd::FileDialog::new()
        .add_filter("Groove", &["agr", "json"])
        .pick_file()
    else {
        return;
    };
    match std::fs::read_to_string(&p) {
        Ok(text) => {
            r.remember_pool();
            out.push(cmd("importGroove", "Add groove", |o| {
                o.insert("text", text.as_str());
            }));
        }
        Err(e) => out.push(Action::Status(format!("Couldn't read the groove: {e}"))),
    }
}
#[cfg(not(windows))]
fn import(_: &mut Roll, out: &mut Vec<Action>) {
    out.push(Action::Status(
        "Importing grooves comes with the desktop's file windows".into(),
    ));
}

#[cfg(windows)]
fn export(r: &Roll, id: &str, name: &str, out: &mut Vec<Action>) {
    let Some((_, g)) = ripple_song::groove::find(r.pool.as_ref(), id) else {
        return;
    };
    let file: String = name
        .chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) { ' ' } else { c })
        .collect();
    let Some(p) = rfd::FileDialog::new()
        .add_filter("Groove", &["agr"])
        .set_file_name(format!("{}.agr", file.trim()))
        .save_file()
    else {
        return;
    };
    if let Err(e) = std::fs::write(&p, ripple_song::groove::write_file(&g)) {
        out.push(Action::Status(format!("Couldn't save the groove: {e}")));
    }
}
#[cfg(not(windows))]
fn export(_: &Roll, _: &str, _: &str, out: &mut Vec<Action>) {
    out.push(Action::Status(
        "Exporting grooves comes with the desktop's file windows".into(),
    ));
}
