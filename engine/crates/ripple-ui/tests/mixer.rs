//! The mixer driven as a person would, through the AccessKit tree (egui_kittest): opened and
//! closed (Q, Alt+M, Ctrl+Alt+M), a fader dragged (heard while it moves, one undo step at the
//! let-go), the volume, pan and a send turned (dials and sliders), P, the track activator,
//! Solo, Arm, Unsolo all, the routes (Audio To, Audio From, its tap), the monitor switch,
//! Track Delay typed, the crossfader's sides and the master's crossfader, Configure Mixer's
//! sections (right-click, Hide Section, Show All), the strips' width, the returns hidden and
//! shown, a return added, a strip clicked (its devices), the meters, its own window
//! (Ctrl+Alt+Shift+M). Each edit is one ripple-song command, undone with Ctrl+Z.

use egui::{Key, Modifiers, Pos2, Rect};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::automation::{MASTER_LANE, RETURN_LANE};
use ripple_ui::bridge::{LiveTarget, Meters, NullBridge};
use ripple_ui::{tokens, Workspace};
#[allow(unused_imports)]
use NodeT as _;

fn workspace() -> Workspace {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    // A group of tracks 3 and 4 (lane 2 is the group).
    ws.apply(parse(r#"{"cmd":"groupTracks","lanes":[2,3]}"#).unwrap())
        .unwrap();
    ws
}

fn harness_of(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

fn harness() -> Harness<'static, Workspace> {
    harness_of(workspace())
}

/// The mixer open (Q).
fn open(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::NONE, Key::Q);
    assert!(h.state().mixer.open);
    assert!(h.query_by_label("Mixer").is_some());
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

/// A track strip's AccessKit name.
fn strip(h: &mut Harness<'static, Workspace>, lane: usize) -> String {
    let name = h.state_mut().tracks()[lane].name.clone();
    format!("Mixer strip {} {name}", lane + 1)
}

/// Where control `ctl` of strip `label` is.
fn at(h: &Harness<'static, Workspace>, label: &str, ctl: &str) -> Rect {
    h.get_by_label(label).get_by_label(ctl).rect()
}

fn button(
    h: &mut Harness<'static, Workspace>,
    p: Pos2,
    b: egui::PointerButton,
    pressed: bool,
    m: Modifiers,
) {
    h.event_modifiers(
        egui::Event::PointerButton {
            pos: p,
            button: b,
            pressed,
            modifiers: m,
        },
        m,
    );
}

fn click_at(h: &mut Harness<'static, Workspace>, p: Pos2, b: egui::PointerButton) {
    h.hover_at(p);
    h.run_steps(1);
    button(h, p, b, true, Modifiers::NONE);
    h.run_steps(1);
    button(h, p, b, false, Modifiers::NONE);
    h.run_steps(2);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str, ctl: &str) {
    let p = at(h, label, ctl).center();
    click_at(h, p, egui::PointerButton::Primary);
}

fn click_label(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = h.get_by_label(label).rect().center();
    click_at(h, p, egui::PointerButton::Primary);
}

/// Presses at `a`, moves to `b` in steps, and (when `let_go`) lets go there.
fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2, let_go: bool) {
    h.hover_at(a);
    h.run_steps(1);
    button(h, a, egui::PointerButton::Primary, true, Modifiers::NONE);
    h.run_steps(1);
    for i in 1..=4 {
        h.event(egui::Event::PointerMoved(a + (b - a) * (i as f32 / 4.0)));
        h.run_steps(1);
    }
    if let_go {
        button(h, b, egui::PointerButton::Primary, false, Modifiers::NONE);
        h.run_steps(2);
    }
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

fn null<'a>(h: &'a Harness<'static, Workspace>) -> &'a NullBridge {
    h.state()
        .bridge()
        .as_any()
        .downcast_ref::<NullBridge>()
        .unwrap()
}

/// Track `lane`'s field `k` as the song saves it (normalised: setTrack's rules).
fn track(h: &Harness<'static, Workspace>, lane: usize, k: &str) -> Value {
    let room = h.state().song().room();
    let saved = room
        .get("tracks")
        .and_then(Value::as_arr)
        .and_then(|l| {
            l.iter()
                .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
        })
        .cloned();
    ripple_song::tracks::track_field(saved.as_ref(), lane, k)
}

fn undo(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND, Key::Z);
}

#[test]
fn q_alt_m_and_ctrl_alt_m_open_and_close_it() {
    let mut h = harness();
    assert!(h.query_by_label("Mixer").is_none());
    assert!(h.query_by_label("Arrangement").is_some());
    open(&mut h);
    assert!(h.query_by_label("Arrangement").is_none(), "in its place");
    let s0 = strip(&mut h, 0);
    assert!(h.query_by_label(&s0).is_some());
    assert!(h.query_by_label("Mixer strip A Reverb").is_some());
    assert!(h.query_by_label("Mixer strip Master").is_some());
    key(&mut h, Modifiers::NONE, Key::Q);
    assert!(!h.state().mixer.open);
    assert!(h.query_by_label("Arrangement").is_some());
    key(&mut h, Modifiers::ALT, Key::M);
    assert!(h.state().mixer.open);
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::M);
    assert!(!h.state().mixer.open);
}

#[test]
fn a_fader_is_heard_while_it_moves_and_is_one_step_at_the_let_go() {
    let mut h = harness();
    open(&mut h);
    let s = strip(&mut h, 0);
    let before = track(&h, 0, "gain").as_f64().unwrap();
    let steps = h.state().song().undo_labels().len();
    let r = at(&h, &s, "Volume");
    let thumb = egui::pos2(
        r.min.x + 8.0,
        r.min.y + 8.0 + (1.0 - 0.84) * (r.height() - 16.0),
    );
    drag(&mut h, thumb, thumb + egui::vec2(0.0, 60.0), false);
    let lives = null(&h)
        .lives
        .iter()
        .filter(|(t, _)| *t == LiveTarget::Gain(0))
        .count();
    assert!(lives >= 2, "heard while it moves: {lives}");
    assert_eq!(
        track(&h, 0, "gain").as_f64().unwrap(),
        before,
        "not set until let go"
    );
    button(
        &mut h,
        thumb + egui::vec2(0.0, 60.0),
        egui::PointerButton::Primary,
        false,
        Modifiers::NONE,
    );
    h.run_steps(2);
    let after = track(&h, 0, "gain").as_f64().unwrap();
    assert!(after < before * 0.7, "{after} < {before}");
    assert_eq!(
        h.state().song().undo_labels().len(),
        steps + 1,
        "one undo step"
    );
    undo(&mut h);
    assert_eq!(track(&h, 0, "gain").as_f64().unwrap(), before);
    // A double-click puts it at 0 dB.
    let r = at(&h, &s, "Volume");
    double_click(&mut h, r.center());
    assert!((track(&h, 0, "gain").as_f64().unwrap() - 1.0).abs() < 1e-9);
}

#[test]
fn volume_pan_and_a_send_turn_and_p_toggles() {
    let mut h = harness();
    open(&mut h);
    let s = strip(&mut h, 1);
    // The volume box: up 40 points is +10 dB at most (clamped to +6).
    let r = at(&h, &s, "Volume value");
    drag(&mut h, r.center(), r.center() - egui::vec2(0.0, 12.0), true);
    let g = track(&h, 1, "gain").as_f64().unwrap();
    assert!(g > 1.3, "{g}");
    // Pan: sideways.
    let r = at(&h, &s, "Pan");
    drag(&mut h, r.center(), r.center() - egui::vec2(40.0, 0.0), true);
    assert!(null(&h).lives.iter().any(|(t, _)| *t == LiveTarget::Pan(1)));
    let p = track(&h, 1, "pan").as_f64().unwrap();
    assert!((p + 0.4).abs() < 1e-9, "{p}");
    // Send A: up from none.
    let r = at(&h, &s, "Send A Reverb");
    drag(
        &mut h,
        r.center(),
        r.center() - egui::vec2(0.0, 200.0),
        true,
    );
    assert!(null(&h)
        .lives
        .iter()
        .any(|(t, _)| *t == LiveTarget::Send { lane: 1, send: 0 }));
    let sends = track(&h, 1, "sends");
    let a = sends.as_arr().unwrap()[0].as_f64().unwrap();
    assert!(a > 0.0, "{sends:?}");
    undo(&mut h);
    assert_eq!(
        track(&h, 1, "sends").as_arr().unwrap()[0].as_f64(),
        Some(0.0)
    );
    click(&mut h, &s, "Send A before the fader");
    assert_eq!(
        track(&h, 1, "sendsPre").as_arr().unwrap()[0],
        Value::Bool(true)
    );
    // Sends as sliders (the palette's command): dragged sideways.
    h.state_mut().run("mixer-sends-sliders");
    h.run_steps(2);
    assert!(h.state().mixer.view.sliders);
    let r = at(&h, &s, "Send B Delay");
    drag(
        &mut h,
        r.left_center() + egui::vec2(2.0, 0.0),
        r.right_center(),
        true,
    );
    let b = track(&h, 1, "sends").as_arr().unwrap()[1].as_f64().unwrap();
    assert!(b > 0.5, "{b}");
}

#[test]
fn activator_solo_arm_and_unsolo_all() {
    let mut h = harness();
    open(&mut h);
    let s = strip(&mut h, 0);
    click(&mut h, &s, "Track on");
    assert_eq!(track(&h, 0, "mute"), Value::Bool(true));
    click(&mut h, &s, "Solo");
    assert_eq!(track(&h, 0, "solo"), Value::Bool(true));
    click(&mut h, "Mixer strip A Reverb", "Solo");
    click(&mut h, &s, "Arm");
    assert!(h.state().view.arrange.armed.contains(&0));
    assert!(null(&h).armed.contains_key(&0));
    let steps = h.state().song().undo_labels().len();
    click(&mut h, "Mixer strip Master", "Unsolo all");
    assert_eq!(track(&h, 0, "solo"), Value::Bool(false));
    let m = ripple_ui::mixer::model::Model::of(h.state().song());
    assert!(!m.soloed, "the return too");
    assert_eq!(h.state().song().undo_labels().len(), steps + 1, "one step");
    undo(&mut h);
    assert_eq!(track(&h, 0, "solo"), Value::Bool(true));
    // Groups have no Arm.
    let g = strip(&mut h, 2);
    assert!(h.get_by_label(&g).query_by_label("Arm").is_none());
}

#[test]
fn routes_audio_to_audio_from_its_tap_and_monitor() {
    let mut h = harness();
    open(&mut h);
    let s = strip(&mut h, 0);
    let group = h.state_mut().tracks()[2].name.clone();
    click(&mut h, &s, "Audio To");
    assert!(h.query_by_label("Route menu").is_some());
    click_label(&mut h, &group);
    assert_eq!(track(&h, 0, "output"), Value::Num(2.0));
    assert!(h.query_by_label("Route menu").is_none());
    undo(&mut h);
    assert_eq!(track(&h, 0, "output"), Value::Null);
    // Audio From another track, then its tap.
    let t1 = format!("2 {}", h.state_mut().tracks()[1].name);
    click(&mut h, &s, "Audio From");
    click_label(&mut h, &t1);
    assert_eq!(track(&h, 0, "input").get("from"), Some(&Value::Num(1.0)));
    click(&mut h, &s, "Audio From tap");
    click_label(&mut h, "Pre FX");
    assert_eq!(
        track(&h, 0, "input").get("tap").and_then(Value::as_str),
        Some("pre")
    );
    // Back to the interface's input 1+2.
    click(&mut h, &s, "Audio From");
    click_label(&mut h, "In 1+2");
    let i = track(&h, 0, "input");
    assert_eq!(i.get("from"), Some(&Value::Null));
    assert_eq!(i.get("stereo"), Some(&Value::Bool(true)));
    // Escape closes a menu.
    click(&mut h, &s, "Audio To");
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Route menu").is_none());
    // The monitor switch.
    click(&mut h, &s, "Monitor In");
    assert_eq!(track(&h, 0, "monitor").as_str(), Some("in"));
}

#[test]
fn track_delay_is_typed_and_its_unit_switches() {
    let mut h = harness();
    open(&mut h);
    let s = strip(&mut h, 1);
    click(&mut h, &s, "Track Delay");
    // Select what is there and type over it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.event(egui::Event::Text("12.5".into()));
    h.run_steps(1);
    key(&mut h, Modifiers::NONE, Key::Enter);
    let saved = |h: &Harness<'static, Workspace>| {
        h.state()
            .song()
            .room()
            .get("tracks")
            .and_then(Value::as_arr)
            .and_then(|l| {
                l.iter()
                    .find(|t| t.get("lane").and_then(Value::as_f64) == Some(1.0))
                    .and_then(|t| t.get("trackDelay").and_then(Value::as_f64))
            })
    };
    assert_eq!(saved(&h), Some(12.5));
    assert!(!h.state().mixer.typing());
    // In samples: 600 at 48 kHz.
    click(&mut h, &s, "Show Track Delays in samples");
    assert!(h.state().mixer.view.samples);
    let v = h.get_by_label(&s).get_by_label("Track Delay").value();
    assert_eq!(v.as_deref(), Some("600"));
    undo(&mut h);
    assert_eq!(saved(&h), None);
}

#[test]
fn the_crossfader_sides_and_the_master_crossfader() {
    let mut h = harness();
    open(&mut h);
    let s = strip(&mut h, 0);
    click(&mut h, &s, "Crossfader A");
    assert_eq!(track(&h, 0, "xfade").as_str(), Some("A"));
    click(&mut h, &s, "Crossfader B");
    assert_eq!(track(&h, 0, "xfade").as_str(), Some("B"));
    click(&mut h, &s, "Crossfader B");
    assert_eq!(track(&h, 0, "xfade"), Value::Null);
    let r = at(&h, "Mixer strip Master", "Crossfader");
    drag(&mut h, r.center(), r.right_center(), true);
    assert!(null(&h)
        .lives
        .iter()
        .any(|(t, _)| *t == LiveTarget::Crossfader));
    let x = h
        .state()
        .song()
        .room()
        .get("master")
        .and_then(|m| m.get("crossfader"))
        .and_then(Value::as_f64)
        .unwrap();
    assert!(x > 0.5, "{x}");
}

#[test]
fn configure_mixer_hides_and_shows_sections() {
    let mut h = harness();
    open(&mut h);
    let s = strip(&mut h, 0);
    assert!(h.get_by_label(&s).query_by_label("Send A Reverb").is_some());
    // Right-click on a send: Hide Section (Sends).
    let p = at(&h, &s, "Send A Reverb").center();
    click_at(&mut h, p, egui::PointerButton::Secondary);
    assert!(h.query_by_label("Mixer menu").is_some());
    click_label(&mut h, "Hide Section (Sends)");
    assert!(!h.state().mixer.view.shows("sends"));
    assert!(h.get_by_label(&s).query_by_label("Send A Reverb").is_none());
    // The palette's Configure Mixer: In/Out off, then Show All.
    h.state_mut().run("configure-mixer");
    h.run_steps(2);
    click_label(&mut h, "In/Out");
    assert!(h.get_by_label(&s).query_by_label("Audio To").is_none());
    h.state_mut().run("configure-mixer");
    h.run_steps(2);
    click_label(&mut h, "Show All");
    assert!(h.get_by_label(&s).query_by_label("Audio To").is_some());
    assert!(h.get_by_label(&s).query_by_label("Send A Reverb").is_some());
}

#[test]
fn the_strips_width_is_dragged_and_reset() {
    let mut h = harness();
    open(&mut h);
    let w0 = h.state().mixer.view.width;
    let r = h.get_by_label("Strip width").rect();
    drag(&mut h, r.center(), r.center() + egui::vec2(30.0, 0.0), true);
    let w = h.state().mixer.view.width;
    assert!((w - (w0 + 30.0)).abs() < 1.5, "{w}");
    let s = strip(&mut h, 0);
    assert!((h.get_by_label(&s).rect().width() - w).abs() < 1.0);
    let r = h.get_by_label("Strip width").rect();
    double_click(&mut h, r.center());
    assert_eq!(h.state().mixer.view.width, w0);
}

#[test]
fn returns_hidden_shown_and_added() {
    let mut h = harness();
    open(&mut h);
    assert!(h.query_by_label("Mixer strip A Reverb").is_some());
    key(
        &mut h,
        Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT,
        Key::H,
    );
    assert!(h.query_by_label("Mixer strip A Reverb").is_none());
    click_label(&mut h, "Show return tracks");
    assert!(h.query_by_label("Mixer strip A Reverb").is_some());
    let n = ripple_ui::mixer::model::Model::of(h.state().song())
        .returns
        .len();
    click_label(&mut h, "Add return track");
    let m = ripple_ui::mixer::model::Model::of(h.state().song());
    assert_eq!(m.returns.len(), n + 1);
}

#[test]
fn a_click_on_a_strip_shows_its_devices() {
    let mut h = harness();
    open(&mut h);
    let s = strip(&mut h, 1);
    click_label(&mut h, &s);
    assert_eq!(h.state().view.selected, 1);
    assert_eq!(h.state().view.arrange.row, None);
    click_label(&mut h, "Mixer strip A Reverb");
    assert_eq!(h.state().view.arrange.row, Some(RETURN_LANE));
    click_label(&mut h, "Mixer strip Master");
    assert_eq!(h.state().view.arrange.row, Some(MASTER_LANE));
}

#[test]
fn the_meters_follow_the_engine() {
    let mut ws = workspace();
    {
        let b = ws
            .bridge_mut()
            .as_any_mut()
            .downcast_mut::<NullBridge>()
            .unwrap();
        b.levels = Meters {
            tracks: vec![0.5, 0.0, 1.0],
            returns: vec![0.25],
            master: [0.5, 0.5],
            ..Meters::default()
        };
    }
    let mut h = harness_of(ws);
    open(&mut h);
    h.run_steps(10);
    let s = strip(&mut h, 0);
    let lv = h.get_by_label(&s).get_by_label("Level").value();
    assert_eq!(lv.as_deref(), Some("-6.0 dB"));
    let s1 = strip(&mut h, 1);
    let lv = h.get_by_label(&s1).get_by_label("Level").value();
    assert_eq!(lv.as_deref(), Some("silent"));
    let a = h.state().mixer.level(RETURN_LANE).unwrap();
    assert!((a.peak.level + 12.04).abs() < 0.1);
    assert!(h.state().mixer.level(MASTER_LANE).unwrap().average() > -7.0);
}

#[test]
fn its_own_window_and_back() {
    let mut h = harness();
    key(
        &mut h,
        Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT,
        Key::M,
    );
    assert!(h.state().mixer.open && h.state().mixer.detached);
    // The arrangement stays; the mixer is in its window (inside this one in the tests).
    assert!(h.query_by_label("Arrangement").is_some());
    assert!(h.query_by_label("Mixer strip Master").is_some());
    click_label(&mut h, "Back into the main window");
    assert!(h.state().mixer.open && !h.state().mixer.detached);
    assert!(h.query_by_label("Arrangement").is_none());
}

#[test]
fn performance_impact_lights_its_bars() {
    let mut ws = workspace();
    {
        let b = ws
            .bridge_mut()
            .as_any_mut()
            .downcast_mut::<NullBridge>()
            .unwrap();
        b.loads = Some(ripple_ui::bridge::CpuLoads {
            load: 0.3,
            tracks: vec![0.06, 0.0],
            returns: vec![0.25],
            master: 0.01,
        });
    }
    let mut h = harness_of(ws);
    open(&mut h);
    let s = strip(&mut h, 0);
    let v = h
        .get_by_label(&s)
        .get_by_label("Performance Impact")
        .value();
    assert_eq!(v.as_deref(), Some("3 of 5 bars, 6%"));
    let v = h
        .get_by_label("Mixer strip A Reverb")
        .get_by_label("Performance Impact")
        .value();
    assert_eq!(v.as_deref(), Some("5 of 5 bars, 25%"));
    // Hidden with Configure Mixer.
    h.state_mut().mixer.view.set_section("impact", false);
    h.run_steps(2);
    assert!(h
        .get_by_label(&s)
        .query_by_label("Performance Impact")
        .is_none());
}
