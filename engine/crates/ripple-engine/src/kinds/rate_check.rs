//! What the rate tests of the devices ported onto their context's sample rate share (tests only):
//! the rates they run at and a sine's gain through a device.

/// The rates every ported device is checked at: CD, the standard rate, and twice it.
pub const RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];

/// Frames a block, as the engine runs them.
pub const BLOCK: usize = 128;

/// A gain in dB.
pub fn db(g: f32) -> f32 {
    20.0 * g.max(1e-12).log10()
}

/// `secs` of a sine at `freq` Hz (peak `amp`) at sample rate `fs`.
pub fn sine_at(fs: f32, freq: f32, amp: f32, secs: f32) -> Vec<f32> {
    let n = (fs * secs) as usize;
    (0..n)
        .map(|i| amp * (std::f64::consts::TAU * freq as f64 * i as f64 / fs as f64).sin() as f32)
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Runs `l`/`r` through `run` in blocks of [`BLOCK`].
pub fn blocks(l: &mut [f32], r: &mut [f32], mut run: impl FnMut(&mut [f32], &mut [f32])) {
    for (a, b) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
        run(a, b);
    }
}

/// The gain of a sine at `freq` (half a second, the second half measured) through `run`.
pub fn sine_gain(fs: f32, freq: f32, run: impl FnMut(&mut [f32], &mut [f32])) -> f32 {
    let x = sine_at(fs, freq, 0.25, 0.5);
    let (mut l, mut r) = (x.clone(), x.clone());
    blocks(&mut l, &mut r, run);
    let h = x.len() / 2;
    rms(&l[h..]) / rms(&x[h..])
}

/// The first frame at which `x` goes above `level` (in magnitude).
pub fn first_above(x: &[f32], level: f32) -> Option<usize> {
    x.iter().position(|v| v.abs() > level)
}

/// A device's context at sample rate `fs`, stopped, at 120 BPM.
pub fn ctx(fs: f32) -> crate::chain::Ctx<'static> {
    crate::chain::Ctx {
        clock: crate::effects::Clock {
            playing: false,
            quarters: 0.0,
            frames_per_beat: fs as f64 / 2.0,
        },
        keys: [None; crate::chain::SIDECHAINS],
        lookahead: false,
        cpu: None,
        io: crate::external::Io::NONE,
        sample_rate: fs,
    }
}

/// What a kind's maker gets at sample rate `fs`.
pub fn make_ctx(fs: f32) -> crate::chain::MakeCtx {
    crate::chain::MakeCtx {
        max_block: 512,
        lookahead: false,
        sample_rate: fs,
    }
}

/// Makes kind `code` at sample rate `fs` with numbers `v`.
pub fn unit(code: u16, fs: f32, v: &[f32]) -> Box<dyn crate::chain::Unit> {
    let k = crate::chain::kind(code).expect("a registered kind");
    let mut u = (k.make)(&make_ctx(fs));
    let mut f = [0.0; crate::chain::FLOATS];
    f[..v.len()].copy_from_slice(v);
    u.set(&f);
    u
}

/// The gain of a sine at `freq` through kind `code` made at `fs` with numbers `v`.
pub fn kind_gain(code: u16, fs: f32, v: &[f32], freq: f32) -> f32 {
    let mut u = unit(code, fs, v);
    let c = ctx(fs);
    sine_gain(fs, freq, |l, r| u.process(l, r, &c))
}

/// An impulse at frame 0 of `secs` at `fs` through kind `code` (numbers `v`): the left output.
pub fn kind_impulse(code: u16, fs: f32, v: &[f32], secs: f32) -> Vec<f32> {
    let mut u = unit(code, fs, v);
    let c = ctx(fs);
    let n = (fs * secs) as usize;
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    l[0] = 1.0;
    r[0] = 1.0;
    blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
    l
}

/// The codes of the kinds ported onto the context's rate in M28 (legacy-a): the round-one
/// devices, the MIDI effects, the racks, the modulators and the instruments' parameters' holders.
pub const PORTED: [u16; 34] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, // round one
    32, 33, 34, 35, 36, 37, // MIDI effects
    64, 65, 66, 67, // racks
    84, 85, 86, // modulators
    96, 97, 98, 99, 100, 101, // instruments' parameters
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ported_kind_runs_cleanly_at_every_rate() {
        // Made at 44.1, 48 and 96 kHz, as made and with every number zero, each passes a second
        // of a loud sine through without a NaN, an infinity or a runaway level.
        for code in PORTED {
            let k = crate::chain::kind(code).unwrap_or_else(|| panic!("kind {code} registered"));
            for fs in RATES {
                for zeros in [false, true] {
                    let mut u = (k.make)(&make_ctx(fs));
                    if zeros {
                        u.set(&[0.0; crate::chain::FLOATS]);
                    }
                    let c = ctx(fs);
                    let x = sine_at(fs, 440.0, 0.9, 1.0);
                    let (mut l, mut r) = (x.clone(), x.clone());
                    blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
                    let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
                    assert!(
                        peak.is_finite() && peak < 8.0,
                        "{} at {fs}: peak {peak}",
                        k.name
                    );
                }
            }
        }
    }
}
