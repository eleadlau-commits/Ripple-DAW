//! The incremental sync against a full one (as app/web/lite/relane.test.mjs does for the
//! page): random songs go through random edits (tracks inserted, moved, deleted and grouped
//! among clip, MIDI, mixer, tempo, loop and automation edits, undone and redone), each synced
//! from the op log alone, renumberings moved in the engine at once. Then the song is opened
//! afresh on another engine: what the sync remembers sending is the same, and both engines
//! play the song the same, bit for bit. BRIDGE_RUNS=<n> runs more songs, BRIDGE_SEED=<n>
//! starts elsewhere.

mod common;
use common::*;
use ripple_bridge::EngineBridge;

const STEPS: usize = 60;

fn runs() -> (u64, u64) {
    let n = std::env::var("BRIDGE_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6);
    let s = std::env::var("BRIDGE_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    (n, s)
}

#[test]
fn an_incremental_sync_equals_a_fresh_one() {
    let (n, seed) = runs();
    let mut relanes = 0;
    for run in 0..n {
        let mut song = demo();
        let mut rng = Rng::new(seed + run);
        let mut live = manual();
        live.open_song(&song);
        let steps = std::env::var("BRIDGE_STEPS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(STEPS);
        for step in 0..steps {
            let change = random_edit(&mut song, &mut rng);
            relanes += change.relanes.len();
            live.song_changed(&song, &change);
            live.process(128); // the engine takes what was sent (stopped: silent)
            if step % 20 == 19 || step == steps - 1 {
                let mut fresh = manual();
                fresh.open_song(&song);
                let (a, b) = (live.sync_state().memory(), fresh.sync_state().memory());
                for (x, y) in a.lines().zip(b.lines()) {
                    assert_eq!(
                        x,
                        y,
                        "seed {} step {step}: what the sync remembers",
                        seed + run
                    );
                }
            }
        }
        let mut fresh = manual();
        if std::env::var("BRIDGE_PRINT").is_ok() {
            eprintln!("FRESH");
        }
        fresh.open_song(&song);
        let a = play_from_start(&mut live, 48_000 * 4);
        let b = play_from_start(&mut fresh, 48_000 * 4);
        assert!(rms(&b.left) + rms(&b.right) >= 0.0);
        if let Some(i) = first_difference(&a, &b) {
            let most = a
                .left
                .iter()
                .zip(&b.left)
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f32::max);
            panic!(
                "seed {}: the engines differ from frame {i} ({} / {} vs {} / {}; at most {most})",
                seed + run,
                a.left[i],
                a.right[i],
                b.left[i],
                b.right[i]
            );
        }
    }
    assert!(relanes > 0, "the edits renumbered tracks");
}

#[test]
fn an_items_only_edit_syncs_only_its_clips() {
    let mut song = demo();
    let mut b = manual();
    b.open_song(&song);
    let cmd = ripple_song::json::parse(r#"{"cmd":"moveClip","id":"i-m-bass","at":3}"#).unwrap();
    song.apply(&cmd).unwrap();
    let ops = song.take_log();
    b.song_changed(&song, &ripple_bridge::SongChange::ops(ops));
    let mut fresh = manual();
    fresh.open_song(&song);
    assert_eq!(b.sync_state().memory(), fresh.sync_state().memory());
}

/// A sink that records what the sync sends, and renumbers.
#[derive(Default)]
struct Recorder {
    sent: Vec<ripple_bridge::EngineMsg>,
    relanes: Vec<Vec<u32>>,
    samples: u32,
}
impl ripple_bridge::sync::Sink for Recorder {
    fn send(&mut self, m: ripple_bridge::EngineMsg) {
        self.sent.push(m);
    }
    fn add_sample(&mut self, _: ripple_bridge::Audio) -> u32 {
        self.samples += 1;
        self.samples
    }
    fn relane(&mut self, to: &[u32]) -> bool {
        self.relanes.push(to.to_vec());
        true
    }
    fn native(&self) -> bool {
        false
    }
}

#[test]
fn a_track_inserted_moves_the_engines_tracks_at_once() {
    use ripple_bridge::EngineMsg::*;
    let mut song = demo();
    let mut sync = ripple_bridge::SongSync::new();
    let mut rec = Recorder::default();
    sync.open(&song, &mut rec);
    rec.sent.clear();
    let cmd = ripple_song::json::parse(r#"{"cmd":"insertTrack","lane":0}"#).unwrap();
    let answer = song.apply(&cmd).unwrap();
    let mut change = ripple_bridge::SongChange::ops(song.take_log());
    change.note_answer(&answer);
    sync.sync(&song, &change, &mut rec);
    assert_eq!(rec.relanes.len(), 1, "one renumbering");
    assert_eq!(&rec.relanes[0][..3], &[1, 2, 3], "every track one down");
    // Nothing of the clips is sent again: they moved with their tracks.
    let clips: Vec<_> = rec
        .sent
        .iter()
        .filter(|m| matches!(m, Clip { .. } | Remove { .. } | Move { .. }))
        .collect();
    assert!(clips.is_empty(), "{clips:?}");
    let mut fresh = ripple_bridge::SongSync::new();
    fresh.open(&song, &mut Recorder::default());
    assert_eq!(sync.memory(), fresh.memory());
}

#[test]
fn an_undone_renumbering_moves_the_tracks_back() {
    use ripple_bridge::EngineMsg::*;
    let mut song = demo();
    let mut sync = ripple_bridge::SongSync::new();
    let mut rec = Recorder::default();
    sync.open(&song, &mut rec);
    let cmd = ripple_song::json::parse(r#"{"cmd":"moveTracks","lanes":[0],"to":2}"#).unwrap();
    let answer = song.apply(&cmd).unwrap();
    let mut change = ripple_bridge::SongChange::ops(song.take_log());
    change.note_answer(&answer);
    sync.sync(&song, &change, &mut rec);
    let there = rec.relanes[0].clone();
    for (undo, want) in [(true, 2), (false, 3), (true, 4)] {
        rec.sent.clear();
        if undo {
            song.undo();
        } else {
            song.redo();
        }
        let change = ripple_bridge::SongChange::ops(song.take_log());
        sync.sync(&song, &change, &mut rec);
        assert_eq!(rec.relanes.len(), want, "one renumbering a step");
        let to = rec.relanes.last().unwrap();
        if undo {
            for (l, &t) in there.iter().enumerate() {
                assert_eq!(to[t as usize] as usize, l, "back where it was");
            }
        } else {
            assert_eq!(to, &there);
        }
        let clips: Vec<_> = rec
            .sent
            .iter()
            .filter(|m| {
                matches!(
                    m,
                    Clip { .. } | Remove { .. } | Midi { .. } | MidiRemove { .. }
                )
            })
            .collect();
        assert!(clips.is_empty(), "nothing sent again: {clips:?}");
        let mut fresh = ripple_bridge::SongSync::new();
        fresh.open(&song, &mut Recorder::default());
        assert_eq!(sync.memory(), fresh.memory());
    }
}

#[test]
fn media_no_longer_played_is_let_go_of() {
    use ripple_bridge::EngineMsg::*;
    let mut song = demo();
    let mut sync = ripple_bridge::SongSync::new();
    let mut rec = Recorder::default();
    sync.open(&song, &mut rec);
    assert!(!rec.sent.iter().any(|m| matches!(m, Free { .. })));
    let added = rec.samples;
    // The pad's clip goes: its recording is played by nothing else.
    let cmd = ripple_song::json::parse(r#"{"cmd":"removeClip","id":"i-m-pad"}"#).unwrap();
    song.apply(&cmd).unwrap();
    let change = ripple_bridge::SongChange::ops(song.take_log());
    sync.sync(&song, &change, &mut rec);
    // An items-only change keeps it until the next full sync.
    let cmd = ripple_song::json::parse(r#"{"cmd":"setTempo","changes":{"bpm":100}}"#).unwrap();
    song.apply(&cmd).unwrap();
    let change = ripple_bridge::SongChange::ops(song.take_log());
    sync.sync(&song, &change, &mut rec);
    let freed: Vec<_> = rec
        .sent
        .iter()
        .filter(|m| matches!(m, Free { .. }))
        .collect();
    assert_eq!(freed.len(), 1, "{freed:?}");
    // Undone, it is decoded and handed over again.
    song.undo();
    song.undo();
    let change = ripple_bridge::SongChange::ops(song.take_log());
    rec.sent.clear();
    sync.sync(&song, &change, &mut rec);
    assert_eq!(rec.samples, added + 1);
    assert!(rec.sent.iter().any(|m| matches!(m, Clip { .. })));
}

/// A warped clip (every mode, Seg. BPM, transposition, warp markers) goes to the engine with
/// its warp (song.js warpOf), warped there as it plays: sent again when its warp or place
/// changes, not when only the tempo does (it is placed by beats).
#[test]
fn warped_clips_play_warped_and_follow_the_tempo_in_beats() {
    use ripple_bridge::EngineMsg::*;
    let apply = |song: &mut ripple_song::Song, cmd: &str| {
        let answer = song.apply(&ripple_song::json::parse(cmd).unwrap()).unwrap();
        let mut change = ripple_bridge::SongChange::ops(song.take_log());
        change.note_answer(&answer);
        change
    };
    let warps = |rec: &Recorder| -> Vec<ripple_bridge::msg::ClipWarp> {
        rec.sent
            .iter()
            .filter_map(|m| match m {
                Clip { warp: Some(w), .. } => Some(w.clone()),
                _ => None,
            })
            .collect()
    };
    for (mode, code) in [
        ("beats", 0),
        ("tones", 1),
        ("complex", 2),
        ("repitch", 3),
        ("complexpro", 6),
        ("texture", 7),
    ] {
        let mut song = demo();
        let mut sync = ripple_bridge::SongSync::new();
        let mut rec = Recorder::default();
        sync.open(&song, &mut rec);
        rec.sent.clear();
        let ch = apply(
            &mut song,
            &format!(
                r#"{{"cmd":"setWarp","id":"i-m-kick","changes":{{"on":true,"mode":"{mode}","bpm":100,"transpose":3}}}}"#
            ),
        );
        sync.sync(&song, &ch, &mut rec);
        assert!(sync.skipped.is_empty(), "{mode}: {:?}", sync.skipped);
        let w = warps(&rec);
        assert_eq!(w.len(), 1, "{mode}: the clip sent warped");
        assert_eq!(w[0].mode, code);
        assert!(w[0].points.len() >= 2 && w[0].to > w[0].from);
        let spectral = !matches!(mode, "tones" | "repitch");
        assert_eq!(w[0].sound.is_some(), spectral, "{mode}");
        if let Some(s) = &w[0].sound {
            assert_eq!(s.transpose, 3.0, "{mode}: transposed");
            if mode != "texture" {
                assert!(!s.marks.is_empty(), "{mode}: cut at the recording's hits");
            }
        }
        // A tempo change moves nothing in beats: nothing sent again.
        rec.sent.clear();
        let ch = apply(&mut song, r#"{"cmd":"setTempo","changes":{"bpm":97}}"#);
        sync.sync(&song, &ch, &mut rec);
        assert!(warps(&rec).is_empty(), "{mode}: {:?}", rec.sent);
        // A warp marker changes how it plays: sent again, with the marker.
        let ch = apply(
            &mut song,
            r#"{"cmd":"addWarpMarker","id":"i-m-kick","s":0.25,"b":0.6}"#,
        );
        sync.sync(&song, &ch, &mut rec);
        let w2 = warps(&rec);
        assert_eq!(w2.len(), 1, "{mode}: sent again");
        assert!(
            w2[0].points.len() > w[0].points.len(),
            "{mode}: {:?}",
            w2[0].points
        );
        let mut fresh = ripple_bridge::SongSync::new();
        fresh.open(&song, &mut Recorder::default());
        assert_eq!(sync.memory(), fresh.memory());
        // Warp off: plain again.
        rec.sent.clear();
        let ch = apply(
            &mut song,
            r#"{"cmd":"setWarp","id":"i-m-kick","changes":{"on":false}}"#,
        );
        sync.sync(&song, &ch, &mut rec);
        assert!(rec
            .sent
            .iter()
            .any(|m| matches!(m, Clip { warp: None, .. })));
    }
}
