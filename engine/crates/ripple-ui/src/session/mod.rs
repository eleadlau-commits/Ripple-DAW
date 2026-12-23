//! The Session View (N4): Live's clip-launch grid, as the page's (`app/web/lite/session.js`).
//!
//! Tab switches between the Arrangement and the Session View: the grid takes the arrangement's
//! place (the device panel stays under it). Ctrl+Shift+F splits it instead (the grid above the
//! arrangement, to drag clips from the timeline into slots) and back; the choice is remembered.
//! Columns are the tracks in arrangement order (a folded group's tracks left out; a group's
//! slots launch its tracks'), then the return tracks (their slots hold envelope clips); rows
//! are scenes, with a scene launch column at the right and a stop button under each column.
//!
//! - `clock.rs`: launch quantisation on the tempo map, where a launch lands, loop phases, a
//!   scene's follow action, bars.beats.sixteenths;
//! - `model.rs`: the columns, scenes and slots read from the mirror (once per version);
//! - `state.rs`: what each track plays and what waits, from the engine's clock (follow
//!   actions and Repeat run there) and the requests sent;
//! - `grid.rs`: drawing and the pointer; `props.rs`: the clip and scene properties.
//!
//! A slot's ▶ launches on press, by its launch mode (Trigger; Gate plays while held; Toggle
//! stops it if it plays; Repeat launches it again on each line while held), on its
//! quantisation (its own or the global one) while the transport rolls, at once when stopped
//! (which starts it). Legato carries on from where the clip it takes over has got to. A
//! scene's ▶ launches every slot in its row (empty slots stop their track); a scene with a
//! tempo or meter sets the song's as it lands, and its follow action launches another scene.
//! Shift+F9 records what the session plays into the arrangement.
//!
//! Every edit is a ripple-song command (`session.rs`, `cmd/rec.rs`): `addScene`,
//! `renameScene`, `deleteScene`, `duplicateScene`, `setSceneTempo`, `setSceneFollow`,
//! `setSessionQuant`, `copySlot` (moves too), `clearSlot`, `updateSlot`, `newSlot`,
//! `clipToSlot`, `slotToArrangement`, and `setTempo` for a scene's tempo, each one undo step.
//! What plays is the engine's (ripple-bridge `launch_slot_from`, `stop_slot`, `repeat_slot`,
//! `back_to_arrangement`, `slot_state`).

pub mod bench;
pub mod clock;
mod grid;
pub mod model;
mod props;
pub mod reclen;
pub mod state;
pub mod takes;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::Vec2;
use ripple_song::json::{Obj, Value};

use crate::app::View;
use crate::arrange::menus::{LoopState, Menu};
use crate::arrange::select::Pick;
use crate::arrange::Action;
use crate::bridge::{Bridge, Transport, RATE};
use crate::mirror::Mirror;
use crate::prefs::Prefs;
use clock::Dice;
use model::Model;
use state::{Arranger, Change, Play, Queued};

/// The commands the Session View runs (the Workspace adds them to its usable ones).
pub const USABLE: [&str; 7] = [
    "session",
    "session-full",
    "stop-all",
    "back-to-arrangement",
    "launch-scene",
    "insert-scene",
    "record-session",
];

/// This computer remembers whether the Session View opens split (session.js SPLIT_KEY).
const PREF_SPLIT: &str = "session-split";

/// What a scene's follow action is asked for this far ahead of its time (session.js
/// FOLLOW_LEAD), so it lands exactly.
const FOLLOW_LEAD: f64 = 0.3 * RATE;

/// The selected cell: a track's slot, or a scene (the scene column).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sel {
    pub lane: usize,
    pub scene: usize,
    /// The scene column (not a slot).
    pub scene_col: bool,
}

/// Who holds a Gate or Repeat launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Who {
    Pointer,
    Key,
}

#[derive(Clone, Debug)]
struct Held {
    lanes: Vec<usize>,
    scene: String,
    repeat: bool,
}

/// A launch (or a stop: `scene` None) asked for.
#[derive(Clone, Debug)]
struct Req {
    lane: usize,
    scene: Option<String>,
    /// The quantisation (else the slot's, or the global one).
    quant: Option<String>,
    /// A frame chosen already (a scene's follow action).
    at: Option<u64>,
    /// The launch's velocity (0..1; a controller's note or pad, N7f): the slot's Velocity
    /// amount turns its level down by it.
    vel: f64,
}

impl Req {
    fn new(lane: usize, scene: Option<String>) -> Req {
        Req {
            lane,
            scene,
            quant: None,
            at: None,
            vel: 1.0,
        }
    }
}

/// A name being typed in the grid.
#[derive(Clone, Debug, PartialEq)]
enum Editing {
    Scene {
        index: usize,
        text: String,
    },
    Clip {
        lane: usize,
        scene: usize,
        text: String,
    },
}

/// A slot dragged to another (or an arrangement clip over the grid).
#[derive(Clone, Debug, PartialEq)]
struct SlotDrag {
    lane: usize,
    scene: usize,
    moved: bool,
}

/// What a menu acts on.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Slot(usize, usize),
    Scene(usize),
    /// The global launch quantisation.
    Quant,
    /// The record length (N7f).
    RecLen,
    /// A menu of the properties (its field's key).
    Field(&'static str),
}

/// The Session View's state (none of it saved with the song).
pub struct Session {
    /// The grid shows.
    pub open: bool,
    /// The grid has the window to itself (else it is split above the arrangement).
    pub full: bool,
    /// The grid has the keyboard (a press in it; a press elsewhere takes it back).
    pub focused: bool,
    pub sel: Sel,
    pub play: Play,
    model: Option<Arc<Model>>,
    held: HashMap<Who, Held>,
    /// Lanes whose Gate was let go before their clip started.
    release_after: HashSet<usize>,
    /// Recording the session into the arrangement.
    arr: Option<Arranger>,
    /// A launched scene's tempo, waiting for its frame: (frame, setTempo's changes).
    scene_tempo: Option<(f64, Obj)>,
    /// A scene's follow action waiting for its time: (scene id, frame).
    scene_follow: Option<(String, f64)>,
    clipboard: Option<(usize, String)>,
    /// The grid's scroll (points).
    pub scroll: Vec2,
    drag: Option<SlotDrag>,
    menu: Option<(Menu, Target)>,
    editing: Option<Editing>,
    focus_edit: bool,
    /// The properties' field being typed in: (its key, its text).
    field: Option<(String, String)>,
    was_playing: bool,
    dice: Dice,
    /// The slot under the pointer while something is dragged over the grid.
    hot: Option<(usize, usize)>,
    /// The grid's rect last drawn (an arrangement clip dropped there goes into a slot).
    rect: egui::Rect,
    /// The slots' geometry last drawn (a browser row let go there loads into a slot).
    geo: Option<grid::Geo>,
    /// A browser row is being dragged (the slot under the pointer lights up).
    pub browser_drag: bool,
    /// Slot recording's length and Takes switch (N7f).
    pub rec: reclen::RecLen,
    /// Where the selected slot's take lanes go, last drawn (N7f: the Workspace draws them).
    pub takes_rect: Option<egui::Rect>,
    /// The take lanes' own state (N7f).
    pub slot_takes: takes::SlotTakes,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            open: false,
            full: true,
            focused: false,
            sel: Sel::default(),
            play: Play::default(),
            model: None,
            held: HashMap::new(),
            release_after: HashSet::new(),
            arr: None,
            scene_tempo: None,
            scene_follow: None,
            clipboard: None,
            scroll: Vec2::ZERO,
            drag: None,
            menu: None,
            editing: None,
            focus_edit: false,
            field: None,
            was_playing: false,
            dice: Dice::default(),
            hot: None,
            rect: egui::Rect::NOTHING,
            geo: None,
            browser_drag: false,
            rec: reclen::RecLen::default(),
            takes_rect: None,
            slot_takes: takes::SlotTakes::default(),
        }
    }
}

/// What the Session View works with in a frame.
pub struct Cx<'a> {
    pub view: &'a mut View,
    pub mirror: &'a mut Mirror,
    pub bridge: &'a mut dyn Bridge,
    pub tr: Transport,
    pub out: Vec<Action>,
}

impl Cx<'_> {
    fn apply(&mut self, label: &str, mut cmd: Obj) {
        cmd.insert("label", label);
        self.out.push(Action::Apply(Value::Obj(cmd)));
    }
    fn status(&mut self, s: impl Into<String>) {
        self.out.push(Action::Status(s.into()));
    }
    fn loop_frames(&self) -> Option<(f64, f64)> {
        let l = LoopState::of_room(self.mirror.song().room());
        l.on.then(|| ((l.start * RATE).round(), (l.end * RATE).round()))
    }
}

/// `{k: v, ...}`.
fn obj(fields: &[(&str, Value)]) -> Obj {
    let mut o = Obj::new();
    for (k, v) in fields {
        o.insert(*k, v.clone());
    }
    o
}

fn lane_v(lane: usize) -> Value {
    Value::Num(lane as f64)
}

impl Session {
    /// Forgets the song's state (another song opened).
    pub fn forget(&mut self) {
        let open = self.open;
        let full = self.full;
        let rec = self.rec;
        *self = Session::default();
        self.open = open;
        self.full = full;
        self.rec = rec;
    }

    /// The grid's model of the song (read again when the mirror moved on).
    pub fn model(&mut self, mirror: &mut Mirror) -> Arc<Model> {
        if self
            .model
            .as_ref()
            .is_none_or(|m| m.version != mirror.version)
        {
            self.model = Some(Arc::new(Model::of(mirror)));
        }
        self.model.clone().expect("made")
    }

    /// Whether a point is on the grid last drawn.
    pub fn covers(&self, p: egui::Pos2) -> bool {
        self.open && self.rect.contains(p)
    }

    /// The slot under a point of the grid last drawn: (lane, scene id), where a browser row
    /// let go there loads (the page's slot drop target).
    pub fn slot_at(&self, p: egui::Pos2) -> Option<(usize, String)> {
        if !self.covers(p) {
            return None;
        }
        let (g, m) = (self.geo?, self.model.as_ref()?);
        let (c, r) = g.at(p)?;
        Some((m.cols.get(c)?.lane, m.scenes.get(r)?.id.clone()))
    }

    /// The selected slot, (lane, scene id), while the grid shows: where Enter loads a sample
    /// or a clip from the browser (the page's sessionSlot).
    pub fn selected_slot(&self) -> Option<(usize, String)> {
        if !self.open || self.sel.scene_col {
            return None;
        }
        let m = self.model.as_ref()?;
        Some((self.sel.lane, m.scenes.get(self.sel.scene)?.id.clone()))
    }

    /// A browser row went into slot (`lane`, scene id `scene`): it is selected and the grid
    /// has the keyboard.
    pub fn loaded_into(&mut self, cx: &mut Cx<'_>, lane: usize, scene: &str) {
        let m = self.model(cx.mirror);
        if let Some(i) = m.scenes.iter().position(|s| s.id == scene) {
            self.select(cx, &m, lane, i, false);
            self.focused = true;
        }
    }

    /// Opens or closes the grid (Tab): full or split as this computer last had it.
    pub fn toggle(&mut self, prefs: &Prefs) {
        self.open = !self.open;
        if self.open {
            self.full = !prefs.flag(PREF_SPLIT).unwrap_or(false);
        }
        self.focused = self.open;
        self.menu = None;
        self.editing = None;
    }

    /// The grid alone, or split above the arrangement (Ctrl+Shift+F), remembered.
    pub fn set_full(&mut self, full: bool, prefs: &mut Prefs) {
        if !self.open {
            self.open = true;
            self.focused = true;
        }
        self.full = full;
        prefs.set(PREF_SPLIT, (!full).then_some(Value::Bool(true)));
    }

    /// Whether a name or field is being typed.
    pub fn typing(&self) -> bool {
        self.editing.is_some() || self.field.is_some()
    }

    /// Recording the session into the arrangement (Shift+F9).
    pub fn arrangement_recording(&self) -> bool {
        self.arr.is_some()
    }

    // ---- Launching ----

    /// How many tracks play a clip of the grid.
    pub fn playing_count(&self) -> usize {
        self.play.playing_count()
    }

    /// Launches these (track, scene) slots together, as one scene would (the frame gate).
    pub fn launch_cells(&mut self, cx: &mut Cx<'_>, cells: &[(usize, usize)]) {
        let m = self.model(cx.mirror);
        let list = cells
            .iter()
            .filter_map(|(lane, row)| {
                let id = m.scenes.get(*row)?.id.clone();
                Some(Req::new(*lane, Some(id)))
            })
            .collect();
        self.launch(cx, &m, list);
    }

    /// Launches the scene with id `id` (a mapped controller, a grid controller's scene button).
    pub fn launch_scene_of(&mut self, cx: &mut Cx<'_>, id: &str) {
        let m = self.model(cx.mirror);
        if let Some(i) = m.scene_index(id) {
            self.launch_scene(cx, &m, i, None);
        }
    }

    /// Launches the slot of track `lane` in the scene with id `scene` (an empty one stops its
    /// track), as a click on it does (a mapped controller, a grid controller's pad).
    pub fn launch_cell_of(&mut self, cx: &mut Cx<'_>, lane: usize, scene: &str) {
        self.launch_cell_vel(cx, lane, scene, 1.0);
    }

    /// As [`Session::launch_cell_of`], at velocity `vel` (0..1: a controller's note or pad;
    /// session.js launchSlot's `vel`). A group's slot launches its tracks' at it.
    pub fn launch_cell_vel(&mut self, cx: &mut Cx<'_>, lane: usize, scene: &str, vel: f64) {
        let m = self.model(cx.mirror);
        if m.scene_index(scene).is_none() {
            return;
        }
        let reqs = m
            .lanes_of(lane)
            .into_iter()
            .map(|l| {
                let mut r = Req::new(l, Some(scene.to_string()));
                r.vel = vel.clamp(0.0, 1.0);
                r
            })
            .collect();
        self.launch(cx, &m, reqs);
    }

    /// session.js launch: launches (or stops) a set of lanes together.
    fn launch(&mut self, cx: &mut Cx<'_>, m: &Model, list: Vec<Req>) {
        let playing = cx.tr.playing;
        let pos = cx.tr.position;
        let lp = cx.loop_frames();
        let mut started = false;
        for r in list {
            let lane = r.lane;
            let idx = r.scene.as_deref().and_then(|s| m.scene_index(s));
            let slot = idx.and_then(|i| m.slot(lane, i));
            // A clip that doesn't fit its track (MIDI on an audio track) is left out.
            let fits = slot.is_none_or(|s| {
                let c = m
                    .col(lane)
                    .cloned()
                    .unwrap_or_else(|| track_col(cx.mirror, lane));
                Model::fits(&c, s.kind)
            });
            if !fits {
                continue;
            }
            let quant = r.quant.clone().unwrap_or_else(|| match slot {
                Some(s) => s.quant_or(&m.quant).to_string(),
                None => m.quant.clone(),
            });
            let at =
                r.at.unwrap_or_else(|| clock::launch_at(pos, playing, &quant, &m.meter, lp));
            match (slot, idx) {
                (Some(s), Some(row)) => {
                    let scene = r.scene.clone().unwrap_or_default();
                    let now = self.play.get(lane).and_then(|x| x.playing.clone());
                    let base = (s.legato && playing)
                        .then_some(now.as_ref())
                        .flatten()
                        .filter(|p| p.base < at as f64)
                        .map(|p| p.base);
                    // session.js clipFor: a launch's velocity scales the level by the slot's
                    // Velocity amount (a clip of its own then; else the engine's table).
                    let k = launch_gain(s.velocity, r.vel);
                    if (k - 1.0).abs() > 1e-9 {
                        cx.bridge.launch_slot_as(
                            cx.mirror.song(),
                            lane,
                            row,
                            at,
                            base.map(|b| b as u64),
                            k,
                            None,
                        );
                    } else {
                        cx.bridge
                            .launch_slot_from(lane, row, at, base.map(|b| b as u64));
                    }
                    self.play.sent(lane);
                    let len = loop_frames(m, s.beats, at as f64);
                    self.play.request(
                        lane,
                        Queued {
                            scene: Some(scene),
                            at: at as f64,
                            len,
                            base,
                            auto: false,
                        },
                    );
                    started = true;
                }
                _ => {
                    // A stop: a track that plays nothing while stopped just leaves the
                    // arrangement.
                    let plays = self.play.get(lane).is_some_and(|x| x.playing.is_some());
                    if !playing && !plays {
                        self.play.leave(lane);
                        cx.bridge.stop_slot(lane, 0);
                        self.play.sent(lane);
                        continue;
                    }
                    cx.bridge.stop_slot(lane, at);
                    self.play.sent(lane);
                    self.play.request(
                        lane,
                        Queued {
                            scene: None,
                            at: at as f64,
                            len: 0.0,
                            base: None,
                            auto: false,
                        },
                    );
                }
            }
        }
        if !playing && started {
            cx.bridge.play();
        }
        if !playing {
            let changes = self.play.tick(pos);
            self.changed(cx, m, changes);
        }
    }

    /// session.js playInSlot: slot (lane, scene id) plays from the next line of the global
    /// quantisation as it is, or its take `take` in its place (an audition); a slot already
    /// playing there carries on from where its loop has got to (its takes are as long as each
    /// other), so switching takes keeps the place.
    pub fn play_in_slot(&mut self, cx: &mut Cx<'_>, lane: usize, scene: &str, take: Option<&str>) {
        let m = self.model(cx.mirror);
        let Some(row) = m.scene_index(scene) else {
            return;
        };
        let Some(slot) = m.slot(lane, row) else {
            return;
        };
        let playing = cx.tr.playing;
        let at = clock::launch_at(
            cx.tr.position,
            playing,
            &m.quant,
            &m.meter,
            cx.loop_frames(),
        );
        let base = self
            .play
            .get(lane)
            .and_then(|x| x.playing.as_ref())
            .filter(|p| playing && p.scene == scene && p.base < at as f64)
            .map(|p| p.base);
        let origin = base.map(|b| b as u64);
        match take {
            Some(t) => {
                cx.bridge
                    .launch_slot_as(cx.mirror.song(), lane, row, at, origin, 1.0, Some(t))
            }
            None => cx.bridge.launch_slot_from(lane, row, at, origin),
        }
        self.play.sent(lane);
        let len = loop_frames(&m, slot.beats, at as f64);
        self.play.request(
            lane,
            Queued {
                scene: Some(scene.to_string()),
                at: at as f64,
                len,
                base,
                auto: false,
            },
        );
        if !playing {
            cx.bridge.play();
            let changes = self.play.tick(cx.tr.position);
            self.changed(cx, &m, changes);
        }
    }

    /// The lanes a slot of `lane` launches (a group's tracks).
    fn launch_slot(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize, scene: &str) {
        let list = m
            .lanes_of(lane)
            .into_iter()
            .map(|l| Req::new(l, Some(scene.to_string())))
            .collect();
        self.launch(cx, m, list);
    }

    /// Stops a track (a group's tracks) at the global quantisation.
    fn stop_track(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize) {
        let list = m
            .lanes_of(lane)
            .into_iter()
            .map(|l| Req::new(l, None))
            .collect();
        self.launch(cx, m, list);
    }

    /// Stops a track at the quantisation of the slot it plays (Gate and Repeat let go).
    fn stop_lane(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize, scene: &str) {
        let quant = m
            .scene_index(scene)
            .and_then(|i| m.slot(lane, i))
            .map_or(m.quant.clone(), |s| s.quant_or(&m.quant).to_string());
        let mut r = Req::new(lane, None);
        r.quant = Some(quant);
        self.launch(cx, m, vec![r]);
    }

    /// session.js press: a slot's ▶ pressed, by its launch mode. An empty slot stops its
    /// track.
    fn press(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize, scene: usize, who: Who) {
        let Some(sc) = m.scenes.get(scene) else {
            return;
        };
        let id = sc.id.clone();
        let lanes = m.lanes_of(lane);
        let slots: Vec<&model::Slot> = lanes.iter().filter_map(|l| m.slot(*l, scene)).collect();
        let Some(first) = slots.first() else {
            // An armed track's empty slot records (Live's slot record button).
            if cx.view.arrange.armed.contains(&lane) && lanes == [lane] {
                cx.out.push(Action::RecordSlot(lane, scene));
                return;
            }
            self.stop_track(cx, m, lane);
            return;
        };
        let mode = first.mode.clone();
        let live = lanes
            .iter()
            .any(|l| self.play.playing(*l, &id) || self.play.queued(*l, &id));
        if mode == "toggle" && live {
            let list = lanes
                .iter()
                .map(|l| {
                    let mut r = Req::new(*l, None);
                    r.quant = Some(
                        m.slot(*l, scene)
                            .map_or(m.quant.clone(), |s| s.quant_or(&m.quant).to_string()),
                    );
                    r
                })
                .collect();
            self.launch(cx, m, list);
            return;
        }
        if mode == "gate" || mode == "repeat" {
            self.held.insert(
                who,
                Held {
                    lanes: lanes.clone(),
                    scene: id.clone(),
                    repeat: mode == "repeat",
                },
            );
        }
        if mode == "repeat" {
            for l in &lanes {
                let q = m
                    .slot(*l, scene)
                    .map_or(m.quant.as_str(), |s| s.quant_or(&m.quant));
                cx.bridge
                    .repeat_slot(*l, Some(scene), clock::repeat_quant(q, m.bar()));
            }
        }
        self.launch_slot(cx, m, lane, &id);
    }

    /// session.js release: a held Gate or Repeat let go: its clips stop on their quantisation
    /// (one not started yet stops on the line after it starts).
    fn release(&mut self, cx: &mut Cx<'_>, m: &Model, who: Who) {
        let Some(h) = self.held.remove(&who) else {
            return;
        };
        for l in &h.lanes {
            if h.repeat {
                cx.bridge.repeat_slot(*l, None, [0.0, 0.0]);
            }
            if self.play.queued(*l, &h.scene) {
                self.release_after.insert(*l);
            } else if self.play.playing(*l, &h.scene) {
                self.stop_lane(cx, m, *l, &h.scene);
            }
        }
    }

    fn release_repeats(&mut self, cx: &mut Cx<'_>) {
        for h in self.held.values() {
            if h.repeat {
                for l in &h.lanes {
                    cx.bridge.repeat_slot(*l, None, [0.0, 0.0]);
                }
            }
        }
        self.held.clear();
    }

    /// session.js launchScene: every track follows the scene (empty slots stop their track;
    /// a track with nothing to stop is left as it is). A scene with a tempo or meter sets the
    /// song's as it lands; its follow action is set to come due.
    fn launch_scene(&mut self, cx: &mut Cx<'_>, m: &Model, scene: usize, at: Option<u64>) {
        let Some(sc) = m.scenes.get(scene).cloned() else {
            return;
        };
        let playing = cx.tr.playing;
        let pos = cx.tr.position;
        let lands = at.map_or_else(
            || clock::launch_at(pos, playing, &m.quant, &m.meter, cx.loop_frames()) as f64,
            |a| a as f64,
        );
        // Its follow action, counted in the scene's tempo from where it lands.
        self.scene_follow = sc.follow.on.then(|| {
            let beat = m.meter.map.beat_at(lands / RATE);
            let spb = 60.0 / sc.bpm.unwrap_or(m.bpm);
            let t0 = m.meter.map.time_at(beat);
            (sc.id.clone(), ((t0 + sc.follow.time * spb) * RATE).round())
        });
        // The tempo and meter.
        let mut changes = Obj::new();
        if let Some(b) = sc.bpm.filter(|b| (*b - m.bpm).abs() > 1e-9) {
            changes.insert("bpm", b);
        }
        if let Some(b) = sc.beats {
            if b != m.beats || sc.unit != m.unit {
                changes.insert("beats", b);
                changes.insert("unit", sc.unit);
            }
        }
        if !changes.is_empty() {
            if playing {
                self.scene_tempo = Some((lands, changes));
            } else {
                cx.apply(
                    "Scene tempo",
                    obj(&[("cmd", "setTempo".into()), ("changes", Value::Obj(changes))]),
                );
            }
        }
        let busy = arrangement_lanes(cx);
        let list: Vec<Req> = m
            .players()
            .into_iter()
            .filter(|l| {
                m.slot(*l, scene).is_some() || busy.contains(l) || self.play.get(*l).is_some()
            })
            .map(|l| {
                let mut r = Req::new(l, m.slot(l, scene).map(|_| sc.id.clone()));
                r.at = at;
                if at.is_none() && playing {
                    r.quant = Some(m.quant.clone());
                }
                r
            })
            .collect();
        self.launch(cx, m, list);
    }

    fn stop_all_clips(&mut self, cx: &mut Cx<'_>, m: &Model) {
        let list: Vec<Req> = self
            .play
            .busy()
            .into_iter()
            .map(|l| Req::new(l, None))
            .collect();
        if !list.is_empty() {
            self.launch(cx, m, list);
        }
    }

    /// Back to Arrangement: every track plays the arrangement again.
    fn back_to_arrangement(&mut self, cx: &mut Cx<'_>) {
        self.release_repeats(cx);
        self.release_after.clear();
        if let Some(a) = self.arr.as_mut() {
            a.close_all(cx.tr.position.round());
        }
        cx.bridge.back_to_arrangement();
        self.play.clear();
        self.scene_follow = None;
    }

    /// A lane's clip started or stopped: written down while recording into the arrangement; a
    /// Gate let go early stops its clip now it has started.
    fn changed(&mut self, cx: &mut Cx<'_>, m: &Model, changes: Vec<(usize, Change)>) {
        for (lane, ch) in changes {
            match ch {
                Change::Started { scene, base, at } => {
                    if let Some(a) = self.arr.as_mut() {
                        a.play(lane, Some((scene.clone(), base)), at);
                    }
                    if self.release_after.remove(&lane) {
                        self.stop_lane(cx, m, lane, &scene);
                    }
                }
                Change::Stopped { at } => {
                    if let Some(a) = self.arr.as_mut() {
                        a.play(lane, None, at);
                    }
                }
            }
        }
    }

    // ---- Recording the session into the arrangement (Shift+F9) ----

    fn toggle_arrangement_record(&mut self, cx: &mut Cx<'_>, m: &Model) {
        if self.arr.is_some() {
            self.finish_arrangement_record(cx, m);
            return;
        }
        let mut a = Arranger::default();
        let pos = cx.tr.position.round();
        for (lane, s) in &self.play.lanes {
            if let Some(p) = &s.playing {
                a.play(*lane, Some((p.scene.clone(), p.base)), pos);
            }
        }
        self.arr = Some(a);
        if !cx.tr.playing {
            cx.bridge.play();
        }
        cx.status(
            "Recording the Session into the Arrangement: launch clips; Shift+F9 again to stop",
        );
    }

    /// The pieces each slot played become clips at their places (ripple-song
    /// slotToArrangement), one undo step.
    fn finish_arrangement_record(&mut self, cx: &mut Cx<'_>, m: &Model) {
        let Some(mut a) = self.arr.take() else {
            return;
        };
        a.close_all(cx.tr.position.round());
        let cmds: Vec<Value> = a
            .done
            .iter()
            .filter_map(|(lane, scene, base, at, end)| {
                let slot = m.slot(*lane, m.scene_index(scene)?)?;
                Some(Value::Obj(obj(&[
                    ("cmd", "slotToArrangement".into()),
                    ("slot", slot.value.clone()),
                    ("lane", lane_v(*lane)),
                    ("at", Value::Num(at / RATE)),
                    ("base", Value::Num(base / RATE)),
                    ("end", Value::Num(end / RATE)),
                ])))
            })
            .collect();
        if cmds.is_empty() {
            cx.status("Nothing played in the Session to write into the arrangement");
            return;
        }
        let n = cmds.len();
        cx.apply(
            "Record Session into Arrangement",
            obj(&[("cmd", "batch".into()), ("cmds", Value::Arr(cmds))]),
        );
        cx.status(format!(
            "Wrote {n} piece{} into the arrangement: Back to Arrangement plays them",
            if n == 1 { "" } else { "s" }
        ));
    }

    // ---- Every frame ----

    /// Follows the engine (even with the grid hidden: follow actions go on, a scene's tempo
    /// lands, the arrangement is written while recording), and the transport stopping.
    pub fn tick(&mut self, cx: &mut Cx<'_>) {
        let playing = cx.tr.playing;
        let pos = cx.tr.position;
        let was = std::mem::replace(&mut self.was_playing, playing);
        if self.play.lanes.is_empty()
            && self.arr.is_none()
            && self.scene_tempo.is_none()
            && self.scene_follow.is_none()
            && !self.open
        {
            return; // nothing launched: nothing to follow
        }
        let m = self.model(cx.mirror);
        if was && !playing {
            // The transport stopped: so do the clips, and recording into the arrangement.
            self.release_repeats(cx);
            self.release_after.clear();
            self.scene_tempo = None;
            self.scene_follow = None;
            if self.arr.is_some() {
                self.finish_arrangement_record(cx, &m);
            }
            for lane in self.play.stop_all() {
                cx.bridge.stop_slot(lane, 0);
                self.play.sent(lane);
            }
            return;
        }
        // The engine's clock, where the bridge tells it.
        let ids: Vec<String> = m.scenes.iter().map(|s| s.id.clone()).collect();
        let mut changes = Vec::new();
        for lane in m.players() {
            if let Some(v) = cx.bridge.slot_state(lane) {
                if let Some(ch) = self.play.from_engine(lane, &v, &ids, pos) {
                    changes.push((lane, ch));
                }
            }
        }
        // Requests the engine hasn't answered yet (or a bridge that can't tell) take over on
        // time here.
        changes.extend(self.play.tick(pos));
        self.changed(cx, &m, changes);
        // A scene's tempo landed: the song takes it.
        if let Some((at, changes)) = self.scene_tempo.clone() {
            if pos >= at {
                self.scene_tempo = None;
                cx.apply(
                    "Scene tempo",
                    obj(&[("cmd", "setTempo".into()), ("changes", Value::Obj(changes))]),
                );
            }
        }
        // A scene's follow action comes due.
        if let Some((scene, due)) = self.scene_follow.clone() {
            if !playing {
                self.scene_follow = None;
            } else if pos >= due - FOLLOW_LEAD {
                self.scene_follow = None;
                if let Some(i) = m.scene_index(&scene) {
                    let (r, r2) = (self.dice.roll(), self.dice.roll());
                    let to =
                        clock::scene_follow_target(&m.scenes[i].follow, i, m.scenes.len(), r, r2);
                    let at = due.max(pos).round() as u64;
                    match to {
                        Some(-1) => {
                            let list = self
                                .play
                                .busy()
                                .into_iter()
                                .map(|l| {
                                    let mut r = Req::new(l, None);
                                    r.at = Some(at);
                                    r
                                })
                                .collect();
                            self.launch(cx, &m, list);
                        }
                        Some(k) => self.launch_scene(cx, &m, k as usize, Some(at)),
                        None => {}
                    }
                }
            }
        }
    }

    // ---- Editing ----

    fn scene_id(m: &Model, i: usize) -> Option<String> {
        m.scenes.get(i).map(|s| s.id.clone())
    }

    fn insert_scene(&mut self, cx: &mut Cx<'_>) {
        cx.apply(
            "Insert scene",
            obj(&[
                ("cmd", "addScene".into()),
                ("index", Value::Num(self.sel.scene as f64 + 1.0)),
            ]),
        );
        self.sel.scene += 1;
    }

    fn duplicate_scene(&mut self, cx: &mut Cx<'_>, m: &Model, i: usize) {
        let Some(id) = Self::scene_id(m, i) else {
            return;
        };
        cx.apply(
            "Duplicate scene",
            obj(&[("cmd", "duplicateScene".into()), ("id", id.into())]),
        );
        self.sel.scene = i + 1;
        cx.status("Duplicated the scene");
    }

    fn delete_scene(&mut self, cx: &mut Cx<'_>, m: &Model, i: usize) {
        let Some(id) = Self::scene_id(m, i) else {
            return;
        };
        if m.scenes.len() <= 1 {
            cx.status("A song keeps at least one scene");
            return;
        }
        cx.apply(
            "Delete scene",
            obj(&[("cmd", "deleteScene".into()), ("id", id.into())]),
        );
        self.sel.scene = i.min(m.scenes.len() - 2);
    }

    fn clear_slot(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize, scene: usize) {
        let Some(id) = Self::scene_id(m, scene) else {
            return;
        };
        cx.apply(
            "Clear slot",
            obj(&[
                ("cmd", "clearSlot".into()),
                ("lane", lane_v(lane)),
                ("scene", id.into()),
            ]),
        );
    }

    /// Copies (or moves) slot (lane, scene) to another; the target becomes the selection.
    fn copy_slot(
        &mut self,
        cx: &mut Cx<'_>,
        m: &Model,
        from: (usize, &str),
        to: (usize, usize),
        mv: bool,
    ) {
        let Some(to_id) = Self::scene_id(m, to.1) else {
            return;
        };
        let fits = match (
            m.col(to.0),
            m.scene_index(from.1).and_then(|i| m.slot(from.0, i)),
        ) {
            (Some(c), Some(s)) => Model::fits(c, s.kind),
            _ => false,
        };
        if !fits {
            cx.status("That track takes the other kind of clip");
            return;
        }
        let at = |lane: usize, scene: &str| {
            Value::Obj(obj(&[("lane", lane_v(lane)), ("scene", scene.into())]))
        };
        let label = if mv { "Move slot" } else { "Copy slot" };
        cx.apply(
            label,
            obj(&[
                ("cmd", "copySlot".into()),
                ("from", at(from.0, from.1)),
                ("to", at(to.0, &to_id)),
                ("move", Value::Bool(mv)),
            ]),
        );
        self.select(cx, m, to.0, to.1, false);
    }

    /// Duplicates a slot's clip into the next empty slot below it (a new scene there when
    /// there is none).
    fn duplicate_slot(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize, scene: usize) {
        let Some(id) = Self::scene_id(m, scene) else {
            return;
        };
        if m.slot(lane, scene).is_none() {
            return;
        }
        match (scene + 1..m.scenes.len()).find(|i| m.slot(lane, *i).is_none()) {
            Some(to) => self.copy_slot(cx, m, (lane, &id), (lane, to), false),
            None => cx.status("No empty slot below: insert a scene (Ctrl+I)"),
        }
    }

    fn rename_clip(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize, scene: usize, name: &str) {
        let (Some(id), Some(slot)) = (Self::scene_id(m, scene), m.slot(lane, scene)) else {
            return;
        };
        let name = name.trim();
        if name.is_empty() || name == slot.name {
            return;
        }
        self.update_slot(cx, lane, &id, "Rename clip", obj(&[("name", name.into())]));
    }

    fn update_slot(
        &mut self,
        cx: &mut Cx<'_>,
        lane: usize,
        scene: &str,
        label: &str,
        changes: Obj,
    ) {
        cx.apply(
            label,
            obj(&[
                ("cmd", "updateSlot".into()),
                ("lane", lane_v(lane)),
                ("scene", scene.into()),
                ("changes", Value::Obj(changes)),
            ]),
        );
    }

    /// A new empty clip of one bar in an empty slot: MIDI on an instrument track (it opens in
    /// the piano roll), an envelope clip on a return.
    fn new_clip(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize, scene: usize) {
        let (Some(col), Some(id)) = (m.col(lane), Self::scene_id(m, scene)) else {
            return;
        };
        let kind = if col.ret {
            "env"
        } else if col.group {
            return;
        } else if col.instrument {
            "midi"
        } else {
            cx.status("MIDI clips go on instrument tracks");
            return;
        };
        let label = if kind == "midi" {
            "New MIDI clip"
        } else {
            "New envelope clip"
        };
        cx.apply(
            label,
            obj(&[
                ("cmd", "newSlot".into()),
                ("lane", lane_v(lane)),
                ("scene", id.clone().into()),
                ("kind", kind.into()),
            ]),
        );
        // A MIDI clip opens in the piano roll, an envelope clip's envelopes (session.js
        // newMidi, newEnv).
        cx.out.push(Action::OpenClip(slot_clip_id(lane, &id)));
    }

    /// Opens a slot's clip in its editor (a MIDI clip: the piano roll).
    fn edit_clip(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize, scene: usize) {
        let (Some(slot), Some(id)) = (m.slot(lane, scene), Self::scene_id(m, scene)) else {
            return;
        };
        // A MIDI clip opens in the piano roll; an audio clip or a return's envelope clip in
        // the clip envelope editor (the page's openEnv), an audio slot's over its waveform.
        let _ = slot;
        cx.out.push(Action::OpenClip(slot_clip_id(lane, &id)));
    }

    /// Copies an arrangement clip into a slot (dropped there from the timeline).
    fn drop_clip(&mut self, cx: &mut Cx<'_>, m: &Model, clip: &str, lane: usize, scene: usize) {
        let (Some(col), Some(id)) = (m.col(lane), Self::scene_id(m, scene)) else {
            return;
        };
        let midi = cx
            .mirror
            .song()
            .room()
            .get("midi")
            .and_then(Value::as_arr)
            .is_some_and(|l| {
                l.iter()
                    .any(|c| c.get("id").and_then(Value::as_str) == Some(clip))
            });
        let kind = if midi {
            model::Kind::Midi
        } else {
            model::Kind::Audio
        };
        if !Model::fits(col, kind) {
            cx.status(if col.ret {
                "A return track holds envelope clips (double-click an empty slot)"
            } else if col.group {
                "Group tracks hold no clips"
            } else if col.instrument {
                "An instrument track takes MIDI clips"
            } else {
                "An audio track takes audio clips"
            });
            return;
        }
        cx.apply(
            "Copy clip to slot",
            obj(&[
                ("cmd", "clipToSlot".into()),
                ("id", clip.into()),
                ("lane", lane_v(lane)),
                ("scene", id.into()),
            ]),
        );
        self.select(cx, m, lane, scene, false);
    }

    /// Selects a slot (or a scene) and its track: the device panel shows the track's devices,
    /// as Live's Session View does.
    fn select(&mut self, cx: &mut Cx<'_>, m: &Model, lane: usize, scene: usize, scene_col: bool) {
        self.sel = Sel {
            lane,
            scene: scene.min(m.scenes.len().saturating_sub(1)),
            scene_col,
        };
        if !scene_col {
            select_track(cx.view, lane);
        }
    }

    // ---- Keys ----

    /// The grid's own keys while it has the keyboard (session.js key): arrows move the
    /// selection, Enter launches (Shift+Enter: the row's scene; held for Gate and Repeat), 0
    /// stops the track, Delete clears the slot (or deletes the scene), Ctrl+D duplicates the
    /// scene, Ctrl+I inserts one, F2 or Ctrl+R renames it, Ctrl+C and Ctrl+V copy and paste a
    /// slot. The keys it takes are taken out of the frame's input.
    pub fn keys(&mut self, ctx: &egui::Context, cx: &mut Cx<'_>) {
        if !self.open {
            return;
        }
        // Escape closes an open menu (before the Workspace's Deselect takes it).
        if self.menu.is_some() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.menu = None;
            }
            return;
        }
        if !self.focused || self.typing() {
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let m = self.model(cx.mirror);
        let events: Vec<egui::Event> = ctx.input(|i| i.events.clone());
        let mut taken = Vec::new();
        for (n, e) in events.iter().enumerate() {
            let egui::Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } = e
            else {
                continue;
            };
            if !*pressed {
                if *key == egui::Key::Enter && self.held.contains_key(&Who::Key) {
                    self.release(cx, &m, Who::Key);
                    taken.push(n);
                }
                continue;
            }
            if self.key(cx, &m, *key, *modifiers, *repeat) {
                taken.push(n);
            }
        }
        if !taken.is_empty() {
            ctx.input_mut(|i| {
                let mut k = 0;
                i.events.retain(|_| {
                    let keep = !taken.contains(&k);
                    k += 1;
                    keep
                });
            });
        }
    }

    fn key(
        &mut self,
        cx: &mut Cx<'_>,
        m: &Model,
        k: egui::Key,
        mods: egui::Modifiers,
        repeat: bool,
    ) -> bool {
        use egui::Key;
        let ctrl = mods.command;
        let cols: Vec<usize> = m.cols.iter().map(|c| c.lane).collect();
        if cols.is_empty() || m.scenes.is_empty() {
            return false;
        }
        let ci = cols.iter().position(|l| *l == self.sel.lane).unwrap_or(0);
        let n = m.scenes.len();
        let sel = self.sel;
        if !ctrl && !mods.alt && !mods.shift {
            match k {
                Key::ArrowUp => {
                    self.select(cx, m, sel.lane, sel.scene.saturating_sub(1), sel.scene_col);
                    return true;
                }
                Key::ArrowDown => {
                    self.select(cx, m, sel.lane, (sel.scene + 1).min(n - 1), sel.scene_col);
                    return true;
                }
                Key::ArrowLeft => {
                    let lane = if sel.scene_col {
                        *cols.last().expect("a column")
                    } else {
                        cols[ci.saturating_sub(1)]
                    };
                    self.select(cx, m, lane, sel.scene, false);
                    return true;
                }
                Key::ArrowRight => {
                    if !sel.scene_col {
                        if ci + 1 >= cols.len() {
                            self.select(cx, m, sel.lane, sel.scene, true);
                        } else {
                            self.select(cx, m, cols[ci + 1], sel.scene, false);
                        }
                    }
                    return true;
                }
                _ => {}
            }
        }
        match k {
            Key::Enter if !ctrl && !mods.alt => {
                if repeat {
                    return true; // held: Gate and Repeat go on until it is let go
                }
                if sel.scene_col || mods.shift {
                    self.launch_scene(cx, m, sel.scene, None);
                } else {
                    self.press(cx, m, sel.lane, sel.scene, Who::Key);
                }
                true
            }
            Key::Num0 if !ctrl && !mods.alt => {
                if sel.scene_col {
                    self.stop_all_clips(cx, m);
                } else {
                    self.stop_track(cx, m, sel.lane);
                }
                true
            }
            Key::Delete | Key::Backspace if !ctrl => {
                if sel.scene_col {
                    self.delete_scene(cx, m, sel.scene);
                } else if m.slot(sel.lane, sel.scene).is_some() {
                    self.clear_slot(cx, m, sel.lane, sel.scene);
                } else {
                    self.stop_track(cx, m, sel.lane);
                }
                true
            }
            Key::D if ctrl && !mods.shift => {
                self.duplicate_scene(cx, m, sel.scene);
                true
            }
            Key::I if ctrl && !mods.shift => {
                self.insert_scene(cx);
                true
            }
            Key::F2 => {
                self.rename_scene(m, sel.scene);
                true
            }
            Key::R if ctrl && !mods.shift => {
                self.rename_scene(m, sel.scene);
                true
            }
            Key::C if ctrl && !mods.shift => {
                if sel.scene_col || m.slot(sel.lane, sel.scene).is_none() {
                    return false;
                }
                self.clipboard = Self::scene_id(m, sel.scene).map(|id| (sel.lane, id));
                cx.status("Copied the clip");
                true
            }
            Key::V if ctrl && !mods.shift => {
                let Some((lane, id)) = self.clipboard.clone() else {
                    return false;
                };
                if sel.scene_col {
                    return false;
                }
                self.copy_slot(cx, m, (lane, &id), (sel.lane, sel.scene), false);
                true
            }
            _ => false,
        }
    }

    fn rename_scene(&mut self, m: &Model, i: usize) {
        if let Some(sc) = m.scenes.get(i) {
            self.editing = Some(Editing::Scene {
                index: i,
                text: sc.name.clone(),
            });
            self.focus_edit = true;
        }
    }

    // ---- Commands ----

    /// Runs one of [`USABLE`]; None for another's.
    pub fn run(&mut self, id: &str, cx: &mut Cx<'_>, prefs: &mut Prefs) -> Option<()> {
        if !USABLE.contains(&id) {
            return None;
        }
        let m = self.model(cx.mirror);
        match id {
            "session" => {
                self.toggle(prefs);
                if self.open {
                    cx.status(if self.full {
                        "Session View (Tab: the arrangement; Ctrl+Shift+F: split with it)"
                    } else {
                        "Session View above the arrangement (Ctrl+Shift+F: the grid alone)"
                    });
                }
            }
            "session-full" => {
                let full = !(self.open && self.full);
                self.set_full(full, prefs);
                cx.status(if full {
                    "Session View fills the window (Ctrl+Shift+F: split with the arrangement)"
                } else {
                    "Session View above the arrangement (Ctrl+Shift+F: the grid alone)"
                });
            }
            "stop-all" => self.stop_all_clips(cx, &m),
            "back-to-arrangement" => self.back_to_arrangement(cx),
            "launch-scene" if self.open => self.launch_scene(cx, &m, self.sel.scene, None),
            "insert-scene" if self.open => self.insert_scene(cx),
            "record-session" => self.toggle_arrangement_record(cx, &m),
            _ => {}
        }
        Some(())
    }

    /// Draws the Session View in `ui`'s whole space.
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx<'_>, enabled: bool, prefs: &mut Prefs) {
        self.rec.load(prefs);
        grid::show(self, ui, cx, enabled);
        self.rec.keep(prefs);
    }

    /// The grid's rect last drawn.
    pub fn rect(&self) -> egui::Rect {
        self.rect
    }
}

/// session.js clipFor: how much a launch at velocity `vel` (0..1) leaves of a slot's level,
/// with its Velocity amount `amount` (0: none; 1: all of it).
pub fn launch_gain(amount: f64, vel: f64) -> f64 {
    1.0 - amount.clamp(0.0, 1.0) * (1.0 - vel.clamp(0.0, 1.0))
}

/// A slot's clip as the piano roll names it: `slot:<lane>:<scene id>` (session.js editMidi).
pub fn slot_clip_id(lane: usize, scene: &str) -> String {
    format!("slot:{lane}:{scene}")
}

/// A slot's clip id read back: (lane, scene id).
pub fn parse_slot_clip_id(id: &str) -> Option<(usize, &str)> {
    let rest = id.strip_prefix("slot:")?;
    let (lane, scene) = rest.split_once(':')?;
    Some((lane.parse().ok()?, scene))
}

/// A clip's loop of `beats` launched on frame `at`, in frames (the tempo map's beats from
/// there).
fn loop_frames(m: &Model, beats: f64, at: f64) -> f64 {
    let b0 = m.meter.map.beat_at(at / RATE);
    ((m.meter.map.time_at(b0 + beats) - m.meter.map.time_at(b0)) * RATE).max(1.0)
}

/// The tracks that have arrangement clips (a scene's empty slot stops them).
fn arrangement_lanes(cx: &mut Cx<'_>) -> HashSet<usize> {
    let ix = cx.view.arrange.clips(cx.mirror);
    ix.all().map(|e| e.lane).collect()
}

/// A track's column, read from the track list (a group's member hidden from the grid).
fn track_col(mirror: &mut Mirror, lane: usize) -> model::Col {
    let r = mirror.tracks().get(lane).cloned().unwrap_or_default();
    model::Col {
        lane,
        name: r.name,
        color: r.color,
        group: r.group,
        ret: false,
        instrument: r.instrument,
        kids: Vec::new(),
    }
}

/// The track picked in the grid becomes the arrangement's selected one (the devices show it);
/// a return's column shows its chain.
fn select_track(view: &mut View, lane: usize) {
    if lane >= crate::devices::cards::RETURN_LANE {
        view.arrange.row = Some(lane);
        return;
    }
    view.arrange.row = None;
    let v = &mut *view;
    v.arrange.pick(&mut v.selected, lane, Pick::Only);
}
