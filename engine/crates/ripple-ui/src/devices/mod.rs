//! The device panel (N2): the bottom panel, as the page's (`app/web/lite/devices.js`), shows
//! the selected track's chain: its MIDI effects, its instrument and its audio effects, each
//! device a card drawn from its manifest ([`spec`]) with the widget set (`src/widgets.rs`):
//! knobs (drag, Shift finer, double-click resets, the arrows once clicked; values with their
//! units), sliders for whole numbers, switches and menus.
//!
//! - A card's head: its on/off switch, its name (drag it along the chain to move the device;
//!   right-click: Duplicate, Fold, Delete), Presets ▾ (its manifest's factory presets), fold
//!   (‹ ›, the view's: not saved) and × (not the track's own instrument).
//! - "+" after the audio effects: a popover of every device that fits ([`add`]), in
//!   categories, the recent ones first, filtered as you type.
//! - A knob's right-click: Show automation (the track's lane shows that parameter, in
//!   automation mode). An automated knob follows its envelope as the song plays; turned by hand
//!   it overrides it (Re-enable Automation plays it again); with the Automation Arm on and the
//!   song recording, its moves are written (Live's touch), as the heads' knobs (`arrange/head.rs`).
//! - The device last clicked is picked: Ctrl+D duplicates it, Delete removes it
//!   (`device-duplicate`, `device-delete`); a press elsewhere lets it go.
//! - The panel's top edge drags its height (double-click: back to 190; the arrows once
//!   clicked), remembered on this computer with whether it shows (Shift+Tab, `devices`).
//!
//! Every edit is a ripple-song command, one undo step (`setDevice`, `insertDevice`,
//! `deleteDevice`, `duplicateDevice`, `placeDevice`, `setMacro`, `setPlugin`); a knob is heard
//! while it turns through ripple-bridge's `live` (`LiveTarget::Device`) and is one step when let
//! go.

pub mod add;
pub mod spec;

use std::collections::BTreeSet;
use std::rc::Rc;

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Pos2, Rect, Role, Sense};
use egui::{Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo};
use ripple_song::json::{Obj, Value};

use crate::app::View;
use crate::arrange::menus::{self, Answer, Item, Menu, MenuKind};
use crate::arrange::{Action, LiveTarget};
use crate::automation::{self, env};
use crate::bridge::{Transport, RATE};
use crate::knob;
use crate::mirror::Mirror;
use crate::prefs::Prefs;
use crate::tokens as t;
use crate::widgets::{self, Cell, Turn, CELL};
use spec::{Ctl, Curve, Spec};

/// The panel's height when nothing was chosen (splitter.js DEFAULTS.devices), its least, and
/// what the window above it always keeps.
pub const DEFAULT_H: f32 = 190.0;
pub const MIN_H: f32 = 120.0;
pub const KEEP: f32 = 140.0;
/// An arrow key's move of the splitter.
pub const STEP_H: f32 = 16.0;
/// The splitter's grip.
pub const GRIP: f32 = 6.0;
/// A card's head.
pub const HEAD: f32 = 24.0;
/// The track's box at the panel's left.
pub const TRACK_W: f32 = 150.0;
/// A folded card's width.
pub const FOLDED_W: f32 = 28.0;
/// The most columns a card shows at once: a device with more controls (an instrument's
/// dozens) shows them in pages, its head's 1/3 chip turning them.
pub const MAX_COLS: usize = 8;

/// The commands the panel runs (the Workspace adds them to its usable ones).
pub const USABLE: [&str; 3] = ["devices", "device-duplicate", "device-delete"];

const PREF_H: &str = "devices.height";
const PREF_SHOWN: &str = "devices.shown";
const PREF_RECENT: &str = "devices.recent";

/// Where a device runs in the chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Midi,
    Instrument,
    Audio,
}

/// A card as read from the song.
#[derive(Clone, Debug)]
pub struct Card {
    pub id: String,
    pub kind: String,
    /// lite.js deviceName ("Chorus 2", a rack's own name).
    pub title: String,
    pub on: bool,
    pub section: Section,
    /// Its index in the owner's `devices`.
    pub index: usize,
    pub device: Value,
}

/// A track's chain as the panel shows it.
#[derive(Clone, Debug, Default)]
pub struct Chain {
    pub lane: usize,
    pub name: String,
    pub color: Color32,
    pub group: bool,
    pub frozen: bool,
    pub instrument: bool,
    /// In the order drawn: MIDI effects, the instrument, the audio effects.
    pub cards: Vec<Card>,
    /// The plug-ins' names by slot.
    pub plugins: Vec<(i64, String)>,
}

/// The chain of track `lane` (None: no such track).
pub fn chain_of(mirror: &mut Mirror, lane: usize) -> Option<Chain> {
    let row = mirror.tracks().get(lane)?.clone();
    let saved = ripple_song::lite::saved_tracks(mirror.song().room());
    let t = saved.get(&lane).copied();
    let list: &[Value] = t
        .and_then(|t| t.get("devices"))
        .and_then(Value::as_arr)
        .map_or(&[], |a| a.as_slice());
    let data = ripple_bridge::registry::data();
    let role = |k: &str| data.kinds.get(k).map_or("audio", |d| d.role.as_str());
    let mut midi = Vec::new();
    let mut inst = Vec::new();
    let mut audio = Vec::new();
    for (index, d) in list.iter().enumerate() {
        let kind = ripple_song::devices::kind_of(d).to_string();
        let Some(id) = d.get("id").and_then(Value::as_str) else {
            continue;
        };
        let section = match role(&kind) {
            "midi" | "midiRack" => Section::Midi,
            "instrument" | "instrumentRack" if inst.is_empty() && row.instrument => {
                Section::Instrument
            }
            _ => Section::Audio,
        };
        let card = Card {
            id: id.to_string(),
            title: automation::device_name(d),
            on: !matches!(d.get("on"), Some(Value::Bool(false))),
            kind,
            section,
            index,
            device: d.clone(),
        };
        match section {
            Section::Midi => midi.push(card),
            Section::Instrument => inst.push(card),
            Section::Audio => audio.push(card),
        }
    }
    let plugins = t
        .and_then(|t| t.get("plugins"))
        .and_then(Value::as_arr)
        .map(|l| {
            l.iter()
                .filter_map(|p| {
                    let slot = p.get("slot")?.as_f64()? as i64;
                    let name = p.get("name").and_then(Value::as_str).unwrap_or("Plug-in");
                    Some((slot, name.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut cards = midi;
    cards.extend(inst);
    cards.extend(audio);
    Some(Chain {
        lane,
        name: row.name,
        color: row.color,
        group: row.group,
        frozen: row.frozen,
        instrument: row.instrument,
        cards,
        plugins,
    })
}

/// A card's title being dragged along the chain.
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    id: String,
    section: Section,
    /// The gap it would land in, among its section's cards.
    gap: Option<usize>,
}

/// The "+" popover.
#[derive(Clone, Debug, Default)]
pub struct AddPop {
    pub query: String,
    pub category: Option<String>,
    pub hi: Option<usize>,
    fresh: bool,
    anchor: Pos2,
}

/// What an open menu acts on.
#[derive(Clone, Debug, PartialEq)]
enum MenuFor {
    /// A knob: Show automation.
    Knob { id: String, field: String },
    /// A card's head: Duplicate, Fold, Delete.
    Card { id: String },
    /// A menu control: its entries.
    Choice { id: String, key: String },
    /// A card's presets.
    Presets { id: String },
}

/// The panel's state (the view's: nothing here is saved in the song).
#[derive(Clone, Debug)]
pub struct Panel {
    pub shown: bool,
    pub height: f32,
    /// Cards folded (by device id).
    pub folded: BTreeSet<String>,
    /// The page each card shows (by device id; the first when none).
    pub pages: std::collections::HashMap<String, usize>,
    /// The device last clicked: (lane, id).
    pub picked: Option<(usize, String)>,
    /// A knob held: (lane, device id, field, value), until the song has it.
    held: Option<(usize, String, String, f64)>,
    drag: Option<Drag>,
    pub add: Option<AddPop>,
    menu: Option<(MenuFor, Menu)>,
    pub recents: Vec<String>,
    /// The panel's rect last frame.
    pub rect: Rect,
    /// The chain read last, kept until the mirror changes.
    cache: Option<(u64, usize, Rc<Chain>)>,
    /// Something to remember changed (the Workspace keeps it).
    pub prefs_changed: bool,
    start_h: f32,
}

impl Default for Panel {
    fn default() -> Self {
        Panel {
            shown: true,
            height: DEFAULT_H,
            folded: BTreeSet::new(),
            pages: Default::default(),
            picked: None,
            held: None,
            drag: None,
            add: None,
            menu: None,
            recents: Vec::new(),
            rect: Rect::NOTHING,
            cache: None,
            prefs_changed: false,
            start_h: DEFAULT_H,
        }
    }
}

/// The panel's height in a window `screen` points tall (splitter.js clampHeight: the window
/// above keeps [`KEEP`] under the transport bar).
pub fn clamp_height(h: f32, screen: f32) -> f32 {
    let max = (screen - t::BAR_H - 24.0 - KEEP).max(MIN_H);
    h.clamp(MIN_H, max).round()
}

/// How many rows of cells a card body `h` points tall holds, and the columns `n` cells take.
pub fn grid(n: usize, h: f32) -> (usize, usize) {
    let rows = (((h - 8.0) / CELL.y).floor() as usize).max(1);
    (rows, n.div_ceil(rows).max(1))
}

/// How many pages `n` cells take in `rows` rows of [`MAX_COLS`].
pub fn pages(n: usize, rows: usize) -> usize {
    n.div_ceil(rows.max(1) * MAX_COLS).max(1)
}

/// Where a card dropped at gap `gap` of its section lands in the owner's devices
/// (placeDevice's index: counted without the device itself), or None when it stays.
pub fn drop_index(section: &[&Card], from: usize, gap: usize) -> Option<usize> {
    let mut index = match section.get(gap) {
        Some(c) => c.index,
        None => section.last()?.index + 1,
    };
    if from < index {
        index -= 1;
    }
    (index != from).then_some(index)
}

impl Panel {
    /// The panel as this computer remembers it.
    pub fn from_prefs(p: &Prefs) -> Panel {
        Panel {
            shown: p.flag(PREF_SHOWN).unwrap_or(true),
            height: p
                .num(PREF_H)
                .map_or(DEFAULT_H, |h| h.max(MIN_H as f64) as f32),
            recents: p.strings(PREF_RECENT),
            ..Panel::default()
        }
    }

    /// Keeps what changed in `p`.
    pub fn keep(&mut self, p: &mut Prefs) {
        if !std::mem::take(&mut self.prefs_changed) {
            return;
        }
        let h = (self.height != DEFAULT_H).then_some(Value::Num(self.height as f64));
        p.set(PREF_H, h);
        p.set(PREF_SHOWN, (!self.shown).then_some(Value::Bool(false)));
        p.set(
            PREF_RECENT,
            Some(Value::Arr(
                self.recents.iter().map(|k| Value::Str(k.clone())).collect(),
            )),
        );
    }

    /// The selection moved to another track, or the song changed under the panel.
    pub fn forget(&mut self) {
        self.picked = None;
        self.held = None;
        self.drag = None;
        self.menu = None;
        self.add = None;
        self.cache = None;
    }

    /// Whether the panel is in the middle of something that wants the keys (the "+" popover).
    pub fn typing(&self) -> bool {
        self.add.is_some()
    }

    fn chain(&mut self, mirror: &mut Mirror, lane: usize) -> Option<Rc<Chain>> {
        if let Some((v, l, c)) = &self.cache {
            if *v == mirror.version && *l == lane {
                return Some(c.clone());
            }
        }
        let c = Rc::new(chain_of(mirror, lane)?);
        self.cache = Some((mirror.version, lane, c.clone()));
        Some(c)
    }
}

fn obj(fields: &[(&str, Value)]) -> Value {
    crate::arrange::obj(fields)
}

fn set_device(lane: usize, id: &str, changes: Obj, label: &str) -> Action {
    Action::Apply(obj(&[
        ("cmd", "setDevice".into()),
        ("lane", Value::Num(lane as f64)),
        ("id", id.into()),
        ("changes", Value::Obj(changes)),
        ("label", label.into()),
    ]))
}

fn device_cmd(cmd: &str, lane: usize, id: &str, label: &str) -> Action {
    Action::Apply(obj(&[
        ("cmd", cmd.into()),
        ("lane", Value::Num(lane as f64)),
        ("id", id.into()),
        ("label", label.into()),
    ]))
}

/// Runs a command of the list the panel answers (None: not the panel's).
pub fn run(id: &str, p: &mut Panel) -> Option<Vec<Action>> {
    match id {
        "devices" => {
            p.shown = !p.shown;
            p.prefs_changed = true;
            Some(vec![Action::Status(
                if p.shown {
                    "Devices shown"
                } else {
                    "Devices hidden (Shift+Tab shows them)"
                }
                .into(),
            )])
        }
        "device-duplicate" | "device-delete" => {
            let (lane, dev) = p.picked.clone()?;
            p.picked = None;
            Some(vec![if id == "device-duplicate" {
                device_cmd("duplicateDevice", lane, &dev, "Duplicate device")
            } else {
                device_cmd("deleteDevice", lane, &dev, "Remove device")
            }])
        }
        _ => None,
    }
}

/// Static ids for a menu's numbered entries (menu items carry `&'static str` ids).
const IDX: [&str; 64] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
    "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48",
    "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63",
];

/// What a frame needs beside the panel.
struct Ctx<'a> {
    lane: usize,
    song: &'a ripple_song::Song,
    version: u64,
    playhead: f64,
    recording: bool,
    enabled: bool,
}

/// The panel at the window's foot (between the arrangement and the status line), when shown.
pub fn show(
    root: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    mirror: &mut Mirror,
    tr: Transport,
    enabled: bool,
) -> Vec<Action> {
    let mut out = Vec::new();
    if !p.shown {
        p.rect = Rect::NOTHING;
        return out;
    }
    let screen = root.ctx().content_rect().height();
    let h = clamp_height(p.height, screen);
    egui::Panel::bottom("devices")
        .exact_size(h)
        .frame(
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::LINE)),
        )
        .show(root, |ui| {
            p.rect = ui.max_rect();
            splitter(ui, p, screen);
            let lane = view.selected;
            if p.picked.as_ref().is_some_and(|(l, _)| *l != lane) {
                p.forget();
            }
            let Some(chain) = p.chain(mirror, lane) else {
                let r = ui.max_rect();
                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    "No track selected",
                    t::body(),
                    t::QUIET,
                );
                return;
            };
            let cx = Ctx {
                lane,
                song: mirror.song(),
                version: mirror.version,
                playhead: tr.position / RATE,
                recording: tr.recording,
                enabled: enabled && !chain.frozen,
            };
            body(ui, p, view, &chain, &cx, &mut out);
        });
    // A press outside the panel lets the picked device go.
    let pressed_outside = root.ctx().input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|o| !p.rect.contains(o))
    });
    if pressed_outside && p.add.is_none() && p.menu.is_none() {
        p.picked = None;
    }
    out
}

/// The panel's top edge: drag it, double-click it, or click it and use the arrows.
fn splitter(ui: &mut Ui, p: &mut Panel, screen: f32) {
    let r = ui.max_rect();
    let grip = Rect::from_min_size(r.min, vec2(r.width(), GRIP));
    let resp = ui.interact(
        grip,
        Id::unique("devices-splitter"),
        Sense::click_and_drag(),
    );
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Splitter, true, "Panel height");
        i.value = Some(p.height as f64);
        i
    });
    let resp = resp.on_hover_text("Drag to resize the panel. Double-click resets it.");
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if resp.drag_started() {
        p.start_h = clamp_height(p.height, screen);
    }
    if resp.drag_started() || resp.clicked() {
        resp.request_focus();
    }
    if resp.dragged() {
        let dy = ui.input(
            |i| match (i.pointer.interact_pos(), i.pointer.press_origin()) {
                (Some(a), Some(o)) => a.y - o.y,
                _ => 0.0,
            },
        );
        p.height = clamp_height(p.start_h - dy, screen);
    }
    if resp.drag_stopped() {
        p.prefs_changed = true;
    }
    if resp.double_clicked() {
        p.height = DEFAULT_H;
        p.prefs_changed = true;
    }
    if let Some(v) = knob::arrow_keys(
        ui,
        &resp,
        p.height as f64,
        STEP_H as f64 * 10.0 / 10.0,
        false,
    ) {
        p.height = clamp_height(v as f32, screen);
        p.prefs_changed = true;
    }
    let line = if resp.hovered() || resp.dragged() || resp.has_focus() {
        t::ACCENT
    } else {
        t::LINE
    };
    ui.painter()
        .hline(r.x_range(), r.min.y + 0.5, Stroke::new(1.0, line));
}

/// The track's box, the cards, the "+".
fn body(
    ui: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    chain: &Chain,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
) {
    let r = ui.max_rect();
    let inner = Rect::from_min_max(
        pos2(r.min.x + 8.0, r.min.y + GRIP + 4.0),
        pos2(r.max.x - 8.0, r.max.y - 6.0),
    );
    // The track's name and colour (a frozen track says so: its chain rests).
    let tb = Rect::from_min_size(inner.min, vec2(TRACK_W, inner.height()));
    let painter = ui.painter();
    painter.rect_filled(
        Rect::from_min_size(tb.min + vec2(0.0, 2.0), vec2(4.0, 16.0)),
        CornerRadius::same(2),
        chain.color,
    );
    painter.text(
        tb.min + vec2(10.0, 10.0),
        Align2::LEFT_CENTER,
        &chain.name,
        t::body(),
        t::TEXT,
    );
    let note = if chain.frozen {
        "Frozen: its devices rest until it is unfrozen"
    } else if chain.group {
        "Group: its devices play its tracks' sum"
    } else if chain.instrument {
        "Instrument track"
    } else {
        "Audio track"
    };
    painter.text(
        tb.min + vec2(10.0, 28.0),
        Align2::LEFT_CENTER,
        note,
        t::small(),
        t::MUTED,
    );
    let name = chain.name.clone();
    let r = ui
        .interact(tb, Id::unique("devices-track"), Sense::hover())
        .on_hover_text(format!("The devices of {name}"));
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, "Devices"));

    let area = Rect::from_min_max(pos2(tb.max.x + 8.0, inner.min.y), inner.max);
    let card_h = area.height() - 10.0;
    // Each card's width (a folded one's narrow).
    let widths: Vec<f32> = chain
        .cards
        .iter()
        .map(|c| {
            if p.folded.contains(&c.id) {
                return FOLDED_W;
            }
            let n = cells(c);
            let (_, cols) = grid(n, card_h - HEAD - 4.0);
            (cols.min(MAX_COLS) as f32 * CELL.x + 12.0).max(130.0)
        })
        .collect();
    let gap = 8.0;
    let total: f32 = widths.iter().sum::<f32>() + gap * widths.len() as f32 + 40.0;
    let mut child = ui.new_child(UiBuilder::new().max_rect(area));
    egui::ScrollArea::horizontal()
        .id_salt("devices-scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(total, card_h), Sense::hover());
            let mut x = rect.min.x;
            let mut rects = Vec::with_capacity(widths.len());
            for w in &widths {
                rects.push(Rect::from_min_size(pos2(x, rect.min.y), vec2(*w, card_h)));
                x += w + gap;
            }
            // The "+" after the audio effects.
            let plus = Rect::from_min_size(pos2(x, rect.min.y), vec2(28.0, 28.0));
            for (i, c) in chain.cards.iter().enumerate() {
                if !ui.is_rect_visible(rects[i]) && p.drag.is_none() {
                    // Off screen: nothing drawn, but its id kept (nothing to keep).
                    continue;
                }
                card(ui, p, view, chain, c, rects[i], cx, out);
            }
            drag_mark(ui, p, chain, &rects, cx, out);
            add_button(ui, p, chain, plus, cx);
        });
    add_popover(ui.ctx(), p, chain, cx, out);
    menu(ui.ctx(), p, view, chain, cx, out);
}

/// How many cells a card's body has.
fn cells(c: &Card) -> usize {
    if spec::is_rack(&c.kind) {
        return macro_count(&c.device);
    }
    if c.kind == "plugin" {
        return 2;
    }
    spec::spec(&c.kind).controls.len().max(1)
}

/// A rack's macros shown (lite.js macroCountOf: 8 unless set).
fn macro_count(d: &Value) -> usize {
    let n = d
        .get("macroCount")
        .and_then(Value::as_f64)
        .unwrap_or(8.0)
        .round();
    let have = d.get("macros").and_then(Value::as_arr).map_or(0, Vec::len);
    (n.clamp(1.0, 32.0) as usize).min(have)
}

#[allow(clippy::too_many_arguments)]
fn card(
    ui: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    chain: &Chain,
    c: &Card,
    rect: Rect,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
) {
    let picked = p.picked.as_ref().is_some_and(|(_, id)| *id == c.id);
    let folded = p.folded.contains(&c.id);
    let moving = p.drag.as_ref().is_some_and(|d| d.id == c.id);
    let frame = ui.interact(rect, Id::unique(("device-card", &c.id)), Sense::click());
    let title = c.title.clone();
    frame.widget_info(|| WidgetInfo::labeled(Role::Group, true, format!("{title} device")));
    // A press anywhere on the card picks it (Ctrl+D, Delete act on it).
    let pressed = ui.input(|i| {
        i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|o| rect.contains(o))
    });
    if cx.enabled && (pressed || frame.clicked() || frame.secondary_clicked()) {
        p.picked = Some((cx.lane, c.id.clone()));
    }
    let stroke = if picked { t::ACCENT } else { t::LINE };
    ui.painter().rect(
        rect,
        CornerRadius::same(t::RADIUS),
        if moving { t::PANEL_2 } else { t::SUNKEN },
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    let mut cu = ui.new_child(UiBuilder::new().max_rect(rect));
    cu.set_clip_rect(rect.intersect(ui.clip_rect()));
    if !cx.enabled {
        cu.disable();
    }
    let ui = &mut cu;
    let enabled = cx.enabled;
    let lane = cx.lane;
    let sp = spec::spec(&c.kind);
    let top_inst = c.section == Section::Instrument;
    // ---- The head ----
    let on_r = Rect::from_min_size(rect.min + vec2(7.0, 6.0), vec2(12.0, 12.0));
    let on_name = format!("{} on", c.title);
    if widgets::switch(
        ui,
        on_r,
        Id::unique(("device-on", &c.id)),
        &on_name,
        c.on,
        enabled,
    )
    .clicked()
        && enabled
    {
        let mut ch = Obj::new();
        ch.insert("on", Value::Bool(!c.on));
        out.push(set_device(lane, &c.id, ch, &format!("{} on/off", c.title)));
    }
    if folded {
        // Folded: the name runs down the narrow card; › unfolds it.
        let b = Rect::from_min_size(pos2(rect.min.x + 4.0, rect.min.y + 22.0), vec2(20.0, 18.0));
        if widgets::head_button(
            ui,
            b,
            Id::unique(("device-fold", &c.id)),
            &format!("Unfold {}", c.title),
            "›",
            false,
        )
        .clicked()
        {
            p.folded.remove(&c.id);
        }
        let galley = ui
            .painter()
            .layout_no_wrap(c.title.clone(), t::small(), t::TEXT);
        let at = pos2(
            rect.center().x - galley.size().y / 2.0,
            rect.min.y + 46.0 + galley.size().x,
        );
        ui.painter().add(
            egui::epaint::TextShape::new(at, galley, t::TEXT)
                .with_angle(-std::f32::consts::FRAC_PI_2),
        );
        title_drag(
            ui,
            p,
            c,
            Rect::from_min_size(
                pos2(rect.min.x, rect.min.y + 44.0),
                vec2(rect.width(), rect.height() - 44.0),
            ),
            cx,
            out,
        );
        return;
    }
    let mut right = rect.max.x - 6.0;
    let button = |ui: &mut Ui, right: &mut f32, name: String, glyph: &str, on: bool, salt: &str| {
        let w = if glyph.contains(' ') {
            52.0
        } else if glyph.contains('/') {
            26.0
        } else {
            18.0
        };
        *right -= w;
        let r = Rect::from_min_size(pos2(*right, rect.min.y + 3.0), vec2(w, 18.0));
        *right -= 2.0;
        widgets::head_button(ui, r, Id::unique((salt, &c.id)), &name, glyph, on).clicked()
    };
    if !top_inst
        && button(
            ui,
            &mut right,
            format!("Remove {}", c.title),
            "×",
            false,
            "device-remove",
        )
        && enabled
    {
        out.push(device_cmd("deleteDevice", lane, &c.id, "Remove device"));
    }
    if button(
        ui,
        &mut right,
        format!("Fold {}", c.title),
        "‹",
        false,
        "device-fold",
    ) {
        p.folded.insert(c.id.clone());
    }
    let body_h = rect.height() - HEAD - 4.0;
    let (rows, _) = grid(sp.controls.len().max(1), body_h);
    let page_n = pages(sp.controls.len(), rows);
    let page = p.pages.get(&c.id).copied().unwrap_or(0).min(page_n - 1);
    if page_n > 1
        && button(
            ui,
            &mut right,
            format!("Page of {}", c.title),
            &format!("{}/{}", page + 1, page_n),
            false,
            "device-page",
        )
    {
        p.pages.insert(c.id.clone(), (page + 1) % page_n);
    }
    if !sp.presets.is_empty() {
        let open = matches!(&p.menu, Some((MenuFor::Presets { id }, _)) if *id == c.id);
        if button(
            ui,
            &mut right,
            format!("Presets of {}", c.title),
            "Presets ▾",
            open,
            "device-presets",
        ) && enabled
        {
            let items = sp
                .presets
                .iter()
                .take(IDX.len())
                .enumerate()
                .map(|(i, (n, _))| Item::new(IDX[i], n.clone()))
                .collect();
            open_menu(
                p,
                MenuFor::Presets { id: c.id.clone() },
                "Presets menu",
                items,
                pos2(right + 2.0, rect.min.y + 22.0),
            );
        }
    }
    let title_r = Rect::from_min_max(
        pos2(on_r.max.x + 6.0, rect.min.y + 2.0),
        pos2(right - 2.0, rect.min.y + HEAD - 2.0),
    );
    let color = if c.on { t::TEXT } else { t::MUTED };
    let mut job = egui::text::LayoutJob::simple_singleline(c.title.clone(), t::body(), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(title_r.width());
    let g = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(title_r.min.x, title_r.center().y - g.size().y / 2.0),
        g,
        color,
    );
    title_drag(ui, p, c, title_r, cx, out);
    // ---- The body ----
    let body = Rect::from_min_max(
        pos2(rect.min.x + 6.0, rect.min.y + HEAD),
        pos2(rect.max.x - 6.0, rect.max.y - 4.0),
    );
    if !c.on {
        ui.multiply_opacity(0.55);
    }
    if spec::is_rack(&c.kind) {
        rack_body(ui, p, view, c, body, cx, out);
        return;
    }
    if c.kind == "plugin" {
        let slot = c.device.get("slot").and_then(Value::as_f64).unwrap_or(-1.0) as i64;
        let name = chain
            .plugins
            .iter()
            .find(|(s, _)| *s == slot)
            .map_or("Empty slot".to_string(), |x| x.1.clone());
        ui.painter().text(
            body.min + vec2(2.0, 10.0),
            Align2::LEFT_CENTER,
            &name,
            t::body(),
            t::TEXT,
        );
        ui.painter().text(
            body.min + vec2(2.0, 28.0),
            Align2::LEFT_CENTER,
            "Its controls: in its own window",
            t::small(),
            t::MUTED,
        );
        return;
    }
    if sp.controls.is_empty() {
        ui.painter().text(
            body.min + vec2(2.0, 10.0),
            Align2::LEFT_CENTER,
            "No controls",
            t::small(),
            t::QUIET,
        );
    }
    let per = rows * MAX_COLS;
    for i in page * per..sp.controls.len().min((page + 1) * per) {
        let k = i - page * per;
        let (col, row) = (k / rows, k % rows);
        let cell = Rect::from_min_size(
            body.min + vec2(col as f32 * CELL.x, row as f32 * CELL.y),
            CELL,
        );
        if !ui.is_rect_visible(cell) {
            continue;
        }
        control(ui, p, view, c, &sp, i, cell, cx, out);
    }
}

/// A title pressed and dragged along the chain moves the device (its section's cards only:
/// MIDI effects among MIDI effects, audio among audio); right-click opens the card's menu.
fn title_drag(ui: &mut Ui, p: &mut Panel, c: &Card, r: Rect, cx: &Ctx<'_>, _out: &mut [Action]) {
    let movable = c.section != Section::Instrument;
    let sense = if movable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let resp = ui.interact(r, Id::unique(("device-title", &c.id)), sense);
    let title = c.title.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Move {title}")));
    let resp = resp.on_hover_text(if movable {
        "Drag to move this device along the chain; right-click for more"
    } else {
        "The track's instrument; right-click for more"
    });
    if !cx.enabled {
        return;
    }
    if resp.drag_started() && movable {
        p.drag = Some(Drag {
            id: c.id.clone(),
            section: c.section,
            gap: None,
        });
    }
    if resp.secondary_clicked() {
        let pos = resp.interact_pointer_pos().unwrap_or(r.left_bottom());
        let mut items = vec![Item::new("duplicate", "Duplicate")];
        items.push(Item::new("fold", "Fold"));
        if c.section != Section::Instrument {
            items.push(Item::Sep);
            items.push(Item::new("delete", "Delete"));
        }
        open_menu(
            p,
            MenuFor::Card { id: c.id.clone() },
            "Device menu",
            items,
            pos,
        );
    }
}

/// While a title is dragged: the mark where it would land; let go, `placeDevice`.
fn drag_mark(
    ui: &mut Ui,
    p: &mut Panel,
    chain: &Chain,
    rects: &[Rect],
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
) {
    let Some(d) = p.drag.clone() else { return };
    let (pos, down) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
    let section: Vec<(usize, &Card)> = chain
        .cards
        .iter()
        .enumerate()
        .filter(|(_, c)| c.section == d.section)
        .collect();
    let gap = pos.and_then(|pos| {
        let mut best = None;
        let mut best_d = f32::INFINITY;
        for (g, (i, _)) in section.iter().enumerate() {
            for (gg, x) in [(g, rects[*i].min.x), (g + 1, rects[*i].max.x)] {
                let dist = (pos.x - x).abs();
                if dist < best_d {
                    best_d = dist;
                    best = Some(gg);
                }
            }
        }
        best
    });
    if let Some(g) = gap {
        let x = match section.get(g) {
            Some((i, _)) => rects[*i].min.x - 4.0,
            None => section.last().map_or(0.0, |(i, _)| rects[*i].max.x + 4.0),
        };
        let y = rects.first().map_or(0.0..=0.0, |r| r.min.y..=r.max.y);
        ui.painter().vline(x, y, Stroke::new(2.0, t::ACCENT));
    }
    if down {
        p.drag = Some(Drag { gap, ..d });
        return;
    }
    p.drag = None;
    let cards: Vec<&Card> = section.iter().map(|(_, c)| *c).collect();
    let Some(from) = cards.iter().find(|c| c.id == d.id).map(|c| c.index) else {
        return;
    };
    let Some(g) = gap.or(d.gap) else { return };
    if let Some(index) = drop_index(&cards, from, g) {
        out.push(Action::Apply(obj(&[
            ("cmd", "placeDevice".into()),
            ("lane", Value::Num(cx.lane as f64)),
            ("id", d.id.as_str().into()),
            ("index", Value::Num(index as f64)),
            ("label", "Move device".into()),
        ])));
    }
}

/// The automation key of a device's field, when automation can move it.
fn auto_key(c: &Card, field: &str, automatable: bool) -> Option<String> {
    automatable.then(|| env::dev_key(&c.id, field))
}

/// One control of a card in its cell.
#[allow(clippy::too_many_arguments)]
fn control(
    ui: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    c: &Card,
    sp: &Spec,
    i: usize,
    cell: Rect,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
) {
    let ctl = &sp.controls[i];
    let name = format!("{}: {}", c.title, ctl.name);
    let id = Id::unique(("device-ctl", &c.id, &ctl.key));
    let set = ctl.read(&c.device);
    let lane = cx.lane;
    match &ctl.ctl {
        Ctl::Switch => {
            let on = set >= 0.5;
            if widgets::switch_cell(ui, cell, id, &name, &ctl.name, on, cx.enabled).clicked()
                && cx.enabled
            {
                let ch = spec::changes(&c.device, &[(&ctl.key, Value::Bool(!on))]);
                out.push(set_device(
                    lane,
                    &c.id,
                    ch,
                    &format!("{} {}", c.title, ctl.name),
                ));
            }
        }
        Ctl::Menu(names) => {
            let text = ctl.text(set);
            let resp = widgets::menu_cell(ui, cell, id, &name, &ctl.name, &text, cx.enabled);
            if resp.clicked() && cx.enabled {
                let items = names
                    .iter()
                    .take(IDX.len())
                    .enumerate()
                    .map(|(k, n)| Item::toggle(IDX[k], n.clone(), k == set.round() as usize))
                    .collect();
                open_menu(
                    p,
                    MenuFor::Choice {
                        id: c.id.clone(),
                        key: ctl.key.clone(),
                    },
                    "Choice menu",
                    items,
                    resp.rect.left_bottom(),
                );
            }
        }
        Ctl::Knob(curve) => {
            let key = auto_key(c, &ctl.key, ctl.automatable);
            let points = key
                .as_deref()
                .map(|k| view.arrange.auto.points(cx.song, cx.version, lane, k))
                .unwrap_or_default();
            let overridden = key
                .as_deref()
                .is_some_and(|k| view.arrange.auto.overridden(lane, k));
            let writing = key.as_deref().is_some_and(|k| {
                view.arrange
                    .auto
                    .pass
                    .as_ref()
                    .is_some_and(|ps| ps.lane == lane && ps.key == k)
            });
            let shown = match &p.held {
                Some((l, d, f, v)) if *l == lane && *d == c.id && *f == ctl.key => *v,
                _ if !points.is_empty() && !overridden && !writing => {
                    env::value_at(&points, cx.playhead).unwrap_or(set)
                }
                _ => set,
            };
            let text = ctl.text(shown);
            let cellv = Cell {
                name: &name,
                label: &ctl.name,
                norm: ctl.to_norm(shown),
                reset: ctl.to_norm(ctl.default),
                text: &text,
                step: ctl.step(false),
                automated: !points.is_empty(),
                overridden,
                enabled: cx.enabled,
            };
            let (resp, turn) = if *curve == Curve::Int && ctl.max - ctl.min <= 64.0 {
                widgets::slider(ui, cell, id, &cellv)
            } else {
                widgets::param_knob(ui, cell, id, &cellv)
            };
            if resp.secondary_clicked() && cx.enabled {
                if key.is_some() {
                    let pos = resp
                        .interact_pointer_pos()
                        .unwrap_or(resp.rect.left_bottom());
                    open_menu(
                        p,
                        MenuFor::Knob {
                            id: c.id.clone(),
                            field: ctl.key.clone(),
                        },
                        "Knob menu",
                        vec![Item::new("show-automation", "Show automation")],
                        pos,
                    );
                } else {
                    out.push(Action::Status(format!("{} isn't automatable", ctl.name)));
                }
            }
            if !cx.enabled {
                return;
            }
            let (n, done) = match turn {
                Turn::None => return,
                Turn::Moved(n) => (n, false),
                Turn::Done(n) => (n, true),
            };
            let v = ctl.from_norm(n);
            turned(
                p,
                view,
                c,
                ctl,
                key.as_deref(),
                &points,
                shown,
                overridden,
                writing,
                v,
                done,
                cx,
                out,
            );
        }
    }
}

/// A knob turned to `v` (let go when `done`): heard at once; let go, its command (or, while
/// recording with the Automation Arm on, the pass written as automation).
#[allow(clippy::too_many_arguments)]
fn turned(
    p: &mut Panel,
    view: &mut View,
    c: &Card,
    ctl: &spec::Control,
    key: Option<&str>,
    points: &[env::Point],
    shown: f64,
    overridden: bool,
    writing: bool,
    v: f64,
    done: bool,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
) {
    let lane = cx.lane;
    let auto = &mut view.arrange.auto;
    if let Some(key) = key {
        if cx.recording && auto.armed {
            if !writing {
                auto.pass = Some(automation::Pass {
                    lane,
                    key: key.to_string(),
                    before: shown,
                    t0: cx.playhead,
                    written: Vec::new(),
                });
                if !points.is_empty() && !overridden {
                    out.push(Action::Override(lane, Some(key.into()), true));
                }
            }
            if let Some(ps) = auto.pass.as_mut() {
                ps.written.push((cx.playhead, v));
            }
        } else if !points.is_empty() && !overridden {
            auto.overrides.insert((lane, key.to_string()));
            out.push(Action::Override(lane, Some(key.into()), true));
            out.push(Action::Status(format!(
                "{} {} is automated: moving it overrides the automation (Re-enable Automation plays it again)",
                c.title, ctl.name
            )));
        }
    }
    let target = LiveTarget::Device {
        lane,
        device: c.id.clone(),
        field: ctl.key.clone(),
    };
    out.push(Action::Live(target.clone(), v));
    if !done {
        p.held = Some((lane, c.id.clone(), ctl.key.clone(), v));
        return;
    }
    p.held = None;
    let pass = auto.pass.take();
    match (pass, key) {
        (Some(ps), Some(key)) if ps.lane == lane && ps.key == key => {
            let written = env::write_pass(
                points,
                &ps.written,
                key,
                ps.t0,
                cx.playhead,
                Some(ps.before),
            );
            out.push(Action::Apply(automation::set_command(
                lane,
                key,
                &written,
                "Record automation",
            )));
            if !auto.overridden(lane, key) {
                out.push(Action::Override(lane, Some(key.into()), false));
            }
        }
        (other, _) => {
            auto.pass = other;
            let ch = spec::changes(&c.device, &[(&ctl.key, ctl.saved(v))]);
            if !ch.is_empty() {
                out.push(set_device(
                    lane,
                    &c.id,
                    ch,
                    &format!("{} {}", c.title, ctl.name),
                ));
            }
        }
    }
    out.push(Action::EndLive(target));
}

/// A rack's card: its macros as knobs (`setMacro`), and how many chains it has.
fn rack_body(
    ui: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    c: &Card,
    body: Rect,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
) {
    let n = macro_count(&c.device);
    let macros = c
        .device
        .get("macros")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    let (rows, _) = grid(n.max(1), body.height());
    let lane = cx.lane;
    for (i, m) in macros.iter().take(n).enumerate() {
        let (col, row) = (i / rows, i % rows);
        let cell = Rect::from_min_size(
            body.min + vec2(col as f32 * CELL.x, row as f32 * CELL.y),
            CELL,
        );
        let label = m
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Macro")
            .to_string();
        let set = m.get("value").and_then(Value::as_f64).unwrap_or(0.0);
        let field = format!("macro{i}");
        let key = env::dev_key(&c.id, &field);
        let points = view.arrange.auto.points(cx.song, cx.version, lane, &key);
        let overridden = view.arrange.auto.overridden(lane, &key);
        let shown = match &p.held {
            Some((l, d, f, v)) if *l == lane && *d == c.id && *f == field => *v,
            _ if !points.is_empty() && !overridden => {
                env::value_at(&points, cx.playhead).unwrap_or(set)
            }
            _ => set,
        };
        let name = format!("{}: {label}", c.title);
        let text = format!("{}", (shown * 127.0).round());
        let (resp, turn) = widgets::param_knob(
            ui,
            cell,
            Id::unique(("device-macro", &c.id, i)),
            &Cell {
                name: &name,
                label: &label,
                norm: shown,
                reset: 0.0,
                text: &text,
                step: 0.01,
                automated: !points.is_empty(),
                overridden,
                enabled: cx.enabled,
            },
        );
        if resp.secondary_clicked() && cx.enabled {
            let pos = resp
                .interact_pointer_pos()
                .unwrap_or(resp.rect.left_bottom());
            open_menu(
                p,
                MenuFor::Knob {
                    id: c.id.clone(),
                    field: field.clone(),
                },
                "Knob menu",
                vec![Item::new("show-automation", "Show automation")],
                pos,
            );
        }
        match turn {
            Turn::None => {}
            Turn::Moved(v) => {
                if !points.is_empty() && !overridden {
                    view.arrange.auto.overrides.insert((lane, key.clone()));
                    out.push(Action::Override(lane, Some(key.clone()), true));
                }
                p.held = Some((lane, c.id.clone(), field, v));
            }
            Turn::Done(v) => {
                p.held = None;
                let mut ch = Obj::new();
                ch.insert("value", Value::Num((v * 1e6).round() / 1e6));
                out.push(Action::Apply(obj(&[
                    ("cmd", "setMacro".into()),
                    ("lane", Value::Num(lane as f64)),
                    ("rack", c.id.as_str().into()),
                    ("macro", Value::Num(i as f64)),
                    ("changes", Value::Obj(ch)),
                    ("label", label.as_str().into()),
                ])));
            }
        }
    }
    let chains = c
        .device
        .get("chains")
        .and_then(Value::as_arr)
        .map_or(0, Vec::len);
    if chains > 0 {
        ui.painter().text(
            pos2(body.max.x - 2.0, body.max.y - 2.0),
            Align2::RIGHT_BOTTOM,
            format!("{chains} chain{}", if chains == 1 { "" } else { "s" }),
            t::small(),
            t::QUIET,
        );
    }
}

fn open_menu(p: &mut Panel, what: MenuFor, name: &'static str, items: Vec<Item>, pos: Pos2) {
    p.add = None;
    p.menu = Some((
        what,
        Menu {
            kind: MenuKind::Named(name),
            items,
            pos,
            fresh: true,
        },
    ));
}

/// The open menu, and what its pick does.
fn menu(
    ctx: &egui::Context,
    p: &mut Panel,
    view: &mut View,
    chain: &Chain,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
) {
    let Some((what, m)) = p.menu.as_mut() else {
        return;
    };
    let picked = match menus::show(ctx, m) {
        Answer::Open => return,
        Answer::Closed => {
            p.menu = None;
            return;
        }
        Answer::Picked(id) => id,
    };
    let what = what.clone();
    p.menu = None;
    let lane = cx.lane;
    let card = |id: &str| chain.cards.iter().find(|c| c.id == id);
    match what {
        MenuFor::Knob { id, field } => {
            // Show automation: the track's lane shows this parameter, in automation mode.
            let key = env::dev_key(&id, &field);
            view.arrange.auto.set_key(lane, &key);
            view.reveal_selected = true;
            if !view.arrange.auto.on {
                out.push(Action::Run("automation".into()));
            }
            let name = automation::auto_name(
                ripple_song::lite::saved_tracks(cx.song.room())
                    .get(&lane)
                    .copied(),
                &key,
            );
            out.push(Action::Status(format!("Automation: {name}")));
        }
        MenuFor::Card { id } => match picked {
            "duplicate" => out.push(device_cmd("duplicateDevice", lane, &id, "Duplicate device")),
            "delete" => {
                p.picked = None;
                out.push(device_cmd("deleteDevice", lane, &id, "Remove device"));
            }
            "fold" => {
                p.folded.insert(id);
            }
            _ => {}
        },
        MenuFor::Choice { id, key } => {
            let (Some(c), Ok(k)) = (card(&id), picked.parse::<usize>()) else {
                return;
            };
            let sp = spec::spec(&c.kind);
            let Some(ctl) = sp.controls.iter().find(|x| x.key == key) else {
                return;
            };
            let ch = spec::changes(&c.device, &[(&key, ctl.saved(k as f64))]);
            if !ch.is_empty() {
                out.push(set_device(
                    lane,
                    &id,
                    ch,
                    &format!("{} {}", c.title, ctl.name),
                ));
            }
        }
        MenuFor::Presets { id } => {
            let (Some(c), Ok(k)) = (card(&id), picked.parse::<usize>()) else {
                return;
            };
            let sp = spec::spec(&c.kind);
            let Some(pairs) = sp.preset_pairs(k) else {
                return;
            };
            let refs: Vec<(&str, Value)> =
                pairs.iter().map(|(a, b)| (a.as_str(), b.clone())).collect();
            let ch = spec::changes(&c.device, &refs);
            let name = &sp.presets[k].0;
            if ch.is_empty() {
                out.push(Action::Status(format!("{} is already {name}", c.title)));
            } else {
                out.push(set_device(lane, &id, ch, &format!("Load preset {name}")));
            }
        }
    }
}

/// The "+" at the chain's end (not on a frozen track).
fn add_button(ui: &mut Ui, p: &mut Panel, chain: &Chain, r: Rect, cx: &Ctx<'_>) {
    let open = p.add.is_some();
    let what = if chain.group { "group" } else { "track" };
    let resp = widgets::head_button(ui, r, Id::unique("device-add"), "Add a device", "+", open)
        .on_hover_text(format!("Add a device to this {what}"));
    ui.painter().rect_stroke(
        r,
        CornerRadius::same(t::RADIUS_CHIP),
        Stroke::new(1.0, t::LINE),
        StrokeKind::Inside,
    );
    if resp.clicked() && cx.enabled {
        if open {
            p.add = None;
        } else {
            p.menu = None;
            p.add = Some(AddPop {
                fresh: true,
                anchor: r.left_top(),
                ..AddPop::default()
            });
        }
    }
}

/// The popover: a filter field, the categories, the list.
fn add_popover(
    ctx: &egui::Context,
    p: &mut Panel,
    chain: &Chain,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
) {
    let Some(pop) = p.add.as_mut() else { return };
    let entries = add::entries(chain.instrument && !chain.group);
    let cats = add::categories(&entries);
    let recents: Vec<String> = p
        .recents
        .iter()
        .filter(|k| entries.iter().any(|e| &e.kind == *k))
        .cloned()
        .collect();
    let size = vec2(380.0, 320.0);
    let screen = ctx.content_rect();
    let pos = pos2(
        pop.anchor
            .x
            .min(screen.max.x - size.x - 8.0)
            .max(screen.min.x + 8.0),
        (pop.anchor.y - size.y - 6.0).max(screen.min.y + 8.0),
    );
    // Keys while it is open: Escape closes, the arrows move, Enter adds.
    let (esc, enter, down, up) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
            i.consume_key(egui::Modifiers::NONE, Key::Enter),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
        )
    });
    if esc {
        p.add = None;
        return;
    }
    let list = add::shown(&entries, &pop.query, pop.category.as_deref(), &recents);
    if down || up {
        pop.hi = add::move_index(pop.hi, down, list.len());
    }
    let mut chosen: Option<String> = None;
    if enter {
        let at = pop.hi.unwrap_or(0);
        chosen = list.get(at).map(|(_, e)| e.kind.clone());
    }
    let fresh = std::mem::take(&mut pop.fresh);
    let area = egui::Area::new(Id::unique("device-add-pop"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::MENU_LINE))
                .corner_radius(CornerRadius::same(t::RADIUS_MENU))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(size.x - 16.0);
                    ui.set_height(size.y - 16.0);
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut pop.query)
                            .hint_text("Type to find a device")
                            .desired_width(size.x - 16.0),
                    );
                    field.widget_info(|| {
                        WidgetInfo::labeled(Role::SearchInput, true, "Find a device")
                    });
                    if fresh {
                        field.request_focus();
                    }
                    if field.changed() {
                        pop.hi = (!pop.query.trim().is_empty()).then_some(0);
                    }
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(118.0);
                            let mut cat = |ui: &mut Ui, label: &str, key: Option<&str>| {
                                let on =
                                    pop.query.trim().is_empty() && pop.category.as_deref() == key;
                                let b = ui.add(egui::Button::selectable(
                                    on,
                                    egui::RichText::new(label).font(t::small()),
                                ));
                                if b.clicked() {
                                    pop.category = key.map(String::from);
                                    pop.query.clear();
                                    pop.hi = None;
                                }
                            };
                            egui::ScrollArea::vertical()
                                .id_salt("device-add-cats")
                                .max_height(250.0)
                                .show(ui, |ui| {
                                    cat(ui, "All", None);
                                    if !recents.is_empty() {
                                        cat(ui, "Recent", Some("Recent"));
                                    }
                                    for c in &cats {
                                        cat(ui, c, Some(c));
                                    }
                                });
                        });
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .id_salt("device-add-list")
                            .max_width(size.x - 150.0)
                            .max_height(250.0)
                            .show(ui, |ui| {
                                ui.set_width(size.x - 16.0 - 118.0 - 16.0);
                                if list.is_empty() {
                                    ui.label(
                                        egui::RichText::new("Nothing matches")
                                            .font(t::small())
                                            .color(t::QUIET),
                                    );
                                }
                                let mut head: Option<&str> = None;
                                for (k, (c, e)) in list.iter().enumerate() {
                                    if *c != head {
                                        if let Some(c) = c {
                                            ui.label(
                                                egui::RichText::new(*c)
                                                    .font(t::small())
                                                    .color(t::MUTED),
                                            );
                                        }
                                        head = *c;
                                    }
                                    let b = ui
                                        .add(egui::Button::selectable(pop.hi == Some(k), &e.name));
                                    if pop.hi == Some(k) && (down || up) {
                                        b.scroll_to_me(None);
                                    }
                                    if b.clicked() {
                                        chosen = Some(e.kind.clone());
                                    }
                                }
                            });
                    });
                });
        });
    area.response
        .widget_info(|| WidgetInfo::labeled(Role::Dialog, true, "Device list"));
    let pressed_elsewhere = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|o| !area.response.rect.contains(o))
    });
    if let Some(kind) = chosen {
        let name = entries
            .iter()
            .find(|e| e.kind == kind)
            .map_or(kind.clone(), |e| e.name.clone());
        p.recents = add::push_recent(&p.recents, &kind);
        p.prefs_changed = true;
        p.add = None;
        out.push(Action::Apply(obj(&[
            ("cmd", "insertDevice".into()),
            ("lane", Value::Num(cx.lane as f64)),
            ("kind", kind.as_str().into()),
            ("label", format!("Add {name}").into()),
        ])));
        return;
    }
    if pressed_elsewhere && !fresh {
        // The "+" itself toggles it (its click closes it there).
        let on_plus = ctx.input(|i| i.pointer.press_origin()).is_some_and(|o| {
            Rect::from_min_size(
                p.add.as_ref().map_or(Pos2::ZERO, |a| a.anchor),
                vec2(28.0, 28.0),
            )
            .contains(o)
        });
        if !on_plus {
            p.add = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_height_keeps_room_above() {
        assert_eq!(clamp_height(50.0, 900.0), MIN_H);
        assert_eq!(clamp_height(250.4, 900.0), 250.0);
        assert_eq!(clamp_height(5000.0, 900.0), 900.0 - t::BAR_H - 24.0 - KEEP);
        assert_eq!(clamp_height(500.0, 200.0), MIN_H);
    }

    #[test]
    fn many_controls_take_pages() {
        assert_eq!(pages(0, 2), 1);
        assert_eq!(pages(16, 2), 1);
        assert_eq!(pages(17, 2), 2);
        assert_eq!(pages(50, 2), 4);
    }

    #[test]
    fn cells_fill_columns_of_the_rows_that_fit() {
        assert_eq!(grid(6, 130.0), (2, 3));
        assert_eq!(grid(5, 130.0), (2, 3));
        assert_eq!(grid(3, 20.0), (1, 3));
        assert_eq!(grid(0, 130.0), (2, 1));
    }

    fn card(id: &str, index: usize) -> Card {
        Card {
            id: id.into(),
            kind: "chorus".into(),
            title: id.into(),
            on: true,
            section: Section::Audio,
            index,
            device: Value::Null,
        }
    }

    #[test]
    fn a_dropped_card_lands_where_the_mark_was() {
        // The instrument at 0, audio effects at 1, 2, 3.
        let (a, b, c) = (card("a", 1), card("b", 2), card("c", 3));
        let s = vec![&a, &b, &c];
        assert_eq!(drop_index(&s, 1, 3), Some(3)); // a to the end
        assert_eq!(drop_index(&s, 3, 0), Some(1)); // c to the front
        assert_eq!(drop_index(&s, 2, 1), None); // b where it is
        assert_eq!(drop_index(&s, 2, 2), None);
        assert_eq!(drop_index(&s, 1, 2), Some(2)); // a after b
    }

    #[test]
    fn a_turning_knob_is_heard_live_and_its_let_go_is_one_command() {
        ripple_bridge::registry::install();
        let song = ripple_song::Song::new_song("Live", 1.0, 7);
        let cx = Ctx {
            lane: 2,
            song: &song,
            version: 0,
            playhead: 0.0,
            recording: false,
            enabled: true,
        };
        let mut c = card("chorus", 3);
        c.device =
            ripple_song::json::parse(r#"{"id":"chorus","kind":"chorus","rate":0.8}"#).unwrap();
        let sp = spec::spec("chorus");
        let ctl = sp.controls.iter().find(|x| x.key == "rate").unwrap();
        let (mut p, mut view) = (Panel::default(), View::default());
        let target = LiveTarget::Device {
            lane: 2,
            device: "chorus".into(),
            field: "rate".into(),
        };
        let mut out = Vec::new();
        let key = Some("dev:chorus:rate");
        turned(
            &mut p,
            &mut view,
            &c,
            ctl,
            key,
            &[],
            0.8,
            false,
            false,
            2.0,
            false,
            &cx,
            &mut out,
        );
        assert_eq!(out, vec![Action::Live(target.clone(), 2.0)]);
        assert!(p.held.is_some());
        out.clear();
        turned(
            &mut p,
            &mut view,
            &c,
            ctl,
            key,
            &[],
            0.8,
            false,
            false,
            2.5,
            true,
            &cx,
            &mut out,
        );
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[0], Action::Live(target.clone(), 2.5));
        let Action::Apply(cmd) = &out[1] else {
            panic!("{out:?}")
        };
        assert_eq!(
            cmd.to_json(),
            r#"{"cmd":"setDevice","lane":2,"id":"chorus","changes":{"rate":2.5},"label":"chorus Rate"}"#
        );
        assert_eq!(out[2], Action::EndLive(target));
        assert!(p.held.is_none());
    }

    #[test]
    fn the_panel_remembers_its_height_and_recents() {
        let mut prefs = Prefs::memory();
        let mut p = Panel::from_prefs(&prefs);
        assert_eq!(p.height, DEFAULT_H);
        assert!(p.shown);
        p.height = 260.0;
        p.recents = vec!["echo".into()];
        p.prefs_changed = true;
        p.keep(&mut prefs);
        let q = Panel::from_prefs(&prefs);
        assert_eq!(q.height, 260.0);
        assert_eq!(q.recents, ["echo"]);
        assert!(run("devices", &mut p).is_some());
        p.keep(&mut prefs);
        assert!(!Panel::from_prefs(&prefs).shown);
    }
}
