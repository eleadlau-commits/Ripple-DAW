//! The N1 round 1 pieces wired together: ui-clips' painters draw the arrangement's clips with
//! their waveforms (from the song's files, or its folder on the desktop), the playhead's node
//! sits where the arrangement draws it at any zoom, and a head's Arm reaches the engine.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::Role;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_song::json::parse;
use ripple_song::Song;
use ripple_ui::arrange::{ClipFrame, ClipPainter as Hook, ClipView};
use ripple_ui::bridge::{NullBridge, RATE};
use ripple_ui::clips::ClipPainter;
use ripple_ui::{tokens, Workspace};

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 800.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run();
    h
}

/// The painter the Workspace makes, shared so the test can read what it drew.
struct Shared(Rc<RefCell<ClipPainter>>);

impl Hook for Shared {
    fn begin(&mut self, ctx: &egui::Context, song: &Song, version: u64) {
        Hook::begin(&mut *self.0.borrow_mut(), ctx, song, version);
    }
    fn paint(&mut self, painter: &egui::Painter, clip: &ClipView<'_>, frame: &ClipFrame<'_>) {
        Hook::paint(&mut *self.0.borrow_mut(), painter, clip, frame);
    }
}

#[test]
fn the_demos_clips_draw_with_their_waveforms() {
    let mut ws = Workspace::demo();
    let cp = Rc::new(RefCell::new(ClipPainter::for_song(ws.song(), None)));
    ws.set_clip_painter(Box::new(Shared(cp.clone())));
    let mut h = harness(ws);
    // The overviews are made off the UI thread from the song's own files.
    let end = Instant::now() + Duration::from_secs(20);
    // Every overview made (the demo's three on the timeline), then drawn.
    while cp.borrow().stats.waves_built < 3 && Instant::now() < end {
        cp.borrow_mut().peaks.wait(Duration::from_millis(200));
        h.run();
    }
    cp.borrow_mut().peaks.wait(Duration::from_secs(5));
    h.run();
    let s = cp.borrow().stats;
    assert!(s.clips >= 3, "the demo's clips were drawn: {s:?}");
    assert!(s.waves_built >= 3, "with their waveforms: {s:?}");
    // A frame more reuses them.
    h.run();
    assert_eq!(cp.borrow().stats.waves_built, s.waves_built);
    assert!(cp.borrow().stats.waves_reused > s.waves_reused);
}

#[test]
fn a_song_folders_recordings_draw_and_their_overviews_are_kept() {
    let dir = std::env::temp_dir().join(format!("ripple-ui-wiring-{}", std::process::id()));
    let song_dir = dir.join("Folder song");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&song_dir).unwrap();
    // The demo with its files taken out, its kick beside it as a WAV.
    let mut v = parse(ripple_ui::open::DEMO).unwrap();
    v.as_obj_mut().unwrap().remove("files");
    std::fs::write(song_dir.join("Folder song.ripple"), v.to_json()).unwrap();
    let kick: Vec<f32> = (0..4 * 48_000)
        .map(|i| (i as f32 * 0.05).sin() * (1.0 - (i % 24_000) as f32 / 24_000.0))
        .collect();
    std::fs::write(
        song_dir.join("m-kick.wav"),
        ripple_ui::clips::peaks::wav_f32(48_000, &[&kick]),
    )
    .unwrap();
    let mut ws = Workspace::demo();
    ws.open_path(&song_dir).unwrap();
    let mut h = harness(ws);
    let kept = song_dir.join("Peaks").join("m-kick.peaks");
    let end = Instant::now() + Duration::from_secs(20);
    while !kept.is_file() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        h.run();
    }
    assert!(
        kept.is_file(),
        "the kick's overview is kept in the song's Peaks folder"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_playhead_is_where_the_arrangement_draws_it_at_any_zoom() {
    let mut h = harness(Workspace::demo());
    h.state_mut().bridge_mut().locate((4.0 * RATE) as u64);
    h.run();
    let x_of = |h: &Harness<'static, Workspace>| {
        h.get_by_role_and_label(Role::Status, "Playhead")
            .rect()
            .center()
            .x
    };
    let want = h.state().view.arrange.screen_x(4.0);
    assert!((x_of(&h) - want).abs() < 1.5, "{} vs {want}", x_of(&h));
    let pps = h.state().view.arrange.time.pps;
    assert!(h.state_mut().run("zoom-in"));
    h.run();
    assert!(h.state().view.arrange.time.pps > pps, "zoomed in");
    let want = h.state().view.arrange.screen_x(4.0);
    assert!((x_of(&h) - want).abs() < 1.5, "{} vs {want}", x_of(&h));
    // Scrolled: it moves with the lanes.
    let before = x_of(&h);
    h.state_mut().view.arrange.time.scroll_x += 1.0;
    h.run();
    let want = h.state().view.arrange.screen_x(4.0);
    assert!((x_of(&h) - want).abs() < 1.5, "{} vs {want}", x_of(&h));
    assert!((x_of(&h) - before).abs() > 10.0, "scrolling moved it");
}

#[test]
fn a_heads_arm_reaches_the_engine() {
    let mut h = harness(Workspace::demo());
    let armed = |h: &Harness<'static, Workspace>| {
        let b = h.state().bridge().as_any().downcast_ref::<NullBridge>();
        b.expect("the null engine").armed.clone()
    };
    let head = h.get_by_role_and_label(Role::ListItem, "Track 2");
    head.get_by_label("Arm").click();
    h.run_steps(2);
    let a = armed(&h);
    let input = a.get(&1).expect("track 2 armed in the engine");
    assert_eq!((input.channel, input.stereo), (0, false), "input 1, mono");
    let head = h.get_by_label_contains("Track 2, armed");
    head.get_by_label("Arm").click();
    h.run_steps(2);
    assert!(armed(&h).is_empty(), "disarmed");
}
