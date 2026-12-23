//! N7c: the lessons (Help → Lessons) driven through the AccessKit tree, as the page's
//! lessons.test.mjs and check-lite run them: the Lessons tab, a lesson's card on its template,
//! each step done by the person (keys) or by Show me, the tick and the next step, Skip, the end
//! (finished, kept), and the palette's lesson commands.

use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_ui::help::lessons::{self, LESSONS};
use ripple_ui::{tokens, Workspace};

fn demo() -> Harness<'static, Workspace> {
    let ws = Workspace::demo();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 1000.0))
        .with_max_steps(64)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

/// Moves the stand-in engine's playhead (frames) and lets a frame see it.
fn seek(h: &mut Harness<'static, Workspace>, frame: f64) {
    h.state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<ripple_ui::bridge::NullBridge>()
        .expect("the null engine")
        .transport
        .position = frame;
    h.run_steps(1);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn step_of(h: &Harness<'static, Workspace>) -> Option<(String, usize)> {
    h.state()
        .lessons
        .run
        .as_ref()
        .map(|r| (r.lesson.to_string(), r.step))
}

/// Steps until the lesson moves past step `from` (the tick shows a moment first).
fn moves_on(h: &mut Harness<'static, Workspace>, from: usize) {
    for _ in 0..120 {
        if step_of(h).is_none_or(|s| s.1 > from) {
            return;
        }
        h.run_steps(1);
    }
    panic!(
        "the lesson stayed on step {from}: {:?} ({})",
        step_of(h),
        h.state().status()
    );
}

/// The card's words, read from the tree.
fn card_text(h: &Harness<'static, Workspace>) -> String {
    let mut out = String::new();
    for n in h.query_all_by(|_| true) {
        if let Some(l) = n.accesskit_node().label() {
            out.push_str(&l);
            out.push('\n');
        }
    }
    out
}

/// Every step of `id` by Show me (the steps with no Show me skipped).
fn show_me_through(h: &mut Harness<'static, Workspace>, id: &str) {
    let l = lessons::lesson_of(id).unwrap();
    for (i, s) in l.steps.iter().enumerate() {
        assert_eq!(step_of(h).map(|s| s.1), Some(i), "{id}");
        if s.show == lessons::Show::No {
            click(h, "Skip");
        } else {
            click(h, "Show me");
        }
        moves_on(h, i);
    }
    assert!(h.state().lessons.run.as_ref().unwrap().done(), "{id}");
}

#[test]
fn the_lessons_tab_lists_them_and_starts_one_on_its_template() {
    let mut h = demo();
    h.state_mut().run("lessons");
    h.run_steps(4);
    assert!(h.state().shell.help.open);
    for l in &LESSONS {
        let title = lessons::words_of(l).title;
        assert!(
            h.query_by_label(&format!("Start: {title}")).is_some(),
            "{title}"
        );
    }
    click(&mut h, "Start: Play and loop");
    h.run_steps(3);
    assert!(!h.state().shell.help.open, "Help makes way for the card");
    assert_eq!(step_of(&h), Some(("play-and-loop".into(), 0)));
    assert!(h.query_by_label("Lesson: Play and loop").is_some());
    // The ring is round Play.
    let ring = h
        .state()
        .lessons
        .run
        .as_ref()
        .unwrap()
        .ring
        .expect("a ring");
    assert!(
        h.query_all_by_label("Play")
            .any(|n| ring.contains(n.rect().center())),
        "{ring:?}"
    );
    // The person does it: Space plays, C clicks, Ctrl+L twice, Space stops.
    let keys = [
        (Key::Space, Modifiers::NONE),
        (Key::C, Modifiers::NONE),
        (Key::L, Modifiers::COMMAND),
        (Key::L, Modifiers::COMMAND),
        (Key::Space, Modifiers::NONE),
    ];
    for (i, (k, m)) in keys.into_iter().enumerate() {
        h.key_press_modifiers(m, k);
        h.run_steps(2);
        moves_on(&mut h, i);
    }
    assert!(h.state().lessons.run.as_ref().unwrap().done());
    assert!(h.query_by_label("Lesson: Play and loop").is_some());
    assert!(card_text(&h).contains("Next lesson"));
    assert_eq!(lessons::finished(&h.state().prefs), vec!["play-and-loop"]);
    // Next lesson starts Make a Beat.
    click(&mut h, "Next lesson");
    h.run_steps(2);
    // The song changed (played, looped): it asks first, as the page does.
    assert_eq!(h.state().lessons.waiting, Some("make-a-beat"));
    click(&mut h, "Don't save");
    h.run_steps(3);
    assert_eq!(step_of(&h), Some(("make-a-beat".into(), 0)));
    click(&mut h, "End the lesson");
    assert!(h.state().lessons.run.is_none());
    // The tab marks the one finished.
    h.state_mut().run("lessons");
    h.run_steps(4);
    assert!(h.query_by_label("Again: Play and loop").is_some());
}

#[test]
fn show_me_does_every_step_of_make_a_beat() {
    let mut h = demo();
    assert!(h.state_mut().run("lesson-make-a-beat"));
    h.run_steps(3);
    show_me_through(&mut h, "make-a-beat");
    let s = h.state_mut().lesson_snapshot();
    assert!(s.solos.iter().any(|x| *x), "the drums soloed");
    assert!(!s.playing);
}

#[test]
fn show_me_builds_a_beat_from_empty() {
    let mut h = demo();
    assert!(h.state_mut().run("lesson-beat-from-empty"));
    h.run_steps(3);
    show_me_through(&mut h, "beat-from-empty");
    let s = h.state_mut().lesson_snapshot();
    assert_eq!(s.drums, 1);
    assert!(s.pads > 0, "the Ripple Kit loaded");
    assert!(s.notes > 0);
}

#[test]
fn show_me_launches_scenes_and_goes_back_to_the_arrangement() {
    let mut h = demo();
    assert!(h.state_mut().run("lesson-launch-scenes"));
    h.run_steps(3);
    let l = lessons::lesson_of("launch-scenes").unwrap();
    // Each launch and stop lands on the next bar: the stand-in engine's playhead moves on.
    let mut at = 0.0;
    for i in 0..l.steps.len() {
        click(&mut h, "Show me");
        at += 48000.0 * 8.0;
        seek(&mut h, at);
        moves_on(&mut h, i);
    }
    assert!(h.state().lessons.run.as_ref().unwrap().done());
    assert!(!h.state().session.open);
}

#[test]
fn mix_and_export_and_record_a_take_by_show_me_and_skip() {
    let mut h = demo();
    assert!(h.state_mut().run("lesson-mix-and-export"));
    h.run_steps(3);
    let before = h.state_mut().lesson_snapshot();
    show_me_through(&mut h, "mix-and-export");
    let s = h.state_mut().lesson_snapshot();
    assert_ne!(s.gains, before.gains, "a level was set");
    assert_ne!(s.mutes, before.mutes, "a track was muted");
    click(&mut h, "Close");
    assert!(h.state().lessons.run.is_none());

    h.state_mut().shell.export.open = false;
    h.run_steps(2);
    assert!(h.state_mut().run("lesson-record-a-take"));
    h.run_steps(3);
    if h.state().lessons.waiting.is_some() {
        click(&mut h, "Don't save");
        h.run_steps(3);
    }
    click(&mut h, "Show me");
    moves_on(&mut h, 0);
    assert!(h.state_mut().lesson_snapshot().armed > 0);
    click(&mut h, "Show me");
    moves_on(&mut h, 1);
    assert!(h.state().record.computer);
    // The rest skipped: Skip moves on without waiting.
    for i in 2..5 {
        click(&mut h, "Skip");
        moves_on(&mut h, i);
    }
    assert!(h.state().lessons.run.as_ref().unwrap().done());
    let done = lessons::finished(&h.state().prefs);
    assert!(done.contains(&"record-a-take".to_string()));
    assert!(done.contains(&"mix-and-export".to_string()));
}

#[test]
fn a_lesson_waits_for_the_unsaved_question() {
    let mut h = demo();
    // An edit: the song has unsaved changes.
    h.state_mut().run("insert-track");
    h.run_steps(2);
    assert!(h.state_mut().run("lesson-play-and-loop"));
    h.run_steps(3);
    assert!(h.state().shell.files.asking.is_some(), "it asks first");
    assert!(h.state().lessons.run.is_none());
    assert_eq!(h.state().lessons.waiting, Some("play-and-loop"));
    h.state_mut().shell.files.asking = None; // Cancel
    h.run_steps(3);
    assert!(h.state().lessons.run.is_none(), "cancelled: no lesson");
    assert!(h.state().lessons.waiting.is_none());
}

#[test]
fn the_search_finds_a_lesson_and_opens_the_lessons_tab() {
    let mut h = demo();
    h.state_mut().run("help");
    h.run_steps(3);
    h.state_mut().shell.help.query = "metronome".into();
    h.run_steps(4);
    let hit = h
        .query_all_by(|n| n.label().is_some_and(|l| l == "Turn on the metronome"))
        .next()
        .is_some();
    assert!(hit, "the lesson's step is a hit");
    click(&mut h, "Turn on the metronome");
    h.run_steps(3);
    assert_eq!(h.state().shell.help.page, lessons::PAGE);
}
