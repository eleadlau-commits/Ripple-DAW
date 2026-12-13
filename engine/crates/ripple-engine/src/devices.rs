//! More of a track's built-in devices: a saturator, a gate and a utility, plus the order a
//! track's devices run in ([`Chain`]). Like `fx`, each device owns its state, takes its settings
//! as a small `Copy` struct and never allocates.

// ---- The chain ----

/// One of a track's devices. `Plugins` is its VST3 insert slots, in slot order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Plugins,
    Eq,
    Comp,
    Saturator,
    Gate,
    Utility,
    /// The built-in reverb and delay, with dry/wet (a return's start all wet).
    Reverb,
    Delay,
    AutoFilter,
    Chorus,
    Phaser,
    Multiband,
    /// The bus compressor, the Limiter, EQ Eight and Redux ([`crate::inserts`]).
    Glue,
    Limiter,
    Eq8,
    Redux,
}

impl Device {
    /// Every device, by its code (its index here) and name, as the page names them.
    pub const ALL: [(Device, &'static str); DEVICES] = [
        (Device::Plugins, "plugins"),
        (Device::Eq, "eq"),
        (Device::Comp, "comp"),
        (Device::Saturator, "saturator"),
        (Device::Gate, "gate"),
        (Device::Utility, "utility"),
        (Device::Reverb, "reverb"),
        (Device::Delay, "delay"),
        (Device::AutoFilter, "autoFilter"),
        (Device::Chorus, "chorus"),
        (Device::Phaser, "phaser"),
        (Device::Multiband, "multiband"),
        (Device::Glue, "glue"),
        (Device::Limiter, "limiter"),
        (Device::Eq8, "eq8"),
        (Device::Redux, "redux"),
    ];

    pub fn from_code(code: u32) -> Option<Device> {
        Self::ALL.get(code as usize).map(|d| d.0)
    }

    pub fn from_name(name: &str) -> Option<Device> {
        Self::ALL.iter().find(|d| d.1 == name).map(|d| d.0)
    }
}

/// How many kinds of device a track can hold, one of each.
pub const DEVICES: usize = 16;

/// The devices a track runs, in order. A device left out is not run, whatever its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chain {
    list: [Device; DEVICES],
    len: u8,
}

impl Default for Chain {
    /// Every device, the gate first. Only the plug-ins, EQ and compressor existed before, in
    /// that order; the rest start switched off, so older songs sound the same.
    fn default() -> Self {
        Self::new(&[
            Device::Gate,
            Device::Plugins,
            Device::Eq,
            Device::Comp,
            Device::Saturator,
            Device::Utility,
            Device::AutoFilter,
            Device::Chorus,
            Device::Phaser,
            Device::Reverb,
            Device::Delay,
            Device::Multiband,
            Device::Glue,
            Device::Limiter,
            Device::Eq8,
            Device::Redux,
        ])
        .expect("a valid chain")
    }
}

impl Chain {
    /// A chain of these devices in this order, or `None` if one appears twice.
    pub fn new(devices: &[Device]) -> Option<Chain> {
        if devices.len() > DEVICES {
            return None;
        }
        for (i, d) in devices.iter().enumerate() {
            if devices[..i].contains(d) {
                return None;
            }
        }
        let mut list = [Device::Plugins; DEVICES];
        list[..devices.len()].copy_from_slice(devices);
        Some(Chain {
            list,
            len: devices.len() as u8,
        })
    }

    pub fn devices(&self) -> &[Device] {
        &self.list[..self.len as usize]
    }

    pub fn has(&self, d: Device) -> bool {
        self.devices().contains(&d)
    }
}

// ---- The devices ----
//
// The Saturator, Gate and Utility are devices in files of their own
// ([`crate::kinds::saturator`], [`crate::kinds::gate`], [`crate::kinds::utility`]); here under
// their old names for the track's built-in chain and everything else that uses them.

pub use crate::kinds::gate::{gate_open, Gate, GateSettings};
pub use crate::kinds::saturator::{drive_makeup, Curve, Saturator, SaturatorSettings};
pub use crate::kinds::utility::{
    dc_block, dc_block_with, width_frame, Utility, UtilitySettings, DC_POLE,
};

/// tanh(x) ≈ x(135135 + 17325x² + 378x⁴ + x⁶) / (135135 + 62370x² + 3150x⁴ + 28x⁶).
#[inline]
pub fn fast_tanh(x: f32) -> f32 {
    let x = x.clamp(-5.0, 5.0);
    let x2 = x * x;
    let n = x * (135_135.0 + x2 * (17_325.0 + x2 * (378.0 + x2)));
    let d = 135_135.0 + x2 * (62_370.0 + x2 * (3_150.0 + 28.0 * x2));
    (n / d).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin())
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn chains_hold_each_device_once() {
        assert!(Chain::new(&[Device::Eq, Device::Eq]).is_none());
        let c = Chain::new(&[Device::Utility, Device::Eq]).unwrap();
        assert_eq!(c.devices(), &[Device::Utility, Device::Eq]);
        assert!(!c.has(Device::Comp));
        assert_eq!(Chain::default().devices().len(), DEVICES);
        assert_eq!(Device::from_name("saturator"), Some(Device::Saturator));
        assert_eq!(Device::from_code(5), Some(Device::Utility));
        assert_eq!(Device::from_code(6), Some(Device::Reverb));
        assert_eq!(Device::from_code(7), Some(Device::Delay));
        assert_eq!(Device::from_code(11), Some(Device::Multiband));
        assert_eq!(Device::from_name("autoFilter"), Some(Device::AutoFilter));
        assert_eq!(Device::from_code(12), Some(Device::Glue));
        assert_eq!(Device::from_name("eq8"), Some(Device::Eq8));
        assert_eq!(Device::from_code(15), Some(Device::Redux));
        assert_eq!(Device::from_code(16), None);
    }

    #[test]
    fn curves_are_odd_bounded_and_their_integrals_match() {
        for curve in [
            Curve::Warm,
            Curve::Soft,
            Curve::Hard,
            Curve::Tape,
            Curve::Fold,
        ] {
            for i in -40..=40 {
                let x = i as f32 * 0.1;
                let y = curve.shape(x);
                assert!(y.abs() <= 1.0 + 1e-6);
                assert!((y + curve.shape(-x)).abs() < 1e-6);
                // The integral's slope is the curve.
                let h = 1e-2;
                if curve == Curve::Hard && (x.abs() - 1.0).abs() < 2.0 * h {
                    continue; // the kink
                }
                let slope = (curve.integral(x + h) - curve.integral(x - h)) / (2.0 * h);
                assert!((slope - y).abs() < 2e-3, "{curve:?} at {x}: {slope} vs {y}");
            }
            assert!(curve.integral(0.0).abs() < 1e-6);
            // Equal steps fall back to the curve itself.
            assert!((curve.step(0.3, 0.3) - curve.shape(0.3)).abs() < 1e-6);
        }
    }

    #[test]
    fn the_saturator_keeps_quiet_sounds_at_their_level_and_bounds_loud_ones() {
        let mut s = Saturator::default();
        s.set(&SaturatorSettings {
            on: true,
            drive_db: 18.0,
            ..Default::default()
        });
        // A -12 dB sine comes out at about its own level, however hard it is driven.
        let mid = sine(200.0, 0.25, 4800);
        let (mut l, mut r) = (mid.clone(), mid.clone());
        s.process(&mut l, &mut r);
        let ratio = peak(&l[480..]) / 0.25;
        assert!((0.9..1.1).contains(&ratio), "level x{ratio}");

        let loud = sine(200.0, 1.0, 4800);
        let (mut l, mut r) = (loud.clone(), loud);
        s.process(&mut l, &mut r);
        // Squashed: the peak comes down towards the -12 dB reference times the curve's ceiling.
        assert!(peak(&l[480..]) < 0.7);
        assert!(l.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn the_saturator_off_or_dry_leaves_the_sound_alone() {
        let x = sine(300.0, 0.9, 512);
        let mut s = Saturator::default();
        let (mut l, mut r) = (x.clone(), x.clone());
        s.process(&mut l, &mut r);
        assert_eq!(l, x);
        s.set(&SaturatorSettings {
            on: true,
            mix: 0.0,
            ..Default::default()
        });
        let (mut l, mut r) = (x.clone(), x.clone());
        s.process(&mut l, &mut r);
        for (a, b) in l.iter().zip(&x) {
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn anti_aliasing_lowers_what_folds_back() {
        // A hard-clipped 7.1 kHz sine: its odd harmonics above 24 kHz fold back to frequencies
        // that are not multiples of 7.1 kHz. Measure the energy at one of them (11.7 kHz,
        // where the 5th harmonic, 35.5 kHz, lands), with and without the averaging.
        let f = 7100.0;
        let x = sine(f, 1.0, 9600);
        let drive = 8.0f32;
        let naive: Vec<f32> = x.iter().map(|v| Curve::Hard.shape(v * drive)).collect();
        let mut x0 = 0.0;
        let aa: Vec<f32> = x
            .iter()
            .map(|v| {
                let x1 = v * drive;
                let y = Curve::Hard.step(x0, x1);
                x0 = x1;
                y
            })
            .collect();
        let at = |y: &[f32], freq: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, v) in y.iter().enumerate() {
                let w = std::f64::consts::TAU * freq as f64 * i as f64 / 48_000.0;
                re += *v as f64 * w.cos();
                im += *v as f64 * w.sin();
            }
            (re * re + im * im).sqrt()
        };
        let alias = 48_000.0 - 5.0 * f; // 12.5 kHz
        assert!(at(&aa, alias) < 0.6 * at(&naive, alias));
    }

    #[test]
    fn the_oversampled_saturator_aliases_less_and_its_dry_part_lines_up() {
        // A hard-clipped 9 kHz sine: in band its only harmonics are 9 and 18 kHz; everything
        // else that comes out (the power left once those are taken away) folded back.
        let x = sine(9000.0, 0.9, 48_000);
        let aliased = |y: &[f32]| {
            let y = &y[4800..];
            let n = y.len() as f64;
            let total = y.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / n;
            let harmonics: f64 = [9000.0, 18_000.0]
                .iter()
                .map(|f| {
                    let (mut re, mut im) = (0.0f64, 0.0f64);
                    for (i, v) in y.iter().enumerate() {
                        let w = std::f64::consts::TAU * f * i as f64 / 48_000.0;
                        re += *v as f64 * w.cos();
                        im += *v as f64 * w.sin();
                    }
                    2.0 * (re * re + im * im) / (n * n)
                })
                .sum();
            (total - harmonics).max(1e-30).sqrt()
        };
        let mut level = [0.0; 3];
        for (k, oversample) in [1, 2, 4].into_iter().enumerate() {
            let mut s = Saturator::default();
            s.set(&SaturatorSettings {
                on: true,
                curve: Curve::Hard,
                drive_db: 18.0,
                oversample,
                ..Default::default()
            });
            assert_eq!(s.latency(), [0, 31, 37][k]);
            let (mut l, mut r) = (x.clone(), x.clone());
            for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
                s.process(a, b);
            }
            level[k] = aliased(&l);
        }
        let db = |a: f64, b: f64| 20.0 * (a / b).log10();
        assert!(db(level[1], level[0]) < -20.0, "{level:?}");
        assert!(db(level[2], level[0]) < -30.0, "{level:?}");
        // Half dry, half wet with no drive at -40 dB (where the curves are straight): the dry
        // part meets the wet one, so nothing cancels.
        for curve in [Curve::Warm, Curve::Tape, Curve::Fold] {
            let mut s = Saturator::default();
            s.set(&SaturatorSettings {
                on: true,
                curve,
                drive_db: 0.0,
                mix: 0.5,
                oversample: 4,
                ..Default::default()
            });
            let q = sine(12_000.0, 0.01, 4800);
            let (mut l, mut r) = (q.clone(), q.clone());
            for (a, b) in l.chunks_mut(100).zip(r.chunks_mut(100)) {
                s.process(a, b);
            }
            let ratio = peak(&l[2400..]) / 0.01;
            assert!((0.95..1.06).contains(&ratio), "{curve:?}: x{ratio}");
        }
    }

    #[test]
    fn the_fast_tanh_is_close() {
        for i in -1000..=1000 {
            let x = i as f32 * 0.01;
            assert!((fast_tanh(x) - x.tanh()).abs() < 1e-4, "{x}");
        }
    }

    #[test]
    fn the_dc_blocker_takes_out_an_offset_and_keeps_the_rest() {
        let mut u = Utility::default();
        u.set(&UtilitySettings {
            on: true,
            dc: true,
            ..Default::default()
        });
        let x: Vec<f32> = sine(200.0, 0.3, 48_000).iter().map(|v| v + 0.4).collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            u.process(a, b);
        }
        let mean = l[24_000..].iter().sum::<f32>() / 24_000.0;
        assert!(mean.abs() < 1e-3, "{mean}");
        assert!((peak(&l[24_000..]) - 0.3).abs() < 0.01);
    }

    #[test]
    fn the_gate_opens_at_the_threshold_and_closes_below_its_return() {
        assert!(gate_open(false, -30.0, -40.0, 3.0));
        assert!(!gate_open(false, -41.0, -40.0, 3.0));
        assert!(gate_open(true, -42.0, -40.0, 3.0));
        assert!(!gate_open(true, -44.0, -40.0, 3.0));
    }

    #[test]
    fn the_gate_silences_what_is_below_it_after_its_hold_and_release() {
        let mut g = Gate::default();
        g.set(&GateSettings {
            on: true,
            threshold_db: -30.0,
            hold_ms: 10.0,
            release_ms: 5.0,
            ..Default::default()
        });
        // Loud passes untouched (after the first frames).
        let loud = sine(200.0, 0.5, 2400);
        let (mut l, mut r) = (loud.clone(), loud.clone());
        g.process(&mut l, &mut r, None);
        assert!((peak(&l) - 0.5).abs() < 0.01);
        // Quiet (-46 dB) dies away within hold plus a few release times.
        let quiet = sine(200.0, 0.005, 4800);
        let (mut l, mut r) = (quiet.clone(), quiet);
        g.process(&mut l, &mut r, None);
        assert!(peak(&l[..240]) > 0.004, "held open first");
        assert!(peak(&l[2400..]) < 1e-5);
        assert!(g.reduction < -60.0);
    }

    #[test]
    fn a_closed_gate_settles_exactly_so_its_gain_never_goes_denormal() {
        for range_db in [-80.0, -40.0] {
            let mut g = Gate::default();
            g.set(&GateSettings {
                on: true,
                threshold_db: -30.0,
                hold_ms: 0.0,
                release_ms: 50.0,
                range_db,
                ..Default::default()
            });
            let (mut l, mut r) = (vec![1e-4f32; 128], vec![1e-4f32; 128]);
            for _ in 0..4000 {
                g.process(&mut l, &mut r, None);
                l.fill(1e-4);
                r.fill(1e-4);
            }
            assert_eq!(g.env, g.closed_gain, "range {range_db}");
            assert!(g.env == 0.0 || g.env.is_normal());
        }
    }

    #[test]
    fn the_gate_can_listen_to_a_key() {
        let mut g = Gate::default();
        g.set(&GateSettings {
            on: true,
            threshold_db: -30.0,
            hold_ms: 0.0,
            ..Default::default()
        });
        let x = sine(200.0, 0.005, 2400); // well below the threshold on its own
        let key = vec![0.5f32; 2400];
        let (mut l, mut r) = (x.clone(), x.clone());
        g.process(&mut l, &mut r, Some((&key, &key)));
        assert!((peak(&l) - 0.005).abs() < 1e-4);
    }

    #[test]
    fn utility_width_mono_and_phase() {
        let (l0, r0) = (0.8f32, 0.2f32);
        let (a, b) = width_frame(l0, r0, 1.0);
        assert!((a - l0).abs() < 1e-6 && (b - r0).abs() < 1e-6);
        let (a, b) = width_frame(l0, r0, 0.0);
        assert!((a - 0.5).abs() < 1e-6 && (b - 0.5).abs() < 1e-6);

        let mut u = Utility::default();
        u.set(&UtilitySettings {
            on: true,
            mono: true,
            invert_right: true,
            gain_db: -6.0206,
            ..Default::default()
        });
        let (mut l, mut r) = (vec![l0; 64], vec![r0; 64]);
        u.process(&mut l, &mut r);
        // Right flipped to -0.2, summed to mono 0.3, halved.
        assert!((l[63] - 0.15).abs() < 1e-4 && (r[63] - 0.15).abs() < 1e-4);
    }

    #[test]
    fn bass_mono_takes_the_low_end_out_of_the_side_only() {
        let mut u = Utility::default();
        u.set(&UtilitySettings {
            on: true,
            bass_mono_hz: 200.0,
            ..Default::default()
        });
        let mut side = |freq: f32| {
            // A pure side signal: left and right opposite.
            let x = sine(freq, 0.5, 9600);
            let (mut l, mut r) = (x.clone(), x.iter().map(|v| -v).collect::<Vec<_>>());
            // In blocks, as the engine runs it: a new filter glides in over one block.
            for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
                u.process(a, b);
            }
            peak(&l[4800..])
        };
        let low = side(40.0);
        assert!(low < 0.05, "{low}");
        assert!(side(4000.0) > 0.45);
        // The mid passes untouched.
        let x = sine(40.0, 0.5, 4800);
        let (mut l, mut r) = (x.clone(), x.clone());
        u.process(&mut l, &mut r);
        assert!((peak(&l[2400..]) - 0.5).abs() < 0.01);
    }
}
