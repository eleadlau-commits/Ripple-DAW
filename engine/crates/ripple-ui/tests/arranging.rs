//! Arranging (N7a), driven as a person would (egui_kittest): tracks moved with Ctrl+Alt+Up and
//! Down and by dragging a head, a return deleted from its own menu, the five time operations
//! over the time selection (Insert, Delete, Duplicate, Cut and Paste Time), Crop (audio and
//! MIDI), the Crossfade command, and audio files added (Add audio, drops): WAV at another rate,
//! AIFF, FLAC and MP3, each converted to the project's 48 kHz float WAV. Every edit one undo
//! step.

use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::arrange::clips::Index;
use ripple_ui::arrange::select::TimeSel;
use ripple_ui::{tokens, Workspace};

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 990.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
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

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn names(h: &mut Harness<'static, Workspace>) -> Vec<String> {
    h.state_mut()
        .tracks()
        .iter()
        .map(|t| t.name.clone())
        .collect()
}

/// The clips as (lane, at, len, name), in lane and time order.
fn clips(h: &Harness<'static, Workspace>) -> Vec<(usize, f64, f64, String)> {
    let ix = Index::of(h.state().mirror().song());
    ix.all()
        .map(|e| {
            (
                e.lane,
                (e.at * 1000.0).round() / 1000.0,
                (e.len * 1000.0).round() / 1000.0,
                e.name.clone(),
            )
        })
        .collect()
}

fn undo(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND, Key::Z);
}

fn time_sel(h: &mut Harness<'static, Workspace>, start: f64, end: f64) {
    let n = h.state_mut().tracks().len();
    h.state_mut().view.arrange.sel.time = Some(TimeSel {
        start,
        end,
        first: 0,
        last: n - 1,
    });
}

/// A drag from `a` to `b`, in a few moves, then let go.
fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: a,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    for i in 1..=6 {
        h.hover_at(a + (b - a) * (i as f32 / 6.0));
        h.run_steps(1);
    }
    h.event(Event::PointerButton {
        pos: b,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    h.remove_cursor();
    h.run_steps(2);
}

/// A point on track row `row`'s head (left of its buttons), `dy` from its top.
fn head(h: &Harness<'static, Workspace>, row: usize, dy: f32) -> Pos2 {
    let lanes = h.get_by_label("Arrangement").rect();
    let ws = h.state();
    let (top, _) = ws.view.arrange.rows().span(row);
    egui::pos2(
        lanes.min.x - tokens::HEAD_W + 30.0,
        lanes.min.y + top + dy - ws.view.scroll_y,
    )
}

#[test]
fn tracks_move_with_ctrl_alt_arrows_and_follow_the_selection() {
    let mut h = demo();
    let before = names(&mut h);
    assert!(before.len() >= 3);
    h.state_mut().view.selected = 1;
    h.state_mut().view.arrange.sel.lanes = [1].into_iter().collect();
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::ArrowUp);
    let after = names(&mut h);
    assert_eq!(after[0], before[1]);
    assert_eq!(after[1], before[0]);
    // The moved track stays selected (moveTracks' renumbering).
    assert!(h.state().view.arrange.sel.lanes.contains(&0));
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::ArrowDown);
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::ArrowDown);
    let down = names(&mut h);
    assert_eq!(down[2], before[1]);
    // Each a step of its own.
    undo(&mut h);
    undo(&mut h);
    undo(&mut h);
    assert_eq!(names(&mut h), before);
}

#[test]
fn a_head_dragged_down_moves_its_track() {
    let mut h = demo();
    let before = names(&mut h);
    let (_, bottom2) = h.state().view.arrange.rows().span(2);
    let (top0, _) = h.state().view.arrange.rows().span(0);
    let from = head(&h, 0, 6.0);
    // Just above the bottom of row 2: before the track after it.
    let to = egui::pos2(from.x, from.y + (bottom2 - top0) - 12.0);
    drag(&mut h, from, to);
    let after = names(&mut h);
    assert_eq!(after[2], before[0], "{after:?}");
    assert_eq!(after[0], before[1]);
    undo(&mut h);
    assert_eq!(names(&mut h), before);
}

#[test]
fn a_return_is_deleted_from_its_menu() {
    let mut h = demo();
    let count = |h: &Harness<'static, Workspace>| {
        ripple_ui::arrange::returns::rows_of(h.state().mirror().song()).len()
    };
    let n = count(&h);
    assert!(n >= 2, "the demo has returns");
    // Its head right-clicked: Ripple's own menu.
    h.state_mut().view.arrange.row = Some(ripple_ui::automation::RETURN_LANE);
    h.state_mut().run("remove-return");
    h.run_steps(2);
    assert_eq!(count(&h), n - 1);
    undo(&mut h);
    assert_eq!(count(&h), n);
    // Not the master: there is nothing to delete.
    h.state_mut().view.arrange.row = Some(ripple_ui::automation::MASTER_LANE);
    h.state_mut().run("remove-return");
    assert_eq!(count(&h), n);
}

#[test]
fn insert_delete_and_duplicate_time_over_the_selection() {
    let mut h = demo();
    let base = clips(&h);
    // Insert Time (Ctrl+I with a range): 1 s of silence at 1 s on every track.
    time_sel(&mut h, 1.0, 2.0);
    key(&mut h, Modifiers::COMMAND, Key::I);
    let ins = clips(&h);
    // Bass (2 s) and Pad (4 s) moved a second later; Kick split round the gap.
    assert!(ins.iter().any(|c| c.3 == "Bass" && c.1 == 3.0), "{ins:?}");
    assert!(ins.iter().any(|c| c.3 == "Pad" && c.1 == 5.0), "{ins:?}");
    undo(&mut h);
    assert_eq!(clips(&h), base);
    // Delete Time (Ctrl+Shift+Delete): 1 s taken out; the selection goes.
    time_sel(&mut h, 0.0, 1.0);
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Delete);
    let del = clips(&h);
    assert!(del.iter().any(|c| c.3 == "Bass" && c.1 == 1.0), "{del:?}");
    assert!(h.state().view.arrange.sel.time.is_none());
    undo(&mut h);
    assert_eq!(clips(&h), base);
    // Duplicate Time (Ctrl+Shift+D): the range again after it; the selection moves on.
    time_sel(&mut h, 4.0, 8.0);
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::D);
    let dup = clips(&h);
    assert!(dup.iter().any(|c| c.3 == "Pad" && c.1 == 8.0), "{dup:?}");
    let t = h.state().view.arrange.sel.time.unwrap();
    assert_eq!((t.start, t.end), (8.0, 12.0));
    undo(&mut h);
    assert_eq!(clips(&h), base);
}

#[test]
fn cut_time_then_paste_it_at_the_playhead() {
    let mut h = demo();
    let base = clips(&h);
    time_sel(&mut h, 4.0, 8.0);
    // Paste Time does nothing before a cut.
    assert!(!h.state().usable("paste-time"));
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::X);
    let cut = clips(&h);
    assert!(!cut.iter().any(|c| c.3 == "Pad"), "{cut:?}");
    assert!(h.state().usable("paste-time"));
    // Back at 0: Ctrl+Shift+V.
    h.state_mut().bridge_mut().locate(0);
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::V);
    let pasted = clips(&h);
    assert!(
        pasted.iter().any(|c| c.3 == "Pad" && c.1 == 0.0),
        "{pasted:?}"
    );
    undo(&mut h);
    undo(&mut h);
    assert_eq!(clips(&h), base);
}

#[test]
fn crop_keeps_what_the_clips_show() {
    let mut h = demo();
    // Kick (0-4 s) trimmed to 1-3 s.
    for c in [
        r#"{"cmd":"resizeClip","id":"i-m-kick","edge":"start","t":1}"#,
        r#"{"cmd":"resizeClip","id":"i-m-kick","edge":"end","t":3}"#,
    ] {
        h.state_mut().apply(parse(c).unwrap()).unwrap();
    }
    h.state_mut().apply(parse(r#"{"cmd":"addMidiClip","lane":3,"at":0,"len":2,"name":"M","notes":[{"p":60,"t":0,"d":1,"v":100},{"p":62,"t":20,"d":1,"v":100}]}"#).unwrap()).unwrap();
    h.run_steps(2);
    let files = h.state().song().files().as_obj().unwrap().len();
    let midi = Index::of(h.state().mirror().song())
        .all()
        .find(|e| e.name == "M")
        .unwrap()
        .id
        .clone();
    h.state_mut().view.arrange.sel.clips =
        ["i-m-kick".to_string(), midi.clone()].into_iter().collect();
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::J);
    let s = h.state().song();
    assert_eq!(
        s.files().as_obj().unwrap().len(),
        files + 1,
        "a new recording"
    );
    let kick = s
        .items()
        .iter()
        .find(|i| i.get("id") == Some(&Value::from("i-m-kick")))
        .unwrap();
    let take = ripple_song::cmd::clips::active_take(kick).unwrap();
    let secs = take.get("seconds").and_then(Value::as_f64).unwrap();
    assert!((secs - 2.0).abs() < 0.01, "{secs}");
    // The MIDI clip keeps only the notes inside it (not the one at beat 20).
    let m = s
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .find(|c| c.get("id").and_then(Value::as_str) == Some(midi.as_str()))
        .unwrap()
        .clone();
    let notes = m.get("notes").and_then(Value::as_arr).unwrap().len();
    assert_eq!(notes, 1);
    // One step.
    undo(&mut h);
    let s = h.state().song();
    let kick = s
        .items()
        .iter()
        .find(|i| i.get("id") == Some(&Value::from("i-m-kick")))
        .unwrap();
    let take = ripple_song::cmd::clips::active_take(kick).unwrap();
    assert_eq!(take.get("seconds").and_then(Value::as_f64), Some(4.0));
}

#[test]
fn crossfade_where_split_clips_meet() {
    let mut h = demo();
    // Kick split at 2 s: two clips meeting on track 1.
    h.state_mut().bridge_mut().locate(2 * 48000);
    h.state_mut().view.selected = 0;
    h.state_mut().view.arrange.sel.clips = ["i-m-kick".to_string()].into_iter().collect();
    key(&mut h, Modifiers::COMMAND, Key::E);
    let ix = Index::of(h.state().mirror().song());
    let kicks: Vec<String> = ix
        .all()
        .filter(|e| e.lane == 0)
        .map(|e| e.id.clone())
        .collect();
    assert_eq!(kicks.len(), 2);
    h.state_mut().view.arrange.sel.clips = kicks.iter().cloned().collect();
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::F);
    let ix = Index::of(h.state().mirror().song());
    let second = ix.all().filter(|e| e.lane == 0).nth(1).unwrap();
    assert!((second.xfade - 0.01).abs() < 1e-6, "{}", second.xfade);
    undo(&mut h);
    let ix = Index::of(h.state().mirror().song());
    assert_eq!(ix.all().filter(|e| e.lane == 0).nth(1).unwrap().xfade, 0.0);
    // Nothing meeting: says so.
    h.state_mut().view.arrange.sel.clips = ["i-m-bass".to_string()].into_iter().collect();
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::F);
    assert!(h.state().status().contains("Select audio clips that meet"));
}

/// Test files: a tone as WAV 16-bit at 44.1 kHz, AIFF, FLAC and MP3.
fn files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    use ripple_bridge::encode::{encode, Format};
    let n = 48000;
    let left: Vec<f32> = (0..n)
        .map(|i| (i as f32 / 48000.0 * 220.0 * std::f32::consts::TAU).sin() * 0.4)
        .collect();
    let a = ripple_bridge::Audio {
        right: left.clone(),
        left,
    };
    std::fs::create_dir_all(dir).unwrap();
    let mut out = Vec::new();
    for (name, bytes) in [
        (
            "Tone.flac",
            encode(&a, Format::Flac { bits: 16 }, false).unwrap(),
        ),
        (
            "Tone.mp3",
            encode(&a, Format::Mp3 { kbps: 128 }, false).unwrap(),
        ),
    ] {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        out.push(p);
    }
    // 16-bit at 44.1 kHz.
    let x: Vec<i16> = (0..44100)
        .map(|i| ((i as f32 * 0.03).sin() * 9000.0) as i16)
        .collect();
    let data: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut w = b"RIFF".to_vec();
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(44100u32.to_le_bytes());
    w.extend(88200u32.to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    let p = dir.join("Low rate.wav");
    std::fs::write(&p, w).unwrap();
    out.push(p);
    // AIFF, 16-bit at 48 kHz (COMM's rate an 80-bit float).
    let mut comm = Vec::new();
    comm.extend(1u16.to_be_bytes());
    comm.extend(24000u32.to_be_bytes());
    comm.extend(16u16.to_be_bytes());
    comm.extend([0x40, 0x0e, 0xbb, 0x80, 0, 0, 0, 0, 0, 0]);
    let mut ssnd = vec![0u8; 8];
    for i in 0..24000 {
        ssnd.extend((((i as f32 * 0.02).sin() * 8000.0) as i16).to_be_bytes());
    }
    let mut body = b"AIFF".to_vec();
    for (id, c) in [(b"COMM", comm), (b"SSND", ssnd)] {
        body.extend(id);
        body.extend((c.len() as u32).to_be_bytes());
        body.extend(&c);
    }
    let mut aiff = b"FORM".to_vec();
    aiff.extend((body.len() as u32).to_be_bytes());
    aiff.extend(body);
    let p = dir.join("Tone.aif");
    std::fs::write(&p, aiff).unwrap();
    out.push(p);
    out
}

#[test]
fn audio_files_of_any_kind_are_added_as_the_projects_wav() {
    let mut h = demo();
    let dir = std::env::temp_dir().join(format!("ripple-add-audio-{}", std::process::id()));
    let paths = files(&dir);
    let before = h.state().song().files().as_obj().unwrap().len();
    // Ctrl+I without a time range is Add audio (no dialog in tests: it says to drop them).
    key(&mut h, Modifiers::COMMAND, Key::I);
    assert!(h.state().status().contains("Drop audio files"));
    let n = h.state_mut().add_audio_files(&paths, 2, 10.0);
    h.run_steps(2);
    assert_eq!(n, 4, "{}", h.state().status());
    let s = h.state().song();
    let files = s.files().as_obj().unwrap();
    assert_eq!(files.len(), before + 4);
    // Every new file is 48 kHz 32-bit float WAV.
    for (id, f) in files.iter() {
        if id.starts_with("m-") {
            continue;
        }
        assert_eq!(f.get("mime").and_then(Value::as_str), Some("audio/wav"));
        let b =
            ripple_bridge::media::base64(f.get("data").and_then(Value::as_str).unwrap()).unwrap();
        assert_eq!(u16::from_le_bytes([b[20], b[21]]), 3, "float");
        assert_eq!(u32::from_le_bytes([b[24], b[25], b[26], b[27]]), 48000);
    }
    // One after another on track 3 from 10 s; the low-rate WAV lasts its second.
    let on3: Vec<_> = clips(&h)
        .into_iter()
        .filter(|c| c.0 == 2 && c.1 >= 10.0)
        .collect();
    assert_eq!(on3.len(), 4, "{on3:?}");
    assert_eq!(on3[0].1, 10.0);
    assert!(
        on3.iter()
            .any(|c| c.3 == "Low rate" && (c.2 - 1.0).abs() < 0.01),
        "{on3:?}"
    );
    // An unreadable file says why.
    let bad = dir.join("Notes.ogg");
    std::fs::write(&bad, b"OggS not really").unwrap();
    assert_eq!(h.state_mut().add_audio_files(&[bad], 0, 0.0), 0);
    assert!(h.state().status().contains("only WAV, AIFF, FLAC and MP3"));
    // Each file one step.
    undo(&mut h);
    let on3: Vec<_> = clips(&h)
        .into_iter()
        .filter(|c| c.0 == 2 && c.1 >= 10.0)
        .collect();
    assert_eq!(on3.len(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_clip_menu_offers_crop_and_crossfade() {
    let mut h = demo();
    h.state_mut().view.arrange.sel.clips = ["i-m-kick".to_string()].into_iter().collect();
    let lanes = h.get_by_label("Arrangement").rect();
    let ws = h.state();
    let (top, bottom) = ws.view.arrange.rows().span(0);
    let p = egui::pos2(
        lanes.min.x + ws.view.arrange.time.x(1.0) as f32,
        lanes.min.y + (top + bottom) / 2.0 - ws.view.scroll_y,
    );
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: p,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    h.get_by_label("Crop").click();
    h.run_steps(3);
    let s = h.state().song();
    let kick = s
        .items()
        .iter()
        .find(|i| i.get("id") == Some(&Value::from("i-m-kick")))
        .unwrap();
    assert!(
        kick.get("takes").and_then(Value::as_arr).unwrap().len() >= 2,
        "a cropped take"
    );
}
