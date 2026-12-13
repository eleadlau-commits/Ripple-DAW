//! Patch Effect: a Pure Data patch as an audio effect, Ripple's answer to Max for Live's audio
//! devices. The patch is the song's own (the page keeps its text and its file in the song's
//! `Patches` folder); it runs in a Pd instance of its own through libpd (`ripple-pd`, BSD-3),
//! hearing the track through `[adc~ 1 2]` and playing through `[dac~ 1 2]`. Its `[r param-NAME]`
//! receivers are the device's parameters (up to 16): automation, macros, clip envelopes,
//! modulators and MIDI mapping move them like any device's.
//!
//! The patch is loaded on the control side, when the device is made or its patch changes (its
//! numbers carry the patch's number, [`ripple_pd::patch::hash`], and the loaded patch follows
//! them as a Hybrid Reverb's impulse response does: [`crate::chain::Memory`]). On the audio
//! thread there are only Pd's ticks of 64 frames and the parameters' new values, sent before
//! the tick that hears them. Pd works in ticks of 64 frames, so the sound comes out 64 frames
//! late whatever the block size ([`ripple_pd::Stream`]); that latency is reported for delay
//! compensation. The browser's engine reaches libpd as a second module the page loads when a
//! song first needs a patch (ripple-pd, app/web/lite/pd-bridge.js); until it is there (or if it
//! isn't built) the device passes its sound through.

use ripple_device_sdk::{Check, Field, Manifest};
use crate::chain::{KindInfo, Memory, Role, Unit};
use crate::instrument::InstrumentInfo;
use ripple_pd::patch::{floats_hash, hash_floats};
use ripple_pd::{Loaded, Stream, MAX_PARAMS};
use std::any::Any;

/// Its code: saved by the page in songs (`core/devices/pd-effect.js` has the same). Never
/// change it.
pub const CODE: u16 = 95;
/// On, the patch's number (four numbers of 16 bits), then each parameter's position 0..1.
pub const FLOATS: usize = 1 + 4 + MAX_PARAMS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/pdEffect.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 95,
    key: "pdEffect",
    name: "Patch Effect",
    role: crate::chain::Role::Audio,
    about: "A Pure Data patch as an audio effect. The patch hears the track and plays back what it makes, and its param receivers become the device’s knobs. Pick one from the bundled library or load your own .pd file. Its Patch tab shows the patch, and Edit patch changes its boxes and wires in the app; in the desktop app, Edit in Pd opens it in Pure Data.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("patch0", "Patch 0", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("patch1", "Patch 1", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("patch2", "Patch 2", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("patch3", "Patch 3", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("p1", "Parameter 1", 0.0, 1.0, 0.8333333333333334, "%")
            .param("Parameter 1"),
        Field::linear("p2", "Parameter 2", 0.0, 1.0, 0.0, "%")
            .param("Parameter 2"),
        Field::linear("p3", "Parameter 3", 0.0, 1.0, 0.0, "%")
            .param("Parameter 3"),
        Field::linear("p4", "Parameter 4", 0.0, 1.0, 0.0, "%")
            .param("Parameter 4"),
        Field::linear("p5", "Parameter 5", 0.0, 1.0, 0.0, "%")
            .param("Parameter 5"),
        Field::linear("p6", "Parameter 6", 0.0, 1.0, 0.0, "%")
            .param("Parameter 6"),
        Field::linear("p7", "Parameter 7", 0.0, 1.0, 0.0, "%")
            .param("Parameter 7"),
        Field::linear("p8", "Parameter 8", 0.0, 1.0, 0.0, "%")
            .param("Parameter 8"),
        Field::linear("p9", "Parameter 9", 0.0, 1.0, 0.0, "%")
            .param("Parameter 9"),
        Field::linear("p10", "Parameter 10", 0.0, 1.0, 0.0, "%")
            .param("Parameter 10"),
        Field::linear("p11", "Parameter 11", 0.0, 1.0, 0.0, "%")
            .param("Parameter 11"),
        Field::linear("p12", "Parameter 12", 0.0, 1.0, 0.0, "%")
            .param("Parameter 12"),
        Field::linear("p13", "Parameter 13", 0.0, 1.0, 0.0, "%")
            .param("Parameter 13"),
        Field::linear("p14", "Parameter 14", 0.0, 1.0, 0.0, "%")
            .param("Parameter 14"),
        Field::linear("p15", "Parameter 15", 0.0, 1.0, 0.0, "%")
            .param("Parameter 15"),
        Field::linear("p16", "Parameter 16", 0.0, 1.0, 0.0, "%")
            .param("Parameter 16"),
    ],
    check: Check {
        card: "pdpatch",
        heard: &[],
    },
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "pdEffect", FLOATS, Role::Audio, |m| {
    Box::new(PdEffectUnit::at_rate(m.sample_rate))
})
.manifest(&MANIFEST)
.memory(Memory {
    key: |v| patch_at(v, 1),
    make: |v| load_at(v, 1),
})
.bench("Patch Effect (a gain patch)", || {
    let mut v = vec![0.0; FLOATS];
    v[0] = 1.0;
    v[1..5].copy_from_slice(&hash_floats(ripple_pd::register(GAIN_PATCH)));
    v[5] = 0.25;
    v
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// A patch that plays its input times its `gain` parameter (0..2, 1 at its default): the bench's
/// and the tests'.
pub const GAIN_PATCH: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 adc~ 1 2;\n\
#X obj 30 90 *~;\n\
#X obj 120 90 *~;\n\
#X obj 200 30 r param-gain;\n\
#X obj 30 150 dac~ 1 2;\n\
#X text 10 200 param gain 0 2 1 x;\n\
#X connect 0 0 1 0;\n\
#X connect 0 1 2 0;\n\
#X connect 3 0 1 1;\n\
#X connect 3 0 2 1;\n\
#X connect 1 0 4 0;\n\
#X connect 2 0 4 1;\n";

/// How long a patch is taken to ring on once its input stops (a patch may hold a delay or a
/// reverb, which the engine can't see).
const TAIL_SECONDS: u64 = 4;

/// Keeps a patch's text for the devices that name it (the desktop's `Msg::Pdpatch`); its number.
pub fn register(text: &str) -> u64 {
    ripple_pd::register(text)
}

/// Every loaded patch's console as JSON, for the page (the desktop's `Msg::Pdconsole`).
pub fn consoles_json() -> String {
    ripple_pd::console::reports_json()
}

// ---- What the three patch devices share (pd_midi.rs, pd_instrument.rs) ----

/// The patch number in a device's numbers from `at` on.
pub(crate) fn patch_at(v: &[f32], at: usize) -> Option<u64> {
    floats_hash(v.get(at..at + 4)?)
}

/// The patch named in a device's numbers from `at` on, loaded (control side: allocates).
pub(crate) fn load_at(v: &[f32], at: usize) -> Option<Box<dyn Any + Send>> {
    Loaded::load(patch_at(v, at)?).map(|l| Box::new(l) as Box<dyn Any + Send>)
}

/// A device's patch and settings: the number it names and its parameters' positions, and the
/// patch loaded for it (which plays only while it is the one named).
#[derive(Default)]
pub(crate) struct Held {
    pub hash: Option<u64>,
    pub shares: [f32; MAX_PARAMS],
    pub patch: Option<Box<Loaded>>,
}

impl Held {
    /// New numbers: the patch's from `at`, its parameters' after it.
    pub fn set(&mut self, v: &[f32], at: usize) {
        self.hash = patch_at(v, at);
        for (i, s) in self.shares.iter_mut().enumerate() {
            let x = v.get(at + 4 + i).copied().unwrap_or(0.0);
            *s = if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
        }
        self.apply();
    }

    fn apply(&mut self) {
        let shares = self.shares;
        if let Some(p) = self.playing() {
            for (i, s) in shares.iter().enumerate() {
                p.set_param(i, *s);
            }
        }
    }

    /// The patch, while it is the one the numbers name.
    pub fn playing(&mut self) -> Option<&mut Loaded> {
        let h = self.hash?;
        self.patch.as_deref_mut().filter(|p| p.hash() == h)
    }

    /// Takes a loaded patch (the one it held goes back); anything else comes straight back.
    pub fn give(&mut self, m: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        match m.downcast::<Loaded>() {
            Ok(l) => {
                let old = self.patch.replace(l);
                self.apply();
                old.map(|o| o as Box<dyn Any + Send>)
            }
            Err(m) => Some(m),
        }
    }
}

pub struct PdEffectUnit {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    held: Held,
    stream: Stream,
}

impl PdEffectUnit {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

}

impl Default for PdEffectUnit {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            held: Default::default(),
            stream: Default::default(),
        }
    }
}

impl Unit for PdEffectUnit {
    fn set(&mut self, v: &[f32]) {
        self.held.set(v, 1);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], _ctx: &crate::chain::Ctx) {
        let p = self.held.playing();
        self.stream.process(p, left, right);
    }
    fn latency(&self) -> usize {
        Stream::LATENCY
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        TAIL_SECONDS * self.fs as u64
    }
    fn give(&mut self, m: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        self.held.give(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::MakeCtx;

    fn floats(gain: f32) -> Vec<f32> {
        let mut v = vec![0.0; FLOATS];
        v[0] = 1.0;
        v[1..5].copy_from_slice(&hash_floats(ripple_pd::register(GAIN_PATCH)));
        v[5] = gain;
        v
    }

    #[test]
    fn the_patch_follows_its_numbers_and_plays_its_parameter() {
        let info = crate::chain::kind(CODE).unwrap();
        let mut u = (info.make)(&MakeCtx {
            max_block: 256,
            lookahead: false,
            sample_rate: crate::SAMPLE_RATE as f32,
        });
        let v = floats(1.0);
        u.set(&v);
        let ctx = crate::chain::Ctx {
            clock: crate::effects::Clock::STOPPED,
            keys: [None; crate::chain::SIDECHAINS],
            lookahead: false,
            cpu: None,
            io: crate::external::Io::NONE,
            sample_rate: crate::SAMPLE_RATE as f32,
        };
        // Without its patch yet: through, 64 frames late.
        let (mut l, mut r) = (vec![0.5; 256], vec![0.5; 256]);
        u.process(&mut l, &mut r, &ctx);
        assert_eq!((l[63], l[64]), (0.0, 0.5));
        assert!(u.give(crate::chain::memory(CODE, &v).unwrap()).is_none());
        let (mut l, mut r) = (vec![0.5; 256], vec![0.5; 256]);
        u.process(&mut l, &mut r, &ctx);
        assert!((l[200] - 1.0).abs() < 1e-6, "{}", l[200]); // gain 2
        u.set(&floats(0.0));
        let (mut l, mut r) = (vec![0.5; 256], vec![0.5; 256]);
        u.process(&mut l, &mut r, &ctx);
        assert!(l[128..].iter().all(|x| *x == 0.0));
        // Another patch named: through until it arrives.
        let mut other = floats(0.0);
        other[1] += 1.0;
        u.set(&other);
        assert_eq!(crate::chain::memory_key(CODE, &other), patch_at(&other, 1));
        assert!(crate::chain::memory(CODE, &other).is_none()); // nobody registered it
        let (mut l, mut r) = (vec![0.5; 256], vec![0.5; 256]);
        u.process(&mut l, &mut r, &ctx);
        assert_eq!(l[200], 0.5);
        assert_eq!(u.latency(), 64);
    }
}
