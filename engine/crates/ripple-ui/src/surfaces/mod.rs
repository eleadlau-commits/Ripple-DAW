//! Control surfaces (N6), as the page's grid controller (grid.js, surface.js) and its Control
//! Surface panel (surface-ui.js): a Launchpad (X, Mini MK3, Pro MK3, the first Pro) or any grid
//! controller in the programmer layout plays Ripple as Live's Launchpad script plays Live.
//!
//! - The controller is found by name ([`grid::looks_like_grid`]): the first grid-like MIDI
//!   output, or the first grid-like device a message comes from. A Launchpad is put into its
//!   programmer mode (its SysEx) when found, and back into Live mode when the grid goes off
//!   (`grid-controller`).
//! - **Session**: an 8 × 8 box of Session View; a pad launches its slot (an empty one stops its
//!   track), the right-hand column launches the box's scenes, the top row's arrows move the box
//!   (and `boxup`, `boxdown`, `boxleft`, `boxright`, MIDI-mappable). Each pad lights in its
//!   track's colour, pulsing green while it plays, flashing while it waits.
//! - **Note**: the target track (the first armed instrument track, else the selected one) in C
//!   major, Push's 4ths layout: in key, or chromatic (Note again, or ← →); ↑ ↓ an octave.
//! - **Drum**: four 4 × 4 blocks of a Drum Rack's pads from 36; ↑ ↓ by 16.
//! - **Custom**: one of the song's Custom Layouts (`room.surfaceLayouts`), pads to notes as
//!   saved; Custom again: the next layout.
//!
//! The Control Surface panel (`control-surface`): the controller and its mode, the mode buttons,
//! and the song's Custom Layouts: pick one, New (empty), New from pads (the notes the controller
//! plays now), Delete, rename, and an 8 × 8 of its pads: click one and type a note (C3, F#2, 60)
//! or use ↑ ↓ (Shift: an octave), Delete empties it. Every edit is one undo step
//! (`addSurfaceLayout`, `updateSurfaceLayout`, `removeSurfaceLayout`).
//!
//! Not yet (the page has them): Push 2 and 3 (User mode, the encoders, the display, the touch
//! strip, Repeat), the 16-step sequencer mode, RGB lights (the palette's nearest colours light the
//! pads), the box outlined on the Session View, a clip's own scale in Note mode, recording into
//! an empty slot on an armed track from a pad.

pub mod grid;

use std::collections::{BTreeMap, HashMap};

use egui::{Id, Key, Role, Sense, Stroke, Vec2, WidgetInfo};
use ripple_bridge::ControlMsg;
use ripple_song::json::{Obj, Value};

use crate::app::Workspace;
use crate::tokens as t;
use grid::{Dir, Press, SIZE};

/// The commands this module runs.
pub const USABLE: [&str; 6] = [
    "control-surface",
    "grid-controller",
    "boxup",
    "boxdown",
    "boxleft",
    "boxright",
];

/// The pad modes (surface.js MODES without Steps).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Session,
    Note,
    Drum,
    Custom,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Session, Mode::Note, Mode::Drum, Mode::Custom];
    pub fn name(self) -> &'static str {
        match self {
            Mode::Session => "Session",
            Mode::Note => "Note",
            Mode::Drum => "Drum",
            Mode::Custom => "Custom",
        }
    }
}

const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

/// A Custom Layout as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub id: String,
    pub name: String,
    /// 64 pads row by row from the top left; None plays nothing.
    pub pads: Vec<Option<u8>>,
}

/// The song's Custom Layouts (core/surface.js surfaceLayoutsOf, through ripple-song).
pub fn layouts_of(room: &Value) -> Vec<Layout> {
    let Some(r) = room.as_obj() else {
        return Vec::new();
    };
    ripple_song::cmd::room::surface_layouts_of(r)
        .iter()
        .map(|l| Layout {
            id: l
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            name: l
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            pads: l
                .get("pads")
                .and_then(Value::as_arr)
                .map(|a| {
                    a.iter()
                        .map(|p| p.as_f64().map(|n| n.clamp(0.0, 127.0) as u8))
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect()
}

/// The Control Surface panel's state.
#[derive(Debug, Default)]
pub struct Panel {
    pub open: bool,
    /// The layout shown (its id).
    pub layout: Option<String>,
    /// The pad picked (0..63).
    pub pad: usize,
    /// The note field and the name field as typed.
    note: Option<String>,
    name: Option<String>,
}

/// The grid controller's state (not saved: Live's too).
#[derive(Debug)]
pub struct Surface {
    /// The grid controller is on (on unless switched off).
    pub on: bool,
    /// The controller in use (its MIDI device's name).
    pub device: Option<String>,
    pub mode: Mode,
    /// The session box: its first track (a column of the grid) and scene.
    pub boxed: (usize, usize),
    pub octave: i32,
    pub in_key: bool,
    pub drum: i32,
    /// The Custom Layout played (an index into the song's).
    pub custom: usize,
    /// The lights last sent, by status kind and number.
    shown: HashMap<(u8, u8), [u8; 3]>,
    /// Pads held down: pad note → (lane, pitch).
    held: BTreeMap<u8, (usize, u8)>,
    pub panel: Panel,
}

impl Default for Surface {
    fn default() -> Self {
        Surface {
            on: true,
            device: None,
            mode: Mode::Session,
            boxed: (0, 0),
            octave: 4,
            in_key: true,
            drum: 0,
            custom: 0,
            shown: HashMap::new(),
            held: BTreeMap::new(),
            panel: Panel::default(),
        }
    }
}

impl Surface {
    /// The pitch a pad plays in the mode it is in.
    pub fn pitch_of(&self, col: usize, row: usize, layouts: &[Layout]) -> Option<u8> {
        match self.mode {
            Mode::Note => grid::note_pad(col, row, 0, &MAJOR, self.octave, self.in_key),
            Mode::Drum => grid::drum_pad(col, row, self.drum),
            Mode::Custom => layouts
                .get(self.custom.min(layouts.len().saturating_sub(1)))
                .and_then(|l| l.pads.get(row * SIZE + col).copied().flatten()),
            Mode::Session => None,
        }
    }

    /// What the mode is called (surface.js modeName).
    pub fn mode_name(&self, layouts: &[Layout]) -> String {
        match self.mode {
            Mode::Session => "Surface: Session".into(),
            Mode::Note => format!(
                "Surface: Note ({})",
                if self.in_key { "in key" } else { "chromatic" }
            ),
            Mode::Drum => "Surface: Drum pads".into(),
            Mode::Custom => format!(
                "Surface: Custom ({})",
                layouts
                    .get(self.custom.min(layouts.len().saturating_sub(1)))
                    .map_or("", |l| l.name.as_str())
            ),
        }
    }
}

fn obj(fields: &[(&str, Value)]) -> Value {
    let mut o = Obj::new();
    for (k, v) in fields {
        o.insert(*k, v.clone());
    }
    Value::Obj(o)
}

/// The output that takes a device's lights: one of that name, else the first grid-like one.
fn output_for(device: &str, outputs: &[String]) -> String {
    if outputs.iter().any(|o| o == device) {
        return device.to_string();
    }
    outputs
        .iter()
        .find(|o| grid::looks_like_grid(o))
        .cloned()
        .unwrap_or_else(|| device.to_string())
}

impl Workspace {
    /// The song's Custom Layouts now.
    pub fn surface_layouts(&self) -> Vec<Layout> {
        layouts_of(self.mirror.song().room())
    }

    /// The Session View's columns (lanes) and scene ids, as the grid shows them.
    fn session_cells(&mut self) -> (Vec<usize>, Vec<String>) {
        let m = self.session.model(&mut self.mirror);
        (
            m.cols.iter().map(|c| c.lane).collect(),
            m.scenes.iter().map(|s| s.id.clone()).collect(),
        )
    }

    pub(crate) fn surfaces_run(&mut self, id: &str) -> Option<bool> {
        match id {
            "control-surface" => {
                self.surface.panel.open = !self.surface.panel.open;
                Some(true)
            }
            "grid-controller" => {
                let on = !self.surface.on;
                self.set_grid(on);
                self.status = if on {
                    "Grid controller on: press a pad on a Launchpad-style controller".into()
                } else {
                    "Grid controller off".into()
                };
                Some(true)
            }
            "boxup" | "boxdown" | "boxleft" | "boxright" => {
                let dir = match id {
                    "boxup" => Dir::Up,
                    "boxdown" => Dir::Down,
                    "boxleft" => Dir::Left,
                    _ => Dir::Right,
                };
                self.move_box(dir);
                Some(true)
            }
            _ => None,
        }
    }

    /// The grid controller on or off (off: the controller back in its own mode).
    pub fn set_grid(&mut self, on: bool) {
        if !on {
            self.set_surface_device(None);
        }
        self.surface.on = on;
    }

    /// The controller in use (the Launchpad put in programmer mode, the last one let go).
    pub fn set_surface_device(&mut self, name: Option<String>) {
        if self.surface.device == name {
            return;
        }
        self.surface_notes_off();
        let outputs = self
            .link
            .state
            .as_ref()
            .map(|s| s.outputs.clone())
            .unwrap_or_default();
        if let Some(old) = self.surface.device.take() {
            if let Some((_, model)) = grid::launchpad_of(&old) {
                let out = output_for(&old, &outputs);
                self.bridge
                    .midi_out(&out, &grid::programmer_mode(model, false));
            }
        }
        self.surface.shown.clear();
        if let Some(n) = &name {
            if let Some((_, model)) = grid::launchpad_of(n) {
                let out = output_for(n, &outputs);
                self.bridge
                    .midi_out(&out, &grid::programmer_mode(model, true));
            }
        }
        self.surface.device = name;
    }

    fn move_box(&mut self, dir: Dir) {
        let (cols, scenes) = self.session_cells();
        self.surface.boxed =
            grid::move_box(self.surface.boxed, dir, cols.len(), scenes.len(), false);
        self.status = format!(
            "Session box: tracks {}\u{2013}{}, scenes {}\u{2013}{}",
            self.surface.boxed.0 + 1,
            (self.surface.boxed.0 + SIZE).min(cols.len().max(1)),
            self.surface.boxed.1 + 1,
            (self.surface.boxed.1 + SIZE).min(scenes.len().max(1))
        );
    }

    /// The track the pads play: the first armed instrument track, else the selected one.
    fn surface_target(&mut self) -> Option<usize> {
        let rows = self.mirror.tracks().to_vec();
        let instrument = |lane: usize| rows.iter().any(|r| r.lane == lane && r.instrument);
        let armed = self
            .view
            .arrange
            .armed
            .iter()
            .copied()
            .find(|l| instrument(*l));
        armed.or_else(|| {
            let sel = rows.get(self.view.selected).map(|r| r.lane)?;
            instrument(sel).then_some(sel)
        })
    }

    fn surface_notes_off(&mut self) {
        for (_, (lane, pitch)) in std::mem::take(&mut self.surface.held) {
            self.bridge.note(lane, pitch, 0.0, true);
        }
    }

    pub fn set_surface_mode(&mut self, mode: Mode) {
        let layouts = self.surface_layouts();
        if mode == Mode::Custom && layouts.is_empty() {
            self.status = "No Custom Layouts yet: make one in the Control Surface panel".into();
            return;
        }
        self.surface_notes_off();
        self.surface.mode = mode;
        self.status = self.surface.mode_name(&layouts);
    }

    /// A message from a controller (surface.js handle). Whether the surface took it.
    pub fn surface_message(&mut self, m: &ControlMsg) -> bool {
        let Some(dev) = m.device.as_deref() else {
            return false;
        };
        if !self.surface.on {
            return false;
        }
        if self.surface.device.is_none() && grid::looks_like_grid(dev) {
            self.set_surface_device(Some(dev.to_string()));
        }
        if self.surface.device.as_deref() != Some(dev) {
            return false;
        }
        let Some(p) = grid::press_of(m.kind, m.number) else {
            return false;
        };
        let down = m.value > 0.0;
        match p {
            Press::Pad { col, row } => self.surface_pad(col, row, m),
            Press::Scene(row) => {
                if down && self.surface.mode == Mode::Session {
                    let (_, scenes) = self.session_cells();
                    if let Some(id) = scenes.get(self.surface.boxed.1 + row).cloned() {
                        self.with_session(|s, cx, _| s.launch_scene_of(cx, &id));
                    }
                }
            }
            Press::Nav(dir) if down => {
                if self.surface.mode == Mode::Session {
                    self.move_box(dir);
                } else if matches!(dir, Dir::Up | Dir::Down) {
                    let by = if dir == Dir::Up { 1 } else { -1 };
                    if self.surface.mode == Mode::Drum {
                        self.surface.drum = (self.surface.drum + 16 * by).clamp(-36, 64);
                    } else {
                        self.surface.octave = (self.surface.octave + by).clamp(0, 9);
                    }
                } else if self.surface.mode == Mode::Note {
                    self.surface.in_key = !self.surface.in_key;
                    let layouts = self.surface_layouts();
                    self.status = self.surface.mode_name(&layouts);
                }
            }
            Press::Mode(i) if down => match i {
                0 => self.set_surface_mode(Mode::Session),
                1 if self.surface.mode == Mode::Note => {
                    self.surface.in_key = !self.surface.in_key;
                    let layouts = self.surface_layouts();
                    self.status = self.surface.mode_name(&layouts);
                }
                1 => self.set_surface_mode(Mode::Note),
                2 => self.set_surface_mode(Mode::Drum),
                _ => {
                    let n = self.surface_layouts().len();
                    if self.surface.mode == Mode::Custom && n > 0 {
                        self.surface.custom = (self.surface.custom + 1) % n;
                    }
                    self.set_surface_mode(Mode::Custom);
                }
            },
            _ => {}
        }
        true
    }

    fn surface_pad(&mut self, col: usize, row: usize, m: &ControlMsg) {
        let key = grid::pad_note(col, row);
        let down = m.value > 0.0;
        if self.surface.mode == Mode::Session {
            if !down {
                return;
            }
            let (cols, scenes) = self.session_cells();
            let lane = cols.get(self.surface.boxed.0 + col).copied();
            let scene = scenes.get(self.surface.boxed.1 + row).cloned();
            if let (Some(lane), Some(scene)) = (lane, scene) {
                // N7f: a pad launches at its velocity (the slot's Velocity amount).
                let vel = m.value;
                self.with_session(|s, cx, _| s.launch_cell_vel(cx, lane, &scene, vel));
            }
            return;
        }
        if let Some((lane, pitch)) = self.surface.held.remove(&key) {
            self.bridge.note(lane, pitch, 0.0, true);
        }
        if !down {
            return;
        }
        let layouts = self.surface_layouts();
        let Some(pitch) = self.surface.pitch_of(col, row, &layouts) else {
            return;
        };
        let Some(lane) = self.surface_target() else {
            self.status = "Surface: select or arm an instrument track to play".into();
            return;
        };
        self.bridge
            .note(lane, pitch, m.value.clamp(0.01, 1.0) as f32, true);
        self.surface.held.insert(key, (lane, pitch));
    }

    /// The lights the pads and buttons should show now (surface.js lights, the palette).
    pub fn surface_lights(&mut self) -> Vec<[u8; 3]> {
        let mut out = Vec::new();
        let mode = self.surface.mode;
        if mode == Mode::Session {
            let m = self.session.model(&mut self.mirror);
            for row in 0..SIZE {
                let scene = m.scenes.get(self.surface.boxed.1 + row);
                let mut scene_on = false;
                for col in 0..SIZE {
                    let n = grid::pad_note(col, row);
                    let c = m.cols.get(self.surface.boxed.0 + col);
                    let msg = match (c, scene) {
                        (Some(c), Some(sc)) => {
                            let idx = self.surface.boxed.1 + row;
                            let filled = m.slot(c.lane, idx).is_some();
                            let lane = self.session.play.get(c.lane);
                            let playing = lane
                                .and_then(|l| l.playing.as_ref())
                                .is_some_and(|p| p.scene == sc.id);
                            let queued = lane
                                .and_then(|l| l.queued.as_ref())
                                .is_some_and(|q| !q.auto && q.scene.as_deref() == Some(&sc.id));
                            scene_on |= filled;
                            if playing {
                                grid::light(false, n, grid::color::PLAYING, 2)
                            } else if queued {
                                grid::light(false, n, grid::color::PLAYING, 1)
                            } else if filled {
                                let [r, g, b, _] = c.color.to_array();
                                grid::light(false, n, grid::palette_of([r, g, b]), 0)
                            } else {
                                grid::light(false, n, grid::color::OFF, 0)
                            }
                        }
                        _ => grid::light(false, n, grid::color::OFF, 0),
                    };
                    out.push(msg);
                }
                let cc = grid::scene_cc(row);
                out.push(grid::light(
                    true,
                    cc,
                    if scene.is_some() && scene_on {
                        grid::color::SCENE
                    } else {
                        grid::color::OFF
                    },
                    0,
                ));
            }
        } else {
            let layouts = self.surface_layouts();
            let held: Vec<u8> = self.surface.held.values().map(|h| h.1).collect();
            for row in 0..SIZE {
                for col in 0..SIZE {
                    let n = grid::pad_note(col, row);
                    let c = match self.surface.pitch_of(col, row, &layouts) {
                        None => grid::color::OFF,
                        Some(p) if held.contains(&p) => grid::color::PLAYING,
                        Some(_) if mode == Mode::Drum => {
                            grid::DRUM_COLORS[grid::drum_block(col, row)]
                        }
                        Some(p) => match grid::note_role(p, 0, &MAJOR) {
                            grid::Role::Root => grid::color::ROOT,
                            grid::Role::Scale => grid::color::SCALE,
                            grid::Role::Out => grid::color::OFF,
                        },
                    };
                    out.push(grid::light(false, n, c, 0));
                }
                out.push(grid::light(true, grid::scene_cc(row), grid::color::OFF, 0));
            }
        }
        for (i, m) in Mode::ALL.iter().enumerate() {
            let c = if *m == mode {
                grid::color::PLAYING
            } else {
                grid::color::DIM
            };
            out.push(grid::light(true, 95 + i as u8, c, 0));
        }
        out
    }

    /// Every frame: a grid-like output found, and the lights that changed sent to it.
    pub(crate) fn surfaces_frame(&mut self) {
        if !self.surface.on {
            return;
        }
        let outputs = self
            .link
            .state
            .as_ref()
            .map(|s| s.outputs.clone())
            .unwrap_or_default();
        if self.surface.device.is_none() {
            if let Some(o) = outputs.iter().find(|o| grid::looks_like_grid(o)).cloned() {
                self.set_surface_device(Some(o));
            }
        }
        let Some(dev) = self.surface.device.clone() else {
            return;
        };
        let out = output_for(&dev, &outputs);
        for msg in self.surface_lights() {
            let key = (msg[0] & 0xf0, msg[1]);
            if self.surface.shown.get(&key) == Some(&msg) {
                continue;
            }
            self.surface.shown.insert(key, msg);
            self.bridge.midi_out(&out, &msg);
        }
    }

    fn set_layout_pad(&mut self, id: &str, pad: usize, note: Option<u8>) {
        let cmd = obj(&[
            ("cmd", Value::from("updateSurfaceLayout")),
            ("id", Value::from(id)),
            (
                "changes",
                obj(&[
                    ("pad", Value::Num(pad as f64)),
                    ("note", note.map_or(Value::Null, |n| Value::Num(n as f64))),
                ]),
            ),
            ("label", Value::from("Custom Layout pad")),
        ]);
        if let Err(e) = self.apply(cmd) {
            self.status = e.to_string();
        }
    }

    /// A new Custom Layout, empty or with the pads as the controller plays them now (Note, or
    /// the mode it is in).
    pub fn add_layout(&mut self, from_now: bool) {
        let n = self.surface_layouts().len() + 1;
        let pads: Vec<Value> = if from_now {
            let layouts = self.surface_layouts();
            let mut s = Surface {
                mode: if self.surface.mode == Mode::Session {
                    Mode::Note
                } else {
                    self.surface.mode
                },
                octave: self.surface.octave,
                in_key: self.surface.in_key,
                drum: self.surface.drum,
                custom: self.surface.custom,
                ..Default::default()
            };
            s.on = true;
            (0..SIZE * SIZE)
                .map(|i| {
                    s.pitch_of(i % SIZE, i / SIZE, &layouts)
                        .map_or(Value::Null, |p| Value::Num(p as f64))
                })
                .collect()
        } else {
            Vec::new()
        };
        let cmd = obj(&[
            ("cmd", Value::from("addSurfaceLayout")),
            ("name", Value::from(format!("Custom {n}").as_str())),
            ("pads", Value::Arr(pads)),
            ("label", Value::from("New Custom Layout")),
        ]);
        match self.apply(cmd) {
            Ok(Value::Obj(made)) => {
                let id = made
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let name = made
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.surface.panel.layout = Some(id);
                self.surface.panel.pad = 0;
                self.status =
                    format!("Custom Layout \u{201c}{name}\u{201d}: click a pad and type a note");
            }
            Ok(_) => self.status = "At most 16 Custom Layouts".into(),
            Err(e) => self.status = e.to_string(),
        }
    }

    fn current_layout(&self) -> Option<Layout> {
        let list = self.surface_layouts();
        let id = self.surface.panel.layout.as_deref();
        list.iter()
            .find(|l| Some(l.id.as_str()) == id)
            .or(list.first())
            .cloned()
    }

    /// The panel's keys, before the Workspace's: ↑ ↓ (Shift: an octave), Delete, Esc; every other
    /// key stays in the panel (surface-ui.js onKey).
    pub(crate) fn surfaces_keys(&mut self, ctx: &egui::Context) {
        if !self.surface.panel.open || ctx.text_edit_focused() {
            return;
        }
        let mut acts = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    if *pressed {
                        acts.push((*key, modifiers.shift));
                    }
                    false
                }
                _ => true,
            })
        });
        for (key, shift) in acts {
            let Some(l) = self.current_layout() else {
                if key == Key::Escape {
                    self.surface.panel.open = false;
                }
                continue;
            };
            let pad = self.surface.panel.pad.min(SIZE * SIZE - 1);
            let p = l.pads.get(pad).copied().flatten();
            match key {
                Key::Escape => self.surface.panel.open = false,
                Key::ArrowUp | Key::ArrowDown => {
                    let by = if key == Key::ArrowUp { 1 } else { -1 } * if shift { 12 } else { 1 };
                    let n = (p.map_or(48, i32::from) + by).clamp(0, 127) as u8;
                    self.set_layout_pad(&l.id, pad, Some(n));
                    self.surface.panel.note = None;
                }
                Key::Delete | Key::Backspace => {
                    self.set_layout_pad(&l.id, pad, None);
                    self.surface.panel.note = None;
                }
                _ => {}
            }
        }
    }

    /// The Control Surface panel (surface-ui.js render).
    pub(crate) fn surfaces_ui(&mut self, ctx: &egui::Context) {
        if !self.surface.panel.open {
            return;
        }
        let layouts = self.surface_layouts();
        let current = self.current_layout();
        let status = match &self.surface.device {
            Some(d) => format!(
                "{} \u{b7} {}{}",
                grid::launchpad_of(d).map_or(d.as_str(), |l| l.0),
                self.surface.mode.name(),
                if self.surface.mode == Mode::Note {
                    if self.surface.in_key {
                        " (in key)"
                    } else {
                        " (chromatic)"
                    }
                } else {
                    ""
                }
            ),
            None if !self.surface.on => {
                "The grid controller is off (Grid controller on or off).".into()
            }
            None => "No grid controller: plug in a Launchpad, and press a pad.".into(),
        };
        let mut mode_pick = None;
        let mut add = None;
        let mut remove = false;
        let mut pick_layout = None;
        let mut pick_pad = None;
        let mut rename = None;
        let mut set_note = None;
        let mut close = false;
        let mut name_text = self.surface.panel.name.clone();
        let mut note_text = self.surface.panel.note.clone();
        let pad = self.surface.panel.pad;
        let id = Id::unique("ripple-control-surface");
        let modal = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, [0.0, 80.0]))
            .frame(
                egui::Frame::new()
                    .fill(t::PANEL)
                    .stroke(Stroke::new(1.0, t::LINE))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.set_width(460.0);
                let h = ui.label(egui::RichText::new("Control Surface").strong().size(16.0));
                h.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, "Control Surface"));
                let s = ui.label(egui::RichText::new(&status).font(t::small()).color(t::MUTED));
                s.widget_info(|| {
                    let mut i = WidgetInfo::labeled(Role::Status, true, "Controller");
                    i.current_text_value = Some(status.clone());
                    i
                });
                ui.horizontal(|ui| {
                    for m in Mode::ALL {
                        let name = format!("Surface mode {}", m.name());
                        if crate::widgets::toggle(ui, &name, m.name(), self.surface.mode == m, t::ACCENT)
                            .clicked()
                        {
                            mode_pick = Some(m);
                        }
                    }
                });
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Custom Layouts").strong().color(t::TEXT));
                ui.horizontal(|ui| {
                    let shown = current.as_ref().map_or("None".to_string(), |l| l.name.clone());
                    let r = ui.add_enabled_ui(!layouts.is_empty(), |ui| {
                        egui::ComboBox::from_id_salt("surface-layout")
                            .width(180.0)
                            .selected_text(&shown)
                            .show_ui(ui, |ui| {
                                for l in &layouts {
                                    let on = current.as_ref().is_some_and(|c| c.id == l.id);
                                    if ui.selectable_label(on, &l.name).clicked() {
                                        pick_layout = Some(l.id.clone());
                                    }
                                }
                            })
                    });
                    r.inner.response.widget_info(|| {
                        let mut i = WidgetInfo::labeled(Role::ComboBox, !layouts.is_empty(), "Custom Layout");
                        i.current_text_value = Some(shown.clone());
                        i
                    });
                    if crate::widgets::button(ui, "New from pads", "New from pads", true)
                        .on_hover_text("A new layout with the notes the controller plays now (Note or Drum)")
                        .clicked()
                    {
                        add = Some(true);
                    }
                    if crate::widgets::button(ui, "New layout", "New", true).clicked() {
                        add = Some(false);
                    }
                    if crate::widgets::button(ui, "Delete layout", "Delete", current.is_some()).clicked() {
                        remove = true;
                    }
                });
                if let Some(l) = &current {
                    ui.horizontal(|ui| {
                        let mut name = name_text.clone().unwrap_or_else(|| l.name.clone());
                        let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(200.0));
                        r.widget_info(|| {
                            let mut i = WidgetInfo::text_edit(true, "", &name, "");
                            i.label = Some("Layout name".into());
                            i
                        });
                        if r.changed() {
                            name_text = Some(name.clone());
                        }
                        if r.lost_focus() {
                            if let Some(n) = name_text.take() {
                                if n != l.name {
                                    rename = Some(n);
                                }
                            }
                        }
                        let p = l.pads.get(pad).copied().flatten();
                        let mut note = note_text
                            .clone()
                            .unwrap_or_else(|| p.map(crate::midimap::rules::note_name).unwrap_or_default());
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut note)
                                .hint_text("Note (C3, 60)")
                                .desired_width(120.0),
                        );
                        r.widget_info(|| {
                            let mut i = WidgetInfo::text_edit(true, "", &note, "");
                            i.label = Some("Pad note".into());
                            i
                        });
                        if r.changed() {
                            note_text = Some(note.clone());
                        }
                        if r.lost_focus() {
                            if let Some(n) = note_text.take() {
                                set_note = Some(n);
                            }
                        }
                    });
                    let cell = Vec2::new(50.0, 34.0);
                    egui::Grid::new("surface-pads").spacing([4.0, 4.0]).show(ui, |ui| {
                        for (i, p) in l.pads.iter().enumerate().take(SIZE * SIZE) {
                            let (rect, r) = ui.allocate_exact_size(cell, Sense::click());
                            let text = p.map_or("\u{b7}".to_string(), crate::midimap::rules::note_name);
                            r.widget_info(|| {
                                let mut w = WidgetInfo::labeled(Role::Button, true, format!("Pad {}", i + 1));
                                w.current_text_value = Some(text.clone());
                                w.selected = Some(i == pad);
                                w
                            });
                            let fill = match p {
                                Some(n) if n % 12 == 0 => egui::Color32::from_rgb(0x23, 0x4a, 0x5a),
                                _ => egui::Color32::from_rgb(0x1b, 0x1f, 0x29),
                            };
                            let painter = ui.painter();
                            painter.rect(
                                rect,
                                egui::CornerRadius::same(6),
                                fill,
                                if i == pad {
                                    Stroke::new(2.0, t::ACCENT)
                                } else {
                                    Stroke::new(1.0, egui::Color32::from_rgb(0x2a, 0x30, 0x40))
                                },
                                egui::StrokeKind::Inside,
                            );
                            painter.text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                &text,
                                t::small(),
                                if p.is_some() { t::TEXT } else { t::QUIET },
                            );
                            if r.clicked() {
                                pick_pad = Some(i);
                            }
                            if (i + 1) % SIZE == 0 {
                                ui.end_row();
                            }
                        }
                    });
                    ui.label(
                        egui::RichText::new("Click a pad, then type a note or press Up or Down (Shift: an octave); Delete empties it. On the controller: Custom (a Launchpad's top row, last button) plays it.")
                            .font(t::small())
                            .color(t::QUIET),
                    );
                }
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::firstrun::primary(ui, "Done").clicked() {
                        close = true;
                    }
                });
            });
        self.surface.panel.name = name_text;
        self.surface.panel.note = note_text;
        if let Some(m) = mode_pick {
            self.set_surface_mode(m);
        }
        if let Some(id) = pick_layout {
            self.surface.custom = layouts.iter().position(|l| l.id == id).unwrap_or(0);
            self.surface.panel.layout = Some(id);
            self.surface.panel.name = None;
            self.surface.panel.note = None;
        }
        if let Some(p) = pick_pad {
            self.surface.panel.pad = p;
            self.surface.panel.note = None;
        }
        if let (Some(n), Some(l)) = (rename, &current) {
            let cmd = obj(&[
                ("cmd", Value::from("updateSurfaceLayout")),
                ("id", Value::from(l.id.as_str())),
                ("changes", obj(&[("name", Value::from(n.as_str()))])),
                ("label", Value::from("Rename Custom Layout")),
            ]);
            if let Err(e) = self.apply(cmd) {
                self.status = e.to_string();
            }
        }
        if let (Some(n), Some(l)) = (set_note, &current) {
            match grid::parse_note(&n) {
                Some(p) => self.set_layout_pad(&l.id, pad, Some(p)),
                None if n.trim().is_empty() => self.set_layout_pad(&l.id, pad, None),
                None => self.status = format!("\u{201c}{n}\u{201d} isn't a note"),
            }
        }
        if let Some(from_now) = add {
            self.add_layout(from_now);
        }
        if remove {
            if let Some(l) = &current {
                let cmd = obj(&[
                    ("cmd", Value::from("removeSurfaceLayout")),
                    ("id", Value::from(l.id.as_str())),
                    ("label", Value::from("Delete Custom Layout")),
                ]);
                if let Err(e) = self.apply(cmd) {
                    self.status = e.to_string();
                }
                self.surface.panel.layout = None;
            }
        }
        if close || modal.should_close() {
            self.surface.panel.open = false;
        }
    }
}
