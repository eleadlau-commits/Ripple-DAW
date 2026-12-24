//! The bodies of the rack and plug-in cards (N2): what the device panel ([`super`]) draws under
//! a card's head for those kinds, and the state they keep.
//!
//! - [`body`] draws an Audio Effect, Instrument, MIDI Effect or Drum Rack's body (its macros,
//!   chains, pads) or a plug-in entry's (its status, Edit, parameters); a device inside a
//!   chain is not drawn here but asked for as a [`Slot`], which the panel fills with its own
//!   card (head, controls, drag), so a device looks and behaves the same at any depth;
//! - [`super::plugin::plugins_card`] draws an owner's Plug-ins card (its slots: pick one from
//!   the list, Edit opens its own window, in the app or sandboxed, its latency);
//! - [`super::macros::knob_hooks`] gives a knob inside a rack its "Map to Macro N" right-click
//!   menu and Map's click (the panel's knobs call it);
//! - [`crate::Workspace::device_card`]`(ui, lane, id)` and `plugins_card(ui, lane)` draw one
//!   card outside the panel (the tests).
//!
//! As the page (`racks-ui.js`, `macros-ui.js`, `devices.js` rackCard and pluginsDevice): every
//! edit is a ripple-song command (`setRackChain`, `setDrumPad`, `setMacro`, `mapMacro`,
//! `setPlugin`...) as an [`Act`]; a knob turned is heard at once (ripple-bridge `live`:
//! `LiveTarget::Device` with a path into the rack, `macros.2.value`, `chains.0.volume`) and
//! committed when let go. What the cards remember between frames (the chain shown, the pad
//! selected, the bank, the macro being mapped, a plug-in's parameters) is [`DeviceUi`]'s, not
//! the song's.

use std::collections::HashMap;

use egui::{Rect, Ui, Vec2};
use ripple_bridge::{LiveTarget, PluginClass, PluginParam, WindowParent};
use ripple_song::{Song, Value};

use super::{drum, model, plugin, rack};
use crate::arrange::menus::{Answer, Item, Menu, MenuKind};
use crate::arrange::Action;
use crate::bridge::Bridge;

pub use super::model::{MASTER_LANE, RETURN_LANE};

/// What a card asks the Workspace to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// A command, a live change, a status line (as the arrangement's).
    Do(Action),
    /// A note played on a lane (a pad clicked: heard, not recorded).
    Note {
        lane: usize,
        pitch: u8,
        velocity: f32,
    },
    /// Open the plug-in's own window (slot -1: the instrument).
    OpenEditor { lane: usize, slot: i32 },
    /// N7c: a plug-in parameter's knob turned to `value` (let go when `done`; `shown` its value
    /// before): heard, written as automation while recording, an automated one overridden.
    PlugTurn {
        lane: usize,
        slot: i32,
        id: u32,
        name: String,
        value: f64,
        shown: f64,
        done: bool,
    },
    /// N7c: Show automation on a plug-in parameter (its name kept with the song for its lane).
    PlugShowAuto {
        lane: usize,
        slot: i32,
        id: u32,
        name: String,
        value: f64,
    },
}

impl Act {
    pub fn apply(cmd: Value) -> Act {
        Act::Do(Action::Apply(cmd))
    }
    pub fn live(target: LiveTarget, v: f64) -> Act {
        Act::Do(Action::Live(target, v))
    }
    pub fn end_live(target: LiveTarget) -> Act {
        Act::Do(Action::EndLive(target))
    }
}

/// A macro being mapped: a click on a knob inside its rack maps it (again: unmaps it).
#[derive(Clone, Debug, PartialEq)]
pub struct Mapping {
    pub lane: usize,
    pub rack: String,
    pub macro_: usize,
}

/// What the cards keep between frames (the view's, not saved).
#[derive(Default)]
pub struct DeviceUi {
    /// `(lane, rack)` → the chain whose devices show.
    pub chain: HashMap<(usize, String), usize>,
    /// `(lane, rack)` → which zones the chain list shows: "key", "vel" or "sel".
    pub zone_tab: HashMap<(usize, String), &'static str>,
    /// `(lane, rack)` → a Drum Rack's first pad shown (banks of 16).
    pub bank: HashMap<(usize, String), u8>,
    /// `(lane, rack)` → a Drum Rack's selected pad (note).
    pub pad: HashMap<(usize, String), u8>,
    /// The macro being mapped.
    pub mapping: Option<Mapping>,
    /// The open right-click menu of a card's part (a pad, a knob's Map to Macro): what it acts
    /// on (`pad\u{1f}rack\u{1f}note`, `map\u{1f}rack\u{1f}device\u{1f}field`) and the menu.
    pub menu: Option<(String, Menu)>,
    /// The chain the panel's "+" adds to while its rack is the device picked:
    /// `(lane, rack, chain)` (a chain's own "+" or its name sets it).
    pub add_into: Option<(usize, String, usize)>,
    /// A chain's "+" was pressed here: the panel opens its list for [`DeviceUi::add_into`].
    pub open_add: Option<egui::Pos2>,
    /// The devices inside chains this frame, for the panel to draw its cards in.
    pub slots: Vec<Slot>,
    /// The chains' rows this frame, where a dragged device can be dropped.
    pub drops: Vec<DropZone>,
    /// The Drum Racks' pads this frame (lane, rack, note), where the browser drops a sample.
    pub pad_zones: Vec<(Rect, usize, String, u8)>,
    /// The size each rack or plug-in card's body took when last drawn (by device id).
    pub sizes: HashMap<String, Vec2>,
    /// The plug-ins on this computer, once listed.
    pub installed: Option<Vec<PluginClass>>,
    /// The slot the plug-in list is open for: `(lane, slot)`.
    pub picking: Option<(usize, i32)>,
    /// `(lane, slot)` whose parameters show on the Plug-ins card.
    pub open_params: Option<(usize, i32)>,
    /// Plug-ins' parameters, read once per plug-in loaded: `(lane, slot)` → the list.
    pub params: HashMap<(usize, i32), Vec<PluginParam>>,
    /// Open plug-in windows (in the app; a sandboxed one's window is its process's).
    pub windows: HashMap<(usize, i32), ripple_bridge::PluginWindow>,
    /// The app's window (an HWND on Windows), which plug-in windows open in or above.
    pub parent: Option<WindowParent>,
    /// The owners read from the mirror, for the mirror's version.
    pub(crate) owners: model::OwnersCache,
    /// The last pad that sounded (its note is let go of the next frame).
    pub(crate) sounding: Option<(usize, u8)>,
    /// N7a: the plug-ins marked stable on this computer while "stable plug-ins in the app" is
    /// on (None: off; the cards show no Stable switch), set by the Workspace each frame; and
    /// the marks a card's Stable switch asked for (plug-in id, on), taken by the Workspace.
    pub stable_marks: Option<Vec<String>>,
    pub stable_asked: Vec<(String, bool)>,
    /// N7f: a kit an empty Drum Rack's card asked for: (lane, its name, `kits::KITS`).
    pub kit: Option<(usize, &'static str)>,
    /// N7b: a macro being renamed: (lane, rack, macro, the name as typed).
    pub renaming: Option<(usize, String, usize, String)>,
    /// N7f: a macro dragged by its grip onto another (reordering): (lane, rack, from).
    pub macro_drag: Option<(usize, String, usize)>,
    /// N7c: automation as the plug-in knobs show it, copied from the arrangement's each frame
    /// ([`DeviceUi::see_auto`]): the playhead (s), the envelopes overridden by hand and the
    /// values passes are writing, by (lane, key).
    pub auto_playhead: f64,
    pub auto_overrides: std::collections::BTreeSet<(usize, String)>,
    pub auto_written: HashMap<(usize, String), f64>,
}

impl DeviceUi {
    /// Takes in what the plug-in knobs show of automation this frame.
    pub fn see_auto(&mut self, auto: &crate::automation::Auto, playhead: f64) {
        self.auto_playhead = playhead;
        if self.auto_overrides != auto.overrides {
            self.auto_overrides = auto.overrides.clone();
        }
        self.auto_written.clear();
        for p in &auto.passes {
            if let Some(w) = p.written.last() {
                self.auto_written.insert((p.lane, p.key.clone()), w.1);
            }
        }
    }
}

/// A device inside a chain, laid out at `rect` (clipped to `clip`) for the panel's card.
#[derive(Clone, Debug)]
pub struct Slot {
    pub rect: Rect,
    pub clip: Rect,
    pub device: Value,
    /// Its rack and chain.
    pub rack: String,
    pub chain: usize,
}

/// A chain's row: a device dropped there goes into chain `chain` of `rack`.
#[derive(Clone, Debug)]
pub struct DropZone {
    pub rect: Rect,
    pub rack: String,
    pub chain: usize,
}

/// Static ids for a menu's numbered entries (menu items carry `&'static str` ids).
pub const IDX: [&str; 64] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
    "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48",
    "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63",
];

impl DeviceUi {
    /// Opens a card part's menu (Ripple's own) for `what`.
    pub fn open_menu(
        &mut self,
        what: String,
        name: &'static str,
        items: Vec<Item>,
        pos: egui::Pos2,
    ) {
        self.menu = Some((
            what,
            Menu {
                kind: MenuKind::Named(name),
                items,
                pos,
                fresh: true,
            },
        ));
    }

    /// Draws the open menu if its `what` starts with `prefix`: what it acts on and the id
    /// picked, when one was.
    pub fn menu_pick(
        &mut self,
        ctx: &egui::Context,
        prefix: &str,
    ) -> Option<(String, &'static str)> {
        let (what, menu) = self.menu.as_mut()?;
        if !what.starts_with(prefix) {
            return None;
        }
        match crate::arrange::menus::show(ctx, menu) {
            Answer::Open => None,
            Answer::Closed => {
                self.menu = None;
                None
            }
            Answer::Picked(id) => {
                let what = self.menu.take().map(|m| m.0).unwrap_or_default();
                Some((what, id))
            }
        }
    }

    /// The size device `d`'s card takes inside a chain: a rack's or a plug-in's as last drawn,
    /// any other's from its controls.
    pub fn size_of(&self, d: &Value) -> Vec2 {
        if handles(model::kind(d)) {
            if let Some(s) = self.sizes.get(model::id(d)) {
                return *s;
            }
            return egui::vec2(260.0, super::INNER_H);
        }
        super::inner_size(d)
    }

    /// A new frame: the slots and drop zones are laid out again.
    pub fn begin(&mut self) {
        self.slots.clear();
        self.drops.clear();
        self.pad_zones.clear();
    }
}

/// The kinds these cards draw.
pub fn handles(kind: &str) -> bool {
    matches!(
        kind,
        "rack" | "instrumentRack" | "midiRack" | "drumRack" | "plugin"
    )
}

/// What a card reads and where it says what to do.
pub struct Cx<'a> {
    /// The mirror's song (read only).
    pub song: &'a Song,
    /// The owner's lane (a track, `RETURN_LANE + r`, `MASTER_LANE`).
    pub lane: usize,
    /// The owner's devices, as ripple-song reads them.
    pub devices: &'a [Value],
    /// The owner's plug-ins (`setPlugin`'s entries).
    pub plugins: &'a [Value],
    /// An instrument track.
    pub instrument: bool,
    pub bridge: &'a mut dyn Bridge,
    pub state: &'a mut DeviceUi,
    pub out: Vec<Act>,
}

impl Cx<'_> {
    pub fn push(&mut self, a: Act) {
        self.out.push(a);
    }
    pub fn apply(&mut self, cmd: Value) {
        self.out.push(Act::apply(cmd));
    }
}

/// Draws the body of device `d`'s card if it is a rack or a plug-in entry. Whether it did.
pub fn body(ui: &mut Ui, cx: &mut Cx<'_>, d: &Value) -> bool {
    match model::kind(d) {
        "rack" | "instrumentRack" | "midiRack" => rack::body(ui, cx, d),
        "drumRack" => drum::body(ui, cx, d),
        "plugin" => plugin::entry_body(ui, cx, d),
        _ => return false,
    }
    true
}

/// Whether a dropped file is audio (a pad's, not a song to open): by its name.
pub fn is_audio_file(f: &egui::DroppedFileHandle) -> bool {
    let name = f
        .path()
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    [
        ".wav", ".aif", ".aiff", ".flac", ".mp3", ".ogg", ".opus", ".m4a", ".mp4", ".aac", ".webm",
    ]
    .iter()
    .any(|e| name.ends_with(e))
}
