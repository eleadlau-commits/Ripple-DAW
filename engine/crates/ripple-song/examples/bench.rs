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
    // M29 W1: Track Delay on a 500-track song (every track named, as songs have them).
    let mut d = Song::new_song("Bench", NOW, 1);
    let named = (0..500)
        .map(|l| format!(r#"{{"lane":{l},"name":"Track {l}","gain":0.8}}"#))
        .collect::<Vec<_>>()
        .join(",");
    d.apply(
        &parse(&format!(
            r#"{{"cmd":"updateRoom","changes":{{"tracks":[{named}]}}}}"#
        ))
        .unwrap(),
    )
    .unwrap();
    let delays: Vec<_> = (0..5_000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"setTrackDelay","lane":{},"ms":{}}}"#,
                (i * 37) % 500,
                (i % 41) as f64 - 20.0
            ))
            .unwrap()
        })
        .collect();
    time(
        "set 5,000 Track Delays (500 tracks), a step each",
        5_000,
        || {
            for c in &delays {
                d.apply(c).unwrap();
            }
        },
    );
    let mut text = String::new();
    time("save the 12,000-clip song", 1, || text = s.save(NOW));
    println!("  ({} bytes)", text.len());
    time("open it", 1, || {
        Song::open(&text, NOW, 1).unwrap();
    });
}
