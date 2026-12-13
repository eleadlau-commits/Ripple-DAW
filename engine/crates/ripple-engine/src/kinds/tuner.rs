//! Tuner: a meter. Its unit is Spectrum's ([`crate::kinds::spectrum::ProbeUnit`]): it passes
//! the sound on and keeps its last frames in its probe; the page finds their pitch with
//! [`pitch_of`] (YIN: A. de Cheveigné and H. Kawahara, "YIN, a fundamental frequency estimator
//! for speech and music", JASA 111(4), 2002; no code copied).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::kinds::spectrum::{ProbeUnit, PROBE_N};
use crate::SAMPLE_RATE;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 83;
pub const FLOATS: usize = PROBE_N;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/tuner.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 83,
    key: "tuner",
    name: "Tuner",
    role: Role::Audio,
    about: "Shows the pitch of the sound at this point in the chain, the note and how many cents off it is. It changes nothing in the sound.",
    fields: &[
        Field::flag("on", "On", true),
    ],
    presets: &[
        ("Tuner", &[]),
    ],
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "tuner", FLOATS, Role::Audio, |_| {
    Box::<ProbeUnit>::default()
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

// ---- Pitch ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

/// The pitch of `x` (YIN), with how clear it is (1 - its aperiodicity, 0..1): `None` for
/// silence or noise. Looks between 30 Hz and 2 kHz over the last 2048 frames of `x`. `x` is
/// at the standard rate.
pub fn pitch_of(x: &[f32]) -> Option<(f32, f32)> {
    pitch_of_at(x, SAMPLE_RATE as f32)
}

/// [`pitch_of`] for frames at sample rate `fs` (above 48 kHz the lowest pitch it looks for
/// rises: 57 Hz at 96 kHz).
pub fn pitch_of_at(x: &[f32], fs: f32) -> Option<(f32, f32)> {
    const W: usize = 1024;
    let lo = (fs / 2000.0) as usize;
    let hi = ((fs / 30.0) as usize).min(1700 - 2);
    if x.len() < W + hi + 2 {
        return None;
    }
    let x = &x[x.len() - W - hi - 2..];
    let energy: f32 = x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
    if energy < 1e-7 {
        return None;
    }
    // The difference function and its cumulative mean normalised form (YIN steps 2 and 3).
    let mut d = [0.0f32; 1700];
    let hi = hi.min(d.len() - 2);
    let mut sum = 0.0f32;
    let mut best: Option<usize> = None;
    let mut dn = [1.0f32; 1700];
    for tau in 1..=hi + 1 {
        let mut s = 0.0f32;
        for j in 0..W {
            let e = x[j] - x[j + tau];
            s += e * e;
        }
        d[tau] = s;
        sum += s;
        dn[tau] = if sum > 0.0 { s * tau as f32 / sum } else { 1.0 };
    }
    // Step 4: the first dip under the threshold, followed to its bottom.
    const THRESHOLD: f32 = 0.15;
    let mut tau = lo.max(2);
    while tau < hi {
        if dn[tau] < THRESHOLD {
            while tau + 1 < hi && dn[tau + 1] < dn[tau] {
                tau += 1;
            }
            best = Some(tau);
            break;
        }
        tau += 1;
    }
    let tau = best?;
    // Step 5: parabolic interpolation between the neighbours.
    let (a, b, c) = (dn[tau - 1], dn[tau], dn[tau + 1]);
    let den = a - 2.0 * b + c;
    let shift = if den.abs() > 1e-9 {
        (0.5 * (a - c) / den).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let hz = fs / (tau as f32 + shift);
    Some((hz, (1.0 - b).clamp(0.0, 1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / FS).sin())
            .collect()
    }

    #[test]
    fn yin_finds_the_pitch() {
        for hz in [41.2f32, 82.4, 110.0, 220.0, 440.0, 1046.5] {
            let x = sine(hz, 0.5, 4096);
            let (f, clear) = pitch_of(&x).expect("a pitch");
            let cents = 1200.0 * (f / hz).log2();
            assert!(cents.abs() < 3.0, "{hz}: {f} ({cents} cents)");
            assert!(clear > 0.8);
        }
        // A sawtooth (rich in harmonics) is found at its fundamental, not an octave up.
        let saw: Vec<f32> = (0..4096)
            .map(|i| ((i as f32 * 196.0 / FS).fract() - 0.5) * 0.6)
            .collect();
        let (f, _) = pitch_of(&saw).unwrap();
        assert!((1200.0 * (f / 196.0).log2()).abs() < 5.0, "{f}");
        assert!(pitch_of(&vec![0.0; 4096]).is_none());
        let mut n = crate::fx2::Noise(3);
        let noise: Vec<f32> = (0..4096).map(|_| n.sample()).collect();
        assert!(pitch_of(&noise).is_none_or(|(_, c)| c < 0.9));
    }
}
