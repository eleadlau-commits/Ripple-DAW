//! Simulated hardware: scripted MIDI through the desktop app's own MIDI input path
//! ([`MidiInputs::feed`], what the WinMM callback calls, with each port's timestamps) while the
//! engine plays on the virtual audio interface (`ripple_native::sim`) in real time, and MIDI
//! clock out timed against that interface. What the manual checks with a USB keyboard and a
//! drum machine listened for:
//!
//! - **A keyboard while recording**: notes, pitch bend and the mod wheel, delivered up to 4 ms
//!   late (as a busy USB stack does) but stamped when they were played, land on the beats they
//!   were played on, and sound there.
//! - **MIDI clock in**: the stamps of a jittery clock come through true; the follower's phase
//!   nudges (`midiclock.js`, tested with the same jitter in `app/web/lite/simhw.test.mjs`) are
//!   heard as no click on a sustained tone.
//! - **MIDI clock out**: 24 ticks a beat at the song's tempo, each sent as its beat is heard.
//!
//! Timing bounds are generous for shared CI runners; the measured numbers are printed.

use ripple_engine::{EventKind, SAMPLE_RATE};
use ripple_native::audio::{self, Shared};
use ripple_native::clock::{self, MidiOut};
use ripple_native::midi::MidiInputs;
use ripple_native::sim::{self, Loopback, MidiPort, Options, Rand, Timed};
use ripple_native::{config, Backend, Msg};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicI64};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn msg(v: serde_json::Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

type Notes = Arc<Mutex<Vec<(u8, u8, f64)>>>;
type Controls = Arc<Mutex<Vec<(EventKind, u8, f32)>>>;
type Clocked = Arc<Mutex<Vec<(Vec<u8>, u64)>>>;

fn inputs(b: &mut Backend, shared: &Arc<Shared>) -> (MidiInputs, Notes, Controls) {
    let notes: Notes = Default::default();
    let controls: Controls = Default::default();
    let (n, c) = (notes.clone(), controls.clone());
    let m = MidiInputs::new(
        b.live_input().expect("the live input"),
        b.midi_targets(),
        b.midi_mapped(),
        shared.clone(),
        Box::new(move |_, _, pitch, velocity, t| n.lock().unwrap().push((pitch, velocity, t))),
        Box::new(move |_, _, kind, number, value| c.lock().unwrap().push((kind, number, value))),
    );
    (m, notes, controls)
}

/// Spread of a list (max - min).
fn spread(v: &[f64]) -> f64 {
    v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min)
}

#[test]
fn a_keyboard_played_while_recording_lands_on_its_beats() {
    let _one = sim::exclusive();
    sim::best_of(3, keyboard);
}

fn keyboard() -> Result<(), String> {
    let block = 128u32;
    let (mut b, engine) = Backend::new(config(512));
    let synth = json!({ "osc1": "square", "osc2": "square", "semis": 0, "cents": 0, "mix": 0, "sub": 0,
        "cutoff": 18000, "resonance": 0, "filterEnv": 0, "velocityFilter": 0,
        "amp": { "attack": 0, "decay": 1, "sustain": 1, "release": 1 },
        "filter": { "attack": 0, "decay": 1, "sustain": 1, "release": 1 }, "gain": 0 });
    for m in [
        json!({ "type": "instrument", "track": 0, "synth": synth }),
        json!({ "type": "arm", "track": 0, "on": true }),
        json!({ "type": "miditargets", "tracks": [0] }),
        json!({ "type": "tempo", "bpm": 120, "beats": 4, "offset": 0 }),
        json!({ "type": "record", "on": true }),
        json!({ "type": "play" }),
    ] {
        b.handle(msg(m));
    }
    let shared = Arc::new(Shared::default());
    let (midi, notes, controls) = inputs(&mut b, &shared);
    let o = Options {
        in_channels: 0,
        capture: SAMPLE_RATE as usize * 6,
        ..Options::at(block)
    };
    let dev = Loopback::start_with(engine, o.clone(), vec![], shared.clone());
    dev.run_until(SAMPLE_RATE as u64 / 2, || b.collect());

    // Eight quarter notes, 100 ms each, half a second apart (120 bpm), with a bend and the mod
    // wheel moving between them; every message delivered 0 to 4 ms late.
    let port = MidiPort::open("Keys");
    let start_us = 200_000u64;
    let mut rand = Rand::new(7);
    let mut script = Vec::new();
    for k in 0..8u64 {
        let at = start_us + k * 500_000;
        script.push(Timed::new(at, &[0x90, 60 + k as u8, 100]));
        script.push(Timed::new(at + 100_000, &[0x80, 60 + k as u8, 0]));
        script.push(Timed::new(
            at + 250_000,
            &[0xe0, 0, (64 + k * 8).min(127) as u8],
        ));
        script.push(Timed::new(at + 300_000, &[0xb0, 1, (k * 16) as u8]));
    }
    // One in five on time (the stamp map learns the port's offset from the fastest).
    for m in script.iter_mut() {
        if rand.uniform() > 0.2 {
            m.late_us = (rand.uniform() * 4000.0) as u64;
        }
    }
    // Where each note should land: the timeline frame playing when it was played, a block on
    // (every note is heard a block after it was played, the same for all).
    let point = shared.clock.read().expect("the interface runs");
    let expect = |us: u64| {
        let ns = port.ns_at(us) as f64 - point.ns as f64;
        (point.position as f64 + ns * SAMPLE_RATE as f64 / 1e9 + block as f64) / SAMPLE_RATE as f64
    };
    port.play(&midi, &script);
    std::thread::sleep(Duration::from_millis(200));
    let (_e, cap, report) = dev.stop();

    let notes = notes.lock().unwrap().clone();
    let ons: Vec<_> = notes.iter().filter(|n| n.1 > 0).collect();
    assert_eq!(ons.len(), 8, "{notes:?}");
    assert_eq!(notes.len(), 16, "and their offs");
    let errs: Vec<f64> = ons
        .iter()
        .enumerate()
        .map(|(k, n)| (n.2 - expect(start_us + k as u64 * 500_000)) * 1e3)
        .collect();
    let worst = errs.iter().fold(0.0f64, |a, e| a.max(e.abs()));
    println!(
        "keyboard: notes land {:.3} ms from their beats at worst (spread {:.3} ms) with up to 4 ms of delivery jitter; {} callbacks, {} late",
        worst,
        spread(&errs),
        report.callbacks,
        report.overruns
    );
    // Within 2 ms of where they were played (the callbacks' own wake-up jitter on a shared
    // runner), and the 4 ms delivery jitter doesn't show between them.
    let timing = if worst >= 2.0 || spread(&errs) >= 1.5 {
        Err(format!("notes off their beats: {errs:?} ms"))
    } else {
        Ok(())
    };

    // The controllers came through in order with their values.
    let controls = controls.lock().unwrap().clone();
    let bends: Vec<f32> = controls
        .iter()
        .filter(|c| c.0 == EventKind::Bend)
        .map(|c| c.2)
        .collect();
    let mods: Vec<f32> = controls
        .iter()
        .filter(|c| c.0 == EventKind::Cc && c.1 == 1)
        .map(|c| c.2)
        .collect();
    assert_eq!(bends.len(), 8);
    assert_eq!(bends[0], 0.0, "the bend's centre");
    assert!(bends.windows(2).all(|w| w[1] > w[0]), "{bends:?}");
    assert_eq!(mods.len(), 8);
    assert!((mods[7] - 112.0 / 127.0).abs() < 1e-6);

    // And they sound where they were recorded, or a little later where a message arrived after
    // the next callback had begun (it can't sound in the past): each note's onset on the
    // interface's output against its recorded place, moved to the output's frames.
    let out = &cap.output[0];
    let mut onsets = Vec::new();
    let mut from = 0;
    while let Some(i) = sim::onset(out, from, 0.02) {
        onsets.push(i);
        // Past this note (100 ms) and its release.
        from = i + SAMPLE_RATE as usize / 5;
    }
    assert_eq!(onsets.len(), 8, "{onsets:?}");
    let to_device = point.frame as f64 - point.position as f64 - cap.engine_frame0 as f64
        + o.out_latency as f64;
    let late: Vec<f64> = onsets
        .iter()
        .zip(&ons)
        .map(|(&i, n)| i as f64 - (n.2 * SAMPLE_RATE as f64 + to_device))
        .collect();
    println!("keyboard: heard after its recorded place, note by note (frames): {late:.0?}");
    if !late
        .iter()
        .all(|&f| (-2.0..=block as f64 + 96.0).contains(&f))
    {
        return Err(format!("heard off its recorded place: {late:?} frames"));
    }
    timing
}

#[test]
fn a_jittery_midi_clock_comes_through_with_true_stamps() {
    let _one = sim::exclusive();
    // A busy runner can hold the delivering thread past a stamp's bound once: up to three tries,
    // each with the same script and the same bound.
    sim::best_of(3, clock_in);
}

fn clock_in() -> Result<(), String> {
    let (mut b, _engine) = Backend::new(config(512));
    let shared = Arc::new(Shared::default());
    let (midi, _, _) = inputs(&mut b, &shared);
    let got: Clocked = Default::default();
    let g = got.clone();
    midi.on_clock(Box::new(move |_, data, t| {
        g.lock().unwrap().push((data.to_vec(), t))
    }));
    // A drum machine at 123.4 bpm: song position, Start, two seconds of ticks; each delivered
    // 0 to 3 ms late, one in ten on time.
    let port = MidiPort::open("Drums");
    let tick_us = 60e6 / 123.4 / 24.0;
    let mut rand = Rand::new(3);
    let mut script = vec![
        Timed::new(10_000, &[0xf2, 0, 0]),
        Timed::new(10_500, &[0xfa]),
    ];
    for k in 0..100 {
        let mut m = Timed::new(20_000 + (k as f64 * tick_us) as u64, &[0xf8]);
        if rand.uniform() > 0.1 {
            m.late_us = (rand.uniform() * 3000.0) as u64;
        }
        script.push(m);
    }
    port.play(&midi, &script);
    let got = got.lock().unwrap().clone();
    assert_eq!(got.len(), script.len(), "every clock message passes on");
    assert_eq!(got[0].0, vec![0xf2, 0, 0]);
    assert_eq!(got[1].0, vec![0xfa]);
    let errs: Vec<f64> = got
        .iter()
        .zip(&script)
        .skip(12) // the stamp map has seen a fast one by then
        .map(|((_, t), m)| (*t as f64 - port.ns_at(m.at_us) as f64) / 1e3)
        .collect();
    let worst = errs.iter().fold(0.0f64, |a, e| a.max(e.abs()));
    println!("clock in: stamps {worst:.0} us from when the ticks were played at worst, through 3 ms of delivery jitter");
    if worst >= 300.0 {
        return Err(format!("clock in: {errs:?} us"));
    }
    Ok(())
}

#[test]
fn phase_nudges_from_following_a_clock_are_heard_as_no_click() {
    let _one = sim::exclusive();
    // A sustained 220 Hz tone, looped, played on the interface while the follower nudges the
    // transport the way it does: small ones slewed, a big one (a missed bar) at once.
    let (mut b, engine) = Backend::new(config(512));
    let n = SAMPLE_RATE as usize * 2;
    let tone: Vec<f32> = (0..n)
        .map(|i| 0.5 * (i as f32 * 220.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin())
        .collect();
    let id = b.add_sample(tone.clone(), tone);
    for m in [
        json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "len": n }),
        json!({ "type": "loop", "start": 0, "end": n }),
        json!({ "type": "play" }),
    ] {
        b.handle(msg(m));
    }
    let o = Options {
        in_channels: 0,
        capture: SAMPLE_RATE as usize * 3,
        ..Options::at(64)
    };
    let dev = Loopback::start(engine, o, vec![]);
    let mut sent = 0;
    for (k, frames) in [12, -12, 30, -45, 200, -150, 3000, -2600]
        .iter()
        .enumerate()
    {
        dev.run_until(SAMPLE_RATE as u64 / 4 * (k as u64 + 1), || b.collect());
        b.handle(msg(json!({ "type": "nudge", "frames": frames })));
        sent += 1;
    }
    dev.run_until(SAMPLE_RATE as u64 * 3, || b.collect());
    let (_e, cap, _) = dev.stop();
    // A click is a step in the wave steeper than the tone's own (the M18 referee's measure: a
    // millisecond's jump in one go made a sine's steepest step 2.4 times as steep). Slewed and
    // declicked, the steepest step grows by a few percent.
    let out = &cap.output[0][SAMPLE_RATE as usize / 8..];
    let steepest = out
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    // The tone's own steepest step, as heard before the first nudge (a quarter second in;
    // the output starts out_latency late, so an eighth to a quarter is clean).
    let tone = out[..SAMPLE_RATE as usize / 8]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    let worst = steepest / tone;
    println!(
        "clock in: {sent} phase nudges (slewed and at once) on a 220 Hz tone: steepest step {worst:.3} times the tone's own"
    );
    assert!(out.iter().any(|x| x.abs() > 0.2), "the tone plays");
    assert!(
        worst < 1.15,
        "a click: the steepest step {worst:.3} times the tone's"
    );
}

/// Clock out's messages, stamped when sent.
#[derive(Default)]
struct Stamped(Vec<(u64, Vec<u8>)>);

impl MidiOut for Stamped {
    fn send(&mut self, msg: &[u8]) {
        self.0.push((audio::now_ns(), msg.to_vec()));
    }
}

#[test]
fn midi_clock_out_ticks_24_a_beat_as_each_beat_is_heard() {
    let _one = sim::exclusive();
    sim::best_of(3, clock_out);
}

fn clock_out() -> Result<(), String> {
    let (mut b, engine) = Backend::new(config(512));
    let status = b.engine_status();
    for m in [
        json!({ "type": "tempo", "bpm": 132, "beats": 4, "offset": 0 }),
        json!({ "type": "play" }),
    ] {
        b.handle(msg(m));
    }
    let o = Options {
        in_channels: 0,
        ..Options::at(256)
    };
    let out_latency = o.out_latency;
    let shared = Arc::new(Shared::default());
    let dev = Loopback::start_with(engine, o, vec![], shared.clone());
    let sink = Arc::new(Mutex::new(Stamped::default()));
    let (on, stop) = (
        Arc::new(AtomicBool::new(true)),
        Arc::new(AtomicBool::new(false)),
    );
    let t = {
        let out: Arc<Mutex<dyn MidiOut>> = sink.clone();
        let (status, shared, on, stop) = (status.clone(), shared.clone(), on.clone(), stop.clone());
        std::thread::spawn(move || {
            clock::run(status, shared, out, on, Arc::new(AtomicI64::new(0)), stop)
        })
    };
    dev.run_until(SAMPLE_RATE as u64 * 3, || b.collect());
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    t.join().unwrap();
    let point = shared.clock.read().unwrap();
    let (_e, _cap, _) = dev.stop();
    let sent = sink.lock().unwrap().0.clone();
    assert_eq!(sent[0].1, vec![0xf2, 0, 0], "song position: the top");
    assert_eq!(sent[1].1, vec![0xfa], "Start");
    let ticks: Vec<u64> = sent.iter().filter(|m| m.1 == [0xf8]).map(|m| m.0).collect();
    assert!(ticks.len() > 24 * 4, "{} ticks", ticks.len());
    // The tempo, from a line through the ticks.
    let n = ticks.len() as f64;
    let xs: Vec<f64> = (0..ticks.len()).map(|i| i as f64).collect();
    let ys: Vec<f64> = ticks.iter().map(|&t| t as f64 / 1e9).collect();
    let (mx, my) = (xs.iter().sum::<f64>() / n, ys.iter().sum::<f64>() / n);
    let slope = xs
        .iter()
        .zip(&ys)
        .map(|(x, y)| (x - mx) * (y - my))
        .sum::<f64>()
        / xs.iter().map(|x| (x - mx).powi(2)).sum::<f64>();
    let bpm = 60.0 / (slope * 24.0);
    let resid: Vec<f64> = xs
        .iter()
        .zip(&ys)
        .map(|(x, y)| (y - (my + slope * (x - mx))) * 1e3)
        .collect();
    let jitter = resid.iter().fold(0.0f64, |a, r| a.max(r.abs()));
    // Each tick against the moment its beat is heard (the engine's beat, moved on to now and
    // held back by the output latency): tick k is beat k/24.
    let fpb = 60.0 * SAMPLE_RATE as f64 / 132.0;
    let heard_ns = |beat: f64| {
        let frame = beat * fpb; // timeline frame (the song starts at 0)
        point.ns as f64
            + (frame - point.position as f64) / SAMPLE_RATE as f64 * 1e9
            + sim::latency_ns(out_latency) as f64
    };
    let phase: Vec<f64> = ticks
        .iter()
        .enumerate()
        .map(|(k, &t)| (t as f64 - heard_ns(k as f64 / 24.0)) / 1e6)
        .collect();
    let mean_phase = phase.iter().sum::<f64>() / phase.len() as f64;
    println!(
        "clock out: {:.3} bpm from {} ticks (132 asked), jitter {jitter:.2} ms at worst, {mean_phase:.2} ms from the heard beat on average",
        bpm,
        ticks.len()
    );
    // The clock thread looks once a millisecond: a tick goes out up to about a millisecond after
    // its beat is heard (plus a shared runner's scheduling).
    if (bpm - 132.0).abs() >= 0.3 || jitter >= 4.0 || !(-0.5..3.0).contains(&mean_phase) {
        return Err(format!(
            "clock out: {bpm} bpm, {jitter} ms jitter, {mean_phase} ms from the beat"
        ));
    }
    Ok(())
}

/// How strong frequency `f` is in `v` (Goertzel, per sample).
fn tone_at(v: &[f32], f: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * f / SAMPLE_RATE as f64;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &x in v {
        let s = x as f64 + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt() / v.len() as f64
}

/// An MPE controller (M20 referee bug 3): two notes on member channels 2 and 3, then a bend of
/// +12 semitones on channel 2 only. Only that note bends (heard: C4 becomes C5, E4 stays), and
/// the page is told the bend as that note's own, for recording.
#[test]
fn an_mpe_controller_bends_only_the_note_on_its_channel() {
    let _one = sim::exclusive();
    let (mut b, engine) = Backend::new(config(512));
    let synth = json!({ "osc1": "sine", "osc2": "sine", "semis": 0, "cents": 0, "mix": 0, "sub": 0,
        "cutoff": 18000, "resonance": 0, "filterEnv": 0, "velocityFilter": 0,
        "amp": { "attack": 0, "decay": 1, "sustain": 1, "release": 0.05 },
        "filter": { "attack": 0, "decay": 1, "sustain": 1, "release": 1 }, "gain": 0 });
    for m in [
        json!({ "type": "instrument", "track": 0, "synth": synth }),
        json!({ "type": "arm", "track": 0, "on": true }),
        json!({ "type": "miditargets", "tracks": [0] }),
        json!({ "type": "midimpe", "on": true }),
    ] {
        b.handle(msg(m));
    }
    let shared = Arc::new(Shared::default());
    let (midi, notes, controls) = inputs(&mut b, &shared);
    assert!(midi.mpe());
    let o = Options {
        in_channels: 0,
        capture: SAMPLE_RATE as usize * 3,
        ..Options::at(128)
    };
    let dev = Loopback::start_with(engine, o, vec![], shared.clone());
    dev.run_until(SAMPLE_RATE as u64 / 10, || b.collect());
    let port = MidiPort::open("Seaboard");
    // +12 semitones of the member channels' 48: a quarter of the way up.
    let up = 8192 + 2048;
    let script = [
        Timed::new(0, &[0x91, 60, 100]),
        Timed::new(1_000, &[0x92, 64, 100]),
        Timed::new(500_000, &[0xe1, (up & 127) as u8, (up >> 7) as u8]),
        Timed::new(1_200_000, &[0x81, 60, 0]),
        Timed::new(1_200_000, &[0x82, 64, 0]),
    ];
    let start = dev.frames();
    port.play(&midi, &script);
    dev.run_until(start + SAMPLE_RATE as u64 * 3 / 2, || b.collect());
    let (_e, cap, _) = dev.stop();

    let got = controls.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![(EventKind::NoteBend, 60, 12.0)],
        "the bend is note 60's own"
    );
    assert_eq!(notes.lock().unwrap().len(), 4);

    let out = &cap.output[0];
    let on = sim::onset(out, 0, 0.01).expect("the notes sound");
    let at = |s: f64| on + (s * SAMPLE_RATE as f64) as usize;
    let before = &out[at(0.1)..at(0.4)];
    let after = &out[at(0.7)..at(1.1)];
    let (c4, e4, c5) = (261.626, 329.628, 523.251);
    println!(
        "mpe: before C4 {:.4} E4 {:.4} C5 {:.4}; after C4 {:.4} E4 {:.4} C5 {:.4}",
        tone_at(before, c4),
        tone_at(before, e4),
        tone_at(before, c5),
        tone_at(after, c4),
        tone_at(after, e4),
        tone_at(after, c5)
    );
    assert!(tone_at(before, c4) > 10.0 * tone_at(before, c5));
    assert!(
        tone_at(after, c5) > 10.0 * tone_at(after, c4),
        "C4 bent up an octave"
    );
    assert!(
        tone_at(after, e4) > 0.5 * tone_at(before, e4),
        "E4 didn't move"
    );
    assert!(
        tone_at(after, 659.255) < 0.1 * tone_at(after, e4),
        "E4 not bent"
    );
}
