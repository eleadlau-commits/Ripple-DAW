//! The audio clip view (N3): an audio clip opened in the bottom panel by a double-click in the
//! arrangement, as today's page edits one (devices.js clipDevice: the Clip card; clipenv.js:
//! its envelopes; app.js: its warp markers) laid out as Live's Clip View.
//!
//! - Left, the clip's controls ([`controls`]): Warp, its tempo (Seg. BPM) with Detect and Song
//!   tempo, the warp mode (Beats, Tones, Complex, Re-Pitch, Complex Pro, Texture) and its own
//!   knobs (Beats' transient envelope, Texture's grain and flux, Complex Pro's formants),
//!   Transpose and Detune (the modes that shift pitch), Gain, the fades, Reverse, the warp
//!   markers (Clear, Auto-warp), the envelopes (Volume, Pan; Linked or Unlinked), and what the
//!   recording is (sample info).
//! - Right, its waveform ([`wave`]) over the whole recording, on the song's bars and beats:
//!   the Start and End markers (drag: the clip's trim), its warp markers (double-click the
//!   waveform to add one; drag one to stretch the audio round it, snapped to the grid, Alt
//!   free; click to select, Delete or a double-click to delete; arrows move the selected one a
//!   grid step, Shift a bar; Alt+Left and Alt+Right select the one before or after; Alt+I adds
//!   one at the playhead), its fades and the envelope shown (click to add a point, drag one,
//!   double-click one to delete it, Delete the one selected). Ctrl+wheel zooms round the
//!   pointer, the wheel scrolls.
//!
//! Every edit is one ripple-song command, one undo step: `setWarp`, `addWarpMarker`,
//! `moveWarpMarker`, `removeWarpMarker`, `resizeClip`, `fadeClip`, `updateItem` (gain),
//! `reverseAudio` (with `setFile`: the reversed copy kept with the song),
//! `setClipEnvelope`, `setClipEnvLoop`, `setTempo` (Song tempo). The page's clip card commits
//! its knobs when they are let go, so these do too (nothing is auditioned while turning).
//! While open the view takes the device panel's place; Shift+Tab switches between them, Esc or
//! its × closes it.

#[cfg(not(target_arch = "wasm32"))]
pub mod bench;
pub mod controls;
pub mod jobs;
pub mod model;
pub mod wave;

use std::sync::Arc;

use egui::{Rect, Stroke, Ui};
use ripple_song::Value;

use crate::app::View;
use crate::arrange::grid::Meter;
use crate::arrange::menus::{self, Menu};
use crate::arrange::{obj, Action};
use crate::bridge::Transport;
use crate::clips::ClipPainter;
use crate::mirror::Mirror;
use crate::tokens as t;
use jobs::{Done, Job, Kind};
use model::ClipInfo;

/// The commands the clip view runs (the Workspace adds them to its usable ones).
pub const USABLE: [&str; 10] = [
    "warp",
    "warp-mode",
    "warp-marker",
    "warp-prev",
    "warp-next",
    "warp-left",
    "warp-right",
    "warp-delete",
    "reverse-clip",
    "clip-envelopes",
];

/// The panel's height (the page's piano roll panel, --roll-panel-h).
pub const HEIGHT: f32 = 354.0;

/// A gesture on the waveform under way.
#[derive(Clone, Debug, PartialEq)]
pub enum WaveDrag {
    /// Warp marker `i` dragged to beat `b` (within `lo..hi`).
    Marker { i: usize, b: f64, lo: f64, hi: f64 },
    /// The Start (or End) marker dragged to the song's time `t`.
    Edge { start: bool, t: f64 },
    /// Envelope point `i` of `pts` (the envelope as it will be) dragged.
    Point { i: usize, pts: Vec<model::EnvPoint> },
}

/// The clip view's state (the view's, not the song's).
pub struct ClipView {
    /// The clip open, by id.
    pub open: Option<String>,
    /// Showing (Shift+Tab: the devices instead while it stays open).
    pub shown: bool,
    /// The song's folder (desktop): where its recordings are.
    pub folder: Option<std::path::PathBuf>,
    /// The envelope shown over the waveform (`gain`, `pan`), if one.
    pub env_key: Option<&'static str>,
    /// The warp marker selected (by index).
    pub sel_marker: Option<usize>,
    /// The envelope point selected (by index).
    pub sel_point: Option<usize>,
    /// The waveform's left edge (rendered seconds) and zoom (points a second); `fit` until
    /// zoomed or scrolled by hand.
    pub u0: f64,
    pub pps: f64,
    pub fit: bool,
    pub drag: Option<WaveDrag>,
    /// Work reading the whole recording, under way.
    pub jobs: Vec<Job>,
    /// The warp mode menu, when open.
    pub menu: Option<Menu>,
    /// The waveform's area last drawn.
    pub wave_rect: Rect,
    /// The clip's track colour (the Workspace sets it each frame).
    pub color: egui::Color32,
    info: Option<(u64, Arc<ClipInfo>)>,
    meter: Option<(u64, Arc<Meter>)>,
    /// The whole recording as the painters draw it (by the clip it was made from).
    pub(crate) whole: Option<(usize, crate::clips::AudioClip)>,
    painter: Option<(usize, ClipPainter)>,
    pub(crate) lines: Vec<crate::arrange::grid::Line>,
    /// A double-click's first click added an envelope point: the second doesn't delete it.
    pub(crate) added_at: f64,
    /// The recording's transients (seconds), by its media (N7f), once found.
    pub hits: Option<(String, Arc<Vec<f64>>)>,
    /// The Groove menu is open (its items' groove ids, in order; N7f).
    pub(crate) groove_menu: Option<Vec<String>>,
}

impl Default for ClipView {
    fn default() -> Self {
        ClipView {
            open: None,
            shown: true,
            folder: None,
            env_key: None,
            sel_marker: None,
            sel_point: None,
            u0: 0.0,
            pps: 100.0,
            fit: true,
            drag: None,
            jobs: Vec::new(),
            menu: None,
            wave_rect: Rect::NOTHING,
            color: t::ACCENT,
            info: None,
            meter: None,
            painter: None,
            whole: None,
            lines: Vec::new(),
            added_at: f64::NEG_INFINITY,
            hits: None,
            groove_menu: None,
        }
    }
}

impl ClipView {
    /// Opens audio clip `id` (its recordings found in the song, and `folder` on the desktop).
    pub fn open(&mut self, id: &str, folder: Option<std::path::PathBuf>) {
        if self.open.as_deref() != Some(id) {
            self.sel_marker = None;
            self.sel_point = None;
            self.drag = None;
            self.fit = true;
            self.info = None;
        }
        if self.folder != folder {
            self.painter = None;
        }
        self.folder = folder;
        self.open = Some(id.to_string());
        self.shown = true;
    }

    /// Closes it (the devices show again).
    pub fn close(&mut self) {
        self.open = None;
        self.drag = None;
        self.menu = None;
        self.sel_marker = None;
        self.sel_point = None;
        self.info = None;
    }

    /// Whether it is open and showing (in the device panel's place).
    pub fn showing(&self) -> bool {
        self.open.is_some() && self.shown
    }

    /// The clip open, as last read from the mirror.
    pub fn clip(&self) -> Option<&ClipInfo> {
        self.info.as_ref().map(|(_, c)| c.as_ref())
    }

    /// Reads the open clip again when the song changed; closes when it is gone.
    pub fn refresh(&mut self, mirror: &Mirror) -> Option<&ClipInfo> {
        let id = self.open.clone()?;
        if self.info.as_ref().map(|(v, _)| *v) != Some(mirror.version) {
            match ClipInfo::read(mirror.song(), &id) {
                Some(c) => {
                    if self.sel_marker.is_some_and(|i| i >= c.markers.len()) {
                        self.sel_marker = None;
                    }
                    self.info = Some((mirror.version, Arc::new(c)));
                }
                None => {
                    self.close();
                    return None;
                }
            }
        }
        self.clip()
    }

    /// The song's meter (read again when the song changed).
    pub(crate) fn meter(&mut self, mirror: &Mirror) -> Arc<Meter> {
        if self.meter.as_ref().map(|(v, _)| *v) != Some(mirror.version) {
            self.meter = Some((
                mirror.version,
                Arc::new(Meter::of_room(mirror.song().room())),
            ));
        }
        self.meter.as_ref().expect("just made").1.clone()
    }

    /// The open clip, shared (read again when the song changed).
    pub(crate) fn current(&mut self, mirror: &Mirror) -> Option<Arc<ClipInfo>> {
        self.refresh(mirror)?;
        self.info.as_ref().map(|(_, c)| c.clone())
    }

    /// The painter of the waveform (its overviews made from the song's recordings and the
    /// folder's; made again when the song's files change, so a reversed copy shows).
    pub fn painter(&mut self, mirror: &Mirror) -> &mut ClipPainter {
        let files = mirror.song().files().as_obj().map_or(0, |o| o.len());
        if self.painter.as_ref().map(|(n, _)| *n) != Some(files) {
            let p = ClipPainter::for_song(mirror.song(), self.folder.as_deref());
            self.painter = Some((files, p));
        }
        &mut self.painter.as_mut().expect("just made").1
    }

    /// Hands in a recording's overview (tests, the bench: no file to read it from).
    pub fn insert_peaks(
        &mut self,
        mirror: &Mirror,
        media: &str,
        peaks: std::sync::Arc<crate::clips::Peaks>,
    ) {
        self.painter(mirror).peaks.insert(media, peaks);
    }

    /// Whether a warp marker is selected (the arrows and Delete are the marker's then).
    pub fn marker_selected(&self) -> bool {
        self.showing() && self.sel_marker.is_some()
    }

    /// Whether an envelope point is selected (Delete removes it).
    pub fn point_selected(&self) -> bool {
        self.showing() && self.env_key.is_some() && self.sel_point.is_some()
    }

    /// A job finished: what it made.
    fn poll_jobs(&mut self, out: &mut Vec<Action>) {
        self.jobs.retain_mut(|j| match j.poll() {
            Some(Done::Apply(cmd, say)) => {
                out.push(Action::Apply(cmd));
                out.push(Action::Status(say));
                false
            }
            Some(Done::Nothing(why)) => {
                out.push(Action::Status(why));
                false
            }
            Some(Done::Hits(media, hits)) => {
                self.hits = Some((media, Arc::new(hits)));
                false
            }
            None => true,
        });
    }

    /// The open clip's recording's transients, if found; asks for them once (off the UI
    /// thread) when not yet.
    pub(crate) fn hits_for(&mut self, c: &ClipInfo, mirror: &Mirror) -> Option<Arc<Vec<f64>>> {
        match &self.hits {
            Some((m, h)) if *m == c.media => return Some(h.clone()),
            _ => {}
        }
        if !self
            .jobs
            .iter()
            .any(|j| j.kind == Kind::Hits && j.clip == c.id)
        {
            if let Some(src) = jobs::source(mirror.song(), self.folder.as_deref(), &c.media) {
                self.jobs.push(Job::start(Kind::Hits, c, src, 4));
            } else {
                // Nothing to read: no ticks (asked once).
                self.hits = Some((c.media.clone(), Arc::new(Vec::new())));
            }
        }
        None
    }

    /// Starts `kind` on clip `c`, reading its recording.
    pub(crate) fn start(&mut self, kind: Kind, c: &ClipInfo, mirror: &Mirror) -> Action {
        if self.jobs.iter().any(|j| j.kind == kind && j.clip == c.id) {
            return Action::Status(kind.busy_text().into());
        }
        let Some(src) = jobs::source(mirror.song(), self.folder.as_deref(), &c.media) else {
            return Action::Status(format!("{}: its recording isn't here", c.name));
        };
        let bar = beats_per_bar(mirror);
        self.jobs.push(Job::start(kind, c, src, bar));
        Action::Status(kind.busy_text().into())
    }
}

/// The song's beats to a bar (auto-warp's markers go on each bar's first).
fn beats_per_bar(mirror: &Mirror) -> usize {
    let m = Meter::of_room(mirror.song().room());
    m.bar_at(0.0).count().max(1.0) as usize
}

pub(crate) fn set_warp(c: &ClipInfo, label: &str, changes: Vec<(&str, Value)>) -> Action {
    Action::Apply(obj(&[
        ("cmd", "setWarp".into()),
        ("id", c.id_value.clone()),
        ("changes", obj(&changes)),
        ("label", label.into()),
    ]))
}

pub(crate) fn clip_cmd(c: &ClipInfo, cmd: &str, label: &str, more: Vec<(&str, Value)>) -> Action {
    let mut f: Vec<(&str, Value)> = vec![
        ("cmd", cmd.into()),
        ("id", c.id_value.clone()),
        ("label", label.into()),
    ];
    f.extend(more);
    Action::Apply(obj(&f))
}

/// The next warp mode after `mode` (the page's mode button and `warp-mode`).
pub fn next_mode(mode: &str) -> &'static str {
    let i = model::MODES
        .iter()
        .position(|(k, _)| *k == mode)
        .unwrap_or(1);
    model::MODES[(i + 1) % model::MODES.len()].0
}

/// The audio clips the arrangement has selected, read from the mirror.
fn selected_audio(view: &View, mirror: &Mirror) -> Vec<ClipInfo> {
    view.arrange
        .sel
        .clips
        .iter()
        .filter_map(|id| ClipInfo::read(mirror.song(), id))
        .collect()
}

/// The clip a warp command acts on: the one open, else the one selected, else the one under
/// the playhead on the focused track (app.js warpClip).
fn warp_clip(cv: &mut ClipView, view: &View, mirror: &Mirror, playhead: f64) -> Option<ClipInfo> {
    if cv.showing() {
        if let Some(c) = cv.refresh(mirror) {
            return Some(c.clone());
        }
    }
    if let Some(c) = selected_audio(view, mirror).into_iter().next() {
        return Some(c);
    }
    let empty = ripple_song::Obj::new();
    let room = mirror.song().room().as_obj().unwrap_or(&empty);
    mirror.song().items().iter().find_map(|i| {
        let c = ClipInfo::of_item(i, room)?;
        (c.lane == view.selected && playhead > c.at && playhead < c.at + c.len).then_some(c)
    })
}

/// Runs a command of the list (None: not the clip view's).
pub fn run(
    id: &str,
    cv: &mut ClipView,
    view: &mut View,
    mirror: &Mirror,
    tr: Transport,
    folder: Option<std::path::PathBuf>,
) -> Option<Vec<Action>> {
    let playhead = tr.position / crate::bridge::RATE;
    let say = |s: &str| Some(vec![Action::Status(s.into())]);
    match id {
        // Shift+Tab with a clip open: the clip view and the devices take turns.
        "devices" if cv.open.is_some() => {
            cv.shown = !cv.shown;
            say(if cv.shown {
                "Clip view (Shift+Tab: the devices)"
            } else {
                "Devices (Shift+Tab: the clip view)"
            })
        }
        "warp" => {
            let cs = selected_audio(view, mirror);
            let cs = if cs.is_empty() {
                warp_clip(cv, view, mirror, playhead).into_iter().collect()
            } else {
                cs
            };
            if cs.is_empty() {
                return say("Select audio clips to warp them");
            }
            let on = !cs.iter().all(|c| c.warp_on);
            let cmds = cs
                .iter()
                .map(|c| {
                    obj(&[
                        ("cmd", "setWarp".into()),
                        ("id", c.id_value.clone()),
                        ("changes", obj(&[("on", Value::Bool(on))])),
                    ])
                })
                .collect();
            let label = if on { "Warp on" } else { "Warp off" };
            Some(vec![
                Action::Apply(crate::arrange::edit::batch(label, cmds)),
                Action::Status(
                    if on {
                        "Warp on: follows the song tempo"
                    } else {
                        "Warp off"
                    }
                    .into(),
                ),
            ])
        }
        "warp-mode" => {
            let cs = selected_audio(view, mirror);
            let cs = if cs.is_empty() {
                warp_clip(cv, view, mirror, playhead).into_iter().collect()
            } else {
                cs
            };
            let first = cs.first()?;
            let next = next_mode(&first.mode);
            let cmds = cs
                .iter()
                .map(|c| {
                    obj(&[
                        ("cmd", "setWarp".into()),
                        ("id", c.id_value.clone()),
                        ("changes", obj(&[("mode", next.into())])),
                    ])
                })
                .collect();
            Some(vec![
                Action::Apply(crate::arrange::edit::batch("Warp mode", cmds)),
                Action::Status(format!("Warp mode: {}", model::mode_name(next))),
            ])
        }
        "warp-marker" => {
            let Some(c) = warp_clip(cv, view, mirror, playhead) else {
                return say("Select an audio clip to add a warp marker");
            };
            if playhead <= c.at || playhead >= c.at + c.len {
                return say("Put the playhead inside the clip to add a warp marker there");
            }
            let s = c.s_of_u(c.u_of_t(playhead));
            Some(vec![clip_cmd(
                &c,
                "addWarpMarker",
                "Add warp marker",
                vec![("s", Value::Num(s))],
            )])
        }
        "warp-prev" | "warp-next" => {
            let c = warp_clip(cv, view, mirror, playhead)?;
            if c.markers.is_empty() {
                return say("No warp markers on this clip: double-click its waveform, or Alt+I");
            }
            let dir: i64 = if id == "warp-next" { 1 } else { -1 };
            let n = c.markers.len() as i64;
            let cur = cv
                .sel_marker
                .map_or(if dir > 0 { -1 } else { n }, |i| i as i64);
            cv.sel_marker = Some((cur + dir).clamp(0, n - 1) as usize);
            if cv.open.as_deref() != Some(c.id.as_str()) {
                cv.open(&c.id, folder);
            }
            Some(Vec::new())
        }
        "warp-left" | "warp-right" => {
            let i = cv.sel_marker?;
            let c = cv.refresh(mirror)?.clone();
            let m = *c.markers.get(i)?;
            let meter = cv.meter(mirror);
            let t = c.t_of_beat(&meter.map, m.1);
            let step = if view.arrange.mods.shift {
                meter.bar_at(meter.map.beat_at(t)).beats
            } else {
                match meter.unit(view.arrange.time.pps, t, view.arrange.grid_px) {
                    crate::arrange::grid::Unit::Beats(b) => b,
                    crate::arrange::grid::Unit::Bars(_) => 1.0,
                }
            };
            let dir = if id == "warp-right" { 1.0 } else { -1.0 };
            let (lo, hi) = c.marker_limits(i);
            let b = (m.1 + dir * step).clamp(lo, hi);
            Some(vec![clip_cmd(
                &c,
                "moveWarpMarker",
                "Move warp marker",
                vec![("i", Value::Num(i as f64)), ("b", Value::Num(b))],
            )])
        }
        "warp-delete" => {
            let i = cv.sel_marker.take()?;
            let c = cv.refresh(mirror)?.clone();
            Some(vec![clip_cmd(
                &c,
                "removeWarpMarker",
                "Delete warp marker",
                vec![("i", Value::Num(i as f64))],
            )])
        }
        // Delete with an envelope point selected (the Workspace's, not the list's).
        "env-point-delete" => {
            let i = cv.sel_point.take()?;
            let key = cv.env_key?;
            let c = cv.refresh(mirror)?.clone();
            let mut pts = c.envelope(key).to_vec();
            if i >= pts.len() {
                return None;
            }
            pts.remove(i);
            Some(vec![env_cmd(&c, key, &pts, "Delete envelope point")])
        }
        "reverse-clip" => {
            let cs = selected_audio(view, mirror);
            let cs = if cs.is_empty() {
                cv.showing()
                    .then(|| cv.refresh(mirror).cloned())
                    .flatten()
                    .into_iter()
                    .collect()
            } else {
                cs
            };
            if cs.is_empty() {
                return say("Select audio clips to reverse");
            }
            if folder.is_some() {
                cv.folder = folder;
            }
            Some(
                cs.iter()
                    .map(|c| cv.start(Kind::Reverse, c, mirror))
                    .collect(),
            )
        }
        "clip-envelopes" => {
            let c = selected_audio(view, mirror).into_iter().next()?;
            cv.open(&c.id, folder);
            if cv.env_key.is_none() {
                cv.env_key = Some(
                    model::ENVELOPES
                        .iter()
                        .find(|(k, _)| !c.envelope(k).is_empty())
                        .map_or("gain", |(k, _)| k),
                );
            }
            say("Clip envelopes: click to add a point, drag one, double-click to delete")
        }
        _ => None,
    }
}

/// An envelope written whole (none: removed), as one step.
pub(crate) fn env_cmd(c: &ClipInfo, key: &str, pts: &[model::EnvPoint], label: &str) -> Action {
    clip_cmd(
        c,
        "setClipEnvelope",
        label,
        vec![("key", key.into()), ("points", model::env_value_list(pts))],
    )
}

/// Draws the clip view in the bottom panel (when it shows) and answers what it asked.
pub fn show(
    root: &mut Ui,
    cv: &mut ClipView,
    mirror: &Mirror,
    tr: Transport,
    enabled: bool,
) -> Vec<Action> {
    let mut out = Vec::new();
    cv.poll_jobs(&mut out);
    if !cv.jobs.is_empty() {
        root.ctx().request_repaint();
    }
    if !cv.showing() {
        return out;
    }
    let Some(c) = cv.current(mirror) else {
        return out;
    };
    let screen = root.ctx().content_rect().height();
    let h = HEIGHT.min(screen - t::BAR_H - 140.0).max(160.0);
    egui::Panel::bottom("clip-view")
        .exact_size(h)
        .frame(
            egui::Frame::new()
                .fill(t::PANEL)
                .stroke(Stroke::new(1.0, t::LINE)),
        )
        .show(root, |ui| {
            let r = ui.max_rect();
            let left = Rect::from_min_size(r.min, egui::vec2(t::CLIP_VIEW_W, r.height()));
            let right = Rect::from_min_max(egui::pos2(left.max.x + 1.0, r.min.y), r.max);
            ui.painter()
                .vline(left.max.x, r.y_range(), Stroke::new(1.0, t::LINE));
            let mut cu = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(left.shrink(8.0))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            cu.add_enabled_ui(enabled, |ui| {
                controls::show(ui, cv, &c, mirror, &mut out);
            });
            wave::show(ui, right, cv, &c, mirror, tr, enabled, &mut out);
        });
    if let Some(m) = cv.menu.as_mut() {
        match menus::show(root.ctx(), m) {
            menus::Answer::Picked(pick) => {
                cv.menu = None;
                match cv.groove_menu.take() {
                    // N7f: the Groove menu (devices.js clipGroove's select).
                    Some(ids) => {
                        let g = crate::devices::IDX
                            .iter()
                            .position(|x| *x == pick)
                            .and_then(|i| ids.get(i).cloned())
                            .unwrap_or_default();
                        out.push(clip_cmd(
                            &c,
                            "setClipGroove",
                            if g.is_empty() { "No groove" } else { "Groove" },
                            vec![("groove", g.as_str().into())],
                        ));
                    }
                    None => out.push(set_warp(&c, "Warp mode", vec![("mode", pick.into())])),
                }
            }
            menus::Answer::Closed => {
                cv.menu = None;
                cv.groove_menu = None;
            }
            menus::Answer::Open => {}
        }
    }
    out
}
