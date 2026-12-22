//! The mixer's frame gate (CI, release; `tests/mixer_bench.rs`): a 200-track song (groups,
//! sends on every track, the returns) with the mixer open and every meter moving each frame, the
//! strips scrolled from the first to the last and back while the song plays, through the
//! frame bench's harness (`bench::run_headless_with`) and under its limits.

use std::time::Instant;

use ripple_song::json::Value;
use ripple_song::{Obj, Song};

use crate::app::Workspace;
use crate::bench::{self, Report};
use crate::bridge::{Meters, NullBridge};

/// The strips of the gate.
pub const STRIPS: usize = 200;

fn cmd(fields: &[(&str, Value)]) -> Value {
    let mut o = Obj::new();
    for (k, v) in fields {
        o.insert(*k, v.clone());
    }
    Value::Obj(o)
}

/// The gate's song: 200 tracks sending to A and B, a group every 20 holding the next 4.
pub fn song() -> Song {
    ripple_bridge::registry::install();
    let mut s = Song::new_song("Mixer bench", 1.0, 7);
    // Every track saved (named, sending to A and B), then the groups.
    let mut cmds: Vec<Value> = (0..STRIPS)
        .map(|l| {
            cmd(&[
                ("cmd", "setTrack".into()),
                ("lane", Value::Num(l as f64)),
                (
                    "changes",
                    cmd(&[
                        ("name", Value::from(format!("Strip {}", l + 1))),
                        ("sends", Value::Arr(vec![Value::Num(0.3), Value::Num(0.1)])),
                    ]),
                ),
            ])
        })
        .collect();
    // Groups from the end up, so the lanes below stay as they were.
    for g in (0..STRIPS - 5).step_by(20).rev() {
        cmds.push(cmd(&[
            ("cmd", "groupTracks".into()),
            (
                "lanes",
                Value::Arr((g..g + 4).map(|l| Value::Num(l as f64)).collect()),
            ),
        ]));
    }
    let mut b = Obj::new();
    b.insert("cmd", "batch");
    b.insert("cmds", Value::Arr(cmds));
    s.apply(&Value::Obj(b)).expect("the tracks");
    s.clear_history();
    s
}

/// The Workspace on the gate's song, the mixer open, the null engine's meters moving.
pub fn workspace() -> Workspace {
    let song = song();
    let lanes = ripple_song::lite::track_count(&song);
    let mut bridge = NullBridge::default();
    bridge.wobble = true;
    bridge.levels = Meters {
        tracks: vec![0.8; lanes],
        returns: vec![0.6; 8],
        master: [0.9, 0.9],
        ..Meters::default()
    };
    let mut ws = Workspace::new(song, Box::new(bridge));
    ws.run("mixer");
    ws
}

/// Where the strips are scrolled at `step`: from the first to past the last and back, twice.
pub fn scroll_at(step: usize) -> f32 {
    let t = step as f32 / bench::STEPS_PER_SECOND;
    let full = STRIPS as f32 * (super::view::STRIP_W + crate::tokens::STRIP_GAP);
    (1.0 - (std::f32::consts::PI * t / 6.0).cos()) / 2.0 * full
}

/// The gate: `frames` steps of the script (rendered when `render`).
pub fn run(render: bool, frames: usize) -> Result<Report, String> {
    let t0 = Instant::now();
    let ws = workspace();
    bench::run_headless_with(ws, t0, render, frames, &mut |ws, step| {
        ws.mixer.scroll_to = Some(scroll_at(step));
        if !ws.bridge().transport().playing {
            ws.run("play");
        }
    })
}
