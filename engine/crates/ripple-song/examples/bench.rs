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
    devices();
}

// Device chains (src/devices, M29), with the small registry (the page's asks the page's
// normalisers, so its own costs more): 64 tracks of 8 devices, a rack on each.
fn devices() {
    ripple_song::devices::set_registry(std::rc::Rc::new(
        ripple_song::devices::simple::Simple::default(),
    ));
    let mut d = Song::new_song("Bench", NOW, 1);
    let cmds = |f: &dyn Fn(usize) -> String, n: usize| -> Vec<_> {
        (0..n).map(|i| parse(&f(i)).unwrap()).collect()
    };
    const KINDS: [&str; 4] = ["saturator", "reverb", "eq", "comp"];
    let inserts = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"insertDevice","lane":{},"kind":"{}"}}"#,
                i % 64,
                KINDS[(i / 64) % 4]
            )
        },
        64 * 6,
    );
    time(
        "insert 384 devices on 64 tracks, one step each",
        inserts.len(),
        || {
            for c in &inserts {
                d.apply(c).unwrap();
            }
        },
    );
    let racks = cmds(
        &|i| format!(r#"{{"cmd":"insertDevice","lane":{i},"kind":"rack"}}"#),
        64,
    );
    let fill = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"insertDevice","lane":{i},"kind":"reverb","into":{{"rack":"rack","chain":0}}}}"#
            )
        },
        64,
    );
    for c in racks.iter().chain(&fill) {
        d.apply(c).unwrap();
    }
    let sets = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"setDevice","lane":{},"id":"saturator","changes":{{"drive":{}}}}}"#,
                i % 64,
                i % 30
            )
        },
        2_000,
    );
    time(
        "set a device 2,000 times (knob drags' ends)",
        sets.len(),
        || {
            for c in &sets {
                d.apply(c).unwrap();
            }
        },
    );
    let maps = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"mapMacro","lane":{},"rack":"rack","macro":{},"device":"reverb-2","field":"size"}}"#,
                i % 64,
                i / 64
            )
        },
        512,
    );
    time("map 512 macros", maps.len(), || {
        for c in &maps {
            d.apply(c).unwrap();
        }
    });
    let moves = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"placeDevice","lane":{},"id":"eq","index":{}}}"#,
                i % 64,
                i % 7
            )
        },
        1_000,
    );
    time("move a device 1,000 times", moves.len(), || {
        for c in &moves {
            d.apply(c).unwrap();
        }
    });
    let deletes = cmds(
        &|i| format!(r#"{{"cmd":"deleteDevice","lane":{i},"id":"rack"}}"#),
        64,
    );
    time("delete 64 racks", deletes.len(), || {
        for c in &deletes {
            d.apply(c).unwrap();
        }
    });
    time("undo 200 device steps", 200, || {
        for _ in 0..200 {
            d.undo();
        }
    });
}
