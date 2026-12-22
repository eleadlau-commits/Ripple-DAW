//! The controllers' and sync's side of the native bridge (N6 surfaces): controller messages
//! handed to the UI, the messages mappings take, and the sync settings reaching ripple-native.

use ripple_bridge::{ControlKind, ControlMsg, EngineBridge, Mapped, NativeBridge, SyncSettings};

#[test]
fn controller_messages_reach_the_ui_once() {
    let mut b = NativeBridge::manual_with(ripple_engine::Config {
        tracks: 4,
        ..Default::default()
    });
    assert!(b.take_controls().is_empty());
    b.push_control(ControlMsg::cc(0, 7, 64).from("nanoKONTROL2"));
    b.push_control(ControlMsg::note(0, 36, 100));
    let got = b.take_controls();
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].kind, ControlKind::Cc);
    assert!(b.take_controls().is_empty(), "handed over once");
    // The mapped messages are told to the MIDI path (it swallows them).
    b.set_mapped(&[Mapped {
        kind: ControlKind::Cc,
        channel: -1,
        number: 7,
        device: None,
    }]);
}

#[test]
fn sync_settings_reach_the_sync_side() {
    let mut b = NativeBridge::manual_with(ripple_engine::Config {
        tracks: 4,
        ..Default::default()
    });
    // Before anything is asked: Link off, nothing going out.
    let s = b.sync_status().expect("the desktop has a sync side");
    assert!(!s.link && !s.clock && s.peers == 0);
    b.link_tempo(133.0);
    b.set_sync(&SyncSettings {
        quantum: 8.0,
        follow_only: true,
        clock_out: true,
        ..Default::default()
    });
    let s = b.sync_status().unwrap();
    assert!(!s.link);
    assert_eq!(s.bpm, 133.0, "the song's tempo waits for the session");
    // No MIDI outputs here: clock out has nowhere to go.
    assert!(!s.clock);
    b.poll();
    assert!(b.take_link_events().is_empty());
    b.midi_out("Launchpad X", &[0x90, 11, 5]);
}
