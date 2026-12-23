//! Freeze, flatten, the bounce family and Deactivate (N7b), as the page's (app.js freeze,
//! flatten, bounceHere, bounceNew, pasteBounce, toggleActive; freeze.js; bounce.js):
//!
//! - **Freeze** (Ctrl+Alt+Shift+F; again: Unfreeze): the track's own sound (its clips through
//!   its instrument and devices, before its fader) rendered offline from the song's start,
//!   with a tail rendered again twice as long while it still sounds, up to 32 s; kept with the
//!   song as a 48 kHz float WAV with its attacks (its notes' and clips' starts exactly, and what
//!   the engine's detector hears besides: ripple-song `frozen::freeze_hits`) and the tempo it
//!   was rendered at (`frozen_warp`: it follows tempo changes, warped Complex). A group freezes
//!   its bus; its tracks that send to returns are frozen with it for their sends. One undo step
//!   (`setFrozen`). A frozen track's clips, instrument and devices can't be edited: an edit
//!   that changes what the recording was made from is taken back (`frozen_sources` before and
//!   after, `frozen_edit`), and the status says so.
//! - **Flatten**: frozen first if it isn't, then `flattenTrack` (the recording becomes its clip).
//! - **Bounce Track in Place** (a group: Bounce Group in Place): the render as clips cut to the
//!   layout its clips had (`layoutBounce`), its audio effects kept switched off.
//! - **Bounce to New Track** (Ctrl+B): the selected clips (only those sound) or the time
//!   selection to a new track below each source (`bounceToNewTrack`), the source switched off.
//! - **Paste Bounced Audio** (Ctrl+Alt+Shift+V): the copied clips rendered as they sound now,
//!   at the playhead on the selected track (`placeBounce`), or a new take of the selected take
//!   range's take lane (`addBounceTake`).
//! - **Deactivate** (Ctrl+Alt+0): the selected tracks switched off or on (`setTrack active`).
//!
//! Renders go through ripple-bridge's `render_track` (the desktop's offline engine, the track
//! at unity, tapped after its fader); the browser build says it needs the desktop app. A track
//! with Session clips freezes its slots too (`slots`: each slot that fits rendered looping,
//! kept as `frozen.slots[scene]`); a track with only Session clips freezes its slots alone.

pub mod comp;
pub mod consolidate;
pub mod slots;

use egui::{pos2, vec2, Id, Pos2, Rect, Role, Sense, Ui, WidgetInfo};
use ripple_song::frozen::{self as fz};
use ripple_song::json::{Obj, Value};
use ripple_song::lite::{saved_tracks, Lanes};
use ripple_song::{obj as sobj, Song};

use crate::app::Workspace;
use crate::arrange::{obj, Action};
use crate::bridge::RATE;
use crate::mirror::TrackRow;
use crate::tokens as t;
use ripple_bridge::RenderRequest;

/// The commands this file runs.
pub const USABLE: [&str; 6] = [
    "freeze",
    "flatten",
    "bounce-in-place",
    "bounce-new",
    "paste-bounced",
    "deactivate",
];

/// Seconds rendered past the last clip for devices to ring out (freeze.js, bounce.js TAIL).
pub const TAIL: f64 = 4.0;
/// The longest tail rendered (freeze.js MAX_TAIL).
pub const MAX_TAIL: f64 = 32.0;
/// Under this a render is silence (-100 dBFS, bounce.js SILENCE).
pub const SILENCE: f32 = 1e-5;

/// A render: left, right at 48 kHz.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Audio {
    pub fn seconds(&self) -> f64 {
        self.left.len() as f64 / RATE
    }
}

/// freeze.js ringsOut: whether a render's last 100 ms are silence.
pub fn rings_out(r: &Audio) -> bool {
    let n = r.left.len();
    let frames = (RATE / 10.0).round() as usize;
    (n.saturating_sub(frames)..n).all(|i| r.left[i].abs() <= SILENCE && r.right[i].abs() <= SILENCE)
}

/// A span of clips (bounce.js's spans): where it starts, how long, its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub at: f64,
    pub len: f64,
    pub name: String,
}

/// A segment a bounce makes: { at, end, name } (seconds on the time scale).
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub at: f64,
    pub end: f64,
    pub name: String,
}

impl Segment {
    fn value(&self) -> Value {
        obj(&[
            ("at", Value::Num(self.at)),
            ("end", Value::Num(self.end)),
            ("name", self.name.as_str().into()),
        ])
    }
}

/// bounce.js mergeSpans: spans merged where they overlap or meet, in time order, each named
/// after its first.
pub fn merge_spans(spans: &[Span]) -> Vec<Segment> {
    let mut sorted: Vec<Segment> = spans
        .iter()
        .filter(|s| s.len > 0.0)
        .map(|s| Segment {
            at: s.at,
            end: s.at + s.len,
            name: s.name.clone(),
        })
        .collect();
    sorted.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.end.total_cmp(&b.end)));
    let mut out: Vec<Segment> = Vec::new();
    for s in sorted {
        match out.last_mut() {
            Some(last) if s.at <= last.end + 1e-6 => last.end = last.end.max(s.end),
            _ => out.push(s),
        }
    }
    out
}

/// bounce.js layoutSegments: the clips a bounce makes from a render that starts at `start`:
/// one per merged span, keeping what still sounds after it (up to the next span, and 10 ms
/// of quiet) and what sounds before the first.
pub fn layout_segments(spans: &[Span], start: f64, r: &Audio) -> Vec<Segment> {
    let n = r.left.len();
    let merged = merge_spans(spans);
    let frame = |x: f64| ((x - start) * RATE).round().clamp(0.0, n as f64) as usize;
    let loud = |i: usize| r.left[i].abs() > SILENCE || r.right[i].abs() > SILENCE;
    let mut out = Vec::new();
    for (k, s) in merged.iter().enumerate() {
        let (mut a, mut b) = (frame(s.at), frame(s.end));
        if b <= a {
            continue;
        }
        if k == 0 {
            let mut f = 0;
            while f < a && !loud(f) {
                f += 1;
            }
            a = f;
        }
        let until = merged.get(k + 1).map_or(n, |m| frame(m.at));
        if let Some(last) = (b..until).rev().find(|&f| loud(f)) {
            b = until.min(last + 1 + (0.01 * RATE).round() as usize);
        }
        out.push(Segment {
            at: start + a as f64 / RATE,
            end: start + b as f64 / RATE,
            name: s.name.clone(),
        });
    }
    out
}

/// bounce.js mixRenders: renders summed.
pub fn mix(list: &[Audio]) -> Audio {
    let n = list.iter().map(|r| r.left.len()).max().unwrap_or(0);
    let mut out = Audio {
        left: vec![0.0; n],
        right: vec![0.0; n],
    };
    for r in list {
        for i in 0..r.left.len() {
            out.left[i] += r.left[i];
            out.right[i] += r.right[i];
        }
    }
    out
}

/// bounce.js placeInTake: a render placed `at` frames into a take of `frames`.
pub fn place_in_take(r: &Audio, at: i64, frames: usize) -> Audio {
    let mut out = Audio {
        left: vec![0.0; frames],
        right: vec![0.0; frames],
    };
    for i in 0..r.left.len() {
        let j = at + i as i64;
        if j >= 0 && (j as usize) < frames {
            out.left[j as usize] = r.left[i];
            out.right[j as usize] = r.right[i];
        }
    }
    out
}

/// A clip on the time scale, as the bounces read them (audio and MIDI).
#[derive(Clone, Debug, PartialEq)]
pub struct ClipSpan {
    pub id: String,
    pub lane: usize,
    pub at: f64,
    pub len: f64,
    pub name: String,
}

/// Every clip of the song (song.clips()): audio by ripple-song's clip_of, MIDI as saved.
pub fn clips_of(song: &Song) -> Vec<ClipSpan> {
    let room = song.room();
    let empty = Obj::new();
    let r = room.as_obj().unwrap_or(&empty);
    let rid = song.room_id();
    let mut out = Vec::new();
    for it in song.items() {
        if it.get("room") != Some(&rid) || ripple_song::js::truthy(it.get("binned")) {
            continue;
        }
        if let Some(c) = ripple_song::cmd::clips::clip_of(it, r) {
            out.push(ClipSpan {
                id: ripple_song::js::to_string(it.get("id")),
                lane: c.lane as usize,
                at: c.at,
                len: c.len,
                name: it
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }
    for c in room
        .get("midi")
        .and_then(Value::as_arr)
        .into_iter()
        .flatten()
    {
        if !ripple_song::js::truthy(c.get("id")) {
            continue;
        }
        let c = ripple_song::lite::norm_midi(c);
        let f = |k: &str| c.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        out.push(ClipSpan {
            id: ripple_song::js::to_string(c.get("id")),
            lane: f("lane").max(0.0) as usize,
            at: f("at"),
            len: f("len"),
            name: c
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        });
    }
    out
}

/// The name of track `lane` in a message.
fn name_of(song: &Song, lane: usize) -> String {
    let saved = saved_tracks(song.room());
    match ripple_song::tracks::track_field(saved.get(&lane).copied(), lane, "name") {
        Value::Str(n) if !n.is_empty() => n,
        _ => format!("Track {}", lane + 1),
    }
}

/// A track and its group's tracks (freeze.js freezeLanes).
fn with_members(song: &Song, lane: usize) -> Vec<usize> {
    let mut v = vec![lane];
    v.extend(Lanes::of_song(song).group_members(lane));
    v
}

/// bounce.js bounceRefusal: why track `lane` can't be bounced (`new`: to a new track).
pub fn bounce_refusal(song: &Song, lane: usize, new: bool) -> Option<String> {
    let lanes = Lanes::of_song(song);
    if lane >= lanes.len() {
        return Some("There is no track to bounce".into());
    }
    let name = name_of(song, lane);
    if let Some(g) = fz::frozen_group_above(song, &lanes, lane) {
        return Some(format!(
            "{name} is inside {}, which is frozen: unfreeze it first",
            name_of(song, g)
        ));
    }
    if new && fz::is_frozen(saved_tracks(song.room()).get(&lane).copied()) {
        return Some(format!(
            "{name} is frozen: unfreeze it first, or bounce it in place"
        ));
    }
    None
}

/// A copy of `song` where `lanes` play only the clips `ids` (bounce.js onlyClips).
pub fn only_clips(song: &Song, lanes: &[usize], ids: &[String]) -> Song {
    let mut copy = song.clone();
    copy.set_logging(false);
    let keep = |id: &Value| ids.iter().any(|x| Some(x.as_str()) == id.as_str());
    let on = |l: Option<&Value>| {
        let l = l.and_then(Value::as_f64).unwrap_or(0.0).round().max(0.0) as usize;
        lanes.contains(&l)
    };
    let rid = copy.room_id();
    let _ = copy.edit("Bounce", |tx| {
        let n = tx.song().items().len();
        for i in 0..n {
            let it = tx.song().items()[i].clone();
            if it.get("room") == Some(&rid)
                && it.get("kind").and_then(Value::as_str) == Some("memo")
                && it.get("at").is_some_and(|a| !a.is_null())
                && on(it.get("lane"))
                && !keep(it.get("id").unwrap_or(&Value::Null))
            {
                tx.item_put(i, "at", Value::Null)?;
            }
        }
        if let Some(Value::Arr(midi)) = tx.song().room().get("midi").cloned() {
            let kept: Vec<Value> = midi
                .into_iter()
                .filter(|c| !on(c.get("lane")) || keep(c.get("id").unwrap_or(&Value::Null)))
                .collect();
            tx.room_put("midi", Value::Arr(kept))?;
        }
        Ok(())
    });
    copy
}

/// What a freeze rendered and keeps (freeze.js renderFrozen).
pub struct Frozen {
    /// The track's `frozen` field.
    pub frozen: Obj,
    /// A group's tracks frozen with it for their sends: lane → recording.
    pub members: Obj,
    /// The arrangement's render (empty when only Session slots were frozen).
    pub render: Audio,
    /// The `setFile` commands keeping the recordings with the song.
    pub files: Vec<Value>,
}

/// ❄ drawn (the app's font has no such glyph): three strokes crossing, with small barbs.
fn paint_snowflake(p: &egui::Painter, c: Pos2, r: f32, col: egui::Color32) {
    let st = egui::Stroke::new(1.3, col);
    for k in 0..3 {
        let a = std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 3.0;
        let d = vec2(a.cos(), a.sin()) * r;
        p.line_segment([c - d, c + d], st);
        for s in [-1.0f32, 1.0] {
            let tip = c + d * s * 0.62;
            for b in [-0.6f32, 0.6] {
                let ba = a + b;
                p.line_segment([tip, tip - vec2(ba.cos(), ba.sin()) * s * r * 0.35], st);
            }
        }
    }
}

/// ⏻ drawn: a ring open at the top with a stroke through the gap.
fn paint_power(p: &egui::Painter, c: Pos2, r: f32, col: egui::Color32) {
    let st = egui::Stroke::new(1.4, col);
    let n = 20;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2
                + 0.6
                + (std::f32::consts::TAU - 1.2) * i as f32 / n as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    p.add(egui::Shape::line(pts, st));
    p.line_segment([c - vec2(0.0, r + 1.0), c - vec2(0.0, r * 0.15)], st);
}

/// The ❄ and ⏻ tags on a head (app.js fillHead's frozen-tag and inactive-tag), left of its
/// name at `at` (its middle): the width they take.
pub fn head_tags(
    ui: &mut Ui,
    p: &egui::Painter,
    tr: &TrackRow,
    at: Pos2,
    clip: Rect,
    enabled: bool,
    out: &mut Vec<Action>,
) -> f32 {
    let mut x = at.x;
    let tags: [(bool, &str, &str); 2] = [
        (
            tr.frozen && tr.in_frozen.is_none(),
            "❄",
            "Unfreeze (frozen: its clips, instrument and devices play as a recording)",
        ),
        (
            tr.inactive,
            "⏻",
            "Switch on (switched off: it makes no sound and costs nothing)",
        ),
    ];
    for (shown, glyph, name) in tags {
        if !shown {
            continue;
        }
        let r = Rect::from_center_size(pos2(x + 8.0, at.y), vec2(16.0, 16.0));
        let resp = ui.interact(
            r.intersect(clip),
            Id::unique(("head-tag", glyph, tr.lane)),
            Sense::click(),
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        let col = if glyph == "❄" { t::FROZEN } else { t::MUTED };
        let col = if resp.hovered() { t::TEXT } else { col };
        if glyph == "❄" {
            paint_snowflake(p, r.center(), 5.5, col);
        } else {
            paint_power(p, r.center(), 5.0, col);
        }
        if enabled && resp.clicked() {
            let lane = Value::Num(tr.lane as f64);
            out.push(Action::Apply(if glyph == "❄" {
                obj(&[
                    ("cmd", "setFrozen".into()),
                    ("lane", lane),
                    ("frozen", Value::Null),
                    ("label", "Unfreeze track".into()),
                ])
            } else {
                obj(&[
                    ("cmd", "setTrack".into()),
                    ("lane", lane),
                    ("changes", obj(&[("active", Value::Bool(true))])),
                    ("label", "Activate track".into()),
                ])
            }));
        }
        x += 18.0;
    }
    x - at.x
}

fn lane_v(l: usize) -> Value {
    Value::Num(l as f64)
}

impl Workspace {
    /// Runs one of [`USABLE`]: None if it isn't this file's.
    pub(crate) fn freeze_run(&mut self, id: &str) -> Option<()> {
        if !USABLE.contains(&id) {
            return None;
        }
        let lane = self.view.selected;
        let r = match id {
            "freeze" => self.freeze(lane),
            "flatten" => self.flatten(lane),
            "bounce-in-place" => self.bounce_in_place(lane),
            "bounce-new" => self.bounce_new(),
            "paste-bounced" => self.paste_bounced(),
            _ => self.deactivate(lane),
        };
        self.status = match r {
            Ok(s) | Err(s) => s,
        };
        Some(())
    }

    /// A command as one undo step, answered.
    fn freeze_apply(&mut self, cmd: Value) -> Result<Value, String> {
        let v = self.apply(cmd).map_err(|e| e.to_string())?;
        self.view.arrange.answered(&v);
        Ok(v)
    }

    /// Runs `cmd` with a frozen track's edit refused (song.js refuseFrozen): None when no
    /// track is frozen (run as usual). An edit refused is taken back and the status says so.
    pub(crate) fn apply_guarded(
        &mut self,
        cmd: &Value,
    ) -> Option<Result<Value, ripple_song::Error>> {
        if fz::frozen_lanes_of(self.song.room()).is_empty() {
            return None;
        }
        // A freeze's own steps change what is frozen: not refused (frozenEdit skips a lane
        // whose recording changed).
        let before = fz::frozen_sources(&self.song);
        let open = self.song.step_open();
        let mark = self.song.step_mark();
        if !open {
            let name = cmd.get("cmd").and_then(Value::as_str).unwrap_or("");
            let label = cmd
                .get("label")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| ripple_song::command::label_of(name).to_string());
            self.song.begin_step(&label);
        }
        let r = self.song.apply(cmd);
        let lane = if r.is_ok() {
            fz::frozen_edit(&before, &fz::frozen_sources(&self.song))
        } else {
            None
        };
        if let Some(l) = lane {
            if open {
                self.song.rollback_step(mark);
            } else {
                self.song.abort_step();
            }
            self.status = format!(
                "{} is frozen: its clips, slots and devices can't be edited (Ctrl+Alt+Shift+F unfreezes it)",
                name_of(&self.song, l)
            );
        } else if !open {
            self.song.end_step();
        }
        Some(match lane {
            Some(l) => Err(ripple_song::Error(format!(
                "{} is frozen",
                name_of(&self.song, l)
            ))),
            None => r,
        })
    }

    /// Track `lane` rendered at unity from `start` to `end` seconds of `song` (freeze.js
    /// renderSpan).
    fn render_span(
        &mut self,
        song: &Song,
        lane: usize,
        start: f64,
        end: f64,
    ) -> Result<Audio, String> {
        let from = (start * RATE).round().max(0.0) as u64;
        let to = (end * RATE).round().max(0.0) as u64;
        let r = self.bridge.render_track(
            song,
            &RenderRequest {
                start: from,
                frames: to.saturating_sub(from),
            },
            lane,
        )?;
        Ok(Audio {
            left: r.audio.left,
            right: r.audio.right,
        })
    }

    /// freeze.js renderFreeze: the track's sound from the song's start, its tail rendered
    /// again twice as long while it still sounds. None with nothing to freeze.
    fn render_freeze(&mut self, lane: usize) -> Result<Option<Audio>, String> {
        let lanes = with_members(&self.song, lane);
        let song = self.song.clone();
        let mut tail = TAIL;
        loop {
            let Some((a, b)) = fz::freeze_span(&song, &lanes, tail) else {
                return Ok(None);
            };
            let r = self.render_span(&song, lane, a, b)?;
            if tail >= MAX_TAIL || rings_out(&r) {
                return Ok(Some(r));
            }
            tail *= 2.0;
        }
    }

    /// A render kept with the song as track `lane`'s frozen recording (freeze.js
    /// keepRecording): its media, its attacks and the tempo it was rendered at.
    fn keep_recording(&mut self, lane: usize, r: Audio, files: &mut Vec<Value>) -> Obj {
        let rendered = r.seconds();
        #[cfg(not(target_arch = "wasm32"))]
        let found: Vec<f64> = ripple_engine::stretch::transients(&r.left, &r.right)
            .into_iter()
            .map(|f| f as f64 / RATE)
            .collect();
        #[cfg(target_arch = "wasm32")]
        let found: Vec<f64> = Vec::new();
        let (media, seconds) = self.keep_audio(r.left, r.right, files);
        let lanes = with_members(&self.song, lane);
        let hits = fz::freeze_hits(&self.song, &lanes, &found, seconds, 0.02);
        let room = self.song.room().as_obj().cloned().unwrap_or_default();
        let mut f = sobj![
            ("media", media.as_str()),
            ("at", 0.0),
            ("len", seconds),
            ("warp", fz::frozen_warp(&room, rendered))
        ];
        if !hits.is_empty() {
            f.insert(
                "hits",
                Value::Arr(hits.into_iter().map(Value::Num).collect()),
            );
        }
        f
    }

    /// freeze.js renderFrozen: the render a freeze of `lane` keeps, without changing the song.
    /// Err with why not; Ok(None) with nothing to freeze.
    fn render_frozen(&mut self, lane: usize) -> Result<Option<Frozen>, String> {
        if let Some(why) = fz::freeze_refusal(&self.song, lane) {
            return Err(why);
        }
        if let Some(why) = fz::group_freeze_block(&self.song, lane) {
            return Err(why);
        }
        let lanes = Lanes::of_song(&self.song);
        let saved = saved_tracks(self.song.room());
        let senders: Vec<usize> = if lanes.t.get(lane).is_some_and(|t| t.group) {
            lanes
                .group_members(lane)
                .into_iter()
                .filter(|l| fz::sends_used(saved.get(l).copied()))
                .collect()
        } else {
            Vec::new()
        };
        let mut files = Vec::new();
        let mut members = Obj::new();
        for l in senders {
            if let Some(m) = self.render_freeze(l)?.filter(|m| !m.left.is_empty()) {
                let f = self.keep_recording(l, m, &mut files);
                members.insert(l.to_string(), f);
            }
        }
        // The arrangement, then the Session slots (a track with only Session clips freezes
        // too).
        let r = self
            .render_freeze(lane)?
            .filter(|r| !r.left.is_empty())
            .unwrap_or_default();
        let slots = self.render_slots(lane)?;
        if r.left.is_empty() && slots.is_empty() {
            return Ok(None);
        }
        let mut frozen = if r.left.is_empty() {
            Obj::new()
        } else {
            self.keep_recording(lane, r.clone(), &mut files)
        };
        if !slots.is_empty() {
            let kept = self.keep_slots(slots, &mut files);
            frozen.insert("slots", Value::Obj(kept));
        }
        Ok(Some(Frozen {
            frozen,
            members,
            render: r,
            files,
        }))
    }

    /// Freeze or unfreeze track `lane` (app.js freeze).
    fn freeze(&mut self, lane: usize) -> Result<String, String> {
        let Some(tr) = self.mirror.tracks().get(lane).cloned() else {
            return Ok(String::new());
        };
        if let Some(g) = tr.in_frozen {
            return Err(format!(
                "{} is inside {}, which is frozen",
                tr.name,
                name_of(&self.song, g)
            ));
        }
        if tr.frozen {
            return self.unfreeze(lane);
        }
        let Some(made) = self.render_frozen(lane)? else {
            return Ok(format!("{} has no clips to freeze", tr.name));
        };
        let mut cmds = made.files;
        cmds.push(obj(&[
            ("cmd", "setFrozen".into()),
            ("lane", lane_v(lane)),
            ("frozen", Value::Obj(made.frozen)),
            ("members", Value::Obj(made.members)),
        ]));
        self.freeze_apply(crate::arrange::edit::batch("Freeze track", cmds))?;
        if tr.group {
            let saved = saved_tracks(self.song.room());
            let sending = Lanes::of_song(&self.song)
                .group_members(lane)
                .into_iter()
                .filter(|l| fz::sends_only(saved.get(l).copied()))
                .count();
            let how = match sending {
                0 => "its bus; its tracks rest".to_string(),
                1 => "its bus; a track plays into its sends, the rest rest".to_string(),
                n => format!("its bus; {n} tracks play into their sends, the rest rest"),
            };
            Ok(format!("Froze {} ({how})", tr.name))
        } else {
            Ok(format!("Froze {}", tr.name))
        }
    }

    /// freeze.js unfreezeTrack.
    fn unfreeze(&mut self, lane: usize) -> Result<String, String> {
        let name = name_of(&self.song, lane);
        self.freeze_apply(obj(&[
            ("cmd", "setFrozen".into()),
            ("lane", lane_v(lane)),
            ("frozen", Value::Null),
            ("label", "Unfreeze track".into()),
        ]))?;
        Ok(format!("Unfroze {name}"))
    }

    /// app.js flatten (freeze.js flattenTrack): frozen first if it isn't, then its recording
    /// becomes its clip.
    fn flatten(&mut self, lane: usize) -> Result<String, String> {
        let Some(tr) = self.mirror.tracks().get(lane).cloned() else {
            return Ok(String::new());
        };
        if tr.in_frozen.is_some() {
            return Err(format!(
                "{} is frozen with its group: flatten the group",
                tr.name
            ));
        }
        if !tr.frozen {
            self.freeze(lane)?;
            if !fz::is_frozen(saved_tracks(self.song.room()).get(&lane).copied()) {
                return Ok(format!("{} has nothing to flatten", tr.name));
            }
        }
        let f = fz::frozen_lanes_of(self.song.room())
            .remove(&lane)
            .unwrap_or_default();
        let mut c = vec![
            ("cmd", Value::from("flattenTrack")),
            ("lane", lane_v(lane)),
            ("label", "Flatten track".into()),
        ];
        if f.has("media") {
            c.push(("seconds", f.get("len").cloned().unwrap_or_default()));
        }
        self.freeze_apply(obj(&c))?;
        Ok(if tr.group {
            format!(
                "Flattened {}: it plays its recording as a clip; its tracks are gone (undo brings them back)",
                tr.name
            )
        } else {
            format!("Flattened {}: it plays its recording as a clip", tr.name)
        })
    }

    /// bounce.js bounceInPlace (Bounce Track in Place; a group: Bounce Group in Place).
    fn bounce_in_place(&mut self, lane: usize) -> Result<String, String> {
        let Some(tr) = self.mirror.tracks().get(lane).cloned() else {
            return Ok(String::new());
        };
        if let Some(why) = bounce_refusal(&self.song, lane, false) {
            return Err(why);
        }
        let label = if tr.group {
            "Bounce group in place"
        } else {
            "Bounce track in place"
        };
        let lanes = with_members(&self.song, lane);
        let spans: Vec<Span> = clips_of(&self.song)
            .into_iter()
            .filter(|c| lanes.contains(&c.lane))
            .map(|c| Span {
                at: c.at,
                len: c.len,
                name: c.name,
            })
            .collect();
        let frozen_now = fz::frozen_lanes_of(self.song.room()).remove(&lane);
        type Layout = Option<(f64, f64, Vec<Segment>)>;
        let (cmds, layout): (Vec<Value>, Layout) = match frozen_now {
            // A frozen track is flattened as it is (its recording is the bounce).
            Some(f) => {
                let at = f.get("at").and_then(Value::as_f64).unwrap_or(0.0);
                let len = f.get("len").and_then(Value::as_f64).unwrap_or(0.0);
                let seg = Segment {
                    at,
                    end: at + len,
                    name: tr.name.clone(),
                };
                (Vec::new(), f.has("media").then_some((at, len, vec![seg])))
            }
            None => {
                if let Some(why) = fz::group_freeze_block(&self.song, lane) {
                    return Err(why.replace("freeze the group", "bounce the group"));
                }
                let Some(made) = self
                    .render_frozen(lane)?
                    .filter(|m| !m.render.left.is_empty())
                else {
                    return Ok(format!("{} has nothing to bounce", tr.name));
                };
                let segments = layout_segments(&spans, 0.0, &made.render);
                let mut cmds = made.files;
                let at = made.frozen.get("at").and_then(Value::as_f64).unwrap_or(0.0);
                cmds.push(obj(&[
                    ("cmd", "setFrozen".into()),
                    ("lane", lane_v(lane)),
                    ("frozen", Value::Obj(made.frozen)),
                    ("members", Value::Obj(made.members)),
                ]));
                (cmds, Some((at, made.render.seconds(), segments)))
            }
        };
        // One undo step: the render kept and frozen, flattened (its effects kept, off), cut
        // to the layout.
        self.song.begin_step(label);
        let r = (|| -> Result<(), String> {
            for c in cmds {
                self.song.apply(&c).map_err(|e| e.to_string())?;
            }
            let mut f = vec![
                ("cmd", Value::from("flattenTrack")),
                ("lane", lane_v(lane)),
                ("bypass", Value::Bool(true)),
            ];
            if let Some((_, s, _)) = &layout {
                f.push(("seconds", Value::Num(*s)));
            }
            let made = self.song.apply(&obj(&f)).map_err(|e| e.to_string())?;
            if let (Some((from, seconds, segments)), Some(id)) = (layout, made.get("id")) {
                self.song
                    .apply(&obj(&[
                        ("cmd", "layoutBounce".into()),
                        ("id", id.clone()),
                        ("from", Value::Num(from)),
                        ("seconds", Value::Num(seconds)),
                        (
                            "segments",
                            Value::Arr(segments.iter().map(Segment::value).collect()),
                        ),
                    ]))
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })();
        match r {
            Ok(()) => {
                self.song.end_step();
                self.follow();
                Ok(if tr.group {
                    format!(
                        "{} is an audio track playing its bus; its tracks are gone (undo brings them back)",
                        tr.name
                    )
                } else {
                    format!(
                        "{} plays its bounce; its devices are kept, switched off",
                        tr.name
                    )
                })
            }
            Err(e) => {
                self.song.abort_step();
                self.follow();
                Err(format!("{label} failed: {e}"))
            }
        }
    }

    /// bounce.js renderTail: track `lane` of `song` from `start` to `end`; a bounce of clips
    /// (`tail`) again with a longer tail while it still sounds at the end.
    fn render_tail(
        &mut self,
        song: &Song,
        lane: usize,
        start: f64,
        end: f64,
        tail: bool,
    ) -> Result<Audio, String> {
        let mut t = TAIL;
        loop {
            let r = self.render_span(song, lane, start, if tail { end - TAIL + t } else { end })?;
            if !tail || t >= MAX_TAIL || rings_out(&r) {
                return Ok(r);
            }
            t *= 2.0;
        }
    }

    /// The selected clips (ids, as the arrangement selects them) on the time scale.
    fn selected_clips(&self) -> Vec<ClipSpan> {
        let sel = &self.view.arrange.sel.clips;
        clips_of(&self.song)
            .into_iter()
            .filter(|c| sel.contains(&c.id))
            .collect()
    }

    /// bounce.js bounceToNewTrack with newTrackSources (Ctrl+B).
    fn bounce_new(&mut self) -> Result<String, String> {
        let lanes = Lanes::of_song(&self.song);
        // (lane, start, end, ids, spans)
        type Source = (usize, f64, f64, Option<Vec<String>>, Vec<Span>);
        let mut sources: Vec<Source> = Vec::new();
        let names: Vec<String> = (0..lanes.len()).map(|l| name_of(&self.song, l)).collect();
        if let Some(ts) = self.view.arrange.sel.time.filter(|t| t.is_range()) {
            let picked: Vec<usize> = (ts.first..=ts.last).filter(|l| *l < lanes.len()).collect();
            for &l in &picked {
                if picked
                    .iter()
                    .any(|&g| g != l && lanes.group_members(g).contains(&l))
                {
                    continue;
                }
                sources.push((
                    l,
                    ts.start,
                    ts.end,
                    None,
                    vec![Span {
                        at: ts.start,
                        len: ts.end - ts.start,
                        name: names[l].clone(),
                    }],
                ));
            }
        } else {
            let clips = self.selected_clips();
            let mut by: std::collections::BTreeMap<usize, Vec<ClipSpan>> = Default::default();
            for c in clips.into_iter().filter(|c| c.lane < lanes.len()) {
                by.entry(c.lane).or_default().push(c);
            }
            for (l, cs) in by {
                let start = cs.iter().map(|c| c.at).fold(f64::INFINITY, f64::min);
                let end = cs.iter().map(|c| c.at + c.len).fold(0.0, f64::max) + TAIL;
                let spans = cs
                    .iter()
                    .map(|c| Span {
                        at: c.at,
                        len: c.len,
                        name: c.name.clone(),
                    })
                    .collect();
                sources.push((
                    l,
                    start,
                    end,
                    Some(cs.into_iter().map(|c| c.id).collect()),
                    spans,
                ));
            }
        }
        if sources.is_empty() {
            return Err("Select clips or a time selection to bounce".into());
        }
        for s in &sources {
            if let Some(why) = bounce_refusal(&self.song, s.0, true) {
                return Err(why);
            }
        }
        if lanes.len() + sources.len() > ripple_song::lite::MAX_TRACKS as usize {
            return Err("There is no room for more tracks".into());
        }
        let mut cmds = Vec::new();
        let mut list = Vec::new();
        let mut group = false;
        for (lane, start, end, ids, spans) in sources {
            group |= lanes.t[lane].group;
            let own = with_members(&self.song, lane);
            let song = match &ids {
                Some(ids) => only_clips(&self.song, &own, ids),
                None => self.song.clone(),
            };
            let r = self.render_tail(&song, lane, start, end, ids.is_some())?;
            if r.left.is_empty() {
                continue;
            }
            let segments = if ids.is_some() {
                layout_segments(&spans, start, &r)
            } else {
                vec![Segment {
                    at: start,
                    end,
                    name: spans
                        .first()
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| names[lane].clone()),
                }]
            };
            if segments.is_empty() {
                continue;
            }
            let rendered = r.seconds();
            let (media, seconds) = self.keep_audio(r.left, r.right, &mut cmds);
            list.push(obj(&[
                ("lane", lane_v(lane)),
                ("media", media.as_str().into()),
                ("mime", "audio/wav".into()),
                ("seconds", Value::Num(seconds)),
                ("rendered", Value::Num(rendered)),
                ("start", Value::Num(start)),
                (
                    "segments",
                    Value::Arr(segments.iter().map(Segment::value).collect()),
                ),
            ]));
        }
        if list.is_empty() {
            return Ok("Nothing to bounce: it is silent".into());
        }
        let label = if group {
            "Bounce group to new track"
        } else {
            "Bounce to new track"
        };
        cmds.push(obj(&[
            ("cmd", "bounceToNewTrack".into()),
            ("sources", Value::Arr(list)),
        ]));
        let v = self.freeze_apply(crate::arrange::edit::batch(label, cmds))?;
        // The batch's last answer: { value: [new lanes], relanes }.
        let made = match &v {
            Value::Arr(a) => a.last().cloned().unwrap_or_default(),
            v => v.clone(),
        };
        let new: Vec<usize> = made
            .get("value")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_f64)
                    .map(|l| l as usize)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(&first) = new.first() {
            self.view.selected = first;
            self.view.reveal_selected = true;
        }
        let names: Vec<String> = new.iter().map(|&l| name_of(&self.song, l)).collect();
        Ok(format!(
            "{}: the original{} kept, switched off",
            names.join(", "),
            if names.len() > 1 { "s are" } else { " is" }
        ))
    }

    /// bounce.js pasteBounced (Ctrl+Alt+Shift+V): the copied clips as they sound now, at the
    /// playhead on the selected track, or a new take of the selected take range's take lane.
    fn paste_bounced(&mut self) -> Result<String, String> {
        let all = clips_of(&self.song);
        let copied: Vec<ClipSpan> = self
            .view
            .arrange
            .clipboard
            .iter()
            .filter_map(|(id, _, _)| all.iter().find(|c| &c.id == id).cloned())
            .collect();
        if copied.is_empty() {
            return Err("Copy clips first: what was copied is gone".into());
        }
        let lanes = Lanes::of_song(&self.song);
        let mut src: Vec<usize> = copied.iter().map(|c| c.lane).collect();
        src.sort_unstable();
        src.dedup();
        for &l in &src {
            if let Some(why) = bounce_refusal(&self.song, l, true) {
                return Err(why);
            }
        }
        let heard: Vec<usize> = src
            .iter()
            .copied()
            .filter(|&l| {
                !src.iter()
                    .any(|&g| g != l && lanes.group_members(g).contains(&l))
            })
            .collect();
        let start = copied.iter().map(|c| c.at).fold(f64::INFINITY, f64::min);
        let end = copied.iter().map(|c| c.at + c.len).fold(0.0, f64::max) + TAIL;
        let take = self.comp_selected_take();
        let playhead = self.bridge.transport().position / RATE;
        let (lane, at) = match &take {
            Some(t) => (t.lane, t.from),
            None => (self.view.selected, playhead),
        };
        // Where it goes (bounce.js pasteTargetOf).
        let mut convert = false;
        if take.is_none() {
            let Some(tr) = self.mirror.tracks().get(lane).cloned() else {
                return Err("There is no track to paste onto".into());
            };
            if tr.frozen || tr.in_frozen.is_some() {
                return Err(format!("{} is frozen: unfreeze it first", tr.name));
            }
            if tr.group {
                return Err(
                    "A group track holds no clips: paste the bounce onto an audio track".into(),
                );
            }
            if tr.instrument {
                if all.iter().any(|c| c.lane == lane) {
                    return Err("Paste Bounced Audio goes onto an audio track, an empty MIDI track or a take lane".into());
                }
                convert = true;
            }
        }
        let ids: Vec<String> = copied.iter().map(|c| c.id.clone()).collect();
        let mut renders = Vec::new();
        for &l in &heard {
            let own = with_members(&self.song, l);
            let song = only_clips(&self.song, &own, &ids);
            renders.push(self.render_tail(&song, l, start, end, true)?);
        }
        let r = mix(&renders);
        if r.left.is_empty() {
            return Ok("Nothing to paste: it is silent".into());
        }
        let spans: Vec<Span> = copied
            .iter()
            .map(|c| Span {
                at: c.at,
                len: c.len,
                name: c.name.clone(),
            })
            .collect();
        let segments = layout_segments(&spans, start, &r);
        let Some(first) = segments.first().cloned() else {
            return Ok("Nothing to paste: it is silent".into());
        };
        let mut cmds = Vec::new();
        if let Some(t) = take {
            if (t.stretch - 1.0).abs() > 1e-6 {
                return Err("The take lane plays at another tempo than it was recorded at: paste the bounce onto an audio track".into());
            }
            let frames = (t.length * RATE).round() as usize;
            let off = ((at - t.origin) * RATE).round() as i64
                - ((first.at - start) * RATE).round() as i64;
            let placed = place_in_take(&r, off, frames);
            let (media, seconds) = self.keep_audio(placed.left, placed.right, &mut cmds);
            cmds.push(obj(&[
                ("cmd", "addBounceTake".into()),
                ("group", t.group.as_str().into()),
                ("media", media.as_str().into()),
                ("mime", "audio/wav".into()),
                ("seconds", Value::Num(seconds)),
            ]));
            self.freeze_apply(crate::arrange::edit::batch("Paste bounced audio", cmds))?;
            return Ok("Pasted bounced audio as a new take".into());
        }
        let (media, seconds) = self.keep_audio(r.left, r.right, &mut cmds);
        if convert {
            cmds.push(obj(&[
                ("cmd", "setTrackInstrument".into()),
                ("lane", lane_v(lane)),
                ("changes", obj(&[("instrument", Value::Null)])),
            ]));
        }
        cmds.push(obj(&[
            ("cmd", "placeBounce".into()),
            ("lane", lane_v(lane)),
            ("media", media.as_str().into()),
            ("mime", "audio/wav".into()),
            ("seconds", Value::Num(seconds)),
            ("start", Value::Num(start)),
            (
                "segments",
                Value::Arr(segments.iter().map(Segment::value).collect()),
            ),
            ("shift", Value::Num(at - first.at)),
        ]));
        self.freeze_apply(crate::arrange::edit::batch("Paste bounced audio", cmds))?;
        Ok("Pasted bounced audio".into())
    }

    /// app.js toggleActive (Ctrl+Alt+0): the selected tracks switched off or on.
    fn deactivate(&mut self, lane: usize) -> Result<String, String> {
        let sel = &self.view.arrange.sel.lanes;
        let lanes: Vec<usize> = if sel.len() > 1 && sel.contains(&lane) {
            sel.iter().copied().collect()
        } else {
            vec![lane]
        };
        let rows: Vec<TrackRow> = lanes
            .iter()
            .filter_map(|&l| self.mirror.tracks().get(l).cloned())
            .collect();
        let Some(first) = rows.first() else {
            return Ok(String::new());
        };
        let on = first.inactive;
        let cmds = rows
            .iter()
            .map(|r| {
                obj(&[
                    ("cmd", "setTrack".into()),
                    ("lane", lane_v(r.lane)),
                    ("changes", obj(&[("active", Value::Bool(on))])),
                ])
            })
            .collect();
        let label = if on {
            "Activate track"
        } else {
            "Deactivate track"
        };
        self.freeze_apply(crate::arrange::edit::batch(label, cmds))?;
        let who = if rows.len() > 1 {
            format!("{} tracks", rows.len())
        } else {
            first.name.clone()
        };
        Ok(if on {
            format!("{who} switched on")
        } else {
            format!("{who} switched off: no sound, no cost")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(at: f64, len: f64, name: &str) -> Span {
        Span {
            at,
            len,
            name: name.into(),
        }
    }

    #[test]
    fn spans_merge_where_they_meet() {
        let m = merge_spans(&[
            span(4.0, 1.0, "c"),
            span(0.0, 2.0, "a"),
            span(1.5, 1.0, "b"),
        ]);
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].at, m[0].end, m[0].name.as_str()), (0.0, 2.5, "a"));
        assert_eq!((m[1].at, m[1].end), (4.0, 5.0));
    }

    #[test]
    fn a_layout_keeps_what_still_sounds() {
        // One second of silence, a sound from 1 s to 1.5 s, silence; one span 1..1.2 s.
        let n = 48_000 * 3;
        let mut r = Audio {
            left: vec![0.0; n],
            right: vec![0.0; n],
        };
        r.left[48_000..72_000].fill(0.5);
        let s = layout_segments(&[span(1.0, 0.2, "x")], 0.0, &r);
        assert_eq!(s.len(), 1);
        assert!((s[0].at - 1.0).abs() < 1e-9, "{}", s[0].at);
        // Its tail to 1.5 s and 10 ms of quiet.
        assert!((s[0].end - 1.51).abs() < 1e-4, "{}", s[0].end);
        assert!(!rings_out(&Audio {
            left: vec![0.1; 10_000],
            right: vec![0.0; 10_000]
        }));
        assert!(rings_out(&r));
    }

    #[test]
    fn renders_mix_and_land_in_a_take() {
        let a = Audio {
            left: vec![1.0, 1.0],
            right: vec![0.0, 0.0],
        };
        let m = mix(&[a.clone(), a.clone()]);
        assert_eq!(m.left, vec![2.0, 2.0]);
        let p = place_in_take(&a, 1, 4);
        assert_eq!(p.left, vec![0.0, 1.0, 1.0, 0.0]);
        let p = place_in_take(&a, -1, 2);
        assert_eq!(p.left, vec![1.0, 0.0]);
    }
}
