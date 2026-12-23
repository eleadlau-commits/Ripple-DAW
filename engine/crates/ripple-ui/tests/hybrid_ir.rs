//! A Hybrid Reverb's own impulse response (N7e, devices4.js withUserIr): "IR" on its head,
//! lit while it plays one (its hover names it); loading one is one undo step (`setFile` and
//! `setDevice`), and the song keeps the reverb's `ir` through ripple-song (the bridge's
//! registry keeps the fields no default has).

#[cfg(not(windows))]
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_song::devices::song_owners;
use ripple_song::Value;
use ripple_ui::app::cmd;
use ripple_ui::bridge::NullBridge;
use ripple_ui::devices::{ir, model};
use ripple_ui::{tokens, Workspace};

fn harness(ws: Workspace, lane: usize, id: &str) -> Harness<'static, Workspace> {
    let id = id.to_string();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1900.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(
            move |ui, ws: &mut Workspace| {
                assert!(ws.device_card(ui, lane, &id), "{id} is drawn");
            },
            ws,
        );
    h.run();
    h
}

fn device(ws: &Workspace, lane: usize, id: &str) -> Value {
    let o = song_owners(ws.song()).unwrap();
    model::find(&o.tracks[lane].devices, id)
        .cloned()
        .expect("the device")
}

#[cfg(not(windows))]
fn press(h: &mut Harness<'static, Workspace>, p: egui::Pos2) {
    h.hover_at(p);
    h.run_steps(1);
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(1);
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(2);
}

#[test]
fn a_hybrid_reverb_loads_and_keeps_its_own_impulse_response() {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    ws.apply(cmd(r#"{"cmd":"insertDevice","lane":1,"kind":"hybrid"}"#))
        .unwrap();
    let id = song_owners(ws.song()).unwrap().tracks[1]
        .devices
        .iter()
        .find(|d| model::kind(d) == "hybrid")
        .map(|d| model::id(d).to_string())
        .expect("the reverb");
    let none = ir::tooltip(&device(&ws, 1, &id));
    assert!(none.starts_with("Load an impulse response"), "{none}");

    // Loaded (what the Open window's pick runs): one step, kept by the song.
    let n = ws.song().undo_labels().len();
    ws.apply(ir::load(1, &id, "m-ir", "Hall", b"RIFF....WAVE"))
        .unwrap();
    assert_eq!(ws.song().undo_labels().len(), n + 1, "one step");
    let d = device(&ws, 1, &id);
    assert_eq!(model::text(&d, "space"), "user");
    assert_eq!(model::text(&d, "ir"), "m-ir");
    assert_eq!(model::text(&d, "irName"), "Hall");
    assert!(
        ws.song().files().get("m-ir").is_some(),
        "the file is the song's"
    );
    assert!(
        ws.song().save(1.0).contains(r#""ir":"m-ir""#),
        "saved with the song"
    );

    // On the card's head, lit, its hover naming the file.
    #[cfg_attr(windows, allow(unused_mut))]
    let mut h = harness(ws, 1, &id);
    let lit = ir::tooltip(&device(h.state(), 1, &id));
    assert!(lit.contains("Hall"), "{lit}");
    // Off Windows there's no Open window: the status says so and the song is as it was. (On
    // Windows the click opens the system's Open window, which a test can't answer.)
    #[cfg(not(windows))]
    {
        let p = h.get_by_label(&lit).rect().center();
        press(&mut h, p);
        assert!(
            h.state().status().contains("impulse response"),
            "{}",
            h.state().status()
        );
    }
    assert_eq!(model::text(&device(h.state(), 1, &id), "ir"), "m-ir");
}
