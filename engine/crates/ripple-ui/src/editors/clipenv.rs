//! A MIDI clip's envelopes (N7c), edited in the bottom panel as the page's clip envelope editor
//! (app/web/lite/clipenv.js; Live's Envelopes box): Alt+E on a selected MIDI clip (or the
//! piano roll's Env button) opens it in the roll's place. The envelope belongs to the clip
//! and plays with it, on its beats; which ones a clip offers are its track's device parameters,
//! its plug-ins' named parameters, the track's volume and pan.
//!
//! - The bar: the clip's name, the envelope shown (a menu; `•` marks one with points), Linked
//!   or Unlinked (Live's: an unlinked envelope loops on a length of its own, in beats, from
//!   the clip's start, whatever the clip's loop) with its length, Clear, Close.
//! - The canvas: the clip's notes faintly, guide lines, the envelope (a dashed line at the
//!   track's value while it has none); an unlinked one's loop ends and its repeats greyed.
//!   Click to add a point, drag one, double-click one to delete it; Delete clears the envelope,
//!   Esc closes.
//!
//! Every edit is one ripple-song command, one undo step: `setClipEnvelope` (the points, in
//! the clip's beats; none: removed) and `setClipEnvLoop` (0: linked). Audio clips keep their
//! own envelopes in the audio clip view (`editors::audio`).
//!
//! N7f: a Session slot's clip envelopes too (the page's `slot:<lane>:<scene id>` clips, which
//! loop with the slot): a MIDI slot's on its beats (its devices, volume, pan and sends), an
//! audio slot's on its recording's seconds with its waveform under them (its clip volume and
//! pan, its track's devices: the audio slot's clip editor), a return's envelope clip on beats
//! (its devices, volume and pan). Each edit is `setSlotEnvelope`, or `updateSlot` with
//! `envLoop` for Linked and Unlinked.

use egui::{pos2, vec2, Align2, Color32, Id, Rect, Role, Sense, Shape, Stroke, Ui, WidgetInfo};
use ripple_song::json::Value;
use ripple_song::lite::saved_tracks;

use crate::app::View;
use crate::arrange::grid::Meter;
use crate::arrange::menus::{self, Answer, Item, Menu, MenuKind};
use crate::arrange::{obj, Action};
use crate::automation::{self, env, env::Point};
use crate::devices::IDX;
use crate::mirror::Mirror;
use crate::tokens as t;

/// The commands it runs (the Workspace adds them to its usable ones; `clip-envelopes` is the
/// audio clip view's too, which takes it for an audio clip).
pub const USABLE: &[&str] = &["clip-envelopes"];

const PAD: f32 = 10.0;
const HIT: f32 = 7.0;
const BAR: f32 = 30.0;
/// The envelope's colour (clipenv.js #ffcf5a).
const ENV: Color32 = t::ENVELOPE;

/// Where a value sits, 0 (bottom) to 1 (top), for a clip's envelope (clipenv.js envY): volume
/// from silence to the track's own level (0 dB) on a dB scale, pan across, the rest as lanes.
pub fn env_y(key: &str, v: f64) -> f64 {
    match key {
        "gain" if v <= 0.0 => 0.0,
        "gain" => ((20.0 * v.log10() + 60.0) / 60.0).clamp(0.0, 1.0),
        "pan" => (v.clamp(-1.0, 1.0) + 1.0) / 2.0,
        _ => env::auto_y(key, v),
    }
}

/// And back (clipenv.js envValue).
pub fn env_value(key: &str, y: f64) -> f64 {
    let y = y.clamp(0.0, 1.0);
    match key {
        "gain" if y <= 0.001 => 0.0,
        "gain" => (10f64.powf((y * 60.0 - 60.0) / 20.0) * 10000.0).round() / 10000.0,
        "pan" => ((y * 2.0 - 1.0) * 1000.0).round() / 1000.0,
        _ => env::auto_value(key, y),
    }
}

/// A value as the editor reads it out (clipenv.js envText).
pub fn env_text(key: &str, v: f64) -> String {
    env::value_text(key, v)
}

/// An unlinked envelope's length in beats for a clip `beats` long (clipenv.js linkSel): the
/// clip's own, on quarter beats, at least one.
pub fn unlinked_length(beats: f64) -> f64 {
    ((beats * 4.0).round() / 4.0).max(0.25)
}

/// A typed loop length (beats), as the page's field takes it: 0.25 to 1024.
pub fn parse_loop(text: &str) -> Option<f64> {
    let v: f64 = text.trim().parse().ok()?;
    (v.is_finite() && v > 0.0).then(|| v.clamp(0.25, 1024.0))
}

/// A beat inside an unlinked envelope's loop (`lu`; 0: linked) (clipenv.js atX).
pub fn wrap(b: f64, lu: f64) -> f64 {
    if lu > 0.0 {
        ((b % lu) + lu) % lu
    } else {
        b
    }
}

/// What an open clip is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvKind {
    /// An arrangement MIDI clip.
    Midi,
    /// A Session slot's MIDI clip.
    SlotMidi,
    /// A Session slot's audio clip.
    SlotAudio,
    /// A return's envelope clip.
    SlotEnv,
}

/// The clip open, as the mirror has it.
#[derive(Clone, Debug)]
pub struct EnvClip {
    pub id: Value,
    pub kind: EnvKind,
    /// A slot's (lane, scene id).
    pub slot: Option<(usize, String)>,
    pub lane: usize,
    pub name: String,
    /// The envelope's units shown (beats; an audio slot's recording seconds): from `offset`,
    /// `beats` of them.
    pub offset: f64,
    pub beats: f64,
    /// The clip's length in beats (an unlinked envelope starts at it).
    pub len_beats: f64,
    /// Notes (beat, length, pitch).
    pub notes: Vec<(f64, f64, f64)>,
    pub envelopes: Value,
    /// Unlinked: its loop in beats (0: linked).
    pub env_loop: f64,
    /// Unlinked: its loop in the envelope's units (0: linked; clipenv.js envLoopUnits).
    pub env_units: f64,
    /// An audio slot's recording and its length (s).
    pub media: String,
    pub raw: f64,
}

/// A slot's envelope loop in its units (clipenv.js envLoopUnits): beats, or an audio slot's
/// recording seconds (`f` its warp's stretch).
pub fn loop_units(env_loop: f64, audio: bool, bpm: f64, f: f64) -> f64 {
    if env_loop <= 0.0 {
        return 0.0;
    }
    if audio {
        env_loop * 60.0 / bpm / f
    } else {
        env_loop
    }
}

impl EnvClip {
    /// MIDI clip `id` of the song, or a slot's clip (`slot:<lane>:<scene id>`), if there is one.
    pub fn read(mirror: &Mirror, id: &str) -> Option<EnvClip> {
        if let Some((lane, scene)) = crate::session::parse_slot_clip_id(id) {
            return Self::read_slot(mirror, id, lane, scene);
        }
        let room = mirror.song().room();
        let c = room
            .get("midi")?
            .as_arr()?
            .iter()
            .find(|c| c.get("id").and_then(Value::as_str) == Some(id))?;
        let n = |k: &str, d: f64| c.get(k).and_then(Value::as_f64).unwrap_or(d);
        let meter = Meter::of_room(room);
        let (at, len, offset) = (
            n("at", 0.0).max(0.0),
            n("len", 2.0).max(0.0),
            n("offset", 0.0),
        );
        let beats = (meter.map.beat_at(at + len) - meter.map.beat_at(at)).max(1.0 / 64.0);
        let env_loop = n("envLoop", 0.0).max(0.0);
        Some(EnvClip {
            id: c.get("id").cloned().unwrap_or_default(),
            kind: EnvKind::Midi,
            slot: None,
            lane: n("lane", 0.0).max(0.0) as usize,
            name: c
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("MIDI")
                .to_string(),
            offset,
            beats,
            len_beats: beats,
            notes: notes_of(c.get("notes")),
            envelopes: c.get("envelopes").cloned().unwrap_or(Value::Null),
            env_loop,
            env_units: env_loop,
            media: String::new(),
            raw: 0.0,
        })
    }

    /// clipenv.js slotAsClip: a slot's clip, its loop from 0.
    fn read_slot(mirror: &Mirror, id: &str, lane: usize, scene: &str) -> Option<EnvClip> {
        let room = mirror.song().room().as_obj()?;
        let x = ripple_song::session::session_slot(room, &Value::Num(lane as f64), &scene.into())?;
        let n = |k: &str, d: f64| x.get(k).and_then(Value::as_f64).unwrap_or(d);
        let kind = match x.get("kind").and_then(Value::as_str)? {
            "midi" => EnvKind::SlotMidi,
            "audio" => EnvKind::SlotAudio,
            "env" => EnvKind::SlotEnv,
            _ => return None,
        };
        let lp = n("loop", 4.0).max(1.0 / 64.0);
        let bpm = song_bpm(mirror.song().room());
        let env_loop = n("envLoop", 0.0).max(0.0);
        let (offset, beats, units) = if kind == EnvKind::SlotAudio {
            let w = x.get("warp");
            let f = if w.and_then(|w| w.get("on")) == Some(&Value::Bool(true)) {
                w.and_then(|w| w.get("bpm"))
                    .and_then(Value::as_f64)
                    .unwrap_or(bpm)
                    / bpm
            } else {
                1.0
            };
            let len = lp * 60.0 / bpm;
            (
                n("offset", 0.0),
                len / f,
                loop_units(env_loop, true, bpm, f),
            )
        } else {
            (0.0, lp, env_loop)
        };
        Some(EnvClip {
            id: id.into(),
            kind,
            slot: Some((lane, scene.to_string())),
            lane,
            name: x
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Clip")
                .to_string(),
            offset,
            beats,
            len_beats: lp,
            notes: notes_of(x.get("notes")),
            envelopes: x.get("envelopes").cloned().unwrap_or(Value::Null),
            env_loop,
            env_units: units,
            media: x
                .get("media")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            raw: n("seconds", 0.0),
        })
    }

    /// Envelope `key`'s points.
    pub fn envelope(&self, key: &str) -> Vec<Point> {
        env::points_from(self.envelopes.get(key))
    }

    fn has_any(&self) -> bool {
        self.envelopes.as_obj().is_some_and(|o| {
            o.iter()
                .any(|(_, v)| v.as_arr().is_some_and(|a| !a.is_empty()))
        })
    }

    /// Where an unlinked envelope's loop starts (clipenv.js: an audio slot's offset).
    fn origin(&self) -> f64 {
        if self.kind == EnvKind::SlotAudio {
            self.offset
        } else {
            0.0
        }
    }
}

/// The song's tempo (song.tempo().bpm: its first).
pub fn song_bpm(room: &Value) -> f64 {
    ripple_song::time::tempo_of(room.get("tempo"))
        .get("bpm")
        .and_then(Value::as_f64)
        .unwrap_or(120.0)
        .max(1.0)
}

/// Notes (beat, length, pitch) of a clip's `notes`.
fn notes_of(v: Option<&Value>) -> Vec<(f64, f64, f64)> {
    v.and_then(Value::as_arr)
        .map(|l| {
            l.iter()
                .map(|x| {
                    let m = |k: &str, d: f64| x.get(k).and_then(Value::as_f64).unwrap_or(d);
                    (m("t", 0.0), m("d", 1.0), m("p", 60.0))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The owner of `lane` as saved: a track or a return.
fn owner(room: &Value, lane: usize) -> Option<&Value> {
    if lane >= ripple_song::lite::RETURN_LANE as usize {
        return room
            .get("returns")
            .and_then(Value::as_arr)
            .and_then(|r| r.get(lane - ripple_song::lite::RETURN_LANE as usize));
    }
    saved_tracks(room).get(&lane).copied()
}

/// The envelopes a clip offers (clipenv.js envKeys): an arrangement MIDI clip's
/// ([`env_keys`]); a slot's: an audio clip's volume and pan, then its track's devices; a
/// return's envelope clip's devices, then the return's volume and pan; a MIDI slot's devices,
/// the track's volume and pan, and its sends.
pub fn keys_of(mirror: &Mirror, c: &EnvClip) -> Vec<(String, String)> {
    if c.kind == EnvKind::Midi {
        return env_keys(mirror, c.lane);
    }
    let room = mirror.song().room();
    let saved = owner(room, c.lane);
    let returns = room
        .get("returns")
        .and_then(Value::as_arr)
        .map_or(2, |r| r.len());
    let dev: Vec<(String, String)> = automation::lane_params(saved, c.lane, returns, "")
        .into_iter()
        .filter(|(g, _)| g != "Mixer" && g != "Removed devices" && g != "Plug-ins")
        .flat_map(|(_, ps)| ps.into_iter().map(|p| (p.key, p.name)))
        .collect();
    let mut out = Vec::new();
    match c.kind {
        EnvKind::SlotAudio => {
            out.push(("gain".into(), "Clip volume".into()));
            out.push(("pan".into(), "Clip pan".into()));
            out.extend(dev);
        }
        EnvKind::SlotEnv => {
            out.extend(dev);
            out.push(("gain".into(), "Return volume".into()));
            out.push(("pan".into(), "Return pan".into()));
        }
        _ => {
            out.extend(dev);
            out.push(("gain".into(), "Track volume".into()));
            out.push(("pan".into(), "Track pan".into()));
            for m in crate::automation::params::MIXER {
                if m.4 >= 0 && (m.4 as usize) < returns {
                    out.push((m.0.to_string(), m.1.to_string()));
                }
            }
        }
    }
    out
}

/// The envelopes a MIDI clip on `lane` offers: (key, name) (clipenv.js envKeys): each device's
/// parameters, its plug-ins' named parameters, the track's volume and pan.
pub fn env_keys(mirror: &Mirror, lane: usize) -> Vec<(String, String)> {
    let room = mirror.song().room();
    let tracks = saved_tracks(room);
    let saved = tracks.get(&lane).copied();
    let mut out: Vec<(String, String)> = automation::lane_params(saved, lane, 0, "")
        .into_iter()
        .filter(|(g, _)| g != "Mixer" && g != "Removed devices" && g != "Plug-ins")
        .flat_map(|(_, ps)| ps.into_iter().map(|p| (p.key, p.name)))
        .collect();
    let plugins = saved
        .and_then(|t| t.get("plugins"))
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    for p in &plugins {
        let slot = p.get("slot").and_then(Value::as_f64).unwrap_or(0.0) as i32;
        let pname = p.get("name").and_then(Value::as_str).unwrap_or("Plug-in");
        if let Some(names) = p.get("names").and_then(Value::as_obj) {
            for (id, n) in names.iter() {
                let (Ok(id), Some(n)) = (id.parse::<u32>(), n.as_str()) else {
                    continue;
                };
                out.push((env::plug_key(slot, id), format!("{pname}: {n}")));
            }
        }
    }
    out.push(("gain".into(), "Track volume".into()));
    out.push(("pan".into(), "Track pan".into()));
    out
}

/// A gesture on the canvas.
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    i: usize,
    points: Vec<Point>,
}

/// The editor's state (the view's, not the song's).
pub struct ClipEnv {
    /// The MIDI clip open, by id.
    pub open: Option<String>,
    /// The envelope shown.
    pub key: String,
    drag: Option<Drag>,
    hot: Option<usize>,
    /// When a press added a point (egui time): the double-click that follows keeps it.
    added_at: f64,
    menu: Option<(Vec<String>, Menu)>,
    /// The loop length as typed (while the field has the keys).
    loop_text: Option<String>,
    /// A hint in the bar (Draw an envelope first...).
    pub hint: Option<&'static str>,
    /// The canvas last drawn (tests).
    pub canvas: Rect,
    /// The song's folder (an audio slot's recording may be kept there).
    pub folder: Option<std::path::PathBuf>,
    /// An audio slot's waveform painter (made again when the song's files change).
    painter: Option<(usize, crate::clips::ClipPainter)>,
}

impl Default for ClipEnv {
    fn default() -> Self {
        ClipEnv {
            open: None,
            key: String::new(),
            drag: None,
            hot: None,
            added_at: f64::NEG_INFINITY,
            menu: None,
            loop_text: None,
            hint: None,
            canvas: Rect::NOTHING,
            folder: None,
            painter: None,
        }
    }
}

impl ClipEnv {
    pub fn showing(&self) -> bool {
        self.open.is_some()
    }

    /// Opens MIDI clip `id`'s envelopes (the one with points first, else the first offered).
    pub fn open(&mut self, id: &str, mirror: &Mirror) -> bool {
        let Some(c) = EnvClip::read(mirror, id) else {
            return false;
        };
        let keys = keys_of(mirror, &c);
        let keep = self.open.as_deref() == Some(id) && keys.iter().any(|(k, _)| *k == self.key);
        if !keep {
            self.key = keys
                .iter()
                .find(|(k, _)| !c.envelope(k).is_empty())
                .or(keys.first())
                .map_or("gain".into(), |(k, _)| k.clone());
        }
        self.open = Some(id.to_string());
        self.drag = None;
        self.hot = None;
        self.hint = None;
        self.loop_text = None;
        true
    }

    pub fn close(&mut self) {
        let folder = self.folder.take();
        *self = ClipEnv::default();
        self.folder = folder;
    }

    /// The waveform's painter (its overviews made from the song's recordings and the folder's).
    pub fn painter(&mut self, mirror: &Mirror) -> &mut crate::clips::ClipPainter {
        let files = mirror.song().files().as_obj().map_or(0, |o| o.len());
        if self.painter.as_ref().map(|(n, _)| *n) != Some(files) {
            let p = crate::clips::ClipPainter::for_song(mirror.song(), self.folder.as_deref());
            self.painter = Some((files, p));
        }
        &mut self.painter.as_mut().expect("just made").1
    }

    /// An audio slot's recording under its envelope, faintly (clipenv.js draw's peaks).
    fn paint_wave(&mut self, ui: &Ui, g: &Geo, c: &EnvClip, mirror: &Mirror) {
        if c.media.is_empty() || c.raw <= 0.0 || g.beats <= 0.0 {
            return;
        }
        let whole = crate::clips::AudioClip {
            id: format!("clipenv:{}", c.media),
            lane: c.lane,
            at: 0.0,
            len: c.raw,
            offset: 0.0,
            length: c.raw,
            media: c.media.clone(),
            raw: c.raw,
            gain: 1.0,
            map: vec![[0.0, 0.0], [c.raw, c.raw]],
            ..Default::default()
        };
        let pps = (g.r.width() - 2.0 * PAD) as f64 / g.beats;
        let tx = crate::clips::TimeX::new(g.r.min.x + PAD, g.offset, pps);
        let body = g.r.shrink2(vec2(0.0, PAD));
        let p = ui.painter_at(g.r.shrink2(vec2(PAD, 0.0)));
        let painter = self.painter(mirror);
        painter.peaks.repaint_on_arrival(ui.ctx());
        painter.begin_frame();
        painter.paint_wave(&p, body, tx, &whole, Color32::from_white_alpha(34));
    }

    /// Shows envelope `key` (a menu's pick, the tests).
    pub fn show_key(&mut self, key: &str) {
        self.key = key.to_string();
        self.drag = None;
        self.hot = None;
    }

    fn clip(&mut self, mirror: &Mirror) -> Option<EnvClip> {
        let id = self.open.clone()?;
        let c = EnvClip::read(mirror, &id);
        if c.is_none() {
            self.close();
        }
        c
    }
}

fn set_env(c: &EnvClip, key: &str, pts: &[Point], label: &str) -> Action {
    let points = if pts.is_empty() {
        Value::Null
    } else {
        env::points_value(pts)
    };
    if let Some((lane, scene)) = &c.slot {
        return Action::Apply(obj(&[
            ("cmd", "setSlotEnvelope".into()),
            ("lane", Value::Num(*lane as f64)),
            ("scene", scene.as_str().into()),
            ("key", key.into()),
            ("points", points),
            ("label", label.into()),
        ]));
    }
    Action::Apply(obj(&[
        ("cmd", "setClipEnvelope".into()),
        ("id", c.id.clone()),
        ("key", key.into()),
        ("points", points),
        ("label", label.into()),
    ]))
}

fn set_loop(c: &EnvClip, beats: f64) -> Action {
    let label = if beats > 0.0 {
        "Unlinked envelopes"
    } else {
        "Linked envelopes"
    };
    if let Some((lane, scene)) = &c.slot {
        return Action::Apply(obj(&[
            ("cmd", "updateSlot".into()),
            ("lane", Value::Num(*lane as f64)),
            ("scene", scene.as_str().into()),
            ("changes", obj(&[("envLoop", Value::Num(beats.max(0.0)))])),
            ("label", label.into()),
        ]));
    }
    Action::Apply(obj(&[
        ("cmd", "setClipEnvLoop".into()),
        ("id", c.id.clone()),
        ("beats", Value::Num(beats)),
        (
            "label",
            if beats > 0.0 {
                "Unlinked envelopes"
            } else {
                "Linked envelopes"
            }
            .into(),
        ),
    ]))
}

/// The selected MIDI clip, if one.
fn selected_midi(view: &View, mirror: &Mirror) -> Option<String> {
    view.arrange
        .sel
        .clips
        .iter()
        .find(|id| EnvClip::read(mirror, id).is_some())
        .cloned()
}

/// Runs `clip-envelopes` for a MIDI clip (the selected one, else the roll's), and the
/// editor's own keys (`clipenv-close`, `clipenv-clear`). None: not this editor's.
pub fn run(
    id: &str,
    ce: &mut ClipEnv,
    view: &View,
    mirror: &Mirror,
    roll_clip: Option<&str>,
    slot: Option<&str>,
) -> Option<Vec<Action>> {
    let say = |s: &str| Some(vec![Action::Status(s.into())]);
    match id {
        "clip-envelopes" => {
            // The Session View's selected slot (it has the keys), else the arrangement's
            // selected MIDI clip, else the roll's.
            let clip = slot
                .filter(|c| EnvClip::read(mirror, c).is_some())
                .map(String::from)
                .or_else(|| selected_midi(view, mirror))
                .or_else(|| {
                    roll_clip
                        .filter(|c| EnvClip::read(mirror, c).is_some())
                        .map(String::from)
                })?;
            ce.open(&clip, mirror);
            say("Clip envelopes: click to add a point, drag one, double-click to delete")
        }
        "clipenv-close" => {
            ce.close();
            say("Clip envelopes closed")
        }
        "clipenv-clear" => {
            let c = ce.clip(mirror)?;
            if c.envelope(&ce.key).is_empty() {
                return Some(Vec::new());
            }
            Some(vec![set_env(&c, &ce.key, &[], "Clear clip envelope")])
        }
        _ => None,
    }
}

/// Draws the editor in the bottom panel and answers what it asked.
pub fn show(root: &mut Ui, ce: &mut ClipEnv, mirror: &Mirror, enabled: bool) -> Vec<Action> {
    let mut out = Vec::new();
    let Some(c) = ce.clip(mirror) else {
        return out;
    };
    let keys = keys_of(mirror, &c);
    if !keys.iter().any(|(k, _)| *k == ce.key) {
        if let Some((k, _)) = keys.first() {
            ce.key = k.clone();
        }
    }
    let saved = owner(mirror.song().room(), c.lane);
    let screen = root.ctx().content_rect().height();
    let h = crate::editors::audio::HEIGHT
        .min(screen - t::BAR_H - 140.0)
        .max(160.0);
    egui::Panel::bottom("clip-envelopes")
        .exact_size(h)
        .frame(
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::LINE)),
        )
        .show(root, |ui| {
            let full = ui.max_rect();
            let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR));
            let canvas = Rect::from_min_max(pos2(full.min.x, bar.max.y), full.max);
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 0.0))),
                |ui| {
                    ui.add_enabled_ui(enabled, |ui| bar_ui(ui, ce, &c, &keys, &mut out));
                },
            );
            canvas_ui(ui, ce, &c, saved, canvas, enabled, mirror, &mut out);
        });
    if let Some((list, m)) = ce.menu.as_mut() {
        match menus::show(root.ctx(), m) {
            Answer::Picked(i) => {
                let k = IDX
                    .iter()
                    .position(|x| *x == i)
                    .and_then(|i| list.get(i).cloned());
                ce.menu = None;
                if let Some(k) = k {
                    ce.show_key(&k);
                }
            }
            Answer::Closed => ce.menu = None,
            Answer::Open => {}
        }
    }
    out
}

fn bar_ui(
    ui: &mut Ui,
    ce: &mut ClipEnv,
    c: &EnvClip,
    keys: &[(String, String)],
    out: &mut Vec<Action>,
) {
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            egui::RichText::new("Envelopes")
                .font(t::small())
                .strong()
                .color(t::TEXT),
        );
        let name = crate::widgets::elided(ui, &c.name, 140.0, t::MUTED);
        let (_, nr) = ui.allocate_space(vec2(name.size().x.max(20.0), 18.0));
        ui.painter()
            .galley(pos2(nr.min.x, nr.center().y - name.size().y / 2.0), name, t::MUTED);
        // The envelope shown: a menu, `•` on those with points.
        let shown = keys
            .iter()
            .find(|(k, _)| *k == ce.key)
            .map_or(ce.key.clone(), |(_, n)| n.clone());
        let (rect, _) = ui.allocate_exact_size(vec2(200.0, 20.0), Sense::hover());
        let chip = crate::widgets::menu_chip(
            ui,
            rect,
            Id::unique("clipenv-key"),
            "Envelope",
            &shown,
            true,
        );
        if chip.clicked() {
            let list: Vec<String> = keys.iter().take(IDX.len()).map(|(k, _)| k.clone()).collect();
            let items = keys
                .iter()
                .take(IDX.len())
                .enumerate()
                .map(|(i, (k, n))| {
                    let dot = if c.envelope(k).is_empty() { "" } else { " •" };
                    Item::toggle(IDX[i], format!("{n}{dot}"), *k == ce.key)
                })
                .collect();
            ce.menu = Some((
                list,
                Menu {
                    kind: MenuKind::Named("Envelope menu"),
                    items,
                    pos: rect.left_bottom(),
                    fresh: true,
                },
            ));
        }
        // Linked or Unlinked (Live's), and an unlinked one's length.
        let unlinked = c.env_loop > 0.0;
        if crate::widgets::toggle(ui, "Unlinked envelopes", "Unlinked", unlinked, t::ACCENT)
            .on_hover_text("Linked: the envelopes loop with the clip. Unlinked: they loop on a length of their own")
            .clicked()
        {
            if unlinked {
                out.push(set_loop(c, 0.0));
            } else if !c.has_any() {
                // Unlinked is kept only with an envelope (core/lite.js).
                ce.hint = Some("Draw an envelope first, then unlink it");
            } else {
                out.push(set_loop(c, unlinked_length(c.len_beats)));
            }
        }
        if unlinked {
            let mut text = ce
                .loop_text
                .clone()
                .unwrap_or_else(|| env::trim(c.env_loop, 2));
            let r = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id(Id::unique("clipenv-loop"))
                    .desired_width(44.0)
                    .font(t::small()),
            );
            r.widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::TextInput, true, "Envelope loop length");
                i.current_text_value = Some(text.clone());
                i
            });
            if r.has_focus() || r.changed() {
                ce.loop_text = Some(text.clone());
            }
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            if r.lost_focus() || (r.has_focus() && enter) {
                if let Some(v) = parse_loop(&text) {
                    if (v - c.env_loop).abs() > 1e-9 {
                        out.push(set_loop(c, v));
                    }
                }
                ce.loop_text = None;
            }
            ui.label(egui::RichText::new("beats").font(t::small()).color(t::MUTED));
        }
        if crate::widgets::button(ui, "Clear envelope", "Clear", !c.envelope(&ce.key).is_empty())
            .on_hover_text("Remove this envelope (Delete)")
            .clicked()
        {
            out.push(set_env(c, &ce.key, &[], "Clear clip envelope"));
        }
        if crate::widgets::button(ui, "Close envelopes", "Close", true)
            .on_hover_text("Back to the devices (Esc)")
            .clicked()
        {
            ce.close();
            return;
        }
        ui.label(
            egui::RichText::new(
                ce.hint
                    .unwrap_or("Click to add a point, drag to move, double-click to delete"),
            )
            .font(t::small())
            .color(t::QUIET),
        );
    });
}

/// Beats ↔ the canvas: x across the clip's beats, y the value.
struct Geo {
    r: Rect,
    offset: f64,
    beats: f64,
}

impl Geo {
    fn x(&self, b: f64) -> f32 {
        self.r.min.x + PAD + ((b - self.offset) / self.beats) as f32 * (self.r.width() - 2.0 * PAD)
    }
    fn b(&self, x: f32) -> f64 {
        self.offset + ((x - self.r.min.x - PAD) / (self.r.width() - 2.0 * PAD)) as f64 * self.beats
    }
    fn y(&self, key: &str, v: f64) -> f32 {
        self.r.min.y + PAD + (1.0 - env_y(key, v) as f32) * (self.r.height() - 2.0 * PAD)
    }
    fn v(&self, key: &str, y: f32) -> f64 {
        env_value(
            key,
            (1.0 - (y - self.r.min.y - PAD) / (self.r.height() - 2.0 * PAD)) as f64,
        )
    }
}

fn hit(g: &Geo, key: &str, pts: &[Point], p: egui::Pos2) -> Option<usize> {
    pts.iter()
        .position(|q| (pos2(g.x(q[0]), g.y(key, q[1])) - p).length() <= HIT)
}

#[allow(clippy::too_many_arguments)]
fn canvas_ui(
    ui: &mut Ui,
    ce: &mut ClipEnv,
    c: &EnvClip,
    saved: Option<&Value>,
    rect: Rect,
    enabled: bool,
    mirror: &Mirror,
    out: &mut Vec<Action>,
) {
    ce.canvas = rect;
    let key = ce.key.clone();
    let g = Geo {
        r: rect,
        offset: c.offset,
        beats: c.beats,
    };
    let resp = ui.interact(rect, Id::unique("clipenv-canvas"), Sense::click_and_drag());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Canvas, enabled, "Clip envelope");
        i.current_text_value = Some(format!("{} points", c.envelope(&key).len()));
        i
    });
    let stored = c.envelope(&key);
    let (lu, o) = (c.env_units, c.origin());
    // The pointer: a press adds or takes hold of a point, a drag moves it, the let-go writes.
    if enabled {
        let (pressed, down, released, pos, time) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
                i.time,
            )
        });
        if let Some(p) = pos {
            if pressed && rect.contains(p) && ce.drag.is_none() && ce.menu.is_none() {
                let mut list = stored.clone();
                let i = match hit(&g, &key, &list, p) {
                    Some(i) => i,
                    None => {
                        let b = o + wrap(g.b(p.x).max(0.0) - o, lu);
                        let v = g.v(&key, p.y);
                        let (l, i) = env::add_point(&list, b, v);
                        list = l;
                        ce.added_at = time;
                        i
                    }
                };
                ce.hot = Some(i);
                ce.drag = Some(Drag { i, points: list });
            } else if down {
                if let Some(d) = ce.drag.as_mut() {
                    let lo = if d.i > 0 { d.points[d.i - 1][0] } else { 0.0 };
                    let hi = d.points.get(d.i + 1).map_or(f64::INFINITY, |q| q[0]);
                    let b = (o + wrap(g.b(p.x) - o, lu)).clamp(lo, hi.max(lo));
                    d.points[d.i][0] = b;
                    d.points[d.i][1] = g.v(&key, p.y);
                }
            } else if ce.drag.is_none() {
                ce.hot = hit(&g, &key, &stored, p);
            }
        }
        if released {
            if let Some(d) = ce.drag.take() {
                if d.points != stored {
                    out.push(set_env(c, &key, &d.points, "Clip envelope"));
                }
            }
        }
        if resp.double_clicked() && time - ce.added_at > 0.4 {
            if let Some(p) = pos {
                if let Some(i) = hit(&g, &key, &stored, p) {
                    let next = env::delete_point(&stored, i);
                    ce.hot = None;
                    out.push(set_env(c, &key, &next, "Delete envelope point"));
                }
            }
        }
    }
    let list = ce
        .drag
        .as_ref()
        .map_or(stored.clone(), |d| d.points.clone());
    if c.kind == EnvKind::SlotAudio {
        ui.painter_at(rect).rect_filled(rect, 0.0, t::BG);
        ce.paint_wave(ui, &g, c, mirror);
    }
    paint(ui, &g, c, &key, &list, saved, ce.hot);
}

fn paint(
    ui: &Ui,
    g: &Geo,
    c: &EnvClip,
    key: &str,
    list: &[Point],
    saved: Option<&Value>,
    hot: Option<usize>,
) {
    let p = ui.painter_at(g.r);
    if c.kind != EnvKind::SlotAudio {
        p.rect_filled(g.r, 0.0, t::BG);
    }
    let (x0, x1) = (g.r.min.x + PAD, g.r.max.x - PAD);
    // The clip's notes, faintly.
    let faint = Color32::from_white_alpha(20);
    for (nt, nd, np) in &c.notes {
        let x = g.x(*nt);
        let w = ((nd / g.beats) as f32 * (g.r.width() - 2.0 * PAD)).max(2.0);
        let y = g.r.min.y + PAD + ((127.0 - *np as f32) / 127.0) * (g.r.height() - 2.0 * PAD);
        p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w, 3.0)), 0.0, faint);
    }
    // Guide lines: 0, -6, -12, -24 dB (volume), the middle otherwise.
    let guides: Vec<f64> = match key {
        "gain" => vec![1.0, 0.5, 0.25, 0.063],
        "pan" => vec![0.0],
        _ => vec![env::auto_value(key, 0.5)],
    };
    for v in guides {
        let y = g.y(key, v).round() + 0.5;
        p.hline(x0..=x1, y, Stroke::new(1.0, Color32::from_white_alpha(20)));
    }
    if list.is_empty() {
        let v = match key {
            "gain" => 1.0,
            "pan" => 0.0,
            _ => automation::static_value(saved, key, 1.0, 0.0),
        };
        let y = g.y(key, v);
        p.add(Shape::dashed_line(
            &[pos2(x0, y), pos2(x1, y)],
            Stroke::new(1.5, ENV),
            4.0,
            4.0,
        ));
        return;
    }
    let (lu, o) = (c.env_units, c.origin());
    if lu > 0.0 {
        // Unlinked: the loop's ends and its repeats across the clip, greyed.
        let grey = ENV.gamma_multiply(0.35);
        let inside: Vec<&Point> = list.iter().filter(|q| q[0] < o + lu).collect();
        for k in 1..64 {
            let x = g.x(o + k as f64 * lu);
            if x > x1 {
                break;
            }
            p.add(Shape::dashed_line(
                &[pos2(x, g.r.min.y + PAD), pos2(x, g.r.max.y - PAD)],
                Stroke::new(1.0, grey),
                3.0,
                3.0,
            ));
            let line: Vec<egui::Pos2> = inside
                .iter()
                .map(|q| pos2(g.x(q[0] + k as f64 * lu), g.y(key, q[1])))
                .filter(|q| q.x <= x1)
                .collect();
            if line.len() > 1 {
                p.add(Shape::line(line, Stroke::new(1.5, grey)));
            }
        }
    }
    let mut line = vec![pos2(x0, g.y(key, list[0][1]))];
    line.extend(list.iter().map(|q| pos2(g.x(q[0]), g.y(key, q[1]))));
    line.push(pos2(x1, g.y(key, list[list.len() - 1][1])));
    p.add(Shape::line(line, Stroke::new(1.5, ENV)));
    for (i, q) in list.iter().enumerate() {
        let r = if Some(i) == hot { 5.0 } else { 3.5 };
        p.circle_filled(pos2(g.x(q[0]), g.y(key, q[1])), r, ENV);
    }
    if let Some(q) = hot.and_then(|i| list.get(i)) {
        let at = pos2(
            (g.x(q[0]) + 8.0).min(g.r.max.x - 70.0),
            (g.y(key, q[1]) - 8.0).max(g.r.min.y + 14.0),
        );
        p.text(
            at,
            Align2::LEFT_BOTTOM,
            env_text(key, q[1]),
            t::small(),
            t::TEXT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_runs_from_silence_to_unity_and_pan_across() {
        assert_eq!(env_y("gain", 0.0), 0.0);
        assert!((env_y("gain", 1.0) - 1.0).abs() < 1e-9);
        assert!((env_y("gain", 0.5) - (1.0 - 6.0206 / 60.0)).abs() < 1e-3);
        assert_eq!(env_value("gain", 1.0), 1.0);
        assert_eq!(env_value("gain", 0.0), 0.0);
        assert_eq!(env_y("pan", -1.0), 0.0);
        assert_eq!(env_value("pan", 0.75), 0.5);
        for v in [0.1, 0.5, 0.9] {
            assert!((env_value("gain", env_y("gain", v)) - v).abs() < 1e-3);
        }
    }

    #[test]
    fn an_unlinked_loop_wraps_points_and_takes_typed_lengths() {
        assert_eq!(wrap(5.0, 4.0), 1.0);
        assert_eq!(wrap(-1.0, 4.0), 3.0);
        assert_eq!(wrap(5.0, 0.0), 5.0);
        assert_eq!(unlinked_length(7.9), 8.0);
        assert_eq!(unlinked_length(0.01), 0.25);
        assert_eq!(parse_loop(" 3 "), Some(3.0));
        assert_eq!(parse_loop("5000"), Some(1024.0));
        assert_eq!(parse_loop("0.1"), Some(0.25));
        assert_eq!(parse_loop("0"), None);
        assert_eq!(parse_loop("x"), None);
    }
}
