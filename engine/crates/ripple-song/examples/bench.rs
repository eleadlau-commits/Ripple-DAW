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
    groove_rows();
}

/// The groove pool (cmd/groove.rs): a 64-note clip played under an extracted groove (what the
/// page asks for each grooved clip it shows), 1,000 times; extract and commit as steps.
fn groove_rows() {
    use ripple_song::cmd::groove::query;
    let mut s = Song::new_song("Grooves", NOW, 1);
    let notes: Vec<String> = (0..64)
        .map(|i| {
            format!(
                r#"{{"p":{},"t":{},"d":0.2,"v":{}}}"#,
                36 + i % 12,
                f64::from(i) * 0.25 + 0.01 * f64::from(i % 3),
                60 + i % 60
            )
        })
        .collect();
    let clip = s
        .apply(
            &parse(&format!(
                r#"{{"cmd":"addMidiClip","lane":0,"at":0,"len":8,"notes":[{}]}}"#,
                notes.join(",")
            ))
            .unwrap(),
        )
        .unwrap();
    let id = clip.get("id").unwrap().as_str().unwrap().to_string();
    let mut gid = String::new();
    time("extract a groove from a 64-note clip", 1, || {
        let g = s
            .apply(&parse(&format!(r#"{{"cmd":"extractGroove","id":"{id}"}}"#)).unwrap())
            .unwrap();
        gid = g.get("id").unwrap().as_str().unwrap().to_string();
    });
    let pool = s.room().get("groove").unwrap().to_json();
    let q = parse(&format!(
        r#"{{"q":"notes","groove":"{gid}","pool":{pool},"b0":0,"notes":[{}]}}"#,
        notes.join(",")
    ))
    .unwrap();
    time("play 64 notes under it, 1,000 clips", 1_000, || {
        for _ in 0..1_000 {
            query(&q).unwrap();
        }
    });
    s.apply(
        &parse(&format!(
            r#"{{"cmd":"setClipGroove","id":"{id}","groove":"{gid}"}}"#
        ))
        .unwrap(),
    )
    .unwrap();
    time("commit it", 1, || {
        s.apply(&parse(&format!(r#"{{"cmd":"commitGroove","id":"{id}"}}"#)).unwrap())
            .unwrap();
    });
}
