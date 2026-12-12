//! The splits behind Multiband and Mid-Side Racks: a stereo signal cut into 2 to 4 frequency
//! bands, or into its mid and side, each band run through its own chain, and summed back.
//!
//! * Bands: fourth-order Linkwitz-Riley crossovers (two second-order Butterworth sections in
//!   series; S. H. Linkwitz, "Active crossover networks for noncoincident drivers", JAES 24(1),
//!   1976; the sections from R. Bristow-Johnson's "Cookbook formulae for audio EQ biquad filter
//!   coefficients"). A Linkwitz-Riley low and high pass at one frequency sum to a second-order
//!   allpass at that frequency with Q = 1/√2 (`(1 + s⁴) / (s² + √2 s + 1)² = (s² − √2 s + 1) /
//!   (s² + √2 s + 1)`), so the bands are split as a tree, lowest crossover first, and each band
//!   below a crossover it was not split at passes through that crossover's allpass. Every band
//!   then carries the same phase, and the bands sum to one allpass: flat in level, nothing
//!   lost or doubled where bands meet (D. Self, *The Design of Active Crossovers*, Focal Press
//!   2011, ch. 4 and 12; the same compensation the three-band `effects::Crossover` uses).
//! * Mid and side: `M = (L + R)/2`, `S = (L − R)/2`, back as `L = M + S`, `R = M − S` (M. A.
//!   Gerzon, "Stereo shuffling: new approach, old technique", Studio Sound, July 1986), so with
//!   nothing in either chain the output is the input, exactly.
//!
//! * Linear phase (an option of a Multiband Rack): FIR crossovers whose bands carry no phase
//!   shift, only a delay ([`crate::linphase`]); the rack reports it for delay compensation
//!   ([`split_latency`]). Its filters come to the rack with [`crate::chain::Memory`], made on
//!   the control side when the option is first switched on ([`linear_memory`]).
//!
//! The band buffers are sized when the splitter is made (`max_frames` each); a longer block is
//! cut short, so the caller sizes it to its own largest block. Crossover frequencies glide over a block in steps of
//! [`STEP`] frames so moving one never clicks.

const FS: f32 = 48_000.0;
/// The most bands.
pub const MAX_BANDS: usize = 4;
/// Frames between coefficient updates while a crossover glides.
pub const STEP: usize = 16;
/// The lowest and highest crossover, Hz.
pub const LOWEST: f32 = 20.0;
pub const HIGHEST: f32 = 20_000.0;

/// What a split rack splits by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    /// 2, 3 or 4 frequency bands.
    Bands(u8),
    MidSide,
}

impl Split {
    /// How many chains it feeds.
    pub fn branches(self) -> usize {
        match self {
            Split::Bands(n) => (n as usize).clamp(2, MAX_BANDS),
            Split::MidSide => 2,
        }
    }
}

/// A biquad's coefficients (normalised by a0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Biquad {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Biquad {
    pub const IDENTITY: Biquad = Biquad {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    fn from(b: [f64; 3], a: [f64; 3]) -> Biquad {
        Biquad {
            b0: (b[0] / a[0]) as f32,
            b1: (b[1] / a[0]) as f32,
            b2: (b[2] / a[0]) as f32,
            a1: (a[1] / a[0]) as f32,
            a2: (a[2] / a[0]) as f32,
        }
    }

    fn prewarp(freq: f32) -> (f64, f64) {
        let w =
            std::f64::consts::TAU * freq.clamp(LOWEST, HIGHEST.min(0.49 * FS)) as f64 / FS as f64;
        // Q = 1/√2: alpha = sin w / (2Q).
        (w.cos(), w.sin() / std::f64::consts::SQRT_2)
    }

    /// Second-order Butterworth low pass.
    pub fn low_pass(freq: f32) -> Biquad {
        let (c, al) = Self::prewarp(freq);
        Self::from(
            [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
            [1.0 + al, -2.0 * c, 1.0 - al],
        )
    }

    /// Second-order Butterworth high pass.
    pub fn high_pass(freq: f32) -> Biquad {
        let (c, al) = Self::prewarp(freq);
        Self::from(
            [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
            [1.0 + al, -2.0 * c, 1.0 - al],
        )
    }

    /// Second-order allpass, Q = 1/√2 (what a Linkwitz-Riley pair sums to).
    pub fn all_pass(freq: f32) -> Biquad {
        let (c, al) = Self::prewarp(freq);
        Self::from(
            [1.0 - al, -2.0 * c, 1.0 + al],
            [1.0 + al, -2.0 * c, 1.0 - al],
        )
    }

    /// The response at `freq`: (real, imaginary).
    pub fn response(&self, freq: f32) -> (f64, f64) {
        let w = std::f64::consts::TAU * freq as f64 / FS as f64;
        let (c1, s1, c2, s2) = (w.cos(), -w.sin(), (2.0 * w).cos(), -(2.0 * w).sin());
        let nr = self.b0 as f64 + self.b1 as f64 * c1 + self.b2 as f64 * c2;
        let ni = self.b1 as f64 * s1 + self.b2 as f64 * s2;
        let dr = 1.0 + self.a1 as f64 * c1 + self.a2 as f64 * c2;
        let di = self.a1 as f64 * s1 + self.a2 as f64 * s2;
        let d = dr * dr + di * di;
        ((nr * dr + ni * di) / d, (ni * dr - nr * di) / d)
    }

    #[inline(always)]
    fn tick(&self, z: &mut [f32; 2], x: f32) -> f32 {
        // Transposed direct form II.
        let y = self.b0 * x + z[0];
        z[0] = self.b1 * x - self.a1 * y + z[1];
        z[1] = self.b2 * x - self.a2 * y;
        y
    }
}

/// The crossovers in order, each at least a third of an octave above the one below.
/// A missing crossover's frequency, Hz.
pub const DEFAULT_CROSSOVERS: [f32; MAX_BANDS - 1] = [250.0, 2500.0, 8000.0];

pub fn crossovers(freqs: &[f32]) -> [f32; MAX_BANDS - 1] {
    let mut out = DEFAULT_CROSSOVERS;
    let mut floor = LOWEST;
    for (k, o) in out.iter_mut().enumerate() {
        let f = freqs
            .get(k)
            .copied()
            .filter(|f| f.is_finite())
            .unwrap_or(DEFAULT_CROSSOVERS[k]);
        *o = f.clamp(floor, HIGHEST);
        floor = (*o * 2f32.powf(1.0 / 3.0)).min(HIGHEST);
    }
    out
}

/// One crossover's sections: low pass, high pass, allpass.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sections {
    lp: Biquad,
    hp: Biquad,
    ap: Biquad,
}

impl Sections {
    fn at(freq: f32) -> Self {
        Sections {
            lp: Biquad::low_pass(freq),
            hp: Biquad::high_pass(freq),
            ap: Biquad::all_pass(freq),
        }
    }
}

/// The filters' state for one channel: per crossover, low pass ×2 and high pass ×2; per band,
/// an allpass for each crossover above its own.
#[derive(Debug, Clone, Copy, Default)]
struct State {
    lp: [[[f32; 2]; 2]; MAX_BANDS - 1],
    hp: [[[f32; 2]; 2]; MAX_BANDS - 1],
    ap: [[[f32; 2]; MAX_BANDS - 1]; MAX_BANDS],
}

/// One branch's audio for a block.
#[derive(Debug, Clone)]
pub struct Branch {
    pub l: Box<[f32]>,
    pub r: Box<[f32]>,
}

#[derive(Debug)]
pub struct Splitter {
    split: Split,
    /// Crossover frequencies in use (gliding) and where they go.
    freq: [f32; MAX_BANDS - 1],
    to: [f32; MAX_BANDS - 1],
    sec: [Sections; MAX_BANDS - 1],
    z: [State; 2],
    branches: [Branch; MAX_BANDS],
    frames: usize,
    /// Linear-phase crossovers: asked for, and the filters (once they have come).
    linear_on: bool,
    linear: Option<Box<crate::linphase::LinearBands>>,
}

impl Splitter {
    pub fn new(split: Split, freqs: &[f32], max_frames: usize) -> Self {
        let f = crossovers(freqs);
        Self {
            split,
            freq: f,
            to: f,
            sec: f.map(Sections::at),
            z: [State::default(); 2],
            branches: std::array::from_fn(|_| Branch {
                l: vec![0.0; max_frames].into_boxed_slice(),
                r: vec![0.0; max_frames].into_boxed_slice(),
            }),
            frames: 0,
            linear_on: false,
            linear: None,
        }
    }

    /// Linear-phase crossovers on or off (a change starts the filters clean).
    pub fn set_linear(&mut self, on: bool) {
        if on != self.linear_on {
            self.linear_on = on;
            self.reset();
        }
    }

    /// Takes linear-phase filters made on the control side, giving back the ones it had.
    pub fn give_linear(
        &mut self,
        mut b: Box<crate::linphase::LinearBands>,
    ) -> Option<Box<crate::linphase::LinearBands>> {
        b.set(&self.to);
        b.reset();
        self.linear.replace(b)
    }

    /// Whether the bands run through the linear-phase filters now.
    pub fn is_linear(&self) -> bool {
        self.linear_on && self.linear.is_some() && matches!(self.split, Split::Bands(_))
    }

    pub fn split_kind(&self) -> Split {
        self.split
    }

    /// A new layout (the filters start clean) or new crossovers (they glide there).
    pub fn set(&mut self, split: Split, freqs: &[f32]) {
        if split != self.split {
            self.split = split;
            self.z = [State::default(); 2];
        }
        self.to = crossovers(freqs);
        if let Some(b) = self.linear.as_deref_mut() {
            b.set(&self.to);
        }
    }

    /// Clears the filters (a transport jump).
    pub fn reset(&mut self) {
        self.z = [State::default(); 2];
        self.freq = self.to;
        self.sec = self.to.map(Sections::at);
        if let Some(b) = self.linear.as_deref_mut() {
            b.set(&self.to);
            b.reset();
        }
    }

    /// Branch `k`'s audio from the last [`Splitter::split`], to run its chain over in place.
    pub fn branch(&mut self, k: usize) -> (&mut [f32], &mut [f32]) {
        let n = self.frames;
        let b = &mut self.branches[k.min(MAX_BANDS - 1)];
        (&mut b.l[..n], &mut b.r[..n])
    }

    /// Every branch's audio at once (see [`Splitter::branch`]), so the bands' chains can run
    /// side by side.
    pub fn branches_mut(&mut self) -> [(&mut [f32], &mut [f32]); MAX_BANDS] {
        let n = self.frames;
        let mut it = self.branches.iter_mut();
        std::array::from_fn(|_| {
            let b = it.next().expect("MAX_BANDS branches");
            (&mut b.l[..n], &mut b.r[..n])
        })
    }

    /// Splits `l`/`r` (at most the `max_frames` it was made with) into the branches.
    pub fn split(&mut self, l: &[f32], r: &[f32]) {
        let n = l.len().min(r.len()).min(self.branches[0].l.len());
        self.frames = n;
        match self.split {
            Split::MidSide => {
                let [m, s, ..] = &mut self.branches;
                for i in 0..n {
                    let (mid, side) = mid_side(l[i], r[i]);
                    m.l[i] = mid;
                    m.r[i] = mid;
                    s.l[i] = side;
                    s.r[i] = side;
                }
            }
            Split::Bands(bands) if self.linear_on && self.linear.is_some() => {
                let bands = (bands as usize).clamp(2, MAX_BANDS);
                if let Some(b) = self.linear.as_deref_mut() {
                    b.split(l, r, &mut self.branches, bands, n);
                }
            }
            Split::Bands(bands) => {
                let bands = (bands as usize).clamp(2, MAX_BANDS);
                let xo = bands - 1;
                let mut i = 0;
                while i < n {
                    let end = (i + STEP).min(n);
                    if self.freq != self.to {
                        // Glide a fixed share of the way each step (about 5 ms to settle).
                        for k in 0..xo {
                            let (a, b) = (self.freq[k], self.to[k]);
                            let next = a * (b / a).powf(0.35);
                            self.freq[k] = if (next / b - 1.0).abs() < 1e-3 {
                                b
                            } else {
                                next
                            };
                            self.sec[k] = Sections::at(self.freq[k]);
                        }
                        for k in xo..MAX_BANDS - 1 {
                            self.freq[k] = self.to[k];
                        }
                    }
                    for (ch, x) in [l, r].into_iter().enumerate() {
                        let z = &mut self.z[ch];
                        for j in i..end {
                            let mut rest = x[j];
                            for k in 0..xo {
                                let s = &self.sec[k];
                                let [l0, l1] = &mut z.lp[k];
                                let lo = s.lp.tick(l1, s.lp.tick(l0, rest));
                                let [h0, h1] = &mut z.hp[k];
                                rest = s.hp.tick(h1, s.hp.tick(h0, rest));
                                // The band below crossover k takes the allpasses of the ones
                                // above it.
                                let mut y = lo;
                                for m in k + 1..xo {
                                    y = self.sec[m].ap.tick(&mut z.ap[k][m], y);
                                }
                                let b = &mut self.branches[k];
                                if ch == 0 {
                                    b.l[j] = y;
                                } else {
                                    b.r[j] = y;
                                }
                            }
                            let b = &mut self.branches[xo];
                            if ch == 0 {
                                b.l[j] = rest;
                            } else {
                                b.r[j] = rest;
                            }
                        }
                    }
                    i = end;
                }
                for st in self.z.iter_mut() {
                    for v in st
                        .lp
                        .iter_mut()
                        .chain(st.hp.iter_mut())
                        .flatten()
                        .chain(st.ap.iter_mut().flatten())
                        .flatten()
                    {
                        if !v.is_finite() || v.abs() < 1e-20 {
                            *v = 0.0;
                        }
                    }
                }
            }
        }
    }

    /// Sums the branches (after their chains) into `l`/`r`, replacing what was there.
    pub fn sum(&self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len()).min(self.frames);
        match self.split {
            Split::MidSide => {
                let (m, s) = (&self.branches[0], &self.branches[1]);
                for i in 0..n {
                    // A chain that made its two channels differ is folded back to one: the
                    // mid and the side are each one signal.
                    let mid = 0.5 * (m.l[i] + m.r[i]);
                    let side = 0.5 * (s.l[i] + s.r[i]);
                    let (a, b) = from_mid_side(mid, side);
                    l[i] = a;
                    r[i] = b;
                }
            }
            Split::Bands(_) => {
                let bands = self.split.branches();
                l[..n].fill(0.0);
                r[..n].fill(0.0);
                for b in &self.branches[..bands] {
                    for i in 0..n {
                        l[i] += b.l[i];
                        r[i] += b.r[i];
                    }
                }
            }
        }
    }
}

/// How many numbers a split takes in a rack's numbers ([`crate::chain::SPLIT_AT`]): its kind
/// (0 none, 1 bands, 2 mid and side), how many bands (2..4), the three crossovers (Hz), and
/// linear phase (1 on).
pub const SPLIT_FLOATS: usize = 6;
/// Where linear phase is in a split's numbers.
pub const LINEAR_AT: usize = 5;

/// Whether a split's numbers ask for linear-phase bands (a Multiband split only).
pub fn linear_of(v: &[f32]) -> bool {
    matches!(split_of(v), Some((Split::Bands(_), _))) && v.get(LINEAR_AT).is_some_and(|x| *x >= 0.5)
}

/// Frames a split with these numbers makes the sound late: linear-phase bands' latency, or 0.
pub fn split_latency(v: &[f32]) -> usize {
    if linear_of(v) {
        crate::linphase::LINEAR_LATENCY
    } else {
        0
    }
}

/// A rack's [`crate::chain::Memory`] key: which filters its numbers need (0 none, 1
/// linear-phase bands). Always some, so switching linear phase on later makes them.
pub fn linear_memory_key(v: &[f32]) -> Option<u64> {
    Some(linear_of(&v[crate::chain::SPLIT_AT.min(v.len())..]) as u64)
}

/// The linear-phase filters a rack's numbers need (made here: allocates), or none.
pub fn linear_memory(v: &[f32]) -> Option<Box<dyn std::any::Any + Send>> {
    let at = &v[crate::chain::SPLIT_AT.min(v.len())..];
    if !linear_of(at) {
        return None;
    }
    let f = split_of(at).map_or(DEFAULT_CROSSOVERS, |(_, f)| f);
    Some(Box::new(crate::linphase::LinearBands::new(&f)))
}

/// The split a rack's numbers name (from `v[0]`, the kind), with its crossovers; `None` for a
/// rack whose chains run in parallel. A crossover that is missing or not above 0 takes its
/// default (a rack made with no numbers).
pub fn split_of(v: &[f32]) -> Option<(Split, [f32; MAX_BANDS - 1])> {
    let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
    let split = match at(0).round() as i32 {
        1 => Split::Bands((at(1).round() as i32).clamp(2, MAX_BANDS as i32) as u8),
        2 => Split::MidSide,
        _ => return None,
    };
    let mut f = DEFAULT_CROSSOVERS;
    for (k, x) in f.iter_mut().enumerate() {
        let y = at(2 + k);
        if y > 0.0 {
            *x = y;
        }
    }
    Some((split, crossovers(&f)))
}

/// A band's volume and pan as left and right gains: a balance, unity at the centre, so a split
/// rack with nothing in it is its input again (a plain rack's chains are panned at constant
/// power, -3 dB each side at the centre, as several chains of one sound add up).
pub fn band_gains(gain: f32, pan: f32) -> [f32; 2] {
    let g = gain.max(0.0);
    let pan = if pan.is_finite() {
        pan.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    [g * (1.0 - pan).min(1.0), g * (1.0 + pan).min(1.0)]
}

/// What a chain's output adds to the rack's left and right once it has run over a mid-side
/// branch: the mid to both sides, the side to the left and turned over to the right (a chain
/// that made its two channels differ is folded back to one: the mid and the side are each one
/// signal). `side` says which branch it is.
pub fn fold_mid_side(l: &mut [f32], r: &mut [f32], side: bool) {
    let sign = if side { -1.0 } else { 1.0 };
    for (a, b) in l.iter_mut().zip(r.iter_mut()) {
        let m = 0.5 * (*a + *b);
        *a = m;
        *b = sign * m;
    }
}

/// Left and right to mid and side.
#[inline]
pub fn mid_side(l: f32, r: f32) -> (f32, f32) {
    (0.5 * (l + r), 0.5 * (l - r))
}

/// Mid and side back to left and right.
#[inline]
pub fn from_mid_side(m: f32, s: f32) -> (f32, f32) {
    (m + s, m - s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_band_at_the_centre_is_at_unity() {
        assert_eq!(band_gains(1.0, 0.0), [1.0, 1.0]);
        assert_eq!(band_gains(2.0, -1.0), [2.0, 0.0]);
        assert_eq!(band_gains(1.0, 0.5), [0.5, 1.0]);
        assert_eq!(band_gains(-1.0, f32::NAN), [0.0, 0.0]);
    }

    #[test]
    fn a_racks_numbers_name_its_split() {
        assert_eq!(split_of(&[]), None);
        assert_eq!(split_of(&[0.0, 3.0, 100.0]), None);
        assert_eq!(split_of(&[0.4, 3.0]), None);
        let (s, f) = split_of(&[1.0, 3.0, 0.0, 0.0, 0.0]).unwrap();
        assert_eq!(s, Split::Bands(3));
        assert_eq!(f, crossovers(&DEFAULT_CROSSOVERS));
        assert_eq!(split_of(&[1.0, 9.0]).unwrap().0, Split::Bands(4));
        assert_eq!(split_of(&[1.0, 1.0]).unwrap().0, Split::Bands(2));
        let (s, f) = split_of(&[2.0, 0.0, 400.0, 300.0, f32::NAN]).unwrap();
        assert_eq!(s, Split::MidSide);
        assert_eq!(f[0], 400.0);
        assert!(f[1] >= 400.0 * 1.25, "{f:?}");
    }

    #[test]
    fn folded_mid_and_side_sum_back_to_the_input() {
        let (l, r) = ([0.3f32, -0.2, 1.0], [0.1f32, 0.5, -1.0]);
        let mut s = Splitter::new(Split::MidSide, &[], 8);
        s.split(&l, &r);
        let (mut out_l, mut out_r) = ([0.0f32; 3], [0.0f32; 3]);
        for k in 0..2 {
            let (bl, br) = s.branch(k);
            fold_mid_side(bl, br, k == 1);
            for i in 0..3 {
                out_l[i] += bl[i];
                out_r[i] += br[i];
            }
        }
        for i in 0..3 {
            assert!((out_l[i] - l[i]).abs() < 1e-6 && (out_r[i] - r[i]).abs() < 1e-6);
        }
    }

    fn mag(c: (f64, f64)) -> f64 {
        (c.0 * c.0 + c.1 * c.1).sqrt()
    }

    fn mul(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
        (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
    }

    #[test]
    fn a_linkwitz_riley_pair_sums_to_its_allpass() {
        let fc = 800.0;
        let (lp, hp, ap) = (
            Biquad::low_pass(fc),
            Biquad::high_pass(fc),
            Biquad::all_pass(fc),
        );
        for f in [30.0, 200.0, 800.0, 3000.0, 15_000.0] {
            let l = mul(lp.response(f), lp.response(f));
            let h = mul(hp.response(f), hp.response(f));
            let a = ap.response(f);
            let sum = (l.0 + h.0, l.1 + h.1);
            assert!(
                (sum.0 - a.0).abs() < 1e-4 && (sum.1 - a.1).abs() < 1e-4,
                "{f}"
            );
            assert!((mag(a) - 1.0).abs() < 1e-5);
        }
        // −6 dB each at the crossover.
        let l = mag(lp.response(fc)).powi(2);
        assert!((20.0 * l.log10() + 6.02).abs() < 0.05);
    }

    #[test]
    fn crossovers_keep_their_order() {
        let c = crossovers(&[5000.0, 100.0, 1e9]);
        assert!(c[0] == 5000.0 && c[1] > 5000.0 && c[2] > c[1] && c[2] <= HIGHEST);
        assert_eq!(crossovers(&[]), DEFAULT_CROSSOVERS);
        let c = crossovers(&[1000.0, 1000.0]);
        assert!((c[1] / c[0] - 2f32.powf(1.0 / 3.0)).abs() < 1e-4);
    }

    fn sine(f: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect()
    }

    fn run(sp: &mut Splitter, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>, Vec<Vec<f32>>) {
        let mut ol = vec![0.0; l.len()];
        let mut or = vec![0.0; l.len()];
        let mut bands = vec![vec![]; sp.split.branches()];
        for ((cl, cr), (dl, dr)) in l
            .chunks(128)
            .zip(r.chunks(128))
            .zip(ol.chunks_mut(128).zip(or.chunks_mut(128)))
        {
            sp.split(cl, cr);
            for (k, b) in bands.iter_mut().enumerate() {
                b.extend_from_slice(sp.branch(k).0);
            }
            sp.sum(dl, dr);
        }
        (ol, or, bands)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn bands_sum_back_flat_and_each_takes_its_own_range() {
        for bands in 2..=4u8 {
            let freqs = [200.0, 1000.0, 5000.0];
            for f in [60.0, 200.0, 600.0, 1000.0, 2500.0, 5000.0, 12_000.0] {
                let mut sp = Splitter::new(Split::Bands(bands), &freqs, 256);
                let x = sine(f, 24_000);
                let (l, r, parts) = run(&mut sp, &x, &x);
                let tail = 12_000..;
                let gain = rms(&l[tail.clone()]) / rms(&x[tail.clone()]);
                assert!((gain - 1.0).abs() < 0.01, "{bands} bands at {f} Hz: {gain}");
                assert_eq!(l, r);
                // The band that holds f has most of it.
                let edges = &freqs[..bands as usize - 1];
                let home = edges.iter().filter(|&&e| f > e).count();
                if !edges.contains(&f) {
                    let mine = rms(&parts[home][tail.clone()]);
                    assert!(mine > 0.6 * rms(&x[tail.clone()]), "{bands} {f}: {mine}");
                }
            }
        }
    }

    #[test]
    fn an_impulse_through_the_bands_keeps_its_energy() {
        // The sum is an allpass: the same energy as the impulse, whatever the crossovers.
        let mut sp = Splitter::new(Split::Bands(4), &[150.0, 900.0, 6000.0], 256);
        let mut x = vec![0.0; 9600];
        x[0] = 1.0;
        let (l, _, _) = run(&mut sp, &x, &x);
        let e: f32 = l.iter().map(|v| v * v).sum();
        assert!((e - 1.0).abs() < 0.01, "{e}");
    }

    #[test]
    fn mid_side_comes_back_exactly() {
        let l = sine(330.0, 2000);
        let r: Vec<f32> = sine(500.0, 2000).iter().map(|v| v * 0.3).collect();
        let mut sp = Splitter::new(Split::MidSide, &[], 256);
        let (ol, or, parts) = run(&mut sp, &l, &r);
        for i in 0..2000 {
            assert!((ol[i] - l[i]).abs() < 1e-6 && (or[i] - r[i]).abs() < 1e-6);
            assert!((parts[0][i] - 0.5 * (l[i] + r[i])).abs() < 1e-6);
            assert!((parts[1][i] - 0.5 * (l[i] - r[i])).abs() < 1e-6);
        }
        // Mono in: no side.
        let (_, _, parts) = run(&mut sp, &l, &l);
        assert!(parts[1].iter().all(|&v| v == 0.0));
    }

    #[test]
    fn moving_a_crossover_glides_without_a_click() {
        let mut sp = Splitter::new(Split::Bands(3), &[300.0, 3000.0], 256);
        let x = sine(1000.0, 4800);
        let (a, _, _) = run(&mut sp, &x, &x);
        sp.set(Split::Bands(3), &[900.0, 1100.0]);
        let (b, _, _) = run(&mut sp, &x, &x);
        let jump = (b[0] - a[4799]).abs();
        assert!(jump < 0.2, "{jump}");
        assert!(b.iter().all(|v| v.is_finite() && v.abs() < 1.2));
        assert_eq!(sp.freq, sp.to);
    }

    fn linear(bands: u8, freqs: &[f32]) -> Splitter {
        let mut sp = Splitter::new(Split::Bands(bands), freqs, 256);
        let f = crossovers(freqs);
        sp.give_linear(Box::new(crate::linphase::LinearBands::new(&f)));
        sp.set_linear(true);
        assert!(sp.is_linear());
        sp
    }

    #[test]
    fn linear_phase_bands_sum_to_the_input_delayed() {
        use crate::linphase::LINEAR_LATENCY;
        for bands in 2..=4u8 {
            let mut sp = linear(bands, &[200.0, 1000.0, 5000.0]);
            // Noise-like input: every band has something.
            let mut seed = 1u32;
            let x: Vec<f32> = (0..12_000)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
                })
                .collect();
            let (l, r, _) = run(&mut sp, &x, &x);
            let worst = l
                .iter()
                .zip(&r)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(worst < 1e-4, "{worst}");
            for i in LINEAR_LATENCY..12_000 {
                assert!((l[i] - x[i - LINEAR_LATENCY]).abs() < 1e-4, "{bands} {i}");
            }
            assert!(l[..LINEAR_LATENCY - 1].iter().all(|v| v.abs() < 1e-4));
        }
    }

    #[test]
    fn linear_phase_bands_each_take_their_own_range() {
        let freqs = [200.0, 1000.0, 5000.0];
        for f in [60.0, 500.0, 2500.0, 12_000.0] {
            let mut sp = linear(4, &freqs);
            let x = sine(f, 24_000);
            let (_, _, parts) = run(&mut sp, &x, &x);
            let home = freqs.iter().filter(|&&e| f > e).count();
            let tail = 12_000..;
            let all = rms(&x[tail.clone()]);
            for (k, p) in parts.iter().enumerate() {
                let g = rms(&p[tail.clone()]) / all;
                if k == home {
                    assert!((g - 1.0).abs() < 0.02, "{f} band {k}: {g}");
                } else {
                    assert!(g < 0.02, "{f} band {k}: {g}");
                }
            }
        }
        // The numbers ask for it; mid-side has none.
        let mut v = [1.0, 3.0, 200.0, 2000.0, 8000.0, 1.0];
        assert!(linear_of(&v));
        assert_eq!(split_latency(&v), crate::linphase::LINEAR_LATENCY);
        v[0] = 2.0;
        assert!(!linear_of(&v));
        assert_eq!(split_latency(&[1.0, 3.0, 200.0, 2000.0, 8000.0]), 0);
    }

    #[test]
    fn linear_phase_crossovers_glide_without_a_click() {
        let mut sp = linear(3, &[300.0, 3000.0]);
        let x = sine(1000.0, 9600);
        let (a, _, _) = run(&mut sp, &x, &x);
        sp.set(Split::Bands(3), &[900.0, 1100.0]);
        let (b, _, _) = run(&mut sp, &x, &x);
        // The sum stays the delayed input while the bands move.
        let late = crate::linphase::LINEAR_LATENCY;
        let whole: Vec<f32> = a.iter().chain(b.iter()).copied().collect();
        let xx: Vec<f32> = x.iter().chain(x.iter()).copied().collect();
        for i in late..whole.len() {
            assert!((whole[i] - xx[i - late]).abs() < 1e-3, "{i}");
        }
    }

    #[test]
    fn splitting_runs_well_inside_real_time() {
        let mut sp = Splitter::new(Split::Bands(4), &[150.0, 900.0, 6000.0], 256);
        let x = sine(440.0, 48_000);
        let start = std::time::Instant::now();
        run(&mut sp, &x, &x);
        let took = start.elapsed().as_secs_f32();
        let limit = if cfg!(debug_assertions) { 5.0 } else { 0.05 };
        assert!(took < limit, "{took} s for a second");
    }
}
