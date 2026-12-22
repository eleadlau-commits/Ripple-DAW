//! The clips as the painters draw them, read from the song (the mirror's copy) through
//! ripple-song's own rules: recordings on the time scale through `cmd::clips::clip_of` (lite.js
//! clipOf: trims, warp maps, fades), MIDI clips through `lite::norm_midi_keep` and the tempo
//! map (lite.js midiView), loop recordings' take lanes (lite.js takeGroupsOf) and crossfades
//! (arrange.js crossfaded). Made once per change of the song ([`SongClips::of`]), indexed by
//! lane and start so a frame only looks at the clips it shows.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use ripple_song::cmd::clips::{active_take, clip_of};
use ripple_song::js::truthy;
use ripple_song::lite::{norm_midi_keep, saved_tracks};
use ripple_song::tempo::TempoMap;
use ripple_song::{Obj, Song, Value};

/// A recording on the time scale. Times are seconds; `offset`, `len` and `length` are those of
/// the audio it plays (through its warp map, `map`: [rendered seconds, recording seconds]).
#[derive(Clone, Debug, PartialEq)]
pub struct AudioClip {
    pub id: String,
    pub lane: usize,
    pub at: f64,
    pub len: f64,
    pub offset: f64,
    pub length: f64,
    /// The recording (the active take's media) and its own length (s).
    pub media: String,
    pub raw: f64,
    pub map: Vec<[f64; 2]>,
    /// Linear gain (0..4; 1 unity).
    pub gain: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    pub name: String,
    /// Plays a reversed copy of its recording (reverseAudio).
    pub reversed: bool,
    pub warp_on: bool,
    /// Warp markers: rendered seconds from the recording's start (`offset`'s scale).
    pub markers: Vec<f64>,
    /// Its crossfade with the clip it meets (s), 0 none.
    pub xfade: f64,
    /// A loop recording's comp segment (its take group).
    pub take_group: Option<String>,
    /// A hash of what its waveform depends on (not where it is): the mesh cache's key.
    pub wave_key: u64,
}

impl AudioClip {
    /// The recording's second at `o` rendered seconds (lite.js clipSource).
    #[inline]
    pub fn source(&self, o: f64) -> f64 {
        lerp_map(&self.map, o, 0, 1)
    }
    pub fn end(&self) -> f64 {
        self.at + self.len
    }
}

/// lite.js lerpMap: along a piecewise-straight map, straight on past its ends.
pub fn lerp_map(pts: &[[f64; 2]], x: f64, from: usize, to: usize) -> f64 {
    if pts.len() < 2 {
        return x;
    }
    let (mut i, mut hi) = (0usize, pts.len() - 2);
    while i < hi {
        let m = (i + hi + 1) >> 1;
        if pts[m][from] <= x {
            i = m;
        } else {
            hi = m - 1;
        }
    }
    let (a, b) = (pts[i], pts[i + 1]);
    let d = b[from] - a[from];
    if d == 0.0 {
        return a[to];
    }
    a[to] + ((x - a[from]) * (b[to] - a[to])) / d
}

/// A note as the preview draws it: seconds from the clip's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteView {
    pub p: u8,
    pub t: f32,
    pub d: f32,
    pub v: f32,
}

/// A MIDI clip (room.midi).
#[derive(Clone, Debug, PartialEq)]
pub struct MidiClip {
    pub id: String,
    pub lane: usize,
    pub at: f64,
    pub len: f64,
    pub name: String,
    pub notes: Vec<NoteView>,
    /// Its lowest and highest pitch, and the pitches it uses (low to high: drum rows).
    pub lo: u8,
    pub hi: u8,
    pub pitches: Vec<u8>,
}

impl MidiClip {
    pub fn end(&self) -> f64 {
        self.at + self.len
    }
}

/// A crossfade on a lane: `from..to` seconds (arrange.js crossfaded, what the page shades).
#[derive(Clone, Debug, PartialEq)]
pub struct Crossfade {
    pub lane: usize,
    pub from: f64,
    pub to: f64,
    /// The clip fading in.
    pub id: String,
}

/// One take of a loop recording.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeView {
    pub id: String,
    pub media: String,
    pub name: String,
}

/// Which take plays where in the main lane (s).
#[derive(Clone, Debug, PartialEq)]
pub struct CompRange {
    pub from: f64,
    pub to: f64,
    pub take: String,
}

/// A loop recording's take lanes (lite.js takeGroupsOf).
#[derive(Clone, Debug, PartialEq)]
pub struct TakeGroup {
    pub id: String,
    pub lane: usize,
    pub origin: f64,
    pub length: f64,
    /// Every take's audio is read through the group's first segment's map.
    pub map: Vec<[f64; 2]>,
    pub takes: Vec<TakeView>,
    pub ranges: Vec<CompRange>,
}

/// A clip on a lane: which list, and where in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClipIx {
    Audio(usize),
    Midi(usize),
}

/// A lane's clips by start, and its longest (so a search by time knows how far back to look).
#[derive(Clone, Debug, Default)]
struct LaneIndex {
    /// (start, end, clip), by start.
    clips: Vec<(f64, f64, ClipIx)>,
    longest: f64,
}

/// Every clip of the song, as the painters read them.
#[derive(Clone, Debug, Default)]
pub struct SongClips {
    pub audio: Vec<AudioClip>,
    pub midi: Vec<MidiClip>,
    pub crossfades: Vec<Crossfade>,
    pub takes: Vec<TakeGroup>,
    /// Lanes whose track plays a Drum Rack: their MIDI clips preview by pad.
    pub drum_lanes: Vec<usize>,
    lanes: Vec<LaneIndex>,
    xf_lanes: HashMap<usize, Vec<usize>>,
}

impl SongClips {
    /// Reads the song's clips.
    pub fn of(song: &Song) -> SongClips {
        let empty = Obj::new();
        let room = song.room().as_obj().unwrap_or(&empty);
        let mut audio = Vec::new();
        let mut take_items: Vec<(String, usize)> = Vec::new();
        for item in song.items() {
            if truthy(item.get("binned")) {
                continue;
            }
            let Some(c) = clip_of(item, room) else {
                continue;
            };
            let take = active_take(item);
            let media = take
                .and_then(|t| t.get("media"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let name = item
                .get("text")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| take.and_then(|t| t.get("name")).and_then(Value::as_str))
                .unwrap_or("Recording");
            let num = |k: &str, d: f64| item.get(k).and_then(Value::as_f64).unwrap_or(d);
            let take_group = item
                .get("takeGroup")
                .filter(|g| truthy(Some(g)))
                .map(|g| match g {
                    Value::Str(s) => s.clone(),
                    v => v.to_json(),
                });
            let markers = c
                .warp
                .markers
                .iter()
                .filter(|m| m.0 > 0.0 && m.0 < c.raw)
                .map(|m| c.offset_of(m.0))
                .collect();
            let gain = num("gain", 1.0).clamp(0.0, 4.0) as f32;
            let mut a = AudioClip {
                id: id_of(&c.id),
                lane: c.lane as usize,
                at: c.at,
                len: c.len,
                offset: c.offset,
                length: c.length,
                media,
                raw: c.raw,
                map: c.map.clone(),
                gain,
                fade_in: c.fade_in,
                fade_out: c.fade_out,
                name: name.chars().take(80).collect(),
                reversed: truthy(item.get("reversed")),
                warp_on: c.warp.on,
                markers,
                xfade: num("xfade", 0.0).clamp(0.0, 60.0),
                take_group: take_group.clone(),
                wave_key: 0,
            };
            a.wave_key = wave_key(&a);
            if let Some(g) = take_group {
                take_items.push((g, audio.len()));
            }
            audio.push(a);
        }
        let tm = TempoMap::of_room(room);
        let midi: Vec<MidiClip> = match room.get("midi") {
            Some(Value::Arr(a)) => a
                .iter()
                .filter(|c| truthy(c.get("id")))
                .map(|c| midi_view(&norm_midi_keep(c), &tm))
                .collect(),
            _ => Vec::new(),
        };
        let takes = take_groups(song, &audio, &take_items);
        let crossfades = crossfades(&audio);
        let drum_lanes = drum_lanes(song.room());
        SongClips::from_parts(audio, midi, crossfades, takes, drum_lanes)
    }

    /// Clips made directly (tests, the bench, the demo board).
    pub fn from_parts(
        audio: Vec<AudioClip>,
        midi: Vec<MidiClip>,
        crossfades: Vec<Crossfade>,
        takes: Vec<TakeGroup>,
        drum_lanes: Vec<usize>,
    ) -> SongClips {
        let n = audio
            .iter()
            .map(|c| c.lane + 1)
            .chain(midi.iter().map(|c| c.lane + 1))
            .max()
            .unwrap_or(0);
        let mut lanes = vec![LaneIndex::default(); n];
        for (i, c) in audio.iter().enumerate() {
            lanes[c.lane].clips.push((c.at, c.end(), ClipIx::Audio(i)));
        }
        for (i, c) in midi.iter().enumerate() {
            lanes[c.lane].clips.push((c.at, c.end(), ClipIx::Midi(i)));
        }
        for l in &mut lanes {
            l.clips.sort_by(|a, b| a.0.total_cmp(&b.0));
            l.longest = l.clips.iter().map(|c| c.1 - c.0).fold(0.0, f64::max);
        }
        let mut xf_lanes: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, x) in crossfades.iter().enumerate() {
            xf_lanes.entry(x.lane).or_default().push(i);
        }
        SongClips {
            audio,
            midi,
            crossfades,
            takes,
            drum_lanes,
            lanes,
            xf_lanes,
        }
    }

    /// How many clips in all.
    pub fn len(&self) -> usize {
        self.audio.len() + self.midi.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Lane `lane`'s clips that reach into `t0..t1` (seconds), by start: a binary search, then
    /// only those (a lane of thousands costs what it shows).
    pub fn visible(&self, lane: usize, t0: f64, t1: f64) -> impl Iterator<Item = ClipIx> + '_ {
        let l = self.lanes.get(lane);
        let (list, from) = match l {
            Some(l) => {
                let from = l.clips.partition_point(|c| c.0 < t0 - l.longest);
                (&l.clips[..], from)
            }
            None => (&[][..], 0),
        };
        list[from..]
            .iter()
            .take_while(move |c| c.0 <= t1)
            .filter(move |c| c.1 >= t0)
            .map(|c| c.2)
    }

    /// Clip `id` on `lane`, starting at `at` (s): a search by start, as [`SongClips::visible`].
    pub fn find(&self, lane: usize, at: f64, id: &str) -> Option<ClipIx> {
        self.visible(lane, at, at).find(|&c| self.id(c) == id)
    }

    /// Clip `id` on `lane`, wherever it starts (a look along the lane).
    pub fn find_on_lane(&self, lane: usize, id: &str) -> Option<ClipIx> {
        self.lanes
            .get(lane)?
            .clips
            .iter()
            .map(|c| c.2)
            .find(|&c| self.id(c) == id)
    }

    /// The clip under time `t` on `lane` (the last drawn, so the one on top), if any.
    pub fn at(&self, lane: usize, t: f64) -> Option<ClipIx> {
        self.visible(lane, t, t).last()
    }

    /// Lane `lane`'s crossfades.
    pub fn crossfades_of(&self, lane: usize) -> impl Iterator<Item = &Crossfade> + '_ {
        self.xf_lanes
            .get(&lane)
            .into_iter()
            .flatten()
            .map(|&i| &self.crossfades[i])
    }

    /// Lane `lane`'s take groups.
    pub fn takes_of(&self, lane: usize) -> impl Iterator<Item = &TakeGroup> + '_ {
        self.takes.iter().filter(move |g| g.lane == lane)
    }

    /// The id of a clip.
    pub fn id(&self, c: ClipIx) -> &str {
        match c {
            ClipIx::Audio(i) => &self.audio[i].id,
            ClipIx::Midi(i) => &self.midi[i].id,
        }
    }

    pub fn is_drum_lane(&self, lane: usize) -> bool {
        self.drum_lanes.contains(&lane)
    }
}

fn id_of(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        v => v.to_json(),
    }
}

/// What an audio clip's waveform depends on, hashed.
pub fn wave_key(c: &AudioClip) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    c.media.hash(&mut h);
    c.offset.to_bits().hash(&mut h);
    c.len.to_bits().hash(&mut h);
    c.gain.to_bits().hash(&mut h);
    for p in &c.map {
        p[0].to_bits().hash(&mut h);
        p[1].to_bits().hash(&mut h);
    }
    h.finish()
}

/// lite.js midiView's notes (no groove: the preview shows the notes as written), seconds from
/// the clip's start, those starting inside it, cut at its end.
fn midi_view(c: &Obj, tm: &TempoMap) -> MidiClip {
    let n = |o: &Obj, k: &str, d: f64| o.get(k).and_then(Value::as_f64).unwrap_or(d);
    let at = n(c, "at", 0.0);
    let len = n(c, "len", 2.0);
    let offset = n(c, "offset", 0.0);
    let b0 = tm.beat_at(at) - offset;
    let mut notes = Vec::new();
    if let Some(Value::Arr(ns)) = c.get("notes") {
        for v in ns {
            let Some(o) = v.as_obj() else { continue };
            let (nt, nd) = (n(o, "t", 0.0), n(o, "d", 0.25));
            if nt < offset {
                continue;
            }
            let t = tm.time_at(b0 + nt) - at;
            if t >= len {
                continue;
            }
            let d = tm.time_at(b0 + nt + nd) - at - t;
            notes.push(NoteView {
                p: n(o, "p", 60.0).clamp(0.0, 127.0) as u8,
                t: t.max(0.0) as f32,
                d: d.min(len - t).max(0.0) as f32,
                v: (n(o, "v", 100.0) / 127.0).clamp(0.0, 1.0) as f32,
            });
        }
    }
    midi_clip(
        c.get("id").map(id_of).unwrap_or_default(),
        n(c, "lane", 0.0).max(0.0) as usize,
        at,
        len,
        c.get("name")
            .and_then(Value::as_str)
            .unwrap_or("MIDI")
            .to_string(),
        notes,
    )
}

/// A MIDI clip from its notes (its pitch range worked out).
pub fn midi_clip(
    id: String,
    lane: usize,
    at: f64,
    len: f64,
    name: String,
    notes: Vec<NoteView>,
) -> MidiClip {
    let mut used = [false; 128];
    for n in &notes {
        used[n.p as usize] = true;
    }
    let pitches: Vec<u8> = (0..128u8).filter(|&p| used[p as usize]).collect();
    MidiClip {
        id,
        lane,
        at,
        len,
        name,
        lo: pitches.first().copied().unwrap_or(60),
        hi: pitches.last().copied().unwrap_or(60),
        pitches,
        notes,
    }
}

/// The lanes whose track plays a Drum Rack (drumpads.js drumRackOf: an instrument track
/// without a plug-in in the instrument's place whose top instrument is a Drum Rack). Without
/// the device registry the top instrument is the first rack or Drum Rack in its chain, or a
/// device of a known instrument kind.
fn drum_lanes(room: &Value) -> Vec<usize> {
    let reg = ripple_song::devices::registry().ok();
    let is_inst = |k: &str| match &reg {
        Some(r) => r.schema().is_instrument(k),
        None => matches!(k, "drumRack" | "instrumentRack"),
    };
    let mut out: Vec<usize> = saved_tracks(room)
        .into_iter()
        .filter(|(_, t)| {
            if !truthy(t.get("instrument")) {
                return false;
            }
            let plug_inst = t.get("plugins").and_then(Value::as_arr).is_some_and(|ps| {
                ps.iter()
                    .any(|p| p.get("slot").and_then(Value::as_f64) == Some(-1.0))
            });
            if plug_inst {
                return false;
            }
            t.get("devices").and_then(Value::as_arr).and_then(|ds| {
                ds.iter()
                    .map(|d| d.get("kind").and_then(Value::as_str).unwrap_or(""))
                    .find(|k| is_inst(k) && *k != "drumSampler")
            }) == Some("drumRack")
        })
        .map(|(l, _)| l)
        .collect();
    out.sort_unstable();
    out
}

/// arrange.js crossfadeNeighbours, then the regions crossfaded shades: for each clip with an
/// `xfade` that a clip on its track meets, the span both fade over.
pub fn crossfades(clips: &[AudioClip]) -> Vec<Crossfade> {
    if !clips.iter().any(|c| c.xfade > 0.0) {
        return Vec::new();
    }
    let mut lanes: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, c) in clips.iter().enumerate() {
        lanes.entry(c.lane).or_default().push(i);
    }
    let mut neighbour: HashMap<usize, usize> = HashMap::new();
    for list in lanes.values_mut() {
        if list.len() < 2 {
            continue;
        }
        list.sort_by(|&x, &y| clips[x].at.total_cmp(&clips[y].at).then(x.cmp(&y)));
        let mut best: Option<usize> = None;
        let mut k = 0;
        for &j in list.iter() {
            let c = &clips[j];
            while k < list.len() && clips[list[k]].at < c.at - 0.0005 {
                let i = list[k];
                k += 1;
                let e = clips[i].end();
                let better = match best {
                    None => true,
                    Some(b) => e > clips[b].end() || (e == clips[b].end() && i < b),
                };
                if better {
                    best = Some(i);
                }
            }
            if let Some(b) = best {
                if clips[b].end() >= c.at - 0.0005 {
                    neighbour.insert(j, b);
                }
            }
        }
    }
    let mut out = Vec::new();
    for (j, b) in clips.iter().enumerate() {
        let Some(&ai) = neighbour.get(&j) else {
            continue;
        };
        if b.xfade <= 0.0 {
            continue;
        }
        let a = &clips[ai];
        let p = b.at;
        let half = b.xfade / 2.0;
        let before = half.min(b.offset);
        let after = if a.end() > p {
            half
        } else {
            half.min(a.length - (a.offset + a.len))
        };
        let (s, e) = (p - before, p + after.max(0.0));
        if e > s + 0.0005 {
            out.push(Crossfade {
                lane: b.lane,
                from: s,
                to: e,
                id: b.id.clone(),
            });
        }
    }
    out
}

/// lite.js takeGroupsOf: each loop recording's takes, and which plays where (two segments that
/// overlap hand over at the middle of the overlap).
fn take_groups(song: &Song, audio: &[AudioClip], items: &[(String, usize)]) -> Vec<TakeGroup> {
    let mut order: Vec<&str> = Vec::new();
    for (g, _) in items {
        if !order.contains(&g.as_str()) {
            order.push(g);
        }
    }
    let item_of = |id: &str| {
        song.items()
            .iter()
            .find(|i| i.get("id").and_then(Value::as_str) == Some(id))
    };
    let mut out = Vec::new();
    for g in order {
        let members: Vec<usize> = items.iter().filter(|x| x.0 == g).map(|x| x.1).collect();
        let r = members
            .iter()
            .copied()
            .find(|&i| audio[i].id == g)
            .unwrap_or(members[0]);
        let rc = &audio[r];
        let origin = rc.at - rc.offset;
        let mut segs: Vec<&AudioClip> = members
            .iter()
            .map(|&i| &audio[i])
            .filter(|c| c.lane == rc.lane && (c.at - c.offset - origin).abs() < 1e-4)
            .collect();
        segs.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.len.total_cmp(&b.len)));
        let take_of = |c: &AudioClip| {
            item_of(&c.id)
                .and_then(active_take)
                .and_then(|t| t.get("id"))
                .map(id_of)
                .unwrap_or_default()
        };
        let ranges = segs
            .iter()
            .enumerate()
            .map(|(i, sg)| {
                let end = sg.end();
                let from = match i.checked_sub(1).map(|p| segs[p]) {
                    Some(p) if p.end() > sg.at + 1e-6 => (sg.at + p.end()) / 2.0,
                    _ => sg.at,
                };
                let to = match segs.get(i + 1) {
                    Some(n) if n.at < end - 1e-6 => (n.at + end) / 2.0,
                    _ => end,
                };
                CompRange {
                    from,
                    to,
                    take: take_of(sg),
                }
            })
            .collect();
        let takes = item_of(&rc.id)
            .and_then(|i| i.get("takes"))
            .and_then(Value::as_arr)
            .map(|ts| {
                ts.iter()
                    .map(|t| TakeView {
                        id: t.get("id").map(id_of).unwrap_or_default(),
                        media: t
                            .get("media")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        name: t
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("Take")
                            .to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(TakeGroup {
            id: g.to_string(),
            lane: rc.lane,
            origin,
            length: rc.length,
            map: rc.map.clone(),
            takes,
            ranges,
        });
    }
    out.sort_by(|a, b| a.lane.cmp(&b.lane).then(a.origin.total_cmp(&b.origin)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn audio(id: &str, lane: usize, at: f64, len: f64) -> AudioClip {
        AudioClip {
            id: id.into(),
            lane,
            at,
            len,
            offset: 1.0,
            length: 10.0,
            media: "m".into(),
            raw: 10.0,
            map: vec![[0.0, 0.0], [10.0, 10.0]],
            gain: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            name: id.into(),
            reversed: false,
            warp_on: false,
            markers: vec![],
            xfade: 0.0,
            take_group: None,
            wave_key: 0,
        }
    }

    #[test]
    fn finds_only_the_clips_in_view() {
        let mut list = Vec::new();
        for i in 0..1000 {
            list.push(audio(&format!("c{i}"), 3, i as f64 * 2.0, 1.5));
        }
        list.push(audio("long", 3, 0.0, 500.0));
        let s = SongClips::from_parts(list, vec![], vec![], vec![], vec![]);
        let ids: Vec<&str> = s.visible(3, 100.2, 104.0).map(|c| s.id(c)).collect();
        assert_eq!(ids, vec!["long", "c50", "c51", "c52"]);
        assert_eq!(s.visible(2, 0.0, 1e9).count(), 0);
        assert_eq!(s.visible(99, 0.0, 1e9).count(), 0);
        assert_eq!(s.at(3, 2.5).map(|c| s.id(c)), Some("c1"));
        assert_eq!(s.at(3, 1.9).map(|c| s.id(c)), Some("long"));
    }

    #[test]
    fn crossfades_span_both_sides_of_the_edit() {
        let a = audio("a", 0, 0.0, 4.0);
        let mut b = audio("b", 0, 4.0, 4.0);
        b.xfade = 0.5;
        let mut c = audio("c", 1, 4.0, 4.0);
        c.xfade = 0.5; // nothing meets it
        let x = crossfades(&[a, b, c]);
        assert_eq!(x.len(), 1);
        assert_eq!((x[0].lane, x[0].id.as_str()), (0, "b"));
        assert!((x[0].from - 3.75).abs() < 1e-9 && (x[0].to - 4.25).abs() < 1e-9);
    }

    #[test]
    fn maps_through_warp() {
        let pts = [[0.0, 0.0], [2.0, 1.0], [4.0, 3.0]];
        assert_eq!(lerp_map(&pts, 1.0, 0, 1), 0.5);
        assert_eq!(lerp_map(&pts, 3.0, 0, 1), 2.0);
        assert_eq!(lerp_map(&pts, 6.0, 0, 1), 5.0);
        assert_eq!(lerp_map(&pts, 2.0, 1, 0), 3.0);
    }

    #[test]
    fn reads_the_demo_songs_clips() {
        let song = crate::open::open_text(crate::open::DEMO).unwrap();
        let s = SongClips::of(&song);
        assert!(!s.is_empty(), "the demo song has clips");
        for c in &s.audio {
            assert!(c.len >= 0.0 && !c.media.is_empty());
        }
        for c in &s.midi {
            assert!(c.notes.iter().all(|n| (n.t as f64) < c.len));
        }
    }

    #[test]
    fn reads_midi_through_the_tempo_map_and_finds_drum_racks() {
        let mut song = Song::new_song("T", 1.0, 3);
        let cmd = |s: &str| parse(s).unwrap();
        song.apply(&cmd(
            r#"{"cmd":"addMidiClip","lane":1,"at":0,"len":4,"name":"Beat","notes":[{"p":36,"t":0,"d":1,"v":127},{"p":38,"t":1,"d":0.5,"v":64},{"p":40,"t":99,"d":1,"v":10}]}"#,
        ))
        .unwrap();
        song.apply(&cmd(
            r#"{"cmd":"set","target":"room","path":["tracks"],"value":[{"lane":1,"instrument":true,"devices":[{"id":"eq","kind":"eq"},{"id":"d","kind":"drumRack","chains":[]}]}]}"#,
        ))
        .unwrap();
        let s = SongClips::of(&song);
        assert_eq!(s.midi.len(), 1);
        let m = &s.midi[0];
        assert_eq!((m.name.as_str(), m.lane), ("Beat", 1));
        // 120 bpm: a beat is half a second; the note past the clip's end is left out.
        assert_eq!(m.notes.len(), 2);
        assert!((m.notes[1].t - 0.5).abs() < 1e-6 && (m.notes[1].d - 0.25).abs() < 1e-6);
        assert_eq!(m.pitches, vec![36, 38]);
        assert!(s.is_drum_lane(1) && !s.is_drum_lane(0));
    }
}
