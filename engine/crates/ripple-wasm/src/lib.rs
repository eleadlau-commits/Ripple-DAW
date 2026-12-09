//! Ripple's engine for the browser: a plain WebAssembly module with C-style exports, loaded
//! inside an AudioWorklet (see `app/web/engine-worklet.js`). No JavaScript glue is generated, so
//! the worklet can instantiate it directly.
//!
//! The worklet is single-threaded, so the controller and the engine live side by side here and
//! `rl_process` frees returned audio after each block (outside the engine's own `process`).
//!
//! Audio goes in through staging buffers: `rl_sample_new(frames)` returns an id, JavaScript writes
//! the left and right channels at `rl_sample_ptr(id, 0|1)`, then `rl_sample_commit(id)` makes it
//! usable by clips.

use ripple_engine::{new, Clip, Command, Config, Controller, Engine, Sample};
use std::cell::RefCell;
use std::sync::Arc;

enum Slot {
    Staging(Vec<f32>, Vec<f32>),
    Ready(Arc<Sample>),
    Empty,
}

struct State {
    engine: Engine,
    ctl: Controller,
    samples: Vec<Slot>,
    out: [Vec<f32>; 2],
    /// The right channel's peak, kept from the last `rl_master_peak(0)` (which takes both).
    master_right: f32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R: Default>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| s.borrow_mut().as_mut().map(f).unwrap_or_default())
}

fn send(st: &mut State, c: Command) -> i32 {
    match st.ctl.send(c) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

/// Sets up the engine. Call once before anything else. Returns 0.
#[no_mangle]
pub extern "C" fn rl_init(max_block: u32, tracks: u32, clips_per_track: u32) -> i32 {
    let config = Config {
        max_block: max_block as usize,
        tracks: tracks as usize,
        clips_per_track: clips_per_track as usize,
        queue: 8192,
    };
    let (engine, ctl) = new(config);
    let out = [vec![0.0; max_block as usize], vec![0.0; max_block as usize]];
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            engine,
            ctl,
            samples: Vec::new(),
            out,
            master_right: 0.0,
        })
    });
    0
}

/// A new staging buffer of `frames` frames; returns its id.
#[no_mangle]
pub extern "C" fn rl_sample_new(frames: u32) -> u32 {
    with(|st| {
        let slot = Slot::Staging(vec![0.0; frames as usize], vec![0.0; frames as usize]);
        match st.samples.iter().position(|s| matches!(s, Slot::Empty)) {
            Some(i) => {
                st.samples[i] = slot;
                i as u32
            }
            None => {
                st.samples.push(slot);
                (st.samples.len() - 1) as u32
            }
        }
    })
}

/// Where to write channel 0 (left) or 1 (right) of a staging buffer; 0 if there is none.
#[no_mangle]
pub extern "C" fn rl_sample_ptr(id: u32, channel: u32) -> usize {
    with(|st| match st.samples.get_mut(id as usize) {
        Some(Slot::Staging(l, r)) => (if channel == 0 { l } else { r }).as_mut_ptr() as usize,
        _ => 0,
    })
}

/// Makes a written staging buffer usable by clips. Returns 0, or -1 if `id` isn't staging.
#[no_mangle]
pub extern "C" fn rl_sample_commit(id: u32) -> i32 {
    with(|st| match st.samples.get_mut(id as usize) {
        Some(slot @ Slot::Staging(..)) => {
            if let Slot::Staging(l, r) = std::mem::replace(slot, Slot::Empty) {
                *slot = Slot::Ready(Arc::new(Sample::new(l, r)));
            }
            0
        }
        _ => -1,
    })
}

/// Forgets a sample here; clips already using it keep it until they are removed.
#[no_mangle]
pub extern "C" fn rl_sample_free(id: u32) {
    with(|st| {
        if let Some(slot) = st.samples.get_mut(id as usize) {
            *slot = Slot::Empty;
        }
    })
}

/// Places a sample on a track. Positions are in frames (as doubles, JavaScript's numbers).
/// Returns 0, -1 if the queue is full, -2 if the sample isn't ready.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rl_clip_add(
    track: u32,
    clip: u32,
    sample: u32,
    start: f64,
    offset: f64,
    len: f64,
    gain: f32,
    fade_in: u32,
    fade_out: u32,
) -> i32 {
    with(|st| {
        let Some(Slot::Ready(s)) = st.samples.get(sample as usize) else {
            return -2;
        };
        let c = Clip {
            id: clip,
            start: start.max(0.0) as u64,
            offset: offset.max(0.0) as u64,
            len: len.max(0.0) as u64,
            gain,
            fade_in,
            fade_out,
            sample: s.clone(),
        };
        send(
            st,
            Command::AddClip {
                track: track as usize,
                clip: c,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_clip_remove(track: u32, clip: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::RemoveClip {
                track: track as usize,
                id: clip,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_clip_move(track: u32, clip: u32, start: f64) -> i32 {
    with(|st| {
        send(
            st,
            Command::MoveClip {
                track: track as usize,
                id: clip,
                start: start.max(0.0) as u64,
            },
        )
    })
}

/// Takes every clip off every track (samples stay staged and committed).
#[no_mangle]
pub extern "C" fn rl_clip_clear() -> i32 {
    with(|st| send(st, Command::RemoveAllClips))
}

#[no_mangle]
pub extern "C" fn rl_play() -> i32 {
    with(|st| send(st, Command::Play))
}

#[no_mangle]
pub extern "C" fn rl_stop() -> i32 {
    with(|st| send(st, Command::Stop))
}

#[no_mangle]
pub extern "C" fn rl_seek(frame: f64) -> i32 {
    with(|st| send(st, Command::Seek(frame.max(0.0) as u64)))
}

#[no_mangle]
pub extern "C" fn rl_master_gain(gain: f32) -> i32 {
    with(|st| send(st, Command::SetMasterGain(gain)))
}

#[no_mangle]
pub extern "C" fn rl_track_gain(track: u32, gain: f32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackGain {
                track: track as usize,
                gain,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_track_pan(track: u32, pan: f32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackPan {
                track: track as usize,
                pan,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_track_mute(track: u32, mute: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackMute {
                track: track as usize,
                mute: mute != 0,
            },
        )
    })
}

#[no_mangle]
pub extern "C" fn rl_track_solo(track: u32, solo: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetTrackSolo {
                track: track as usize,
                solo: solo != 0,
            },
        )
    })
}

/// Makes the next `frames` frames (at most max_block) into the output buffers.
#[no_mangle]
pub extern "C" fn rl_process(frames: u32) {
    with(|st| {
        let n = (frames as usize).min(st.out[0].len());
        let [l, r] = &mut st.out;
        st.engine.process(&mut l[..n], &mut r[..n]);
        st.ctl.collect();
    })
}

/// Where the last block's channel 0 (left) or 1 (right) is.
#[no_mangle]
pub extern "C" fn rl_out_ptr(channel: u32) -> usize {
    with(|st| st.out[(channel as usize).min(1)].as_ptr() as usize)
}

#[no_mangle]
pub extern "C" fn rl_position() -> f64 {
    with(|st| st.ctl.status().position() as f64)
}

#[no_mangle]
pub extern "C" fn rl_track_peak(track: u32) -> f32 {
    with(|st| st.ctl.status().take_track_peak(track as usize))
}

/// The master peak since the last read. Channel 0 takes both channels' peaks (resetting them),
/// so read channel 0 first, then channel 1.
#[no_mangle]
pub extern "C" fn rl_master_peak(channel: u32) -> f32 {
    with(|st| {
        if channel == 0 {
            let [l, r] = st.ctl.status().take_master_peak();
            st.master_right = r;
            l
        } else {
            std::mem::take(&mut st.master_right)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_a_staged_sample_through_the_exports() {
        rl_init(128, 4, 4);
        let id = rl_sample_new(256);
        for ch in 0..2 {
            let p = rl_sample_ptr(id, ch) as *mut f32;
            assert_ne!(p as usize, 0);
            // SAFETY: the staging buffer has 256 frames.
            unsafe { std::slice::from_raw_parts_mut(p, 256).fill(0.5) };
        }
        assert_eq!(
            rl_clip_add(0, 1, id, 0.0, 0.0, 256.0, 1.0, 0, 0),
            -2,
            "not committed yet"
        );
        assert_eq!(rl_sample_commit(id), 0);
        assert_eq!(rl_clip_add(0, 1, id, 0.0, 0.0, 256.0, 1.0, 0, 0), 0);
        rl_sample_free(id);
        rl_play();
        rl_process(128);
        rl_process(128);
        // SAFETY: the output buffers hold max_block frames.
        let out = unsafe { std::slice::from_raw_parts(rl_out_ptr(0) as *const f32, 128) };
        // Centre pan is constant power: 0.5 · cos(π/4) on each side.
        assert!((out[10] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
        assert_eq!(rl_position(), 256.0);
        assert!(rl_track_peak(0) > 0.3);
        // Both master channels report, read in order 0 then 1.
        assert!(rl_master_peak(0) > 0.3);
        assert!(rl_master_peak(1) > 0.3);
        assert_eq!(rl_master_peak(1), 0.0, "taken");
    }
}
