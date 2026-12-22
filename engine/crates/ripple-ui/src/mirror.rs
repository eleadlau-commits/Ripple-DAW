//! The UI's copy of the song: a mirror that only the op log writes (docs/song.md, "The API a
//! native client uses"). The song itself ([`crate::host::SongHost`]) runs the commands and
//! keeps undo; after each call its ops are replayed here, and the views read only this copy.
//!
//! The track list is read from the mirror through ripple-song's own rules (`lite.rs` `Lanes`:
//! how many tracks, groups, what a folded group hides; `tracks.rs`: names and colours as the
//! page reads them), and read again only when an op touched what it shows.

use egui::Color32;
use ripple_song::lite::{saved_tracks, Lanes, TRACK_COLORS};
use ripple_song::song::{List, Op, Root, Seg};
use ripple_song::tracks::track_field;
use ripple_song::{Error, Song, Value};

use crate::tokens;

/// One row of the track list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackRow {
    pub lane: usize,
    pub name: String,
    pub color: Color32,
    pub group: bool,
    pub folded: bool,
    pub frozen: bool,
    pub mute: bool,
    pub solo: bool,
    /// How many groups it is inside.
    pub depth: usize,
    /// Inside a folded group: not shown.
    pub hidden: bool,
    /// The fader (linear gain 0..4) and pan (-1..1) as set (without automation).
    pub gain: f64,
    pub pan: f64,
    /// Live's monitor switch: "in", "auto" or "off".
    pub monitor: String,
    /// The interface input it records (0-based channel, stereo pair), or None when it hears
    /// another track, a return, the master or Link Audio (ripple-song `interface_input`).
    pub input: Option<(u16, bool)>,
    /// An instrument track (MIDI in: no audio input).
    pub instrument: bool,
    /// Switched off (Deactivate, Ctrl+Alt+0): no sound, no cost.
    pub inactive: bool,
    /// Skipped by the engine: switched off, or inside a group switched off or frozen
    /// (ripple-song `frozen::resting_lanes`): drawn dimmed.
    pub resting: bool,
    /// The frozen group it is inside (its recording plays for it), if any.
    pub in_frozen: Option<usize>,
}

/// The mirror.
pub struct Mirror {
    song: Song,
    rows: Vec<TrackRow>,
    rows_ok: bool,
    /// Counts the changes replayed (a view can tell it is out of date).
    pub version: u64,
}

impl Mirror {
    /// A mirror of `song` as it is now (its history and log left behind).
    pub fn of(song: &Song) -> Mirror {
        let mut copy = song.clone();
        copy.clear_history();
        copy.set_logging(false);
        Mirror {
            song: copy,
            rows: Vec::new(),
            rows_ok: false,
            version: 0,
        }
    }

    /// The song as the mirror has it (read only).
    pub fn song(&self) -> &Song {
        &self.song
    }

    /// Replays the ops the song logged, in order. An op that doesn't apply means the mirror
    /// has lost step with the song: the caller makes a new one ([`Mirror::of`]).
    pub fn replay(&mut self, ops: Vec<Op>) -> Result<(), Error> {
        if ops.is_empty() {
            return Ok(());
        }
        self.version += 1;
        for op in ops {
            if touches_tracks(&op) {
                self.rows_ok = false;
            }
            self.song.replay(op)?;
        }
        Ok(())
    }

    /// The song's tracks, lane by lane (hidden ones included, marked).
    pub fn tracks(&mut self) -> &[TrackRow] {
        if !self.rows_ok {
            self.rows = rows_of(&self.song);
            self.rows_ok = true;
        }
        &self.rows
    }

    /// The track list and the song together (the arrangement reads both in one frame).
    pub fn view(&mut self) -> (&[TrackRow], &Song) {
        self.tracks();
        (&self.rows, &self.song)
    }

    /// The song's title.
    pub fn title(&self) -> String {
        match self.song.room().get("title") {
            Some(Value::Str(t)) if !t.trim().is_empty() => t.trim().to_string(),
            _ => "Untitled".into(),
        }
    }

    /// The song's tempo at its start (bpm), as lite.js tempoOf reads it.
    pub fn bpm(&self) -> f64 {
        ripple_song::time::tempo_of(self.song.room().get("tempo"))
            .get("bpm")
            .and_then(Value::as_f64)
            .unwrap_or(120.0)
    }
}

/// Whether an op can change what the track list shows: the room's tracks, MIDI clips and
/// Session slots (which lanes are in use), or the clips (items).
fn touches_tracks(op: &Op) -> bool {
    let room_field = |path: &[Seg], key: &str| {
        let first = match path.first() {
            Some(Seg::Key(k)) => k.as_str(),
            Some(Seg::Idx(_)) => return true,
            None => key,
        };
        matches!(first, "tracks" | "midi" | "session")
    };
    match op {
        Op::Put {
            root, path, key, ..
        }
        | Op::Del { root, path, key }
        | Op::PutAt {
            root, path, key, ..
        } => match root {
            Root::Room => room_field(path, key),
            Root::Item(_) => true,
            _ => false,
        },
        Op::ArrSet { root, path, .. }
        | Op::ArrIns { root, path, .. }
        | Op::ArrDel { root, path, .. } => match root {
            Root::Room => room_field(path, ""),
            Root::Item(_) => true,
            _ => false,
        },
        Op::SetRoot { root, .. } => matches!(root, Root::Room | Root::Item(_)),
        Op::ListIns { list, .. } | Op::ListDel { list, .. } => *list == List::Items,
    }
}

fn rows_of(song: &Song) -> Vec<TrackRow> {
    let lanes = Lanes::of_song(song);
    let hidden = lanes.hidden();
    let saved = saved_tracks(song.room());
    let resting = ripple_song::frozen::resting_lanes(song.room(), &lanes, None);
    let frozen = ripple_song::frozen::frozen_lanes_of(song.room());
    (0..lanes.len())
        .map(|lane| {
            let s = saved.get(&lane).copied();
            let field = |k: &str| track_field(s, lane, k);
            let flag = |k: &str| matches!(field(k), Value::Bool(true));
            let name = match field("name") {
                Value::Str(n) => n,
                _ => format!("Track {}", lane + 1),
            };
            let color = field("color")
                .as_str()
                .and_then(tokens::parse_hex)
                .or_else(|| tokens::parse_hex(TRACK_COLORS[lane % TRACK_COLORS.len()]))
                .unwrap_or(tokens::ACCENT);
            let route = &lanes.t[lane];
            TrackRow {
                lane,
                name,
                color,
                group: route.group,
                folded: route.folded,
                frozen: frozen.contains_key(&lane),
                mute: flag("mute"),
                solo: flag("solo"),
                depth: lanes.groups_of(lane).len(),
                hidden: hidden[lane],
                gain: field("gain").as_f64().unwrap_or(1.0),
                pan: field("pan").as_f64().unwrap_or(0.0),
                monitor: field("monitor").as_str().unwrap_or("auto").to_string(),
                input: ripple_song::tracks::interface_input(s.and_then(|t| t.get("input"))),
                instrument: ripple_song::js::truthy(s.and_then(|t| t.get("instrument"))),
                inactive: matches!(field("active"), Value::Bool(false)),
                resting: resting[lane],
                in_frozen: lanes
                    .groups_of(lane)
                    .into_iter()
                    .rfind(|g| frozen.contains_key(g)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn cmd(s: &str) -> Value {
        parse(s).unwrap()
    }

    /// The song and a mirror that follows it through commands, undo and redo.
    #[test]
    fn follows_the_song_through_commands_undo_and_redo() {
        let mut song = Song::new_song("Mirror", 1.0, 7);
        song.set_logging(true);
        let mut m = Mirror::of(&song);
        assert_eq!(m.tracks().len(), 8);
        let steps = [
            r#"{"cmd":"insertTrack","lane":1,"name":"Bass"}"#,
            r#"{"cmd":"insertTrack","lane":0,"name":"Keys"}"#,
            r#"{"cmd":"groupTracks","lanes":[1,2]}"#,
            r#"{"cmd":"setTrack","lane":1,"changes":{"folded":true}}"#,
            r##"{"cmd":"setTrack","lane":4,"changes":{"mute":true,"color":"#ff0000"}}"##,
        ];
        for s in steps {
            song.apply(&cmd(s)).unwrap();
            m.replay(song.take_log()).unwrap();
            assert_eq!(m.song().room(), song.room(), "{s}");
        }
        let rows = m.tracks().to_vec();
        let g = rows.iter().find(|r| r.group).expect("a group");
        assert!(g.folded);
        assert!(rows.iter().filter(|r| r.hidden).count() >= 2);
        assert!(rows.iter().any(|r| r.name == "Bass" && r.depth == 1));
        assert!(rows[4].mute && rows[4].color == Color32::from_rgb(255, 0, 0));
        while song.undo().is_some() {
            m.replay(song.take_log()).unwrap();
        }
        assert_eq!(m.song().room(), song.room());
        assert_eq!(m.tracks().len(), 8);
        assert!(m.tracks().iter().all(|r| !r.group && !r.hidden));
        while song.redo().is_some() {
            m.replay(song.take_log()).unwrap();
        }
        assert_eq!(m.song().room(), song.room());
        assert_eq!(m.tracks(), &rows[..]);
    }

    #[test]
    fn reads_title_and_tempo() {
        let mut song = Song::new_song("  Night  ", 1.0, 7);
        song.set_logging(true);
        let mut m = Mirror::of(&song);
        assert_eq!(m.title(), "Night");
        assert_eq!(m.bpm(), 120.0);
        song.apply(&cmd(r#"{"cmd":"setTempo","changes":{"bpm":90}}"#))
            .unwrap();
        m.replay(song.take_log()).unwrap();
        assert_eq!(m.bpm(), 90.0);
    }
}
