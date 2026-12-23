//! MIDI map mode (N6 surfaces), as the page's midimap.js (Ableton's MIDI Map Mode): Ctrl+Alt+K
//! (`midi-map`) or the transport bar's MIDI button lights every control a controller can move:
//! the tracks' and returns' volume, pan, sends, mute, solo and arm (heads and mixer strips), the
//! devices' knobs, the master volume and the crossfader, the transport (Play, Stop, Loop, the
//! metronome, Punch-In, Punch-Out), Session slots and scene launch. Click one (it is picked,
//! nothing else happens), then move a knob or press a key on the controller: the mapping is
//! saved with the song (`addMapping`) and listed in the mapping table (top right), where its
//! range (Min, Max: % of the control's travel), its takeover mode (None, Pick-up, Value scaling)
//! and, for a CC, whether it is a relative encoder can be changed (`updateMapping`) or it can be
//! taken away (×; Delete takes away the picked control's mappings: `unmapTarget`). Esc or Done
//! leaves. Every edit is one undo step.
//!
//! Out of map mode a mapped CC (or bend) moves its control along its range, gliding to each new
//! value over a few milliseconds; the moves are one undo step once the controller rests
//! (`setStaticValue`, `setMaster` in a step). A key, or a CC past half way, presses a button; a
//! key flips a continuous control between its range's ends. The mapped messages are told to the
//! bridge (`set_mapped`), so the desktop's MIDI path doesn't also play them.
//!
//! Views mark their controls with [`mark`] (one line each: a rect and the target, only computed
//! while the mode is on); the overlay above everything takes the pointer while the mode is on,
//! and a screen reader's click on a marked control picks it too. Controller messages come from
//! ripple-bridge's `take_controls` (the control surface sees each first: `surfaces`).

pub mod rules;

use std::collections::HashMap;

use egui::{Align2, Color32, CornerRadius, Id, Pos2, Rect, Response, Role, Sense, Stroke, Ui};
use egui::{StrokeKind, Vec2, WidgetInfo};
use ripple_bridge::{ControlKind, ControlMsg, LiveTarget, Mapped};
use ripple_song::json::{Obj, Value};

use crate::app::Workspace;
use crate::tokens as t;
use rules::{Mapping, Target};

/// The commands this module runs.
pub const USABLE: [&str; 1] = ["midi-map"];

fn on_id() -> Id {
    Id::unique("ripple-midimap-on")
}
fn marks_id() -> Id {
    Id::unique("ripple-midimap-marks")
}

/// A control marked as mappable this frame.
#[derive(Clone, Debug)]
pub struct Mark {
    pub id: Option<Id>,
    pub rect: Rect,
    pub target: String,
}

#[derive(Clone, Debug, Default)]
struct Marks(Vec<Mark>);

/// Whether map mode is on (views mark their controls only then).
pub fn active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(on_id())).unwrap_or(false)
}

/// Marks a control at `rect` as mappable to the target `target()` names (computed only while
/// map mode is on). `id`: its widget, so a screen reader's click on it picks it too.
pub fn mark(ui: &Ui, id: Option<Id>, rect: Rect, target: impl FnOnce() -> String) {
    let ctx = ui.ctx();
    if !active(ctx) || ctx.viewport_id() != egui::ViewportId::ROOT {
        return;
    }
    let rect = rect.intersect(ui.clip_rect());
    if !rect.is_positive() {
        return;
    }
    let target = target();
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Marks>(marks_id())
            .0
            .push(Mark { id, rect, target })
    });
}

/// [`mark`] for a widget's response.
pub fn mark_resp(ui: &Ui, r: &Response, target: impl FnOnce() -> String) {
    mark(ui, Some(r.id), r.rect, target);
}

/// The map mode's state.
#[derive(Debug, Default)]
pub struct MidiMap {
    pub on: bool,
    /// The control picked (its target).
    pub sel: Option<String>,
    /// Glides under way: target → (position now, goal).
    glides: Vec<(String, f64, f64)>,
    /// A CC mapped to a button: whether it was past half way.
    down: HashMap<String, bool>,
    /// A mapping's message → the controller's last value (takeover).
    heard: HashMap<String, f64>,
    /// The message being learnt (a knob turning sends many: one mapping).
    learning: Option<String>,
    /// Seconds since the last glide ended (the step ends at [`rules::SETTLE_S`]).
    idle: f64,
    /// A gesture's undo step is open.
    step: bool,
    /// The marks of the last frame drawn.
    pub marks: Vec<Mark>,
    /// The mapped messages last told to the bridge.
    told: Option<Vec<Mapped>>,
    /// The MIDI button's place (a press there in map mode leaves it).
    button: Option<Rect>,
    /// The mapping table's place (the overlay leaves it alone).
    table: Option<Rect>,
    /// A Min or Max being changed: (row, "min" | "max", %), committed when let go.
    editing: Option<(usize, &'static str, f64)>,
}

impl MidiMap {
    pub fn glides(&self) -> usize {
        self.glides.len()
    }
}

/// The owner of `lane` as saved: a track or a return (`RETURN_LANE + r`).
fn owner(room: &Value, lane: usize) -> Option<&Value> {
    let rl = ripple_song::lite::RETURN_LANE as usize;
    if lane >= rl {
        return room
            .get("returns")
            .and_then(Value::as_arr)
            .and_then(|r| r.get(lane - rl));
    }
    room.get("tracks")
        .and_then(Value::as_arr)?
        .iter()
        .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
}

/// The scenes as (id, name shown).
fn scenes(room: &Value) -> Vec<(String, String)> {
    let list = room
        .get("session")
        .and_then(|s| s.get("scenes"))
        .and_then(Value::as_arr);
    match list {
        Some(l) => l
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let id = s
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let name = s
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|n| !n.is_empty())
                    .map_or_else(|| format!("Scene {}", i + 1), String::from);
                (id, name)
            })
            .collect(),
        None => (1..=8)
            .map(|i| (format!("scene-{i}"), format!("Scene {i}")))
            .collect(),
    }
}

/// lite.js targetName: "2 Bass: Volume", "Master: Volume", "Transport: Play", "Launch Scene 3".
pub fn target_name(target: &str, room: &Value) -> String {
    let Some(t) = Target::parse(target) else {
        return target.to_string();
    };
    let rl = ripple_song::lite::RETURN_LANE as usize;
    let track_name = |lane: usize| {
        if lane >= rl {
            let k = (b'A' + (lane - rl).min(25) as u8) as char;
            return format!("Return {k}");
        }
        let name = owner(room, lane)
            .and_then(|o| o.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        format!("{} {name}", lane + 1).trim().to_string()
    };
    let scene_name = |id: &str| {
        scenes(room)
            .into_iter()
            .find(|(s, _)| s == id)
            .map_or_else(|| "Scene".to_string(), |(_, n)| n)
    };
    match t {
        Target::Master(k) if k == "crossfader" => "Crossfader".into(),
        Target::Master(_) => "Master: Volume".into(),
        Target::Transport(a) => format!("Transport: {}", rules::transport_name(&a)),
        Target::Scene(id) => format!("Launch {}", scene_name(&id)),
        Target::Slot { lane, scene } => {
            format!("{}: {} slot", track_name(lane), scene_name(&scene))
        }
        Target::Track { lane, key } => {
            let what = match key.as_str() {
                "mute" => "Mute".to_string(),
                "solo" => "Solo".to_string(),
                "arm" => "Arm".to_string(),
                k => crate::automation::auto_name(owner(room, lane), k),
            };
            format!("{}: {what}", track_name(lane))
        }
    }
}

fn num_obj(pairs: &[(&str, Value)]) -> Value {
    let mut o = Obj::new();
    for (k, v) in pairs {
        o.insert(*k, v.clone());
    }
    Value::Obj(o)
}

impl Workspace {
    /// The song's mappings now.
    pub fn mappings(&self) -> Vec<Mapping> {
        rules::maps_of(self.mirror.song().room())
    }

    /// Map mode on or off.
    pub fn set_map_mode(&mut self, on: bool) {
        self.midimap.on = on;
        if !on {
            self.midimap.sel = None;
        }
        self.midimap.learning = None;
        self.status = if on {
            "MIDI map mode: click a control, then move a knob or press a key on your controller (Esc: done)".into()
        } else {
            "MIDI map mode off".into()
        };
    }

    /// Picks a control (map mode), or lets it go.
    pub fn map_select(&mut self, target: Option<String>) {
        self.midimap.sel = target;
        self.midimap.learning = None;
    }

    pub(crate) fn midimap_run(&mut self, id: &str) -> Option<bool> {
        if id != "midi-map" {
            return None;
        }
        let on = !self.midimap.on;
        self.set_map_mode(on);
        Some(true)
    }

    /// One message from a controller (midimap.js handle). Whether mapping took it.
    pub fn map_message(&mut self, m: &ControlMsg) -> bool {
        let (mut number, mut value) = (m.number, m.value);
        if m.kind == ControlKind::Bend {
            number = 0;
            value = (value + 1.0) / 2.0;
        }
        if self.midimap.on {
            if let Some(sel) = self.midimap.sel.clone() {
                let learn = match m.kind {
                    ControlKind::Cc => true,
                    ControlKind::Bend => (value - 0.5).abs() > 0.05,
                    ControlKind::Note => value > 0.0,
                };
                if learn {
                    self.map_learn(&sel, m.kind, m.channel, number, m.device.as_deref());
                }
                return true;
            }
        }
        let list: Vec<Mapping> = self
            .mappings()
            .into_iter()
            .filter(|x| x.hears(m.kind, m.channel, number, m.device.as_deref()))
            .collect();
        for x in &list {
            self.map_apply(x, m.kind, value, m.device.as_deref());
        }
        !list.is_empty()
    }

    fn map_learn(
        &mut self,
        target: &str,
        kind: ControlKind,
        channel: u8,
        number: u8,
        device: Option<&str>,
    ) {
        let sig = format!("{target}|{}|{channel}|{number}|{device:?}", kind.name());
        if self.midimap.learning.as_deref() == Some(&sig) {
            return;
        }
        self.midimap.learning = Some(sig);
        let mut mapping = vec![
            ("type", Value::from(kind.name())),
            ("channel", Value::Num(channel as f64)),
            ("number", Value::Num(number as f64)),
            ("target", Value::from(target)),
        ];
        if let Some(d) = device {
            mapping.push(("device", Value::from(d)));
        }
        let cmd = num_obj(&[
            ("cmd", Value::from("addMapping")),
            ("mapping", num_obj(&mapping)),
        ]);
        match self.apply(cmd) {
            Ok(made) => {
                if let Some(m) = made.as_obj().and_then(Mapping::of_obj) {
                    let room = self.mirror.song().room().clone();
                    self.status = format!(
                        "{}{} mapped to {}",
                        rules::message_name(&m),
                        m.device
                            .as_ref()
                            .map(|d| format!(" ({d})"))
                            .unwrap_or_default(),
                        target_name(target, &room)
                    );
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn map_apply(&mut self, m: &Mapping, kind: ControlKind, value: f64, device: Option<&str>) {
        if !rules::continuous(&m.target) {
            if kind == ControlKind::Note {
                if value > 0.0 {
                    // N7f: a note launches a slot at its velocity (the slot's Velocity amount).
                    self.map_press_vel(&m.target, value);
                }
                return;
            }
            let key = format!("{}|{}|{}", m.number, m.channel, m.target);
            let was = self.midimap.down.get(&key).copied().unwrap_or(false);
            let now = value >= 0.5;
            self.midimap.down.insert(key, now);
            if now && !was {
                self.map_press(&m.target);
            }
            return;
        }
        let goal_now = |s: &Self| {
            s.midimap
                .glides
                .iter()
                .find(|g| g.0 == m.target)
                .map(|g| g.2)
                .or_else(|| s.map_get(&m.target))
        };
        if kind == ControlKind::Note {
            if value <= 0.0 {
                return;
            }
            let cur = goal_now(self).unwrap_or(m.min);
            let to = if (cur - m.max).abs() < (cur - m.min).abs() {
                m.min
            } else {
                m.max
            };
            self.map_move(&m.target, to);
            return;
        }
        let key = format!(
            "{}|{}|{}|{}|{}",
            m.kind.name(),
            m.number,
            m.channel,
            device.unwrap_or(""),
            m.target
        );
        let prev = self.midimap.heard.insert(key, value);
        let cur = goal_now(self);
        if let Some(pos) = rules::takeover_position(m, value, prev, cur) {
            self.map_move(&m.target, pos);
        }
    }

    /// Glides a continuous control to `pos`.
    fn map_move(&mut self, target: &str, pos: f64) {
        if let Some(g) = self.midimap.glides.iter_mut().find(|g| g.0 == target) {
            g.2 = pos;
        } else {
            let cur = self.map_get(target).unwrap_or(pos);
            self.midimap.glides.push((target.to_string(), cur, pos));
        }
        self.midimap.idle = 0.0;
    }

    /// Where a continuous control is, 0..1 of its travel.
    pub fn map_get(&self, target: &str) -> Option<f64> {
        let room = self.mirror.song().room();
        match Target::parse(target)? {
            Target::Master(k) => {
                let m = room.get("master");
                let n = |f: &str, d: f64| {
                    m.and_then(|m| m.get(f))
                        .and_then(Value::as_f64)
                        .unwrap_or(d)
                };
                Some(if k == "crossfader" {
                    (n("crossfader", 0.0) + 1.0) / 2.0
                } else {
                    rules::pos_of("gain", n("gain", 1.0))
                })
            }
            Target::Track { lane, key } => {
                // A track the song hasn't saved yet reads as the defaults (setTrack's rules).
                let o = owner(room, lane);
                let n = |f: &str, d: f64| {
                    ripple_song::tracks::track_field(o, lane, f)
                        .as_f64()
                        .unwrap_or(d)
                };
                let v = crate::automation::static_value(o, &key, n("gain", 1.0), n("pan", 0.0));
                if crate::automation::env::plug_of(&key).is_some() {
                    return Some(v);
                }
                Some(rules::pos_of(&key, v))
            }
            _ => None,
        }
    }

    /// Sets a continuous control at `pos` (a glide's step: the gesture's undo step stays open).
    fn map_set(&mut self, target: &str, pos: f64) {
        let Some(t) = Target::parse(target) else {
            return;
        };
        let room = self.mirror.song().room().clone();
        if !self.midimap.step {
            self.song
                .begin_step(&format!("MIDI: {}", target_name(target, &room)));
            self.midimap.step = true;
        }
        let cmd = match t {
            Target::Master(k) if k == "crossfader" => num_obj(&[
                ("cmd", Value::from("setMaster")),
                (
                    "changes",
                    num_obj(&[("crossfader", Value::Num(pos * 2.0 - 1.0))]),
                ),
            ]),
            Target::Master(_) => num_obj(&[
                ("cmd", Value::from("setMaster")),
                (
                    "changes",
                    num_obj(&[("gain", Value::Num(rules::value_of("gain", pos)))]),
                ),
            ]),
            Target::Track { lane, key } => {
                if let Some((slot, id)) = crate::automation::env::plug_of(&key) {
                    self.bridge
                        .live(&LiveTarget::Plugin { lane, slot, id }, pos);
                    return;
                }
                num_obj(&[
                    ("cmd", Value::from("setStaticValue")),
                    ("lane", Value::Num(lane as f64)),
                    ("key", Value::from(key.as_str())),
                    ("value", Value::Num(rules::value_of(&key, pos))),
                ])
            }
            _ => return,
        };
        if let Err(e) = self.apply(cmd) {
            self.status = e.to_string();
        }
    }

    /// Presses a button target (midimap.js control.press).
    pub fn map_press(&mut self, target: &str) {
        self.map_press_vel(target, 1.0);
    }

    /// Presses a button target at velocity `vel` (0..1: a note's; a slot launches at it).
    pub fn map_press_vel(&mut self, target: &str, vel: f64) {
        let Some(t) = Target::parse(target) else {
            return;
        };
        match t {
            Target::Transport(a) => {
                let playing = self.bridge.transport().playing;
                match a.as_str() {
                    "play" => {
                        if !playing {
                            self.run("play");
                        }
                    }
                    "stop" => {
                        if playing {
                            self.run("play");
                        } else {
                            self.run("home");
                        }
                    }
                    other => {
                        self.run(other);
                    }
                }
            }
            Target::Scene(id) => {
                self.with_session(|s, cx, _| s.launch_scene_of(cx, &id));
            }
            Target::Slot { lane, scene } => {
                self.with_session(|s, cx, _| s.launch_cell_vel(cx, lane, &scene, vel));
            }
            Target::Track { lane, key } if key == "arm" => {
                if lane < ripple_song::lite::RETURN_LANE as usize {
                    let on = !self.view.arrange.armed.contains(&lane);
                    if on {
                        self.view.arrange.armed.insert(lane);
                    } else {
                        self.view.arrange.armed.remove(&lane);
                    }
                    self.arm(lane, on);
                }
            }
            Target::Track { lane, key } => {
                let room = self.mirror.song().room();
                let on = matches!(
                    ripple_song::tracks::track_field(owner(room, lane), lane, &key),
                    Value::Bool(true)
                );
                let label = match (key.as_str(), on) {
                    ("mute", false) => "Mute",
                    ("mute", true) => "Unmute",
                    (_, false) => "Solo",
                    _ => "Unsolo",
                };
                let cmd = num_obj(&[
                    ("cmd", Value::from("setTrack")),
                    ("lane", Value::Num(lane as f64)),
                    ("changes", num_obj(&[(key.as_str(), Value::Bool(!on))])),
                    ("label", Value::from(label)),
                ]);
                if let Err(e) = self.apply(cmd) {
                    self.status = e.to_string();
                }
            }
            Target::Master(_) => {}
        }
    }

    /// The glides' step for this frame, and the gesture's step ended once the controller
    /// rests.
    fn map_glide(&mut self, dt: f64) {
        let dt = dt.clamp(0.001, 0.1);
        if self.midimap.glides.is_empty() {
            if self.midimap.step {
                self.midimap.idle += dt;
                if self.midimap.idle >= rules::SETTLE_S {
                    self.map_settle();
                }
            }
            return;
        }
        let list = std::mem::take(&mut self.midimap.glides);
        let mut kept = Vec::new();
        for (target, cur, goal) in list {
            let next = rules::glide(cur, goal, dt);
            self.map_set(&target, next);
            if next != goal {
                kept.push((target, next, goal));
            }
        }
        // Moves that came in meanwhile keep their goals.
        for g in std::mem::take(&mut self.midimap.glides) {
            match kept.iter_mut().find(|k| k.0 == g.0) {
                Some(k) => k.2 = g.2,
                None => kept.push(g),
            }
        }
        self.midimap.glides = kept;
        self.midimap.idle = 0.0;
    }

    /// Ends the controller's gesture now: its moves are one undo step.
    pub fn map_settle(&mut self) {
        // Glides still under way land first.
        for (target, _, goal) in std::mem::take(&mut self.midimap.glides) {
            self.map_set(&target, goal);
        }
        if self.midimap.step {
            self.song.end_step();
            self.midimap.step = false;
        }
        self.midimap.idle = 0.0;
    }

    /// The start of a frame: map mode's keys, a screen reader's clicks on marked controls,
    /// the controllers' messages, the glides, and the mapped messages told to the bridge.
    pub(crate) fn midimap_begin(&mut self, ctx: &egui::Context) {
        let on = self.midimap.on;
        ctx.data_mut(|d| {
            d.insert_temp(on_id(), on);
            d.insert_temp(marks_id(), Marks::default());
        });
        if on {
            let marks = self.midimap.marks.clone();
            let mut picked: Option<Option<String>> = None;
            let mut leave = false;
            let mut delete = false;
            let typing = ctx.text_edit_focused();
            ctx.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } if !typing => match key {
                        egui::Key::Escape => {
                            leave = true;
                            false
                        }
                        egui::Key::Delete | egui::Key::Backspace => {
                            delete = true;
                            false
                        }
                        _ => true,
                    },
                    egui::Event::AccessKitActionRequest(r)
                        if r.action == egui::accesskit::Action::Click =>
                    {
                        match marks
                            .iter()
                            .find(|m| m.id.is_some_and(|id| id.accesskit_id() == r.target_node))
                        {
                            Some(m) => {
                                picked = Some(Some(m.target.clone()));
                                false
                            }
                            None => true,
                        }
                    }
                    _ => true,
                });
            });
            if let Some(p) = picked {
                self.map_select(p);
            }
            if delete {
                if let Some(target) = self.midimap.sel.clone() {
                    let cmd = num_obj(&[
                        ("cmd", Value::from("unmapTarget")),
                        ("target", Value::from(target.as_str())),
                    ]);
                    let _ = self.apply(cmd);
                }
            }
            if leave {
                self.set_map_mode(false);
            }
        }
        for m in self.bridge.take_controls() {
            self.controller_message(&m);
        }
        let dt = ctx.input(|i| i.stable_dt) as f64;
        self.map_glide(dt);
        if !self.midimap.glides.is_empty() || self.midimap.step {
            ctx.request_repaint();
        }
        // The messages mappings take, told whenever the list changes; the grid controller's
        // pads and buttons too (the surface plays or launches them itself: surface-app.js's
        // `surfacepads`, so the input doesn't also play them on the armed tracks).
        let mut mapped: Vec<Mapped> = self
            .mappings()
            .iter()
            .map(|m| Mapped {
                kind: m.kind,
                channel: m.channel.clamp(-1, 15) as i8,
                number: m.number,
                device: m.device.clone(),
            })
            .collect();
        if let Some(dev) = self.surface.device.as_ref().filter(|_| self.surface.on) {
            for kind in [ControlKind::Note, ControlKind::Cc] {
                for number in 0..128u8 {
                    if crate::surfaces::grid::press_of(kind, number).is_some() {
                        mapped.push(Mapped {
                            kind,
                            channel: -1,
                            number,
                            device: Some(dev.clone()),
                        });
                    }
                }
            }
        }
        if self.midimap.told.as_ref() != Some(&mapped) {
            self.bridge.set_mapped(&mapped);
            self.midimap.told = Some(mapped);
        }
    }

    /// One message from a controller, offered as the page's midi-input.js offers it to
    /// `onMessage` (app.js: the grid controller first, then MIDI mapping). Whether one of them
    /// took it: then it is not recorded (and the input didn't play it: `set_mapped`).
    pub fn controller_message(&mut self, m: &ControlMsg) -> bool {
        self.surface_message(m) || self.map_message(m)
    }

    /// The transport bar's MIDI button (the page's `#midimap-btn`).
    pub(crate) fn midimap_button(&mut self, ui: &mut Ui) {
        let keys = self
            .commands
            .get("midi-map")
            .map(|c| c.keys_label())
            .unwrap_or_default();
        let on = self.midimap.on;
        let r = crate::widgets::toggle(ui, "MIDI map", "MIDI", on, t::MAP).on_hover_text(format!(
            "MIDI map mode: click a control, then move a knob or press a key on your controller ({keys})"
        ));
        self.midimap.button = Some(r.rect);
        if r.clicked() {
            self.run("midi-map");
        }
    }

    /// The end of a frame: the overlay over every mappable control and the mapping table.
    pub(crate) fn midimap_end(&mut self, ctx: &egui::Context) {
        let marks = ctx
            .data(|d| d.get_temp::<Marks>(marks_id()))
            .unwrap_or_default()
            .0;
        self.midimap.marks = marks;
        if !self.midimap.on {
            self.midimap.table = None;
            return;
        }
        let screen = ctx.content_rect();
        let room = self.mirror.song().room().clone();
        let maps = self.mappings();
        let mut by: HashMap<&str, Vec<String>> = HashMap::new();
        for m in &maps {
            by.entry(m.target.as_str())
                .or_default()
                .push(rules::message_name(m));
        }
        let sel = self.midimap.sel.clone();
        let table = self.midimap.table;
        let button = self.midimap.button;
        let marks = self.midimap.marks.clone();
        let area = egui::Area::new(Id::unique("ripple-midimap-overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                resp.widget_info(|| {
                    WidgetInfo::labeled(Role::Pane, true, "MIDI map mode: the mappable controls")
                });
                let p = ui.painter_at(rect);
                for m in &marks {
                    let mapped = by.get(m.target.as_str());
                    let is_sel = sel.as_deref() == Some(m.target.as_str());
                    let fill = if is_sel {
                        t::MAP_SELECTED
                    } else if mapped.is_some() {
                        t::MAP_MAPPED
                    } else {
                        t::MAP_FILL
                    };
                    let stroke = if is_sel {
                        Stroke::new(2.0, Color32::WHITE)
                    } else {
                        Stroke::new(1.0, t::MAP_OUTLINE)
                    };
                    p.rect(
                        m.rect.expand(1.0),
                        CornerRadius::same(3),
                        fill,
                        stroke,
                        StrokeKind::Outside,
                    );
                    if let Some(names) = mapped {
                        let text = names.join(", ");
                        let g =
                            p.layout_no_wrap(text, egui::FontId::proportional(9.0), Color32::WHITE);
                        let at = Pos2::new(m.rect.center().x, m.rect.min.y - 2.0);
                        let r =
                            Align2::CENTER_BOTTOM.anchor_size(at, g.size() + Vec2::new(8.0, 2.0));
                        p.rect_filled(r, CornerRadius::same(3), t::MAP);
                        p.galley(r.min + Vec2::new(4.0, 1.0), g, Color32::WHITE);
                    }
                }
                resp
            });
        // Above every other foreground area (the loop popover, menus): it takes the pointer.
        ctx.move_to_top(area.response.layer_id);
        let resp = area.inner;
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                if button.is_some_and(|b| b.contains(pos)) {
                    self.set_map_mode(false);
                } else if !table.is_some_and(|t| t.contains(pos)) {
                    // The smallest control under the pointer (a knob on its strip).
                    let hit = self
                        .midimap
                        .marks
                        .iter()
                        .filter(|m| m.rect.expand(1.0).contains(pos))
                        .min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
                        .map(|m| m.target.clone());
                    self.map_select(hit);
                }
            }
        }
        self.mapping_table(ctx, &room, &maps);
    }

    /// The mapping table (midimap.js render), top right.
    fn mapping_table(&mut self, ctx: &egui::Context, room: &Value, maps: &[Mapping]) {
        let screen = ctx.content_rect();
        let mut acts: Vec<Value> = Vec::new();
        let mut pick: Option<String> = None;
        let mut done = false;
        let sel = self.midimap.sel.clone();
        let mut editing = self.midimap.editing;
        let hint = match &sel {
            Some(s) => format!("Move a knob or press a key to map {}", target_name(s, room)),
            None => "Click a control, then move a knob or press a key on your controller".into(),
        };
        let shown = egui::Area::new(Id::unique("ripple-midimap-table"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::RIGHT_TOP, [-12.0, t::BAR_H + 8.0])
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(t::PANEL)
                    .stroke(Stroke::new(1.0, t::MAP))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(440.0);
                        ui.set_max_height(screen.height() * 0.5);
                        ui.horizontal(|ui| {
                            let h = ui.label(
                                egui::RichText::new("MIDI Mappings").strong().color(t::MAP),
                            );
                            h.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, "MIDI Mappings"));
                            let r = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&hint).font(t::small()).color(t::MUTED),
                                )
                                .truncate(),
                            );
                            r.widget_info(|| {
                                let mut i = WidgetInfo::labeled(Role::Status, true, "MIDI map hint");
                                i.current_text_value = Some(hint.clone());
                                i
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if crate::widgets::button(ui, "Done", "Done", true)
                                    .on_hover_text("Leave MIDI map mode (Esc)")
                                    .clicked()
                                {
                                    done = true;
                                }
                            });
                        });
                        ui.separator();
                        if maps.is_empty() {
                            ui.label(egui::RichText::new("No mappings yet.").color(t::QUIET));
                            return;
                        }
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            egui::Grid::new("ripple-midimap-rows")
                                .num_columns(6)
                                .spacing([6.0, 4.0])
                                .show(ui, |ui| {
                                    for h in ["MESSAGE", "CONTROL", "MIN", "MAX", "TAKEOVER", ""] {
                                        ui.label(egui::RichText::new(h).size(10.0).color(t::QUIET));
                                    }
                                    ui.end_row();
                                    for (i, m) in maps.iter().enumerate() {
                                        let name = target_name(&m.target, room);
                                        let row_sel = sel.as_deref() == Some(m.target.as_str());
                                        let msg = rules::message_name(m);
                                        let mut r = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&msg)
                                                    .monospace()
                                                    .color(if row_sel { t::MAP } else { t::TEXT }),
                                            )
                                            .sense(Sense::click()),
                                        );
                                        if let Some(d) = &m.device {
                                            r = r.on_hover_text(d);
                                        }
                                        let n = ui.add(
                                            egui::Label::new(egui::RichText::new(&name).color(t::TEXT))
                                                .truncate()
                                                .sense(Sense::click()),
                                        );
                                        n.widget_info(|| {
                                            let mut w = WidgetInfo::labeled(Role::Button, true, format!("Mapping {}", i + 1));
                                            w.current_text_value = Some(format!("{msg} \u{2192} {name}"));
                                            w.selected = Some(row_sel);
                                            w
                                        });
                                        if r.clicked() || n.clicked() {
                                            pick = Some(m.target.clone());
                                        }
                                        let cont = rules::continuous(&m.target);
                                        let target = Target::parse(&m.target);
                                        for (k, v) in [("min", m.min), ("max", m.max)] {
                                            if !cont {
                                                ui.label(egui::RichText::new("\u{2014}").color(t::QUIET));
                                                continue;
                                            }
                                            ui.vertical(|ui| {
                                                let mut pct = match editing {
                                                    Some((ei, ek, val)) if ei == i && ek == k => val,
                                                    _ => (v * 100.0).round(),
                                                };
                                                let label = format!("Mapping {} {}", i + 1, if k == "min" { "Min" } else { "Max" });
                                                let d = ui.add(
                                                    egui::DragValue::new(&mut pct)
                                                        .range(0.0..=100.0)
                                                        .speed(0.5)
                                                        .suffix("%"),
                                                );
                                                d.widget_info(|| {
                                                    let mut w = WidgetInfo::labeled(Role::SpinButton, true, &label);
                                                    w.value = Some(pct);
                                                    w
                                                });
                                                if d.changed() {
                                                    editing = Some((i, k, pct));
                                                }
                                                // Committed when let go (a drag ends, the typing ends): one step.
                                                let ends = d.drag_stopped()
                                                    || d.lost_focus()
                                                    || (d.changed() && !d.dragged() && !d.has_focus());
                                                if ends {
                                                    if let Some((ei, ek, val)) = editing {
                                                        if ei == i && ek == k {
                                                            editing = None;
                                                            if (val / 100.0 - v).abs() > 1e-9 {
                                                                acts.push(num_obj(&[
                                                                    ("cmd", Value::from("updateMapping")),
                                                                    ("index", Value::Num(i as f64)),
                                                                    ("changes", num_obj(&[(k, Value::Num(val.clamp(0.0, 100.0) / 100.0))])),
                                                                    ("label", Value::from("MIDI map range")),
                                                                ]));
                                                            }
                                                        }
                                                    }
                                                }
                                                if let Some(t) = &target {
                                                    ui.label(egui::RichText::new(rules::text_of(t, v)).size(9.0).color(t::MUTED));
                                                }
                                            });
                                        }
                                        ui.horizontal(|ui| {
                                            if cont && m.kind != ControlKind::Note {
                                                if !m.relative() {
                                                    let label = format!("Mapping {} takeover", i + 1);
                                                    let text = rules::option_name(&rules::TAKEOVERS, &m.takeover);
                                                    if crate::widgets::button(ui, &label, text, true)
                                                        .on_hover_text("Takeover: what a knob that doesn't match the control does (click: the next)")
                                                        .clicked()
                                                    {
                                                        let next = rules::next_option(&rules::TAKEOVERS, &m.takeover);
                                                        acts.push(num_obj(&[
                                                            ("cmd", Value::from("updateMapping")),
                                                            ("index", Value::Num(i as f64)),
                                                            ("changes", num_obj(&[("takeover", Value::from(next))])),
                                                            ("label", Value::from("MIDI map mode")),
                                                        ]));
                                                    }
                                                }
                                                if m.kind == ControlKind::Cc {
                                                    let label = format!("Mapping {} encoder", i + 1);
                                                    let text = rules::option_name(&rules::ENCODERS, &m.encoder);
                                                    if crate::widgets::button(ui, &label, text, true)
                                                        .on_hover_text("Absolute knob or fader, or a relative encoder (click: the next)")
                                                        .clicked()
                                                    {
                                                        let next = rules::next_option(&rules::ENCODERS, &m.encoder);
                                                        acts.push(num_obj(&[
                                                            ("cmd", Value::from("updateMapping")),
                                                            ("index", Value::Num(i as f64)),
                                                            ("changes", num_obj(&[("encoder", Value::from(next))])),
                                                            ("label", Value::from("MIDI map mode")),
                                                        ]));
                                                    }
                                                }
                                            } else {
                                                ui.label(egui::RichText::new("\u{2014}").color(t::QUIET));
                                            }
                                        });
                                        let label = format!("Remove mapping {}", i + 1);
                                        if crate::widgets::button(ui, &label, "\u{00d7}", true)
                                            .on_hover_text("Remove this mapping")
                                            .clicked()
                                        {
                                            acts.push(num_obj(&[
                                                ("cmd", Value::from("updateMapping")),
                                                ("index", Value::Num(i as f64)),
                                                ("changes", Value::Null),
                                                ("label", Value::from("Remove MIDI mapping")),
                                            ]));
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    });
            });
        self.midimap.table = Some(shown.response.rect);
        self.midimap.editing = editing;
        for a in acts {
            if let Err(e) = self.apply(a) {
                self.status = e.to_string();
            }
        }
        if let Some(p) = pick {
            self.map_select(Some(p));
        }
        if done {
            self.set_map_mode(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    #[test]
    fn targets_are_named_as_the_page_names_them() {
        let room = parse(
            r#"{"tracks":[{"lane":1,"name":"Bass","gain":1,"devices":[]}],"session":{"scenes":[{"id":"s1","name":""},{"id":"s2","name":"Drop"}]}}"#,
        )
        .unwrap();
        assert_eq!(target_name("track:1:gain", &room), "2 Bass: Volume");
        assert_eq!(target_name("track:1:mute", &room), "2 Bass: Mute");
        assert_eq!(target_name("track:4096:pan", &room), "Return A: Pan");
        assert_eq!(target_name("master:gain", &room), "Master: Volume");
        assert_eq!(target_name("master:crossfader", &room), "Crossfader");
        assert_eq!(target_name("transport:play", &room), "Transport: Play");
        assert_eq!(target_name("scene:s2", &room), "Launch Drop");
        assert_eq!(target_name("scene:s1", &room), "Launch Scene 1");
        assert_eq!(target_name("slot:1:s2", &room), "2 Bass: Drop slot");
    }
}
