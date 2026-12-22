//! The arrangement: the tracks' heads beside their lanes on a horizontal timeline, under a
//! ruler of bars and beats (from the song's tempo map), its sections and its loop brace, with
//! the playhead. Zoom and scroll by mouse, trackpad and keys as the page (Ctrl+wheel or a pinch
//! zooms round the pointer, the wheel scrolls, Shift+wheel sideways; `=` `-` `0`; Live's Z and
//! X), a time selection dragged over the lanes, tracks picked with click, Shift and Ctrl.
//!
//! It reads only the mirror (the track list through ripple-song's `Lanes`, the tempo map, the
//! sections, the loop, the clips) and answers what a gesture asks for as [`Action`]s: the
//! Workspace runs each ripple-song command as one undo step and moves the engine's playhead.
//! Only the rows and clips on screen are drawn (`layout::Rows`, `clips::Index`), so a 500-track
//! song costs what a screenful does.
//!
//! - `layout.rs`: time to points (zoom, scroll, follow) and the rows of tracks;
//! - `grid.rs`: bars, beats, snapping and the position readout from the tempo map;
//! - `select.rs`: the track and time selection;
//! - `clips.rs`: the clip index and the [`ClipPainter`] hook;
//! - `canvas.rs`: drawing and the pointer.

mod canvas;
pub mod clips;
mod envelope;
pub mod grid;
mod head;
pub mod layout;
mod returns;
pub mod select;

use std::collections::{BTreeSet, HashMap};

use egui::Modifiers;
use ripple_song::json::Value;
use ripple_song::song::Op;
use ripple_song::time::loop_of;
use ripple_song::Obj;

use crate::app::View;
use crate::automation::{self, Auto};
use crate::bridge::{Transport, RATE};
use crate::commands::{Chord, Command, Place};
use crate::mirror::Mirror;
pub use canvas::show;
pub use clips::{ClipFrame, ClipKind, ClipPainter, ClipView, PlainClips};
use grid::{Meter, GRID_PX};
use layout::{Rows, TimeView};
pub use ripple_bridge::LiveTarget;
use select::{Selection, TimeSel};

/// What the arrangement asks the Workspace to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Move the playhead (s).
    Seek(f64),
    /// Run a ripple-song command (one undo step).
    Apply(Value),
    /// Say something on the status line.
    Status(String),
    /// Arm a track for recording or not (the engine's input; the provisional bridge has none
    /// yet: ripple-bridge's `arm(lane, input)` takes it).
    Arm(usize, bool),
    /// A knob turned, not yet let go: the engine hears it at once (ripple-bridge `live`).
    Live(LiveTarget, f64),
    /// The knob let go (after its command): the engine back in line with the song.
    EndLive(LiveTarget),
    /// A mixer envelope of a lane overridden by hand (`true`) or played again; no key: every
    /// one played again (Re-enable Automation).
    Override(usize, Option<String>, bool),
    /// A track's input chosen or its monitor switched: the engine listens to its input again
    /// if it is armed or monitoring In.
    Listen(usize),
}

/// The commands the arrangement runs (the Workspace's list adds them to its usable ones).
pub const USABLE: [&str; 18] = [
    "automation",
    "automation-arm",
    "reenable-automation",
    "clear-automation",
    "returns-shown",
    "zoom-in",
    "zoom-out",
    "fit",
    "zoom-sel",
    "zoom-back",
    "left",
    "right",
    "end",
    "loop",
    "loop-sel",
    "add-section",
    "deselect",
    "arm",
];

/// Live's Z and X, which the page doesn't have: the native build's own commands.
pub fn extra_commands() -> Vec<Command> {
    [
        (
            "zoom-sel",
            "Zoom to the time selection (Z; X goes back)",
            "Z",
        ),
        ("zoom-back", "Zoom back to where you were before Z", "X"),
    ]
    .into_iter()
    .map(|(id, name, key)| Command {
        id: id.into(),
        name: name.into(),
        keys: vec![key.into()],
        chords: Chord::parse(key).into_iter().collect(),
        place: Place::Global,
    })
    .collect()
}

/// A gesture under way.
#[derive(Clone, Debug, PartialEq)]
enum Drag {
    /// A time selection from `t0` on the row `row0`.
    Time { t0: f64, row0: usize },
    /// The loop brace: its new place while dragged.
    Loop { how: LoopDrag, start: f64, end: f64 },
    /// A section's mark, dragged to `t`.
    Section { id: Value, from: f64, t: f64 },
    /// The ruler: down zooms in, sideways scrolls (Live's).
    Ruler { x: f64, view: TimeView },
    /// A track's height.
    Height { lane: usize, h0: f32 },
    /// A point, line or curve of an envelope (the gesture is `auto.drag`).
    Envelope,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum LoopDrag {
    New(f64),
    Move(f64),
    Start,
    End,
}

/// A name being typed.
#[derive(Clone, Debug, PartialEq)]
enum Editing {
    Section { id: Value, text: String },
    Track { lane: usize, text: String },
}

/// The arrangement's view of the song: zoom and scroll, the selection, track heights, the
/// armed tracks, and what it caches from the mirror.
#[derive(Clone, Debug)]
pub struct Arrange {
    pub time: TimeView,
    pub sel: Selection,
    /// Page along with the playhead while playing.
    pub follow: bool,
    /// Scrolled by hand while playing: no following until the next play.
    follow_paused: bool,
    was_playing: bool,
    /// Tracks drawn taller or shorter than the rest (by lane).
    pub heights: HashMap<usize, f32>,
    pub armed: BTreeSet<usize>,
    /// Where Z zoomed from (X goes back).
    zoom_back: Vec<TimeView>,
    /// The lanes' width and height last drawn (the keys zoom round what shows).
    pub width: f32,
    pub height: f32,
    /// The lanes' area last drawn, on the screen (the playhead's x is `playhead_x`).
    pub lanes: egui::Rect,
    /// The modifiers of the key that ran the command being run (Shift+Left: a bar).
    pub mods: Modifiers,
    rows: Rows,
    index: Option<clips::Index>,
    meter: Option<Meter>,
    seen: u64,
    clips_dirty: bool,
    drag: Option<Drag>,
    editing: Option<Editing>,
    focus_edit: bool,
    /// The section made by Add section gets its name typed next.
    name_next_section: bool,
    /// The colour menu of a track's head.
    colours: Option<usize>,
    colours_opened: bool,
    lines: Vec<grid::Line>,
    /// Automation: the mode, each lane's parameter, overrides, the arm, a gesture under way.
    pub auto: Auto,
    /// The interface's inputs a track can record (the Workspace reads them from the engine).
    pub inputs: Vec<InputChoice>,
    /// A knob held: (lane, key, value as shown), until the song has it.
    pub(crate) held: Option<(usize, &'static str, f64)>,
    /// The record-input menu of a track's head.
    input_menu: Option<usize>,
    input_menu_opened: bool,
    input_at: egui::Pos2,
    /// The return tracks' and the master's rows as last read (by the mirror's version).
    ret_rows: Option<(u64, Vec<returns::RetRow>)>,
}

/// An input of the audio interface a track can record: each alone and each pair.
#[derive(Clone, Debug, PartialEq)]
pub struct InputChoice {
    pub channel: u16,
    pub stereo: bool,
    pub name: String,
}

impl Default for Arrange {
    fn default() -> Self {
        Arrange {
            time: TimeView::default(),
            sel: Selection::default(),
            follow: true,
            follow_paused: false,
            was_playing: false,
            heights: HashMap::new(),
            armed: BTreeSet::new(),
            zoom_back: Vec::new(),
            width: 1000.0,
            height: 600.0,
            lanes: egui::Rect::NOTHING,
            mods: Modifiers::NONE,
            rows: Rows::default(),
            index: None,
            meter: None,
            seen: 0,
            clips_dirty: true,
            drag: None,
            editing: None,
            focus_edit: false,
            name_next_section: false,
            colours: None,
            colours_opened: false,
            lines: Vec::new(),
            auto: Auto::default(),
            inputs: Vec::new(),
            held: None,
            input_menu: None,
            input_menu_opened: false,
            input_at: egui::Pos2::ZERO,
            ret_rows: None,
        }
    }
}

impl Arrange {
    /// Where time `t` (s) is on the screen across the lanes last drawn, at this zoom and
    /// scroll (the playhead's x).
    pub fn screen_x(&self, t: f64) -> f32 {
        self.lanes.min.x + self.time.x(t) as f32
    }

    /// The song is about to change by these ops (before the mirror replays them).
    pub fn song_changed(&mut self, ops: &[Op]) {
        if ops.iter().any(clips::touches_clips) {
            self.clips_dirty = true;
        }
    }

    /// Everything read from the mirror read again (a new mirror).
    pub fn invalidate(&mut self) {
        self.index = None;
        self.ret_rows = None;
        self.meter = None;
    }

    /// Reads what changed in the mirror since the last frame.
    fn refresh(&mut self, mirror: &Mirror) {
        if self.index.is_none() || self.meter.is_none() || self.seen != mirror.version {
            let song = mirror.song();
            if self.index.is_none() || self.clips_dirty {
                self.index = Some(clips::Index::of(song));
                self.clips_dirty = false;
            }
            self.meter = Some(Meter::of_room(song.room()));
            self.seen = mirror.version;
        }
    }

    /// The meter (the tempo map with its signatures).
    pub fn meter(&mut self, mirror: &Mirror) -> &Meter {
        self.refresh(mirror);
        self.meter.as_ref().expect("refreshed")
    }

    /// The clips' index.
    pub fn clips(&mut self, mirror: &Mirror) -> &clips::Index {
        self.refresh(mirror);
        self.index.as_ref().expect("refreshed")
    }

    /// The rows as last laid out.
    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    /// A ripple-song command's answer: a track command's renumbered lanes move the selection,
    /// heights and arming with their tracks; a section just added gets its name typed.
    pub fn answered(&mut self, v: &Value) {
        if let Some(Value::Arr(relanes)) = v.get("relanes") {
            for r in relanes {
                let Some(map) = r.get("map").and_then(Value::as_arr) else {
                    continue;
                };
                let map: Vec<f64> = map.iter().map(|x| x.as_f64().unwrap_or(-1.0)).collect();
                self.sel.relane(&map);
                let to = |l: usize| {
                    map.get(l)
                        .copied()
                        .filter(|n| *n >= 0.0)
                        .map(|n| n as usize)
                };
                self.heights = self
                    .heights
                    .iter()
                    .filter_map(|(l, h)| Some((to(*l)?, *h)))
                    .collect();
                self.armed = self.armed.iter().filter_map(|l| to(*l)).collect();
                self.auto.relane(&map);
                self.held = None;
                self.input_menu = None;
            }
        }
        if std::mem::take(&mut self.name_next_section) {
            if let (Some(id), Some(name)) = (v.get("id"), v.get("name").and_then(Value::as_str)) {
                self.editing = Some(Editing::Section {
                    id: id.clone(),
                    text: name.to_string(),
                });
                self.focus_edit = true;
            }
        }
    }

    /// Whether a name is being typed (the canvas's keys wait).
    pub fn typing(&self) -> bool {
        self.editing.is_some()
    }

    /// Snaps a time to the grid at this zoom (`free`: Alt held, no snapping).
    fn snap(&self, t: f64, free: bool) -> f64 {
        match (&self.meter, free) {
            (Some(m), false) => m.snap(t, self.time.pps, GRID_PX),
            _ => t.max(0.0),
        }
    }

    /// Where the song ends: its last clip, section or loop end.
    fn song_end(&mut self, mirror: &Mirror) -> f64 {
        let clips = self.clips(mirror).end;
        let room = mirror.song().room();
        let sections = sections_of(room).last().map_or(0.0, |s| s.1);
        let lp = room.as_obj().map_or(0.0, |o| num(loop_of(o).get("end")));
        clips.max(sections).max(lp)
    }

    /// Picks a lane as the focused track (the head's click, the keys).
    pub fn pick(&mut self, view_selected: &mut usize, lane: usize, how: select::Pick) {
        let shown = self.rows.lanes.clone();
        let lane = self.sel.pick(lane, how, &shown);
        // Ctrl-clicked out: the focus moves to the nearest still selected.
        *view_selected = if self.sel.lanes.contains(&lane) {
            lane
        } else {
            let after = self.sel.lanes.range(lane..).next();
            let before = self.sel.lanes.range(..lane).next_back();
            *after.or(before).unwrap_or(&lane)
        };
    }
}

/// `{k: v, ...}`.
pub(crate) fn obj(fields: &[(&str, Value)]) -> Value {
    let mut o = Obj::new();
    for (k, v) in fields {
        o.insert(*k, v.clone());
    }
    Value::Obj(o)
}

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

/// The room's sections (Flowstate's markers: Workspace's locators), in time order: (id, t,
/// name), as lite.js sectionsOf reads them.
pub fn sections_of(room: &Value) -> Vec<(Value, f64, String)> {
    let mut v: Vec<(Value, f64, String)> = match room.get("markers") {
        Some(Value::Arr(a)) => a
            .iter()
            .filter_map(|m| {
                let id = m.get("id").filter(|i| ripple_song::js::truthy(Some(i)))?;
                let t = m
                    .get("t")
                    .and_then(Value::as_f64)
                    .filter(|t| t.is_finite())?;
                let name = match m.get("name") {
                    Some(Value::Str(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(x) => x.to_json(),
                };
                Some((id.clone(), t, name))
            })
            .collect(),
        _ => Vec::new(),
    };
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

/// Runs one of [`USABLE`]: None if it isn't the arrangement's.
pub fn run(id: &str, view: &mut View, mirror: &mut Mirror, tr: Transport) -> Option<Vec<Action>> {
    if !USABLE.contains(&id) {
        return None;
    }
    let a = &mut view.arrange;
    a.refresh(mirror);
    let w = a.width as f64;
    let mut out = Vec::new();
    match id {
        "zoom-in" | "zoom-out" => {
            let x = a.time.x(tr.position / RATE);
            let x = if (0.0..=w).contains(&x) { x } else { w / 2.0 };
            a.time
                .zoom(if id == "zoom-in" { 1.5 } else { 1.0 / 1.5 }, x);
        }
        "fit" => {
            let end = a.song_end(mirror);
            a.time.fit(end, w);
        }
        "zoom-sel" => match a.sel.time.filter(TimeSel::is_range) {
            Some(s) => {
                a.zoom_back.push(a.time);
                a.time.show(s.start, s.end, w);
                view.selected = s.first;
                view.reveal_selected = true;
            }
            None => out.push(Action::Status(
                "Select a time range first: drag across the tracks".into(),
            )),
        },
        "zoom-back" => {
            if let Some(v) = a.zoom_back.pop() {
                a.time = v;
            }
        }
        "left" | "right" => {
            let dir = if id == "left" { -1.0 } else { 1.0 };
            let bar = a.mods.shift;
            let t = a.meter(mirror).step(tr.position / RATE, dir, bar);
            out.push(Action::Seek(t));
            if !tr.playing {
                a.time.follow(t, w);
            }
        }
        "end" => {
            let t = a.song_end(mirror);
            out.push(Action::Seek(t));
            a.time.follow(t, w);
        }
        "deselect" => {
            a.sel.time = None;
            a.colours = None;
        }
        "loop" | "loop-sel" => {
            let room = mirror.song().room().as_obj().cloned().unwrap_or_default();
            let lp = loop_of(&room);
            let (start, end) = (num(lp.get("start")), num(lp.get("end")));
            if id == "loop" && end > start {
                let on = ripple_song::js::truthy(lp.get("on"));
                out.push(Action::Apply(obj(&[
                    ("cmd", "setLoop".into()),
                    ("changes", obj(&[("on", Value::Bool(!on))])),
                    ("label", if on { "Loop off" } else { "Loop on" }.into()),
                ])));
            } else {
                // The time selection, or the four bars from the playhead's.
                let (s, e) = match a.sel.time.filter(TimeSel::is_range) {
                    Some(s) => (s.start, s.end),
                    None => {
                        let m = a.meter(mirror);
                        let bar = m.bar_at(m.map.beat_at((tr.position / RATE).max(0.0)) + 1e-9);
                        (
                            m.map.time_at(bar.b0),
                            m.map.time_at(m.bar_beat(bar.bar + 4.0)),
                        )
                    }
                };
                out.push(Action::Apply(obj(&[
                    ("cmd", "setLoop".into()),
                    (
                        "changes",
                        obj(&[
                            ("start", Value::Num(s)),
                            ("end", Value::Num(e)),
                            ("on", Value::Bool(true)),
                        ]),
                    ),
                    ("label", "Set loop".into()),
                ])));
            }
        }
        "add-section" => {
            let t = a.snap(tr.position / RATE, false);
            a.name_next_section = true;
            out.push(Action::Apply(obj(&[
                ("cmd", "addSection".into()),
                ("t", Value::Num(t)),
                ("name", "Section".into()),
                ("label", "Add section".into()),
            ])));
        }
        "automation" => {
            a.auto.on = !a.auto.on;
            a.auto.drag = None;
            a.auto.picker = None;
            out.push(Action::Status(
                if a.auto.on {
                    "Automation mode: click a lane to add points, drag to move, double-click to delete (Shift+A to leave)"
                } else {
                    "Automation mode off"
                }
                .into(),
            ));
        }
        "automation-arm" => {
            a.auto.armed = !a.auto.armed;
            out.push(Action::Status(
                if a.auto.armed {
                    "Automation Arm on: moves you make while recording are written as automation"
                } else {
                    "Automation Arm off"
                }
                .into(),
            ));
        }
        "reenable-automation" => {
            if a.auto.overrides.is_empty() {
                out.push(Action::Status("No automation is overridden".into()));
            } else {
                a.auto.overrides.clear();
                out.push(Action::Override(0, None, false));
                out.push(Action::Status("Automation plays again".into()));
            }
        }
        "clear-automation" => {
            // The selected tracks' shown envelopes (the page's clear-automation).
            let version = mirror.version;
            let song = mirror.song();
            let mut cmds = Vec::new();
            for l in a.sel.lanes_or(view.selected) {
                let key = a.auto.key(l).to_string();
                if !a.auto.points(song, version, l, &key).is_empty() {
                    cmds.push(automation::set_command(l, &key, &[], "Clear automation"));
                }
            }
            match cmds.len() {
                0 => out.push(Action::Status(
                    "The selected track's lane has no automation to clear".into(),
                )),
                1 => out.extend(cmds.into_iter().map(Action::Apply)),
                _ => out.push(Action::Apply(obj(&[
                    ("cmd", "batch".into()),
                    ("cmds", Value::Arr(cmds)),
                    ("label", "Clear automation".into()),
                ]))),
            }
        }
        "returns-shown" => {
            let hidden = ripple_song::cmd::view::returns_hidden(mirror.song().room());
            out.push(Action::Apply(obj(&[
                ("cmd", "setReturnsHidden".into()),
                ("hidden", Value::Bool(!hidden)),
                (
                    "label",
                    if hidden {
                        "Show return tracks"
                    } else {
                        "Hide return tracks"
                    }
                    .into(),
                ),
            ])));
        }
        "arm" => {
            let tracks = mirror.tracks();
            let lanes: Vec<usize> = a
                .sel
                .lanes_or(view.selected)
                .into_iter()
                .filter(|l| tracks.get(*l).is_some_and(|t| !t.group))
                .collect();
            let on = !lanes.iter().all(|l| a.armed.contains(l));
            for l in lanes {
                if on {
                    a.armed.insert(l);
                } else {
                    a.armed.remove(&l);
                }
                out.push(Action::Arm(l, on));
            }
        }
        _ => {}
    }
    Some(out)
}
