//! Ripple's own right-click menus and the loop settings popover (E's 21 Dec asks, as the page's
//! `barmenus.js` and the ▾ by the loop button).
//!
//! - [`Menu`]: a menu of items drawn with the tokens (a reusable widget: each item an AccessKit
//!   menu item, checkable ones with their state), closed by a pick, Escape or a press elsewhere.
//! - The rules, as plain tested functions ported from barmenus.js: the loop bar's items
//!   ([`loop_items`], [`loop_change`]), the sections strip's ([`marker_items`]), whether the
//!   loop brace shows ([`loop_shown`]); and the clip menu's ([`clip_items`]).
//! - [`loop_bar`]: the transport's Loop button and its ▾, whose popover has Loop, Punch-In and
//!   Punch-Out as toggles and says where the loop is.
//!
//! Every change goes through ripple-song (`setLoop`, `addSection`, `renameSection`, the clip
//! commands), as [`Action`]s the Workspace runs.

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Pos2, Rect, Role, Sense, Shape, Stroke,
    StrokeKind, Ui, WidgetInfo,
};
use ripple_song::json::Value;
use ripple_song::time::loop_of;
use ripple_song::Obj;

use super::{num, Action, Arrange};
use crate::mirror::Mirror;
use crate::tokens as t;

/// One line of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Act {
        id: &'static str,
        label: String,
        disabled: bool,
        /// A toggle's state (drawn with a check), None for a plain item.
        on: Option<bool>,
    },
    Sep,
}

impl Item {
    /// A plain item (another view's menus make their own).
    pub fn new(id: &'static str, label: impl Into<String>) -> Item {
        Item::act(id, label)
    }
    /// A toggle shown with its state.
    pub fn toggle(id: &'static str, label: impl Into<String>, on: bool) -> Item {
        Item::act(id, label).on(on)
    }
    fn act(id: &'static str, label: impl Into<String>) -> Item {
        Item::Act {
            id,
            label: label.into(),
            disabled: false,
            on: None,
        }
    }
    fn disabled(mut self, d: bool) -> Item {
        if let Item::Act { disabled, .. } = &mut self {
            *disabled = d;
        }
        self
    }
    fn on(mut self, v: bool) -> Item {
        if let Item::Act { on, .. } = &mut self {
            *on = Some(v);
        }
        self
    }
    /// The id of an item a person can pick (not a separator, not disabled).
    pub fn pickable(&self) -> Option<&'static str> {
        match self {
            Item::Act {
                id,
                disabled: false,
                ..
            } => Some(id),
            _ => None,
        }
    }
    pub fn label(&self) -> Option<&str> {
        match self {
            Item::Act { label, .. } => Some(label),
            Item::Sep => None,
        }
    }
}

/// The loop as setLoop keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoopState {
    pub start: f64,
    pub end: f64,
    pub on: bool,
    pub punch_in: bool,
    pub punch_out: bool,
}

impl LoopState {
    pub fn of_room(room: &Value) -> LoopState {
        let lp = room.as_obj().map(loop_of).unwrap_or_default();
        let truthy = |k: &str| ripple_song::js::truthy(lp.get(k));
        LoopState {
            start: num(lp.get("start")),
            end: num(lp.get("end")),
            on: truthy("on"),
            punch_in: truthy("punchIn"),
            punch_out: truthy("punchOut"),
        }
    }
    pub fn has(&self) -> bool {
        self.end > self.start
    }
}

/// barmenus.js loopShown: the brace is drawn and takes presses when the loop is on, or off
/// with a punch locator on (its ends are the punch points). Off and unused, the strip is the
/// ruler's: a click there moves the playhead (a drag still sets a loop).
pub fn loop_shown(l: &LoopState) -> bool {
    l.has() && (l.on || l.punch_in || l.punch_out)
}

/// barmenus.js loopMenuItems: a right-click at `at` (s, snapped) on the loop bar or the bar
/// numbers, the playhead at `playhead`, the selection's span `sel`.
pub fn loop_items(at: f64, playhead: f64, l: &LoopState, sel: Option<(f64, f64)>) -> Vec<Item> {
    let has = l.has();
    vec![
        Item::act("start-here", "Start loop here"),
        Item::act("end-here", "End loop here").disabled(at <= 0.0),
        Item::act("start-playhead", "Start loop at the playhead"),
        Item::act("end-playhead", "End loop at the playhead").disabled(playhead <= 0.0),
        Item::act("loop-selection", "Loop the selection").disabled(!sel.is_some_and(|s| s.1 > s.0)),
        Item::Sep,
        Item::act("loop-toggle", if l.on { "Loop off" } else { "Loop on" }).on(l.on),
        Item::act("punch-in", "Punch-In")
            .on(l.punch_in)
            .disabled(!has),
        Item::act("punch-out", "Punch-Out")
            .on(l.punch_out)
            .disabled(!has),
    ]
}

/// barmenus.js loopChange: the changes a loop item makes for setLoop, or None. `len` is the
/// length a new loop gets when the other end would be on the wrong side (four bars there).
/// Moving an end turns the loop on.
pub fn loop_change(
    id: &str,
    at: f64,
    playhead: f64,
    l: &LoopState,
    sel: Option<(f64, f64)>,
    len: f64,
) -> Option<Obj> {
    let has = l.has();
    let mut o = Obj::new();
    let mut set = |s: f64, e: f64| {
        o.insert("start", Value::Num(s));
        o.insert("end", Value::Num(e));
        o.insert("on", Value::Bool(true));
    };
    let start = |t: f64, set: &mut dyn FnMut(f64, f64)| {
        let t = t.max(0.0);
        let end = if has && l.end > t { l.end } else { t + len };
        set(t, end);
    };
    let end = |t: f64, set: &mut dyn FnMut(f64, f64)| -> bool {
        if t <= 0.0 {
            return false;
        }
        let s = if has && l.start < t {
            l.start
        } else {
            (t - len).max(0.0)
        };
        set(s, t);
        true
    };
    match id {
        "start-here" => start(at, &mut set),
        "end-here" => {
            if !end(at, &mut set) {
                return None;
            }
        }
        "start-playhead" => start(playhead, &mut set),
        "end-playhead" => {
            if !end(playhead, &mut set) {
                return None;
            }
        }
        "loop-selection" => match sel {
            Some((s, e)) if e > s => set(s, e),
            _ => return None,
        },
        "loop-toggle" if has => {
            o.insert("on", Value::Bool(!l.on));
        }
        "punch-in" if has => {
            o.insert("punchIn", Value::Bool(!l.punch_in));
        }
        "punch-out" if has => {
            o.insert("punchOut", Value::Bool(!l.punch_out));
        }
        _ => return None,
    }
    Some(o)
}

/// The undo step's name for a loop item (app.js runLoopItem).
pub fn loop_label(id: &str, changes: &Obj) -> String {
    match id {
        "start-here" => "Start loop here".into(),
        "start-playhead" => "Start loop at the playhead".into(),
        "end-here" => "End loop here".into(),
        "end-playhead" => "End loop at the playhead".into(),
        "loop-selection" => "Loop the selection".into(),
        "punch-in" | "punch-out" => {
            let (key, name) = if id == "punch-in" {
                ("punchIn", "Punch-In")
            } else {
                ("punchOut", "Punch-Out")
            };
            let on = ripple_song::js::truthy(changes.get(key));
            format!("{name} {}", if on { "on" } else { "off" })
        }
        _ => {
            if ripple_song::js::truthy(changes.get("on")) {
                "Loop on".into()
            } else {
                "Loop off".into()
            }
        }
    }
}

/// barmenus.js markerMenuItems: `mark` the section under the pointer (its name), `next` where
/// the section after it starts.
pub fn marker_items(mark: Option<(&str, f64)>, next: Option<f64>) -> Vec<Item> {
    let named = |verb: &str| match mark {
        Some((name, _)) => format!("{verb} \u{201c}{name}\u{201d}"),
        None => format!("{verb} section"),
    };
    vec![
        Item::act("add-here", "Add section here"),
        Item::act("add-playhead", "Add section at the playhead"),
        Item::Sep,
        Item::act("rename", named("Rename")).disabled(mark.is_none()),
        Item::act("delete", named("Delete")).disabled(mark.is_none()),
        Item::act("loop-section", "Loop this section")
            .disabled(!mark.is_some_and(|(_, t)| next.is_none_or(|n| n > t))),
    ]
}

/// A clip's right-click menu (`n` clips selected, `can_paste`: the clipboard holds clips).
pub fn clip_items(n: usize, can_paste: bool) -> Vec<Item> {
    let many = n > 1;
    vec![
        Item::act("rename", "Rename…").disabled(many),
        Item::Sep,
        Item::act("cut", "Cut"),
        Item::act("copy", "Copy"),
        Item::act("paste", "Paste at the playhead").disabled(!can_paste),
        Item::act("duplicate", "Duplicate"),
        Item::act("split", "Split at the playhead"),
        Item::act("bin", if many { "Delete clips" } else { "Delete" }),
        Item::Sep,
        Item::act(
            "loop-clips",
            if many {
                "Loop these clips"
            } else {
                "Loop this clip"
            },
        ),
        Item::act("consolidate", "Consolidate"),
        Item::act("crop", if many { "Crop clips" } else { "Crop" }),
        Item::act("crossfade", "Crossfade where they meet"),
    ]
}

/// N7c: what an audio clip's menu adds (convert.js openMenu): Separate to Stems (`n` clips),
/// for the time selection when there is one, and the three conversions.
pub fn stem_items(n: usize, range: bool) -> Vec<Item> {
    let mut v = vec![
        Item::Sep,
        Item::act(
            "separate-stems",
            if n > 1 {
                format!("Separate {n} Clips to Stems…")
            } else {
                "Separate to Stems…".into()
            },
        ),
    ];
    if range {
        v.push(Item::act(
            "separate-stems-selection",
            "Separate Stems for Time Selection…",
        ));
    }
    v.extend([
        Item::act("convert-harmony", "Convert Harmony to New MIDI Track"),
        Item::act("convert-melody", "Convert Melody to New MIDI Track"),
        Item::act("convert-drums", "Convert Drums to New MIDI Track"),
    ]);
    v
}

/// N7a: a return track's head right-clicked.
pub fn return_items() -> Vec<Item> {
    vec![Item::act("remove-return", "Delete return track")]
}

/// Which menu is open, and what it acts on.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuKind {
    /// The loop bar or the bar numbers, right-clicked at `at` (s, snapped).
    Loop { at: f64 },
    /// The sections strip at `at`; the section under the pointer and the next one's start.
    Marker {
        at: f64,
        mark: Option<(Value, f64, String)>,
        next: Option<f64>,
    },
    /// A clip (the selected clips: it among them).
    Clip { id: String },
    /// Another view's menu, by its name (the device panel's): the view runs what is picked.
    Named(&'static str),
    /// N7a: a return track's head (`RETURN_LANE + r`).
    Return { lane: usize },
}

/// An open menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub kind: MenuKind,
    pub items: Vec<Item>,
    pub pos: Pos2,
    /// Opened this frame (the press that opened it doesn't close it).
    pub fresh: bool,
}

/// What a menu did this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Open,
    Picked(&'static str),
    Closed,
}

/// The menu's name for AccessKit and its Area's id.
fn menu_name(kind: &MenuKind) -> &'static str {
    match kind {
        MenuKind::Loop { .. } => "Loop menu",
        MenuKind::Marker { .. } => "Section menu",
        MenuKind::Clip { .. } => "Clip menu",
        MenuKind::Return { .. } => "Return track menu",
        MenuKind::Named(n) => n,
    }
}

/// Draws an open menu: its items in a panel at `menu.pos` (kept on the screen).
pub fn show(ctx: &egui::Context, menu: &mut Menu) -> Answer {
    let name = menu_name(&menu.kind);
    let rows = menu
        .items
        .iter()
        .map(|i| match i {
            Item::Sep => 7.0,
            _ => t::MENU_ITEM_H,
        })
        .sum::<f32>();
    let size = vec2(t::MENU_W, rows + 8.0);
    let screen = ctx.content_rect();
    // A menu taller than the window scrolls (the piano roll's 128 CCs).
    let shown_h = size.y.min(screen.height() - 8.0).max(t::MENU_ITEM_H + 8.0);
    let scrolls = shown_h < size.y;
    let pos = pos2(
        menu.pos
            .x
            .min(screen.max.x - size.x - 4.0)
            .max(screen.min.x + 4.0),
        menu.pos
            .y
            .min(screen.max.y - shown_h - 4.0)
            .max(screen.min.y + 4.0),
    );
    let mut picked = None;
    let area = egui::Area::new(Id::unique(("ripple-menu", name)))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let frame = Rect::from_min_size(ui.max_rect().min, vec2(size.x, shown_h));
            if !scrolls {
                items_ui(ui, size, frame, menu, name, &mut picked);
                return;
            }
            egui::ScrollArea::vertical()
                .max_height(shown_h)
                .id_salt(("ripple-menu-scroll", name))
                .show(ui, |ui| items_ui(ui, size, frame, menu, name, &mut picked));
        });
    let fresh = std::mem::take(&mut menu.fresh);
    if let Some(id) = picked {
        return Answer::Picked(id);
    }
    let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    let pressed_elsewhere = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|p| !area.response.rect.contains(p))
    });
    if escape || (!fresh && pressed_elsewhere) {
        Answer::Closed
    } else {
        Answer::Open
    }
}

/// A menu's panel and items (in a scroll area when it is taller than the window).
fn items_ui(
    ui: &mut Ui,
    size: egui::Vec2,
    frame: Rect,
    menu: &Menu,
    name: &'static str,
    picked: &mut Option<&'static str>,
) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Menu, true, name));
    let back = if frame.height() < size.y { frame } else { rect };
    let p = ui.painter();
    p.add(
        egui::epaint::Shadow {
            offset: [0, 10],
            blur: 30,
            spread: 0,
            color: Color32::from_black_alpha(150),
        }
        .as_shape(back, CornerRadius::same(t::RADIUS_MENU)),
    );
    p.rect(
        rect.union(back),
        CornerRadius::same(t::RADIUS_MENU),
        t::PANEL,
        Stroke::new(1.0, t::MENU_LINE),
        StrokeKind::Inside,
    );
    let mut y = rect.min.y + 4.0;
    for item in &menu.items {
        match item {
            Item::Sep => {
                ui.painter().hline(
                    rect.min.x + 8.0..=rect.max.x - 8.0,
                    y + 3.5,
                    Stroke::new(1.0, t::LINE),
                );
                y += 7.0;
            }
            Item::Act {
                id,
                label,
                disabled,
                on,
            } => {
                let r = Rect::from_min_size(
                    pos2(rect.min.x + 4.0, y),
                    vec2(rect.width() - 8.0, t::MENU_ITEM_H),
                );
                y += t::MENU_ITEM_H;
                let sense = if *disabled {
                    Sense::hover()
                } else {
                    Sense::click()
                };
                let resp = ui.interact(r, Id::unique(("ripple-menu-item", name, *id)), sense);
                resp.widget_info(|| {
                    let role = if on.is_some() {
                        Role::MenuItemCheckBox
                    } else {
                        Role::MenuItem
                    };
                    let mut i = WidgetInfo::labeled(role, !*disabled, label);
                    i.selected = *on;
                    i
                });
                let p = ui.painter();
                if resp.hovered() && !*disabled {
                    p.rect_filled(r, CornerRadius::same(t::RADIUS_CHIP), t::PANEL_2);
                }
                let fg = if *disabled {
                    t::TEXT.gamma_multiply(0.4)
                } else if *on == Some(false) {
                    t::MUTED
                } else {
                    t::TEXT
                };
                if *on == Some(true) {
                    let c = pos2(r.min.x + 11.0, r.center().y);
                    p.add(Shape::line(
                        vec![
                            c + vec2(-4.0, 0.0),
                            c + vec2(-1.0, 3.0),
                            c + vec2(4.0, -3.5),
                        ],
                        Stroke::new(1.5, t::ACCENT),
                    ));
                }
                p.text(
                    pos2(r.min.x + 22.0, r.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    t::body(),
                    fg,
                );
                if resp.clicked() {
                    *picked = Some(*id);
                }
            }
        }
    }
}

/// Opens a menu at `pos` (one at a time: another closes).
pub fn open(a: &mut Arrange, kind: MenuKind, items: Vec<Item>, pos: Pos2) {
    a.menu = Some(Menu {
        kind,
        items,
        pos,
        fresh: true,
    });
    a.loop_pop = false;
}

/// Runs a menu's picked item.
pub(super) fn act(
    a: &mut Arrange,
    kind: MenuKind,
    id: &str,
    song: &ripple_song::Song,
) -> Vec<Action> {
    let mut out = Vec::new();
    let now = a.playhead;
    let bars4 = |a: &Arrange, t: f64| {
        a.meter
            .as_ref()
            .map_or(8.0, |m| 4.0 * m.bar_len(t.max(0.0)))
    };
    let set_loop = |changes: Obj, label: &str| {
        Action::Apply(super::obj(&[
            ("cmd", "setLoop".into()),
            ("changes", Value::Obj(changes)),
            ("label", label.into()),
        ]))
    };
    match kind {
        MenuKind::Loop { at } => {
            let l = LoopState::of_room(song.room());
            let sel = super::edit::selection_span(a);
            match loop_change(id, at, now, &l, sel, bars4(a, at)) {
                _ if id == "punch-in" => out.push(Action::Run("punchin".into())),
                _ if id == "punch-out" => out.push(Action::Run("punchout".into())),
                Some(c) => {
                    let label = loop_label(id, &c);
                    out.push(set_loop(c, &label));
                }
                None if id == "loop-toggle" => out.push(Action::Run("loop".into())),
                None => {}
            }
        }
        MenuKind::Marker { at, mark, next } => match id {
            "add-here" | "add-playhead" => {
                let t = if id == "add-here" { at } else { now };
                a.name_next_section = true;
                out.push(Action::Apply(super::obj(&[
                    ("cmd", "addSection".into()),
                    ("t", Value::Num(t.max(0.0))),
                    ("name", "Section".into()),
                    ("label", "Add section".into()),
                ])));
            }
            "rename" => {
                if let Some((mid, _, name)) = mark {
                    a.editing = Some(super::Editing::Section {
                        id: mid,
                        text: name,
                    });
                    a.focus_edit = true;
                }
            }
            "delete" => {
                if let Some((mid, ..)) = mark {
                    out.push(Action::Apply(super::obj(&[
                        ("cmd", "renameSection".into()),
                        ("id", mid),
                        ("name", "".into()),
                        ("label", "Delete section".into()),
                    ])));
                }
            }
            "loop-section" => {
                if let Some((_, t, _)) = mark {
                    let end = next.unwrap_or_else(|| {
                        let clips = a.index.as_ref().map_or(0.0, |i| i.end);
                        clips.max(t + bars4(a, t))
                    });
                    let mut c = Obj::new();
                    c.insert("start", Value::Num(t));
                    c.insert("end", Value::Num(end));
                    c.insert("on", Value::Bool(true));
                    out.push(set_loop(c, "Loop this section"));
                }
            }
            _ => {}
        },
        MenuKind::Clip { id: clip } => match id {
            "rename" => {
                if let Some(e) = a.index.as_ref().and_then(|ix| ix.by_id(&clip)) {
                    a.editing = Some(super::Editing::Clip {
                        id: clip.clone(),
                        midi: e.is_midi(),
                        text: e.name.clone(),
                    });
                    a.focus_edit = true;
                }
            }
            "loop-clips" => {
                if let Some((s, e)) = super::edit::span_of_selected(a) {
                    let mut c = Obj::new();
                    c.insert("start", Value::Num(s));
                    c.insert("end", Value::Num(e));
                    c.insert("on", Value::Bool(true));
                    out.push(set_loop(c, "Set loop"));
                }
            }
            other => out.push(Action::Run(other.into())),
        },
        MenuKind::Named(_) => {}
        MenuKind::Return { lane } => {
            a.row = Some(lane);
            out.push(Action::Run(id.into()));
        }
    }
    out
}

// ---- The loop settings popover ----

/// The transport's Loop button (on or off) and its ▾, which opens the loop settings: Loop,
/// Punch-In and Punch-Out as toggles, and where the loop is. Every toggle runs its command.
pub fn loop_bar(ui: &mut Ui, a: &mut Arrange, mirror: &Mirror) -> Vec<Action> {
    let mut out = Vec::new();
    let l = LoopState::of_room(mirror.song().room());
    let size = vec2(28.0, 28.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Button, true, "Loop");
        i.selected = Some(l.on);
        i
    });
    let resp = resp.on_hover_text("Loop (Ctrl+L); drag in the ruler's top strip to set it");
    crate::midimap::mark_resp(ui, &resp, || "transport:loop".into());
    crate::help::lessons::spot(ui, "loop", resp.rect);
    paint_chip(ui, r, l.on, resp.hovered());
    // The loop arrows: a circle with an arrowhead.
    let fg = if l.on { t::ON_ACCENT } else { t::TEXT };
    let c = r.center();
    ui.painter().add(Shape::Path(egui::epaint::PathShape::line(
        (0..=20)
            .map(|k| {
                let a = 0.6 + k as f32 / 20.0 * 5.0;
                c + vec2(a.cos(), a.sin()) * 6.0
            })
            .collect(),
        Stroke::new(1.5, fg),
    )));
    let tip = c + vec2(0.6f32.cos(), 0.6f32.sin()) * 6.0;
    ui.painter().add(Shape::convex_polygon(
        vec![
            tip + vec2(-3.5, -1.0),
            tip + vec2(2.5, -2.5),
            tip + vec2(0.5, 3.0),
        ],
        fg,
        Stroke::NONE,
    ));
    if resp.clicked() {
        out.push(Action::Run("loop".into()));
    }
    let punch = l.punch_in || l.punch_out;
    let (mr, more) = ui.allocate_exact_size(vec2(18.0, 28.0), Sense::click());
    more.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Button, true, "Loop settings");
        i.selected = Some(a.loop_pop);
        i
    });
    let more = more
        .on_hover_text("Loop settings: Punch-In and Punch-Out (right-click the loop bar for more)");
    paint_chip(ui, mr, a.loop_pop, more.hovered());
    let col = if a.loop_pop {
        t::ON_ACCENT
    } else if punch {
        t::RECORD
    } else {
        t::MUTED
    };
    let cc = mr.center();
    ui.painter().add(Shape::convex_polygon(
        vec![
            cc + vec2(-4.0, -2.0),
            cc + vec2(4.0, -2.0),
            cc + vec2(0.0, 3.0),
        ],
        col,
        Stroke::NONE,
    ));
    if more.clicked() {
        a.loop_pop = !a.loop_pop;
        a.loop_pop_fresh = true;
        a.menu = None;
    }
    if a.loop_pop {
        popover(ui.ctx(), a, &l, r.left_bottom() + vec2(0.0, 6.0), &mut out);
    }
    out
}

fn paint_chip(ui: &Ui, r: Rect, on: bool, hover: bool) {
    let (fill, stroke) = if on {
        (t::ACCENT, t::ACCENT)
    } else if hover {
        (t::PANEL_2, t::LINE_HOVER)
    } else {
        (t::PANEL_2, t::LINE)
    };
    ui.painter().rect(
        r,
        CornerRadius::same(t::RADIUS_FIELD),
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
}

fn popover(ctx: &egui::Context, a: &mut Arrange, l: &LoopState, pos: Pos2, out: &mut Vec<Action>) {
    let meter = a.meter.clone();
    let range = match (&meter, l.has()) {
        (Some(m), true) => format!("{} to {}", m.position(l.start), m.position(l.end)),
        _ => "No loop yet: drag in the ruler's top strip, or right-click it".into(),
    };
    let area = egui::Area::new(Id::unique("ripple-loop-pop"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::MENU_LINE))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 14],
                    blur: 40,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                })
                .show(ui, |ui| {
                    ui.set_width(206.0);
                    ui.label(
                        egui::RichText::new("LOOP")
                            .font(t::small())
                            .color(t::MUTED)
                            .strong(),
                    );
                    for (cmd, name, on, enabled) in [
                        ("loop", "Loop", l.on, true),
                        ("punchin", "Punch-In", l.punch_in, l.has()),
                        ("punchout", "Punch-Out", l.punch_out, l.has()),
                    ] {
                        if toggle_row(ui, name, on, enabled, &format!("transport:{cmd}")) {
                            out.push(Action::Run(cmd.into()));
                        }
                    }
                    ui.label(egui::RichText::new(&range).font(t::small()).color(t::MUTED));
                });
        });
    let fresh = std::mem::take(&mut a.loop_pop_fresh);
    let pressed_elsewhere = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|p| !area.response.rect.contains(p))
    });
    if !fresh && pressed_elsewhere {
        // The ▾ itself toggles it (its click comes after this press).
        let on_more = ctx.input(|i| i.pointer.press_origin()).is_some_and(|p| {
            p.y < pos.y && p.x >= pos.x && p.x <= pos.x + 60.0 && p.y > pos.y - 40.0
        });
        if !on_more {
            a.loop_pop = false;
        }
    }
}

/// A toggle as a row: a small switch and its name. Whether it was clicked.
fn toggle_row(ui: &mut Ui, name: &str, on: bool, enabled: bool, map: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(
        vec2(ui.available_width(), 22.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    crate::midimap::mark_resp(ui, &resp, || map.to_string());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::CheckBox, enabled, name);
        i.selected = Some(on);
        i
    });
    let p = ui.painter();
    let dim = if enabled { 1.0 } else { 0.4 };
    let sw = Rect::from_min_size(pos2(r.min.x, r.center().y - 7.0), vec2(26.0, 14.0));
    p.rect_filled(
        sw,
        CornerRadius::same(7),
        if on { t::ACCENT } else { t::PANEL_2 }.gamma_multiply(dim),
    );
    p.rect_stroke(
        sw,
        CornerRadius::same(7),
        Stroke::new(1.0, t::LINE),
        StrokeKind::Inside,
    );
    let knob = if on { sw.max.x - 7.0 } else { sw.min.x + 7.0 };
    p.circle_filled(
        pos2(knob, sw.center().y),
        5.0,
        if on { t::ON_ACCENT } else { t::MUTED }.gamma_multiply(dim),
    );
    p.text(
        pos2(sw.max.x + 8.0, r.center().y),
        Align2::LEFT_CENTER,
        name,
        t::body(),
        t::TEXT.gamma_multiply(dim),
    );
    enabled && resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lp(start: f64, end: f64, on: bool) -> LoopState {
        LoopState {
            start,
            end,
            on,
            ..LoopState::default()
        }
    }
    fn get(o: &Obj, k: &str) -> Option<f64> {
        o.get(k).and_then(Value::as_f64)
    }

    #[test]
    fn loop_items_as_barmenus() {
        let items = loop_items(0.0, 0.0, &lp(0.0, 0.0, false), None);
        let ids: Vec<_> = items.iter().filter_map(Item::pickable).collect();
        // At 0 with no loop, no selection: the ends and the selection can't be picked.
        assert_eq!(ids, vec!["start-here", "start-playhead", "loop-toggle"]);
        let items = loop_items(4.0, 2.0, &lp(1.0, 3.0, true), Some((1.0, 2.0)));
        assert_eq!(items.iter().filter_map(Item::pickable).count(), 8);
        assert!(items.contains(&Item::Act {
            id: "loop-toggle",
            label: "Loop off".into(),
            disabled: false,
            on: Some(true)
        }));
    }

    #[test]
    fn loop_changes_as_barmenus() {
        let l = lp(4.0, 8.0, false);
        // Start past the end: a new loop `len` long; before it, the end kept.
        let c = loop_change("start-here", 10.0, 0.0, &l, None, 2.0).unwrap();
        assert_eq!((get(&c, "start"), get(&c, "end")), (Some(10.0), Some(12.0)));
        let c = loop_change("start-here", 2.0, 0.0, &l, None, 2.0).unwrap();
        assert_eq!((get(&c, "start"), get(&c, "end")), (Some(2.0), Some(8.0)));
        assert_eq!(c.get("on"), Some(&Value::Bool(true)));
        let c = loop_change("end-playhead", 0.0, 6.0, &l, None, 2.0).unwrap();
        assert_eq!((get(&c, "start"), get(&c, "end")), (Some(4.0), Some(6.0)));
        let c = loop_change("end-here", 3.0, 0.0, &l, None, 2.0).unwrap();
        assert_eq!((get(&c, "start"), get(&c, "end")), (Some(1.0), Some(3.0)));
        assert!(loop_change("end-here", 0.0, 0.0, &l, None, 2.0).is_none());
        let c = loop_change("loop-selection", 0.0, 0.0, &l, Some((1.0, 5.0)), 2.0).unwrap();
        assert_eq!((get(&c, "start"), get(&c, "end")), (Some(1.0), Some(5.0)));
        assert!(loop_change("loop-selection", 0.0, 0.0, &l, None, 2.0).is_none());
        let c = loop_change("loop-toggle", 0.0, 0.0, &l, None, 2.0).unwrap();
        assert_eq!(c.get("on"), Some(&Value::Bool(true)));
        let c = loop_change("punch-in", 0.0, 0.0, &l, None, 2.0).unwrap();
        assert_eq!(c.get("punchIn"), Some(&Value::Bool(true)));
        assert_eq!(loop_label("punch-in", &c), "Punch-In on");
        // No loop: toggles change nothing (the caller makes one).
        assert!(loop_change("loop-toggle", 0.0, 0.0, &lp(0.0, 0.0, false), None, 2.0).is_none());
        assert!(loop_change("punch-out", 0.0, 0.0, &lp(0.0, 0.0, false), None, 2.0).is_none());
    }

    #[test]
    fn the_brace_shows_when_on_or_punching() {
        assert!(!loop_shown(&lp(0.0, 4.0, false)));
        assert!(loop_shown(&lp(0.0, 4.0, true)));
        assert!(!loop_shown(&lp(4.0, 4.0, true)));
        let mut l = lp(0.0, 4.0, false);
        l.punch_out = true;
        assert!(loop_shown(&l));
    }

    #[test]
    fn marker_items_as_barmenus() {
        let none = marker_items(None, None);
        let ids: Vec<_> = none.iter().filter_map(Item::pickable).collect();
        assert_eq!(ids, vec!["add-here", "add-playhead"]);
        let some = marker_items(Some(("Verse", 4.0)), Some(8.0));
        assert_eq!(some.iter().filter_map(Item::pickable).count(), 5);
        assert_eq!(some[3].label(), Some("Rename \u{201c}Verse\u{201d}"));
        // A next section at the same place: nothing to loop.
        let same = marker_items(Some(("Verse", 4.0)), Some(4.0));
        assert!(same[5].pickable().is_none());
    }
}
