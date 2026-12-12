//! A simulated grid controller through the desktop app's own MIDI input path
//! ([`MidiInputs::feed`], what the WinMM callback calls): Push 2's User port plays a C major
//! scale on its bottom row of pads, as the page's note grid in key lays it out (the
//! `surfacepads` table, ripple-native `surface.rs`). The pads sound as the scale's notes on the
//! track the page named (not as their own pad notes, which the page maps as taken), and the page
//! is told each press (for its lights) and each note played (to record it).
//!
//! The rest of the surface (stepping a pattern into a clip, an encoder moving a parameter, the
//! LED messages) is the page's: `app/web/lite/surface-sim.test.mjs` drives it with the same
//! simulated controller.

use ripple_engine::SAMPLE_RATE;
use ripple_native::audio::Shared;
use ripple_native::midi::MidiInputs;
use ripple_native::sim::{self, Loopback, MidiPort, Options, Timed};
use ripple_native::surface::PADS_SUFFIX;
use ripple_native::{config, Backend, Msg};
use serde_json::json;
use std::sync::{Arc, Mutex};

fn msg(v: serde_json::Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

type Notes = Arc<Mutex<Vec<(String, u8, u8)>>>;

/// The frequency of a sine in `v`: rising zero crossings (interpolated) over the time between
/// the first and the last.
fn pitch_of(v: &[f32]) -> f64 {
    let mut ups = Vec::new();
    for i in 1..v.len() {
        let (a, b) = (v[i - 1] as f64, v[i] as f64);
        if a < 0.0 && b >= 0.0 {
            ups.push(i as f64 - 1.0 + a / (a - b));
        }
    }
    if ups.len() < 2 {
        return 0.0;
    }
    (ups.len() - 1) as f64 * SAMPLE_RATE as f64 / (ups[ups.len() - 1] - ups[0])
}

/// Equal temperament from A4 (69) = 440 Hz.
fn freq(p: u8) -> f64 {
    440.0 * 2f64.powf((p as f64 - 69.0) / 12.0)
}

#[test]
fn push_pads_play_a_scale_from_the_pages_table() {
    let _one = sim::exclusive();
    let (mut b, engine) = Backend::new(config(512));
    let synth = json!({ "osc1": "sine", "osc2": "sine", "semis": 0, "cents": 0, "mix": 0, "sub": 0,
        "cutoff": 18000, "resonance": 0, "filterEnv": 0, "velocityFilter": 0,
        "amp": { "attack": 0, "decay": 1, "sustain": 1, "release": 0.02 },
        "filter": { "attack": 0, "decay": 1, "sustain": 1, "release": 1 }, "gain": 0 });
    // The page: track 0 is the instrument the pads play (armed; the keyboard's targets empty, so
    // only the pads' table sends there),
    // the pads are taken (mapped) so they don't play as themselves, and the in-key table.
    let output = "MIDIOUT2 (Ableton Push 2)";
    let input = "MIDIIN2 (Ableton Push 2)";
    let scale = [48u8, 50, 52, 53, 55, 57, 59, 60];
    let pads: Vec<[u8; 2]> = (0..64u8)
        .map(|i| {
            let (row, col) = (i / 8, i % 8);
            let step = col as usize + 3 * row as usize;
            let p = 48 + 12 * (step / 7) as u8 + [0, 2, 4, 5, 7, 9, 11][step % 7];
            [36 + i, p]
        })
        .collect();
    let taken: Vec<_> = (36..100)
        .map(|n| json!({ "type": "note", "channel": -1, "number": n, "device": input }))
        .collect();
    for m in [
        json!({ "type": "instrument", "track": 0, "synth": synth }),
        json!({ "type": "arm", "track": 0, "on": true }),
        json!({ "type": "miditargets", "tracks": [] }),
        json!({ "type": "midimapped", "ccs": [], "notes": [], "maps": taken }),
        json!({ "type": "surfacepads", "device": output, "pads": pads, "tracks": [0] }),
    ] {
        b.handle(msg(m));
    }
    let shared = Arc::new(Shared::default());
    let notes: Notes = Default::default();
    let n = notes.clone();
    let midi = MidiInputs::new(
        b.live_input().expect("the live input"),
        b.midi_targets(),
        b.midi_mapped(),
        shared.clone(),
        Box::new(move |device, _, pitch, velocity, _| {
            n.lock()
                .unwrap()
                .push((device.to_string(), pitch, velocity))
        }),
        Box::new(|_, _, _, _, _| {}),
    );
    midi.set_pads(b.surface_pads());
    let o = Options {
        in_channels: 0,
        capture: SAMPLE_RATE as usize * 4,
        ..Options::at(128)
    };
    let dev = Loopback::start_with(engine, o, vec![], shared.clone());
    dev.run_until(SAMPLE_RATE as u64 / 10, || b.collect());

    // The bottom row, left to right: 200 ms a pad, 300 ms apart; then a pad outside the table
    // (an encoder's touch note, 0) which plays nothing.
    let port = MidiPort::open(input);
    let mut script = Vec::new();
    for k in 0..8u64 {
        let at = k * 300_000;
        script.push(Timed::new(at, &[0x90, 36 + k as u8, 100]));
        script.push(Timed::new(at + 200_000, &[0x80, 36 + k as u8, 0]));
    }
    script.push(Timed::new(2_500_000, &[0x90, 0, 127]));
    script.push(Timed::new(2_550_000, &[0x90, 0, 0]));
    let start = dev.frames();
    port.play(&midi, &script);
    dev.run_until(start + SAMPLE_RATE as u64 * 3, || b.collect());
    let (_e, cap, _) = dev.stop();

    // The page heard each press and each note played, named as the pads'.
    let heard = notes.lock().unwrap().clone();
    let presses: Vec<u8> = heard
        .iter()
        .filter(|n| n.0 == input && n.2 > 0)
        .map(|n| n.1)
        .collect();
    let played: Vec<u8> = heard
        .iter()
        .filter(|n| n.0 == format!("{input}{PADS_SUFFIX}") && n.2 > 0)
        .map(|n| n.1)
        .collect();
    assert_eq!(
        presses,
        vec![36, 37, 38, 39, 40, 41, 42, 43, 0],
        "{heard:?}"
    );
    assert_eq!(played, scale.to_vec(), "{heard:?}");
    let offs = heard
        .iter()
        .filter(|n| n.0.ends_with(PADS_SUFFIX) && n.2 == 0)
        .count();
    assert_eq!(offs, 8, "each pad's release ends its note");

    // And sound as the scale: each pad's note is its own scale note, not the pad's own pitch
    // nor a semitone either side; and each ends with its pad (silence before the next).
    let out = &cap.output[0];
    let sr = SAMPLE_RATE as usize;
    let mut from = 0;
    let mut last_end = 0;
    for (k, &p) in scale.iter().enumerate() {
        let on = sim::onset(out, from, 0.01).unwrap_or_else(|| panic!("pad {} sounds", 36 + k));
        if k > 0 {
            assert!(on > last_end, "the note before ended");
        }
        let seg = &out[on + sr / 50..on + sr * 17 / 100];
        let got = pitch_of(seg);
        let cents = 1200.0 * (got / freq(p)).log2();
        println!(
            "pad {}: {got:.2} Hz, {cents:+.1} cents from {p} ({:.2} Hz; the pad itself is {:.2} Hz)",
            36 + k,
            freq(p),
            freq(36 + k as u8)
        );
        // Within a fifth of a semitone (its neighbours are 100 cents away).
        assert!(cents.abs() < 20.0, "pad {} plays {p}: {got} Hz", 36 + k);
        // Its release (200 ms on, 20 ms of release) leaves silence before the next pad.
        let quiet = on + sr * 24 / 100;
        assert!(
            out[quiet..quiet + sr / 50].iter().all(|x| x.abs() < 1e-3),
            "pad {}'s note ends with it",
            36 + k
        );
        last_end = quiet;
        from = quiet;
    }
    // Nothing after the last: a note outside the table plays nothing.
    assert!(
        sim::onset(out, from, 0.01).is_none(),
        "a note outside the table plays nothing"
    );
}

/// Push 2's display from the page: a frame packed as runs (as `push-display.js` packs it) goes
/// through the `pushdisplay` message and comes out in the manual's format: 160 lines of 2,048
/// bytes, each pixel 16 bits little endian (red low, blue high), XORed with E7 F3 E7 FF; an
/// empty message lets the display go dark. Without a Push 2 here, nothing is written.
#[test]
fn push_display_frames_come_out_in_the_manuals_format() {
    use ripple_native::push_display::{pixel, FRAME_BYTES, HEIGHT, LINE_BYTES, WIDTH, XOR};
    let (mut b, _engine) = Backend::new(config(512));
    // The top line red, the rest black: two runs.
    let mut runs = Vec::new();
    for (n, p) in [(WIDTH as u16, pixel(255, 0, 0)), (0xffff, 0), (0xffff, 0)] {
        runs.extend_from_slice(&n.to_le_bytes());
        runs.extend_from_slice(&p.to_le_bytes());
    }
    let rest = (WIDTH * HEIGHT - WIDTH - 2 * 0xffff) as u16;
    runs.extend_from_slice(&rest.to_le_bytes());
    runs.extend_from_slice(&0u16.to_le_bytes());
    b.handle(msg(
        json!({ "type": "pushdisplay", "data": ripple_native::ara::base64(&runs) }),
    ));
    let f = b.push_display.current().expect("a frame");
    assert_eq!(f.len(), FRAME_BYTES);
    assert_eq!(FRAME_BYTES, 160 * 2048);
    // Red is 0x001F: 1F 00 on the wire before the XOR.
    assert_eq!(&f[0..4], &[0x1f ^ XOR[0], XOR[1], 0x1f ^ XOR[2], XOR[3]]);
    assert_eq!(
        &f[1918..1920],
        &[0x1f ^ XOR[2], XOR[3]],
        "the last pixel of the top line"
    );
    assert!(
        f[1920..LINE_BYTES].chunks(4).all(|c| c == XOR),
        "the filler"
    );
    assert!(
        f[LINE_BYTES..].chunks(4).all(|c| c == XOR),
        "black lines are the pattern itself"
    );
    // Not one frame: the last stays.
    b.handle(msg(
        json!({ "type": "pushdisplay", "data": ripple_native::ara::base64(&runs[..8]) }),
    ));
    assert!(b.push_display.current().is_some());
    b.handle(msg(json!({ "type": "pushdisplay", "data": "" })));
    assert!(b.push_display.current().is_none(), "dark");
    assert!(!b.push_display.open());
}
