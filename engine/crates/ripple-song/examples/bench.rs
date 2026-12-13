//! cargo run --release -p ripple-song --example bench: what song edits cost.

use std::time::Instant;

use ripple_song::json::parse;
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn time(name: &str, n: usize, f: impl FnOnce()) {
    let t = Instant::now();
    f();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{name:<44} {ms:>9.2} ms  {:>8.2} µs each",
        ms * 1000.0 / n as f64
    );
}

fn main() {
    let mut s = Song::new_song("Bench", NOW, 1);
    let clips: Vec<_> = (0..12_000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"addClip","lane":{},"at":{},"media":"m-{}","seconds":2,"now":{}}}"#,
                i % 64,
                (i / 64) * 2,
                i % 32,
                NOW + i as f64
            ))
            .unwrap()
        })
        .collect();
    time("add 12,000 audio clips, one step each", 12_000, || {
        for c in &clips {
            s.apply(c).unwrap();
        }
    });
    let ids: Vec<String> = s
        .items()
        .iter()
        .map(|i| i.get("id").unwrap().as_str().unwrap().to_string())
        .collect();
    let moves: Vec<_> = ids
        .iter()
        .take(12_000)
        .map(|id| {
            parse(&format!(
                r#"{{"cmd":"moveClip","id":"{id}","at":5,"lane":3}}"#
            ))
            .unwrap()
        })
        .collect();
    time("move 12,000 clips, one step each", 12_000, || {
        for c in &moves {
            s.apply(c).unwrap();
        }
    });
    time("undo 200 steps", 200, || {
        for _ in 0..200 {
            s.undo();
        }
    });
    time("redo 200 steps", 200, || {
        for _ in 0..200 {
            s.redo();
        }
    });
    let mut m = Song::new_song("Bench", NOW, 1);
    let midi: Vec<_> = (0..12_000).map(|i| parse(&format!(r#"{{"cmd":"addMidiClip","lane":{},"at":{},"len":2,"notes":[{{"p":60,"t":0,"d":1}},{{"p":64,"t":1,"d":1}}],"now":{}}}"#, i % 64, (i / 64) * 2, NOW + i as f64)).unwrap()).collect();
    time("add 12,000 MIDI clips, one step each", 12_000, || {
        for c in &midi {
            m.apply(c).unwrap();
        }
    });
    let mut text = String::new();
    time("save the 12,000-clip song", 1, || text = s.save(NOW));
    println!("  ({} bytes)", text.len());
    time("open it", 1, || {
        Song::open(&text, NOW, 1).unwrap();
    });
    clip_edits();
}

/// The clip and time edits (src/cmd/clips.rs, time.rs; M29 songclips) in a 12,000-clip song.
fn clip_edits() {
    let mut s = Song::new_song("Bench", NOW, 1);
    for i in 0..12_000 {
        s.apply(
            &parse(&format!(
                r#"{{"cmd":"addClip","lane":{},"at":{},"media":"m-{}","seconds":2,"now":{}}}"#,
                i % 64,
                (i / 64) * 2,
                i % 32,
                NOW + i as f64
            ))
            .unwrap(),
        )
        .unwrap();
    }
    for i in 0..2_000 {
        s.apply(&parse(&format!(r#"{{"cmd":"addMidiClip","lane":{},"at":{},"len":2,"notes":[{{"p":60,"t":0,"d":1}}]}}"#, 64 + i % 32, (i / 32) * 2)).unwrap()).unwrap();
    }
    let ids: Vec<(String, f64)> = s
        .items()
        .iter()
        .map(|i| {
            (
                i.get("id").unwrap().as_str().unwrap().to_string(),
                i.get("at").unwrap().as_f64().unwrap(),
            )
        })
        .collect();
    let cmds = |f: &dyn Fn(&str, f64) -> String| -> Vec<_> {
        ids.iter()
            .step_by(6)
            .take(2_000)
            .map(|(id, at)| parse(&f(id, *at)).unwrap())
            .collect()
    };
    let run = |s: &mut Song, name: &str, list: &[ripple_song::Value]| {
        time(name, list.len(), || {
            for c in list {
                s.apply(c).unwrap();
            }
        });
    };
    run(
        &mut s,
        "split 2,000 audio clips (12,000), one step each",
        &cmds(&|id, at| format!(r#"{{"cmd":"splitClip","id":"{id}","t":{}}}"#, at + 1.0)),
    );
    run(
        &mut s,
        "copy 2,000 audio clips",
        &cmds(&|id, at| format!(r#"{{"cmd":"copyClip","id":"{id}","at":{}}}"#, at + 7.0)),
    );
    run(
        &mut s,
        "resize 2,000 audio clips",
        &cmds(&|id, at| {
            format!(
                r#"{{"cmd":"resizeClip","id":"{id}","edge":"start","t":{}}}"#,
                at + 0.25
            )
        }),
    );
    run(
        &mut s,
        "2,000 warp markers",
        &cmds(&|id, _| format!(r#"{{"cmd":"addWarpMarker","id":"{id}","s":0.5}}"#)),
    );
    let msplit: Vec<_> = s
        .room()
        .get("midi")
        .unwrap()
        .as_arr()
        .unwrap()
        .iter()
        .map(|c| {
            parse(&format!(
                r#"{{"cmd":"splitClip","id":"{}","t":{}}}"#,
                c.get("id").unwrap().as_str().unwrap(),
                c.get("at").unwrap().as_f64().unwrap() + 1.0
            ))
            .unwrap()
        })
        .collect();
    run(&mut s, "split 2,000 MIDI clips", &msplit);
    let one = |c: &str| vec![parse(c).unwrap()];
    run(
        &mut s,
        "Insert Time across all (16,000 clips)",
        &one(r#"{"cmd":"editTime","kind":"insert","a":10,"b":12}"#),
    );
    run(
        &mut s,
        "Duplicate Time across all",
        &one(r#"{"cmd":"editTime","kind":"duplicate","a":20,"b":24}"#),
    );
    run(
        &mut s,
        "Delete Time across all",
        &one(r#"{"cmd":"editTime","kind":"delete","a":30,"b":34}"#),
    );
    time("undo 200 of them", 200, || {
        for _ in 0..200 {
            s.undo();
        }
    });
}
