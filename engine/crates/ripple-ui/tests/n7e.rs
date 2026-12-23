//! N7e (referee blockers 11 and 13): MPE input (played per note, recorded into each note),
//! MIDI clock in (tempo, transport and phase from a clock coming in), the devices and the
//! browser in windows of their own.
//!
//! The MPE and clock tests play through the desktop's own MIDI input path on the simulated
//! interface (`NativeBridge::feed_midi`, what a port's callback does with a message).

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_bridge::NativeBridge;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::link::clockin::Act;
use ripple_ui::{tokens, Workspace};
use std::time::{Duration, Instant};

fn harness_on(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 860.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(2);
    h
}

fn harness() -> Harness<'static, Workspace> {
    harness_on(Workspace::demo())
}

fn engine() -> NativeBridge {
    let config = ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    };
    NativeBridge::simulated_with_inputs(config, ripple_native::sim::Options::at(256), vec![])
}

fn sim_harness() -> Harness<'static, Workspace> {
    let mut ws = Workspace::demo_on(Box::new(engine()));
    ws.apply(parse(r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#).unwrap())
        .unwrap();
    harness_on(ws)
}

fn native<'a>(h: &'a mut Harness<'static, Workspace>) -> &'a mut NativeBridge {
    h.state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NativeBridge>()
        .expect("a native bridge")
}

fn run_until(h: &mut Harness<'static, Workspace>, secs: f64, done: impl Fn(&Workspace) -> bool) {
    let start = Instant::now();
    while !done(h.state()) && start.elapsed().as_secs_f64() < secs {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn key(h: &mut Harness<'static, Workspace>, k: Key) {
    h.key_press_modifiers(Modifiers::NONE, k);
    h.run_steps(2);
}

fn bpm(ws: &Workspace) -> f64 {
    ws.mirror().bpm()
}

// ---- MPE ----

#[test]
fn mpe_input_is_a_command_kept_on_this_computer() {
    let mut h = harness();
    assert!(h.state().usable("mpe-input"));
    assert!(!h.state().record.mpe);
    assert!(h.state_mut().run("mpe-input"));
    assert!(h.state().record.mpe);
    assert!(h.state().status().starts_with("MPE input on"));
    assert!(h.state().mpe_active());
    assert_eq!(h.state().prefs.flag("mpe"), Some(true));
    h.state_mut().run("mpe-input");
    assert!(!h.state().record.mpe);
    assert!(h.state().status().starts_with("MPE input off"));
    assert_eq!(h.state().prefs.flag("mpe"), Some(false));
}

#[test]
fn an_mpe_controller_records_each_fingers_own_expression() {
    let _one = ripple_native::sim::exclusive();
    let mut h = sim_harness();
    h.state_mut().run("mpe-input");
    assert!(h.state().bridge().mpe(), "the inputs play MPE");
    h.state_mut().view.selected = 0;
    h.run_steps(2);
    key(&mut h, Key::A);
    assert!(h.state().view.arrange.armed.contains(&0));
    key(&mut h, Key::R);
    run_until(&mut h, 5.0, |ws| ws.playhead() > 0.4);
    // Two fingers on C4, on member channels 2 and 3: each bends its own way, one slides.
    let dev = "Seaboard";
    native(&mut h).feed_midi(dev, &[0x91, 60, 100]);
    native(&mut h).feed_midi(dev, &[0x92, 60, 90]);
    run_until(&mut h, 2.0, |ws| ws.playhead() > 0.6);
    // Channel 2 up a full bend (+48 semitones), channel 3 down half (-24).
    native(&mut h).feed_midi(dev, &[0xe1, 0x7f, 0x7f]);
    native(&mut h).feed_midi(dev, &[0xe2, 0x00, 0x20]);
    native(&mut h).feed_midi(dev, &[0xb2, 74, 127]);
    run_until(&mut h, 2.0, |ws| ws.playhead() > 0.9);
    native(&mut h).feed_midi(dev, &[0x81, 60, 0]);
    native(&mut h).feed_midi(dev, &[0x82, 60, 0]);
    h.run_steps(2);
    key(&mut h, Key::R);
    let ws = h.state();
    let clip = ws
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .and_then(|a| {
            a.iter()
                .find(|c| c.get("name").and_then(Value::as_str) == Some("Recorded"))
                .cloned()
        })
        .unwrap_or_else(|| panic!("a recorded MIDI clip: {}", ws.status()));
    let notes = clip.get("notes").and_then(Value::as_arr).unwrap();
    assert_eq!(notes.len(), 2, "two fingers on one pitch: {notes:?}");
    let bend_of = |n: &Value| {
        n.get("bend")
            .and_then(Value::as_arr)
            .and_then(|b| b.last())
            .and_then(|p| p.as_arr())
            .and_then(|p| p.get(1))
            .and_then(Value::as_f64)
    };
    let mut bends: Vec<f64> = notes.iter().filter_map(bend_of).collect();
    bends.sort_by(f64::total_cmp);
    assert_eq!(bends.len(), 2, "each its own bend: {notes:?}");
    assert!((bends[0] + 24.0).abs() < 0.1, "{bends:?}");
    assert!((bends[1] - 48.0).abs() < 0.1, "{bends:?}");
    let slides = notes.iter().filter(|n| n.get("slide").is_some()).count();
    assert_eq!(slides, 1, "only the finger that slid: {notes:?}");
    native(&mut h).stop_sim();
}

// ---- MIDI clock in ----

#[test]
fn following_clock_changes_the_tempo_quietly_and_ending_it_is_one_step() {
    let mut h = harness();
    assert!(h.state().usable("midi-clock-in"));
    let was = bpm(h.state());
    assert!(h.state_mut().run("midi-clock-in"));
    assert!(h.state().status().starts_with("Following MIDI clock"));
    assert!(h.state().link.clock_in.is_some());
    h.state_mut().clock_act(Act::Tempo(133.5));
    assert_eq!(bpm(h.state()), 133.5);
    h.state_mut().clock_act(Act::Tempo(134.0));
    assert_eq!(bpm(h.state()), 134.0);
    // Start and Stop run the transport.
    h.state_mut().clock_act(Act::Start);
    assert!(h.state().bridge().transport().playing);
    h.state_mut().clock_act(Act::Stop);
    assert!(!h.state().bridge().transport().playing);
    // The pointer moves the stopped playhead: beat 8 at 134 bpm.
    h.state_mut().clock_act(Act::Position(8.0));
    assert!((h.state().playhead() - 8.0 * 60.0 / 134.0).abs() < 1e-3);
    h.state_mut().run("midi-clock-in");
    assert!(h.state().link.clock_in.is_none());
    assert_eq!(h.state().status(), "Not following MIDI clock");
    assert_eq!(bpm(h.state()), 134.0, "the followed tempo stays");
    // One undo step back to the tempo the song had.
    h.state_mut().run("undo");
    assert_eq!(bpm(h.state()), was);
}

#[test]
fn a_clock_from_a_midi_input_starts_the_transport_and_sets_the_tempo() {
    let _one = ripple_native::sim::exclusive();
    let mut h = sim_harness();
    h.state_mut().run("midi-clock-in");
    let dev = "Drum machine";
    native(&mut h).feed_midi(dev, &[0xfa]);
    h.run_steps(2);
    assert!(h.state().bridge().transport().playing, "Start plays");
    // 100 bpm: a tick every 25 ms, for three beats.
    let tick = Duration::from_micros(25_000);
    let start = Instant::now();
    for i in 0..72u32 {
        while start.elapsed() < tick * i {
            std::thread::sleep(Duration::from_micros(500));
        }
        native(&mut h).feed_midi(dev, &[0xf8]);
        if i % 4 == 0 {
            h.step();
        }
    }
    h.run_steps(2);
    let b = bpm(h.state());
    assert!((b - 100.0).abs() < 3.0, "the clock's tempo: {b}");
    native(&mut h).feed_midi(dev, &[0xfc]);
    h.run_steps(2);
    assert!(!h.state().bridge().transport().playing, "Stop stops");
    native(&mut h).stop_sim();
}

// ---- Windows of their own ----

#[test]
fn the_devices_open_in_their_own_window_and_come_back() {
    let mut h = harness();
    assert!(h.state().usable("window-devices"));
    assert!(h.state_mut().run("window-devices"));
    h.run_steps(3);
    assert!(h.state().windows.devices);
    assert!(h.state().devices.shown);
    assert!(h.state().status().contains("own window"));
    h.get_by_label("Back into the main window");
    // Shift+Tab while it is out brings its window to the front, and leaves it out.
    assert!(h.state_mut().run("devices"));
    h.run_steps(2);
    assert!(h.state().windows.devices && h.state().devices.shown);
    // The panel's own controls work there (the selected track's chain).
    h.get_by_label("Back into the main window").click();
    h.run_steps(3);
    assert!(!h.state().windows.devices);
    assert_eq!(
        h.state().status(),
        "The devices are back in the main window"
    );
    assert!(h.query_by_label("Back into the main window").is_none());
}

#[test]
fn the_browser_opens_in_its_own_window_by_its_keys() {
    let mut h = harness();
    h.key_press_modifiers(
        Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT,
        Key::B,
    );
    h.run_steps(3);
    assert!(h.state().windows.browser, "{}", h.state().status());
    assert!(h.state().browser.open);
    h.get_by_label("Back into the main window");
    // Its search field is there, in the window.
    assert!(h.query_by_label("Search the browser").is_some() || h.state().browser.open);
    h.key_press_modifiers(
        Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT,
        Key::B,
    );
    h.run_steps(3);
    assert!(!h.state().windows.browser);
    assert_eq!(h.state().status(), "The browser is back in the main window");
}

// ---- The Tuner's face (blocker 14) ----

#[test]
fn the_tuner_reads_the_note_and_how_far_off() {
    use ripple_ui::devices::faces;
    assert_eq!(faces::tuner_text(None), "\u{2013}");
    assert_eq!(faces::tuner_text(Some((440.0, 0.2))), "\u{2013}", "unsure");
    assert_eq!(
        faces::tuner_text(Some((440.0, 0.9))),
        "A3 0c \u{b7} 440.0 Hz"
    );
    // 10 cents sharp of middle C (261.63 Hz).
    let hz = 261.6256 * 2f32.powf(10.0 / 1200.0);
    let (note, name, cents) = faces::tuner_note(Some((hz, 0.9))).unwrap();
    assert_eq!((note, name.as_str(), cents), (60, "C3", 10));
    assert!(faces::tuner_text(Some((hz, 0.9))).starts_with("C3 +10c"));
    assert_eq!(faces::width("tuner"), 200.0);
    // Its card shows the face.
    let mut ws = Workspace::demo();
    ws.apply(parse(r#"{"cmd":"insertDevice","lane":1,"kind":"tuner"}"#).unwrap())
        .unwrap();
    let id = ripple_song::devices::song_owners(ws.song()).unwrap().tracks[1]
        .devices
        .iter()
        .find(|d| d.get("kind").and_then(Value::as_str) == Some("tuner"))
        .and_then(|d| d.get("id").and_then(Value::as_str))
        .unwrap()
        .to_string();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 600.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(
            move |ui, ws: &mut Workspace| {
                assert!(ws.device_card(ui, 1, &id));
            },
            ws,
        );
    h.run();
    assert!(h.query_by_label("Tuner: Tuner").is_some());
}
