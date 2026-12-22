//! The Session View's frame-time gate (tests/session_bench.rs): a 64-track song with 64
//! scenes, a MIDI clip in most slots, the grid open on its own (Ctrl+Shift+F) and 20 clips
//! launched, through the arrangement bench's script (the grid scrolled with the list; the
//! transport playing for its last 6 s, the rings and the blinking turning).

use ripple_song::json::{parse, Value};
use ripple_song::{Obj, Song};

use crate::app::Workspace;
use crate::bridge::NullBridge;

pub const TRACKS: usize = 64;
pub const SCENES: usize = 64;
/// The clips launched before the script.
pub const PLAYING: usize = 20;
pub const NOTES_PER_CLIP: usize = 16;

fn num(x: f64) -> Value {
    Value::Num(x)
}

/// Whether the bench song has a clip at (`lane`, `scene`): about three slots in four.
pub fn filled(lane: usize, scene: usize) -> bool {
    !(lane * 7 + scene * 3).is_multiple_of(4)
}

/// The bench song, as a saved file's text opens.
pub fn song() -> Song {
    let base = Song::new_song("Bench: Session 64 x 64", 1_765_000_000_000.0, 1).save(1.0);
    let mut file = match parse(&base) {
        Ok(Value::Obj(o)) => o,
        _ => unreachable!("a saved song is an object"),
    };
    let tracks: Vec<Value> = (0..TRACKS)
        .map(|lane| {
            let mut t = Obj::new();
            t.insert("lane", num(lane as f64));
            t.insert("name", format!("Track {}", lane + 1));
            t.insert("instrument", true);
            Value::Obj(t)
        })
        .collect();
    let scenes: Vec<Value> = (0..SCENES)
        .map(|i| {
            let mut s = Obj::new();
            s.insert("id", format!("scene-{i}"));
            s.insert("name", format!("Scene {}", i + 1));
            Value::Obj(s)
        })
        .collect();
    let mut slots = Obj::new();
    for lane in 0..TRACKS {
        let mut row = Obj::new();
        for scene in (0..SCENES).filter(|s| filled(lane, *s)) {
            let notes: Vec<Value> = (0..NOTES_PER_CLIP)
                .map(|n| {
                    let mut o = Obj::new();
                    o.insert("p", num(48.0 + ((lane + scene + n * 5) % 24) as f64));
                    o.insert("t", num(n as f64 * 0.5));
                    o.insert("d", num(0.25 + (n % 3) as f64 * 0.25));
                    o.insert("v", num(100.0));
                    Value::Obj(o)
                })
                .collect();
            let mut x = Obj::new();
            x.insert("kind", "midi");
            x.insert("name", format!("Clip {}.{}", lane + 1, scene + 1));
            x.insert("notes", Value::Arr(notes));
            x.insert("loop", num(4.0 * (1 + (lane + scene) % 4) as f64));
            row.insert(format!("scene-{scene}"), Value::Obj(x));
        }
        slots.insert(lane.to_string(), Value::Obj(row));
    }
    let mut session = Obj::new();
    session.insert("scenes", Value::Arr(scenes));
    session.insert("slots", Value::Obj(slots));
    if let Some(Value::Obj(room)) = file.get_mut("room") {
        room.insert("tracks", Value::Arr(tracks));
        room.insert("session", Value::Obj(session));
    }
    Song::open(&Value::Obj(file).to_json(), 1_765_000_000_000.0, 1).expect("the bench song opens")
}

/// The Workspace on the bench song with the grid open on its own and [`PLAYING`] clips
/// launched (one a track, on the first tracks, each in a different scene where it can).
pub fn workspace() -> Workspace {
    let mut ws = Workspace::new(song(), Box::new(NullBridge::default()));
    ws.with_session(|s, cx, prefs| {
        s.toggle(prefs);
        s.full = true;
        let cells: Vec<(usize, usize)> = (0..PLAYING)
            .filter_map(|lane| {
                let scene = (0..SCENES)
                    .map(|k| (lane * 3 + k) % SCENES)
                    .find(|k| filled(lane, *k))?;
                Some((lane, scene))
            })
            .collect();
        s.launch_cells(cx, &cells);
    });
    ws
}
