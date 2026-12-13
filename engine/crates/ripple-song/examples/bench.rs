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
    time_family();
}

/// M29 songtime: the song's time, Session View and automation (time.rs, session.rs,
/// automation.rs) in a 500-track song with 2,000 MIDI clips.
fn time_family() {
    let mut s = Song::new_song("Bench", NOW, 1);
    let mut setup =
        vec![r#"{"cmd":"set","target":"room","path":["tracks"],"value":[]}"#.to_string()];
    for l in 0..500 {
        setup.push(format!(
            r#"{{"cmd":"insert","target":"room","path":["tracks"],"index":{l},"value":{{"lane":{l},"name":"T{l}","devices":[{{"id":"eq","kind":"eq","on":false}},{{"id":"comp","kind":"comp","on":false}}]}}}}"#
        ));
    }
    for i in 0..2000 {
        setup.push(format!(
            r#"{{"cmd":"addMidiClip","lane":{},"at":{},"len":2,"notes":[{{"p":60,"t":0,"d":1}}]}}"#,
            i % 500,
            (i / 500) * 2
        ));
    }
    for c in &setup {
        s.apply(&parse(c).unwrap()).unwrap();
    }
    let auto: Vec<_> = (0..2000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"setAutomation","lane":{},"key":"gain","points":[[0,1],[{},0.5,0.3]]}}"#,
                (i * 7) % 500,
                1 + i % 9
            ))
            .unwrap()
        })
        .collect();
    time("500 tracks: 2,000 automation edits", 2000, || {
        for c in &auto {
            s.apply(c).unwrap();
        }
    });
    let tempo: Vec<_> = (0..200)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"setTempo","changes":{{"bpm":{}}}}}"#,
                100 + i % 40
            ))
            .unwrap()
        })
        .collect();
    time("500 tracks: 200 tempo changes (keep beats)", 200, || {
        for c in &tempo {
            s.apply(c).unwrap();
        }
    });
    let loops: Vec<_> = (0..2000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"setLoop","changes":{{"start":{},"end":{},"on":true}}}}"#,
                i % 8,
                8 + i % 8
            ))
            .unwrap()
        })
        .collect();
    time("500 tracks: 2,000 loop edits", 2000, || {
        for c in &loops {
            s.apply(c).unwrap();
        }
    });
    let sc: Vec<_> = (0..1000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"newSlot","lane":{},"scene":"scene-{}","kind":"midi"}}"#,
                i % 500,
                1 + i % 8
            ))
            .unwrap()
        })
        .collect();
    time("500 tracks: 1,000 new MIDI slots", 1000, || {
        for c in &sc {
            s.apply(c).unwrap();
        }
    });
}
