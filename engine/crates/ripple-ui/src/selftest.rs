//! `ripple-workspace-native --selftest-isolation <folder> [--out report.json]` (N7f, referee
//! blocker 2's CI half): crash isolation run end to end through this exe, with no window and no
//! audio interface. The plug-in found in `<folder>` (CI: `ripple-testplug`, laid out as a
//! `.vst3` bundle) is loaded into a sandbox, which is this exe started again with `--plughost`;
//! a Pd patch (the engine's gain patch) is isolated, which is this exe with `--pdhost`. Each
//! must make the sound it makes in the app (a 0.5 signal at half gain) within a time limit, so
//! the check never hangs. The report says what each step saw; any step failing fails the run.

use std::path::Path;
use std::time::{Duration, Instant};

use ripple_engine::kinds::pd_effect;
use ripple_native::{config, Backend, Msg};
use serde_json::{json, Value};

/// How long each step may take to sound (a cold sandbox start on a CI runner included).
const LIMIT: Duration = Duration::from_secs(30);
const BLOCK: usize = 256;

fn msg(v: Value) -> Result<Msg, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// Plays blocks until `ok` holds for the left channel (and the status), within [`LIMIT`].
/// The last sample seen, and whether it held.
fn until(
    engine: &mut ripple_engine::Engine,
    b: &mut Backend,
    mut ok: impl FnMut(f32, &Value) -> bool,
) -> (f32, bool) {
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let end = Instant::now() + LIMIT;
    let mut x = 0.0;
    while Instant::now() < end {
        engine.process(&mut l, &mut r);
        b.collect();
        x = l[200];
        let s = b.status();
        if ok(x, &s) {
            return (x, true);
        }
    }
    (x, false)
}

/// A clip of a steady 0.5 on track 0, playing: the dry level the checks compare with.
fn playing_tone() -> Result<(Backend, ripple_engine::Engine), String> {
    let (mut b, engine) = Backend::new(config(BLOCK));
    let len = 48_000 * 120;
    let id = b.add_sample(vec![0.5; len], vec![0.5; len]);
    b.handle(msg(
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": len, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
    )?);
    b.handle(msg(json!({ "type": "play" }))?);
    Ok((b, engine))
}

/// The level a 0.5 signal comes out at through the centred pan, at half gain.
fn wet() -> f32 {
    0.25 * 0.5f32.sqrt()
}

/// The sandboxed plug-in: loaded (sandboxed, by default), its gain at half, heard.
fn plugin_step(folder: &Path) -> Value {
    let started = Instant::now();
    let found = ripple_native::ripple_vst3::find(&[folder.to_path_buf()]);
    let Some(path) = found.first().and_then(|p| p.to_str()).map(String::from) else {
        return json!({ "ok": false, "error": format!("no VST3 plug-in in {}", folder.display()) });
    };
    let run = || -> Result<Value, String> {
        let (mut b, mut engine) = playing_tone()?;
        let loaded = b
            .handle(msg(
                json!({ "type": "plugin", "track": 0, "slot": 0, "path": path }),
            )?)
            .unwrap_or(Value::Null);
        if loaded["sandboxed"] != true {
            return Ok(json!({ "ok": false, "error": "not sandboxed", "loaded": loaded }));
        }
        b.handle(msg(
            json!({ "type": "param", "track": 0, "slot": 0, "id": 0, "value": 0.5 }),
        )?);
        let (x, heard) = until(&mut engine, &mut b, |x, _| (x - wet()).abs() < 1e-4);
        let crashed = b.status()["crashed"].clone();
        Ok(json!({
            "ok": heard && crashed == json!([]),
            "plugin": path,
            "sandboxed": true,
            "level": x,
            "expected": wet(),
            "crashed": crashed,
        }))
    };
    let mut v = run().unwrap_or_else(|e| json!({ "ok": false, "error": e }));
    v["ms"] = json!(started.elapsed().as_millis() as u64);
    v
}

/// The isolated Pd patch: the engine's gain patch at half gain, moved into its own process
/// ("Isolate patches"), heard there.
fn pd_step() -> Value {
    let started = Instant::now();
    let run = || -> Result<Value, String> {
        let (mut b, mut engine) = playing_tone()?;
        let text = pd_effect::GAIN_PATCH;
        let hash = ripple_pd::patch::hash(text);
        let mut floats = vec![0.0f32; pd_effect::FLOATS];
        floats[0] = 1.0;
        floats[1..5].copy_from_slice(&ripple_pd::patch::hash_floats(hash));
        floats[5] = 0.25; // gain 0.5
        b.handle(msg(json!({ "type": "pdpatch", "text": text }))?);
        b.handle(msg(
            json!({ "type": "devices", "track": 0, "units": [{ "slot": 0, "code": pd_effect::CODE, "on": true, "floats": floats }], "order": [0] }),
        )?);
        let on = b
            .handle(msg(json!({ "type": "pdisolate", "on": true }))?)
            .unwrap_or(Value::Null);
        if on["failed"] != json!([]) {
            return Ok(json!({ "ok": false, "error": "not isolated", "answer": on }));
        }
        let (local, remote) = ripple_pd::remote::counts();
        let mut n = 0;
        let (x, heard) = until(&mut engine, &mut b, |x, _| {
            n += 1;
            n > 4 && (x - wet()).abs() < 1e-4
        });
        let crashed = b.status()["pdCrashed"].clone();
        Ok(json!({
            "ok": heard && remote == 1 && local == 0 && crashed == json!([]),
            "isolated": remote,
            "inApp": local,
            "level": x,
            "expected": wet(),
            "crashed": crashed,
        }))
    };
    let mut v = run().unwrap_or_else(|e| json!({ "ok": false, "error": e }));
    v["ms"] = json!(started.elapsed().as_millis() as u64);
    v
}

/// Runs both steps; the report (JSON), and whether both passed.
pub fn isolation(folder: &Path) -> (String, bool) {
    let plugin = plugin_step(folder);
    let pd = pd_step();
    let ok = plugin["ok"] == true && pd["ok"] == true;
    let report = json!({
        "ok": ok,
        "exe": std::env::current_exe().ok().map(|p| p.display().to_string()),
        "plugin": plugin,
        "pd": pd,
    });
    (
        serde_json::to_string_pretty(&report).unwrap_or_default(),
        ok,
    )
}
