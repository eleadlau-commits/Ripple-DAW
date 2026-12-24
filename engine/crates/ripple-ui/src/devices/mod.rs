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
//! - Racks and plug-ins ([`cards`], [`rack`], [`drum`], [`macros`], [`plugin`]): a rack's card
//!   shows its macros and chains under the head, each device inside a chain the panel's own
//!   card (so a knob there maps to a macro from its right-click: Map to Macro N); a chain's
//!   devices take a card dragged onto them (`placeDevice` into the chain) and give one back
//!   (dragged out to the chain's gaps); a chain clicked is where "+" adds while its rack is the
//!   device picked (a chain's own "+" too). The Plug-ins card (its VST3 slots) sits before the
//!   audio effects; a plug-in's entry shows how it runs, Edit and its parameters.
//! - A return's or the master's head clicked shows its chain (`Arrange::row`).
//!
//! Every edit is a ripple-song command, one undo step (`setDevice`, `insertDevice`,
//! `deleteDevice`, `duplicateDevice`, `placeDevice`, `setMacro`, `setPlugin`); a knob is heard
//! while it turns through ripple-bridge's `live` (`LiveTarget::Device`) and is one step when let
//! go.

pub mod add;
pub mod cards;
pub mod drum;
pub mod faces;
pub mod ir;
pub mod kits;
pub mod macros;
pub mod model;
pub mod picker;
pub mod plugin;
pub mod presets;
pub mod rack;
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
use crate::bridge::Bridge;
use crate::bridge::{Transport, RATE};
use crate::knob;
use crate::mirror::Mirror;
use crate::prefs::Prefs;
use crate::tokens as t;
use crate::widgets::{self, Cell, Turn, CELL};
use spec::{Ctl, Curve, Spec};

pub use cards::{
    body as card_body, handles, is_audio_file, Act, Cx, DeviceUi, DropZone, Mapping, Slot, IDX,
    MASTER_LANE, RETURN_LANE,
};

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
/// A card's height inside a rack's chain: its head and two rows of cells.
pub const INNER_H: f32 = HEAD + 2.0 * CELL.y + 8.0;
/// The Plug-ins card's key among the measured sizes.
const PLUGINS: &str = "\u{1f}plugins";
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
    /// Its index in the owner's `devices` (`usize::MAX` inside a chain).
    pub index: usize,
    pub device: Value,
    /// Inside a rack's chain: the rack and the chain.
    pub inner: Option<(String, usize)>,
    /// Sized to what it shows (inside a chain, or drawn on its own) rather than to the panel.
    pub fit: bool,
}

impl Card {
    /// The card of `d`, a device inside chain `chain` of `rack` (`plugins`: the owner's, for a
    /// plug-in entry's name).
    pub fn inner(d: &Value, plugins: &[Value], rack: &str, chain: usize) -> Card {
        let mut c = Card::of(d, plugins, Section::Audio, usize::MAX);
        c.inner = Some((rack.to_string(), chain));
        c.fit = true;
        c
    }

    fn of(d: &Value, plugins: &[Value], section: Section, index: usize) -> Card {
        let kind = ripple_song::devices::kind_of(d).to_string();
        let section = match (section, role(&kind)) {
            (Section::Audio, "midi" | "midiRack") => Section::Midi,
            (s, _) => s,
        };
        Card {
            id: model::id(d).to_string(),
            title: if kind == "plugin" {
                plugin::entry_title(plugins, d)
            } else {
                automation::device_name(d)
            },
            on: !matches!(d.get("on"), Some(Value::Bool(false))),
            kind,
            section,
            index,
            device: d.clone(),
            inner: None,
            fit: false,
        }
    }
}

/// A kind's role in the chain (the registry's: "midi", "instrument", "audio", a rack's).
pub(crate) fn role(kind: &str) -> &'static str {
    let data = ripple_bridge::registry::data();
    match data.kinds.get(kind).map(|d| d.role.as_str()) {
        Some("midi") => "midi",
        Some("midiRack") => "midiRack",
        Some("instrument") => "instrument",
        Some("instrumentRack") => "instrumentRack",
        _ => "audio",
    }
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
    /// A return or the master (`RETURN_LANE + r`, `MASTER_LANE`).
    pub ret: bool,
    /// The owner's devices and plug-ins as ripple-song reads them (what the rack and plug-in
    /// cards read).
    pub all: Vec<Value>,
    pub plugins: Vec<Value>,
}

/// The chain of the owner on `lane`: a track, a return (`RETURN_LANE + r`) or the master
/// (None: no such owner).
pub fn chain_of(
    mirror: &mut Mirror,
    owners: &mut model::OwnersCache,
    lane: usize,
) -> Option<Chain> {
    let version = mirror.version;
    let (name, color, group, frozen, instrument, list) = if lane >= RETURN_LANE {
        let row = crate::arrange::returns::rows_of(mirror.song())
            .into_iter()
            .find(|r| r.lane == lane)?;
        let room = mirror.song().room();
        let saved = if lane == MASTER_LANE {
            room.get("master")
        } else {
            room.get("returns")
                .and_then(Value::as_arr)
                .and_then(|r| r.get(lane - RETURN_LANE))
        };
        let list: Vec<Value> = saved
            .and_then(|t| t.get("devices"))
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default();
        let name = if row.letter.is_empty() {
            row.name
        } else {
            format!("{} {}", row.letter, row.name)
        };
        (name, row.color, false, false, false, list)
    } else {
        let row = mirror.tracks().get(lane)?.clone();
        let saved = ripple_song::lite::saved_tracks(mirror.song().room());
        let list: Vec<Value> = saved
            .get(&lane)
            .and_then(|t| t.get("devices"))
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default();
        (
            row.name,
            row.color,
            row.group,
            row.frozen,
            row.instrument,
            list,
        )
    };
    let owner = owners.owner(mirror.song(), version, lane);
    let all = owner.map(|o| o.devices.clone()).unwrap_or_default();
    let plugins = owner.map(|o| o.plugins.clone()).unwrap_or_default();
    let mut midi = Vec::new();
    let mut inst = Vec::new();
    let mut audio = Vec::new();
    for (index, d) in list.iter().enumerate() {
        if d.get("id").and_then(Value::as_str).is_none() {
            continue;
        }
        let kind = ripple_song::devices::kind_of(d);
        let section = match role(kind) {
            "midi" | "midiRack" => Section::Midi,
            "instrument" | "instrumentRack" if inst.is_empty() && instrument => Section::Instrument,
            _ => Section::Audio,
        };
        let card = Card::of(d, &plugins, section, index);
        match section {
            Section::Midi => midi.push(card),
            Section::Instrument => inst.push(card),
            Section::Audio => audio.push(card),
        }
    }
    let mut cards = midi;
    cards.extend(inst);
    cards.extend(audio);
    Some(Chain {
        lane,
        name,
        color,
        group,
        frozen,
        instrument,
        cards,
        ret: lane >= RETURN_LANE,
        all,
        plugins,
    })
}

impl Chain {
    /// Device `id`'s card: one of the chain's, or one inside a rack's chain.
    fn card(&self, id: &str) -> Option<Card> {
        if let Some(c) = self.cards.iter().find(|c| c.id == id) {
            return Some(c.clone());
        }
        let d = model::find(&self.all, id)?;
        let r = model::rack_holding(&self.all, id)?;
        let ci = model::sub_chains(r)
            .iter()
            .position(|c| model::list(c, "devices").iter().any(|x| model::id(x) == id))?;
        Some(Card::inner(d, &self.plugins, model::id(r), ci))
    }
}

/// A card's title being dragged along the chain.
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    id: String,
    section: Section,
    /// The gap it would land in, among its section's cards.
    gap: Option<usize>,
    /// Or the rack's chain it would go into.
    into: Option<(String, usize)>,
    /// It is inside a chain now.
    inner: bool,
}

/// The "+" popover.
#[derive(Clone, Debug, Default)]
pub struct AddPop {
    pub query: String,
    pub category: Option<String>,
    pub hi: Option<usize>,
    fresh: bool,
    anchor: Pos2,
    /// Adding into a rack's chain: the rack, the chain, and what the list says ("Chain 2").
    pub into: Option<(String, usize, String)>,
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
    /// The rack and plug-in cards' state.
    pub cards: DeviceUi,
    /// A card's ⇄ was pressed: hot-swap it from the browser (the Workspace takes it).
    pub hot_swap: Option<HotSwap>,
    /// The device the browser is hot-swapping (lane, id): its ⇄ is lit.
    pub hot_on: Option<(usize, String)>,
    /// N7f: Contextual Browsing into a chain's end was asked (the "+"'s right-click or
    /// Alt-click, a double-click after the chain): its lane.
    pub chain_end: Option<usize>,
    /// N7f: a Sampler's or Drum Sampler's ‹ › (Swap to similar), for the Workspace.
    pub swap: Option<crate::browser::swap::SwapAsk>,
    /// The devices' faces (N7b): meters, spectra, the samples' overviews, a face dragged.
    pub faces: faces::Faces,
    /// User presets (N7b): the folder Save writes to (None: nowhere, the browser build), the
    /// presets there as last read, and the one saved last (the browser shows it).
    pub presets_dir: Option<std::path::PathBuf>,
    pub user_presets: Vec<Rc<presets::UserPreset>>,
    pub preset_saved: Option<std::path::PathBuf>,
}

/// A device to hot-swap from the browser.
#[derive(Clone, Debug, PartialEq)]
pub struct HotSwap {
    pub lane: usize,
    pub id: String,
    pub kind: String,
    pub title: String,
    /// The track's own instrument.
    pub inst: bool,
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
            cards: DeviceUi::default(),
            hot_swap: None,
            hot_on: None,
            chain_end: None,
            swap: None,
            faces: faces::Faces::default(),
            presets_dir: presets::default_dir(),
            user_presets: Vec::new(),
            preset_saved: None,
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
        self.cards.mapping = None;
        self.cards.menu = None;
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
        let c = Rc::new(chain_of(mirror, &mut self.cards.owners, lane)?);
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

/// What the rack and plug-in bodies need beside the panel: their state (the panel's, taken
/// for the frame), the bridge, and what they asked.
struct Kit<'a> {
    state: DeviceUi,
    bridge: &'a mut dyn Bridge,
    acts: Vec<Act>,
}

impl Kit<'_> {
    /// Runs `f` with a card context on `chain`'s owner; keeps what it asked.
    fn run<R>(
        &mut self,
        chain: &Chain,
        song: &ripple_song::Song,
        f: impl FnOnce(&mut Cx<'_>) -> R,
    ) -> R {
        let mut cx = Cx {
            song,
            lane: chain.lane,
            devices: &chain.all,
            plugins: &chain.plugins,
            instrument: chain.instrument && !chain.group,
            bridge: &mut *self.bridge,
            state: &mut self.state,
            out: Vec::new(),
        };
        let r = f(&mut cx);
        let out = std::mem::take(&mut cx.out);
        self.acts.extend(out);
        r
    }
}

/// What a frame needs beside the panel.
struct Ctx<'a> {
    lane: usize,
    song: &'a ripple_song::Song,
    version: u64,
    playhead: f64,
    recording: bool,
    enabled: bool,
    /// The wall clock (s).
    wall: f64,
}

/// The panel at the window's foot (between the arrangement and the status line), when shown.
pub fn show(
    root: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    mirror: &mut Mirror,
    bridge: &mut dyn Bridge,
    tr: Transport,
    enabled: bool,
) -> Vec<Act> {
    show_in(root, p, view, mirror, bridge, tr, enabled, false)
}

/// The panel at the bottom of `root`, or (`window`, N7e) filling it: the devices in a window
/// of their own (`src/windows.rs`), with no splitter.
#[allow(clippy::too_many_arguments)]
pub fn show_in(
    root: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    mirror: &mut Mirror,
    bridge: &mut dyn Bridge,
    tr: Transport,
    enabled: bool,
    window: bool,
) -> Vec<Act> {
    let mut out = Vec::new();
    let mut acts = Vec::new();
    if !p.shown && !window {
        p.rect = Rect::NOTHING;
        return acts;
    }
    let screen = root.ctx().content_rect().height();
    let h = if window {
        root.max_rect().height()
    } else {
        clamp_height(p.height, screen)
    };
    let mut draw = |ui: &mut Ui, p: &mut Panel| {
        p.rect = ui.max_rect();
        if !window {
            splitter(ui, p, screen);
        }
        // A return's or the master's head clicked shows its chain; else the track's.
        let lane = view.arrange.row.unwrap_or(view.selected);
        if p.picked.as_ref().is_some_and(|(l, _)| *l != lane) {
            p.forget();
        }
        let chain = p
            .chain(mirror, lane)
            .or_else(|| p.chain(mirror, view.selected));
        let Some(chain) = chain else {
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
            wall: ui.input(|i| i.time),
        };
        let mut kit = Kit {
            state: std::mem::take(&mut p.cards),
            bridge: &mut *bridge,
            acts: Vec::new(),
        };
        kit.state.begin();
        kit.state.see_auto(&view.arrange.auto, cx.playhead);
        body(ui, p, view, &chain, &cx, &mut out, &mut kit);
        p.cards = kit.state;
        acts = kit.acts;
    };
    if window {
        let r = root.max_rect();
        let mut ui = root.new_child(egui::UiBuilder::new().max_rect(r));
        ui.set_clip_rect(r);
        draw(&mut ui, p);
    } else {
        egui::Panel::bottom("devices")
            .exact_size(h)
            .frame(
                egui::Frame::new()
                    .fill(t::PANEL)
                    .stroke(Stroke::new(1.0, t::LINE)),
            )
            .show(root, |ui| draw(ui, p));
    }
    // A press outside the panel lets the picked device go.
    let pressed_outside = root.ctx().input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|o| !p.rect.contains(o))
    });
    if pressed_outside && p.add.is_none() && p.menu.is_none() && p.cards.menu.is_none() {
        p.picked = None;
    }
    out.into_iter().map(Act::Do).chain(acts).collect()
}

/// Draws device `id` of the owner on `lane` as the panel would (its head, its body, the
/// devices in its chains), outside the panel: sized to what it shows. What it asked, or None
/// when there is no such device.
#[allow(clippy::too_many_arguments)]
pub fn standalone(
    ui: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    mirror: &mut Mirror,
    bridge: &mut dyn Bridge,
    tr: Transport,
    lane: usize,
    id: &str,
) -> Option<Vec<Act>> {
    let chain = p.chain(mirror, lane)?;
    let mut c = chain.card(id)?;
    c.fit = true;
    let cx = Ctx {
        lane,
        song: mirror.song(),
        version: mirror.version,
        playhead: tr.position / RATE,
        recording: tr.recording,
        enabled: !chain.frozen,
        wall: 0.0,
    };
    let mut kit = Kit {
        state: std::mem::take(&mut p.cards),
        bridge,
        acts: Vec::new(),
    };
    kit.state.begin();
    kit.state.see_auto(&view.arrange.auto, cx.playhead);
    let mut out = Vec::new();
    let size = kit.state.size_of(&c.device);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    card(ui, p, view, &chain, &c, rect, &cx, &mut out, &mut kit);
    slots(ui, p, view, &chain, &cx, &mut out, &mut kit);
    let rects = [rect];
    drag_mark(ui, p, &chain, &rects, &cx, &mut out, &kit);
    if let Some(pos) = kit.state.open_add.take() {
        open_add(p, &chain, &kit.state, pos, true);
    }
    add_popover(ui.ctx(), p, &chain, &cx, &mut out);
    menu(ui.ctx(), p, view, &chain, &cx, &mut out);
    p.cards = kit.state;
    Some(out.into_iter().map(Act::Do).chain(kit.acts).collect())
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
    kit: &mut Kit<'_>,
) {
    let menus_before = (
        p.menu.as_ref().map(|m| m.1.pos),
        kit.state.menu.as_ref().map(|m| (m.0.clone(), m.1.pos)),
    );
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
        "Frozen: its devices rest until it is unfrozen".to_string()
    } else if chain.group {
        "Group: its devices play its tracks' sum".to_string()
    } else if chain.lane == MASTER_LANE {
        "Master: its devices play the mix".to_string()
    } else if chain.ret {
        // devices.js: `Return A: what the tracks send it, then to the master`.
        let letter = (b'A' + (chain.lane - RETURN_LANE).min(25) as u8) as char;
        format!("Return {letter}: what the tracks send it, then to the master")
    } else if chain.instrument {
        "Instrument track".to_string()
    } else {
        "Audio track".to_string()
    };
    // N7f: wrapped in the box (the page's `.dev-note`), never cut.
    let note_g = painter.layout(note, t::small(), t::MUTED, TRACK_W - 14.0);
    let note_h = note_g.size().y;
    painter.galley(tb.min + vec2(10.0, 22.0), note_g, t::MUTED);
    let name = chain.name.clone();
    let r = ui
        .interact(tb, Id::unique("devices-track"), Sense::hover())
        .on_hover_text(format!("The devices of {name}"));
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, "Devices"));
    // What the track plays (N7b): the instrument picker under its name.
    if !chain.ret && !chain.group && tb.height() > 70.0 {
        let pr = Rect::from_min_max(
            pos2(tb.min.x + 4.0, tb.min.y + (28.0 + note_h).max(42.0)),
            pos2(tb.max.x - 4.0, tb.max.y - 2.0),
        );
        if let Some((cmd, open)) = picker::show(ui, pr, chain, cx.enabled) {
            if !cmd.is_null() {
                out.push(Action::Apply(cmd));
            }
            if open {
                kit.state.picking = Some((chain.lane, -1));
            }
        }
    }

    let area = Rect::from_min_max(pos2(tb.max.x + 8.0, inner.min.y), inner.max);
    let card_h = area.height() - 10.0;
    // Each card's width (a folded one's narrow; a rack's or a plug-in's as wide as it showed).
    let widths: Vec<f32> = chain
        .cards
        .iter()
        .map(|c| {
            if p.folded.contains(&c.id) {
                return FOLDED_W;
            }
            if handles(&c.kind) {
                return kit
                    .state
                    .sizes
                    .get(&c.id)
                    .map_or(300.0, |s| s.x)
                    .clamp(130.0, 1600.0);
            }
            card_w(&c.kind, cells(c), card_h)
        })
        .collect();
    // The Plug-ins card (a track's or a return's VST3 slots) before the audio effects.
    let plugins_at = (chain.lane != MASTER_LANE).then(|| {
        chain
            .cards
            .iter()
            .position(|c| c.section == Section::Audio)
            .unwrap_or(chain.cards.len())
    });
    let plugins_w = kit
        .state
        .sizes
        .get(PLUGINS)
        .map_or(220.0, |s| s.x)
        .clamp(130.0, 900.0);
    let gap = 8.0;
    let total: f32 = widths.iter().sum::<f32>()
        + gap * widths.len() as f32
        + plugins_at.map_or(0.0, |_| plugins_w + gap)
        + 40.0;
    let mut child = ui.new_child(UiBuilder::new().max_rect(area));
    let mut taken = Vec::new();
    egui::ScrollArea::horizontal()
        .id_salt("devices-scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(total, card_h), Sense::hover());
            let mut x = rect.min.x;
            let mut rects = Vec::with_capacity(widths.len());
            let mut plugins_r = None;
            for (i, w) in widths.iter().enumerate() {
                if plugins_at == Some(i) {
                    plugins_r = Some(Rect::from_min_size(
                        pos2(x, rect.min.y),
                        vec2(plugins_w, card_h),
                    ));
                    x += plugins_w + gap;
                }
                rects.push(Rect::from_min_size(pos2(x, rect.min.y), vec2(*w, card_h)));
                x += w + gap;
            }
            if plugins_at == Some(widths.len()) {
                plugins_r = Some(Rect::from_min_size(
                    pos2(x, rect.min.y),
                    vec2(plugins_w, card_h),
                ));
                x += plugins_w + gap;
            }
            // The "+" after the audio effects.
            let plus = Rect::from_min_size(pos2(x, rect.min.y), vec2(28.0, 28.0));
            for (i, c) in chain.cards.iter().enumerate() {
                if !ui.is_rect_visible(rects[i]) && p.drag.is_none() {
                    // Off screen: nothing drawn, but its id kept (nothing to keep).
                    continue;
                }
                card(ui, p, view, chain, c, rects[i], cx, out, kit);
            }
            if let Some(r) = plugins_r.filter(|r| ui.is_rect_visible(*r)) {
                plugins_in(ui, r, chain, cx, kit);
            }
            slots(ui, p, view, chain, cx, out, kit);
            drag_mark(ui, p, chain, &rects, cx, out, kit);
            add_button(ui, p, chain, plus, cx, &kit.state);
            taken = rects;
            taken.extend(plugins_r);
            taken.push(plus);
        });
    if let Some(pos) = kit.state.open_add.take() {
        if cx.enabled {
            open_add(p, chain, &kit.state, pos, true);
        }
    }
    add_popover(ui.ctx(), p, chain, cx, out);
    menu(ui.ctx(), p, view, chain, cx, out);
    // One menu at a time: the one opened this frame stays.
    let menus_after = (
        p.menu.as_ref().map(|m| m.1.pos),
        kit.state.menu.as_ref().map(|m| (m.0.clone(), m.1.pos)),
    );
    if menus_after.0.is_some() && menus_after.0 != menus_before.0 {
        kit.state.menu = None;
    } else if menus_after.1.is_some() && menus_after.1 != menus_before.1 {
        p.menu = None;
        p.add = None;
    }
    // N7f: a double-click on the empty space after the chain browses for what fits at its end.
    let empty_double = ui.input(|i| {
        i.pointer
            .button_double_clicked(egui::PointerButton::Primary)
            && i.pointer
                .interact_pos()
                .is_some_and(|o| area.contains(o) && !taken.iter().any(|r| r.contains(o)))
    });
    if empty_double && cx.enabled && !chain.group {
        p.chain_end = Some(chain.lane);
    }
    // A press on the panel's empty space lets the picked device go.
    let empty_press = ui.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|o| area.contains(o) && !taken.iter().any(|r| r.contains(o)))
    });
    if empty_press && p.add.is_none() && p.menu.is_none() && kit.state.menu.is_none() {
        p.picked = None;
    }
}

/// The Plug-ins card at `r`: its frame and slots ([`plugin::plugins_card`]), scrolled when
/// taller than the panel.
fn plugins_in(ui: &mut Ui, r: Rect, chain: &Chain, cx: &Ctx<'_>, kit: &mut Kit<'_>) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(r));
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    if !cx.enabled {
        child.disable();
    }
    let out = egui::ScrollArea::both()
        .id_salt(("device-plugins", chain.lane))
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            kit.run(chain, cx.song, |k| plugin::plugins_card(ui, k));
        });
    keep_size(ui, kit, PLUGINS, out.content_size);
}

/// Remembers the size a card's content took (its card is laid out to it next frame).
fn keep_size(ui: &Ui, kit: &mut Kit<'_>, key: &str, size: egui::Vec2) {
    let old = kit.state.sizes.insert(key.to_string(), size);
    if old.is_none_or(|o| (o - size).length() > 0.5) {
        ui.ctx().request_repaint();
    }
}

/// The devices inside racks' chains, each the panel's own card where its chain laid it out
/// (a rack among them lays out its own chains' devices in turn).
fn slots(
    ui: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    chain: &Chain,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
    kit: &mut Kit<'_>,
) {
    let mut i = 0;
    while i < kit.state.slots.len() {
        let s = kit.state.slots[i].clone();
        i += 1;
        if !s.clip.intersects(s.rect) && p.drag.is_none() {
            continue;
        }
        let c = Card::inner(&s.device, &chain.plugins, &s.rack, s.chain);
        let mut su = ui.new_child(UiBuilder::new().max_rect(s.rect));
        su.set_clip_rect(s.clip);
        card(&mut su, p, view, chain, &c, s.rect, cx, out, kit);
    }
}

/// Opens the "+" list at `pos`; into the chain [`DeviceUi::add_into`] names when `chain_pick`
/// (a chain's own "+") or while its rack is the device picked.
fn open_add(p: &mut Panel, chain: &Chain, state: &DeviceUi, pos: Pos2, chain_pick: bool) {
    let into = state
        .add_into
        .as_ref()
        .filter(|(l, r, _)| {
            *l == chain.lane
                && (chain_pick
                    || p.picked
                        .as_ref()
                        .is_some_and(|(pl, id)| *pl == chain.lane && id == r))
        })
        .and_then(|(_, r, ch)| {
            let rack = model::find(&chain.all, r)?;
            let sub = model::sub_chains(rack);
            let c = sub.get(*ch)?;
            let name = match model::text(c, "name") {
                "" if model::kind(rack) == "drumRack"
                    && *ch < model::list(rack, "chains").len() =>
                {
                    format!(
                        "Pad {}",
                        model::note_name(model::num(c, "note", 36.0) as u8)
                    )
                }
                "" => format!("Chain {}", ch + 1),
                x => x.to_string(),
            };
            Some((
                r.clone(),
                *ch,
                format!("{} › {name}", automation::device_name(rack)),
            ))
        });
    p.menu = None;
    p.add = Some(AddPop {
        fresh: true,
        anchor: pos,
        into,
        ..AddPop::default()
    });
}

/// How many cells a card's body has.
fn cells(c: &Card) -> usize {
    faces::cell_count(&c.kind, spec::spec(&c.kind).controls.len()).max(1)
}

/// A card's width for `n` cells at height `h`: its face (N7b) and its columns of controls.
fn card_w(kind: &str, n: usize, h: f32) -> f32 {
    let (_, cols) = grid(n, h - HEAD - 4.0);
    let face = faces::width(kind);
    (cols.min(MAX_COLS) as f32 * CELL.x + 12.0).max(130.0)
        + if face > 0.0 { face + 6.0 } else { 0.0 }
}

/// The size of device `d`'s card inside a rack's chain: [`INNER_H`] tall, its controls in two
/// rows (pages past [`MAX_COLS`] columns).
pub fn inner_size(d: &Value) -> egui::Vec2 {
    let kind = ripple_song::devices::kind_of(d);
    let n = faces::cell_count(kind, spec::spec(kind).controls.len()).max(1);
    vec2(card_w(kind, n, INNER_H), INNER_H)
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
    kit: &mut Kit<'_>,
) {
    let picked = p.picked.as_ref().is_some_and(|(_, id)| *id == c.id);
    let folded = p.folded.contains(&c.id);
    let moving = p.drag.as_ref().is_some_and(|d| d.id == c.id);
    let frame = ui.interact(rect, Id::unique(("device-card", &c.id)), Sense::click());
    let title = c.title.clone();
    frame.widget_info(|| WidgetInfo::labeled(Role::Group, true, format!("{title} device")));
    // A press anywhere on the card picks it (Ctrl+D, Delete act on it).
    let seen = rect.intersect(ui.clip_rect());
    let pressed = ui.input(|i| {
        i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|o| seen.contains(o))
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
    let top_inst = c.section == Section::Instrument && c.inner.is_none();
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
        } else if glyph.chars().count() > 2 {
            34.0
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
    // Hot-swap from the browser (chainnav.js ⇄): lit while the browser swaps it.
    let hot = p
        .hot_on
        .as_ref()
        .is_some_and(|(l, i)| *l == lane && *i == c.id);
    if c.kind != "plugin"
        && button(
            ui,
            &mut right,
            format!("Hot-Swap {}", c.title),
            "⇄",
            hot,
            "device-hotswap",
        )
        && enabled
    {
        p.hot_swap = Some(HotSwap {
            lane,
            id: c.id.clone(),
            kind: c.kind.clone(),
            title: c.title.clone(),
            inst: top_inst,
        });
    }
    // N7f: Swap to similar (swap.js): ‹ › on a Sampler (one sample, no zones) or a Drum
    // Sampler with a sample load the samples most like it.
    let media = model::text(&c.device, "media").to_string();
    if (c.kind == "sampler" && model::list(&c.device, "zones").is_empty()
        || c.kind == "drumSampler")
        && !media.is_empty()
    {
        for (dir, glyph, name) in [
            (1, "›", "Swap to the next similar sample"),
            (-1, "‹", "Swap to the previous similar sample"),
        ] {
            if button(
                ui,
                &mut right,
                name.to_string(),
                glyph,
                false,
                &format!("device-swap{dir}"),
            ) && enabled
            {
                p.swap = Some(crate::browser::swap::SwapAsk {
                    lane,
                    device: c.id.clone(),
                    kind: c.kind.clone(),
                    media: media.clone(),
                    name: model::text(&c.device, "name").to_string(),
                    dir,
                });
            }
        }
    }
    // Save these settings as a preset (N7b; devices.js saveButton): in the Presets folder, listed
    // by the browser under the device.
    if c.kind != "plugin"
        && p.presets_dir.is_some()
        && button(
            ui,
            &mut right,
            format!("Save {} as a preset", c.title),
            "Save",
            false,
            "device-save",
        )
        && enabled
    {
        save_preset(p, c, cx, out);
    }
    // A Hybrid Reverb's own impulse response (devices4.js withUserIr): lit while it plays one.
    if c.kind == "hybrid"
        && button(
            ui,
            &mut right,
            ir::tooltip(&c.device),
            "IR",
            ir::of(&c.device).is_some(),
            "device-ir",
        )
        && enabled
    {
        match ir::pick(lane, &c.id) {
            Some(Ok(cmd)) => out.push(Action::Apply(cmd)),
            Some(Err(e)) => out.push(Action::Status(e)),
            None => {}
        }
    }
    let body_h = rect.height() - HEAD - 4.0;
    // EQ Eight shows the selected band's knobs (its face's tabs pick it).
    let shown = faces::shown_controls(
        &c.kind,
        &sp,
        p.faces.eq8_sel.get(&c.id).copied().unwrap_or(1),
    );
    let (rows, _) = grid(shown.len().max(1), body_h);
    let page_n = pages(shown.len(), rows);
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
    let mut body = Rect::from_min_max(
        pos2(rect.min.x + 6.0, rect.min.y + HEAD),
        pos2(rect.max.x - 6.0, rect.max.y - 4.0),
    );
    if !c.on {
        ui.multiply_opacity(0.55);
    }
    if handles(&c.kind) {
        kind_body(ui, c, body, chain, cx, kit);
        return;
    }
    // Its face (N7b): the drawing at the body's left, the controls beside it.
    let fw = faces::width(&c.kind);
    if fw > 0.0 && body.height() >= 40.0 {
        let fr = Rect::from_min_size(body.min + vec2(0.0, 2.0), vec2(fw, body.height() - 4.0));
        face(ui, p, chain, c, fr, cx, out, kit);
        body.min.x += fw + 6.0;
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
    for (j, &i) in shown
        .iter()
        .enumerate()
        .take(shown.len().min((page + 1) * per))
        .skip(page * per)
    {
        let k = j - page * per;
        let (col, row) = (k / rows, k % rows);
        let cell = Rect::from_min_size(
            body.min + vec2(col as f32 * CELL.x, row as f32 * CELL.y),
            CELL,
        );
        if !ui.is_rect_visible(cell) {
            continue;
        }
        control(ui, p, view, chain, c, &sp, i, cell, cx, out, kit);
    }
}

/// Saves card `c`'s settings as a user preset (the next free name of its kind).
fn save_preset(p: &mut Panel, c: &Card, cx: &Ctx<'_>, out: &mut Vec<Action>) {
    let Some(dir) = p.presets_dir.clone() else {
        return;
    };
    p.user_presets = presets::list(Some(&dir));
    let name = presets::next_name(&c.kind, &p.user_presets);
    let preset = presets::capture(
        &c.kind,
        &name,
        &c.device,
        cx.song,
        p.faces.folder.as_deref(),
    );
    #[cfg(not(target_arch = "wasm32"))]
    match presets::save(&dir, &preset) {
        Ok(path) => {
            p.user_presets = presets::list(Some(&dir));
            p.preset_saved = Some(path);
            out.push(Action::Status(format!(
                "Saved {name} (the browser lists it under {})",
                c.title
            )));
        }
        Err(e) => out.push(Action::Status(e)),
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (preset, out);
    }
}

/// A card's face at `r` ([`faces::show`]): what it asks becomes the panel's actions (heard
/// live while dragged, one `setDevice` when let go).
#[allow(clippy::too_many_arguments)]
fn face(
    ui: &mut Ui,
    p: &mut Panel,
    chain: &Chain,
    c: &Card,
    r: Rect,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
    kit: &mut Kit<'_>,
) {
    let x = faces::In {
        lane: cx.lane,
        id: &c.id,
        kind: &c.kind,
        title: &c.title,
        device: &c.device,
        on: c.on,
        enabled: cx.enabled,
        color: chain.color,
        song: cx.song,
    };
    let target = |field: String| LiveTarget::Device {
        lane: cx.lane,
        device: c.id.clone(),
        field,
    };
    for o in faces::show(ui, r, &mut p.faces, &x, &mut *kit.bridge) {
        match o {
            faces::Out::Live(f, v) => out.push(Action::Live(target(f), v)),
            faces::Out::EndLive(f) => out.push(Action::EndLive(target(f))),
            faces::Out::Set(ch, label) => out.push(set_device(cx.lane, &c.id, ch, &label)),
            faces::Out::Status(s) => out.push(Action::Status(s)),
        }
    }
    if p.faces.dragging() {
        p.picked = Some((cx.lane, c.id.clone()));
    }
}

/// A rack's or a plug-in entry's body ([`cards::body`]): scrolled in the panel, sized to what
/// it shows elsewhere; the size it took is kept for the next frame's layout.
fn kind_body(ui: &mut Ui, c: &Card, body: Rect, chain: &Chain, cx: &Ctx<'_>, kit: &mut Kit<'_>) {
    // Sized to what it shows: laid out in room enough, clipped to the card.
    let room = if c.fit {
        Rect::from_min_size(body.min, vec2(4000.0, 4000.0))
    } else {
        body
    };
    let mut child = ui.new_child(UiBuilder::new().max_rect(room));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    let size = if c.fit {
        kit.run(chain, cx.song, |k| card_body(&mut child, k, &c.device));
        child.min_rect().size()
    } else {
        egui::ScrollArea::both()
            .id_salt(("device-body", &c.id))
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                kit.run(chain, cx.song, |k| card_body(ui, k, &c.device));
            })
            .content_size
    };
    let whole = vec2((size.x + 12.0).max(130.0), (size.y + HEAD + 8.0).max(60.0));
    keep_size(ui, kit, &c.id, whole);
}

/// A title pressed and dragged along the chain moves the device (its section's cards only:
/// MIDI effects among MIDI effects, audio among audio); right-click opens the card's menu.
fn title_drag(ui: &mut Ui, p: &mut Panel, c: &Card, r: Rect, cx: &Ctx<'_>, _out: &mut [Action]) {
    let movable = c.section != Section::Instrument || c.inner.is_some();
    let sense = if movable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let resp = ui.interact(r, Id::unique(("device-title", &c.id)), sense);
    let title = c.title.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Move {title}")));
    let resp = resp.on_hover_text(if movable {
        "Click to browse what fits here (Contextual Browsing); drag to move this device along the chain, into a rack's chain or out of it; right-click for more"
    } else {
        "The track's instrument: click to browse what fits here (Contextual Browsing); right-click for more"
    });
    if !cx.enabled {
        return;
    }
    // N7f: a click (no drag) on the title: Contextual Browsing in this device's place (not a
    // plug-in's, an instrument's inside a rack, a Drum Sampler's).
    let plain_inst = role(&c.kind) == "instrument";
    let browsable =
        c.kind != "plugin" && c.kind != "drumSampler" && !(c.inner.is_some() && plain_inst);
    if resp.clicked() && browsable {
        p.hot_swap = Some(HotSwap {
            lane: cx.lane,
            id: c.id.clone(),
            kind: c.kind.clone(),
            title: c.title.clone(),
            inst: c.section == Section::Instrument && c.inner.is_none(),
        });
    }
    if resp.drag_started() && movable {
        p.drag = Some(Drag {
            id: c.id.clone(),
            section: c.section,
            gap: None,
            into: None,
            inner: c.inner.is_some(),
        });
    }
    if resp.secondary_clicked() {
        let pos = resp.interact_pointer_pos().unwrap_or(r.left_bottom());
        let mut items = vec![Item::new("duplicate", "Duplicate")];
        items.push(Item::new("fold", "Fold"));
        if !(c.section == Section::Instrument && c.inner.is_none()) {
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

/// While a title is dragged: the mark where it would land (a gap among its section's cards,
/// or a rack's chain); let go, `placeDevice` (with `into` for a chain).
fn drag_mark(
    ui: &mut Ui,
    p: &mut Panel,
    chain: &Chain,
    rects: &[Rect],
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
    kit: &Kit<'_>,
) {
    let Some(d) = p.drag.clone() else { return };
    let (pos, down) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
    // A chain under the pointer (the innermost), not the dragged rack's own.
    let dragged = model::find(&chain.all, &d.id);
    let zone = pos.and_then(|pos| {
        kit.state
            .drops
            .iter()
            .filter(|z| z.rect.contains(pos) && z.rack != d.id)
            .filter(|z| {
                dragged.is_none_or(|x| model::find(std::slice::from_ref(x), &z.rack).is_none())
            })
            .min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
            .cloned()
    });
    if let Some(z) = &zone {
        ui.painter().rect_stroke(
            z.rect.expand(2.0),
            CornerRadius::same(t::RADIUS_CHIP),
            Stroke::new(2.0, t::ACCENT),
            StrokeKind::Outside,
        );
    }
    let section: Vec<(usize, &Card)> = chain
        .cards
        .iter()
        .enumerate()
        .filter(|(_, c)| c.section == d.section)
        .collect();
    let gap = pos.filter(|_| zone.is_none()).and_then(|pos| {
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
        let into = zone.map(|z| (z.rack, z.chain));
        p.drag = Some(Drag { gap, into, ..d });
        return;
    }
    p.drag = None;
    let place = |extra: (&str, Value), label: &str| {
        Action::Apply(obj(&[
            ("cmd", "placeDevice".into()),
            ("lane", Value::Num(cx.lane as f64)),
            ("id", d.id.as_str().into()),
            extra,
            ("label", label.into()),
        ]))
    };
    if let Some((rack, ci)) = zone.map(|z| (z.rack, z.chain)).or(d.into.clone()) {
        let into = obj(&[
            ("rack", rack.as_str().into()),
            ("chain", Value::Num(ci as f64)),
        ]);
        out.push(place(("into", into), "Move device into chain"));
        return;
    }
    let cards: Vec<&Card> = section.iter().map(|(_, c)| *c).collect();
    let from = if d.inner {
        usize::MAX
    } else {
        let Some(from) = cards.iter().find(|c| c.id == d.id).map(|c| c.index) else {
            return;
        };
        from
    };
    let Some(g) = gap.or(d.gap) else { return };
    let index = if d.inner {
        // Out of a chain: in the gap, nothing moved before it.
        match cards.get(g) {
            Some(c) => Some(c.index),
            None => cards.last().map(|c| c.index + 1).or(Some(chain.all.len())),
        }
    } else {
        drop_index(&cards, from, g)
    };
    if let Some(index) = index {
        let label = if d.inner {
            "Move device out of chain"
        } else {
            "Move device"
        };
        out.push(place(("index", Value::Num(index as f64)), label));
    }
}

/// The automation key of a device's field, when automation can move it.
fn auto_key(c: &Card, field: &str, automatable: bool) -> Option<String> {
    automatable.then(|| env::dev_key(&c.id, field))
}

/// A switch's or a menu's Map to Macro (N7b), as a knob's: inside a rack, for a parameter
/// a macro can move (an automatable one), its right-click or a click while a macro maps.
/// Whether the press was taken.
fn map_hooks(
    c: &Card,
    ctl: &spec::Control,
    resp: &egui::Response,
    chain: &Chain,
    cx: &Ctx<'_>,
    kit: &mut Kit<'_>,
) -> bool {
    c.inner.is_some()
        && cx.enabled
        && ctl.automatable
        && kit.run(chain, cx.song, |k| {
            macros::knob_hooks(k, resp, &c.id, &ctl.key)
        })
}

/// One control of a card in its cell.
#[allow(clippy::too_many_arguments)]
fn control(
    ui: &mut Ui,
    p: &mut Panel,
    view: &mut View,
    chain: &Chain,
    c: &Card,
    sp: &Spec,
    i: usize,
    cell: Rect,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
    kit: &mut Kit<'_>,
) {
    let ctl = &sp.controls[i];
    let name = format!("{}: {}", c.title, ctl.name);
    let label = faces::label(&c.kind, &ctl.key, &ctl.name);
    let id = Id::unique(("device-ctl", &c.id, &ctl.key));
    let set = ctl.read(&c.device);
    let lane = cx.lane;
    match &ctl.ctl {
        Ctl::Switch => {
            let on = set >= 0.5;
            let resp = widgets::switch_cell(ui, cell, id, &name, &label, on, cx.enabled);
            // Inside a rack (N7b): Map to Macro from its right-click, or a click while mapping.
            if map_hooks(c, ctl, &resp, chain, cx, kit) {
                p.menu = None;
                return;
            }
            if resp.clicked() && cx.enabled {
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
            let resp = widgets::menu_cell(ui, cell, id, &name, &label, &text, cx.enabled);
            if map_hooks(c, ctl, &resp, chain, cx, kit) {
                p.menu = None;
                return;
            }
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
            let writing = key
                .as_deref()
                .is_some_and(|k| view.arrange.auto.writing(lane, k));
            let shown = match &p.held {
                Some((l, d, f, v)) if *l == lane && *d == c.id && *f == ctl.key => *v,
                _ if writing => key
                    .as_deref()
                    .and_then(|k| view.arrange.auto.written_value(lane, k))
                    .unwrap_or(set),
                _ if !points.is_empty() && !overridden && !writing => {
                    env::value_at(&points, cx.playhead).unwrap_or(set)
                }
                _ => set,
            };
            let text = ctl.text(shown);
            let cellv = Cell {
                name: &name,
                label: &label,
                norm: ctl.to_norm(shown),
                reset: ctl.to_norm(ctl.default),
                text: &text,
                step: ctl.step(false),
                automated: !points.is_empty(),
                overridden,
                enabled: cx.enabled,
                mapped: c.inner.is_some()
                    && model::rack_holding(&chain.all, &c.id)
                        .is_some_and(|r| model::mapped_by(r, &c.id, &ctl.key).is_some()),
            };
            let (resp, turn) = if *curve == Curve::Int && ctl.max - ctl.min <= 64.0 {
                widgets::slider(ui, cell, id, &cellv)
            } else {
                widgets::param_knob(ui, cell, id, &cellv)
            };
            // MIDI map mode: a device's automatable knob is a target (not the master's).
            if let Some(k) = key.as_deref().filter(|_| lane != automation::MASTER_LANE) {
                crate::midimap::mark_resp(ui, &resp, || format!("track:{lane}:{k}"));
            }
            // Inside a rack: right-click maps it to a macro; a click while a macro maps does.
            if c.inner.is_some()
                && cx.enabled
                && kit.run(chain, cx.song, |k| {
                    macros::knob_hooks(k, &resp, &c.id, &ctl.key)
                })
            {
                p.menu = None;
                return;
            }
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
    v: f64,
    done: bool,
    cx: &Ctx<'_>,
    out: &mut Vec<Action>,
) {
    let lane = cx.lane;
    let target = LiveTarget::Device {
        lane,
        device: c.id.clone(),
        field: ctl.key.clone(),
    };
    let outcome = match key {
        Some(key) => {
            let name = format!("{} {}", c.title, ctl.name);
            let rc = automation::rec::Control {
                lane,
                key,
                points,
                shown,
                playhead: cx.playhead,
                recording: cx.recording,
                target: Some(target.clone()),
                name: &name,
            };
            view.arrange.auto.turned(&rc, v, done, cx.wall, out)
        }
        None => {
            out.push(Action::Live(target.clone(), v));
            if done {
                automation::rec::Outcome::Commit
            } else {
                automation::rec::Outcome::Held
            }
        }
    };
    match outcome {
        automation::rec::Outcome::Held => {
            p.held = Some((lane, c.id.clone(), ctl.key.clone(), v));
        }
        automation::rec::Outcome::Written | automation::rec::Outcome::Latched => p.held = None,
        automation::rec::Outcome::Commit => {
            p.held = None;
            let ch = spec::changes(&c.device, &[(&ctl.key, ctl.saved(v))]);
            if !ch.is_empty() {
                out.push(set_device(
                    lane,
                    &c.id,
                    ch,
                    &format!("{} {}", c.title, ctl.name),
                ));
            }
            out.push(Action::EndLive(target));
        }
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
    let card = |id: &str| chain.card(id);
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
fn add_button(ui: &mut Ui, p: &mut Panel, chain: &Chain, r: Rect, cx: &Ctx<'_>, state: &DeviceUi) {
    let open = p.add.is_some();
    let what = if chain.group {
        "group"
    } else if chain.lane == MASTER_LANE {
        "master"
    } else if chain.ret {
        "return"
    } else {
        "track"
    };
    let resp = widgets::head_button(ui, r, Id::unique("device-add"), "Add a device", "+", open)
        .on_hover_text(format!(
            "Add a device to this {what} (to a rack's chain when one of its chains is picked)"
        ));
    ui.painter().rect_stroke(
        r,
        CornerRadius::same(t::RADIUS_CHIP),
        Stroke::new(1.0, t::LINE),
        StrokeKind::Inside,
    );
    // N7f: right-click or Alt-click: Contextual Browsing into the chain's end.
    let alt = ui.input(|i| i.modifiers.alt);
    if cx.enabled && (resp.secondary_clicked() || (resp.clicked() && alt)) {
        p.add = None;
        p.chain_end = Some(chain.lane);
    } else if resp.clicked() && cx.enabled {
        if open {
            p.add = None;
        } else {
            open_add(p, chain, state, r.left_top(), false);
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
    let entries = match &pop.into {
        // A MIDI Effect Rack's chain takes MIDI effects; any other chain audio effects and racks.
        Some((rack, ci, _)) => {
            let host = model::find(&chain.all, rack);
            let midi = host.is_some_and(|r| model::kind(r) == "midiRack");
            // An Instrument or Drum Rack's chain without an instrument takes one first (not a
            // Drum Rack's returns).
            let kind = host.map_or("", model::kind);
            let wants = matches!(kind, "instrumentRack" | "drumRack")
                && host.is_some_and(|r| {
                    *ci < model::list(r, "chains").len()
                        && model::sub_chains(r)
                            .get(*ci)
                            .is_some_and(|c| model::chain_instrument(c).is_none())
                });
            let mut list = if wants {
                add::instrument_entries(kind == "drumRack")
            } else {
                Vec::new()
            };
            list.extend(
                add::entries(midi)
                    .into_iter()
                    .filter(|e| (e.category == add::MIDI) == midi),
            );
            list
        }
        None => add::entries(chain.instrument && !chain.group),
    };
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
                    if let Some((_, _, label)) = &pop.into {
                        ui.label(
                            egui::RichText::new(format!("Adding to {label}"))
                                .font(t::small())
                                .color(t::MUTED),
                        );
                    }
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
        let into = p.add.take().and_then(|a| a.into);
        let mut fields = vec![
            ("cmd", "insertDevice".into()),
            ("lane", Value::Num(cx.lane as f64)),
            ("kind", kind.as_str().into()),
            ("label", format!("Add {name}").into()),
        ];
        if let Some((rack, ci, _)) = into {
            fields.push((
                "into",
                obj(&[
                    ("rack", rack.as_str().into()),
                    ("chain", Value::Num(ci as f64)),
                ]),
            ));
        }
        out.push(Action::Apply(obj(&fields)));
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
            inner: None,
            fit: false,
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
            wall: 0.0,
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
