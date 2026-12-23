//! The MIDI clip editor (N3): the piano roll in the bottom panel, as today's web app's
//! (app/web/lite/pianoroll.js, notes.js, drumpads.js). A double-click on a MIDI clip in the
//! arrangement (or Ctrl+Shift+E on the selected one) opens it in place of the device panel;
//! Shift+Tab switches between the two while a clip is open, Escape closes it.
//!
//! - A tool bar: the clip's name, Draw (B), the grid (the arrangement's: Ctrl+1 narrower,
//!   Ctrl+2 wider, Ctrl+4 snap), Scale (Alt+K) with its root and mode, Fold (Alt+F) and Fold to
//!   scale (Alt+Shift+F), Quantise (Ctrl+U) and its settings ▾ (Ctrl+Shift+U: amount, start,
//!   end), Legato, Reverse, Invert, the controller lane and Clear, the selection's velocity.
//! - The keys on the left, named at each C (60 is C3), or every row when folded; a Drum Rack's
//!   clip opens folded to its pads, each row its pad's name. A key pressed is heard (through
//!   ripple-bridge `note`, armed or not) and selects that pitch's notes (Shift adds).
//! - The notes: drag empty space for a box (Shift adds), double-click to add a note (or Draw
//!   mode: a click draws and a drag sets its length; a click on a note takes it away), click a
//!   note (Shift or Ctrl: add or take away), drag it to move (Alt: off the grid), its right edge
//!   to resize, Alt+drag up and down for velocity, double-click to delete. A note pressed is
//!   heard, and heard again at each pitch a move takes it to.
//! - The ruler: bar numbers, the clip's start and end markers (drag to change what plays);
//!   a click moves the playhead there; a double-click fits the clip again.
//! - The velocity lane: drag a bar (several selected: all by the same amount).
//! - A controller lane when one is picked (pitch bend, CCs, pressure): click to add a point,
//!   drag one (Shift: only its value, Alt: off the grid), double-click to delete; Draw mode
//!   paints steps on the grid.
//! - The wheel scrolls the rows, Shift+wheel or a trackpad sideways the beats, Ctrl+wheel (or
//!   a pinch) zooms round the pointer. While playing, the playhead pages the view (Follow).
//!
//! Keys (the command list's `roll-*`, while the roll has the keyboard): arrows transpose (a
//! scale degree in scale mode; Shift an octave) and move by the grid, Shift+Left/Right change
//! the length, Alt+Up/Down velocity, Ctrl+D duplicate, Ctrl+L legato, Ctrl+E split, Ctrl+J
//! join, Alt+R reverse, Alt+I invert, Ctrl+A select all, Delete.
//!
//! Every edit is one ripple-song `updateMidi` (the clip's notes and lanes; `scale`; `offset`
//! and `len` for the markers): one undo step. While a drag is under way the song doesn't
//! change: the roll draws the notes where they'd land and commits on the let-go.

pub mod geo;
pub mod groove;
pub mod notegen;
pub mod notes;
pub mod steps;
pub mod stepview;
pub mod tools;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Id, Mesh, Pos2, Rect, Role, Sense};
use egui::{Shape, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo};
use ripple_song::json::{Obj, Value};
use ripple_song::lite::saved_tracks;

use crate::app::View;
use crate::arrange::grid::Meter;
use crate::arrange::menus::{self, Answer, Item, Menu, MenuKind};
use crate::arrange::Action;
use crate::bridge::{Bridge, Transport, RATE};
use crate::mirror::Mirror;
use crate::tokens as t;
use crate::widgets;
use geo::{lane_info, snap_song_beat, LaneInfo, Span};
use notes::{Fold, Note, Quant, Scale};

/// The commands the roll runs (the Workspace adds them to its usable ones).
pub const USABLE: &[&str] = &[
    "piano-roll",
    "roll-up",
    "roll-down",
    "roll-octave-up",
    "roll-octave-down",
    "roll-right",
    "roll-left",
    "roll-longer",
    "roll-shorter",
    "roll-vel-up",
    "roll-vel-down",
    "roll-quantize",
    "roll-quantize-settings",
    "roll-duplicate",
    "roll-legato",
    "roll-reverse",
    "roll-invert",
    "roll-expr-clear",
    "roll-split",
    "roll-join",
    "roll-select-all",
    "roll-delete",
    "roll-draw-mode",
    "roll-fold",
    "roll-fold-scale",
    "roll-scale",
    "roll-grid-narrow",
    "roll-grid-wide",
    "roll-close",
    "devices",
    // N7b: the MIDI tools, the fields, expression, the step view.
    "roll-vel-field",
    "roll-expr-mode",
    "roll-chance-field",
    "roll-gen-euclid",
    "roll-gen-seed",
    "roll-gen-stacks",
    "roll-gen-rhythm",
    "roll-gen-shape",
    "roll-connect",
    "roll-recombine-pitch",
    "roll-recombine-shuffle",
    "roll-recombine-velocity",
    "roll-span-legato",
    "roll-span-tenuto",
    "roll-span-staccato",
    "roll-warp-slow",
    "roll-warp-fast",
    "roll-velshape-rise",
    "roll-velshape-fall",
    "roll-velshape-arch",
    "roll-chop-2",
    "roll-chop-4",
    "roll-chop-gate",
    "roll-glissando",
    "roll-lfo-velocity",
    "roll-lfo-pitch",
    "roll-lfo-length",
    "roll-lfo-chance",
    "roll-ornament-grace",
    "roll-ornament-mordent",
    "roll-ornament-turn",
    "roll-ornament-trill",
    "roll-strum",
    "roll-strum-down",
    "roll-flam",
    "roll-arp-up",
    "roll-arp-updown",
    "roll-step-view",
    "roll-notes-to-steps",
    "roll-steps-to-notes",
];

const KEYS_NARROW: f32 = 52.0;
const KEYS_PADS: f32 = 96.0;
const RULER: f32 = 18.0;
const ROW_KEYS: f32 = 11.0;
const ROW_PADS: f32 = 22.0;
const EDGE: f32 = 6.0;
const VEL_H: f32 = 64.0;
const CC_H: f32 = 76.0;
const BAR: f32 = 30.0;
const GRIP: f32 = 5.0;
/// The panel's height when the roll opens (lite.css --roll-panel-h), its least, and what the
/// window above keeps.
pub const DEFAULT_H: f32 = 354.0;
const MIN_H: f32 = 180.0;
const KEEP_ABOVE: f32 = 140.0;
const BLACK: [bool; 12] = [
    false, true, false, true, false, false, true, false, true, false, true, false,
];

/// The clip open, as the mirror has it.
#[derive(Clone, Debug)]
pub struct ClipInfo {
    pub id: String,
    pub lane: usize,
    pub at: f64,
    pub len: f64,
    pub name: String,
    pub span: Span,
    pub scale: Scale,
    pub color: Color32,
    /// A Drum Rack's pads (note, name), when the track plays one.
    pub pads: Option<Vec<(i32, String)>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Box,
    Move,
    Resize,
    Velocity,
    VelLane,
    CcMove,
    CcPaint,
    Start,
    End,
    Key,
    /// Drawing a note's own expression (Alt+X).
    Expr,
}

#[derive(Clone, Debug)]
struct Drag {
    kind: Kind,
    x0: f32,
    y0: f32,
    pos: Pos2,
    moved: bool,
    made: bool,
    erase: bool,
    relative: bool,
    i: usize,
    start: Vec<Note>,
    rows: Vec<i32>,
    base_sel: BTreeSet<usize>,
    cc_base: Vec<(f64, f64)>,
    cells: BTreeMap<i64, f64>,
    cell: Option<i64>,
    /// A marker's beat while dragged.
    at: f64,
    pitch: i32,
    /// The expression drawn (Kind::Expr) and its points so far.
    expr: &'static str,
    pts: Vec<(f64, f64)>,
}

impl Drag {
    fn new(kind: Kind, p: Pos2) -> Drag {
        Drag {
            kind,
            x0: p.x,
            y0: p.y,
            pos: p,
            moved: false,
            made: false,
            erase: false,
            relative: false,
            i: 0,
            start: Vec::new(),
            rows: Vec::new(),
            base_sel: BTreeSet::new(),
            cc_base: Vec::new(),
            cells: BTreeMap::new(),
            cell: None,
            at: 0.0,
            pitch: -1,
            expr: "bend",
            pts: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Which {
    Root,
    Mode,
    Lane,
    Grid,
    /// Generate… and Transform…: the item is a command.
    Run,
    Expr,
    Groove,
    GrooveBase,
    SeqMode,
    SeqSteps,
    SeqRate,
    SeqParam,
    SeqLaneSteps,
    SeqLaneRate,
    SeqLaneDir,
    SeqLaneSwing,
    SeqLanePitch,
}

/// The roll's geometry this frame (points on the screen).
#[derive(Clone, Debug)]
pub struct Geo {
    pub canvas: Rect,
    pub keys_w: f32,
    pub row_h: f32,
    pub rows: Vec<i32>,
    index: Vec<i32>,
    pub scroll: usize,
    pub from: f64,
    pub ppb: f64,
    /// The notes' area ends here; the velocity lane from here to `vel_bottom`.
    pub bottom: f32,
    pub vel_bottom: f32,
    pub lane_on: bool,
    /// The grid step (quarter notes).
    pub grid: f64,
}

impl Default for Geo {
    fn default() -> Geo {
        Geo {
            canvas: Rect::NOTHING,
            keys_w: KEYS_NARROW,
            row_h: ROW_KEYS,
            rows: Vec::new(),
            index: Vec::new(),
            scroll: 0,
            from: 0.0,
            ppb: 1.0,
            bottom: 0.0,
            vel_bottom: 0.0,
            lane_on: false,
            grid: 0.25,
        }
    }
}

impl Geo {
    pub fn x(&self, t: f64) -> f32 {
        self.canvas.min.x + self.keys_w + ((t - self.from) * self.ppb) as f32
    }
    pub fn t(&self, x: f32) -> f64 {
        self.from + ((x - self.canvas.min.x - self.keys_w) as f64) / self.ppb
    }
    fn top(&self) -> f32 {
        self.canvas.min.y + RULER
    }
    /// The top of pitch `p`'s row, or None when folded away.
    pub fn y(&self, p: i32) -> Option<f32> {
        let i = *self.index.get(p as usize)?;
        (i >= 0).then(|| self.top() + (i as f32 - self.scroll as f32) * self.row_h)
    }
    fn row(&self, y: f32) -> usize {
        let r = ((y - self.top()) / self.row_h).floor() as i64 + self.scroll as i64;
        r.clamp(0, self.rows.len().saturating_sub(1) as i64) as usize
    }
    pub fn p(&self, y: f32) -> i32 {
        self.rows.get(self.row(y)).copied().unwrap_or(60)
    }
    fn visible_rows(&self) -> usize {
        (((self.bottom - self.top()) / self.row_h).floor().max(1.0)) as usize
    }
    fn lane_top(&self) -> f32 {
        self.vel_bottom + 16.0
    }
    fn lane_bottom(&self) -> f32 {
        self.canvas.max.y - 6.0
    }
    fn vel_y(&self, v: i32) -> f32 {
        self.vel_bottom - 6.0 - (1.0 + (v - 1) as f32 * (VEL_H - 14.0) / 126.0)
    }
    fn vel_at(&self, y: f32) -> i32 {
        notes::clamp_vel(1.0 + 126.0 * (self.vel_bottom - 6.0 - y) as f64 / (VEL_H - 14.0) as f64)
    }
    fn cc_y(&self, v: f64, info: &LaneInfo) -> f32 {
        let f = ((v - info.min) / (info.max - info.min)) as f32;
        self.lane_bottom() - f * (self.lane_bottom() - self.lane_top())
    }
    fn cc_at(&self, y: f32, info: &LaneInfo) -> f64 {
        let f = ((self.lane_bottom() - y) / (self.lane_bottom() - self.lane_top())).clamp(0.0, 1.0);
        (info.min + f as f64 * (info.max - info.min)).round()
    }
}

/// The piano roll's state: which clip is open, its notes as shown, the selection, the view.
pub struct Roll {
    /// The MIDI clip open (its id), or None.
    pub id: Option<String>,
    /// The editor shows in the bottom panel (false: the device panel, Shift+Tab).
    pub shown: bool,
    pub height: f32,
    /// The roll has the keyboard (pressed last).
    pub focus: bool,
    /// The notes as shown (while a drag is under way, where they'd land).
    pub notes: Vec<Note>,
    pub sel: BTreeSet<usize>,
    /// The clip's controller lanes as shown (`{bend | press | ccN: [[t, v]]}`).
    pub cc: Obj,
    pub draw: bool,
    pub fold: Fold,
    /// The controller lane shown under the velocity lane.
    pub lane: Option<String>,
    cc_sel: Option<usize>,
    /// The first row shown.
    pub scroll: usize,
    /// The view's first beat and points a beat (None: the clip fits the width).
    pub from: f64,
    pub ppb: Option<f64>,
    pub q: Quant,
    pub q_pop: bool,
    menu: Option<(Which, Menu)>,
    drag: Option<Drag>,
    hint: Option<(Pos2, String)>,
    last_len: f64,
    version: u64,
    pub clip: Option<ClipInfo>,
    meter: Option<Meter>,
    /// The panel's rect this frame.
    pub rect: Rect,
    /// The geometry drawn last.
    pub geo: Geo,
    held: Option<(usize, i32)>,
    home: bool,
    start_h: f32,
    was_playing: bool,
    // ---- N7b ----
    /// The roll's own grid (beats; the page's st.grid, triplets too).
    pub grid: f64,
    /// What drawing over a note writes (Alt+X): None notes, else `bend`, `slide`, `pressure`.
    pub expr: Option<&'static str>,
    /// Several clips open at once (multi-clip editing): their ids, `id` the one opened.
    pub multi: Option<Vec<String>>,
    /// The clips open together, in time order: (id, lane, origin, start, end) on song beats.
    spans: Vec<(String, usize, f64, f64, f64)>,
    /// Each open clip's track colour (by `spans`).
    span_colors: Vec<Color32>,
    /// Seed, Rhythm, Shape and Shuffle run again give another set.
    counts: [u32; 4],
    pub fields: tools::Fields,
    /// The bar's groups in the "⋯" menu, their widths as drawn last, the menu.
    gave_way: Vec<tools::Group>,
    group_ws: std::collections::HashMap<tools::Group, f32>,
    pub more_pop: bool,
    more_at: Rect,
    /// The room's groove pool and the clip's groove.
    pool: Option<Value>,
    groove: Option<String>,
    pub groove_pop: bool,
    groove_at: Rect,
    groove_held: Option<(&'static str, f64)>,
    groove_name: String,
    groove_naming: bool,
    groove_known: Option<BTreeSet<String>>,
    groove_wait: u32,
    /// The step sequencer view shows in the notes' place (Alt+S).
    pub steps_on: bool,
    pub steps: stepview::StepView,
    /// The clip's step pattern (`seq`) as the song has it.
    seq: Option<Value>,
    /// The track plays drums (a new pattern starts in drum mode).
    drums: bool,
    /// Something to remember changed (the height, the lane, the quantise settings).
    prefs_changed: bool,
}

/// Remembered between visits (the page's localStorage).
const PREF_H: &str = "roll.height";
const PREF_LANE: &str = "roll.lane";
const PREF_Q: &str = "roll.quantize";

impl Default for Roll {
    fn default() -> Roll {
        Roll {
            id: None,
            shown: false,
            height: DEFAULT_H,
            focus: false,
            notes: Vec::new(),
            sel: BTreeSet::new(),
            cc: Obj::new(),
            draw: false,
            fold: Fold::All,
            lane: None,
            cc_sel: None,
            scroll: 40,
            from: 0.0,
            ppb: None,
            q: Quant::default(),
            q_pop: false,
            menu: None,
            drag: None,
            hint: None,
            last_len: 0.25,
            version: u64::MAX,
            clip: None,
            meter: None,
            rect: Rect::NOTHING,
            geo: Geo::default(),
            held: None,
            home: false,
            start_h: DEFAULT_H,
            was_playing: false,
            grid: 0.25,
            expr: None,
            multi: None,
            spans: Vec::new(),
            span_colors: Vec::new(),
            counts: [0; 4],
            fields: tools::Fields::default(),
            gave_way: Vec::new(),
            group_ws: Default::default(),
            more_pop: false,
            more_at: Rect::NOTHING,
            pool: None,
            groove: None,
            groove_pop: false,
            groove_at: Rect::NOTHING,
            groove_held: None,
            groove_name: String::new(),
            groove_naming: false,
            groove_known: None,
            groove_wait: 0,
            steps_on: false,
            steps: stepview::StepView::default(),
            seq: None,
            drums: false,
            prefs_changed: false,
        }
    }
}

/// The MIDI clip `id` in the room, or None.
fn clip_value(room: &Value, id: &str) -> Option<Value> {
    // A Session slot's MIDI clip (`slot:<lane>:<scene>`): its loop from beat 0.
    if let Some((lane, scene)) = crate::session::parse_slot_clip_id(id) {
        return slot_clip_value(room, lane, scene);
    }
    room.get("midi")?
        .as_arr()?
        .iter()
        .find(|c| c.get("id").and_then(Value::as_str) == Some(id))
        .cloned()
}

/// A Session slot's MIDI clip as the roll reads a clip: on its track, from 0, its loop long
/// (seconds at the song's tempo), its notes and lanes (session.js editMidi).
fn slot_clip_value(room: &Value, lane: usize, scene: &str) -> Option<Value> {
    let x = ripple_song::session::session_slot(
        room.as_obj()?,
        &Value::Num(lane as f64),
        &Value::Str(scene.into()),
    )?;
    if x.get("kind").and_then(Value::as_str) != Some("midi") {
        return None;
    }
    let tempo = ripple_song::time::tempo_of(room.get("tempo"));
    let bpm = tempo.get("bpm").and_then(Value::as_f64).unwrap_or(120.0);
    let beats = x.get("loop").and_then(Value::as_f64).unwrap_or(4.0);
    let mut o = Obj::new();
    o.insert("id", crate::session::slot_clip_id(lane, scene));
    o.insert("lane", Value::Num(lane as f64));
    o.insert("at", Value::Num(0.0));
    o.insert("offset", Value::Num(0.0));
    o.insert("len", Value::Num(beats * 60.0 / bpm));
    for k in ["name", "notes", "cc"] {
        if let Some(v) = x.get(k) {
            o.insert(k, v.clone());
        }
    }
    Some(Value::Obj(o))
}

/// Whether `id` is a MIDI clip of the song.
pub fn is_midi(mirror: &Mirror, id: &str) -> bool {
    clip_value(mirror.song().room(), id).is_some()
}

/// The pads of the Drum Rack the track on `lane` plays (drumpads.js drumRackOf), or None.
fn drum_pads(room: &Value, lane: usize) -> Option<Vec<(i32, String)>> {
    let reg = ripple_song::devices::registry().ok();
    let is_inst = |k: &str| match &reg {
        Some(r) => r.schema().is_instrument(k),
        None => matches!(k, "drumRack" | "instrumentRack"),
    };
    let (_, track) = saved_tracks(room).into_iter().find(|(l, _)| *l == lane)?;
    if !ripple_song::js::truthy(track.get("instrument")) {
        return None;
    }
    let plug = track
        .get("plugins")
        .and_then(Value::as_arr)
        .is_some_and(|ps| {
            ps.iter()
                .any(|p| p.get("slot").and_then(Value::as_f64) == Some(-1.0))
        });
    if plug {
        return None;
    }
    let rack = track
        .get("devices")
        .and_then(Value::as_arr)?
        .iter()
        .find(|d| {
            let k = d.get("kind").and_then(Value::as_str).unwrap_or("");
            is_inst(k) && k != "drumSampler"
        })?;
    if rack.get("kind").and_then(Value::as_str) != Some("drumRack") {
        return None;
    }
    let pads = rack
        .get("chains")
        .and_then(Value::as_arr)
        .map(|cs| {
            cs.iter()
                .filter_map(|c| {
                    let n = c.get("note")?.as_f64()?;
                    let name = c.get("name").and_then(Value::as_str).unwrap_or("");
                    Some((n.round() as i32, name.to_string()))
                })
                .filter(|(n, _)| (0..128).contains(n))
                .collect()
        })
        .unwrap_or_default();
    Some(pads)
}

/// A note's identity across a reload (the song keeps notes sorted).
fn key_of(n: &Note) -> (i32, i64) {
    (n.p, (n.t * 1e6).round() as i64)
}

impl Roll {
    pub fn is_open(&self) -> bool {
        self.id.is_some()
    }
    /// The roll is in the bottom panel now.
    pub fn showing(&self) -> bool {
        self.id.is_some() && self.shown
    }
    /// The roll's keys come first.
    pub fn has_keys(&self) -> bool {
        self.showing() && self.focus && self.menu.is_none() && !self.q_pop && !self.groove_pop
    }
    /// A menu or popover of the roll's is open.
    pub fn popup_open(&self) -> bool {
        self.menu.is_some() || self.q_pop || self.more_pop || self.groove_pop
    }

    /// Opens MIDI clip `id` (from its notes as the mirror has them).
    pub fn open(&mut self, id: &str, mirror: &mut Mirror) -> bool {
        if !is_midi(mirror, id) {
            return false;
        }
        self.id = Some(id.to_string());
        self.multi = None;
        self.spans.clear();
        self.shown = true;
        self.focus = true;
        self.sel.clear();
        self.more_pop = false;
        self.groove_pop = false;
        self.steps = stepview::StepView::default();
        self.drag = None;
        self.menu = None;
        self.q_pop = false;
        self.ppb = None;
        self.cc_sel = None;
        self.version = u64::MAX;
        self.refresh(mirror);
        let Some(c) = &self.clip else {
            return false;
        };
        // A Drum Rack's clip opens folded to its pads (Live's); another unfolds from them.
        if c.pads.is_some() {
            self.fold = Fold::Pads;
        } else if self.fold == Fold::Pads {
            self.fold = Fold::All;
        }
        // A clip with lanes shows its first, if none is picked.
        if self.lane.is_none() {
            self.lane = self.cc.keys().next().cloned();
        }
        // A clip with a step pattern opens as steps (Live 13 keeps the clip's view).
        self.steps_on = self.seq.is_some();
        self.home = true;
        true
    }

    /// Opens several MIDI clips at once (multi-clip editing): `id` and the others of `ids`
    /// (arrangement clips only), on the song's beats from the first one's start to the last
    /// one's end. With one clip, as [`Roll::open`].
    pub fn open_multi(&mut self, id: &str, ids: &[String], mirror: &mut Mirror) -> bool {
        let mut all: Vec<String> = vec![id.to_string()];
        for x in ids {
            if !all.contains(x)
                && crate::session::parse_slot_clip_id(x).is_none()
                && is_midi(mirror, x)
            {
                all.push(x.clone());
            }
        }
        if all.len() < 2 || crate::session::parse_slot_clip_id(id).is_some() {
            return self.open(id, mirror);
        }
        if !self.open(id, mirror) {
            return false;
        }
        self.multi = Some(all);
        self.steps_on = false;
        self.version = u64::MAX;
        self.sel.clear();
        self.refresh(mirror);
        self.home = true;
        true
    }

    pub fn close(&mut self) {
        *self = Roll {
            height: self.height,
            lane: self.lane.take(),
            q: self.q,
            grid: self.grid,
            expr: self.expr,
            group_ws: std::mem::take(&mut self.group_ws),
            prefs_changed: self.prefs_changed,
            ..Roll::default()
        };
    }

    /// What was remembered from last time: the height, the lane, the quantise settings.
    pub fn use_prefs(&mut self, p: &crate::prefs::Prefs) {
        if let Some(h) = p.num(PREF_H) {
            self.height = (h as f32).max(MIN_H);
        }
        if let Some(l) = p.text(PREF_LANE).filter(|l| lane_info(l).is_some()) {
            self.lane = Some(l);
        }
        if let Some(q) = p.value(PREF_Q) {
            let n = |k: &str| q.get(k).and_then(Value::as_f64);
            let b = |k: &str| matches!(q.get(k), Some(Value::Bool(true)));
            self.q = Quant {
                amount: n("amount").unwrap_or(1.0).clamp(0.0, 1.0),
                start: b("start"),
                end: b("end"),
            };
            if !self.q.start && !self.q.end {
                self.q.start = true;
            }
        }
    }

    /// Keeps what changed (the page's localStorage: the roll's height, lane and quantise).
    pub fn keep(&mut self, p: &mut crate::prefs::Prefs) {
        if !std::mem::take(&mut self.prefs_changed) {
            return;
        }
        p.set(
            PREF_H,
            (self.height != DEFAULT_H).then_some(Value::Num(self.height as f64)),
        );
        p.set(PREF_LANE, self.lane.clone().map(Value::Str));
        let mut q = Obj::new();
        q.insert("amount", self.q.amount);
        q.insert("start", self.q.start);
        q.insert("end", self.q.end);
        p.set(PREF_Q, Some(Value::Obj(q)));
    }

    /// Reads the clip again when the song changed (keeping the selection by what the notes
    /// are); closes when it is gone.
    fn refresh(&mut self, mirror: &mut Mirror) {
        if self.version == mirror.version {
            return;
        }
        let Some(id) = self.id.clone() else { return };
        let colors: Vec<(usize, Color32)> =
            mirror.tracks().iter().map(|r| (r.lane, r.color)).collect();
        let room = mirror.song().room();
        // Several clips: those still there (one left is edited alone).
        if let Some(ids) = self.multi.clone() {
            let left: Vec<String> = ids
                .into_iter()
                .filter(|x| clip_value(room, x).is_some())
                .collect();
            if left.len() < 2 {
                self.multi = None;
                self.spans.clear();
                if let Some(first) = left.first() {
                    self.id = Some(first.clone());
                }
            } else {
                if !left.contains(&id) {
                    self.id = Some(left[0].clone());
                }
                self.multi = Some(left);
            }
        }
        let Some(id) = self.id.clone() else { return };
        let Some(c) = clip_value(room, &id) else {
            self.close();
            return;
        };
        let meter = Meter::of_room(room);
        self.pool = room.get("groove").cloned();
        self.groove = c
            .get("groove")
            .and_then(Value::as_str)
            .filter(|g| !g.is_empty())
            .map(String::from);
        self.seq = c.get("seq").filter(|v| v.as_obj().is_some()).cloned();
        let num = |k: &str, d: f64| c.get(k).and_then(Value::as_f64).unwrap_or(d);
        let lane = num("lane", 0.0).max(0.0) as usize;
        let at = num("at", 0.0);
        let len = num("len", 2.0);
        let mut span = Span::of(&meter.map, at, len, num("offset", 0.0));
        // Several clips: one span on the song's beats from the first start to the last end.
        if let Some(ids) = &self.multi {
            let mut spans: Vec<(String, usize, f64, f64, f64)> = ids
                .iter()
                .filter_map(|x| {
                    let v = clip_value(room, x)?;
                    let n = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).unwrap_or(d);
                    let (a, l) = (n("at", 0.0), n("len", 2.0));
                    let start = meter.map.beat_at(a);
                    let end = meter.map.beat_at(a + l);
                    let lane = n("lane", 0.0).max(0.0) as usize;
                    Some((x.clone(), lane, start - n("offset", 0.0), start, end))
                })
                .collect();
            spans.sort_by(|a, b| a.3.total_cmp(&b.3));
            let from = spans.iter().map(|x| x.3).fold(f64::INFINITY, f64::min);
            let to = spans.iter().map(|x| x.4).fold(f64::NEG_INFINITY, f64::max);
            span = Span {
                base: 0.0,
                offset: from,
                beats: (to - from).max(1.0 / 64.0),
            };
            self.span_colors = spans
                .iter()
                .map(|x| {
                    colors
                        .iter()
                        .find(|(l, _)| *l == x.1)
                        .map_or(t::ACCENT, |c| c.1)
                })
                .collect();
            self.spans = spans;
        }
        let color = colors
            .iter()
            .find(|(l, _)| *l == lane)
            .map_or(t::ACCENT, |x| x.1);
        self.clip = Some(ClipInfo {
            id: id.clone(),
            lane,
            at,
            len,
            name: c
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("MIDI")
                .to_string(),
            span,
            scale: Scale::of(c.get("scale")),
            color,
            pads: drum_pads(room, lane),
        });
        self.drums = self.clip.as_ref().is_some_and(|c| c.pads.is_some())
            || saved_tracks(room)
                .into_iter()
                .find(|(l, _)| *l == lane)
                .is_some_and(|(_, t)| {
                    t.get("instrumentKind").and_then(Value::as_str) == Some("drums")
                });
        if self.drag.is_none() {
            let picked: HashSet<(i32, i64)> = self
                .sel
                .iter()
                .filter_map(|i| self.notes.get(*i))
                .map(key_of)
                .collect();
            self.notes = if self.multi.is_some() {
                // Each note on the song's beats, with its clip's id (`_c`).
                let mut all = Vec::new();
                for (cid, _, origin, _, _) in &self.spans {
                    if let Some(v) = clip_value(room, cid) {
                        for n in v
                            .get("notes")
                            .and_then(Value::as_arr)
                            .map_or(&[][..], |a| a)
                        {
                            let mut n = Note::of(n);
                            n.t += origin;
                            n.set_field("_c", Some(Value::Str(cid.clone())));
                            all.push(n);
                        }
                    }
                }
                all
            } else {
                c.get("notes")
                    .and_then(Value::as_arr)
                    .map(|a| a.iter().map(Note::of).collect())
                    .unwrap_or_default()
            };
            self.sel = self
                .notes
                .iter()
                .enumerate()
                .filter(|(_, n)| picked.contains(&key_of(n)))
                .map(|(i, _)| i)
                .collect();
            self.cc = c
                .get("cc")
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default();
        }
        self.meter = Some(meter);
        self.version = mirror.version;
    }

    fn scale(&self) -> Scale {
        self.clip
            .as_ref()
            .map(|c| c.scale.clone())
            .unwrap_or_default()
    }

    fn pad_mode(&self) -> bool {
        self.fold == Fold::Pads && self.clip.as_ref().is_some_and(|c| c.pads.is_some())
    }

    fn rows(&self) -> Vec<i32> {
        match (&self.clip, self.fold) {
            (Some(ClipInfo { pads: Some(p), .. }), Fold::Pads) => notes::pad_rows(p, &self.notes),
            (_, Fold::Pads) => notes::rows_of(&self.notes, Fold::All, &self.scale()),
            (_, f) => notes::rows_of(&self.notes, f, &self.scale()),
        }
    }

    /// A row's name: its pad's on a Drum Rack, else its note's.
    pub fn row_name(&self, p: i32) -> String {
        if self.pad_mode() {
            if let Some(ClipInfo {
                pads: Some(pads), ..
            }) = &self.clip
            {
                if let Some((_, n)) = pads.iter().find(|(q, n)| *q == p && !n.is_empty()) {
                    return n.clone();
                }
            }
        }
        notes::note_name(p)
    }

    fn lane_pts(&self) -> Vec<(f64, f64)> {
        let Some(k) = &self.lane else {
            return Vec::new();
        };
        pts_of(self.cc.get(k))
    }

    /// The clip a note belongs to: its own, or (a new note) the one it lands in, else the
    /// nearest.
    fn owner_of(&self, n: &Note) -> usize {
        if let Some(c) = n.field("_c").and_then(Value::as_str) {
            if let Some(i) = self.spans.iter().position(|x| x.0 == c) {
                return i;
            }
        }
        if let Some(i) = self
            .spans
            .iter()
            .position(|x| n.t >= x.3 - 1e-9 && n.t < x.4 - 1e-9)
        {
            return i;
        }
        let dist = |x: &(String, usize, f64, f64, f64)| (n.t - x.3).abs().min((n.t - x.4).abs());
        (0..self.spans.len())
            .min_by(|a, b| dist(&self.spans[*a]).total_cmp(&dist(&self.spans[*b])))
            .unwrap_or(0)
    }

    /// Several clips' notes back into their clips: one `updateMidi` each, one undo step.
    fn multi_commit(&self, label: &str) -> Value {
        let mut by: Vec<Vec<Value>> = vec![Vec::new(); self.spans.len()];
        for n in &self.notes {
            let i = self.owner_of(n);
            let mut m = n.clone();
            m.set_field("_c", None);
            m.t = (n.t - self.spans[i].2).max(0.0);
            by[i].push(m.to_value());
        }
        let cmds = self
            .spans
            .iter()
            .zip(by)
            .map(|(x, notes)| {
                let mut ch = Obj::new();
                ch.insert("notes", Value::Arr(notes));
                let mut o = Obj::new();
                o.insert("cmd", "updateMidi");
                o.insert("id", x.0.as_str());
                o.insert("changes", Value::Obj(ch));
                Value::Obj(o)
            })
            .collect();
        crate::arrange::edit::batch(label, cmds)
    }

    /// The lane (track) each open clip plays on, by note (several clips: its clip's).
    pub fn note_lane(&self, n: &Note) -> Option<usize> {
        if self.multi.is_none() {
            return self.clip.as_ref().map(|c| c.lane);
        }
        self.spans.get(self.owner_of(n)).map(|x| x.1)
    }

    fn set_lane_pts(&mut self, pts: Vec<(f64, f64)>) {
        let Some(k) = self.lane.clone() else { return };
        let Some(info) = lane_info(&k) else { return };
        let pts = geo::lane_points(&pts, &info);
        if pts.is_empty() {
            self.cc.remove(&k);
        } else {
            self.cc.insert(
                k,
                Value::Arr(
                    pts.into_iter()
                        .map(|(t, v)| Value::Arr(vec![Value::Num(t), Value::Num(v)]))
                        .collect(),
                ),
            );
        }
    }

    /// The command that writes the notes (and lanes) shown: one undo step.
    fn commit(&self, label: &str) -> Vec<Action> {
        let Some(id) = &self.id else {
            return Vec::new();
        };
        if self.multi.is_some() && !self.spans.is_empty() {
            return vec![Action::Apply(self.multi_commit(label))];
        }
        let mut changes = Obj::new();
        changes.insert(
            "notes",
            Value::Arr(self.notes.iter().map(Note::to_value).collect()),
        );
        changes.insert("cc", Value::Obj(self.cc.clone()));
        vec![update(id, changes, label)]
    }

    /// Applies a pure edit to the selection (every note when none is) as one undo step.
    fn edit(
        &mut self,
        label: &str,
        f: impl FnOnce(&[Note], &BTreeSet<usize>) -> Vec<Note>,
    ) -> Vec<Action> {
        if self.notes.is_empty() {
            return Vec::new();
        }
        self.notes = f(&self.notes, &self.sel);
        self.commit(label)
    }

    fn edit_sel(
        &mut self,
        label: &str,
        f: impl FnOnce(&[Note], &BTreeSet<usize>) -> notes::Edited,
    ) -> Vec<Action> {
        if self.notes.is_empty() {
            return Vec::new();
        }
        let (n, s) = f(&self.notes, &self.sel);
        self.notes = n;
        self.sel = s;
        self.commit(label)
    }

    fn set_scale(&self, s: Scale) -> Vec<Action> {
        let Some(id) = &self.id else {
            return Vec::new();
        };
        let old = self.scale();
        let label = if s.on != old.on {
            if s.on {
                "Scale on"
            } else {
                "Scale off"
            }
        } else {
            "Scale"
        };
        let mut changes = Obj::new();
        changes.insert("scale", s.to_value());
        vec![update(id, changes, label)]
    }

    fn set_fold(&mut self, f: Fold) -> Vec<Action> {
        // On a Drum Rack's clip Fold shows its pads, or every key.
        let f = if f == Fold::Notes && self.clip.as_ref().is_some_and(|c| c.pads.is_some()) {
            Fold::Pads
        } else {
            f
        };
        self.fold = if self.fold == f { Fold::All } else { f };
        self.home = true;
        if self.fold == Fold::Scale && !self.scale().on {
            let mut s = self.scale();
            s.on = true;
            return self.set_scale(s);
        }
        Vec::new()
    }

    fn quantise(&mut self) -> Vec<Action> {
        let grid = self.geo.grid.max(1.0 / 64.0);
        let q = self.q;
        self.edit("Quantise", |n, s| notes::quantize(n, s, grid, q))
    }

    /// Where note `i` is drawn (its middle), or None out of view (for tests).
    pub fn note_pos(&self, i: usize) -> Option<Pos2> {
        let n = self.notes.get(i)?;
        let g = &self.geo;
        let y = g.y(n.p)?;
        if y < g.top() || y + g.row_h > g.bottom {
            return None;
        }
        Some(pos2((g.x(n.t) + g.x(n.end())) / 2.0, y + g.row_h / 2.0))
    }

    /// The rows in view, top down, with their names and middles (for tests).
    pub fn rows_shown(&self) -> Vec<(i32, String, f32)> {
        let g = &self.geo;
        (g.scroll..g.rows.len())
            .take(g.visible_rows())
            .map(|i| {
                let p = g.rows[i];
                let y = g.top() + (i - g.scroll) as f32 * g.row_h + g.row_h / 2.0;
                (p, self.row_name(p), y)
            })
            .collect()
    }

    /// Scrolls the notes (or middle C) into view: centred when they fit, else the highest
    /// near the top; an empty Drum Rack clip shows its lowest pads.
    fn go_home(&mut self, g: &Geo) {
        let visible = g.visible_rows();
        let max = g.rows.len().saturating_sub(visible);
        if self.notes.is_empty() && self.pad_mode() {
            self.scroll = max;
            return;
        }
        let ps: Vec<i32> = if self.notes.is_empty() {
            vec![60, 72]
        } else {
            self.notes.iter().map(|n| n.p).collect()
        };
        let row = |p: i32| {
            g.rows
                .iter()
                .position(|r| *r <= p)
                .unwrap_or(g.rows.len().saturating_sub(1))
        };
        let top = row(*ps.iter().max().unwrap_or(&72));
        let low = row(*ps.iter().min().unwrap_or(&60));
        let s = if low + 1 - top <= visible {
            ((top + low + 1) as f64 / 2.0 - visible as f64 / 2.0).round() as i64
        } else {
            top as i64 - 2
        };
        self.scroll = s.clamp(0, max as i64) as usize;
    }

    fn audition(&mut self, bridge: &mut dyn Bridge, p: i32, v: i32) {
        let Some(lane) = self.clip.as_ref().map(|c| c.lane) else {
            return;
        };
        if self.held == Some((lane, p)) {
            return;
        }
        self.release(bridge);
        bridge.note(lane, p as u8, v as f32 / 127.0, true);
        self.held = Some((lane, p));
    }

    fn release(&mut self, bridge: &mut dyn Bridge) {
        if let Some((lane, p)) = self.held.take() {
            bridge.note(lane, p as u8, 0.0, true);
        }
    }
}

fn pts_of(v: Option<&Value>) -> Vec<(f64, f64)> {
    v.and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let p = p.as_arr()?;
                    Some((p.first()?.as_f64()?, p.get(1)?.as_f64()?))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn update(id: &str, changes: Obj, label: &str) -> Action {
    // A Session slot's clip: its notes and lanes (`updateSlot`); its loop is set in its
    // properties, and slots have no scale of their own.
    if let Some((lane, scene)) = crate::session::parse_slot_clip_id(id) {
        let mut ch = Obj::new();
        for k in ["notes", "cc", "seq"] {
            if let Some(v) = changes.get(k) {
                ch.insert(k, v.clone());
            }
        }
        if ch.is_empty() {
            return Action::Status(
                "A Session clip's loop is set in its properties under the grid".into(),
            );
        }
        let mut o = Obj::new();
        o.insert("cmd", "updateSlot");
        o.insert("lane", Value::Num(lane as f64));
        o.insert("scene", scene);
        o.insert("changes", Value::Obj(ch));
        o.insert("label", label);
        return Action::Apply(Value::Obj(o));
    }
    let mut o = Obj::new();
    o.insert("cmd", "updateMidi");
    o.insert("id", id);
    o.insert("changes", Value::Obj(changes));
    o.insert("label", label);
    Action::Apply(Value::Obj(o))
}

/// Runs one of the roll's commands (and Shift+Tab while a clip is open); None for another's.
pub fn run(id: &str, r: &mut Roll, view: &mut View, mirror: &mut Mirror) -> Option<Vec<Action>> {
    match id {
        "piano-roll" => {
            let all: Vec<String> = view
                .arrange
                .sel
                .clips
                .iter()
                .filter(|c| is_midi(mirror, c))
                .cloned()
                .collect();
            return Some(match all.first() {
                Some(c) => {
                    // Several selected: they open together (multi-clip editing).
                    r.open_multi(c, &all, mirror);
                    Vec::new()
                }
                None => vec![Action::Status(
                    "Select a MIDI clip to edit its notes".into(),
                )],
            });
        }
        // Shift+Tab: the clip's editor or the devices, while a clip is open (Live's).
        "devices" if r.is_open() => {
            r.shown = !r.shown;
            r.focus = r.shown;
            return Some(Vec::new());
        }
        _ => {}
    }
    let cmd = id.strip_prefix("roll-")?;
    if !USABLE.contains(&id) {
        return None;
    }
    if !r.is_open() {
        return Some(Vec::new());
    }
    r.refresh(mirror);
    let has = !r.sel.is_empty();
    let grid = r.grid.max(1.0 / 64.0);
    let sc = r.scale();
    // As steps, only the view's own keys and conversions (no notes are selected to move).
    if r.steps_on
        && !matches!(
            cmd,
            "close" | "step-view" | "notes-to-steps" | "steps-to-notes"
        )
    {
        return Some(Vec::new());
    }
    if let Some(acts) = tools::run(cmd, r) {
        return Some(acts);
    }
    let out = match cmd {
        "step-view" => {
            if r.multi.is_none() {
                r.steps_on = !r.steps_on;
                r.steps = stepview::StepView::default();
                if !r.steps_on {
                    r.home = true;
                }
            }
            Vec::new()
        }
        "notes-to-steps" => {
            if r.multi.is_some() {
                return Some(Vec::new());
            }
            r.steps_on = true;
            if r.seq.is_none() {
                r.convert_to_steps(None)
            } else {
                Vec::new()
            }
        }
        "steps-to-notes" => r.steps_to_notes(),
        "up" | "down" | "octave-up" | "octave-down" if has => {
            let dir = if cmd.ends_with("up") { 1 } else { -1 };
            if !cmd.starts_with("octave") && sc.on {
                r.edit("Transpose", |n, s| {
                    notes::transpose_in_scale(n, s, dir, &sc)
                })
            } else {
                let by = if cmd.starts_with("octave") { 12 } else { 1 };
                r.edit("Transpose", |n, s| notes::transpose(n, s, dir * by))
            }
        }
        "right" | "left" if has => {
            let dt = if cmd == "right" { grid } else { -grid };
            r.edit("Move notes", |n, s| notes::shift(n, s, dt, 0))
        }
        "longer" | "shorter" if has => {
            let dd = if cmd == "longer" { grid } else { -grid };
            let min = grid.min(notes::MIN_LEN * 4.0);
            r.edit("Note length", |n, s| notes::stretch_length(n, s, dd, min))
        }
        "vel-up" | "vel-down" if has => {
            let dv = if cmd == "vel-up" { 8 } else { -8 };
            r.edit("Velocity", |n, s| notes::add_velocity(n, s, dv))
        }
        "quantize" => r.quantise(),
        "quantize-settings" => {
            r.q_pop = true;
            Vec::new()
        }
        "duplicate" if has => {
            // The lanes under the notes' span go with them, by the same distance.
            let picked: Vec<&Note> = r.sel.iter().filter_map(|i| r.notes.get(*i)).collect();
            if !picked.is_empty() {
                let from = picked.iter().map(|n| n.t).fold(f64::INFINITY, f64::min);
                let by = notes::dup_offset(&picked, grid);
                let keys: Vec<String> = r.cc.keys().cloned().collect();
                for k in keys {
                    let pts = pts_of(r.cc.get(&k));
                    let mut add: Vec<(f64, f64)> = pts
                        .iter()
                        .filter(|(t, _)| *t >= from - 1e-9 && *t < from + by - 1e-9)
                        .map(|(t, v)| (t + by, *v))
                        .collect();
                    if add.is_empty() {
                        continue;
                    }
                    let mut keep: Vec<(f64, f64)> = pts
                        .into_iter()
                        .filter(|(t, _)| *t < from + by - 1e-9 || *t >= from + 2.0 * by - 1e-9)
                        .collect();
                    keep.append(&mut add);
                    if let Some(info) = lane_info(&k) {
                        let pts = geo::lane_points(&keep, &info);
                        r.cc.insert(
                            k,
                            Value::Arr(
                                pts.into_iter()
                                    .map(|(t, v)| Value::Arr(vec![Value::Num(t), Value::Num(v)]))
                                    .collect(),
                            ),
                        );
                    }
                }
            }
            r.edit_sel("Duplicate notes", |n, s| notes::duplicate(n, s, grid))
        }
        "legato" => r.edit("Legato", notes::legato),
        "reverse" => r.edit("Reverse", notes::reverse),
        "invert" => r.edit("Invert", notes::invert),
        "expr-clear" if has => r.edit("Clear expression", |n, s| {
            n.iter()
                .enumerate()
                .map(|(i, m)| {
                    let mut m = m.clone();
                    if s.contains(&i) {
                        if let Some(rest) = &mut m.rest {
                            for k in ["bend", "slide", "pressure"] {
                                rest.remove(k);
                            }
                            if rest.is_empty() {
                                m.rest = None;
                            }
                        }
                    }
                    m
                })
                .collect()
        }),
        "split" if has => r.edit_sel("Split notes", |n, s| notes::split(n, s, grid)),
        "join" if has => r.edit_sel("Join notes", notes::join),
        "select-all" => {
            r.sel = (0..r.notes.len()).collect();
            Vec::new()
        }
        "delete" if has => r.edit_sel("Delete notes", notes::delete),
        "draw-mode" => {
            r.draw = !r.draw;
            vec![Action::Status(
                if r.draw {
                    "Draw mode on"
                } else {
                    "Draw mode off"
                }
                .into(),
            )]
        }
        "fold" => r.set_fold(Fold::Notes),
        "fold-scale" => r.set_fold(Fold::Scale),
        "scale" => {
            let mut s = sc;
            s.on = !s.on;
            r.set_scale(s)
        }
        "grid-narrow" => {
            r.grid = (r.grid / 2.0).max(1.0 / 16.0);
            Vec::new()
        }
        "grid-wide" => {
            r.grid = (r.grid * 2.0).min(4.0);
            Vec::new()
        }
        "close" => {
            r.close();
            Vec::new()
        }
        _ => Vec::new(),
    };
    Some(out)
}

fn clamp_height(h: f32, screen: f32) -> f32 {
    h.clamp(MIN_H, (screen - t::BAR_H - KEEP_ABOVE - 24.0).max(MIN_H))
}

/// The roll in the bottom panel (between the arrangement and the status line).
pub fn show(
    root: &mut Ui,
    r: &mut Roll,
    view: &mut View,
    mirror: &mut Mirror,
    bridge: &mut dyn Bridge,
    tr: Transport,
    enabled: bool,
) -> Vec<Action> {
    let mut out = Vec::new();
    r.refresh(mirror);
    out.extend(r.groove_follow());
    if !r.showing() {
        r.release(bridge);
        r.rect = Rect::NOTHING;
        return out;
    }
    let screen = root.ctx().content_rect().height();
    let h = clamp_height(r.height, screen);
    let beat = match (&r.meter, &r.clip) {
        (Some(m), Some(c)) if tr.playing => Some(m.map.beat_at(tr.position / RATE) - c.span.base),
        _ => None,
    };
    egui::Panel::bottom("piano-roll")
        .exact_size(h)
        .frame(
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::LINE)),
        )
        .show(root, |ui| {
            r.rect = ui.max_rect();
            splitter(ui, r, screen);
            let full = ui.max_rect();
            let bar =
                Rect::from_min_size(pos2(full.min.x, full.min.y + GRIP), vec2(full.width(), BAR));
            let canvas = Rect::from_min_max(pos2(full.min.x, bar.max.y), full.max);
            ui.scope_builder(
                UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 0.0))),
                |ui| {
                    if enabled {
                        tools::bar(ui, r, view, &mut out);
                    }
                },
            );
            if r.steps_on && r.multi.is_none() {
                r.release(bridge);
                if enabled {
                    stepview::show(ui, r, canvas, beat, &mut out);
                }
            } else {
                canvas_ui(ui, r, view, bridge, tr, canvas, enabled, &mut out);
            }
        });
    menus_ui(root.ctx(), r, view, &mut out);
    quant_pop(root.ctx(), r, &mut out);
    tools::more_pop(root.ctx(), r, view, &mut out);
    groove::pop(root.ctx(), r, &mut out);
    // A press in the roll gives it the keyboard; one elsewhere takes it away.
    let press = root.ctx().input(|i| {
        i.pointer
            .any_pressed()
            .then(|| i.pointer.press_origin())
            .flatten()
    });
    if let Some(p) = press {
        if r.rect.contains(p) {
            r.focus = true;
        } else if !r.popup_open() {
            r.focus = false;
        }
    }
    out
}

/// A text field of the roll's has the keyboard (its keys are typing, not commands).
pub fn typing(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.focused()).is_some_and(|f| {
        [tools::Field::Vel, tools::Field::Chance, tools::Field::Range]
            .iter()
            .any(|x| x.id() == f)
    })
}

/// The panel's top edge: drag it, double-click it to reset.
fn splitter(ui: &mut Ui, r: &mut Roll, screen: f32) {
    let full = ui.max_rect();
    let grip = Rect::from_min_size(full.min, vec2(full.width(), GRIP));
    let resp = ui.interact(grip, Id::unique("roll-splitter"), Sense::click_and_drag());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Splitter, true, "Piano roll height");
        i.value = Some(r.height as f64);
        i
    });
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if resp.drag_started() {
        r.start_h = clamp_height(r.height, screen);
    }
    if resp.dragged() {
        let dy = ui.input(
            |i| match (i.pointer.interact_pos(), i.pointer.press_origin()) {
                (Some(a), Some(o)) => a.y - o.y,
                _ => 0.0,
            },
        );
        r.height = clamp_height(r.start_h - dy, screen);
    }
    if resp.drag_stopped() {
        r.prefs_changed = true;
    }
    if resp.double_clicked() {
        r.height = DEFAULT_H;
        r.prefs_changed = true;
    }
    let line = if resp.hovered() || resp.dragged() {
        t::ACCENT
    } else {
        t::LINE
    };
    ui.painter()
        .hline(full.x_range(), full.min.y + 0.5, Stroke::new(1.0, line));
}

fn chip_rect(ui: &mut Ui, w: f32) -> Rect {
    let (_, rect) = ui.allocate_space(vec2(w, 18.0));
    rect
}

fn open_menu(r: &mut Roll, which: Which, items: Vec<Item>, at: Rect) {
    let name = match which {
        Which::Root => "Scale root menu",
        Which::Mode => "Scale menu",
        Which::Lane => "Controller lane menu",
        Which::Grid => "Grid menu",
        Which::Run => "MIDI tools menu",
        Which::Expr => "Expression menu",
        Which::Groove => "Groove menu",
        Which::GrooveBase => "Groove base menu",
        Which::SeqMode => "Step mode menu",
        Which::SeqSteps => "Step count menu",
        Which::SeqRate => "Step rate menu",
        Which::SeqParam => "Step parameter menu",
        Which::SeqLaneSteps => "Lane length menu",
        Which::SeqLaneRate => "Lane rate menu",
        Which::SeqLaneDir => "Lane direction menu",
        Which::SeqLaneSwing => "Lane swing menu",
        Which::SeqLanePitch => "Lane note menu",
    };
    r.menu = Some((
        which,
        Menu {
            kind: MenuKind::Named(name),
            items,
            pos: at.left_bottom() + vec2(0.0, 2.0),
            fresh: true,
        },
    ));
}

fn menus_ui(ctx: &egui::Context, r: &mut Roll, view: &mut View, out: &mut Vec<Action>) {
    let Some((which, menu)) = &mut r.menu else {
        return;
    };
    let which = *which;
    match menus::show(ctx, menu) {
        Answer::Open => {}
        Answer::Closed => r.menu = None,
        Answer::Picked(id) => {
            r.menu = None;
            let mut s = r.scale();
            match which {
                Which::Root => {
                    s.root = notes::NOTE_NAMES.iter().position(|n| *n == id).unwrap_or(0) as i32;
                    out.extend(r.set_scale(s));
                }
                Which::Mode => {
                    s.mode = id.to_string();
                    out.extend(r.set_scale(s));
                }
                Which::Lane => {
                    r.lane = (id != "none").then(|| id.to_string());
                    r.cc_sel = None;
                    r.prefs_changed = true;
                }
                Which::Grid => {
                    if id == "snap" {
                        out.push(Action::Run("snap".into()));
                    } else if let Some((_, g)) = tools::GRIDS.iter().find(|g| g.0 == id) {
                        r.grid = *g;
                    }
                    let _ = &view;
                }
                Which::Run => out.push(Action::Run(id.into())),
                Which::Expr => r.expr = (id != "notes").then_some(id),
                Which::Groove => out.extend(r.pick_groove(id)),
                Which::GrooveBase => out.extend(groove::pick_base(r, id)),
                _ => out.extend(stepview::picked(r, which, id)),
            }
        }
    }
}

fn quant_pop(ctx: &egui::Context, r: &mut Roll, out: &mut Vec<Action>) {
    if !r.q_pop {
        return;
    }
    let pos = r.rect.min + vec2(420.0, GRIP + BAR);
    let mut run_q = false;
    let area = egui::Area::new(Id::unique("roll-quantise-pop"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::MENU_LINE))
                .corner_radius(CornerRadius::same(t::RADIUS_MENU))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("Quantise")
                            .font(t::small())
                            .color(t::MUTED),
                    );
                    ui.horizontal(|ui| {
                        for a in [25.0, 50.0, 75.0, 100.0] {
                            let on = (r.q.amount * 100.0 - a).abs() < 0.5;
                            let name = format!("Amount {a}%");
                            if widgets::toggle(ui, &name, &format!("{a}%"), on, t::ACCENT).clicked()
                            {
                                r.q.amount = a / 100.0;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if widgets::toggle(ui, "Quantise starts", "Start", r.q.start, t::ACCENT)
                            .clicked()
                        {
                            r.q.start = !r.q.start;
                        }
                        if widgets::toggle(ui, "Quantise ends", "End", r.q.end, t::ACCENT).clicked()
                        {
                            r.q.end = !r.q.end;
                        }
                        if !r.q.start && !r.q.end {
                            r.q.start = true;
                        }
                    });
                    if widgets::button(ui, "Quantise now", "Quantise", true).clicked() {
                        run_q = true;
                    }
                });
        });
    let (esc, enter) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
        )
    });
    let pressed_out = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .press_origin()
                .is_some_and(|p| !area.response.rect.contains(p))
    });
    if run_q || enter || esc || pressed_out {
        r.prefs_changed = true;
    }
    if run_q || enter {
        r.q_pop = false;
        out.extend(r.quantise());
    } else if esc || pressed_out {
        r.q_pop = false;
    }
}

/// The geometry for this frame.
fn layout(r: &mut Roll, view: &View, canvas: Rect) -> Geo {
    let rows = r.rows();
    let pads = r.pad_mode();
    let keys_w = if pads { KEYS_PADS } else { KEYS_NARROW };
    // The controller lane shows for one clip only.
    let lane_on = r.lane.is_some() && r.multi.is_none();
    let h = canvas.height();
    let vel_bottom = if lane_on {
        (RULER + ROW_KEYS + VEL_H).max(h - CC_H)
    } else {
        h
    };
    let bottom = (RULER + ROW_KEYS).max(vel_bottom - VEL_H);
    let row_h = if pads {
        ((bottom - RULER) / rows.len().max(1) as f32)
            .floor()
            .clamp(ROW_KEYS, ROW_PADS)
    } else {
        ROW_KEYS
    };
    let span = r.clip.as_ref().map(|c| c.span).unwrap_or(Span {
        base: 0.0,
        offset: 0.0,
        beats: 4.0,
    });
    let width = (canvas.width() - keys_w - 8.0).max(10.0) as f64;
    let (from, ppb) = match r.ppb {
        Some(p) => (r.from, p),
        None => (span.offset, width / span.beats.max(1.0)),
    };
    r.from = from;
    let mut index = vec![-1; 128];
    for (i, p) in rows.iter().enumerate() {
        index[*p as usize] = i as i32;
    }
    let mut g = Geo {
        canvas,
        keys_w,
        row_h,
        rows,
        index,
        scroll: r.scroll,
        from,
        ppb,
        bottom: canvas.min.y + bottom,
        vel_bottom: canvas.min.y + vel_bottom,
        lane_on,
        grid: 0.25,
    };
    g.grid = r.grid;
    let _ = view;
    let max = g.rows.len().saturating_sub(g.visible_rows());
    if r.home {
        r.home = false;
        r.go_home(&g);
    }
    r.scroll = r.scroll.min(max);
    g.scroll = r.scroll;
    g
}

/// A clip beat on the grid (the arrangement's Snap; Alt: off it).
fn snap(r: &Roll, g: &Geo, c: f64, free: bool, on: bool) -> f64 {
    match (&r.meter, &r.clip) {
        (Some(m), Some(clip)) if on && !free => {
            snap_song_beat(m, clip.span.base + c, g.grid) - clip.span.base
        }
        _ => c,
    }
}

/// A delta in beats on the grid (Alt or Snap off: a 64th).
fn snap_delta(d: f64, grid: f64, free: bool, on: bool) -> f64 {
    let g = if free || !on { 1.0 / 64.0 } else { grid };
    notes::snap_beat(d, g)
}

#[allow(clippy::too_many_arguments)]
fn canvas_ui(
    ui: &mut Ui,
    r: &mut Roll,
    view: &mut View,
    bridge: &mut dyn Bridge,
    tr: Transport,
    canvas: Rect,
    enabled: bool,
    out: &mut Vec<Action>,
) {
    let mut g = layout(r, view, canvas);
    let resp = ui.interact(canvas, Id::unique("roll-canvas"), Sense::click_and_drag());
    let n = r.notes.len();
    let sel = r.sel.len();
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Canvas, true, "Piano roll");
        i.current_text_value = Some(format!("{n} notes, {sel} selected"));
        i
    });
    if enabled {
        wheel(ui, r, &mut g, tr);
        pointer(ui, r, view, bridge, &resp, &g, out);
    }
    follow(r, view, &mut g, tr);
    r.geo = g.clone();
    paint(ui, r, &g, tr);
}

fn wheel(ui: &Ui, r: &mut Roll, g: &mut Geo, tr: Transport) {
    let Some(p) = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| g.canvas.contains(*p))
    else {
        return;
    };
    let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
    if zoom != 1.0 {
        let at = g.t(p.x.max(g.canvas.min.x + g.keys_w));
        let ppb = (g.ppb * zoom as f64).clamp(2.0, 4000.0);
        r.from = (at - (p.x - g.canvas.min.x - g.keys_w) as f64 / ppb).max(0.0);
        r.ppb = Some(ppb);
    }
    if scroll.x != 0.0 {
        r.ppb = Some(g.ppb);
        r.from = (g.from - scroll.x as f64 / g.ppb).max(0.0);
        let _ = tr;
    }
    if scroll.y != 0.0 {
        let rows = (-scroll.y / g.row_h).round() as i64;
        let rows = if rows == 0 {
            -(scroll.y.signum() as i64)
        } else {
            rows
        };
        let max = g.rows.len().saturating_sub(g.visible_rows()) as i64;
        r.scroll = (r.scroll as i64 + rows).clamp(0, max) as usize;
    }
    if r.ppb.is_some() {
        g.ppb = r.ppb.unwrap_or(g.ppb);
        g.from = r.from;
    }
    g.scroll = r.scroll;
}

/// While playing with Follow on, the view pages to keep the playhead in it (when zoomed in).
fn follow(r: &mut Roll, view: &View, g: &mut Geo, tr: Transport) {
    let playing = tr.playing;
    let started = playing && !r.was_playing;
    r.was_playing = playing;
    let (Some(ppb), Some(m), Some(c)) = (r.ppb, &r.meter, &r.clip) else {
        return;
    };
    if !playing || !view.arrange.follow || r.drag.is_some() {
        return;
    }
    let b = m.map.beat_at(tr.position / RATE) - c.span.base;
    let width = (g.canvas.width() - g.keys_w - 8.0) as f64 / ppb;
    if b > g.from + width || b < g.from || (started && (b < g.from || b > g.from + width)) {
        r.from = b.max(0.0);
        g.from = r.from;
    }
}

fn hit(r: &Roll, g: &Geo, p: Pos2) -> Option<(usize, bool)> {
    if p.y >= g.bottom || p.y < g.top() {
        return None;
    }
    for i in (0..r.notes.len()).rev() {
        let n = &r.notes[i];
        let Some(y0) = g.y(n.p) else { continue };
        let (x0, x1) = (g.x(n.t), g.x(n.end()));
        if p.x >= x0 && p.x <= x1 && p.y >= y0 && p.y < y0 + g.row_h {
            return Some((i, x1 - p.x <= EDGE && x1 - x0 > EDGE * 1.5));
        }
    }
    None
}

fn hit_vel(r: &Roll, g: &Geo, x: f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, n) in r.notes.iter().enumerate() {
        let x0 = g.x(n.t);
        if x < x0 - 3.0 || x > x0 + 6.0 {
            continue;
        }
        let score = if r.sel.contains(&i) { 0.0 } else { 100.0 } + (x - x0).abs();
        if best.is_none_or(|b| score < b.1) {
            best = Some((i, score));
        }
    }
    best.map(|b| b.0)
}

fn hit_cc(r: &Roll, g: &Geo, p: Pos2, info: &LaneInfo) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, (t, v)) in r.lane_pts().iter().enumerate() {
        let d = (pos2(g.x(*t), g.cc_y(*v, info)) - p).length();
        if d <= 6.0 && best.is_none_or(|b| d < b.1) {
            best = Some((i, d));
        }
    }
    best.map(|b| b.0)
}

/// A new note at `p`: on the grid, on the scale in scale mode.
fn note_at(r: &Roll, g: &Geo, p: Pos2, snap_on: bool) -> Note {
    let sc = r.scale();
    let mut pitch = g.p(p.y);
    if sc.on && !r.pad_mode() {
        pitch = notes::snap_to_scale(pitch, &sc);
    }
    let t = if snap_on {
        let c = g.t(p.x) - g.grid / 2.0;
        snap(r, g, c, false, true).max(g.from.min(0.0)).max(0.0)
    } else {
        g.t(p.x).max(0.0)
    };
    Note::new(pitch, t, r.last_len, 100)
}

/// Moves the started notes by `dt` beats and `drow` rows: semitones, or rows of the fold.
fn move_by(r: &Roll, start: &[Note], dt: f64, drow: i32, rows: &[i32]) -> Vec<Note> {
    if r.fold == Fold::All {
        return notes::shift(start, &r.sel, dt, -drow);
    }
    let index = |p: i32| rows.iter().position(|q| *q == p);
    let idx: Vec<usize> = r
        .sel
        .iter()
        .filter_map(|i| index(start.get(*i)?.p))
        .collect();
    let d = if idx.is_empty() {
        0
    } else {
        let lo = *idx.iter().min().unwrap_or(&0) as i32;
        let hi = *idx.iter().max().unwrap_or(&0) as i32;
        drow.clamp(-lo, rows.len() as i32 - 1 - hi)
    };
    let moved = notes::shift(start, &r.sel, dt, 0);
    moved
        .into_iter()
        .enumerate()
        .map(|(i, mut n)| {
            if r.sel.contains(&i) {
                if let Some(k) = index(start[i].p) {
                    n.p = rows[(k as i32 + d) as usize];
                }
            }
            n
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn pointer(
    ui: &Ui,
    r: &mut Roll,
    view: &mut View,
    bridge: &mut dyn Bridge,
    resp: &egui::Response,
    g: &Geo,
    out: &mut Vec<Action>,
) {
    let (pressed, released, pos, mods, origin) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
            i.pointer.interact_pos(),
            i.modifiers,
            i.pointer.press_origin(),
        )
    });
    let snap_on = view.arrange.snap_on;
    if pressed && r.menu.is_none() {
        if let Some(p) = origin.filter(|p| g.canvas.contains(*p)) {
            press(r, g, bridge, p, mods, snap_on, out);
        }
    }
    if let (Some(p), true) = (pos, r.drag.is_some()) {
        drag_to(r, g, bridge, p, mods, snap_on);
    }
    if released {
        release(r, bridge, out);
    }
    if resp.double_clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            double_click(r, g, p, snap_on, out);
        }
    }
    // Show what a press would do.
    if r.drag.is_none() {
        if let Some(p) = resp.hover_pos() {
            let icon = if p.y < g.top() || p.x < g.canvas.min.x + g.keys_w {
                egui::CursorIcon::Default
            } else if g.lane_on && p.y >= g.vel_bottom {
                egui::CursorIcon::Crosshair
            } else if p.y >= g.bottom {
                if hit_vel(r, g, p.x).is_some() {
                    egui::CursorIcon::ResizeVertical
                } else {
                    egui::CursorIcon::Default
                }
            } else {
                match hit(r, g, p) {
                    Some((_, true)) => egui::CursorIcon::ResizeHorizontal,
                    Some(_) => egui::CursorIcon::Grab,
                    None if r.draw => egui::CursorIcon::Crosshair,
                    None => egui::CursorIcon::Default,
                }
            };
            ui.ctx().set_cursor_icon(icon);
        }
    } else if r
        .drag
        .as_ref()
        .is_some_and(|d| d.kind == Kind::Move && d.moved)
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

#[allow(clippy::too_many_arguments)]
fn press(
    r: &mut Roll,
    g: &Geo,
    bridge: &mut dyn Bridge,
    p: Pos2,
    mods: egui::Modifiers,
    snap_on: bool,
    out: &mut Vec<Action>,
) {
    let Some(c) = r.clip.clone() else { return };
    r.hint = None;
    // The ruler: the clip's markers, else the playhead.
    if p.y < g.top() {
        let (xs, xe) = (g.x(c.span.offset), g.x(c.span.end()));
        let one = r.multi.is_none();
        if one && (p.x - xe).abs() <= 5.0 {
            let mut d = Drag::new(Kind::End, p);
            d.at = c.span.end();
            r.drag = Some(d);
        } else if one && (p.x - xs).abs() <= 5.0 {
            let mut d = Drag::new(Kind::Start, p);
            d.at = c.span.offset;
            r.drag = Some(d);
        } else if p.x >= g.canvas.min.x + g.keys_w {
            if let Some(m) = &r.meter {
                let b = snap(r, g, g.t(p.x), mods.alt, snap_on).max(0.0);
                out.push(Action::Seek(m.map.time_at(c.span.base + b).max(0.0)));
            }
        }
        return;
    }
    // The keys: heard, and that pitch's notes selected (Shift adds).
    if p.x < g.canvas.min.x + g.keys_w {
        if p.y >= g.bottom {
            return;
        }
        let pitch = g.p(p.y);
        r.audition(bridge, pitch, 100);
        let mut d = Drag::new(Kind::Key, p);
        d.pitch = pitch;
        r.drag = Some(d);
        if !mods.shift {
            r.sel.clear();
        }
        for (i, n) in r.notes.iter().enumerate() {
            if n.p == pitch {
                r.sel.insert(i);
            }
        }
        return;
    }
    let start = r.notes.clone();
    if g.lane_on && p.y >= g.vel_bottom {
        let Some(info) = r.lane.as_deref().and_then(lane_info) else {
            return;
        };
        let base = r.lane_pts();
        if let Some(i) = hit_cc(r, g, p, &info) {
            r.cc_sel = Some(i);
            let mut d = Drag::new(Kind::CcMove, p);
            d.cc_base = base;
            d.i = i;
            r.drag = Some(d);
        } else if r.draw {
            let mut d = Drag::new(Kind::CcPaint, p);
            d.cc_base = base;
            d.moved = true;
            paint_cc(r, g, &mut d, p, &info);
            r.drag = Some(d);
        } else {
            // A new point on the grid (Alt: where clicked), then dragged like any.
            let t = snap(r, g, g.t(p.x), mods.alt, snap_on).max(0.0);
            let pt = (t, g.cc_at(p.y, &info));
            let mut list = base;
            list.push(pt);
            r.set_lane_pts(list);
            let pts = r.lane_pts();
            r.cc_sel = pts.iter().position(|q| *q == pt);
            let mut d = Drag::new(Kind::CcMove, p);
            d.cc_base = pts;
            d.i = r.cc_sel.unwrap_or(0);
            d.moved = true;
            d.made = true;
            r.drag = Some(d);
        }
        return;
    }
    if p.y >= g.bottom {
        // The velocity lane: one bar, or the selection relatively.
        let Some(i) = hit_vel(r, g, p.x) else { return };
        if !r.sel.contains(&i) {
            r.sel = BTreeSet::from([i]);
        }
        let mut d = Drag::new(Kind::VelLane, p);
        d.start = start;
        d.i = i;
        d.relative = r.sel.len() > 1;
        r.drag = Some(d);
        return;
    }
    if let (Some((i, _)), Some(key)) = (hit(r, g, p), r.expr) {
        // Expression mode (MPE): drawing over a note writes its bend, slide or pressure afresh.
        r.sel = BTreeSet::from([i]);
        let mut d = Drag::new(Kind::Expr, p);
        d.start = start;
        d.i = i;
        d.expr = key;
        d.moved = true;
        expr_point(r, g, &mut d, p);
        r.drag = Some(d);
        return;
    }
    if let Some((i, edge)) = hit(r, g, p) {
        if (mods.shift || mods.command) && !mods.alt {
            if !r.sel.remove(&i) {
                r.sel.insert(i);
            }
            return;
        }
        if !r.sel.contains(&i) {
            r.sel = BTreeSet::from([i]);
        }
        let kind = if mods.alt {
            Kind::Velocity
        } else if edge {
            Kind::Resize
        } else {
            Kind::Move
        };
        let (np, nv) = (r.notes[i].p, r.notes[i].v);
        r.audition(bridge, np, nv);
        let mut d = Drag::new(kind, p);
        d.start = start;
        d.i = i;
        d.rows = g.rows.clone();
        d.erase = r.draw;
        d.pitch = np;
        r.drag = Some(d);
    } else if r.draw {
        // Draw a note, then drag to set its length.
        let n = note_at(r, g, p, snap_on);
        r.audition(bridge, n.p, n.v);
        r.notes.push(n);
        let i = r.notes.len() - 1;
        r.sel = BTreeSet::from([i]);
        let mut d = Drag::new(Kind::Resize, p);
        d.start = r.notes.clone();
        d.i = i;
        d.moved = true;
        d.made = true;
        r.drag = Some(d);
    } else {
        let mut d = Drag::new(Kind::Box, p);
        if mods.shift || mods.command {
            d.base_sel = r.sel.clone();
        } else {
            r.sel.clear();
        }
        r.drag = Some(d);
    }
}

/// Expression mode: a point of the drawn expression at the pointer (time from the note's
/// start, never back in time), the value from how far the pointer is above or below where it
/// began: a row a semitone for a bend, 60 points the whole range for slide and pressure
/// (pianoroll.js exprPoint; core/lite.js noteExpr cleans the points).
fn expr_point(r: &mut Roll, g: &Geo, d: &mut Drag, p: Pos2) {
    let Some(n) = d.start.get(d.i).cloned() else {
        return;
    };
    let Some(&(_, name, min, max)) = notes::NOTE_EXPR.iter().find(|x| x.0 == d.expr) else {
        return;
    };
    let t = (g.t(p.x) - n.t).clamp(0.0, n.d);
    let v = if d.expr == "bend" {
        (((d.y0 - p.y) / g.row_h) as f64 * 100.0).round() / 100.0
    } else {
        (((d.y0 - p.y) / 60.0) as f64).clamp(min, max)
    };
    match d.pts.last_mut() {
        Some(last) if t < last.0 + 1.0 / 256.0 => {
            if (t - last.0).abs() < 1.0 / 256.0 {
                last.1 = v;
            }
        }
        _ => d.pts.push((t, v)),
    }
    let mut clean: Vec<(f64, f64)> = d
        .pts
        .iter()
        .map(|(t, v)| {
            (
                ((t * 10000.0).round() / 10000.0).max(0.0),
                ((v * 1000.0).round() / 1000.0).clamp(min, max),
            )
        })
        .collect();
    clean.sort_by(|a, b| a.0.total_cmp(&b.0));
    clean.truncate(512);
    let list = Value::Arr(
        clean
            .into_iter()
            .map(|(t, v)| Value::Arr(vec![Value::Num(t), Value::Num(v)]))
            .collect(),
    );
    r.notes = d.start.clone();
    if let Some(m) = r.notes.get_mut(d.i) {
        m.set_field(d.expr, Some(list));
    }
    let text = if d.expr == "bend" {
        format!("{}{v:.2} st", if v > 0.0 { "+" } else { "" })
    } else {
        format!("{name} {}%", (v * 100.0).round())
    };
    r.hint = Some((p, text));
}

/// Draw mode in a controller lane: the drag paints the grid cells it crosses, each held at
/// the value under it.
fn paint_cc(r: &mut Roll, g: &Geo, d: &mut Drag, p: Pos2, info: &LaneInfo) {
    let Some(c) = &r.clip else { return };
    let grid = g.grid;
    let from = c.span.offset;
    let end = c.span.end();
    let cell = ((g.t(p.x) - from) / grid + 1e-9).floor() as i64;
    let v = g.cc_at(p.y, info);
    let prev = d.cell.unwrap_or(cell);
    for k in prev.min(cell)..=prev.max(cell) {
        if k >= 0 && from + k as f64 * grid < end - 1e-9 {
            d.cells.insert(k, v);
        }
    }
    let (Some((&first, _)), Some((&last, _))) =
        (d.cells.first_key_value(), d.cells.last_key_value())
    else {
        return;
    };
    d.cell = Some(cell);
    let t0 = from + first as f64 * grid;
    let t1 = from + (last + 1) as f64 * grid;
    // A step per run of equal cells: its start and its end.
    let mut steps: Vec<(f64, f64)> = Vec::new();
    let mut prev: Option<(i64, f64)> = None;
    for (&k, &val) in &d.cells {
        let e = (from + (k + 1) as f64 * grid, val);
        match prev {
            Some((pk, pv)) if pk == k - 1 && pv == val => {
                if let Some(l) = steps.last_mut() {
                    *l = e;
                }
            }
            _ => {
                steps.push((from + k as f64 * grid, val));
                steps.push(e);
            }
        }
        prev = Some((k, val));
    }
    let before: Vec<(f64, f64)> = d
        .cc_base
        .iter()
        .copied()
        .filter(|x| x.0 < t0 - 1e-9)
        .collect();
    let after: Vec<(f64, f64)> = d
        .cc_base
        .iter()
        .copied()
        .filter(|x| x.0 > t1 + 1e-9)
        .collect();
    // Where the drawing ends, the lane goes back to what it was there.
    let back = match d.cc_base.last() {
        Some(l) if after.is_empty() && l.0 > t0 => vec![(t1, geo::lane_value_at(&d.cc_base, t1))],
        _ => Vec::new(),
    };
    let mut all = before;
    all.extend(steps);
    all.extend(back);
    all.extend(after);
    r.set_lane_pts(all);
    r.hint = Some((p, geo::lane_text(info, v)));
}

fn drag_to(
    r: &mut Roll,
    g: &Geo,
    bridge: &mut dyn Bridge,
    p: Pos2,
    mods: egui::Modifiers,
    snap_on: bool,
) {
    let Some(mut d) = r.drag.take() else { return };
    if !d.moved && (p - pos2(d.x0, d.y0)).length() < 3.0 {
        r.drag = Some(d);
        return;
    }
    d.moved = true;
    d.pos = p;
    r.hint = None;
    let free = mods.alt;
    match d.kind {
        Kind::Expr => expr_point(r, g, &mut d, p),
        Kind::Key => {
            let pitch = g.p(p.y.min(g.bottom - 1.0));
            if pitch != d.pitch {
                d.pitch = pitch;
                r.audition(bridge, pitch, 100);
            }
        }
        Kind::Start | Kind::End => {
            if let Some(c) = &r.clip {
                let b = snap(r, g, g.t(p.x), free, snap_on).max(0.0);
                d.at = if d.kind == Kind::Start {
                    b.min(c.span.end() - 1.0 / 64.0)
                } else {
                    b.max(c.span.offset + 1.0 / 64.0)
                };
                r.hint = Some((p, format!("{:.2}", d.at + 1.0)));
            }
        }
        Kind::CcMove | Kind::CcPaint => {
            let Some(info) = r.lane.as_deref().and_then(lane_info) else {
                r.drag = Some(d);
                return;
            };
            if d.kind == Kind::CcPaint {
                paint_cc(r, g, &mut d, p, &info);
            } else if let Some(&(t0, v0)) = d.cc_base.get(d.i) {
                let t = if mods.shift {
                    t0
                } else {
                    let raw = t0 + ((p.x - d.x0) / g.ppb as f32) as f64;
                    snap(r, g, raw, free, snap_on).max(0.0)
                };
                let v = g.cc_at(g.cc_y(v0, &info) + (p.y - d.y0), &info);
                let lo = if d.i > 0 {
                    d.cc_base[d.i - 1].0
                } else {
                    f64::NEG_INFINITY
                };
                let hi = d.cc_base.get(d.i + 1).map_or(f64::INFINITY, |x| x.0);
                let mut list = d.cc_base.clone();
                list[d.i] = (t.max(lo).min(hi), v);
                r.set_lane_pts(list);
                r.hint = Some((p, geo::lane_text(&info, v)));
            }
        }
        Kind::Box => {
            let (t0, t1) = (g.t(d.x0), g.t(p.x));
            let (r0, r1) = (g.row(d.y0), g.row(p.y.min(g.bottom - 1.0)));
            let (lo, hi) = (r0.min(r1), r0.max(r1));
            let pitches: HashSet<i32> = g.rows[lo..=hi.min(g.rows.len() - 1)]
                .iter()
                .copied()
                .collect();
            let inside = notes::in_box(&r.notes, t0, t1, 0, 127);
            r.sel = d
                .base_sel
                .iter()
                .copied()
                .chain(
                    inside
                        .into_iter()
                        .filter(|i| pitches.contains(&r.notes[*i].p)),
                )
                .collect();
        }
        Kind::Move => {
            let dt = snap_delta(((p.x - d.x0) / g.ppb as f32) as f64, g.grid, free, snap_on);
            let drow = ((p.y - d.y0) / g.row_h).round() as i32;
            r.notes = move_by(r, &d.start, dt, drow, &d.rows);
            if let Some(n) = r.notes.get(d.i) {
                let (pitch, v) = (n.p, n.v);
                r.hint = Some((p, r.row_name(pitch)));
                if pitch != d.pitch {
                    d.pitch = pitch;
                    r.audition(bridge, pitch, v);
                }
            }
        }
        Kind::Resize => {
            let grid = if free || !snap_on { 1.0 / 64.0 } else { g.grid };
            let Some(base) = d.start.get(d.i).cloned() else {
                r.drag = Some(d);
                return;
            };
            let end = (base.t + grid).max(if free || !snap_on {
                g.t(p.x)
            } else {
                snap(r, g, g.t(p.x), false, true)
            });
            let dd = end - base.end();
            r.notes = d
                .start
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    if r.sel.contains(&i) {
                        Note {
                            d: (n.d + dd).max(grid),
                            ..n.clone()
                        }
                    } else {
                        n.clone()
                    }
                })
                .collect();
            if d.made {
                r.notes[d.i].d = (end - base.t).max(grid);
            }
        }
        Kind::Velocity | Kind::VelLane => {
            if d.kind == Kind::Velocity || d.relative {
                let per = if d.kind == Kind::Velocity {
                    2.0
                } else {
                    (VEL_H - 14.0) / 126.0
                };
                let dv = (-(p.y - d.y0) / per).round() as i32;
                r.notes = notes::add_velocity(&d.start, &r.sel, dv);
            } else {
                r.notes = notes::set_velocity(&d.start, &BTreeSet::from([d.i]), g.vel_at(p.y));
            }
            if let Some(n) = r.notes.get(d.i) {
                r.hint = Some((p, format!("vel {}", n.v)));
            }
        }
    }
    r.drag = Some(d);
}

fn release(r: &mut Roll, bridge: &mut dyn Bridge, out: &mut Vec<Action>) {
    r.release(bridge);
    let Some(d) = r.drag.take() else { return };
    r.hint = None;
    match d.kind {
        Kind::Box | Kind::Key => {}
        Kind::Expr => {
            let name = notes::NOTE_EXPR
                .iter()
                .find(|x| x.0 == d.expr)
                .map_or("expression", |x| x.1)
                .to_lowercase();
            out.extend(r.commit(&format!("Note {name}")));
        }
        Kind::Start | Kind::End => {
            let (Some(c), Some(m), Some(id)) = (&r.clip, &r.meter, &r.id) else {
                return;
            };
            if !d.moved {
                return;
            }
            let mut changes = Obj::new();
            if d.kind == Kind::Start {
                if (d.at - c.span.offset).abs() < 1e-9 {
                    return;
                }
                // The clip keeps its place and its end; it plays from the new start.
                let b0 = m.map.beat_at(c.at);
                let len = m.map.time_at(b0 + c.span.end() - d.at) - c.at;
                changes.insert("offset", d.at);
                changes.insert("len", len.max(0.05));
                out.push(update(id, changes, "Clip start"));
            } else {
                if (d.at - c.span.end()).abs() < 1e-9 {
                    return;
                }
                changes.insert("len", c.span.len_to(&m.map, d.at));
                out.push(update(id, changes, "Clip end"));
            }
        }
        Kind::CcMove | Kind::CcPaint => {
            if d.moved {
                let label = if d.made {
                    "Add controller point"
                } else if d.kind == Kind::CcPaint {
                    "Draw controller"
                } else {
                    "Move controller point"
                };
                out.extend(r.commit(label));
            }
        }
        _ => {
            if d.made {
                if let Some(n) = r.notes.get(d.i) {
                    r.last_len = n.d;
                }
            }
            if d.kind == Kind::Resize && !d.made && d.moved {
                if let Some(n) = r.notes.get(d.i) {
                    r.last_len = n.d;
                }
            }
            if d.moved {
                let label = if d.made {
                    "Add note"
                } else {
                    match d.kind {
                        Kind::Move => "Move notes",
                        Kind::Resize => "Note length",
                        _ => "Velocity",
                    }
                };
                out.extend(r.commit(label));
            } else if d.erase {
                // Draw mode: a click on a note takes it away.
                if d.i < r.notes.len() {
                    r.notes.remove(d.i);
                }
                r.sel.clear();
                out.extend(r.commit("Delete note"));
            }
        }
    }
}

fn double_click(r: &mut Roll, g: &Geo, p: Pos2, snap_on: bool, out: &mut Vec<Action>) {
    if p.y < g.top() {
        // The ruler: the clip fits the width again.
        r.ppb = None;
        return;
    }
    if g.lane_on && p.y >= g.vel_bottom {
        let Some(info) = r.lane.as_deref().and_then(lane_info) else {
            return;
        };
        if let Some(i) = hit_cc(r, g, p, &info) {
            let mut pts = r.lane_pts();
            pts.remove(i);
            r.set_lane_pts(pts);
            r.cc_sel = None;
            out.extend(r.commit("Delete controller point"));
        }
        return;
    }
    if p.x < g.canvas.min.x + g.keys_w || p.y >= g.bottom || r.draw {
        return; // Draw mode: clicks do it
    }
    if let Some((i, _)) = hit(r, g, p) {
        r.notes.remove(i);
        r.sel.clear();
        out.extend(r.commit("Delete note"));
        return;
    }
    let n = note_at(r, g, p, snap_on);
    r.notes.push(n);
    r.sel = BTreeSet::from([r.notes.len() - 1]);
    out.extend(r.commit("Add note"));
}

// ---- Drawing ----

fn paint(ui: &Ui, r: &Roll, g: &Geo, tr: Transport) {
    let Some(c) = &r.clip else { return };
    let canvas = g.canvas;
    let p = ui.painter_at(canvas);
    p.rect_filled(canvas, CornerRadius::ZERO, t::SUNKEN);
    let sc = &c.scale;
    let pads = r.pad_mode();
    let folded = r.fold != Fold::All;
    let notes_area = Rect::from_min_max(pos2(canvas.min.x, g.top()), pos2(canvas.max.x, g.bottom));
    let pn = ui.painter_at(notes_area);
    let grid_x0 = canvas.min.x + g.keys_w;
    // Rows: in scale mode the scale's rows are lit and its root is marked.
    let mut mesh = Mesh::default();
    let visible = g.visible_rows() + 1;
    for i in g.scroll..(g.scroll + visible).min(g.rows.len()) {
        let pitch = g.rows[i];
        let y = g.top() + (i - g.scroll) as f32 * g.row_h;
        let black = !pads && BLACK[pitch.rem_euclid(12) as usize];
        let ins = sc.on && notes::in_scale(pitch, sc);
        let fill = if sc.on {
            if ins {
                t::ROLL_ROW_SCALE
            } else {
                t::ROLL_ROW_OUT
            }
        } else if black {
            t::ROLL_ROW_BLACK
        } else {
            t::ROLL_ROW
        };
        let row = Rect::from_min_max(pos2(grid_x0, y), pos2(canvas.max.x, y + g.row_h));
        mesh.add_colored_rect(row, fill);
        if sc.on && pitch.rem_euclid(12) == sc.root {
            mesh.add_colored_rect(row, t::ROLL_ROOT);
        }
        if pitch.rem_euclid(12) == 0 || folded {
            mesh.add_colored_rect(
                Rect::from_min_max(
                    pos2(grid_x0, y + g.row_h - 1.0),
                    pos2(canvas.max.x, y + g.row_h),
                ),
                if folded { t::ROLL_FOLD_LINE } else { t::LINE },
            );
        }
        // The key.
        let key = Rect::from_min_max(
            pos2(canvas.min.x, y),
            pos2(grid_x0 - 2.0, y + g.row_h - 1.0),
        );
        mesh.add_colored_rect(
            key,
            if black {
                t::ROLL_KEY_BLACK
            } else {
                t::ROLL_KEY_WHITE
            },
        );
        if ins {
            let col = if pitch.rem_euclid(12) == sc.root {
                t::ACCENT
            } else {
                t::ACCENT.gamma_multiply(0.55)
            };
            mesh.add_colored_rect(
                Rect::from_min_max(
                    pos2(grid_x0 - 5.0, y),
                    pos2(grid_x0 - 2.0, y + g.row_h - 1.0),
                ),
                col,
            );
        }
        if r.held.is_some_and(|h| h.1 == pitch) {
            mesh.add_colored_rect(key, t::ACCENT.gamma_multiply(0.6));
        }
    }
    pn.add(Shape::mesh(mesh));
    for i in g.scroll..(g.scroll + visible).min(g.rows.len()) {
        let pitch = g.rows[i];
        if pitch.rem_euclid(12) != 0 && !folded {
            continue;
        }
        let y = g.top() + (i - g.scroll) as f32 * g.row_h;
        let black = !pads && BLACK[pitch.rem_euclid(12) as usize];
        let galley = widgets::elided(
            ui,
            &r.row_name(pitch),
            g.keys_w - 8.0,
            if black { t::MUTED } else { t::QUIET },
        );
        pn.galley(
            pos2(canvas.min.x + 4.0, y + (g.row_h - galley.size().y) / 2.0),
            galley,
            t::QUIET,
        );
    }
    // The grid: bars, beats, the grid's lines.
    let span_end = g.t(canvas.max.x);
    let mut lines = Mesh::default();
    if let Some(m) = &r.meter {
        let base = c.span.base;
        let step = g.grid.max(1.0 / 64.0);
        let mut bar = m.bar_at((base + g.from).max(0.0));
        let mut n = 0;
        while bar.b0 - base <= span_end && n < 4000 {
            let q = 4.0 / bar.unit;
            let mut b = bar.b0;
            while b < bar.b0 + bar.beats - 1e-9 && n < 4000 {
                let tb = b - base;
                if tb >= g.from - 1e-9 && tb <= span_end {
                    let x = g.x(tb).round();
                    let on_bar = (b - bar.b0).abs() < 1e-9;
                    let on_beat = ((b - bar.b0) / q - ((b - bar.b0) / q).round()).abs() < 1e-6;
                    let col = if on_bar {
                        t::GRID_BAR
                    } else if on_beat {
                        t::GRID_BEAT
                    } else {
                        t::ROLL_GRID
                    };
                    lines.add_colored_rect(
                        Rect::from_min_max(pos2(x, g.top()), pos2(x + 1.0, g.bottom)),
                        col,
                    );
                }
                b += step.min(bar.beats);
                n += 1;
            }
            bar = m.bar_at(bar.b0 + bar.beats + 1e-9);
        }
    }
    // Outside the clip's start and end: shaded.
    let (xs, xe) = (g.x(c.span.offset), g.x(c.span.end()));
    if xs > grid_x0 {
        lines.add_colored_rect(
            Rect::from_min_max(pos2(grid_x0, g.top()), pos2(xs, g.bottom)),
            t::ROLL_OUTSIDE,
        );
    }
    if xe < canvas.max.x {
        lines.add_colored_rect(
            Rect::from_min_max(pos2(xe.max(grid_x0), g.top()), pos2(canvas.max.x, g.bottom)),
            t::ROLL_OUTSIDE,
        );
    }
    pn.add(Shape::mesh(lines));
    // The notes: one mesh (5,000 notes cost a few draw calls, not thousands).
    let notes_clip = Rect::from_min_max(pos2(grid_x0, g.top()), pos2(canvas.max.x, g.bottom));
    let pnotes = ui.painter_at(notes_clip);
    let mut mesh = Mesh::default();
    let mut expr: Vec<Shape> = Vec::new();
    let (x_lo, x_hi) = (grid_x0, canvas.max.x);
    for (i, n) in r.notes.iter().enumerate() {
        let Some(y) = g.y(n.p) else { continue };
        if y + g.row_h < g.top() || y > g.bottom {
            continue;
        }
        let x0 = g.x(n.t);
        let x1 = g.x(n.end()).max(x0 + 3.0);
        if x1 < x_lo || x0 > x_hi {
            continue;
        }
        let out_of_scale = sc.on && !pads && !notes::in_scale(n.p, sc);
        let own = if r.multi.is_some() {
            r.span_colors.get(r.owner_of(n)).copied().unwrap_or(c.color)
        } else {
            c.color
        };
        let base = if out_of_scale { t::MONITOR } else { own };
        let alpha = 0.45 + 0.55 * (n.v as f32 / 127.0);
        let body = Rect::from_min_max(pos2(x0 + 0.5, y + 0.5), pos2(x1 - 0.5, y + g.row_h - 0.5));
        let selected = r.sel.contains(&i);
        if selected {
            mesh.add_colored_rect(body, Color32::WHITE);
            mesh.add_colored_rect(body.shrink(1.5), base.gamma_multiply(alpha));
        } else {
            mesh.add_colored_rect(body, base.gamma_multiply(alpha));
        }
        if n.rest.is_some() {
            // A chance below 100%: a bar along the bottom as long as the chance; a velocity
            // range: a tick at the top end.
            if let Some(ch) = n
                .field("chance")
                .and_then(Value::as_f64)
                .filter(|c| *c < 1.0)
            {
                let w = x1 - x0 - 2.0;
                let bar = Rect::from_min_size(pos2(x0 + 1.0, y + g.row_h - 3.0), vec2(w, 2.0));
                mesh.add_colored_rect(bar, Color32::from_black_alpha(140));
                mesh.add_colored_rect(
                    Rect::from_min_size(bar.min, vec2((w * ch as f32).max(1.0), 2.0)),
                    Color32::WHITE,
                );
            }
            if let Some(vr) = n
                .field("velRange")
                .and_then(Value::as_f64)
                .filter(|v| *v != 0.0)
            {
                let top = if vr > 0.0 { y + 1.0 } else { y + g.row_h / 2.0 };
                mesh.add_colored_rect(
                    Rect::from_min_size(pos2(x1 - 3.0, top), vec2(2.0, g.row_h / 2.0 - 1.0)),
                    Color32::from_white_alpha(217),
                );
            }
            // Its own expression (MPE): the bend as a line from the middle (a row a
            // semitone), slide and pressure inside the note, low to high.
            for (k, col) in [
                ("bend", Color32::WHITE),
                ("slide", t::ROLL_SLIDE),
                ("pressure", t::ROLL_PRESSURE),
            ] {
                let pts = pts_of(n.field(k));
                if pts.is_empty() {
                    continue;
                }
                let yv = |v: f64| {
                    if k == "bend" {
                        y + g.row_h / 2.0 - v as f32 * g.row_h
                    } else {
                        y + g.row_h - 1.0 - v as f32 * (g.row_h - 2.0)
                    }
                };
                let mut line: Vec<Pos2> = pts
                    .iter()
                    .map(|(tt, v)| pos2(g.x(n.t + tt), yv(*v)))
                    .collect();
                line.push(pos2(x1, yv(pts[pts.len() - 1].1)));
                expr.push(Shape::line(
                    line,
                    Stroke::new(1.25, col.gamma_multiply(0.9)),
                ));
            }
        }
    }
    pnotes.add(Shape::mesh(mesh));
    pnotes.extend(expr);
    // The selection box.
    if let Some(d) = r.drag.as_ref().filter(|d| d.kind == Kind::Box && d.moved) {
        let b = Rect::from_two_pos(pos2(d.x0, d.y0), d.pos);
        pnotes.rect(
            b,
            CornerRadius::ZERO,
            t::BOX,
            Stroke::new(1.0, t::BOX_LINE),
            StrokeKind::Inside,
        );
    }
    // The ruler: bar numbers, the clip's markers.
    let ruler = Rect::from_min_size(canvas.min, vec2(canvas.width(), RULER));
    p.rect_filled(ruler, CornerRadius::ZERO, t::RULER);
    if let Some(m) = &r.meter {
        let base = c.span.base;
        let mut bar = m.bar_at((base + g.from).max(0.0));
        let mut n = 0;
        let mut last_x = f32::NEG_INFINITY;
        while bar.b0 - base <= span_end && n < 2000 {
            let x = g.x(bar.b0 - base).round();
            if x >= grid_x0 {
                p.rect_filled(
                    Rect::from_min_size(pos2(x, ruler.max.y - 8.0), vec2(1.0, 8.0)),
                    CornerRadius::ZERO,
                    t::MUTED,
                );
                if x - last_x >= 28.0 {
                    p.text(
                        pos2(x + 3.0, ruler.center().y - 1.0),
                        Align2::LEFT_CENTER,
                        format!("{}", bar.bar as i64 + 1),
                        t::small(),
                        t::MUTED,
                    );
                    last_x = x;
                }
            }
            bar = m.bar_at(bar.b0 + bar.beats + 1e-9);
            n += 1;
        }
    }
    let drag_at = |k: Kind| {
        r.drag
            .as_ref()
            .filter(|d| d.kind == k && d.moved)
            .map(|d| d.at)
    };
    // Several clips: each one's span along the ruler, in its track's colour.
    for (i, x) in r.spans.iter().enumerate() {
        let (a, b) = (g.x(x.3).max(grid_x0), g.x(x.4));
        if b > a {
            p.rect_filled(
                Rect::from_min_max(pos2(a, ruler.max.y - 3.0), pos2(b - 1.0, ruler.max.y)),
                CornerRadius::ZERO,
                r.span_colors.get(i).copied().unwrap_or(t::ACCENT),
            );
        }
    }
    let sx = g.x(drag_at(Kind::Start).unwrap_or(c.span.offset));
    let ex = g.x(drag_at(Kind::End).unwrap_or(c.span.end()));
    for (x, start) in [(sx, true), (ex, false)] {
        if x < grid_x0 - 1.0 || x > canvas.max.x + 1.0 {
            continue;
        }
        let tip = if start { 7.0 } else { -7.0 };
        p.add(Shape::convex_polygon(
            vec![
                pos2(x, ruler.min.y + 2.0),
                pos2(x + tip, ruler.min.y + 2.0),
                pos2(x, ruler.min.y + 11.0),
            ],
            t::ACCENT,
            Stroke::NONE,
        ));
        p.rect_filled(
            Rect::from_min_max(pos2(x - 0.5, ruler.min.y + 2.0), pos2(x + 0.5, g.bottom)),
            CornerRadius::ZERO,
            t::ACCENT.gamma_multiply(0.6),
        );
    }
    p.hline(
        canvas.x_range(),
        ruler.max.y - 0.5,
        Stroke::new(1.0, t::LINE),
    );
    // The velocity lane.
    let vel = Rect::from_min_max(
        pos2(canvas.min.x, g.bottom),
        pos2(canvas.max.x, g.vel_bottom),
    );
    p.rect_filled(vel, CornerRadius::ZERO, t::BG);
    p.hline(vel.x_range(), vel.min.y + 0.5, Stroke::new(1.0, t::LINE));
    for v in [32, 64, 96] {
        let y = g.vel_y(v).round();
        p.rect_filled(
            Rect::from_min_max(pos2(grid_x0, y), pos2(canvas.max.x, y + 1.0)),
            CornerRadius::ZERO,
            t::ROLL_GRID,
        );
    }
    p.text(
        pos2(canvas.min.x + 6.0, vel.min.y + 12.0),
        Align2::LEFT_CENTER,
        "VELOCITY",
        t::small(),
        t::QUIET,
    );
    let pv = ui.painter_at(Rect::from_min_max(pos2(grid_x0 - 2.0, vel.min.y), vel.max));
    // One bar per pixel column, the loudest (a dense clip draws a column's bars over each
    // other: the tallest is what shows), selected ones over the rest.
    let cols = (canvas.max.x - grid_x0 + 4.0).max(1.0) as usize;
    let mut tall = vec![0i32; cols];
    let mut tall_sel = vec![0i32; cols];
    for (i, n) in r.notes.iter().enumerate() {
        let x = g.x(n.t).round();
        if x < grid_x0 - 2.0 || x > canvas.max.x {
            continue;
        }
        let col = ((x - grid_x0 + 2.0) as usize).min(cols - 1);
        let list = if r.sel.contains(&i) {
            &mut tall_sel
        } else {
            &mut tall
        };
        list[col] = list[col].max(n.v);
    }
    let mut bars = Mesh::default();
    for (list, col) in [
        (&tall, c.color.gamma_multiply(0.7)),
        (&tall_sel, Color32::WHITE.gamma_multiply(0.95)),
    ] {
        for (k, v) in list.iter().enumerate() {
            if *v == 0 {
                continue;
            }
            let x = grid_x0 - 2.0 + k as f32;
            let top = g.vel_y(*v);
            bars.add_colored_rect(
                Rect::from_min_max(pos2(x, top), pos2(x + 2.0, g.vel_bottom - 6.0)),
                col,
            );
            bars.add_colored_rect(
                Rect::from_min_size(pos2(x - 1.0, top - 1.0), vec2(5.0, 3.0)),
                col,
            );
        }
    }
    pv.add(Shape::mesh(bars));
    if g.lane_on {
        paint_lane(ui, r, g, c.color);
    }
    // A readout while dragging (velocity, the note under a moved note).
    if let Some((at, text)) = &r.hint {
        let galley = ui
            .painter()
            .layout_no_wrap(text.clone(), t::small(), t::TEXT);
        let w = galley.size().x + 10.0;
        let pos = pos2(
            (at.x + 12.0).min(canvas.max.x - w - 4.0),
            (at.y - 22.0).max(g.top() + 2.0),
        );
        let b = Rect::from_min_size(pos, vec2(w, 16.0));
        p.rect_filled(b, CornerRadius::same(t::RADIUS_CHIP), t::PANEL_2);
        p.galley(
            pos2(b.min.x + 5.0, b.center().y - galley.size().y / 2.0),
            galley,
            t::TEXT,
        );
    }
    // The playhead, inside the view.
    if let Some(m) = &r.meter {
        let b = m.map.beat_at(tr.position / RATE) - c.span.base;
        let x = g.x(b);
        if x >= grid_x0 && x <= canvas.max.x && (tr.playing || tr.position > 0.0) {
            p.rect_filled(
                Rect::from_min_max(pos2(x, canvas.min.y), pos2(x + 1.5, canvas.max.y)),
                CornerRadius::ZERO,
                t::ACCENT,
            );
        }
    }
}

fn paint_lane(ui: &Ui, r: &Roll, g: &Geo, color: Color32) {
    let Some(info) = r.lane.as_deref().and_then(lane_info) else {
        return;
    };
    let canvas = g.canvas;
    let top = g.vel_bottom;
    let area = Rect::from_min_max(pos2(canvas.min.x, top), canvas.max);
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::ZERO, t::BG);
    p.hline(area.x_range(), top + 0.5, Stroke::new(1.0, t::LINE));
    let grid_x0 = canvas.min.x + g.keys_w;
    let mid = g
        .cc_y(
            if info.kind == 1 {
                0.0
            } else {
                (info.min + info.max) / 2.0
            },
            &info,
        )
        .round();
    p.rect_filled(
        Rect::from_min_max(pos2(grid_x0, mid), pos2(canvas.max.x, mid + 1.0)),
        CornerRadius::ZERO,
        t::ROLL_GRID,
    );
    p.text(
        pos2(canvas.min.x + 6.0, top + 12.0),
        Align2::LEFT_CENTER,
        info.short.to_uppercase(),
        t::small(),
        t::QUIET,
    );
    let pts = r.lane_pts();
    if pts.is_empty() {
        p.text(
            pos2(grid_x0 + 8.0, (g.lane_top() + g.lane_bottom()) / 2.0),
            Align2::LEFT_CENTER,
            if r.draw {
                "Drag to draw"
            } else {
                "Click to add a point"
            },
            t::small(),
            t::LINE_HOVER,
        );
        return;
    }
    let pl = ui.painter_at(Rect::from_min_max(pos2(grid_x0, top + 1.0), canvas.max));
    let mut line = vec![pos2(grid_x0, g.cc_y(pts[0].1, &info))];
    line.extend(pts.iter().map(|(tt, v)| pos2(g.x(*tt), g.cc_y(*v, &info))));
    line.push(pos2(canvas.max.x, g.cc_y(pts[pts.len() - 1].1, &info)));
    pl.add(Shape::line(line, Stroke::new(1.5, color)));
    if (pts.len() as f32) < (canvas.width() - g.keys_w) / 4.0 {
        for (i, (tt, v)) in pts.iter().enumerate() {
            let on = r.cc_sel == Some(i);
            let s = if on { 3.0 } else { 2.0 };
            pl.rect_filled(
                Rect::from_center_size(pos2(g.x(*tt), g.cc_y(*v, &info)), vec2(s * 2.0, s * 2.0)),
                CornerRadius::ZERO,
                if on { Color32::WHITE } else { color },
            );
        }
    }
}
