//! Recording in the native app (N6), driven as a person would through the AccessKit tree
//! (egui_kittest), on the null engine (its takes and MIDI scripted): the Record button and R,
//! the count-in (Shift+C), arming (an instrument track hears the keyboards), takes landing as
//! clips (and loop recording's passes as take lanes), punch, MIDI recorded from a keyboard
//! and from the computer keyboard (Ctrl+Shift+K), overdub, Capture MIDI (stopped and
//! playing), Capture Automation, Session slot recording (audio and MIDI) and the MIDI ports in
//! Audio and MIDI setup. Each landing is one undo step. `tests/record_sim.rs` records on the
//! simulated interface.

use std::sync::atomic::{AtomicU64, Ordering};

use egui::accesskit::Toggled;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_bridge::{Audio, LiveTarget, MidiIn, MidiInKind, Take};
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::arrange::Action;
use ripple_ui::bridge::{NullBridge, RATE};
use ripple_ui::{tokens, Workspace};

fn cmd(ws: &mut Workspace, c: &str) {
    ws.apply(parse(c).unwrap()).expect(c);
}

/// The demo song: track 1 an instrument track ("Keys"), track 2 an audio track ("Vox").
fn workspace() -> Workspace {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    cmd(
        &mut ws,
        r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#,
    );
    cmd(
        &mut ws,
        r#"{"cmd":"setTrack","lane":0,"changes":{"name":"Keys"}}"#,
    );
    cmd(
        &mut ws,
        r#"{"cmd":"setTrack","lane":1,"changes":{"name":"Vox"}}"#,
    );
    ws.record.clock = clock;
    ws
}

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1920.0, 860.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(2);
    h
}

fn null<'a>(h: &'a mut Harness<'static, Workspace>) -> &'a mut NullBridge {
    h.state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .expect("the null engine")
}

/// A steady clock the tests move (ms).
static NOW_MS: AtomicU64 = AtomicU64::new(1_000_000);
fn clock() -> f64 {
    NOW_MS.load(Ordering::Relaxed) as f64 / 1000.0
}
fn tick(ms: u64) {
    NOW_MS.fetch_add(ms, Ordering::Relaxed);
}

fn key(h: &mut Harness<'static, Workspace>, k: Key, m: Modifiers) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn toggled(h: &Harness<'static, Workspace>, name: &str) -> Option<Toggled> {
    h.get_by_label(name).accesskit_node().toggled()
}

fn items_on(ws: &Workspace, lane: usize) -> Vec<Value> {
    ws.song()
        .items()
        .iter()
        .filter(|i| i.get("lane").and_then(Value::as_f64) == Some(lane as f64))
        .cloned()
        .collect()
}

fn midi_clips(ws: &Workspace, lane: usize) -> Vec<Value> {
    ws.song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter(|c| c.get("lane").and_then(Value::as_f64) == Some(lane as f64))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn tone(frames: usize, v: f32) -> Audio {
    Audio {
        left: vec![v; frames],
        right: vec![v; frames],
    }
}

#[test]
fn record_arms_the_selected_track_counts_in_and_lands_a_take() {
    let mut ws = workspace();
    ws.view.selected = 1;
    let mut h = harness(ws);
    assert_eq!(toggled(&h, "Record"), Some(Toggled::False));
    // Shift+C: a bar's count-in, sent to the engine at the song's tempo.
    key(&mut h, Key::C, Modifiers::SHIFT);
    assert_eq!(h.state().record.count_in, 1);
    let bar = null(&mut h).count_in;
    assert!(bar > 0, "the count-in's frames: {bar}");
    assert_eq!(
        h.get_by_label("Count-in")
            .accesskit_node()
            .label()
            .as_deref(),
        Some("Count-in")
    );
    // R: the selected track is armed and records; the transport starts.
    key(&mut h, Key::R, Modifiers::NONE);
    assert!(h.state().view.arrange.armed.contains(&1));
    assert!(
        null(&mut h).armed.contains_key(&1),
        "the engine arms its input"
    );
    assert!(null(&mut h).transport.recording);
    assert!(null(&mut h).transport.playing);
    assert_eq!(toggled(&h, "Record"), Some(Toggled::True));
    let before = items_on(h.state(), 1).len();
    let files = h.state().song().files().as_obj().map_or(0, |o| o.len());
    // The engine's take (a second from 1 s); F9 ends recording, playback carries on.
    null(&mut h).takes.push(Take {
        lane: 1,
        start: 48_000,
        audio: tone(48_000, 0.25),
    });
    key(&mut h, Key::F9, Modifiers::NONE);
    assert!(!null(&mut h).transport.recording);
    assert!(null(&mut h).transport.playing, "punched out: it plays on");
    let ws = h.state();
    assert_eq!(ws.status(), "Recorded a take");
    let items = items_on(ws, 1);
    assert_eq!(items.len(), before + 1);
    let new = items.last().unwrap();
    assert_eq!(new.get("at").and_then(Value::as_f64), Some(1.0));
    assert_eq!(new.get("seconds").and_then(Value::as_f64), Some(1.0));
    let media = new
        .get("media")
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    let f = ws.song().files().get(&media).expect("kept with the song");
    assert_eq!(f.get("mime").and_then(Value::as_str), Some("audio/wav"));
    assert_eq!(ws.song().files().as_obj().map_or(0, |o| o.len()), files + 1);
    assert_eq!(toggled(&h, "Record"), Some(Toggled::False));
    // One undo step.
    key(&mut h, Key::Z, Modifiers::COMMAND);
    assert_eq!(items_on(h.state(), 1).len(), before);
    // The record button starts it again.
    h.get_by_label("Record").click();
    h.run_steps(2);
    assert!(null(&mut h).transport.recording);
    h.get_by_label("Record").click();
    h.run_steps(2);
    assert!(!null(&mut h).transport.recording);
}

#[test]
fn stopping_the_transport_ends_the_recording() {
    let mut ws = workspace();
    ws.view.selected = 1;
    let mut h = harness(ws);
    key(&mut h, Key::R, Modifiers::NONE);
    h.run_steps(2);
    null(&mut h).takes.push(Take {
        lane: 1,
        start: 0,
        audio: tone(24_000, 0.1),
    });
    // Space stops: the recording ends with it.
    key(&mut h, Key::Space, Modifiers::NONE);
    h.run_steps(2);
    assert!(h.state().record.rec.is_none());
    assert!(!null(&mut h).transport.recording);
    assert_eq!(h.state().status(), "Recorded a take");
}

#[test]
fn loop_recording_lands_passes_as_takes_on_take_lanes() {
    let mut ws = workspace();
    ws.view.selected = 1;
    cmd(
        &mut ws,
        r#"{"cmd":"setLoop","changes":{"on":true,"start":2,"end":4}}"#,
    );
    let mut h = harness(ws);
    key(&mut h, Key::R, Modifiers::NONE);
    let (s, len) = (96_000u64, 96_000usize);
    for v in [0.1, 0.2, 0.3] {
        null(&mut h).takes.push(Take {
            lane: 1,
            start: s,
            audio: tone(len, v),
        });
    }
    key(&mut h, Key::R, Modifiers::NONE);
    let ws = h.state();
    let group = items_on(ws, 1)
        .into_iter()
        .find(|i| {
            i.get("takes")
                .and_then(Value::as_arr)
                .is_some_and(|t| t.len() == 3)
        })
        .expect("one recording, a take a pass");
    assert_eq!(group.get("at").and_then(Value::as_f64), Some(2.0));
    let tracks = ws
        .song()
        .room()
        .get("tracks")
        .and_then(Value::as_arr)
        .unwrap();
    let t1 = tracks
        .iter()
        .find(|t| t.get("lane").and_then(Value::as_f64) == Some(1.0))
        .unwrap();
    assert_eq!(
        t1.get("takeLanes"),
        Some(&Value::Bool(true)),
        "its take lanes show"
    );
    assert!(ws.status().starts_with("Recorded takes"));
    // Ctrl+Alt+U hides them (one step), and shows them again.
    key(&mut h, Key::U, Modifiers::COMMAND | Modifiers::ALT);
    assert!(
        h.state().status().starts_with("Hide take lanes")
            || h.state().song().undo_labels().last().map(String::as_str) == Some("Hide take lanes")
    );
}

#[test]
fn an_instrument_track_records_the_keyboards_notes() {
    let mut ws = workspace();
    ws.view.selected = 0;
    let mut h = harness(ws);
    key(&mut h, Key::A, Modifiers::NONE);
    assert!(h.state().view.arrange.armed.contains(&0));
    assert!(null(&mut h).armed_notes.contains(&0), "armed for notes");
    assert!(
        !null(&mut h).armed.contains_key(&0),
        "an instrument track records no audio input"
    );
    h.run_steps(1);
    assert_eq!(null(&mut h).midi_targets, vec![0], "the keyboards play it");
    key(&mut h, Key::R, Modifiers::NONE);
    // A keyboard plays C3 from 0.5 s to 1.5 s and the mod wheel moves.
    let ev = |kind, t| MidiIn {
        device: "Keystation".into(),
        channel: 0,
        kind,
        t,
        wall: clock(),
    };
    null(&mut h).midi_in.extend([
        ev(
            MidiInKind::Note {
                pitch: 60,
                velocity: 100,
            },
            0.5,
        ),
        ev(
            MidiInKind::Control {
                kind: 0,
                number: 1,
                value: 0.5,
            },
            f64::NAN,
        ),
        ev(
            MidiInKind::Note {
                pitch: 60,
                velocity: 0,
            },
            1.5,
        ),
    ]);
    h.run_steps(1);
    null(&mut h).transport.position = 2.0 * RATE;
    h.run_steps(1);
    key(&mut h, Key::R, Modifiers::NONE);
    let ws = h.state();
    let clips = midi_clips(ws, 0);
    let rec = clips
        .iter()
        .find(|c| c.get("name").and_then(Value::as_str) == Some("Recorded"))
        .expect("a recorded clip");
    let notes = rec.get("notes").and_then(Value::as_arr).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].get("p").and_then(Value::as_f64), Some(60.0));
    assert!(
        rec.get("cc").is_some_and(|c| c.get("cc1").is_some()),
        "the mod wheel's lane"
    );
    assert!(ws.status().starts_with("Recorded 1 notes") || ws.status() == "Recorded 1 notes");
    assert_eq!(
        ws.song().undo_labels().last().map(String::as_str),
        Some("Record MIDI")
    );
}

#[test]
fn the_computer_keyboard_plays_and_records_and_overdub_adds_to_the_clip() {
    let mut ws = workspace();
    ws.view.selected = 0;
    let mut h = harness(ws);
    key(&mut h, Key::A, Modifiers::NONE); // arm (before the keyboard takes A)
    key(&mut h, Key::K, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(h.state().record.computer);
    // Not recording: A plays C3 on the armed track.
    h.key_down(Key::A);
    h.run_steps(1);
    h.key_up(Key::A);
    h.run_steps(1);
    let notes = null(&mut h).notes.clone();
    assert!(notes.contains(&(0, 60, 100.0 / 127.0)), "{notes:?}");
    assert!(notes.contains(&(0, 60, 0.0)), "and lets it go");
    // X an octave up; recording, S (D) then F (F) at 1 s and 2 s.
    key(&mut h, Key::X, Modifiers::NONE);
    key(&mut h, Key::R, Modifiers::NONE);
    for (k, at) in [(Key::S, 1.0), (Key::F, 2.0)] {
        null(&mut h).transport.position = at * RATE;
        h.key_down(k);
        h.run_steps(1);
        null(&mut h).transport.position = (at + 0.5) * RATE;
        h.key_up(k);
        h.run_steps(1);
    }
    null(&mut h).transport.position = 3.0 * RATE;
    key(&mut h, Key::R, Modifiers::NONE);
    let clips = midi_clips(h.state(), 0);
    let rec = clips
        .iter()
        .find(|c| c.get("name").and_then(Value::as_str) == Some("Recorded"))
        .expect("a recorded clip");
    let pitches: Vec<f64> = rec
        .get("notes")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .filter_map(|n| n.get("p").and_then(Value::as_f64))
        .collect();
    assert_eq!(pitches, vec![74.0, 77.0]);
    let n_clips = clips.len();
    // Overdub: recording over it adds to it, no new clip.
    h.get_by_label("MIDI Arrangement Overdub").click();
    h.run_steps(2);
    assert!(h.state().record.overdub);
    null(&mut h).transport.position = 1.0 * RATE;
    key(&mut h, Key::R, Modifiers::NONE);
    null(&mut h).transport.position = 1.25 * RATE;
    h.key_down(Key::H);
    h.run_steps(1);
    null(&mut h).transport.position = 1.5 * RATE;
    h.key_up(Key::H);
    h.run_steps(1);
    key(&mut h, Key::R, Modifiers::NONE);
    let clips = midi_clips(h.state(), 0);
    assert_eq!(clips.len(), n_clips, "no new clip");
    assert!(
        h.state().status().starts_with("Overdubbed 1 notes"),
        "{}",
        h.state().status()
    );
    // Ctrl+Shift+K again: off, the letters are commands again.
    key(&mut h, Key::K, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(!h.state().record.computer);
}

#[test]
fn capture_midi_while_stopped_makes_a_loop_at_the_phrases_tempo() {
    let mut ws = workspace();
    ws.view.selected = 0;
    let mut h = harness(ws);
    key(&mut h, Key::A, Modifiers::NONE);
    key(&mut h, Key::K, Modifiers::COMMAND | Modifiers::SHIFT);
    // Eighths at 120 bpm, stopped: 8 notes, 250 ms apart.
    for k in [
        Key::A,
        Key::D,
        Key::G,
        Key::J,
        Key::A,
        Key::D,
        Key::G,
        Key::J,
    ] {
        h.key_down(k);
        h.run_steps(1);
        tick(120);
        h.key_up(k);
        h.run_steps(1);
        tick(130);
    }
    key(&mut h, Key::C, Modifiers::COMMAND | Modifiers::SHIFT);
    let ws = h.state();
    assert!(
        ws.status().starts_with("Captured 8 notes"),
        "{}",
        ws.status()
    );
    assert_eq!(
        ws.song().undo_labels().last().map(String::as_str),
        Some("Capture MIDI")
    );
    assert!(!midi_clips(ws, 0).is_empty());
    // A second Capture has nothing new.
    key(&mut h, Key::C, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(h.state().status().starts_with("Nothing to capture"));
}

#[test]
fn capture_midi_while_playing_puts_the_clip_where_it_was_played() {
    let mut ws = workspace();
    ws.view.selected = 0;
    let mut h = harness(ws);
    key(&mut h, Key::A, Modifiers::NONE);
    key(&mut h, Key::Space, Modifiers::NONE);
    let ev = |p, v, t| MidiIn {
        device: "Keystation".into(),
        channel: 0,
        kind: MidiInKind::Note {
            pitch: p,
            velocity: v,
        },
        t,
        wall: t,
    };
    null(&mut h)
        .midi_in
        .extend([ev(64, 90, 4.5), ev(64, 0, 5.0)]);
    h.run_steps(2);
    let before = midi_clips(h.state(), 0).len();
    h.get_by_label("Capture MIDI").click();
    h.run_steps(2);
    let clips = midi_clips(h.state(), 0);
    assert_eq!(clips.len(), before + 1, "{}", h.state().status());
    let c = clips
        .iter()
        .find(|c| c.get("name").and_then(Value::as_str) == Some("Captured"))
        .unwrap();
    // From the bar it was played in (bar 3 at 120 bpm: 4 s).
    assert_eq!(c.get("at").and_then(Value::as_f64), Some(4.0));
}

#[test]
fn capture_automation_writes_the_moves_of_the_last_bars() {
    let mut ws = workspace();
    ws.view.selected = 1;
    let mut h = harness(ws);
    key(&mut h, Key::Space, Modifiers::NONE);
    for (i, v) in [0.5, 0.7, 0.9].iter().enumerate() {
        null(&mut h).transport.position = (1.0 + i as f64 * 0.5) * RATE;
        tick(500);
        h.state_mut()
            .device_acts(vec![ripple_ui::devices::Act::Do(Action::Live(
                LiveTarget::Gain(1),
                *v,
            ))]);
    }
    key(&mut h, Key::A, Modifiers::COMMAND | Modifiers::ALT);
    let ws = h.state();
    assert!(
        ws.status().starts_with("Captured the moves of 1 control"),
        "{}",
        ws.status()
    );
    assert_eq!(
        ws.song().undo_labels().last().map(String::as_str),
        Some("Capture Automation")
    );
    let room = ws.song().room().to_json();
    assert!(room.contains("automation"), "{room}");
    key(&mut h, Key::A, Modifiers::COMMAND | Modifiers::ALT);
    assert!(h.state().status().starts_with("Nothing to capture"));
}

/// The session's scenes' ids.
fn scene_ids(ws: &Workspace) -> Vec<String> {
    let ses = ripple_song::session::session_of(ws.song().room().as_obj().unwrap());
    ses.get("scenes")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .map(|s| s.get("id").and_then(Value::as_str).unwrap().to_string())
        .collect()
}

fn slot(ws: &Workspace, lane: usize, scene: &str) -> Option<Value> {
    let ses = ripple_song::session::session_of(ws.song().room().as_obj().unwrap());
    ses.get("slots")
        .and_then(|s| s.get(&lane.to_string()))
        .and_then(|s| s.get(scene))
        .cloned()
}

#[test]
fn an_armed_tracks_empty_slot_records_audio_into_it() {
    let mut ws = workspace();
    ws.view.selected = 1;
    let mut h = harness(ws);
    key(&mut h, Key::A, Modifiers::NONE);
    key(&mut h, Key::Tab, Modifiers::NONE);
    let ids = scene_ids(h.state());
    let row = 0;
    let scene = ids[row].clone();
    assert!(slot(h.state(), 1, &scene).is_none());
    // Its ■ (an armed track's record button): recording starts at once (stopped).
    let label = h
        .get_all_by_role(egui::accesskit::Role::Button)
        .filter_map(|n| n.accesskit_node().label())
        .find(|l| l.starts_with("Stop Vox at"))
        .expect("the slot's button");
    h.get_by_label(&label).click();
    h.run_steps(2);
    assert_eq!(h.state().record.slots.len(), 1, "{}", h.state().status());
    assert!(null(&mut h).transport.recording);
    assert!(null(&mut h).transport.playing);
    assert!(null(&mut h)
        .session
        .iter()
        .any(|s| s.starts_with("launch 1 0")));
    // Pressed again after a while: it ends on the next bar line from its start.
    null(&mut h).transport.position = 1.0 * RATE;
    h.get_by_label(&label).click();
    h.run_steps(2);
    let end = h.state().record.slots[0].end.expect("asked to end");
    let at = h.state().record.slots[0].at;
    assert!(end > at);
    null(&mut h).takes.push(Take {
        lane: 1,
        start: at,
        audio: tone((end - at) as usize + 4800, 0.2),
    });
    null(&mut h).transport.position = end as f64 + 0.1 * RATE;
    h.run_steps(3);
    let ws = h.state();
    assert!(ws.record.slots.is_empty());
    let s = slot(ws, 1, &scene).expect("the slot holds the recording");
    assert_eq!(s.get("kind").and_then(Value::as_str), Some("audio"));
    let media = s.get("media").and_then(Value::as_str).unwrap();
    assert!(ws.song().files().get(media).is_some());
    assert_eq!(
        ws.song().undo_labels().last().map(String::as_str),
        Some("Record into slot")
    );
    assert!(
        null(&mut h)
            .session
            .iter()
            .any(|s| s.contains(&format!("from {at}"))),
        "it plays on, in its loop"
    );
}

#[test]
fn session_record_records_midi_into_the_selected_scenes_slot() {
    let mut ws = workspace();
    ws.view.selected = 0;
    let mut h = harness(ws);
    key(&mut h, Key::A, Modifiers::NONE);
    key(&mut h, Key::Tab, Modifiers::NONE);
    let ids = scene_ids(h.state());
    assert!(h.state_mut().run("session-record"));
    h.run_steps(2);
    assert_eq!(h.state().record.slots.len(), 1);
    let at = h.state().record.slots[0].at;
    let t0 = at as f64 / RATE;
    let ev = |v, t| MidiIn {
        device: "Keystation".into(),
        channel: 0,
        kind: MidiInKind::Note {
            pitch: 67,
            velocity: v,
        },
        t,
        wall: t,
    };
    null(&mut h)
        .midi_in
        .extend([ev(100, t0 + 0.25), ev(0, t0 + 0.75)]);
    null(&mut h).transport.position = at as f64 + RATE;
    h.run_steps(2);
    assert!(h.state_mut().run("session-record"), "again: they end");
    let end = h.state().record.slots[0].end.unwrap();
    null(&mut h).transport.position = end as f64 + 0.1 * RATE;
    h.run_steps(3);
    let s = slot(h.state(), 0, &ids[0]).expect("a MIDI slot");
    assert_eq!(s.get("kind").and_then(Value::as_str), Some("midi"));
    let notes = s.get("notes").and_then(Value::as_arr).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].get("p").and_then(Value::as_f64), Some(67.0));
}

#[test]
fn audio_and_midi_setup_lists_the_midi_ports() {
    let mut h = harness(workspace());
    assert!(h.state_mut().run("audio-setup"));
    h.run_steps(2);
    assert_eq!(
        h.get_by_label("MIDI inputs")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("none")
    );
    assert!(h.query_by_label("MIDI outputs").is_some());
}
