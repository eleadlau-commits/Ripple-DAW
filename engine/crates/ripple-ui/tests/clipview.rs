//! The audio clip view (N3) driven as a person would, through the AccessKit tree
//! (egui_kittest): opened by a double-click on an audio clip, switched with the devices by
//! Shift+Tab, closed by Esc; Warp, its mode, tempo, Transpose and Detune, Gain, the fades,
//! Reverse, Detect and Auto-warp, Song tempo; warp markers added (a double-click, Alt+I),
//! dragged, selected, nudged, picked with Alt+arrows and deleted; the Start and End markers;
//! clip envelopes (a point added, dragged, deleted, cleared; Unlinked). Each edit is one
//! ripple-song command, one undo step.

use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::editors::audio::model::ClipInfo;
use ripple_ui::{tokens, Workspace};

const KICK: &str = "i-m-kick";

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    // The clips' overviews, made on background threads, settled first (their late
    // repaints would land mid-`run` on a slow machine).
    h.step();
    assert!(h
        .state_mut()
        .settle_peaks(std::time::Duration::from_secs(30)));
    h.run();
    h
}

fn demo() -> Harness<'static, Workspace> {
    let mut ws = Workspace::demo();
    ws.view.arrange.time.pps = 60.0;
    harness(ws)
}

/// The demo with the Kick open in the clip view.
fn opened() -> Harness<'static, Workspace> {
    let mut h = demo();
    h.state_mut().open_clip(KICK);
    h.run_steps(3);
    h
}

fn info(h: &Harness<'static, Workspace>, id: &str) -> ClipInfo {
    ClipInfo::read(h.state().song(), id).expect("the clip")
}

fn item(h: &Harness<'static, Workspace>, id: &str) -> Value {
    h.state()
        .song()
        .items()
        .iter()
        .find(|i| i.get("id").and_then(Value::as_str) == Some(id))
        .cloned()
        .expect("the item")
}

fn last_label(h: &Harness<'static, Workspace>) -> Option<String> {
    h.state().song().undo_labels().last().cloned()
}

fn centre(h: &Harness<'static, Workspace>, label: &str) -> Pos2 {
    h.get_by_label(label).rect().center()
}

fn button(h: &mut Harness<'static, Workspace>, p: Pos2, pressed: bool, m: Modifiers) {
    h.event_modifiers(
        Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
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

fn double_click(h: &mut Harness<'static, Workspace>, p: Pos2) {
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

fn drag_m(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2, m: Modifiers) {
    h.hover_at(a);
    h.run_steps(1);
    h.event(Event::ModifiersChanged(m));
    button(h, a, true, m);
    h.run_steps(1);
    for i in 1..=4 {
        h.event(Event::PointerMoved(a + (b - a) * (i as f32 / 4.0)));
        h.run_steps(1);
    }
    button(h, b, false, m);
    h.run_steps(1);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}

fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    drag_m(h, a, b, Modifiers::NONE);
}

/// Turns a knob by `dy` points (up: more).
fn turn(h: &mut Harness<'static, Workspace>, label: &str, dy: f32) {
    let p = centre(h, label);
    drag(h, p, p + egui::vec2(0.0, -dy));
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn undo(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND, Key::Z);
}

/// Where rendered second `u` of the open clip is across the waveform, `dy` below its top.
fn wave_at(h: &Harness<'static, Workspace>, u: f64, dy: f32) -> Pos2 {
    let cv = &h.state().clip_view;
    let r = h.get_by_label("Clip waveform").rect();
    egui::pos2(r.min.x + ((u - cv.u0) * cv.pps) as f32, r.min.y + dy)
}

/// Runs frames until `done` (a job off the UI thread), at most `secs`.
fn until(h: &mut Harness<'static, Workspace>, secs: u64, done: impl Fn(&Workspace) -> bool) {
    let t0 = Instant::now();
    while !done(h.state()) {
        assert!(
            t0.elapsed() < Duration::from_secs(secs),
            "timed out: {}",
            h.state().status()
        );
        std::thread::sleep(Duration::from_millis(20));
        h.run_steps(1);
    }
}

/// A click every beat at `bpm` for `secs` seconds, kept with the song and put on track 4.
fn click_track(ws: &mut Workspace, bpm: f64, secs: f64) -> String {
    let n = (secs * 48_000.0) as usize;
    let period = (60.0 / bpm * 48_000.0) as usize;
    let mut l = vec![0f32; n];
    for (i, x) in l.iter_mut().enumerate() {
        let k = i % period;
        if k < 1200 {
            let e = (-(k as f32) / 200.0).exp();
            *x = e * ((k as f32) * 0.35).sin() * 0.9;
        }
    }
    let wav = ripple_ui::clips::peaks::wav_f32(48_000, &[&l, &l]);
    let data = ripple_ui::devices::plugin::base64(&wav);
    ws.apply(
        parse(&format!(
            r#"{{"cmd":"setFile","media":"m-click","file":{{"mime":"audio/wav","data":"{data}"}}}}"#
        ))
        .unwrap(),
    )
    .unwrap();
    let v = ws
        .apply(
            parse(&format!(
                r#"{{"cmd":"addClip","lane":3,"at":0,"media":"m-click","seconds":{secs},"text":"Clicks"}}"#
            ))
            .unwrap(),
        )
        .unwrap();
    v.get("id")
        .and_then(Value::as_str)
        .map(String::from)
        .or_else(|| {
            ws.song()
                .items()
                .iter()
                .rev()
                .find(|i| i.get("text").and_then(Value::as_str) == Some("Clicks"))
                .and_then(|i| i.get("id"))
                .and_then(Value::as_str)
                .map(String::from)
        })
        .expect("the clip's id")
}

#[test]
fn a_double_click_opens_the_clip_view_and_shift_tab_switches_with_the_devices() {
    let mut h = demo();
    assert!(h.query_by_label("Clip waveform").is_none());
    // The Kick: track 1, 0-4 s.
    let lanes = h.get_by_label("Arrangement").rect();
    let a = &h.state().view.arrange;
    let (top, bottom) = a.rows().span(0);
    let p = egui::pos2(
        lanes.min.x + a.time.x(1.5) as f32,
        lanes.min.y + (top + bottom) / 2.0,
    );
    double_click(&mut h, p);
    assert_eq!(h.state().clip_view.open.as_deref(), Some(KICK));
    assert!(h.query_by_label("Clip waveform").is_some());
    assert!(h.query_by_label("Warp mode").is_some());
    assert!(h.query_by_label("Clip start marker").is_some());
    assert!(
        h.query_by_label("Add a device").is_none(),
        "in the devices' place"
    );
    assert!(h
        .get_by_label_contains("Sample: 0:04.000 · 48 kHz")
        .rect()
        .is_positive());
    // Shift+Tab: the devices; again: the clip view.
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(!h.state().clip_view.showing());
    assert!(h.query_by_label("Clip waveform").is_none());
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(h.state().clip_view.showing(), "{}", h.state().status());
    // Esc closes it.
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().clip_view.open.is_none());
    assert!(h.query_by_label("Clip waveform").is_none());
    // A MIDI clip isn't for the clip view.
    h.state_mut()
        .apply(parse(r#"{"cmd":"addMidiClip","lane":3,"at":0,"len":2,"notes":[]}"#).unwrap())
        .unwrap();
    let id = h
        .state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()[0]
        .get("id")
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    // A MIDI clip opens in the piano roll; an audio clip after it in the clip view, closing the
    // roll (one editor at a time), and the other way round.
    h.state_mut().open_clip(&id);
    h.run_steps(2);
    assert!(h.state().clip_view.open.is_none());
    assert!(h.state().roll.showing());
    h.state_mut().open_clip(KICK);
    h.run_steps(2);
    assert!(h.state().clip_view.showing());
    assert!(!h.state().roll.is_open());
    h.state_mut().open_clip(&id);
    h.run_steps(2);
    assert!(h.state().roll.showing());
    assert!(h.state().clip_view.open.is_none());
    // Its × too.
    h.state_mut().open_clip(KICK);
    h.run_steps(2);
    click(&mut h, "Close the clip view");
    assert!(h.state().clip_view.open.is_none());
}

#[test]
fn warp_its_mode_and_tempo_are_each_one_step() {
    let mut h = opened();
    assert!(!info(&h, KICK).warp_on);
    click(&mut h, "Warp");
    assert!(info(&h, KICK).warp_on);
    assert_eq!(last_label(&h).as_deref(), Some("Warp on"));
    undo(&mut h);
    assert!(!info(&h, KICK).warp_on);
    // The mode from its menu.
    click(&mut h, "Warp mode");
    click(&mut h, "Beats");
    assert_eq!(info(&h, KICK).mode, "beats");
    assert_eq!(last_label(&h).as_deref(), Some("Warp mode"));
    // Beats has its transient envelope; Tones has none.
    assert!(h.query_by_label("Transient envelope").is_some());
    turn(&mut h, "Transient envelope", -60.0);
    assert!(info(&h, KICK).envelope < 100.0);
    // Texture: grain and flux.
    h.state_mut().run("warp-mode"); // Tones
    h.run_steps(2);
    assert_eq!(info(&h, KICK).mode, "tones");
    assert!(h.query_by_label("Transient envelope").is_none());
    assert!(h.query_by_label("Clip transpose").is_none());
    click(&mut h, "Warp mode");
    click(&mut h, "Texture");
    turn(&mut h, "Grain size", 30.0);
    assert!(info(&h, KICK).grain > 40.0);
    turn(&mut h, "Flux", 30.0);
    assert!(info(&h, KICK).flux > 0.0);
    // The clip's tempo (Seg. BPM), and back to the song's by a double-click.
    let bpm = info(&h, KICK).bpm;
    turn(&mut h, "Clip tempo", 10.0);
    assert!(info(&h, KICK).bpm > bpm);
    assert_eq!(last_label(&h).as_deref(), Some("Clip tempo"));
    let p = centre(&h, "Clip tempo");
    double_click(&mut h, p);
    assert_eq!(info(&h, KICK).bpm, 120.0);
    // Song tempo: the song follows the clip.
    h.state_mut()
        .apply(parse(r#"{"cmd":"setWarp","id":"i-m-kick","changes":{"bpm":97}}"#).unwrap())
        .unwrap();
    h.run_steps(2);
    click(&mut h, "Song tempo");
    let tempo = h.state().song().room().get("tempo").cloned().unwrap();
    assert_eq!(tempo.get("bpm").and_then(Value::as_f64), Some(97.0));
    assert_eq!(last_label(&h).as_deref(), Some("Tempo from clip"));
    // Ctrl+Alt+W on the selected clip.
    let on = info(&h, KICK).warp_on;
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::W);
    assert_eq!(info(&h, KICK).warp_on, !on);
}

#[test]
fn transpose_and_detune_keep_the_semitones_and_the_cents() {
    let mut h = opened();
    h.state_mut()
        .apply(
            parse(r#"{"cmd":"setWarp","id":"i-m-kick","changes":{"on":true,"mode":"complex"}}"#)
                .unwrap(),
        )
        .unwrap();
    h.run_steps(2);
    turn(&mut h, "Clip transpose", 20.0);
    let tr = info(&h, KICK).transpose;
    assert!(tr >= 1.0 && tr.fract() == 0.0, "{tr}");
    assert_eq!(last_label(&h).as_deref(), Some("Clip transpose"));
    turn(&mut h, "Clip detune", 20.0);
    let tr2 = info(&h, KICK).transpose;
    assert_eq!(tr2.round(), tr.round(), "the semitones stay");
    assert!(tr2 > tr, "{tr} -> {tr2}");
    assert_eq!(last_label(&h).as_deref(), Some("Clip detune"));
    // Complex Pro: formants.
    click(&mut h, "Warp mode");
    click(&mut h, "Complex Pro");
    turn(&mut h, "Formants", -30.0);
    assert!(info(&h, KICK).formants < 100.0);
    undo(&mut h);
    assert_eq!(info(&h, KICK).formants, 100.0);
}

#[test]
fn gain_and_fades() {
    let mut h = opened();
    turn(&mut h, "Clip gain", -40.0);
    let g = info(&h, KICK).gain;
    assert!(g < 1.0, "{g}");
    assert_eq!(last_label(&h).as_deref(), Some("Clip gain"));
    undo(&mut h);
    assert_eq!(info(&h, KICK).gain, 1.0);
    turn(&mut h, "Fade in", 30.0);
    assert!(info(&h, KICK).fade_in > 0.0);
    assert_eq!(last_label(&h).as_deref(), Some("Fade"));
    turn(&mut h, "Fade out", 30.0);
    let c = info(&h, KICK);
    assert!(c.fade_out > 0.0 && c.fade_in > 0.0);
    assert!(c.fade_in + c.fade_out <= c.len + 1e-9);
}

#[test]
fn reverse_keeps_a_reversed_copy_and_plays_it() {
    let mut h = opened();
    let media = info(&h, KICK).media;
    click(&mut h, "Reverse");
    until(&mut h, 30, |ws| {
        ClipInfo::read(ws.song(), KICK).is_some_and(|c| c.reversed)
    });
    let c = info(&h, KICK);
    assert_ne!(c.media, media);
    assert_eq!(c.takes, 2);
    assert!(h.state().song().files().get(&c.media).is_some());
    assert_eq!(last_label(&h).as_deref(), Some("Reverse"));
    undo(&mut h);
    assert!(!info(&h, KICK).reversed);
    assert_eq!(info(&h, KICK).media, media);
    // Ctrl+Alt+R on the selected clip, from the arrangement.
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::R);
    until(&mut h, 30, |ws| {
        ClipInfo::read(ws.song(), KICK).is_some_and(|c| c.reversed)
    });
}

#[test]
fn warp_markers_are_added_dragged_nudged_and_deleted() {
    let mut h = opened();
    h.state_mut()
        .apply(parse(r#"{"cmd":"setWarp","id":"i-m-kick","changes":{"on":true}}"#).unwrap())
        .unwrap();
    h.run_steps(2);
    // A double-click on the waveform: a marker there (and one on the recording's start).
    let p = wave_at(&h, 2.0, 60.0);
    double_click(&mut h, p);
    let c = info(&h, KICK);
    assert_eq!(c.markers.len(), 2, "{:?}", c.markers);
    assert!((c.markers[1].0 - 2.0).abs() < 0.05, "{:?}", c.markers);
    assert_eq!(last_label(&h).as_deref(), Some("Add warp marker"));
    // Dragged a beat later (snapped): the audio before it stretches.
    let b0 = c.markers[1].1;
    let a = centre(&h, "Warp marker 2");
    let to = wave_at(&h, 2.5, 0.0);
    drag(&mut h, a, egui::pos2(to.x, a.y));
    let c = info(&h, KICK);
    assert!(
        (c.markers[1].1 - (b0 + 1.0)).abs() < 1e-6,
        "{:?}",
        c.markers
    );
    assert_eq!(last_label(&h).as_deref(), Some("Move warp marker"));
    // Selected (it was dragged): the arrows move it a grid step, Delete deletes it.
    assert_eq!(h.state().clip_view.sel_marker, Some(1));
    key(&mut h, Modifiers::NONE, Key::ArrowLeft);
    let b1 = info(&h, KICK).markers[1].1;
    assert!(b1 < c.markers[1].1, "{b1}");
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(info(&h, KICK).markers.len(), 1);
    assert_eq!(last_label(&h).as_deref(), Some("Delete warp marker"));
    // Alt+I: one at the playhead.
    h.state_mut().bridge_mut().locate(48_000 * 3);
    h.run_steps(2);
    key(&mut h, Modifiers::ALT, Key::I);
    let c = info(&h, KICK);
    assert_eq!(c.markers.len(), 2);
    assert!((c.markers[1].0 - 3.0).abs() < 0.01, "{:?}", c.markers);
    // Alt+Left and Alt+Right pick them.
    h.state_mut().clip_view.sel_marker = None;
    key(&mut h, Modifiers::ALT, Key::ArrowLeft);
    assert_eq!(h.state().clip_view.sel_marker, Some(1));
    key(&mut h, Modifiers::ALT, Key::ArrowLeft);
    assert_eq!(h.state().clip_view.sel_marker, Some(0));
    key(&mut h, Modifiers::ALT, Key::ArrowRight);
    assert_eq!(h.state().clip_view.sel_marker, Some(1));
    // A double-click on a marker's handle deletes it.
    let p = centre(&h, "Warp marker 2");
    double_click(&mut h, p);
    assert_eq!(info(&h, KICK).markers.len(), 1);
    // Clear.
    click(&mut h, "Clear warp markers");
    assert!(info(&h, KICK).markers.is_empty());
    assert_eq!(last_label(&h).as_deref(), Some("Clear warp markers"));
}

#[test]
fn the_start_and_end_markers_trim_the_clip() {
    let mut h = opened();
    let a = centre(&h, "Clip end marker");
    let to = wave_at(&h, 3.0, 0.0);
    drag(&mut h, a, egui::pos2(to.x - 6.0, a.y));
    let c = info(&h, KICK);
    assert!((c.len - 3.0).abs() < 0.05, "{}", c.len);
    assert_eq!(last_label(&h).as_deref(), Some("Trim clip"));
    let a = centre(&h, "Clip start marker");
    let to = wave_at(&h, 1.0, 0.0);
    drag(&mut h, a, egui::pos2(to.x + 6.0, a.y));
    let c = info(&h, KICK);
    assert!((c.offset - 1.0).abs() < 0.05, "{}", c.offset);
    assert!(
        (c.at - 1.0).abs() < 0.05,
        "the audio stays where it was: {}",
        c.at
    );
    let trim = item(&h, KICK).get("trim").cloned().unwrap();
    assert!((trim.get("end").and_then(Value::as_f64).unwrap() - 3.0).abs() < 0.05);
}

#[test]
fn clip_envelopes_points_added_dragged_and_deleted() {
    let mut h = opened();
    click(&mut h, "Clip volume");
    assert_eq!(h.state().clip_view.env_key, Some("gain"));
    // A click: a point there.
    let p = wave_at(&h, 1.0, 80.0);
    click_at(&mut h, p);
    let c = info(&h, KICK);
    let pts = c.envelope("gain");
    assert_eq!(pts.len(), 1);
    assert!((pts[0].s - 1.0).abs() < 0.05);
    assert!(pts[0].v < 1.0);
    assert_eq!(last_label(&h).as_deref(), Some("Clip envelope"));
    // Another, then the first dragged.
    let q = wave_at(&h, 3.0, 40.0);
    click_at(&mut h, q);
    assert_eq!(info(&h, KICK).envelope("gain").len(), 2);
    let pt = info(&h, KICK).envelope("gain")[0].clone();
    let r = h.get_by_label("Clip waveform").rect();
    let y = r.bottom()
        - 6.0
        - (r.height() - 12.0) * ripple_ui::editors::audio::model::env_y("gain", pt.v) as f32;
    let from = egui::pos2(wave_at(&h, pt.s, 0.0).x, y);
    drag(&mut h, from, from + egui::vec2(20.0, -30.0));
    let moved = info(&h, KICK).envelope("gain")[0].clone();
    assert!(moved.s > pt.s && moved.v > pt.v, "{pt:?} -> {moved:?}");
    // Delete takes the selected point.
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(info(&h, KICK).envelope("gain").len(), 1);
    assert!(
        ClipInfo::read(h.state().song(), KICK).is_some(),
        "Delete took the point, not the clip"
    );
    assert_eq!(last_label(&h).as_deref(), Some("Delete envelope point"));
    // Unlinked, then linked again.
    click(&mut h, "Unlinked envelopes");
    assert!(info(&h, KICK).env_loop.is_some());
    assert!(h.query_by_label("Unlinked envelope length").is_some());
    click(&mut h, "Unlinked envelopes");
    assert!(info(&h, KICK).env_loop.is_none());
    // Pan, then Clear.
    click(&mut h, "Clip pan");
    assert_eq!(h.state().clip_view.env_key, Some("pan"));
    let p = wave_at(&h, 2.0, 30.0);
    click_at(&mut h, p);
    assert!(info(&h, KICK).envelope("pan")[0].v > 0.0, "right of centre");
    click(&mut h, "Clear envelope");
    assert!(info(&h, KICK).envelope("pan").is_empty());
    // Alt+E opens the clip view on the selected clip's envelopes.
    key(&mut h, Modifiers::NONE, Key::Escape);
    h.state_mut().view.arrange.sel.only(KICK);
    key(&mut h, Modifiers::ALT, Key::E);
    assert!(h.state().clip_view.showing());
    assert_eq!(h.state().clip_view.env_key, Some("pan"));
}

#[test]
fn detect_and_auto_warp_find_the_beat() {
    let mut ws = Workspace::demo();
    let id = click_track(&mut ws, 100.0, 40.0);
    let mut h = harness(ws);
    h.state_mut().open_clip(&id);
    h.run_steps(2);
    click(&mut h, "Detect tempo");
    until(&mut h, 120, |ws| {
        ClipInfo::read(ws.song(), &id).is_some_and(|c| c.warp_on)
    });
    let c = info(&h, &id);
    assert!((c.bpm - 100.0).abs() < 2.0, "{}", c.bpm);
    assert_eq!(last_label(&h).as_deref(), Some("Detect tempo"));
    click(&mut h, "Auto-warp");
    until(&mut h, 120, |ws| {
        ClipInfo::read(ws.song(), &id).is_some_and(|c| !c.markers.is_empty())
    });
    let c = info(&h, &id);
    assert!(
        c.markers.len() >= 8,
        "a marker on each bar: {}",
        c.markers.len()
    );
    assert_eq!(last_label(&h).as_deref(), Some("Auto-warp"));
}

#[test]
fn the_view_zooms_and_scrolls_round_the_pointer() {
    let mut h = opened();
    let (u0, pps) = (h.state().clip_view.u0, h.state().clip_view.pps);
    let p = wave_at(&h, 2.0, 40.0);
    h.hover_at(p);
    h.run_steps(1);
    h.event(Event::Zoom(2.0));
    h.run_steps(2);
    let cv = &h.state().clip_view;
    assert!(!cv.fit);
    assert!((cv.pps - pps * 2.0).abs() < 1e-6);
    // What was under the pointer still is.
    let under = cv.u0 + (p.x - cv.wave_rect.min.x) as f64 / cv.pps;
    assert!((under - 2.0).abs() < 0.01, "{under}");
    assert!(cv.u0 > u0);
}

#[test]
fn the_groove_menu_sets_and_commits_a_clip_groove() {
    let mut h = opened();
    // Off while warp is off: Commit is not offered.
    click(&mut h, "Warp");
    assert!(info(&h, KICK).warp_on);
    click(&mut h, "Clip groove");
    assert!(h.query_by_label("Groove menu").is_some() || h.query_by_label("No groove").is_some());
    click(&mut h, "Swing 16ths 58%");
    assert_eq!(info(&h, KICK).groove.as_deref(), Some("swing16-58"));
    assert_eq!(last_label(&h).as_deref(), Some("Groove"));
    let markers = info(&h, KICK).markers.len();
    // Commit: warp markers where the groove plays the transients, the groove taken off.
    click(&mut h, "Commit groove");
    until(&mut h, 60, |ws| {
        ClipInfo::read(ws.song(), KICK).is_some_and(|c| c.groove.is_none())
    });
    assert_eq!(last_label(&h).as_deref(), Some("Commit groove"));
    assert!(
        info(&h, KICK).markers.len() > markers,
        "markers at the hits"
    );
    // Back to none from the menu.
    undo(&mut h);
    assert!(info(&h, KICK).groove.is_some());
    click(&mut h, "Clip groove");
    click(&mut h, "No groove");
    assert!(info(&h, KICK).groove.is_none());
    assert_eq!(last_label(&h).as_deref(), Some("No groove"));
}

#[test]
fn a_new_warp_marker_snaps_to_a_transient_once_zoomed_in() {
    let mut h = opened();
    click(&mut h, "Warp");
    // The recording's transients, found off the UI thread.
    until(&mut h, 60, |ws| ws.clip_view.hits.is_some());
    let media = info(&h, KICK).media.clone();
    // A transient of our own at 1.3 s, so the test doesn't hang on the detector.
    h.state_mut().clip_view.hits = Some((media, std::sync::Arc::new(vec![0.5, 1.3, 2.5])));
    h.state_mut().clip_view.pps = 200.0;
    h.state_mut().clip_view.u0 = 1.0;
    h.run_steps(2);
    assert!(
        h.query_by_label("Transients").is_some(),
        "ticks once zoomed in"
    );
    // A double-click 4 points off the transient: the marker lands on it.
    let p = wave_at(&h, 1.3, 60.0) + egui::vec2(4.0, 0.0);
    double_click(&mut h, p);
    let c = info(&h, KICK);
    assert!(
        c.markers.iter().any(|m| (m.0 - 1.3).abs() < 1e-4),
        "{:?}",
        c.markers.iter().map(|m| m.0).collect::<Vec<_>>()
    );
    assert_eq!(last_label(&h).as_deref(), Some("Add warp marker"));
    // Far from any: where it was double-clicked.
    let p = wave_at(&h, 1.8, 60.0);
    double_click(&mut h, p);
    let c = info(&h, KICK);
    assert!(c.markers.iter().any(|m| (m.0 - 1.8).abs() < 0.02));
}
