//! Device cards for racks and VST3 plug-ins (N2): what the device panel draws for those kinds.
//!
//! The panel (ui-devices) draws a track's chain and hands each device to its kind's card; racks
//! and plug-ins come here, through the Workspace:
//!
//! - [`crate::Workspace::device_card`]`(ui, lane, id)` draws the card of device `id` of the
//!   owner on `lane` (a track, a return at `RETURN_LANE + r`, the master at `MASTER_LANE`) if
//!   it is one of [`handles`]' kinds (an Audio Effect, Instrument, MIDI Effect or Drum Rack, or
//!   a plug-in's entry), and says whether it did;
//! - [`crate::Workspace::plugins_card`]`(ui, lane)` draws the track's Plug-ins card (its slots:
//!   pick one from the list, Edit opens its own window, in the app or sandboxed, its latency);
//! - [`macros::map_menu`] adds "Map to Macro N" to a knob's right-click menu inside a rack
//!   (the panel's own knobs call it, as the rack's inner cards here do).
//!
//! As the page (`racks-ui.js`, `macros-ui.js`, `devices.js` rackCard and pluginsDevice): every
//! edit is a ripple-song command (`setRackChain`, `setDrumPad`, `setMacro`, `mapMacro`,
//! `setPlugin`...) as an [`Act`]; a knob turned is heard at once (ripple-bridge `live`:
//! `LiveTarget::Device` with a path into the rack, `macros.2.value`, `chains.0.volume`) and
//! committed when let go. What the cards remember between frames (the chain shown, the pad
//! selected, the bank, the macro being mapped, a plug-in's parameters) is [`DeviceUi`]'s, not
//! the song's.

pub mod drum;
pub mod macros;
pub mod model;
pub mod plugin;
pub mod rack;
pub mod widgets;

use std::collections::HashMap;

use egui::Ui;
use ripple_bridge::{LiveTarget, PluginClass, PluginParam, WindowParent};
use ripple_song::{Song, Value};

use crate::arrange::Action;
use crate::bridge::Bridge;

pub use model::{MASTER_LANE, RETURN_LANE};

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
    /// The open right-click menu.
    pub menu: Option<widgets::Menu>,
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

/// Draws device `d`'s card if it is a rack or a plug-in entry. Whether it did.
pub fn card(ui: &mut Ui, cx: &mut Cx<'_>, d: &Value) -> bool {
    match model::kind(d) {
        "rack" | "instrumentRack" | "midiRack" => rack::card(ui, cx, d),
        "drumRack" => drum::card(ui, cx, d),
        "plugin" => plugin::entry_card(ui, cx, d),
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
    [".wav", ".aif", ".aiff", ".flac", ".mp3", ".ogg"]
        .iter()
        .any(|e| name.ends_with(e))
}
