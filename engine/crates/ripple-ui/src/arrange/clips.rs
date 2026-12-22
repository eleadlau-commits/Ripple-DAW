//! The clips on the arrangement: an index of where they are (built from the mirror when an op
//! touched them, lane by lane in time order, so a frame finds the few on screen by binary
//! search), and the [`ClipPainter`] hook that draws each one.
//!
//! The hook is small on purpose: the canvas decides which clips show and where (a rectangle in
//! points), the painter draws inside it. [`PlainClips`] draws a block in its track's colour
//! with a header band and its name; a painter that knows more (waveforms, MIDI previews: the
//! ui-clips modules) replaces it with [`crate::Workspace::set_clip_painter`].
//!
//! What a painter may assume:
//! - it is called only for clips that overlap the lanes' area on screen, once a frame each,
//!   back to front in lane order, and only while the canvas is drawn;
//! - `frame.rect` is the whole clip (it can reach past the canvas when the clip does);
//!   `frame.clip` is the part of the canvas it may draw in (the painter's clip rect is set to it);
//! - `x = frame.rect.left() + (t - clip.at) * frame.pps` for any time `t` (s) on the timeline;
//! - `clip.source` is the clip as the song saves it, read only (an item for audio, an entry of
//!   `room.midi` for MIDI), and `frame.song` is the mirror (tempo map, files), read only;
//! - the canvas draws the selection and the playhead over it afterwards;
//! - [`ClipPainter::begin`] comes once a frame before the first clip.

use egui::{Align2, Color32, CornerRadius, Painter, Rect, Stroke};
use ripple_song::cmd::clips::clip_of;
use ripple_song::json::Value;
use ripple_song::song::{List, Op, Root, Seg};
use ripple_song::Song;

use crate::tokens as t;

/// Audio (a recording on the time scale) or MIDI (notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKind {
    Audio,
    Midi,
}

/// A clip as the painter sees it.
#[derive(Clone, Copy, Debug)]
pub struct ClipView<'a> {
    pub id: &'a str,
    pub kind: ClipKind,
    /// The lane it is saved on (a hidden lane's clip shows on its folded group's row).
    pub lane: usize,
    /// Where it starts on the timeline and how long it shows (s).
    pub at: f64,
    pub len: f64,
    /// Where in its content it starts: audio, seconds into its rendered recording (warped or
    /// not: ripple-song clip_of's `offset`); MIDI, beats into its notes (the clip's `offset`).
    pub offset: f64,
    pub name: &'a str,
    /// Its track's colour.
    pub color: Color32,
    /// Its track is muted (drawn dim).
    pub muted: bool,
    /// Its track is frozen (drawn hatched).
    pub frozen: bool,
    /// Shown on a folded group's row (a summary of the group's tracks).
    pub folded: bool,
    /// Selected (drawn with the selection's outline and fade handles).
    pub selected: bool,
    /// Its fades (s; audio), as shown: while a fade handle is dragged, where it would be.
    /// `at`, `len` and `offset` are as shown too (a trimmed edge, a moved clip).
    pub fade_in: f64,
    pub fade_out: f64,
    /// The clip as the song saves it (read only).
    pub source: &'a Value,
}

/// Where a clip is drawn.
#[derive(Clone, Copy)]
pub struct ClipFrame<'a> {
    /// The whole clip, in points.
    pub rect: Rect,
    /// The part of the canvas it may draw in.
    pub clip: Rect,
    /// Points a second.
    pub pps: f64,
    /// The song as the mirror has it.
    pub song: &'a Song,
}

/// Where a track's take lanes are drawn (N7b comping).
#[derive(Clone, Copy, Debug)]
pub struct TakeFrame {
    /// The lanes' left edge (time `scroll_x` there), points a second.
    pub left: f32,
    pub scroll_x: f64,
    pub pps: f64,
    pub color: egui::Color32,
    pub audible: bool,
}

impl TakeFrame {
    /// Where time `t` (s) is.
    pub fn x(&self, t: f64) -> f32 {
        self.left + ((t - self.scroll_x) * self.pps) as f32
    }
}

/// The plain take lanes: each take a dim block, what the comp plays from it bright
/// (timeline.js drawTakes without waveforms).
pub fn paint_plain_takes(
    painter: &Painter,
    groups: &[ripple_song::takes::TakeGroup],
    rows: &[Rect],
    f: TakeFrame,
) {
    for (k, r) in rows.iter().enumerate() {
        for g in groups {
            let Some(take) = g.takes.get(k) else { continue };
            let (x0, x1) = (f.x(g.origin), f.x(g.origin + g.length));
            let top = r.min.y + 2.0;
            let bottom = r.max.y - 2.0;
            let dim = if f.audible { 0.32 } else { 0.15 };
            painter.rect_filled(
                Rect::from_min_max(egui::pos2(x0, top), egui::pos2(x1.max(x0 + 1.0), bottom)),
                CornerRadius::ZERO,
                f.color.gamma_multiply(dim),
            );
            for c in g.ranges.iter().filter(|c| c.take == take.id) {
                painter.rect_filled(
                    Rect::from_min_max(egui::pos2(f.x(c.from), top), egui::pos2(f.x(c.to), bottom)),
                    CornerRadius::ZERO,
                    f.color.gamma_multiply(if f.audible { 1.0 } else { 0.4 }),
                );
            }
        }
    }
}

/// Draws clips.
pub trait ClipPainter {
    /// A track's take lanes: take `k` of each group in `rows[k]` (N7b comping).
    fn paint_takes(
        &mut self,
        painter: &Painter,
        groups: &[ripple_song::takes::TakeGroup],
        rows: &[Rect],
        frame: TakeFrame,
    ) {
        paint_plain_takes(painter, groups, rows, frame);
    }
    /// Once a frame, before any clip: the mirror's song and its version (which moves with every
    /// change replayed on it), for a painter that keeps what it read of the clips.
    fn begin(&mut self, _ctx: &egui::Context, _song: &Song, _version: u64) {}
    fn paint(&mut self, painter: &Painter, clip: &ClipView<'_>, frame: &ClipFrame<'_>);
    /// A recording just made (48 kHz, its audio as recorded): its waveform from now on,
    /// without reading the song's files again.
    fn add_recording(&mut self, _media: &str, _left: &[f32], _right: &[f32]) {}
    /// Waits until the overviews asked for so far are made (or `timeout` passes), so no
    /// background thread asks for a repaint after it: tests and the snapshot harness, whose
    /// `run` stops at the first frame that asks for none. True if settled.
    fn settle(&mut self, _timeout: std::time::Duration) -> bool {
        true
    }
}

/// The plain painter: a block in the track's colour, a header band with the name.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlainClips;

impl ClipPainter for PlainClips {
    fn paint(&mut self, painter: &Painter, clip: &ClipView<'_>, frame: &ClipFrame<'_>) {
        let r = paint_block(painter, clip, frame);
        if clip.selected {
            let whole = Rect::from_min_max(egui::pos2(r.min.x, frame.rect.min.y + 2.0), r.max);
            painter.rect_stroke(
                whole,
                CornerRadius::same(2),
                Stroke::new(2.0, t::TEXT),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// The header band's height (timeline.js: names sit in the top 18 points).
pub const HEADER_H: f32 = 18.0;

/// The plain block (for other painters to draw on): its body under the header band.
pub fn paint_block(painter: &Painter, clip: &ClipView<'_>, frame: &ClipFrame<'_>) -> Rect {
    let r = frame.rect.shrink2(egui::vec2(0.0, 2.0));
    let r = Rect::from_min_max(r.min, r.max.max(r.min + egui::vec2(2.0, 0.0)));
    let alpha = if clip.muted { 0.35 } else { 1.0 } * if clip.folded { 0.6 } else { 1.0 };
    let head = Rect::from_min_max(
        r.min,
        egui::pos2(r.max.x, (r.min.y + HEADER_H).min(r.max.y)),
    );
    let body = Rect::from_min_max(egui::pos2(r.min.x, head.max.y), r.max);
    painter.rect_filled(
        r,
        CornerRadius::same(2),
        clip.color.gamma_multiply(0.3 * alpha),
    );
    painter.rect_filled(
        head,
        CornerRadius::same(2),
        clip.color.gamma_multiply(alpha),
    );
    painter.rect_stroke(
        r,
        CornerRadius::same(2),
        Stroke::new(1.0, clip.color.gamma_multiply(0.8 * alpha)),
        egui::StrokeKind::Inside,
    );
    let shown = r.intersect(frame.clip);
    if shown.width() >= 24.0 && head.height() >= 10.0 {
        let x = shown.min.x.max(r.min.x) + 6.0;
        let text = Rect::from_min_max(
            egui::pos2(shown.min.x, head.min.y),
            egui::pos2(shown.max.x - 4.0, head.max.y),
        );
        painter.with_clip_rect(text.intersect(frame.clip)).text(
            egui::pos2(x, head.center().y),
            Align2::LEFT_CENTER,
            clip.name,
            t::small(),
            t::CLIP_NAME,
        );
    }
    body
}

/// Where a clip's saved form is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    /// `song.items()[i]`.
    Item(usize),
    /// `room.midi[i]`.
    Midi(usize),
}

/// One clip in the index.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub kind: ClipKind,
    pub lane: usize,
    pub at: f64,
    pub len: f64,
    pub offset: f64,
    pub name: String,
    pub src: Src,
    /// Audio: its fades and its crossfade with the clip it meets (s), and the length of the
    /// audio it can show (an end trimmed out no further). MIDI: none, and no end.
    pub fade_in: f64,
    pub fade_out: f64,
    pub xfade: f64,
    pub length: f64,
}

impl Entry {
    pub fn end(&self) -> f64 {
        self.at + self.len
    }
    pub fn is_midi(&self) -> bool {
        self.kind == ClipKind::Midi
    }
}

/// The clips lane by lane, each lane's in time order, and its longest (to find those that reach
/// into a window from before it).
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub lanes: Vec<Vec<Entry>>,
    longest: Vec<f64>,
    /// The latest a clip ends (s).
    pub end: f64,
}

impl Index {
    /// The clips of a song: its recordings on the time scale (ripple-song's clip_of, as
    /// lite.js clipsOf: in the room, not binned) and its MIDI clips (`room.midi`, read with
    /// lite.js normMidi's rules for where they sit).
    pub fn of(song: &Song) -> Index {
        let mut ix = Index::default();
        let room = song.room();
        let room_id = song.room_id();
        if let Some(room_obj) = room.as_obj() {
            for (i, item) in song.items().iter().enumerate() {
                if item.get("room") != Some(&room_id) || truthy(item.get("binned")) {
                    continue;
                }
                let Some(c) = clip_of(item, room_obj) else {
                    continue;
                };
                // lite.js clipOf: the item's text, else its take's name, else "Recording".
                let take_name = item
                    .get("takes")
                    .and_then(Value::as_arr)
                    .and_then(|ts| ts.iter().find(|t| t.get("id") == Some(&c.take)))
                    .and_then(|t| t.get("name"));
                let name: String = [item.get("text"), take_name]
                    .into_iter()
                    .flatten()
                    .find(|v| truthy(Some(v)))
                    .map_or("Recording".into(), str_of)
                    .chars()
                    .take(80)
                    .collect();
                ix.add(Entry {
                    id: str_of(&c.id),
                    kind: ClipKind::Audio,
                    lane: c.lane as usize,
                    at: c.at,
                    len: c.len,
                    offset: c.offset,
                    name,
                    src: Src::Item(i),
                    fade_in: c.fade_in,
                    fade_out: c.fade_out,
                    xfade: item
                        .get("xfade")
                        .and_then(Value::as_f64)
                        .filter(|x| x.is_finite() && *x > 0.0)
                        .unwrap_or(0.0),
                    length: c.length,
                });
            }
        }
        if let Some(Value::Arr(midi)) = room.get("midi") {
            for (i, c) in midi.iter().enumerate() {
                let id = str_of(c.get("id").unwrap_or(&Value::Null));
                if id.is_empty() {
                    continue;
                }
                let num = |k: &str, d: f64| {
                    c.get(k)
                        .and_then(Value::as_f64)
                        .filter(|x| x.is_finite())
                        .unwrap_or(d)
                };
                ix.add(Entry {
                    id,
                    kind: ClipKind::Midi,
                    lane: num("lane", 0.0).round().clamp(0.0, 511.0) as usize,
                    at: num("at", 0.0).max(0.0),
                    len: num("len", 2.0).max(0.05),
                    offset: num("offset", 0.0).max(0.0),
                    name: match c.get("name") {
                        Some(Value::Str(n)) => n.chars().take(60).collect(),
                        _ => "MIDI".into(),
                    },
                    src: Src::Midi(i),
                    fade_in: 0.0,
                    fade_out: 0.0,
                    xfade: 0.0,
                    length: f64::INFINITY,
                });
            }
        }
        for l in &mut ix.lanes {
            l.sort_by(|a, b| a.at.total_cmp(&b.at));
        }
        ix
    }

    fn add(&mut self, e: Entry) {
        if self.lanes.len() <= e.lane {
            self.lanes.resize_with(e.lane + 1, Vec::new);
            self.longest.resize(e.lane + 1, 0.0);
        }
        self.end = self.end.max(e.at + e.len);
        self.longest[e.lane] = self.longest[e.lane].max(e.len);
        self.lanes[e.lane].push(e);
    }

    /// A lane's clips that overlap `t0..t1`.
    pub fn in_window(&self, lane: usize, t0: f64, t1: f64) -> impl Iterator<Item = &Entry> {
        let list = self.lanes.get(lane).map_or(&[][..], |v| &v[..]);
        let from = t0 - self.longest.get(lane).copied().unwrap_or(0.0);
        let a = list.partition_point(|e| e.at < from);
        list[a..]
            .iter()
            .take_while(move |e| e.at < t1)
            .filter(move |e| e.at + e.len > t0)
    }

    /// Clip `id` on `lane`, by a look along the lane.
    pub fn find(&self, lane: usize, id: &str) -> Option<&Entry> {
        self.lanes.get(lane)?.iter().find(|e| e.id == id)
    }

    /// Clip `id` anywhere.
    pub fn by_id(&self, id: &str) -> Option<&Entry> {
        self.lanes.iter().flatten().find(|e| e.id == id)
    }

    /// Every clip, lane by lane.
    pub fn all(&self) -> impl Iterator<Item = &Entry> {
        self.lanes.iter().flatten()
    }

    /// How many clips (tests).
    pub fn count(&self) -> usize {
        self.lanes.iter().map(Vec::len).sum()
    }
}

/// The saved form of an entry.
pub fn source(song: &Song, src: Src) -> &Value {
    static NULL: Value = Value::Null;
    match src {
        Src::Item(i) => song.items().get(i).unwrap_or(&NULL),
        Src::Midi(i) => match song.room().get("midi") {
            Some(Value::Arr(a)) => a.get(i).unwrap_or(&NULL),
            _ => &NULL,
        },
    }
}

fn truthy(v: Option<&Value>) -> bool {
    ripple_song::js::truthy(v)
}

fn str_of(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_json(),
    }
}

/// Whether an op can move, add or take away a clip: the room's MIDI clips and tempo (a warped
/// recording's length follows it), the items.
pub fn touches_clips(op: &Op) -> bool {
    let room_key = |path: &[Seg], key: &str| {
        let first = match path.first() {
            Some(Seg::Key(k)) => k.as_str(),
            Some(Seg::Idx(_)) => return true,
            None => key,
        };
        matches!(first, "midi" | "tempo")
    };
    match op {
        Op::Put {
            root, path, key, ..
        }
        | Op::Del { root, path, key }
        | Op::PutAt {
            root, path, key, ..
        } => match root {
            Root::Room => room_key(path, key),
            Root::Item(_) => true,
            _ => false,
        },
        Op::ArrSet { root, path, .. }
        | Op::ArrIns { root, path, .. }
        | Op::ArrDel { root, path, .. } => match root {
            Root::Room => room_key(path, ""),
            Root::Item(_) => true,
            _ => false,
        },
        Op::SetRoot { root, .. } => matches!(root, Root::Room | Root::Item(_)),
        Op::ListIns { list, .. } | Op::ListDel { list, .. } => *list == List::Items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    #[test]
    fn indexes_midi_clips_by_lane_and_time() {
        let mut song = Song::new_song("Clips", 1.0, 7);
        for (lane, at, len) in [(2, 8.0, 2.0), (2, 0.0, 30.0), (2, 4.0, 1.0), (0, 1.0, 1.0)] {
            song.apply(
                &parse(&format!(
                    r#"{{"cmd":"addMidiClip","lane":{lane},"at":{at},"len":{len},"name":"C{at}"}}"#
                ))
                .unwrap(),
            )
            .unwrap();
        }
        let ix = Index::of(&song);
        assert_eq!(ix.count(), 4);
        let ats: Vec<f64> = ix.lanes[2].iter().map(|e| e.at).collect();
        assert_eq!(ats, vec![0.0, 4.0, 8.0]);
        // The long clip from 0 reaches into 20..25; the others don't.
        let seen: Vec<&str> = ix
            .in_window(2, 20.0, 25.0)
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(seen, vec!["C0"]);
        assert_eq!(ix.in_window(2, 4.5, 8.5).count(), 3);
        assert_eq!(ix.in_window(7, 0.0, 99.0).count(), 0);
        assert!((ix.end - 30.0).abs() < 1e-6);
        let e = &ix.lanes[0][0];
        assert_eq!(e.kind, ClipKind::Midi);
        assert_eq!(source(&song, e.src).get("name"), Some(&Value::from("C1")));
    }
}
