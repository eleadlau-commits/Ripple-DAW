//! Automation in the arrangement (the page's automation mode, Shift+A: app/web/lite/app.js
//! startAuto, timeline.js drawAutomation, retlanes.js): each track's lane shows the envelope of
//! the parameter its head's picker chose (volume first; pan, sends, each device's parameters
//! from the device kinds' manifests, removed devices' and plug-in parameters that are
//! automated), over its clips, which step back. A click adds a point (on the grid; Alt: off
//! it), a drag moves one (Shift: only its value) or the line between two, Alt-drag bends the
//! line into a curve, a double-click deletes a point. The return tracks and the master show
//! theirs in their rows. The knobs follow their envelopes as the song plays; moving one by hand
//! overrides its envelope (Live's), until Re-enable Automation (Alt+Shift+A); with the
//! Automation Arm on (Alt+A) and the song recording, a knob's moves are written as automation
//! (Live's touch writing).
//!
//! Every edit is ripple-song's `setAutomation` (one undo step); which parameter each lane shows,
//! the mode and the arm are the view's (as the page's `ui.autoKeys`, not saved).
//!
//! - `env.rs`: the envelope's arithmetic (heights, values, grabbing, adding, moving, curves,
//!   thinning, writing a pass, readouts), tested;
//! - `params.rs`: the parameters' names, ranges and scales (generated from core/lite.js);
//! - here: the view's state, reading envelopes from the mirror, the picker's list, drawing.

pub mod env;
pub mod keys;
pub mod params;
pub mod rec;
pub mod shapes;
pub mod work;

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use egui::{pos2, Align2, CornerRadius, Painter, Rect, Shape, Stroke};
use ripple_song::json::Value;
use ripple_song::Song;

use crate::tokens as t;
use env::{Band, Point};

/// The lanes the song gives return `r` (`RETURN_LANE + r`) and the master.
pub const RETURN_LANE: usize = 4096;
pub const MASTER_LANE: usize = 65535;

/// The parameter a lane shows when none was picked.
pub const DEFAULT_KEY: &str = "gain";

/// Under a clip's header band a press edits the envelope; inside it, only on a point or line
/// (the band moves clips: app.js autoLane).
pub const CLIP_BAND: f32 = 18.0;

/// A gesture on an envelope.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvDrag {
    pub lane: usize,
    pub key: String,
    pub base: Vec<Point>,
    pub points: Vec<Point>,
    pub how: DragHow,
    /// The press added the point it drags.
    pub added: bool,
    /// Where the press was (screen).
    pub y0: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragHow {
    Point(usize),
    Segment(usize),
    Curve(usize),
    /// Draw Mode: steps painted, one a grid cell (its length in seconds).
    Paint(f64),
}

/// A lane that has the keyboard (autokeys.js `ui.autoFocus`): its insert marker, at most one
/// selected breakpoint, and the edit pending on it (written on Enter, dropped on Escape).
#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    pub lane: usize,
    pub key: String,
    /// The insert marker (s).
    pub at: f64,
    pub sel: Option<usize>,
    /// The envelope before and during a pending edit.
    pub base: Option<Vec<Point>>,
    pub points: Option<Vec<Point>>,
    /// The selected breakpoint's index when the edit began.
    pub from: Option<usize>,
    /// A value being typed.
    pub typed: String,
}

/// The last edit committed from the keyboard: Ctrl+Z right after selects its breakpoint again.
#[derive(Clone, Debug, PartialEq)]
pub struct Committed {
    pub lane: usize,
    pub key: String,
    pub i: Option<usize>,
    pub label: String,
}

/// A control's moves being written as automation (Automation Arm, recording): held by hand
/// (Touch), or let go in Latch mode and still writing its last value (`rec.rs`).
#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub lane: usize,
    pub key: String,
    /// The control's value before the pass.
    pub before: f64,
    pub t0: f64,
    pub written: Vec<(f64, f64)>,
    /// The envelope the pass writes over (as it was when the pass began).
    pub base: Vec<Point>,
    /// Where the pass has got to (the playhead, s).
    pub last: f64,
    /// Let go in Latch mode: it goes on writing its last value until the transport stops.
    pub latched: bool,
    /// What the engine hears live while the pass writes (none: the source keeps its own
    /// value, as a plug-in's window does).
    pub target: Option<crate::arrange::LiveTarget>,
    /// A source with no let-go of its own (a plug-in's audio half): let go after this pause
    /// (s, wall clock), from `wall`, the time of its last move. None: let go by hand.
    pub timed: Option<f64>,
    pub wall: f64,
}

/// The view's automation state.
#[derive(Clone, Debug, Default)]
pub struct Auto {
    /// Automation mode (Shift+A).
    pub on: bool,
    /// Which parameter each lane shows (tracks by lane, returns and the master by theirs).
    keys: HashMap<usize, String>,
    /// The Automation Arm (Alt+A): moves made while recording are written.
    pub armed: bool,
    /// Envelopes overridden by hand (lane, key): greyed, not played until re-enabled.
    pub overrides: BTreeSet<(usize, String)>,
    pub drag: Option<EnvDrag>,
    /// The point under the pointer: (lane, index).
    pub hot: Option<(usize, usize)>,
    /// The lane whose parameter picker is open.
    pub picker: Option<usize>,
    pub picker_opened: bool,
    /// Where the open picker hangs (screen).
    pub picker_at: egui::Pos2,
    /// The passes being written (held, latched, or a plug-in window's).
    pub passes: Vec<Pass>,
    /// Plug-in parameters a window holds (beginEdit until endEdit): (lane, key).
    pub holding: BTreeSet<(usize, String)>,
    /// When a press added a point (egui time), so the double-click that follows doesn't
    /// delete it.
    pub added_at: Option<f64>,
    /// Draw Mode (B): a drag across a lane paints steps on the grid.
    pub draw_mode: bool,
    /// Lock Envelopes: automation stays put when clips move (off: it goes with them).
    pub lock: bool,
    /// Latch: a control touched while writing keeps writing its last value until the
    /// transport stops (off: Touch).
    pub latch: bool,
    /// The lane that has the keyboard.
    pub focus: Option<Focus>,
    pub committed: Option<Committed>,
    /// Commands made outside a command's run (a press that moved the focus commits the edit
    /// pending on the lane before): applied by the workspace each frame.
    pub queued: Vec<Value>,
    /// The character of the key that ran `auto-key-type`.
    pub typed_key: Option<char>,
    /// A press gave a lane the keys this frame (the piano roll lets go of them).
    pub took_keys: bool,
    cache: Cache,
}

/// Envelopes read from the mirror, kept until it changes.
#[derive(Clone, Debug, Default)]
struct Cache {
    version: Option<u64>,
    /// Track lane → its index in the room's `tracks`.
    index: HashMap<usize, usize>,
    envs: HashMap<(usize, String), Rc<Vec<Point>>>,
}

impl Auto {
    /// The parameter `lane` shows.
    pub fn key(&self, lane: usize) -> &str {
        self.keys.get(&lane).map_or(DEFAULT_KEY, String::as_str)
    }

    /// Shows `key` on `lane`'s lane.
    pub fn set_key(&mut self, lane: usize, key: &str) {
        if key == DEFAULT_KEY {
            self.keys.remove(&lane);
        } else {
            self.keys.insert(lane, key.to_string());
        }
    }

    /// Whether `lane`'s `key` is overridden by hand.
    pub fn overridden(&self, lane: usize, key: &str) -> bool {
        self.overrides.contains(&(lane, key.to_string()))
    }

    /// A track command renumbered the lanes (`map[old] = new`, -1 gone): the choices and
    /// overrides move with their tracks.
    pub fn relane(&mut self, map: &[f64]) {
        let to = |l: usize| -> Option<usize> {
            if l >= RETURN_LANE {
                return Some(l);
            }
            map.get(l)
                .copied()
                .filter(|n| *n >= 0.0)
                .map(|n| n as usize)
        };
        self.keys = self
            .keys
            .drain()
            .filter_map(|(l, k)| Some((to(l)?, k)))
            .collect();
        self.overrides = std::mem::take(&mut self.overrides)
            .into_iter()
            .filter_map(|(l, k)| Some((to(l)?, k)))
            .collect();
        self.drag = None;
        self.hot = None;
        self.picker = None;
        self.passes.clear();
        self.focus = None;
        self.committed = None;
    }

    fn fresh(&mut self, song: &Song, version: u64) {
        if self.cache.version == Some(version) {
            return;
        }
        self.cache.envs.clear();
        self.cache.index.clear();
        if let Some(Value::Arr(list)) = song.room().get("tracks") {
            for (i, t) in list.iter().enumerate() {
                if let Some(l) = t.get("lane").and_then(Value::as_f64) {
                    if l >= 0.0 && l.fract() == 0.0 {
                        self.cache.index.entry(l as usize).or_insert(i);
                    }
                }
            }
        }
        self.cache.version = Some(version);
    }

    /// The owner of `lane` as saved: a track, a return (`RETURN_LANE + r`) or the master.
    pub fn saved<'s>(&mut self, song: &'s Song, version: u64, lane: usize) -> Option<&'s Value> {
        self.fresh(song, version);
        let room = song.room();
        if lane == MASTER_LANE {
            return room.get("master");
        }
        if lane >= RETURN_LANE {
            return room
                .get("returns")
                .and_then(Value::as_arr)
                .and_then(|r| r.get(lane - RETURN_LANE));
        }
        let i = *self.cache.index.get(&lane)?;
        room.get("tracks").and_then(Value::as_arr)?.get(i)
    }

    /// The envelope `key` of `lane` as the mirror has it (read once per change of the song).
    pub fn points(&mut self, song: &Song, version: u64, lane: usize, key: &str) -> Rc<Vec<Point>> {
        if let Some(p) = self
            .focus
            .as_ref()
            .filter(|f| f.lane == lane && f.key == key)
            .and_then(|f| f.points.as_ref())
        {
            return Rc::new(p.clone());
        }
        self.fresh(song, version);
        if let Some(p) = self.cache.envs.get(&(lane, key.to_string())) {
            return p.clone();
        }
        let saved = self.saved(song, version, lane);
        let pts = Rc::new(envelope(saved, key));
        self.cache.envs.insert((lane, key.to_string()), pts.clone());
        pts
    }
}

impl Auto {
    /// The envelope `key` of `lane` as saved (not an edit pending from the keyboard).
    pub fn saved_points(
        &mut self,
        song: &Song,
        version: u64,
        lane: usize,
        key: &str,
    ) -> Vec<Point> {
        let pending = self.focus.as_mut().and_then(|f| f.points.take());
        let out = self.points(song, version, lane, key).to_vec();
        if let (Some(f), Some(p)) = (self.focus.as_mut(), pending) {
            f.points = Some(p);
        }
        out
    }
}

/// An owner's envelope `key` as saved, made valid (ripple-song automation_of: in range, in time
/// order, only keys automation can move).
pub fn envelope(saved: Option<&Value>, key: &str) -> Vec<Point> {
    let raw = saved
        .and_then(|s| s.get("automation"))
        .and_then(|a| a.get(key));
    if raw.is_none() {
        return Vec::new();
    }
    let pts = ripple_song::automation::points_of(raw, key);
    env::points_from(Some(&Value::Arr(pts)))
}

/// The keys an owner has envelopes for.
pub fn automated_keys(saved: Option<&Value>) -> Vec<String> {
    match saved.and_then(|s| s.get("automation")) {
        Some(Value::Obj(o)) => o
            .iter()
            .filter(|(_, v)| v.as_arr().is_some_and(|a| !a.is_empty()))
            .map(|(k, _)| k.clone())
            .collect(),
        _ => Vec::new(),
    }
}

/// A dotted path into a device's settings (lite.js getPath).
fn path<'v>(d: &'v Value, field: &str) -> Option<&'v Value> {
    let mut v = d;
    for part in field.split('.') {
        v = match v {
            Value::Arr(a) => a.get(part.parse::<usize>().ok()?)?,
            _ => v.get(part)?,
        };
    }
    Some(v)
}

/// The devices of an owner, racks' chains walked into (ripple-song flat_devices, the page's
/// flatDevices).
fn devices(saved: Option<&Value>) -> Vec<&Value> {
    match saved.and_then(|s| s.get("devices")) {
        Some(Value::Arr(list)) => ripple_song::devices::flat_devices(list)
            .into_iter()
            .filter(|d| ripple_song::devices::kind_of(d) != "plugin")
            .collect(),
        _ => Vec::new(),
    }
}

fn find_device<'v>(saved: Option<&'v Value>, id: &str) -> Option<&'v Value> {
    devices(saved)
        .into_iter()
        .find(|d| d.get("id").and_then(Value::as_str) == Some(id))
}

fn is_rack(kind: &str) -> bool {
    ["rack", "instrumentRack", "drumRack", "midiRack"].contains(&kind)
}

/// A macro field's number (`macro3` → 3).
fn macro_index(field: &str) -> Option<usize> {
    field.strip_prefix("macro")?.parse().ok()
}

/// What an owner's `key` is with no automation: the fader, pan, send or device setting as set
/// (lite.js staticValue). `gain`/`pan` are the owner's as read (a track's normal form).
pub fn static_value(saved: Option<&Value>, key: &str, gain: f64, pan: f64) -> f64 {
    match key {
        "gain" => return gain,
        "pan" => return pan,
        _ => {}
    }
    if let Some((slot, id)) = env::plug_of(key) {
        return saved
            .and_then(|s| s.get("plugins"))
            .and_then(Value::as_arr)
            .and_then(|l| {
                l.iter()
                    .find(|p| p.get("slot").and_then(Value::as_f64) == Some(slot as f64))
            })
            .and_then(|p| p.get("values"))
            .and_then(|v| match v {
                Value::Arr(a) => a.get(id as usize).and_then(Value::as_f64),
                o => o.get(&id.to_string()).and_then(Value::as_f64),
            })
            .unwrap_or(0.5);
    }
    let Some(a) = env::info(key) else { return 0.0 };
    if let Some(m) = params::MIXER.iter().find(|m| m.0 == key) {
        return saved
            .and_then(|s| s.get("sends"))
            .and_then(Value::as_arr)
            .and_then(|l| l.get(m.4.max(0) as usize))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
    }
    let Some((id, field)) = env::dev_of(key) else {
        return a.min;
    };
    let Some(d) = find_device(saved, id) else {
        return a.min;
    };
    if is_rack(a.kind) {
        if let Some(n) = macro_index(field) {
            return d
                .get("macros")
                .and_then(Value::as_arr)
                .and_then(|m| m.get(n))
                .and_then(|m| m.get("value"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
        }
    }
    match path(d, field) {
        Some(Value::Num(v)) => *v,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        _ => a.min,
    }
}

/// A device's name (lite.js deviceName): a rack's own or its kind's; others their kind's with
/// the number their id ends in.
pub fn device_name(d: &Value) -> String {
    let kind = ripple_song::devices::kind_of(d);
    let base = env::kind(kind).map_or("Device", |k| k.1);
    if is_rack(kind) {
        return d
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
            .unwrap_or(base)
            .to_string();
    }
    let id = d.get("id").and_then(Value::as_str).unwrap_or("");
    match id.rsplit_once('-') {
        Some((_, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
            format!("{base} {n}")
        }
        _ => base.to_string(),
    }
}

/// What a lane's parameter is called (lite.js autoName): a device's parameter by its name (a
/// rack's macro by the macro's; numbered when the chain has two of that kind), a plug-in's by
/// the plug-in's own name for it.
pub fn auto_name(saved: Option<&Value>, key: &str) -> String {
    if let Some((id, field)) = env::dev_of(key) {
        let a = env::info(key);
        let kind = env::kind_of_id(id);
        let all = devices(saved);
        let same: Vec<&&Value> = all
            .iter()
            .filter(|d| ripple_song::devices::kind_of(d) == kind)
            .collect();
        let n = same
            .iter()
            .position(|d| d.get("id").and_then(Value::as_str) == Some(id));
        let rack_macro = is_rack(kind)
            .then(|| macro_index(field))
            .flatten()
            .and_then(|i| {
                let d = find_device(saved, id)?;
                let name = d
                    .get("macros")?
                    .as_arr()?
                    .get(i)?
                    .get("name")?
                    .as_str()?
                    .to_string();
                Some(format!("{}: {name}", device_name(d)))
            });
        if let Some(m) = rack_macro {
            return m;
        }
        let name = a.map_or(key.to_string(), |a| a.name.to_string());
        return match n {
            Some(n) if same.len() > 1 => format!("{name} {}", n + 1),
            _ => name,
        };
    }
    if let Some((slot, id)) = env::plug_of(key) {
        let plug = saved
            .and_then(|s| s.get("plugins"))
            .and_then(Value::as_arr)
            .and_then(|l| {
                l.iter()
                    .find(|p| p.get("slot").and_then(Value::as_f64) == Some(slot as f64))
            });
        let name = plug
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
            .unwrap_or("Plug-in");
        let pname = plug
            .and_then(|p| p.get("names"))
            .and_then(|n| match n {
                Value::Arr(a) => a.get(id as usize).and_then(Value::as_str),
                o => o.get(&id.to_string()).and_then(Value::as_str),
            })
            .map_or(format!("#{id}"), str::to_string);
        return format!("{name}: {pname}");
    }
    env::info(key).map_or(key.to_string(), |a| a.name.to_string())
}

/// One entry of the picker: its key, its name, whether it has an envelope.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub key: String,
    pub name: String,
    pub automated: bool,
}

/// The parameters an owner's lane can show, in groups as the page's picker lists them (app.js
/// fillHead, retlanes.js laneParams): the mixer's (a return's sends only to the returns after
/// it, the master's volume alone), each device's, removed devices' that are automated, and
/// automated plug-in parameters (and `current`, when it is a plug-in's). `returns`: how many
/// return tracks the song has.
pub fn lane_params(
    saved: Option<&Value>,
    lane: usize,
    returns: usize,
    current: &str,
) -> Vec<(String, Vec<Param>)> {
    let auto = automated_keys(saved);
    let has = |k: &str| auto.iter().any(|a| a == k);
    let param = |key: String| Param {
        name: auto_name(saved, &key),
        automated: has(&key),
        key,
    };
    let mut groups = Vec::new();
    let mixer: Vec<Param> = if lane == MASTER_LANE {
        vec![param("gain".into())]
    } else {
        params::MIXER
            .iter()
            .filter(|m| {
                if lane >= RETURN_LANE {
                    let r = (lane - RETURN_LANE) as i32;
                    m.4 < 0 || (m.4 > r && (m.4 as usize) < returns)
                } else {
                    true
                }
            })
            .map(|m| param(m.0.to_string()))
            .collect()
    };
    groups.push(("Mixer".to_string(), mixer));
    for d in devices(saved) {
        let Some(id) = d.get("id").and_then(Value::as_str) else {
            continue;
        };
        let kind = ripple_song::devices::kind_of(d);
        let Some((_, _, ps)) = env::kind(kind) else {
            continue;
        };
        let macros = d.get("macros").and_then(Value::as_arr).map_or(0, Vec::len);
        let list: Vec<Param> = ps
            .iter()
            .filter(|p| !is_rack(kind) || macro_index(p.0).is_none_or(|i| i < macros))
            .map(|p| param(env::dev_key(id, p.0)))
            .collect();
        if !list.is_empty() {
            groups.push((device_name(d), list));
        }
    }
    let gone: Vec<Param> = auto
        .iter()
        .filter(|k| env::dev_of(k).is_some_and(|(id, _)| find_device(saved, id).is_none()))
        .map(|k| param(k.clone()))
        .collect();
    if !gone.is_empty() {
        groups.push(("Removed devices".into(), gone));
    }
    let mut plugs: Vec<String> = auto
        .iter()
        .filter(|k| env::plug_of(k).is_some())
        .cloned()
        .collect();
    if env::plug_of(current).is_some() && !plugs.iter().any(|k| k == current) {
        plugs.push(current.to_string());
    }
    if !plugs.is_empty() {
        groups.push(("Plug-ins".into(), plugs.into_iter().map(param).collect()));
    }
    groups
}

/// What the lane draws: the envelope through its points (curves sampled every few points),
/// flat before the first and after the last, its points (the hot one larger), or a dashed line
/// at the set value when it has none; its name and the value at the playhead at the foot
/// (timeline.js drawAutomation).
pub struct LanePaint<'a> {
    pub key: &'a str,
    pub band: Band,
    pub points: &'a [Point],
    pub static_value: f64,
    pub overridden: bool,
    pub hot: Option<usize>,
    pub name: &'a str,
    /// The playhead (s): the value there is read out, a dot on the line.
    pub playhead: f64,
}

/// Draws a lane's envelope in `rect` (the row, clipped to the lanes); `xs` turns seconds into x.
pub fn paint_lane(
    p: &Painter,
    rect: Rect,
    xs: impl Fn(f64) -> f32,
    time_at: impl Fn(f32) -> f64,
    l: &LanePaint<'_>,
) {
    let p = p.with_clip_rect(p.clip_rect().intersect(rect));
    let colour = if l.overridden {
        t::AUTO_OVERRIDDEN
    } else {
        t::AUTO_LINE
    };
    let (x0, x1) = (rect.min.x, rect.max.x);
    let y = |v: f64| l.band.y(l.key, v);
    if l.points.is_empty() {
        let yy = y(l.static_value);
        let dash = colour.gamma_multiply(0.55);
        let mut x = x0;
        while x < x1 {
            p.line_segment(
                [pos2(x, yy), pos2((x + 4.0).min(x1), yy)],
                Stroke::new(1.5, dash),
            );
            x += 8.0;
        }
    } else {
        // Only the points on screen (and one either side): a long envelope costs a screenful.
        let (t0, t1) = (time_at(x0), time_at(x1));
        let pts = l.points;
        let first = pts.partition_point(|q| q[0] < t0).saturating_sub(1);
        let last = (pts.partition_point(|q| q[0] <= t1) + 1).min(pts.len());
        let mut line = Vec::with_capacity((last - first) * 2 + 2);
        line.push(pos2(x0, y(pts[first.min(pts.len() - 1)][1]).max(0.0)));
        if first == 0 {
            line[0] = pos2(x0.min(xs(pts[0][0])), y(pts[0][1]));
        }
        for i in first..last {
            let [pt, pv, c] = pts[i];
            let x = xs(pt);
            line.push(pos2(x, y(pv)));
            if let Some(nx) = pts.get(i + 1) {
                if c != 0.0 {
                    let xb = xs(nx[0]);
                    let steps = ((xb - x) / 3.0).ceil().clamp(2.0, 200.0) as usize;
                    for k in 1..steps {
                        let u = k as f64 / steps as f64;
                        line.push(pos2(
                            x + (xb - x) * u as f32,
                            y(pv + (nx[1] - pv) * env::curve_shape(u, c)),
                        ));
                    }
                }
            }
        }
        if last == pts.len() {
            line.push(pos2(x1, y(pts[pts.len() - 1][1])));
        }
        p.add(Shape::line(line, Stroke::new(1.5, colour)));
        for (i, q) in pts.iter().enumerate().take(last).skip(first) {
            let x = xs(q[0]);
            if x < x0 - 6.0 || x > x1 + 6.0 {
                continue;
            }
            let r = if l.hot == Some(i) { 4.5 } else { 3.0 };
            p.circle_filled(pos2(x, y(q[1])), r, colour);
        }
    }
    // The value at the playhead: a dot on the line, and read out by the name.
    let now = env::value_at(l.points, l.playhead).unwrap_or(l.static_value);
    let px = xs(l.playhead);
    if (x0..=x1).contains(&px) && !l.points.is_empty() {
        p.circle_stroke(pos2(px, y(now)), 3.5, Stroke::new(1.5, t::TEXT));
    }
    p.text(
        pos2(x0 + 6.0, rect.max.y - 10.0),
        Align2::LEFT_CENTER,
        format!("{}  {}", l.name, env::value_text(l.key, now)),
        t::small(),
        t::AUTO_LABEL,
    );
}

/// The lane with the keys: its insert marker (a dashed line) and the selected breakpoint
/// (ringed), as timeline.js draws `autokeys.shown()`.
pub fn paint_focus(
    p: &Painter,
    rect: Rect,
    xs: impl Fn(f64) -> f32,
    band: &Band,
    f: &Focus,
    points: &[Point],
) {
    let x = xs(f.at);
    let mut y = rect.min.y;
    while y < rect.max.y {
        p.line_segment(
            [pos2(x, y), pos2(x, (y + 3.0).min(rect.max.y))],
            Stroke::new(1.0, t::TEXT),
        );
        y += 6.0;
    }
    if let Some(q) = f.sel.and_then(|i| points.get(i)) {
        let c = pos2(xs(q[0]), band.y(&f.key, q[1]));
        p.circle_stroke(c, 6.0, Stroke::new(1.5, t::TEXT));
    }
}

/// The clips step back in automation mode so the envelopes read (below a clip's header band).
pub fn shade(p: &Painter, row: Rect) {
    let r = Rect::from_min_max(pos2(row.min.x, row.min.y + CLIP_BAND), row.max);
    if r.height() > 0.0 {
        p.rect_filled(r, CornerRadius::ZERO, t::AUTO_SHADE);
    }
}

/// A gesture's points as the drag stands.
pub fn dragged(d: &EnvDrag, band: &Band, t: f64, y: f32, shift: bool) -> Vec<Point> {
    match d.how {
        DragHow::Point(i) => {
            let t = if shift {
                d.base.get(i).map_or(t, |p| p[0])
            } else {
                t
            };
            env::move_point(&d.base, i, t, band.value(&d.key, y))
        }
        DragHow::Segment(i) => env::move_segment(&d.base, i, &d.key, band.frac(y - d.y0)),
        DragHow::Curve(i) => {
            let c = env::curve_for(&d.base, i, &d.key, band.frac(y - d.y0));
            env::bend_segment(&d.base, i, c)
        }
        DragHow::Paint(grid) => {
            shapes::paint_step(&d.points, t, grid, band.value(&d.key, y), &d.key)
        }
    }
}

/// `setAutomation` of `lane`'s `key` as one undo step named `label`.
pub fn set_command(lane: usize, key: &str, points: &[Point], label: &str) -> Value {
    crate::arrange::obj(&[
        ("cmd", "setAutomation".into()),
        ("lane", Value::Num(lane as f64)),
        ("key", key.into()),
        ("points", env::points_value(points)),
        ("label", label.into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    #[test]
    fn the_picker_lists_the_mixer_devices_removed_and_plug_ins() {
        let t = parse(
            r##"{"lane":0,"gain":1,"pan":0,"sends":[0.25,0],
            "devices":[{"id":"eq-1","kind":"eq","low":3},{"id":"eq-2","kind":"eq"}],
            "plugins":[{"slot":0,"name":"Valhalla","names":{"7":"Mix"}}],
            "automation":{"gain":[[0,1]],"dev:comp-4:ratio":[[0,2]],"plug:0:7":[[0,0.5]]}}"##,
        )
        .unwrap();
        let g = lane_params(Some(&t), 0, 2, "gain");
        let names: Vec<&str> = g.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(names.len(), 5);
        assert_eq!(
            [names[0], names[3], names[4]],
            ["Mixer", "Removed devices", "Plug-ins"]
        );
        assert!(names[1].ends_with(" 1") && names[2].ends_with(" 2"));
        let mixer = &g[0].1;
        assert_eq!(
            mixer.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
            [
                "gain", "pan", "sendA", "sendB", "sendC", "sendD", "sendE", "sendF", "sendG",
                "sendH"
            ]
        );
        assert!(mixer[0].automated && !mixer[1].automated);
        // Two of a kind are numbered.
        assert!(g[1]
            .1
            .iter()
            .any(|p| p.key == "dev:eq-1:low" && p.name.ends_with(" 1")));
        assert_eq!(g[3].1[0].key, "dev:comp-4:ratio");
        assert_eq!(g[4].1[0].name, "Valhalla: Mix");
        assert_eq!(static_value(Some(&t), "dev:eq-1:low", 1.0, 0.0), 3.0);
        assert_eq!(static_value(Some(&t), "sendA", 1.0, 0.0), 0.25);
        assert_eq!(static_value(Some(&t), "pan", 1.0, -0.5), -0.5);
        assert_eq!(envelope(Some(&t), "gain"), vec![[0.0, 1.0, 0.0]]);
        // A return sends only to the returns after it; the master has its volume.
        let r = lane_params(None, RETURN_LANE, 3, "gain");
        assert_eq!(
            r[0].1.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
            ["gain", "pan", "sendB", "sendC"]
        );
        assert_eq!(lane_params(None, MASTER_LANE, 2, "gain")[0].1.len(), 1);
    }

    #[test]
    fn choices_follow_their_tracks() {
        let mut a = Auto::default();
        a.set_key(1, "pan");
        a.set_key(RETURN_LANE, "sendB");
        a.overrides.insert((2, "gain".into()));
        a.relane(&[0.0, 2.0, -1.0]);
        assert_eq!(a.key(2), "pan");
        assert_eq!(a.key(1), "gain");
        assert_eq!(a.key(RETURN_LANE), "sendB");
        assert!(a.overrides.is_empty());
    }
}
