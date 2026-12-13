//! Spectrum: a meter. It passes the sound on untouched and keeps its last frames in a probe the
//! page reads ([`read_probe`]) and draws. Tuner ([`crate::kinds::tuner`]) is the same unit on
//! another probe. Neither works out anything at the device's rate: the page reads the probe's
//! frames at the engine's.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 82;
/// How many numbers a Spectrum or a Tuner takes: on, and its probe (`1 +` its index).
pub const PROBE_N: usize = 2;
pub const FLOATS: usize = PROBE_N;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/spectrum.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 82,
    key: "spectrum",
    name: "Spectrum",
    role: Role::Audio,
    about: "Shows the track’s spectrum at this point in the chain. It changes nothing in the sound.",
    fields: &[
        Field::flag("on", "On", true),
    ],
    presets: &[
        ("Spectrum", &[]),
    ],
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "spectrum", FLOATS, Role::Audio, |_| {
    Box::<ProbeUnit>::default()
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

// ---- The probes ----

/// How many probes there are (Spectrum and Tuner devices showing at once), and the frames each
/// keeps (as many as the output's spectrum analyser reads, [`crate::master::SCOPE`]).
pub const PROBES: usize = 16;
pub const PROBE_FRAMES: usize = crate::master::SCOPE;

/// One probe: a ring of the last frames a Spectrum or Tuner heard (mono, f32 bits), and how
/// many it has written.
struct Probe {
    ring: [AtomicU32; PROBE_FRAMES],
    at: AtomicUsize,
}

#[allow(clippy::declare_interior_mutable_const)]
const PROBE: Probe = Probe {
    ring: [const { AtomicU32::new(0) }; PROBE_FRAMES],
    at: AtomicUsize::new(0),
};

/// The probes, shared by every engine in the process: the page gives each Spectrum and Tuner
/// a number of its own (1..=[`PROBES`]) in its settings, and reads that probe back
/// ([`read_probe`]). Written by the audio thread with relaxed stores (no locks); a reader may
/// see a block half-written, which a meter doesn't mind.
static PROBE_RINGS: [Probe; PROBES] = [PROBE; PROBES];

/// Writes frames (left and right averaged) into probe `i`.
fn write_probe(i: usize, left: &[f32], right: &[f32]) {
    let Some(p) = PROBE_RINGS.get(i) else {
        return;
    };
    let mut at = p.at.load(Ordering::Relaxed);
    for (l, r) in left.iter().zip(right) {
        p.ring[at % PROBE_FRAMES].store((0.5 * (l + r)).to_bits(), Ordering::Relaxed);
        at = at.wrapping_add(1);
    }
    p.at.store(at, Ordering::Release);
}

/// Copies probe `i`'s last [`PROBE_FRAMES`] frames, oldest first, into `out` (silence for a
/// probe that doesn't exist). Returns how many frames it has heard in all.
pub fn read_probe(i: usize, out: &mut [f32]) -> usize {
    let Some(p) = PROBE_RINGS.get(i) else {
        out.fill(0.0);
        return 0;
    };
    let at = p.at.load(Ordering::Acquire);
    let n = out.len().min(PROBE_FRAMES);
    for (k, o) in out[..n].iter_mut().enumerate() {
        let j = at.wrapping_sub(n).wrapping_add(k) % PROBE_FRAMES;
        *o = f32::from_bits(p.ring[j].load(Ordering::Relaxed));
    }
    at
}

/// The probe a Spectrum's or Tuner's numbers name (`1 +` its index), if any.
pub fn probe_of(v: &[f32]) -> Option<usize> {
    let k = v.get(1).copied().unwrap_or(0.0);
    (k.is_finite() && k >= 1.0 && k < PROBES as f32 + 1.0).then(|| k as usize - 1)
}

/// A Spectrum or a Tuner: passes the sound on untouched and keeps its last frames in its probe.
#[derive(Default)]
pub struct ProbeUnit {
    on: bool,
    probe: Option<usize>,
}

impl Unit for ProbeUnit {
    fn set(&mut self, v: &[f32]) {
        self.on = v.first().is_some_and(|x| *x != 0.0);
        self.probe = probe_of(v);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        if let (true, Some(p)) = (self.on, self.probe) {
            write_probe(p, l, r);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = crate::SAMPLE_RATE as f32;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / FS).sin())
            .collect()
    }

    fn run(u: &mut dyn Unit, l: &mut [f32], r: &mut [f32]) {
        let ctx = Ctx {
            clock: crate::effects::Clock::STOPPED,
            keys: [None; crate::chain::SIDECHAINS],
            lookahead: false,
            cpu: None,
            io: crate::external::Io::NONE,
            sample_rate: crate::SAMPLE_RATE as f32,
        };
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            u.process(bl, br, &ctx);
        }
    }

    #[test]
    fn a_probe_keeps_the_last_frames() {
        let mut u = ProbeUnit::default();
        // Probe 16 (the last), so other tests' probes don't meet it.
        u.set(&[1.0, PROBES as f32]);
        let mut l = sine(440.0, 0.5, PROBE_FRAMES + 300);
        let mut r = l.clone();
        let want = l.clone();
        run(&mut u, &mut l, &mut r);
        assert_eq!(l, want, "it passes the sound on");
        let mut out = vec![0.0; PROBE_FRAMES];
        read_probe(PROBES - 1, &mut out);
        assert_eq!(out[..], want[300..]);
        // Off, or with no probe: nothing written, nothing breaks.
        u.set(&[0.0, PROBES as f32]);
        run(&mut u, &mut vec![9.0; 64], &mut vec![9.0; 64]);
        read_probe(PROBES - 1, &mut out);
        assert_eq!(out[..], want[300..]);
        assert_eq!(read_probe(99, &mut out), 0);
        assert!(out.iter().all(|x| *x == 0.0));
    }
}
