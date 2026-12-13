//! Round four's exports: the Analog synth, the Electric piano and the Sampler's modes
//! (`rl_synth3`), a Hybrid Reverb's own impulse response (`rl_device_ir`), and the Spectrum
//! and Tuner devices' probes (`rl_probe_ptr` on the engine's instance; `rl_pitch` on the page's
//! analyser instance, next to `rl_spectrum`).

use super::{ready, send, with, with_spectrum};
use ripple_engine::kinds::{spectrum, tuner};
use ripple_engine::Command;

/// Where to write the settings for `rl_synth3` (in the order each kind's `from_floats` reads).
#[no_mangle]
pub extern "C" fn rl_synth3_ptr() -> usize {
    with(|st| st.synth3.as_mut_ptr() as usize)
}

/// Gives a track's built-in instrument the settings written at `rl_synth3_ptr`: `kind` 1 the
/// Sampler's mode and slices, 6 the Analog synth, 7 the Electric piano.
#[no_mangle]
pub extern "C" fn rl_synth3(track: u32, kind: u32) -> i32 {
    with(|st| {
        let floats = Box::new(st.synth3);
        send(
            st,
            Command::SetSynth3 {
                track: track as usize,
                kind: kind.min(255) as u8,
                floats,
            },
        )
    })
}

/// Gives the Hybrid Reverb in `slot` of a track the sample `sample` (from `rl_sample_new`) as
/// its impulse response. -2 if the sample isn't ready.
#[no_mangle]
pub extern "C" fn rl_device_ir(track: u32, slot: u32, sample: i32) -> i32 {
    with(|st| match ready(st, sample) {
        Ok(Some(s)) => match st.ctl.device_ir(track as usize, slot as usize, &s) {
            Ok(()) => 0,
            Err(_) => -1,
        },
        Ok(None) => -2,
        Err(e) => e,
    })
}

/// Copies probe `probe` (0..`spectrum::PROBES`, a Spectrum's or Tuner's) out and returns where its
/// last `spectrum::PROBE_FRAMES` frames are, oldest first.
#[no_mangle]
pub extern "C" fn rl_probe_ptr(probe: u32) -> usize {
    with(|st| {
        spectrum::read_probe(probe as usize, &mut st.probe);
        st.probe.as_ptr() as usize
    })
}

thread_local! {
    static PITCH: std::cell::Cell<[f32; 2]> = const { std::cell::Cell::new([0.0; 2]) };
}

/// The pitch of the frames written at `rl_spectrum_in_ptr` (a probe's, for the Tuner): returns
/// where two numbers are, the frequency (Hz, 0 for none) and how clear it is (0..1).
#[no_mangle]
pub extern "C" fn rl_pitch() -> usize {
    let found = with_spectrum(|(_, frames, _)| tuner::pitch_of(frames));
    PITCH.with(|p| {
        p.set(found.map_or([0.0, 0.0], |(hz, c)| [hz, c]));
        p.as_ptr() as usize
    })
}
