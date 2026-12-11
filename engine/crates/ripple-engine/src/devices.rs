//! More of a track's built-in devices: a saturator, a gate and a utility, plus the order a
//! track's devices run in ([`Chain`]). Like `fx`, each device owns its state, takes its settings
//! as a small `Copy` struct and never allocates.

use crate::fx::{coef_ms, db_to_gain, gain_to_db, Biquad, Coefs};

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

// ---- Saturator ----

/// The saturator's curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Curve {
    /// tanh: rounds off smoothly, like an analogue stage.
    #[default]
    Warm,
    /// A cubic that reaches full level at 1: gentler at low drive, then flat.
    Soft,
    /// Hard clipping at full level.
    Hard,
    /// An arctangent: a softer knee than Warm, and it keeps rising (tape's gentle compression).
    Tape,
    /// A sine wavefolder: past full level the wave folds back down, bright and metallic.
    Fold,
}

impl Curve {
    pub fn from_index(i: u32) -> Curve {
        match i {
            1 => Curve::Soft,
            2 => Curve::Hard,
            3 => Curve::Tape,
            4 => Curve::Fold,
            _ => Curve::Warm,
        }
    }

    /// The curve at `x`.
    pub fn shape(self, x: f32) -> f32 {
        match self {
            Curve::Warm => x.tanh(),
            Curve::Soft => {
                if x.abs() >= 1.0 {
                    x.signum()
                } else {
                    1.5 * (x - x * x * x / 3.0)
                }
            }
            Curve::Hard => x.clamp(-1.0, 1.0),
            Curve::Tape => std::f32::consts::FRAC_2_PI * (x * TAPE_K).atan(),
            Curve::Fold => (x * std::f32::consts::FRAC_PI_2).sin(),
        }
    }

    /// The curve, with tanh as a rational approximation (Lambert's continued fraction to the
    /// 7th order: within 1e-4 everywhere, clamped past ±5), for the oversampled path.
    #[inline]
    pub fn smooth_shape(self, x: f32) -> f32 {
        match self {
            Curve::Warm => fast_tanh(x),
            c => c.shape(x),
        }
    }

    /// An antiderivative of the curve, for anti-aliasing (zero at 0, even).
    pub fn integral(self, x: f32) -> f32 {
        let a = x.abs();
        match self {
            // ln cosh x, written so it can't overflow.
            Curve::Warm => a + (-2.0 * a).exp().ln_1p() - std::f32::consts::LN_2,
            Curve::Soft => {
                if a >= 1.0 {
                    a - 0.375
                } else {
                    let x2 = x * x;
                    1.5 * (x2 / 2.0 - x2 * x2 / 12.0)
                }
            }
            Curve::Hard => {
                if a >= 1.0 {
                    a - 0.5
                } else {
                    x * x / 2.0
                }
            }
            // ∫ (2/π) atan(kx) dx = (2/π) (x atan(kx) - ln(1 + k²x²) / 2k).
            Curve::Tape => {
                let k = TAPE_K;
                std::f32::consts::FRAC_2_PI
                    * (a * (k * a).atan() - (k * k * a * a).ln_1p() / (2.0 * k))
            }
            // ∫ sin(kx) dx = (1 - cos(kx)) / k.
            Curve::Fold => {
                let k = std::f32::consts::FRAC_PI_2;
                (1.0 - (k * a).cos()) / k
            }
        }
    }

    /// One anti-aliased step from the previous input `x0` to `x1`: the curve's average between
    /// them (first-order antiderivative anti-aliasing). Half a frame late, like any such filter.
    pub fn step(self, x0: f32, x1: f32) -> f32 {
        let d = x1 - x0;
        if d.abs() < 1e-4 {
            self.shape(0.5 * (x0 + x1))
        } else {
            (self.integral(x1) - self.integral(x0)) / d
        }
    }
}

/// tanh(x) ≈ x(135135 + 17325x² + 378x⁴ + x⁶) / (135135 + 62370x² + 3150x⁴ + 28x⁶).
#[inline]
pub fn fast_tanh(x: f32) -> f32 {
    let x = x.clamp(-5.0, 5.0);
    let x2 = x * x;
    let n = x * (135_135.0 + x2 * (17_325.0 + x2 * (378.0 + x2)));
    let d = 135_135.0 + x2 * (62_370.0 + x2 * (3_150.0 + 28.0 * x2));
    (n / d).clamp(-1.0, 1.0)
}

/// The Tape curve's steepness: (2/π) atan(kx) has slope 1 at 0 with k = π/2.
const TAPE_K: f32 = std::f32::consts::FRAC_PI_2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SaturatorSettings {
    pub on: bool,
    pub curve: Curve,
    /// Gain into the curve, dB.
    pub drive_db: f32,
    /// A tilt after the curve: negative darker, positive brighter, dB at the top end.
    pub tone_db: f32,
    /// How much of the saturated sound is heard, 0..1.
    pub mix: f32,
    pub output_db: f32,
    /// 1 (anti-aliased by its antiderivative), 2 or 4 times the rate through halfband filters
    /// ([`crate::inserts::Oversampler`]); oversampled, it is a little late (compensated).
    pub oversample: u32,
}

impl Default for SaturatorSettings {
    fn default() -> Self {
        Self {
            on: false,
            curve: Curve::Warm,
            drive_db: 6.0,
            tone_db: 0.0,
            mix: 1.0,
            output_db: 0.0,
            oversample: 1,
        }
    }
}

/// How much louder the curve makes a quiet signal at `drive` (as a gain), so the output can be
/// brought back down: the saturator stays about as loud as it gets more driven.
pub fn drive_makeup(curve: Curve, drive: f32) -> f32 {
    // The curve's level for a -12 dBFS sine peak, against the input's.
    let x = 0.25f32;
    // A fold can come back to nothing: never lift more than 4 times.
    x / curve.shape(x * drive).abs().max(x / 4.0)
}

/// The longest the oversampled Saturator delays its dry sound by, frames (a power of two).
const DRY_DELAY: usize = 64;

#[derive(Debug, Clone, Copy, Default)]
pub struct Saturator {
    s: SaturatorSettings,
    /// The gains in use at the end of the last block: drive, wet, dry.
    current: [f32; 3],
    /// The last input to the curve, per channel.
    last: [f32; 2],
    tone: Biquad,
    /// Oversampled: each channel's filters, and the dry sound delayed to meet the wet.
    os: [crate::inserts::Oversampler; 2],
    dry: [DryLine; 2],
    dry_pos: usize,
}

#[derive(Debug, Clone, Copy)]
struct DryLine([f32; DRY_DELAY]);

impl Default for DryLine {
    fn default() -> Self {
        Self([0.0; DRY_DELAY])
    }
}

impl Saturator {
    fn gains(s: &SaturatorSettings) -> [f32; 3] {
        let drive = db_to_gain(s.drive_db);
        let out = db_to_gain(s.output_db);
        let mix = s.mix.clamp(0.0, 1.0);
        [
            drive,
            mix * out * drive_makeup(s.curve, drive),
            (1.0 - mix) * out,
        ]
    }

    /// The oversampling factor in use: 1, 2 or 4.
    fn factor(s: &SaturatorSettings) -> u32 {
        match s.oversample {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
        }
    }

    /// The frames it makes the sound late (oversampled and on).
    pub fn latency(&self) -> usize {
        if self.s.on {
            crate::inserts::Oversampler::latency(Self::factor(&self.s))
        } else {
            0
        }
    }

    pub fn set(&mut self, s: &SaturatorSettings) {
        if (s.on && !self.s.on) || (s.on && Self::factor(s) != Self::factor(&self.s)) {
            *self = Saturator::default();
            self.current = Self::gains(s);
        }
        self.s = *s;
        self.tone.set(Coefs::high_shelf(3000.0, s.tone_db));
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let factor = Self::factor(&self.s);
        if factor > 1 {
            return self.process_oversampled(left, right, factor);
        }
        let n = left.len();
        let to = Self::gains(&self.s);
        let from = self.current;
        let curve = self.s.curve;
        for (c, ch) in [&mut *left, &mut *right].into_iter().enumerate() {
            let mut x0 = self.last[c];
            let mut i0 = curve.integral(x0);
            for (i, v) in ch.iter_mut().enumerate() {
                let t = (i + 1) as f32 / n as f32;
                let g = |k: usize| from[k] + (to[k] - from[k]) * t;
                let x1 = *v * g(0);
                let i1 = curve.integral(x1);
                let d = x1 - x0;
                let y = if d.abs() < 1e-4 {
                    curve.shape(0.5 * (x0 + x1))
                } else {
                    (i1 - i0) / d
                };
                x0 = x1;
                i0 = i1;
                *v = y * g(1) + *v * g(2);
            }
            self.last[c] = if x0.is_finite() { x0 } else { 0.0 };
        }
        self.current = to;
        self.tone.process(left, right);
    }

    /// The curve at `factor` times the rate; the dry part is delayed as much as the wet.
    fn process_oversampled(&mut self, left: &mut [f32], right: &mut [f32], factor: u32) {
        let n = left.len();
        let to = Self::gains(&self.s);
        let from = self.current;
        let curve = self.s.curve;
        let late = crate::inserts::Oversampler::latency(factor);
        let start = self.dry_pos;
        for (c, ch) in [&mut *left, &mut *right].into_iter().enumerate() {
            let (os, dry) = (&mut self.os[c], &mut self.dry[c].0);
            // The curves with corners (hard clip, fold) make harmonics that fall off slowly:
            // antiderivative anti-aliasing at the higher rate too softens what little the
            // halfbands let fold back. The smooth ones need only the oversampling.
            let kinked = matches!(curve, Curve::Hard | Curve::Fold);
            let mut x0 = self.last[c];
            let mut pos = start;
            let os_block = crate::inserts::OS_BLOCK;
            for (k, part) in ch.chunks_mut(os_block).enumerate() {
                let m = part.len();
                let mut wet = [0.0f32; 64];
                let mut dryd = [0.0f32; 64];
                for (i, v) in part.iter().enumerate() {
                    let t = (k * os_block + i + 1) as f32 / n as f32;
                    wet[i] = v * (from[0] + (to[0] - from[0]) * t);
                    dry[pos] = *v;
                    dryd[i] = dry[(pos + DRY_DELAY - late) & (DRY_DELAY - 1)];
                    pos = (pos + 1) & (DRY_DELAY - 1);
                }
                os.run(factor, &mut wet[..m], |b| {
                    if kinked {
                        for v in b.iter_mut() {
                            let x1 = *v;
                            *v = curve.step(x0, x1);
                            x0 = x1;
                        }
                    } else {
                        for v in b.iter_mut() {
                            *v = curve.smooth_shape(*v);
                        }
                    }
                });
                for (i, v) in part.iter_mut().enumerate() {
                    let t = (k * os_block + i + 1) as f32 / n as f32;
                    let g = |q: usize| from[q] + (to[q] - from[q]) * t;
                    *v = wet[i] * g(1) + dryd[i] * g(2);
                }
            }
            self.last[c] = if x0.is_finite() { x0 } else { 0.0 };
            if c == 1 {
                self.dry_pos = pos;
            }
        }
        self.current = to;
        self.tone.process(left, right);
    }
}

// ---- Gate ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateSettings {
    pub on: bool,
    /// It opens above this level, dBFS.
    pub threshold_db: f32,
    /// And closes this far below the threshold (hysteresis, dB), so it doesn't chatter.
    pub return_db: f32,
    /// How far down it turns the sound while closed, dB (negative; -80 or lower is silence).
    pub range_db: f32,
    pub attack_ms: f32,
    /// How long it stays open once the sound falls below the closing level.
    pub hold_ms: f32,
    pub release_ms: f32,
}

impl Default for GateSettings {
    fn default() -> Self {
        Self {
            on: false,
            threshold_db: -40.0,
            return_db: 3.0,
            range_db: -80.0,
            attack_ms: 0.5,
            hold_ms: 20.0,
            release_ms: 100.0,
        }
    }
}

/// Whether the gate is open after hearing level `x_db`: it opens at the threshold and closes
/// `ret` dB below it.
pub fn gate_open(open: bool, x_db: f32, threshold: f32, ret: f32) -> bool {
    if open {
        x_db >= threshold - ret.max(0.0)
    } else {
        x_db >= threshold
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Gate {
    s: GateSettings,
    attack: f32,
    release: f32,
    hold: u32,
    closed_gain: f32,
    open: bool,
    /// Frames it stays open after falling below the closing level.
    held: u32,
    /// The gain in use, 0..1 (closed_gain..1).
    env: f32,
    /// How far down it is now, dB (for a meter).
    pub reduction: f32,
}

impl Gate {
    pub fn set(&mut self, s: &GateSettings) {
        if s.on && !self.s.on {
            *self = Gate::default();
            self.env = 1.0;
            self.open = true;
        }
        self.s = *s;
        self.attack = coef_ms(s.attack_ms);
        self.release = coef_ms(s.release_ms);
        self.hold = (s.hold_ms.max(0.0) * 0.001 * crate::SAMPLE_RATE as f32) as u32;
        self.closed_gain = if s.range_db <= -80.0 {
            0.0
        } else {
            db_to_gain(s.range_db.min(0.0))
        };
    }

    /// Gates the block; `key` (the same length) is what it listens to in place of the sound
    /// itself, for a sidechain.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        self.reduction = 0.0;
        if !self.s.on {
            return;
        }
        let s = self.s;
        let open_at = db_to_gain(s.threshold_db);
        let close_at = db_to_gain(s.threshold_db - s.return_db.max(0.0));
        let mut env = self.env;
        let mut lowest = 1.0f32;
        for i in 0..left.len() {
            let x = match key {
                Some((kl, kr)) => kl[i].abs().max(kr[i].abs()),
                None => left[i].abs().max(right[i].abs()),
            };
            // gate_open, in gains: no logarithm per frame.
            if x >= open_at || (self.open && x >= close_at) {
                self.open = true;
                self.held = self.hold;
            } else if self.held > 0 {
                self.held -= 1;
            } else {
                self.open = false;
            }
            let target = if self.open { 1.0 } else { self.closed_gain };
            let a = if target > env {
                self.attack
            } else {
                self.release
            };
            // Within a hair (-100 dB) of the target, land on it: the gap would otherwise stall
            // a rounding step away, or shrink into denormals.
            let d = env - target;
            env = target + if d.abs() < 1e-5 { 0.0 } else { a * d };
            lowest = lowest.min(env);
            left[i] *= env;
            right[i] *= env;
        }
        self.env = if env.is_finite() { env } else { 1.0 };
        self.reduction = gain_to_db(lowest).max(-80.0);
    }
}

// ---- Utility ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UtilitySettings {
    pub on: bool,
    pub gain_db: f32,
    /// Stereo width: 0 mono, 1 as it is, up to 4 (400%).
    pub width: f32,
    pub mono: bool,
    /// Below this frequency the sound is made mono (Hz); 0 is off.
    pub bass_mono_hz: f32,
    pub invert_left: bool,
    pub invert_right: bool,
    /// Takes out DC (a 5 Hz one-pole high-pass on each channel).
    pub dc: bool,
}

impl Default for UtilitySettings {
    fn default() -> Self {
        Self {
            on: false,
            gain_db: 0.0,
            width: 1.0,
            mono: false,
            bass_mono_hz: 0.0,
            invert_left: false,
            invert_right: false,
            dc: false,
        }
    }
}

/// The DC blocker's pole: a 5 Hz corner.
const DC_POLE: f32 = 1.0 - std::f32::consts::TAU * 5.0 / 48_000.0;

/// One frame of a DC blocker (y = x - x₁ + R y₁); `z` holds x₁ and y₁.
#[inline]
pub fn dc_block(z: &mut [f32; 2], x: f32) -> f32 {
    let y = x - z[0] + DC_POLE * z[1];
    *z = [x, y];
    y
}

/// One frame through the utility's matrix: phase, then mid and side, the side scaled by
/// `width`, back to left and right.
pub fn width_frame(l: f32, r: f32, width: f32) -> (f32, f32) {
    let m = 0.5 * (l + r);
    let s = 0.5 * (l - r) * width;
    (m + s, m - s)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Utility {
    s: UtilitySettings,
    /// Gain, width and the two phase signs in use at the end of the last block.
    current: [f32; 4],
    /// High-passes the side, so the bass is mono.
    bass: Biquad,
    dc: [[f32; 2]; 2],
}

impl Utility {
    fn targets(s: &UtilitySettings) -> [f32; 4] {
        let sign = |inv: bool| if inv { -1.0 } else { 1.0 };
        [
            db_to_gain(s.gain_db),
            if s.mono { 0.0 } else { s.width.clamp(0.0, 4.0) },
            sign(s.invert_left),
            sign(s.invert_right),
        ]
    }

    pub fn set(&mut self, s: &UtilitySettings) {
        if s.on && !self.s.on {
            *self = Utility::default();
            self.current = Self::targets(s);
        }
        self.s = *s;
        self.bass.set(Coefs::high_pass(s.bass_mono_hz));
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let n = left.len();
        let to = Self::targets(&self.s);
        let from = self.current;
        let bass = !self.bass.is_identity();
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let g = |k: usize| from[k] + (to[k] - from[k]) * t;
            let (l, r) = (left[i] * g(2), right[i] * g(3));
            if bass {
                // Mid and side for now; the side's bass is taken out below.
                left[i] = 0.5 * (l + r);
                right[i] = 0.5 * (l - r) * g(1);
            } else {
                let (a, b) = width_frame(l, r, g(1));
                left[i] = a * g(0);
                right[i] = b * g(0);
            }
        }
        if bass {
            // Take the bass out of the side, then rebuild left and right.
            self.bass.process_mono(right);
            for i in 0..n {
                let t = (i + 1) as f32 / n as f32;
                let g = from[0] + (to[0] - from[0]) * t;
                let (m, s) = (left[i], right[i]);
                left[i] = (m + s) * g;
                right[i] = (m - s) * g;
            }
        }
        if self.s.dc {
            for (ch, z) in [&mut *left, &mut *right]
                .into_iter()
                .zip(self.dc.iter_mut())
            {
                for v in ch.iter_mut() {
                    *v = dc_block(z, *v);
                }
                for x in z.iter_mut() {
                    if !x.is_finite() || x.abs() < 1e-20 {
                        *x = 0.0;
                    }
                }
            }
        }
        self.current = to;
    }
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
