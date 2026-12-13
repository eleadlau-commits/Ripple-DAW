//! Bulk edits are fast: 12,000 clips added one at a time, each its own undo step, well under a
//! second (release; CI runs this in release too). Today's app takes about 9 minutes for it.

use std::time::Instant;

use ripple_song::json::{Obj, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn clip(i: usize) -> Value {
    let mut c = Obj::new();
    c.insert("cmd", "addClip");
    c.insert("lane", (i % 64) as f64);
    c.insert("at", ((i / 64) * 2) as f64);
    c.insert("media", format!("m-{}", i % 32));
    c.insert("mime", "audio/wav");
    c.insert("seconds", 2.0);
    c.insert("takeName", "Take 1");
    c.insert("text", "Clip");
    c.insert("now", NOW + i as f64);
    Value::Obj(c)
}

/// The bound: well under a second in release; a debug build (cargo test --workspace) is
/// several times slower and only has to finish.
const LIMIT_MS: f64 = if cfg!(debug_assertions) {
    20_000.0
} else {
    1_000.0
};

#[test]
fn twelve_thousand_clips_one_at_a_time() {
    let mut s = Song::new_song("Many clips", NOW, 1);
    // A group track among them: a clip aimed at it goes to its first track.
    s.apply(&ripple_song::json::parse(r#"{"cmd":"set","target":"room","path":["tracks"],"value":[{"lane":40,"group":true},{"lane":41,"output":40}]}"#).unwrap()).unwrap();
    let t = Instant::now();
    for i in 0..12_000 {
        s.apply(&clip(i)).unwrap();
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    for _ in 0..200 {
        s.undo().unwrap();
    }
    let undo_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "12,000 clips one at a time: {ms:.1} ms ({:.2} µs each); 200 undos {undo_ms:.2} ms",
        ms * 1000.0 / 12_000.0
    );
    assert_eq!(s.items().len(), 12_000 - 200);
    assert!(
        s.items()
            .iter()
            .all(|i| i.get("lane") != Some(&Value::Num(40.0))),
        "nothing on the group"
    );
    assert!(ms < LIMIT_MS, "12,000 clips took {ms:.0} ms");
}
