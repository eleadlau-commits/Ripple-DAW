//! N7f: the Session View's gaps the N7e referee listed, driven as a person would through the
//! AccessKit tree (egui_kittest) on the null engine: the record length (Fixed Length) and
//! Takes, a slot's loop recording landing as takes, its take lanes (a swipe comps, ▶
//! auditions, Consolidate comp, Comp to Arrangement), a slot's clip envelopes (an audio slot's
//! over its recording, a MIDI slot's with Alt+E, a return's envelope clip), and launches at a
//! controller's velocity. Each edit is one ripple-song command, undone with Ctrl+Z.

use egui::{Key, Modifiers, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_bridge::{Audio, Take};
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::bridge::{NullBridge, RATE};
use ripple_ui::{tokens, Workspace};

fn cmd(ws: &mut Workspace, c: &str) {
    ws.apply(parse(c).unwrap()).expect(c);
}

/// The demo song: track 1 "Keys" an instrument track with a MIDI clip in scene 1, track 2
/// "Vox" an audio track.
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
    let ids = scene_ids(&ws);
    cmd(
        &mut ws,
        &format!(
            r#"{{"cmd":"newSlot","lane":0,"scene":"{}","kind":"midi","name":"Intro"}}"#,
            ids[0]
        ),
    );
    ws
}

fn scene_ids(ws: &Workspace) -> Vec<String> {
    let ses = ripple_song::session::session_of(ws.song().room().as_obj().unwrap());
    ses.get("scenes")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .map(|s| s.get("id").and_then(Value::as_str).unwrap().to_string())
        .collect()
}

fn slot(ws: &Workspace, lane: usize, scene: usize) -> Option<Value> {
    let id = scene_ids(ws)[scene].clone();
    ripple_song::session::session_slot(
        ws.song().room().as_obj().unwrap(),
        &Value::Num(lane as f64),
        &Value::Str(id),
    )
    .map(Value::Obj)
}

fn harness_with(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.step();
    assert!(h
        .state_mut()
        .settle_peaks(std::time::Duration::from_secs(30)));
    h.run_steps(2);
    h
}

/// The harness with the Session View open (Tab).
fn harness() -> Harness<'static, Workspace> {
    let mut h = harness_with(workspace());
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(h.state().session.open);
    h
}

fn null<'a>(h: &'a mut Harness<'static, Workspace>) -> &'a mut NullBridge {
    h.state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .expect("the null engine")
}

fn centre(h: &Harness<'static, Workspace>, label: &str) -> Pos2 {
    h.get_by_label(label).rect().center()
}

fn button(h: &mut Harness<'static, Workspace>, p: Pos2, pressed: bool, m: Modifiers) {
    h.event_modifiers(
        egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: m,
        },
        m,
    );
}

fn click_at(h: &mut Harness<'static, Workspace>, p: Pos2) {
    h.hover_at(p);
    h.run_steps(1);
    button(h, p, true, Modifiers::NONE);
    h.run_steps(1);
    button(h, p, false, Modifiers::NONE);
    h.run_steps(2);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = centre(h, label);
    click_at(h, p);
}

fn double_click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = centre(h, label);
    h.hover_at(p);
    h.run_steps(1);
    for _ in 0..2 {
        h.drag_at(p);
        h.run_steps(1);
        h.drop_at(p);
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.run_steps(1);
    button(h, a, true, Modifiers::NONE);
    h.run_steps(1);
    for i in 1..=6 {
        h.event(egui::Event::PointerMoved(a + (b - a) * (i as f32 / 6.0)));
        h.run_steps(1);
    }
    button(h, b, false, Modifiers::NONE);
    h.run_steps(2);
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn last_label(h: &Harness<'static, Workspace>) -> Option<String> {
    h.state().song().undo_labels().last().cloned()
}

fn bar_frames(h: &Harness<'static, Workspace>) -> u64 {
    let t = ripple_song::time::tempo_of(h.state().song().room().get("tempo"));
    let bpm = t.get("bpm").and_then(Value::as_f64).unwrap();
    let q = ripple_song::time::bar_quarters(Some(&Value::Obj(t)));
    (q * 60.0 / bpm * RATE).round() as u64
}

/// Vox armed (A) with the grid open, its first slot selected.
fn armed_vox() -> Harness<'static, Workspace> {
    let mut ws = workspace();
    ws.view.selected = 1;
    let mut h = harness_with(ws);
    key(&mut h, Modifiers::NONE, Key::A);
    key(&mut h, Modifiers::NONE, Key::Tab);
    click(&mut h, "Slot Vox 1");
    h
}

#[test]
fn a_record_length_ends_a_slot_recording_there_and_is_kept_on_this_computer() {
    let mut h = armed_vox();
    // The record length's menu in the top bar: 2 bars, Takes off.
    click(&mut h, "Record length");
    click(&mut h, "2 bars");
    if h.state().session.rec.takes {
        click(&mut h, "Record takes");
    }
    assert_eq!(h.state().session.rec.bars, 2);
    assert!(!h.state().session.rec.takes);
    assert!(h.state_mut().run("session-record"));
    h.run_steps(2);
    let bar = bar_frames(&h);
    let r = h.state().record.slots[0].clone();
    assert_eq!(
        r.end,
        Some(r.at + 2 * bar),
        "it ends by itself after 2 bars"
    );
    assert_eq!(r.pass, None);
    null(&mut h).takes.push(Take {
        lane: 1,
        start: r.at,
        audio: Audio {
            left: vec![0.1; (2 * bar) as usize + 4800],
            right: vec![0.1; (2 * bar) as usize + 4800],
        },
    });
    null(&mut h).transport.position = (r.at + 2 * bar) as f64 + 0.1 * RATE;
    h.run_steps(3);
    let s = slot(h.state(), 1, 0).expect("the recording");
    assert_eq!(s.get("loop").and_then(Value::as_f64), Some(8.0));
    assert_eq!(last_label(&h).as_deref(), Some("Record into slot"));
    // Free again: it records until pressed again.
    click(&mut h, "Record length");
    click(&mut h, "Free");
    assert_eq!(h.state().session.rec.bars, 0);
}

#[test]
fn loop_recording_lands_takes_that_the_take_lanes_comp_audition_and_consolidate() {
    let mut h = armed_vox();
    h.state_mut().session.rec.set(1, true);
    assert!(h.state_mut().run("session-record"));
    h.run_steps(2);
    let bar = bar_frames(&h);
    let r = h.state().record.slots[0].clone();
    assert_eq!(r.pass, Some(bar), "Takes: a take per bar");
    assert_eq!(r.end, None, "it goes round until stopped");
    // After two and a half bars, Session Record again: it ends on the third bar.
    null(&mut h).transport.position = (r.at + 5 * bar / 2) as f64;
    assert!(h.state_mut().run("session-record"));
    let end = h.state().record.slots[0].end.unwrap();
    assert_eq!(end, r.at + 3 * bar);
    // Each pass a level of its own.
    let mut left = Vec::new();
    for k in 0..3 {
        left.extend(std::iter::repeat_n(0.1 * (k + 1) as f32, bar as usize));
    }
    null(&mut h).takes.push(Take {
        lane: 1,
        start: r.at,
        audio: Audio {
            right: left.clone(),
            left,
        },
    });
    null(&mut h).transport.position = end as f64 + 0.1 * RATE;
    h.run_steps(3);
    assert_eq!(last_label(&h).as_deref(), Some("Loop record into slot"));
    let s = slot(h.state(), 1, 0).expect("the slot");
    let takes = s.get("takes").and_then(Value::as_arr).unwrap();
    assert_eq!(takes.len(), 3);
    let comp = s.get("comp").and_then(Value::as_arr).unwrap();
    assert_eq!(comp.len(), 1);
    assert_eq!(comp[0].get("take").and_then(Value::as_str), Some("t3"));
    let played = s.get("media").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(
        Some(played.as_str()),
        takes[2].get("media").and_then(Value::as_str),
        "it plays the last full pass"
    );
    // The take lanes under its properties.
    click(&mut h, "Slot Vox 1");
    assert!(h.state().session.takes_rect.is_some());
    let lane = h.get_by_label("Take 1 lane").rect();
    // A swipe across the first half of Take 1 comps it from there.
    drag(
        &mut h,
        Pos2::new(lane.min.x + 2.0, lane.center().y),
        Pos2::new(lane.center().x, lane.center().y),
    );
    assert_eq!(
        last_label(&h).as_deref(),
        Some("Comp"),
        "{}",
        h.state().status()
    );
    let s = slot(h.state(), 1, 0).unwrap();
    let comp = s.get("comp").and_then(Value::as_arr).unwrap();
    assert_eq!(comp.len(), 2, "{comp:?}");
    assert_eq!(comp[0].get("take").and_then(Value::as_str), Some("t1"));
    assert_eq!(comp[1].get("take").and_then(Value::as_str), Some("t3"));
    let media = s.get("media").and_then(Value::as_str).unwrap();
    assert_ne!(
        media, played,
        "a comp of two takes plays a recording of its own"
    );
    assert!(h.state().song().files().get(media).is_some());
    // A click on Take 2 puts it in the comp's stretch under the pointer.
    let lane = h.get_by_label("Take 2 lane").rect();
    click_at(&mut h, Pos2::new(lane.max.x - 4.0, lane.center().y));
    let s = slot(h.state(), 1, 0).unwrap();
    let comp = s.get("comp").and_then(Value::as_arr).unwrap();
    assert_eq!(comp[1].get("take").and_then(Value::as_str), Some("t2"));
    key(&mut h, Modifiers::COMMAND, Key::Z);
    let s = slot(h.state(), 1, 0).unwrap();
    let comp = s.get("comp").and_then(Value::as_arr).unwrap();
    assert_eq!(comp[1].get("take").and_then(Value::as_str), Some("t3"));
    // ▶ auditions a take in the slot; again: back to the comp.
    click(&mut h, "Audition Take 2");
    assert!(
        null(&mut h)
            .session
            .last()
            .is_some_and(|l| l.starts_with("launch 1 0") && l.ends_with("take t2")),
        "{:?}",
        null(&mut h).session
    );
    assert!(h.state().session.slot_takes.audition.is_some());
    click(&mut h, "Audition Take 2");
    assert!(h.state().session.slot_takes.audition.is_none());
    assert!(null(&mut h)
        .session
        .last()
        .is_some_and(|l| l.starts_with("launch 1 0") && !l.contains("take")));
    // Consolidate comp: the comp as a clip of its own in the slot below.
    click(&mut h, "Consolidate comp");
    assert_eq!(
        last_label(&h).as_deref(),
        Some("Consolidate comp to a new slot")
    );
    let below = slot(h.state(), 1, 1).expect("the comp below");
    assert!(below.get("takes").is_none());
    assert_eq!(h.state().session.sel.scene, 1, "the new slot is selected");
    // Comp to Arrangement from the slot with takes.
    click(&mut h, "Slot Vox 1");
    let before = h.state().song().items().len();
    click(&mut h, "Comp to Arrangement");
    assert_eq!(last_label(&h).as_deref(), Some("Comp to Arrangement"));
    assert!(h.state().song().items().len() > before);
}

#[test]
fn an_audio_slots_envelopes_open_over_its_recording_and_each_edit_is_one_step() {
    let mut ws = workspace();
    let ids = scene_ids(&ws);
    cmd(
        &mut ws,
        &format!(
            r#"{{"cmd":"setSlot","lane":1,"scene":"{}","slot":{{"kind":"audio","media":"m-loop","name":"Vox loop","seconds":2,"offset":0,"len":2,"loop":4}}}}"#,
            ids[0]
        ),
    );
    let mut h = harness_with(ws);
    key(&mut h, Modifiers::NONE, Key::Tab);
    // A double-click opens its clip editor: the envelopes over its recording.
    double_click(&mut h, "Slot Vox 1");
    let id = format!("slot:1:{}", ids[0]);
    assert_eq!(h.state().clip_env.open.as_deref(), Some(id.as_str()));
    assert_eq!(h.state().clip_env.key, "gain");
    assert!(h.query_by_label("Clip envelope").is_some());
    // A click on the canvas adds a volume point: setSlotEnvelope.
    let c = h.state().clip_env.canvas;
    click_at(&mut h, Pos2::new(c.center().x, c.min.y + 20.0));
    assert_eq!(last_label(&h).as_deref(), Some("Clip envelope"));
    let s = slot(h.state(), 1, 0).unwrap();
    let pts = s
        .get("envelopes")
        .and_then(|e| e.get("gain"))
        .and_then(Value::as_arr)
        .expect("the slot's volume envelope");
    assert_eq!(pts.len(), 1);
    // Its seconds: the middle of a 4-beat loop at the song's tempo.
    let bpm = ripple_ui::editors::clipenv::song_bpm(h.state().song().room());
    let t = pts[0].as_arr().and_then(|p| p[0].as_f64()).unwrap();
    assert!((t - 2.0 * 60.0 / bpm).abs() < 0.1, "{t}");
    // Unlinked: its own length, the slot's loop in beats.
    click(&mut h, "Unlinked envelopes");
    assert_eq!(last_label(&h).as_deref(), Some("Unlinked envelopes"));
    let s = slot(h.state(), 1, 0).unwrap();
    assert_eq!(s.get("envLoop").and_then(Value::as_f64), Some(4.0));
    key(&mut h, Modifiers::COMMAND, Key::Z);
    let s = slot(h.state(), 1, 0).unwrap();
    assert!(s.get("envLoop").is_none_or(|v| v.as_f64() == Some(0.0)));
    // Delete clears it; Esc closes.
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(last_label(&h).as_deref(), Some("Clear clip envelope"));
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().clip_env.showing());
    // The properties' Envelopes button opens them again.
    click(&mut h, "Slot Vox 1");
    click(&mut h, "Clip envelopes");
    assert!(h.state().clip_env.showing());
}

#[test]
fn a_midi_slots_envelopes_open_with_alt_e_and_a_returns_envelope_clip_opens_its_own() {
    let mut h = harness();
    click(&mut h, "Slot Keys 1");
    key(&mut h, Modifiers::ALT, Key::E);
    let ids = scene_ids(h.state());
    let id = format!("slot:0:{}", ids[0]);
    assert_eq!(
        h.state().clip_env.open.as_deref(),
        Some(id.as_str()),
        "{}",
        h.state().status()
    );
    assert!(!h.state().roll.showing());
    // The MIDI slot offers its devices, the track's volume and pan, and its sends.
    h.state_mut().clip_env.show_key("sendA");
    h.run_steps(2);
    let c = h.state().clip_env.canvas;
    click_at(&mut h, Pos2::new(c.min.x + 40.0, c.center().y));
    let s = slot(h.state(), 0, 0).unwrap();
    assert!(s.get("envelopes").and_then(|e| e.get("sendA")).is_some());
    assert_eq!(last_label(&h).as_deref(), Some("Clip envelope"));
    key(&mut h, Modifiers::NONE, Key::Escape);
    // A return's empty slot double-clicked: an envelope clip, its envelopes open.
    let name = ripple_ui::arrange::returns::rows_of(h.state().song())
        .into_iter()
        .find(|r| r.lane >= 4096 && r.lane < 4096 + 64)
        .expect("the demo's first return")
        .name;
    let ret = format!("Slot {name} 2");
    let before = h.state().song().undo_labels().len();
    double_click(&mut h, &ret);
    assert!(h.state().song().undo_labels().len() > before);
    assert_eq!(last_label(&h).as_deref(), Some("New envelope clip"));
    assert!(h.state().clip_env.showing());
    let open = h.state().clip_env.open.clone().unwrap();
    assert!(open.starts_with("slot:4096:"), "{open}");
}

#[test]
fn a_controllers_velocity_turns_a_slot_down_by_its_velocity_amount() {
    assert_eq!(ripple_ui::session::launch_gain(0.0, 0.2), 1.0);
    assert!((ripple_ui::session::launch_gain(1.0, 0.25) - 0.25).abs() < 1e-12);
    assert!((ripple_ui::session::launch_gain(0.5, 0.5) - 0.75).abs() < 1e-12);
    let mut h = harness();
    let ids = scene_ids(h.state());
    let id = ids[0].clone();
    // No Velocity amount: a soft pad launches it as it is (the engine's table).
    h.state_mut()
        .with_session(|s, cx, _| s.launch_cell_vel(cx, 0, &id, 0.25));
    assert_eq!(
        null(&mut h).session.last().map(String::as_str),
        Some("launch 0 0 0")
    );
    cmd(
        h.state_mut(),
        &format!(
            r#"{{"cmd":"updateSlot","lane":0,"scene":"{id}","changes":{{"launch":{{"velocity":1}}}}}}"#
        ),
    );
    h.run_steps(1);
    h.state_mut()
        .with_session(|s, cx, _| s.launch_cell_vel(cx, 0, &id, 0.25));
    assert!(
        null(&mut h)
            .session
            .last()
            .is_some_and(|l| l.starts_with("launch 0 0 ") && l.ends_with(" x0.250")),
        "{:?}",
        null(&mut h).session
    );
    // A full-velocity launch is the table's again.
    h.state_mut()
        .with_session(|s, cx, _| s.launch_cell_vel(cx, 0, &id, 1.0));
    assert!(null(&mut h)
        .session
        .last()
        .is_some_and(|l| !l.contains(" x")));
}
