mod common;
use common::*;
use ripple_bridge::EngineBridge;
fn run(cmds: &[String]) -> Option<usize> {
    ripple_bridge::registry::install();
    let mut song = demo();
    let mut live = manual();
    live.open_song(&song);
    for c in cmds {
        let mut change = ripple_bridge::SongChange::default();
        match c.as_str() {
            "undo" => { song.undo(); }
            "redo" => { song.redo(); }
            _ => { if let Ok(a) = song.apply(&ripple_song::json::parse(c).unwrap()) { change.note_answer(&a); } }
        }
        change.ops = song.take_log();
        live.song_changed(&song, &change);
        live.process(128);
    }
    let mut fresh = manual();
    fresh.open_song(&song);
    if live.sync_state().memory() != fresh.sync_state().memory() { return Some(0); }
    let a = play_from_start(&mut live, 48_000 * 4);
    let b = play_from_start(&mut fresh, 48_000 * 4);
    first_difference(&a, &b)
}
#[test]
fn minimise() {
    let mut cmds: Vec<String> = std::fs::read_to_string("/tmp/cmds117.txt").unwrap().lines().map(String::from).collect();
    eprintln!("FULL {:?}", run(&cmds));
    if std::env::var("ONLY").is_ok() { panic!(); }
    assert!(run(&cmds).is_some());
    let mut i = 0;
    while i < cmds.len() {
        let mut t = cmds.clone();
        t.remove(i);
        if run(&t).is_some() { cmds = t; } else { i += 1; }
    }
    for c in &cmds { eprintln!("MIN {c}"); }
    panic!();
}
#[derive(Default)]
struct Rec { n: u32 }
impl ripple_bridge::sync::Sink for Rec {
    fn send(&mut self, m: ripple_bridge::EngineMsg) { eprintln!("MSG {}", m.to_json()); }
    fn add_sample(&mut self, _: ripple_bridge::Audio) -> u32 { self.n += 1; self.n }
    fn relane(&mut self, to: &[u32]) -> bool { eprintln!("MSG relane {to:?}"); true }
    fn native(&self) -> bool { true }
}
#[test]
fn msgs() {
    ripple_bridge::registry::install();
    let cmds: Vec<String> = std::fs::read_to_string("/tmp/cmds117.txt").unwrap().lines().map(String::from).collect();
    let mut song = demo();
    let mut sync = ripple_bridge::SongSync::new();
    let mut rec = Rec::default();
    sync.open(&song, &mut rec);
    for c in &cmds {
        eprintln!("MSG ---- {c}");
        let mut change = ripple_bridge::SongChange::default();
        if let Ok(a) = song.apply(&ripple_song::json::parse(c).unwrap()) { change.note_answer(&a); }
        change.ops = song.take_log();
        sync.sync(&song, &change, &mut rec);
    }
    eprintln!("MSG ---- FRESH");
    let mut fresh = ripple_bridge::SongSync::new();
    fresh.open(&song, &mut Rec::default());
    panic!();
}
