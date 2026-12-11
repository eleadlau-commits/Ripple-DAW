//! How long an export's master pass takes natively, streamed over a kept render:
//! `cargo run --release -p ripple-native --example masterpass [minutes]`.

use ripple_native::export::Rendered;
use ripple_native::Msg;
use serde_json::json;
use std::time::Instant;

fn main() {
    let minutes: f64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(4.0);
    let n = (minutes * 60.0 * 48_000.0) as usize;
    let mut bytes = Vec::with_capacity(4 + 8 * n);
    bytes.extend_from_slice(&(n as u32).to_le_bytes());
    let mut seed = 1u32;
    for i in 0..2 * n {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let x = 0.2 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
            + 0.3 * ((i % n) as f32 * 0.01).sin();
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    let mut r = Rendered::from_bytes(bytes).expect("the layout");
    let chain = |drive: f32| -> Vec<Msg> {
        [
            json!({ "type": "masterfx", "eq": { "on": true, "mid": 1 }, "comp": { "on": true, "threshold": -12, "ratio": 2, "attack": 10, "release": 200, "knee": 6, "makeup": 0 }, "limiter": { "on": true, "gain": drive, "ceiling": -1, "release": 100 } }),
            json!({ "type": "master", "gain": 1 }),
        ]
        .into_iter()
        .map(|v| serde_json::from_value(v).unwrap())
        .collect()
    };
    let t = Instant::now();
    r.measure();
    println!("measure only: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    let mut best = f64::MAX;
    for k in 0..3 {
        let t = Instant::now();
        let m = r.master_pass(chain(3.0 + k as f32), false);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        best = best.min(ms);
        println!(
            "pass {k}: {ms:.0} ms ({:.1} LUFS, {:.2} dBTP)",
            m.lufs,
            20.0 * m.true_peak.log10()
        );
    }
    let t = Instant::now();
    r.master_pass(chain(4.0), true);
    println!("kept pass: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    println!(
        "{minutes} min, best measuring pass: {best:.0} ms; render held: {} MB",
        (4 + 8 * n) / 1_000_000
    );
}
