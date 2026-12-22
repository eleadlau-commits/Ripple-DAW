//! Editing clips on the arrangement, driven as a person would (egui_kittest): select (click,
//! Shift and Ctrl, a box), move along the grid and across tracks, trim, fade, crossfade, split,
//! duplicate, delete, cut, copy and paste, nudge, consolidate, rename from Ripple's own menu,
//! the grid's keys, the loop bar's and sections strip's menus, the loop bar hidden when off, the
//! loop popover's punch toggles; every edit one ripple-song undo step. And 500 clips dragged
//! at once within the frame budget.

use std::time::Instant;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Role};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::{bench, tokens, Workspace};

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 990.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    // The first frame asks for the clips' overviews; they're made on background threads,
    // whose repaints would land mid-`run` on a slow machine: wait for them first.
    h.step();
    assert!(h
        .state_mut()
        .settle_peaks(std::time::Duration::from_secs(30)));
    h.run();
    h
}

/// The demo (Kick 0-4 s on track 1, Bass 2-6 s on 2, Pad 4-8 s on 3) and two MIDI clips on
/// track 4 (at 0 and 4 s, 2 s each).
fn demo() -> Harness<'static, Workspace> {
    let mut ws = Workspace::demo();
    for (at, name) in [(0.0, "M1"), (4.0, "M2")] {
        ws.apply(
            parse(&format!(
                r#"{{"cmd":"addMidiClip","lane":3,"at":{at},"len":2,"name":"{name}","notes":[{{"p":60,"t":0,"d":1,"v":100}}]}}"#
            ))
            .unwrap(),
        )
        .unwrap();
    }
    ws.view.arrange.time.pps = 60.0;
    harness(ws)
}

/// Where time `t` (s) is on the screen, `dy` down from row `row`'s top (None: its middle).
fn at_y(h: &Harness<'static, Workspace>, t: f64, row: usize, dy: Option<f32>) -> Pos2 {
    let lanes = h.get_by_label("Arrangement").rect();
    let ws = h.state();
    let a = &ws.view.arrange;
    let (top, bottom) = a.rows().span(row);
    let y = dy.map_or((top + bottom) / 2.0, |d| top + d);
    egui::pos2(
        lanes.min.x + a.time.x(t) as f32,
        lanes.min.y + y - ws.view.scroll_y,
    )
}
fn at(h: &Harness<'static, Workspace>, t: f64, row: usize) -> Pos2 {
    at_y(h, t, row, None)
}

/// A drag from `a` to `b` with `m` held, in a few moves, then let go.
fn drag_m(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2, m: Modifiers) {
    h.event(Event::ModifiersChanged(m));
    h.hover_at(a);
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: a,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: m,
    });
    h.run_steps(1);
    for i in 1..=4 {
        h.hover_at(a + (b - a) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    h.event(Event::PointerButton {
        pos: b,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: m,
    });
    h.run_steps(1);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.remove_cursor();
    h.run_steps(2);
}
fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    drag_m(h, a, b, Modifiers::NONE);
}

fn press(h: &mut Harness<'static, Workspace>, p: Pos2, button: PointerButton, m: Modifiers) {
    h.event(Event::ModifiersChanged(m));
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: p,
            button,
            pressed,
            modifiers: m,
        });
    }
    h.run_steps(1);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}
fn click(h: &mut Harness<'static, Workspace>, p: Pos2, m: Modifiers) {
    press(h, p, PointerButton::Primary, m);
}
fn right_click(h: &mut Harness<'static, Workspace>, p: Pos2) {
    press(h, p, PointerButton::Secondary, Modifiers::NONE);
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

/// Picks a menu item by its label.
fn pick(h: &mut Harness<'static, Workspace>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn sel(h: &Harness<'static, Workspace>) -> Vec<String> {
    h.state().view.arrange.sel.clips.iter().cloned().collect()
}

/// An item's (`i-m-kick`...) or MIDI clip's field.
fn clip(h: &Harness<'static, Workspace>, id: &str, k: &str) -> f64 {
    let ws = h.state();
    let song = ws.song();
    let v = song
        .items()
        .iter()
        .find(|i| i.get("id").and_then(Value::as_str) == Some(id))
        .cloned()
        .or_else(|| {
            song.room()
                .get("midi")
                .and_then(Value::as_arr)
                .and_then(|a| {
                    a.iter()
                        .find(|c| c.get("id").and_then(Value::as_str) == Some(id))
                        .cloned()
                })
        })
        .unwrap_or(Value::Null);
    let mut cur = &v;
    for part in k.split('.') {
        cur = cur.get(part).unwrap_or(&Value::Null);
    }
    cur.as_f64().unwrap_or(f64::NAN)
}

fn midi_ids(h: &Harness<'static, Workspace>) -> Vec<String> {
    h.state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|c| c.get("id").and_then(Value::as_str).map(String::from))
                .collect()
        })
        .unwrap_or_default()
}
fn midi_id(h: &Harness<'static, Workspace>, name: &str) -> String {
    let ws = h.state();
    let a = ws
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap();
    a.iter()
        .find(|c| c.get("name").and_then(Value::as_str) == Some(name))
        .and_then(|c| c.get("id").and_then(Value::as_str))
        .unwrap()
        .to_string()
}

fn undo(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND, Key::Z);
}
fn redo(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
}

fn mirrored(h: &Harness<'static, Workspace>) {
    let ws = h.state();
    assert_eq!(ws.mirror().song().snapshot(), ws.song().snapshot());
}

#[test]
fn clicks_shift_ctrl_and_a_box_select_clips_and_empty_space_lets_go() {
    let mut h = demo();
    {
        let a_ = (at(&h, 2.0, 0), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    assert_eq!(sel(&h), vec!["i-m-kick"]);
    {
        let a_ = (at(&h, 4.0, 1), Modifiers::SHIFT);
        click(&mut h, a_.0, a_.1)
    };
    assert_eq!(sel(&h), vec!["i-m-bass", "i-m-kick"]);
    {
        let a_ = (at(&h, 2.0, 0), Modifiers::COMMAND);
        click(&mut h, a_.0, a_.1)
    };
    assert_eq!(sel(&h), vec!["i-m-bass"], "Ctrl takes one out");
    {
        let a_ = (at(&h, 6.0, 2), Modifiers::COMMAND);
        click(&mut h, a_.0, a_.1)
    };
    assert_eq!(sel(&h), vec!["i-m-bass", "i-m-pad"], "Ctrl adds one");
    // Empty space: all let go, the playhead there.
    {
        let a_ = (at(&h, 14.0, 1), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    assert!(sel(&h).is_empty(), "{:?} {}", sel(&h), h.state().playhead());
    assert!((h.state().playhead() - 14.0).abs() < 0.01);
    // A box from empty space over tracks 1-3 at 3..5 s touches the three recordings and
    // makes the time selection across them.
    {
        let a_ = (at_y(&h, 9.0, 0, Some(4.0)), at(&h, 3.0, 2));
        drag(&mut h, a_.0, a_.1)
    };
    assert_eq!(sel(&h), vec!["i-m-bass", "i-m-kick", "i-m-pad"]);
    let t = h.state().view.arrange.sel.time.unwrap();
    assert_eq!((t.start, t.end, t.first, t.last), (3.0, 9.0, 0, 2));
    // Escape lets everything go; so does a click on a head (by its name: its second row has
    // the knobs, the monitor and the input).
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(sel(&h).is_empty() && h.state().view.arrange.sel.time.is_none());
    key(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(sel(&h).len(), 5, "Select all");
    let head = h
        .get_by_role_and_label(Role::ListItem, "Track 3")
        .rect()
        .left_top()
        + egui::vec2(48.0, 14.0);
    {
        let a_ = (head, Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    assert!(sel(&h).is_empty(), "a header click lets go");
}

#[test]
fn a_drag_moves_clips_on_the_grid_across_tracks_and_undoes() {
    let mut h = demo();
    // Kick (0-4 s, track 1) grabbed at 1 s, dropped at 3.2 s on track 3: snapped to the beat.
    {
        let a_ = (at(&h, 1.0, 0), at(&h, 3.2, 2));
        drag(&mut h, a_.0, a_.1)
    };
    assert_eq!(clip(&h, "i-m-kick", "at"), 2.0);
    assert_eq!(clip(&h, "i-m-kick", "lane"), 2.0);
    assert_eq!(sel(&h), vec!["i-m-kick"]);
    assert_eq!(h.state().view.selected, 2, "its track picked");
    mirrored(&h);
    // Alt: off the grid.
    {
        let a_ = (at(&h, 3.0, 2), at(&h, 3.3, 2), Modifiers::ALT);
        drag_m(&mut h, a_.0, a_.1, a_.2)
    };
    let a = clip(&h, "i-m-kick", "at");
    assert!(
        (a - 2.3).abs() < 0.03 && (a * 2.0).fract().abs() > 0.01,
        "{a}"
    );
    undo(&mut h);
    assert_eq!(clip(&h, "i-m-kick", "at"), 2.0);
    undo(&mut h);
    assert_eq!(
        (clip(&h, "i-m-kick", "at"), clip(&h, "i-m-kick", "lane")),
        (0.0, 0.0)
    );
    redo(&mut h);
    assert_eq!(clip(&h, "i-m-kick", "lane"), 2.0);
    mirrored(&h);
    // Two selected move together, as one step.
    undo(&mut h);
    {
        let a_ = (at(&h, 2.0, 0), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    {
        let a_ = (at(&h, 4.0, 1), Modifiers::SHIFT);
        click(&mut h, a_.0, a_.1)
    };
    {
        let a_ = (at(&h, 3.0, 1), at(&h, 5.0, 1));
        drag(&mut h, a_.0, a_.1)
    };
    assert_eq!(clip(&h, "i-m-kick", "at"), 2.0);
    assert_eq!(clip(&h, "i-m-bass", "at"), 4.0);
    assert_eq!(
        h.state().song().undo_labels().last().map(String::as_str),
        Some("Move clips")
    );
    // Alt+Shift drags copies; the originals stay.
    let n = h.state().song().items().len();
    let (a, b) = (at(&h, 3.0, 0), at(&h, 13.0, 0));
    drag_m(&mut h, a, b, Modifiers::ALT | Modifiers::SHIFT);
    assert_eq!(h.state().song().items().len(), n + 2);
    assert_eq!(clip(&h, "i-m-kick", "at"), 2.0);
    assert_eq!(sel(&h).len(), 2);
    assert!(
        !sel(&h).contains(&"i-m-kick".to_string()),
        "the copies selected"
    );
    mirrored(&h);
}

#[test]
fn edges_trim_and_handles_fade() {
    let mut h = demo();
    // Bass (2-6 s): its end in to 5 s, its start in to 3 s.
    {
        let a_ = (at(&h, 6.0, 1) - egui::vec2(2.0, 0.0), at(&h, 5.0, 1));
        drag(&mut h, a_.0, a_.1)
    };
    assert_eq!(clip(&h, "i-m-bass", "trim.end"), 3.0);
    {
        let a_ = (at(&h, 2.0, 1) + egui::vec2(2.0, 0.0), at(&h, 3.0, 1));
        drag(&mut h, a_.0, a_.1)
    };
    assert_eq!(clip(&h, "i-m-bass", "at"), 3.0);
    assert_eq!(clip(&h, "i-m-bass", "trim.start"), 1.0);
    assert_eq!(
        h.state().song().undo_labels().last().map(String::as_str),
        Some("Trim clip")
    );
    // Its fade-in handle (top left corner) dragged 0.5 s in, the fade-out 1 s.
    {
        let a_ = (at(&h, 4.0, 1), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    {
        let a_ = (
            at_y(&h, 3.0, 1, Some(7.0)) + egui::vec2(4.0, 0.0),
            at_y(&h, 3.5, 1, Some(7.0)),
        );
        drag(&mut h, a_.0, a_.1)
    };
    assert!((clip(&h, "i-m-bass", "fade.in") - 0.5).abs() < 0.03);
    {
        let a_ = (
            at_y(&h, 5.0, 1, Some(7.0)) - egui::vec2(4.0, 0.0),
            at_y(&h, 4.0, 1, Some(7.0)),
        );
        drag(&mut h, a_.0, a_.1)
    };
    assert!((clip(&h, "i-m-bass", "fade.out") - 1.0).abs() < 0.03);
    // A MIDI clip's right edge stretches it.
    let m1 = midi_id(&h, "M1");
    {
        let a_ = (at(&h, 2.0, 3) - egui::vec2(2.0, 0.0), at(&h, 3.0, 3));
        drag(&mut h, a_.0, a_.1)
    };
    assert_eq!(clip(&h, &m1, "len"), 3.0);
    for _ in 0..5 {
        undo(&mut h);
    }
    assert_eq!(clip(&h, "i-m-bass", "at"), 2.0);
    assert_eq!(clip(&h, &m1, "len"), 2.0);
    mirrored(&h);
}

#[test]
fn where_clips_meet_a_fade_handle_drags_their_crossfade() {
    let mut h = demo();
    // Split Kick at 2 s: two clips meeting there.
    {
        let a_ = (at(&h, 1.0, 0), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    {
        let a_ = (at(&h, 2.0, 5), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    {
        let a_ = (at(&h, 1.0, 0), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    key(&mut h, Modifiers::COMMAND, Key::E);
    let right = sel(&h)[0].clone();
    assert_eq!(clip(&h, &right, "at"), 2.0);
    // The right one's fade-in handle: a crossfade both sides of the edit (0.4 s).
    {
        let a_ = (
            at_y(&h, 2.0, 0, Some(7.0)) + egui::vec2(4.0, 0.0),
            at_y(&h, 2.2, 0, Some(7.0)),
        );
        drag(&mut h, a_.0, a_.1)
    };
    assert!(
        (clip(&h, &right, "xfade") - 0.4).abs() < 0.04,
        "{}",
        clip(&h, &right, "xfade")
    );
    assert_eq!(
        h.state().song().undo_labels().last().map(String::as_str),
        Some("Crossfade")
    );
}

#[test]
fn split_duplicate_delete_cut_copy_and_paste() {
    let mut h = demo();
    let items = |h: &Harness<'static, Workspace>| {
        h.state()
            .song()
            .items()
            .iter()
            .filter(|i| {
                i.get("at").is_some_and(|a| !a.is_null())
                    && !ripple_song::js::truthy(i.get("binned"))
            })
            .count()
    };
    // The playhead at 1 s; nothing selected: Ctrl+E splits the clip under it on the focused
    // track (track 1).
    {
        let a_ = (at(&h, 1.0, 0), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    {
        let a_ = (at(&h, 1.0, 5), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    let row0 = h
        .get_by_role_and_label(Role::ListItem, "Track 1")
        .rect()
        .left_top()
        + egui::vec2(48.0, 14.0);
    {
        let a_ = (row0, Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    key(&mut h, Modifiers::COMMAND, Key::E);
    assert_eq!(items(&h), 4);
    assert_eq!(clip(&h, "i-m-kick", "trim.end"), 1.0);
    let right = sel(&h);
    assert_eq!(right.len(), 1, "the right part selected");
    // Ctrl+D: a copy right after it (1-4 s → 4-7 s).
    key(&mut h, Modifiers::COMMAND, Key::D);
    assert_eq!(items(&h), 5);
    let dup = sel(&h)[0].clone();
    assert_eq!(clip(&h, &dup, "at"), 4.0);
    // Delete: gone (to the bin), the selection let go.
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(items(&h), 4);
    assert!(sel(&h).is_empty());
    // Copy the Pad, paste it at 20 s on track 2 (the focused track).
    {
        let a_ = (at(&h, 6.0, 2), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    key(&mut h, Modifiers::COMMAND, Key::C);
    assert_eq!(h.state().status(), "Copied a clip");
    {
        let a_ = (at(&h, 14.0, 1), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    key(&mut h, Modifiers::COMMAND, Key::V);
    assert_eq!(items(&h), 5);
    let pasted = sel(&h)[0].clone();
    assert_eq!(
        (clip(&h, &pasted, "at"), clip(&h, &pasted, "lane")),
        (14.0, 1.0)
    );
    // Cut: copied, then gone; pasted back at the playhead.
    key(&mut h, Modifiers::COMMAND, Key::X);
    assert_eq!(items(&h), 4);
    {
        let a_ = (at(&h, 16.0, 4), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    key(&mut h, Modifiers::COMMAND, Key::V);
    assert_eq!(items(&h), 5);
    // MIDI too: duplicate M2 (4-6 s) to 6 s.
    let m2 = midi_id(&h, "M2");
    {
        let a_ = (at(&h, 5.0, 3), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    key(&mut h, Modifiers::COMMAND, Key::D);
    assert_eq!(midi_ids(&h).len(), 3);
    assert_eq!(clip(&h, &sel(&h)[0], "at"), 6.0);
    assert_ne!(sel(&h)[0], m2);
    // Every edit undoes one step at a time, back to the start.
    for _ in 0..7 {
        undo(&mut h);
    }
    assert_eq!(items(&h), 3);
    assert_eq!(midi_ids(&h).len(), 2);
    assert!(clip(&h, "i-m-kick", "trim.end").is_nan());
    mirrored(&h);
}

#[test]
fn arrows_nudge_and_move_the_selected_clips_and_consolidate_joins_midi() {
    let mut h = demo();
    let m1 = midi_id(&h, "M1");
    {
        let a_ = (at(&h, 1.0, 3), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    key(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(clip(&h, &m1, "at"), 0.5, "a beat");
    key(&mut h, Modifiers::SHIFT, Key::ArrowRight);
    assert_eq!(clip(&h, &m1, "at"), 2.5, "a bar");
    key(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(clip(&h, &m1, "at"), 2.0);
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(clip(&h, &m1, "lane"), 4.0, "a track down");
    assert_eq!(h.state().view.selected, 4);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(clip(&h, &m1, "lane"), 3.0);
    // Both MIDI clips selected: Ctrl+J makes one.
    {
        let a_ = (at(&h, 5.0, 3), Modifiers::SHIFT);
        click(&mut h, a_.0, a_.1)
    };
    assert_eq!(sel(&h).len(), 2);
    key(&mut h, Modifiers::COMMAND, Key::J);
    assert_eq!(midi_ids(&h).len(), 1);
    assert_eq!(sel(&h).len(), 1);
    undo(&mut h);
    assert_eq!(midi_ids(&h).len(), 2);
    mirrored(&h);
}

#[test]
fn the_grid_keys_narrow_widen_and_turn_snap_off() {
    let mut h = demo();
    let g = |h: &Harness<'static, Workspace>| h.state().view.arrange.grid_px;
    let g0 = g(&h);
    key(&mut h, Modifiers::COMMAND, Key::Num1);
    assert_eq!(g(&h), g0 / 2.0);
    for _ in 0..3 {
        key(&mut h, Modifiers::COMMAND, Key::Num2);
    }
    assert_eq!(g(&h), g0 * 4.0);
    // Wider: the move snaps to two beats (1 s at this zoom), not the beat.
    {
        let a_ = (at(&h, 1.0, 0), at(&h, 2.6, 0));
        drag(&mut h, a_.0, a_.1)
    };
    assert_eq!(clip(&h, "i-m-kick", "at"), 2.0);
    key(&mut h, Modifiers::COMMAND, Key::Num4);
    assert!(!h.state().view.arrange.snap_on);
    assert_eq!(h.state().status(), "Snap off");
    {
        let a_ = (at(&h, 3.0, 0), at(&h, 3.3, 0));
        drag(&mut h, a_.0, a_.1)
    };
    let a = clip(&h, "i-m-kick", "at");
    assert!((a - 2.3).abs() < 0.03, "{a}");
}

#[test]
fn a_clip_is_renamed_and_looped_from_its_menu() {
    let mut h = demo();
    {
        let a_ = (at(&h, 6.0, 2),);
        right_click(&mut h, a_.0)
    };
    assert_eq!(sel(&h), vec!["i-m-pad"]);
    h.get_by_label("Clip menu");
    pick(&mut h, "Rename…");
    let field = h.get_by_label("Clip name");
    field.type_text(" two");
    h.run_steps(1);
    key(&mut h, Modifiers::NONE, Key::Enter);
    let pad = h
        .state()
        .song()
        .items()
        .iter()
        .find(|i| i.get("id").and_then(Value::as_str) == Some("i-m-pad"))
        .and_then(|i| i.get("text").and_then(Value::as_str).map(String::from));
    assert_eq!(pad.as_deref(), Some("Pad two"));
    // MIDI: through updateMidi.
    {
        let a_ = (at(&h, 1.0, 3),);
        right_click(&mut h, a_.0)
    };
    pick(&mut h, "Rename…");
    h.get_by_label("Clip name").type_text("X");
    h.run_steps(1);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(midi_ids(&h).iter().any(|_| true));
    assert!(h
        .state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .any(|c| c.get("name").and_then(Value::as_str) == Some("M1X")));
    // Loop this clip: the loop round it, on.
    {
        let a_ = (at(&h, 6.0, 2),);
        right_click(&mut h, a_.0)
    };
    pick(&mut h, "Loop this clip");
    let lp = h.state().song().room().get("loop").cloned().unwrap();
    assert_eq!(lp.get("start").and_then(Value::as_f64), Some(4.0));
    assert_eq!(lp.get("end").and_then(Value::as_f64), Some(8.0));
    // The menu's Delete and a menu closed by Escape.
    {
        let a_ = (at(&h, 6.0, 2),);
        right_click(&mut h, a_.0)
    };
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Clip menu").is_none());
    {
        let a_ = (at(&h, 6.0, 2),);
        right_click(&mut h, a_.0)
    };
    pick(&mut h, "Delete");
    assert!(sel(&h).is_empty());
    mirrored(&h);
}

#[test]
fn the_loop_bar_hides_when_off_and_its_menus_set_the_loop() {
    let mut h = demo();
    let strip = h.get_by_label("Loop brace").rect();
    let y = strip.center().y;
    let x = |h: &Harness<'static, Workspace>, t: f64| at(h, t, 0).x;
    let lp = |h: &Harness<'static, Workspace>, k: &str| {
        h.state()
            .song()
            .room()
            .get("loop")
            .and_then(|l| l.get(k))
            .cloned()
            .unwrap_or(Value::Null)
    };
    // No loop: a click on the strip moves the playhead (nothing to toggle).
    {
        let a_ = (egui::pos2(x(&h, 6.0), y), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    assert!((h.state().playhead() - 6.0).abs() < 0.01);
    assert!(lp(&h, "on").is_null());
    // Right-click: Start loop here (4 bars when there's no end), End loop here.
    {
        let a_ = (egui::pos2(x(&h, 2.0), y),);
        right_click(&mut h, a_.0)
    };
    h.get_by_label("Loop menu");
    pick(&mut h, "Start loop here");
    assert_eq!(
        (lp(&h, "start"), lp(&h, "end")),
        (Value::Num(2.0), Value::Num(10.0))
    );
    {
        let a_ = (egui::pos2(x(&h, 6.0), y),);
        right_click(&mut h, a_.0)
    };
    pick(&mut h, "End loop here");
    assert_eq!(lp(&h, "end"), Value::Num(6.0));
    assert_eq!(lp(&h, "on"), Value::Bool(true));
    // Punch-In from the menu.
    {
        let a_ = (egui::pos2(x(&h, 3.0), y),);
        right_click(&mut h, a_.0)
    };
    pick(&mut h, "Punch-In");
    assert_eq!(lp(&h, "punchIn"), Value::Bool(true));
    // Loop off: the brace stays (a punch is on); Punch-In off too: hidden, a click moves the
    // playhead instead of switching it on.
    key(&mut h, Modifiers::COMMAND, Key::L);
    assert_eq!(lp(&h, "on"), Value::Bool(false));
    {
        let a_ = (egui::pos2(x(&h, 4.0), y), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    assert_eq!(
        lp(&h, "on"),
        Value::Bool(true),
        "shown while punching: a click toggles"
    );
    key(&mut h, Modifiers::COMMAND, Key::L);
    // The loop popover's Punch-In toggle.
    h.get_by_label("Loop settings").click();
    h.run_steps(2);
    let toggle = h.get_by_role_and_label(Role::CheckBox, "Punch-In");
    assert!(h.state().view.arrange.loop_pop);
    toggle.click();
    h.run_steps(2);
    assert!(!ripple_song::js::truthy(Some(&lp(&h, "punchIn"))));
    h.get_by_role_and_label(Role::CheckBox, "Punch-Out").click();
    h.run_steps(2);
    assert_eq!(lp(&h, "punchOut"), Value::Bool(true));
    h.get_by_role_and_label(Role::CheckBox, "Punch-Out").click();
    h.run_steps(2);
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().view.arrange.loop_pop);
    {
        let a_ = (egui::pos2(x(&h, 4.0), y), Modifiers::NONE);
        click(&mut h, a_.0, a_.1)
    };
    assert!(
        !ripple_song::js::truthy(Some(&lp(&h, "on"))),
        "hidden: unclickable"
    );
    assert!((h.state().playhead() - 4.0).abs() < 0.01);
    // Loop the selection from the bar numbers' menu.
    {
        let a_ = (at(&h, 12.0, 0), at(&h, 16.0, 1));
        drag(&mut h, a_.0, a_.1)
    };
    let bars = h.get_by_label("Ruler").rect();
    {
        let a_ = (egui::pos2(x(&h, 13.0), bars.center().y),);
        right_click(&mut h, a_.0)
    };
    pick(&mut h, "Loop the selection");
    assert_eq!(
        (lp(&h, "start"), lp(&h, "end")),
        (Value::Num(12.0), Value::Num(16.0))
    );
    mirrored(&h);
}

#[test]
fn the_sections_strip_menu_adds_renames_deletes_and_loops() {
    let mut h = demo();
    let secs = h.get_by_label("Sections").rect();
    let y = secs.center().y;
    let x = |h: &Harness<'static, Workspace>, t: f64| at(h, t, 0).x;
    let names = |h: &Harness<'static, Workspace>| -> Vec<String> {
        ripple_ui::arrange::sections_of(h.state().song().room())
            .into_iter()
            .map(|s| s.2)
            .collect()
    };
    // On Intro's name: loop it (to Verse at 30 s).
    {
        let a_ = (egui::pos2(x(&h, 0.3), y),);
        right_click(&mut h, a_.0)
    };
    h.get_by_label("Section menu");
    pick(&mut h, "Loop this section");
    let lp = h.state().song().room().get("loop").cloned().unwrap();
    assert_eq!(lp.get("end").and_then(Value::as_f64), Some(30.0));
    // Add a section here, at 8 s: its name typed next.
    {
        let a_ = (egui::pos2(x(&h, 8.0), y),);
        right_click(&mut h, a_.0)
    };
    pick(&mut h, "Add section here");
    h.get_by_label("Section name").type_text("B");
    h.run_steps(1);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(names(&h), vec!["Intro", "SectionB", "Verse", "Chorus"]);
    // Rename and delete from its menu.
    {
        let a_ = (egui::pos2(x(&h, 8.2), y),);
        right_click(&mut h, a_.0)
    };
    pick(&mut h, "Delete \u{201c}SectionB\u{201d}");
    assert_eq!(names(&h), vec!["Intro", "Verse", "Chorus"]);
    {
        let a_ = (egui::pos2(x(&h, 0.3), y),);
        right_click(&mut h, a_.0)
    };
    pick(&mut h, "Rename \u{201c}Intro\u{201d}");
    assert!(h.query_by_label("Section name").is_some());
    key(&mut h, Modifiers::NONE, Key::Escape);
    mirrored(&h);
}

/// 500 clips (one on each track of the 500-track song) dragged at once: each frame while the
/// drag is under way within the budget, and the move one ripple-song step.
#[test]
fn five_hundred_clips_drag_within_the_frame_budget() {
    let mut ws = bench::workspace();
    // The first clip of every track that has clips.
    let ids: Vec<String> = (0..bench::TRACKS)
        .filter(|l| l % bench::GROUP_EVERY != 0)
        .map(|l| format!("bench-{l}-0"))
        .take(500)
        .collect();
    let mut ws_ids = ids.clone();
    // 475 tracks have clips: 25 more from their second clips make 500.
    ws_ids.extend(
        (0..bench::TRACKS)
            .filter(|l| l % bench::GROUP_EVERY != 0)
            .take(500 - ids.len())
            .map(|l| format!("bench-{l}-1")),
    );
    assert_eq!(ws_ids.len(), 500);
    ws.view.arrange.sel.clips = ws_ids.iter().cloned().collect();
    ws.view.arrange.time.pps = 20.0;
    let mut h = Harness::builder()
        .with_size(egui::vec2(bench::WIDTH, bench::HEIGHT))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    // Grab bench-1-0 (track 2, 1..33 s) and drag it 60 frames along and down.
    let a = at(&h, 10.0, 1);
    h.hover_at(a);
    h.run_steps(1);
    h.drag_at(a);
    h.run_steps(1);
    let mut times = Vec::new();
    for i in 1..=60 {
        h.hover_at(a + egui::vec2(i as f32 * 140.0 / 60.0, (i / 20) as f32 * 10.0));
        let t0 = Instant::now();
        h.step();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    let b = a + egui::vec2(140.0, 20.0);
    let t0 = Instant::now();
    h.drop_at(b);
    h.step();
    let commit = t0.elapsed().as_secs_f64() * 1e3;
    h.run_steps(2);
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    println!(
        "{{\"drag500\":{{\"p50\":{:.3},\"p95\":{p95:.3},\"commit\":{commit:.1}}}}}",
        times[times.len() / 2]
    );
    let ws = h.state();
    assert_eq!(
        ws.song().undo_labels().last().map(String::as_str),
        Some("Move clips")
    );
    // Every one moved by the same 7 s (140 points at 20 a second, on the bar grid).
    let moved = ws
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .filter(|c| {
            let id = c.get("id").and_then(Value::as_str).unwrap_or("");
            ws_ids.iter().any(|x| x == id)
        })
        .filter(|c| {
            let id = c.get("id").and_then(Value::as_str).unwrap_or("");
            let (lane, k): (usize, usize) = {
                let mut p = id.trim_start_matches("bench-").split('-');
                (
                    p.next().unwrap().parse().unwrap(),
                    p.next().unwrap().parse().unwrap(),
                )
            };
            let at0 = k as f64 * 40.0 + (lane % 8) as f64;
            (c.get("at").and_then(Value::as_f64).unwrap() - at0 - 7.0).abs() < 1e-6
        })
        .count();
    assert_eq!(moved, 500);
    if !cfg!(debug_assertions) {
        // Work only (no GPU here): a frame dragging 500 clips within 8 ms at p95 on a shared
        // CI machine. The drop (500 moveClip commands as one step, the engine, the mirror and
        // the next frame reading the 12,000 clips again) within 1 s: ~250 ms here, about half
        // of it ripple-song's commands.
        assert!(p95 <= 8.0, "drag frame p95 {p95:.3} ms");
        assert!(commit <= 1000.0, "commit {commit:.1} ms");
    }
}
