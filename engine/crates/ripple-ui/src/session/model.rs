//! What the grid shows, read from the mirror once per version (ripple-song's `session_of`, the
//! track list, the returns): the columns (the tracks in arrangement order, a folded group's
//! tracks left out, then the return tracks unless hidden), the scenes, and each column's slots
//! by scene. The views read this; every edit is a ripple-song command.

use std::collections::HashMap;

use egui::Color32;
use ripple_song::json::{Obj, Value};

use super::clock::{self, SceneFollow};
use crate::arrange::grid::Meter;
use crate::devices::cards::RETURN_LANE;
use crate::mirror::Mirror;

/// One column: a track, a group or a return.
#[derive(Clone, Debug, PartialEq)]
pub struct Col {
    pub lane: usize,
    pub name: String,
    pub color: Color32,
    pub group: bool,
    /// A return track (its slots hold envelope clips).
    pub ret: bool,
    pub instrument: bool,
    /// A group's tracks (not groups), whose clips its slots launch.
    pub kids: Vec<usize>,
}

/// The kind of clip a slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Audio,
    Midi,
    Env,
}

/// One slot's clip, as the grid and the properties show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub kind: Kind,
    pub name: String,
    /// Launch mode (trigger, gate, toggle, repeat) and quantisation ('global' or one of
    /// LAUNCH_QUANTS).
    pub mode: String,
    pub quant: String,
    pub legato: bool,
    pub velocity: f64,
    /// Its loop, beats.
    pub beats: f64,
    pub notes: usize,
    pub takes: usize,
    /// The slot as sessionOf made it valid (the properties read its follow action).
    pub value: Value,
}

/// One scene (a row).
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub id: String,
    pub name: String,
    pub bpm: Option<f64>,
    pub beats: Option<f64>,
    pub unit: f64,
    pub follow: SceneFollow,
}

impl Scene {
    /// Its name, or its number (from 1) when it has none.
    pub fn label(&self, i: usize) -> String {
        if self.name.is_empty() {
            (i + 1).to_string()
        } else {
            self.name.clone()
        }
    }
}

/// The session as the grid reads it.
#[derive(Clone, Debug)]
pub struct Model {
    pub version: u64,
    pub cols: Vec<Col>,
    pub scenes: Vec<Scene>,
    /// The global launch quantisation.
    pub quant: String,
    /// Each lane's slots, by scene index.
    pub slots: HashMap<usize, Vec<Option<Slot>>>,
    pub meter: Meter,
    /// The song's tempo and meter at its start (a scene's tempo is compared with them).
    pub bpm: f64,
    pub beats: f64,
    pub unit: f64,
}

fn num(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64)
}

impl Slot {
    fn of(v: &Value) -> Option<Slot> {
        let kind = match v.get("kind").and_then(Value::as_str)? {
            "audio" => Kind::Audio,
            "midi" => Kind::Midi,
            "env" => Kind::Env,
            _ => return None,
        };
        let launch = v.get("launch");
        let s = |o: Option<&Value>, k: &str, d: &str| {
            o.and_then(|o| o.get(k))
                .and_then(Value::as_str)
                .unwrap_or(d)
                .to_string()
        };
        let len = |k: &str| v.get(k).and_then(Value::as_arr).map_or(0, |a| a.len());
        Some(Slot {
            kind,
            name: s(Some(v), "name", ""),
            mode: s(launch, "mode", "trigger"),
            quant: s(launch, "quant", "global"),
            legato: launch.and_then(|l| l.get("legato")) == Some(&Value::Bool(true)),
            velocity: num(launch.and_then(|l| l.get("velocity"))).unwrap_or(0.0),
            beats: num(v.get("loop")).unwrap_or(4.0),
            notes: len("notes"),
            takes: len("takes"),
            value: v.clone(),
        })
    }

    /// Its follow action's settings (lite.js followOf, as sessionOf saved them).
    pub fn follow(&self) -> &Obj {
        static EMPTY: std::sync::OnceLock<Obj> = std::sync::OnceLock::new();
        self.value
            .get("follow")
            .and_then(Value::as_obj)
            .unwrap_or_else(|| EMPTY.get_or_init(Obj::new))
    }

    /// The quantisation it launches on: its own, or the global one.
    pub fn quant_or<'a>(&'a self, global: &'a str) -> &'a str {
        if self.quant == "global" {
            global
        } else {
            &self.quant
        }
    }
}

impl Model {
    /// Reads the mirror.
    pub fn of(mirror: &mut Mirror) -> Model {
        let version = mirror.version;
        let rows = mirror.tracks().to_vec();
        let song = mirror.song();
        let room = song.room();
        let empty = Obj::new();
        let ses = ripple_song::session::session_of(room.as_obj().unwrap_or(&empty));
        let lanes = ripple_song::lite::Lanes::of_song(song);
        let mut cols: Vec<Col> = rows
            .iter()
            .filter(|r| !r.hidden)
            .map(|r| Col {
                lane: r.lane,
                name: r.name.clone(),
                color: r.color,
                group: r.group,
                ret: false,
                instrument: r.instrument,
                kids: if r.group {
                    (0..lanes.len())
                        .filter(|l| !lanes.t[*l].group && lanes.groups_of(*l).contains(&r.lane))
                        .collect()
                } else {
                    Vec::new()
                },
            })
            .collect();
        if !ripple_song::cmd::view::returns_hidden(room) {
            cols.extend(
                crate::arrange::returns::rows_of(song)
                    .into_iter()
                    .filter(|r| r.lane >= RETURN_LANE && r.lane < RETURN_LANE + 64)
                    .map(|r| Col {
                        lane: r.lane,
                        name: r.name,
                        color: r.color,
                        group: false,
                        ret: true,
                        instrument: false,
                        kids: Vec::new(),
                    }),
            );
        }
        let scenes: Vec<Scene> = ses
            .get("scenes")
            .and_then(Value::as_arr)
            .map(|l| {
                l.iter()
                    .map(|x| Scene {
                        id: x.get("id").and_then(Value::as_str).unwrap_or("").into(),
                        name: x.get("name").and_then(Value::as_str).unwrap_or("").into(),
                        bpm: num(x.get("bpm")),
                        beats: num(x.get("beats")),
                        unit: num(x.get("unit")).unwrap_or(4.0),
                        follow: SceneFollow::of(x.get("follow")),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut slots: HashMap<usize, Vec<Option<Slot>>> = HashMap::new();
        if let Some(rows) = ses.get("slots").and_then(Value::as_obj) {
            for (lane, row) in rows.iter() {
                let Ok(lane) = lane.parse::<usize>() else {
                    continue;
                };
                let Some(row) = row.as_obj() else { continue };
                let list: Vec<Option<Slot>> = scenes
                    .iter()
                    .map(|sc| row.get(&sc.id).and_then(Slot::of))
                    .collect();
                if list.iter().any(Option::is_some) {
                    slots.insert(lane, list);
                }
            }
        }
        let tempo = ripple_song::time::tempo_of(room.get("tempo"));
        let t = |k: &str, d: f64| num(tempo.get(k)).unwrap_or(d);
        Model {
            version,
            cols,
            scenes,
            quant: ses
                .get("quant")
                .and_then(Value::as_str)
                .unwrap_or("1")
                .into(),
            slots,
            meter: Meter::of_room(room),
            bpm: t("bpm", 120.0),
            beats: t("beats", 4.0),
            unit: t("unit", 4.0),
        }
    }

    /// The column of `lane`.
    pub fn col(&self, lane: usize) -> Option<&Col> {
        self.cols.iter().find(|c| c.lane == lane)
    }

    /// The clip in slot (lane, scene index), if any.
    pub fn slot(&self, lane: usize, scene: usize) -> Option<&Slot> {
        self.slots.get(&lane)?.get(scene)?.as_ref()
    }

    /// Whether the slot has a clip, or (a group's) any of its tracks has one there.
    pub fn filled(&self, col: &Col, scene: usize) -> bool {
        if col.group {
            col.kids.iter().any(|l| self.slot(*l, scene).is_some())
        } else {
            self.slot(col.lane, scene).is_some()
        }
    }

    /// The lanes a slot of `lane` launches: a group's tracks, or the track itself.
    pub fn lanes_of(&self, lane: usize) -> Vec<usize> {
        match self.col(lane) {
            Some(c) if c.group => c.kids.clone(),
            _ => vec![lane],
        }
    }

    /// Every lane that may play a slot (tracks that aren't groups, and returns), hidden or not.
    pub fn players(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .cols
            .iter()
            .flat_map(|c| {
                if c.group {
                    c.kids.clone()
                } else {
                    vec![c.lane]
                }
            })
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Quarter notes in the song's first bar.
    pub fn bar(&self) -> f64 {
        clock::bar_beats(&self.meter)
    }

    /// The scene's index by id.
    pub fn scene_index(&self, id: &str) -> Option<usize> {
        self.scenes.iter().position(|s| s.id == id)
    }

    /// Whether a clip of `kind` goes on the column (lite.js fitsTrack: MIDI on instrument
    /// tracks, audio on audio tracks, envelope clips on returns).
    pub fn fits(col: &Col, kind: Kind) -> bool {
        match kind {
            Kind::Env => col.ret,
            Kind::Midi => !col.ret && !col.group && col.instrument,
            Kind::Audio => !col.ret && !col.group && !col.instrument,
        }
    }
}
