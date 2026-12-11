//! Track routing for the browser: Audio From (taps, a return, resampling), MIDI From and To,
//! several sidechain sources, the crossfader and the punch locators.

use super::{send, with};
use ripple_engine::{Command, Side, Tap};

fn lane(v: i32) -> Option<usize> {
    usize::try_from(v).ok()
}

/// What a track records and monitors in place of the input: track (or `RETURN_LANE + r`, or
/// `MASTER_TRACK` 0xffff) `from` at tap 0 pre FX, 1 post FX, 2 post mixer; -1 for the interface.
#[no_mangle]
pub extern "C" fn rl_audio_from(track: u32, from: i32, tap: u32) -> i32 {
    let from = lane(from).map(|l| (l, Tap::from_code(tap)));
    with(|st| {
        send(
            st,
            Command::SetAudioFrom {
                track: track as usize,
                from,
            },
        )
    })
}

/// The track an instrument track also plays the MIDI of (-1: none).
#[no_mangle]
pub extern "C" fn rl_midi_from(track: u32, from: i32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetMidiFrom {
                track: track as usize,
                from: lane(from),
            },
        )
    })
}

/// The track a track's MIDI goes to in place of its own instrument (-1: its own).
#[no_mangle]
pub extern "C" fn rl_midi_to(track: u32, to: i32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetMidiTo {
                track: track as usize,
                to: lane(to),
            },
        )
    })
}

/// Source `index` (0..3) of one of a track's sidechains (`key` 0..4; its compressors and gates
/// name the one they hear in their numbers): track `source` (-1: none) at `tap`.
#[no_mangle]
pub extern "C" fn rl_sidechain_source(
    track: u32,
    key: u32,
    index: u32,
    source: i32,
    tap: u32,
) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetSidechainSource {
                track: track as usize,
                key: key as usize,
                index: index as usize,
                source: lane(source),
                tap: Tap::from_code(tap),
            },
        )
    })
}

/// A track's crossfader side: 0 none, 1 A, 2 B.
#[no_mangle]
pub extern "C" fn rl_crossfade(track: u32, side: u32) -> i32 {
    let side = match side {
        1 => Some(Side::A),
        2 => Some(Side::B),
        _ => None,
    };
    with(|st| {
        send(
            st,
            Command::SetCrossfade {
                track: track as usize,
                side,
            },
        )
    })
}

/// Where the crossfader is, -1 (A) to 1 (B).
#[no_mangle]
pub extern "C" fn rl_crossfader(pos: f32) -> i32 {
    with(|st| send(st, Command::SetCrossfader(pos)))
}

/// The punch-in and punch-out locators, frames (below 0: off).
#[no_mangle]
pub extern "C" fn rl_punch(start: f64, end: f64) -> i32 {
    let at = |v: f64| (v >= 0.0).then_some(v as u64);
    with(|st| {
        send(
            st,
            Command::SetPunch {
                start: at(start),
                end: at(end),
            },
        )
    })
}
