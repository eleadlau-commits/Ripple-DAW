//! The phase vocoder behind the Complex and Complex Pro warp modes, one analysis frame at a
//! time, with everything it keeps made up front, so the same code renders a clip offline
//! ([`crate::stretch::render`]) and warps it on the audio thread as it plays ([`LiveVoc`]).
//!
//! Each frame is analysed where the clip's time map puts it in the recording and laid down a
//! fixed hop after the last one; the phases are carried from frame to frame so the partials
//! keep turning at their own speed:
//! - **Identity phase locking** (J. Laroche and M. Dolson, "Improved phase vocoder time-scale
//!   modification of audio", IEEE Trans. Speech and Audio Processing 7(3), 1999): only the
//!   spectral peaks get a phase of their own; every other bin keeps its phase relative to the
//!   peak whose region it is in, so a partial's bins stay together and chords and voices stay
//!   whole instead of turning phasey.
//! - **Instantaneous frequency** from a second analysis a short hop ([`PD`]) earlier, so a
//!   peak's true frequency is known without ambiguity even at the long hop.
//! - **Phase reset at transients**: a frame whose stretch of the recording holds a hit starts
//!   its phases afresh from the analysis, so attacks stay sharp (A. Röbel, "A new approach to
//!   transient processing in the phase vocoder", DAFx-03, 2003, describes the idea).
//! - **Transposition** by moving each peak's region in frequency (J. Laroche and M. Dolson,
//!   "New phase-vocoder techniques for pitch-shifting, harmonizing and other exotic effects",
//!   IEEE WASPAA 1999), by a fraction of a bin: the bins are read from a zero-phase view of the
//!   spectrum (every odd bin's sign turned, as the frame's window is centred) and interpolated.
//! - **Formant preservation** (Complex Pro): the spectral envelope, from the real cepstrum
//!   of the spectrum's running maximum (so it rides the harmonics' tops) with only its first
//!   [`LIFTER`] coefficients kept (A. V. Oppenheim and R. W. Schafer,
//!   *Discrete-Time Signal Processing*, ch. "Cepstrum analysis"; A. Röbel and X. Rodet,
//!   "Efficient spectral envelope estimation and its application to pitch shifting and
//!   envelope preservation", DAFx-05, 2005, discuss it for exactly this), stays where it was
//!   while the partials under it move: each moved bin is scaled by the envelope where it lands
//!   over the envelope where it came from.
//!
//! The phases come from the mid; left and right are turned by the mid's change of phase, so
//! the stereo image is kept. No trigonometry runs per bin: a peak's phase advance is one
//! [`atan2`] and one sine and cosine, and every bin of its region is turned by the same unit
//! complex number.

use crate::convolution::Fft;
use std::sync::{Arc, OnceLock};

/// Window length (85 ms at 48 kHz), the hop between frames out, and the short hop the
/// instantaneous frequency is measured over.
pub const PN: usize = 4096;
pub const PH: usize = 1024;
pub const PD: usize = 256;
/// Bins of a real spectrum of [`PN`] points.
pub const BINS: usize = PN / 2 + 1;
/// Cepstral coefficients the spectral envelope keeps (Complex Pro): details finer than 48 kHz
/// / 40 = 1.2 kHz (the harmonics of voices and most instruments) are smoothed away.
pub const LIFTER: usize = 40;
/// Bins each way the envelope reaches for the loudest (13 bins: 150 Hz).
const REACH: usize = 13;

/// A periodic Hann window of `n` points.
pub fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
        .collect()
}

/// The angle of (x, y), -π..π, within 1e-5 rad of the exact one: the arctangent's polynomial
/// on 0..1 (M. Abramowitz and I. A. Stegun, *Handbook of Mathematical Functions*, 1964,
/// formula 4.4.47) folded out to the whole circle. Zero gives 0, as `f32::atan2` does.
#[inline]
pub fn atan2(y: f32, x: f32) -> f32 {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (ax, ay) = (x.abs(), y.abs());
    let (lo, hi) = if ax > ay { (ay, ax) } else { (ax, ay) };
    if hi == 0.0 || !hi.is_finite() {
        return 0.0;
    }
    let a = lo / hi;
    let s = a * a;
    let mut r =
        ((((0.020_835_1 * s - 0.085_133) * s + 0.180_141) * s - 0.330_299_5) * s + 0.999_866) * a;
    if ay > ax {
        r = FRAC_PI_2 - r;
    }
    if x < 0.0 {
        r = PI - r;
    }
    if y < 0.0 {
        -r
    } else {
        r
    }
}

/// An angle brought into -π..π.
#[inline]
pub fn wrap(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    a - TAU * ((a + PI) / TAU).floor()
}

/// How much faster a transposition by `semitones` plays (12: twice).
pub fn semitone_ratio(semitones: f32) -> f32 {
    2f32.powf(semitones / 12.0)
}

/// How far a peak at `bin` moves when transposed by `ratio`, in bins (fractional).
#[inline]
pub fn shift_of(bin: usize, ratio: f32) -> f32 {
    bin as f32 * (ratio - 1.0)
}

/// Whether a frame taken from source frame `c` (its middle) should start its phases afresh,
/// the last having been taken from `prev`: the first, a jump (back, or further than a window),
/// or a hit in between. `marks` sorted.
pub fn resets(prev: Option<f64>, c: f64, marks: &[f64]) -> bool {
    match prev {
        None => true,
        Some(pc) => {
            if c - pc > PN as f64 || c < pc {
                return true;
            }
            let i = marks.partition_point(|&m| m <= pc);
            marks.get(i).is_some_and(|&m| m <= c)
        }
    }
}

/// Where a frame laid down from output frame `p` should be analysed when it holds a hit: a
/// frame whose stretch of output hears a hit (`marks`, sorted source frames; `out_of` the
/// output frame a source frame is heard at) is taken so the hit falls where the map puts it,
/// at one to one with the output, and starts its phases afresh. Every frame over an attack is
/// then the recording itself, lined up, so the attack comes out whole instead of smeared over
/// the window (the idea of keeping the analysis hop equal to the synthesis hop around
/// transients: C. Duxbury, M. Davies and M. Sandler, "Improved time-scaling of musical audio
/// using phase locking at transients", AES 112th Convention, 2002). `c`: the source frame the
/// map puts at the frame's middle. Returns the frame's first source frame, or `None` (no hit).
pub fn anchored(p: f64, c: f64, marks: &[f64], out_of: impl Fn(f64) -> f64) -> Option<isize> {
    let lo = marks.partition_point(|&m| m < c - PN as f64);
    let mid = p + (PN / 2) as f64;
    let mut best: Option<(f64, f64, f64)> = None;
    for &m in marks[lo..].iter().take_while(|&&m| m <= c + PN as f64) {
        let o = out_of(m);
        if o < p || o >= p + PN as f64 {
            continue;
        }
        let d = (o - mid).abs();
        if best.is_none_or(|(bd, _, _)| d < bd) {
            best = Some((d, m, o));
        }
    }
    best.map(|(_, m, o)| (m - (o - p)).round() as isize)
}

/// Where a frame that holds no hit (see [`anchored`]), laid down from output frame `p` and
/// analysed from source frame `a`, must stop hearing the recording: the first hit inside its
/// window that the map puts after the frame's stretch of output. That hit comes out whole in a
/// later frame, lined up; heard here too, it would sound early, smeared over the window before
/// it (pre-echo: a slowed-down attack heard up to a quarter of a window ahead of itself). The
/// frame is faded out over [`CUT_FADE`] frames before it. `None`: no such hit.
pub fn cut_at(p: f64, a: isize, marks: &[f64], out_of: impl Fn(f64) -> f64) -> Option<isize> {
    let (lo, hi) = (a as f64, a as f64 + PN as f64);
    let i = marks.partition_point(|&m| m <= lo);
    marks[i..]
        .iter()
        .take_while(|&&m| m < hi)
        .find(|&&m| out_of(m) >= p + PN as f64)
        .map(|&m| m.round() as isize)
}

/// Frames a cut window ([`cut_at`]) fades out over before the hit.
pub const CUT_FADE: usize = 64;

/// The gain of source frame `i` in a window cut at `cut` (see [`cut_at`]): 1 up to
/// [`CUT_FADE`] frames before it, then a straight fade to 0 at the hit.
#[inline]
pub fn cut_gain(i: isize, cut: isize) -> f32 {
    let d = cut - i;
    if d >= CUT_FADE as isize {
        1.0
    } else if d <= 0 {
        0.0
    } else {
        d as f32 / CUT_FADE as f32
    }
}

/// The shared FFT tables (made once, on the control side, by the first [`Pvoc::new`]).
fn shared_fft() -> Arc<Fft> {
    static FFT: OnceLock<Arc<Fft>> = OnceLock::new();
    FFT.get_or_init(|| Arc::new(Fft::new(PN))).clone()
}

/// One phase vocoder's state: its scratch, and the phases it gave the last frame. Made on the
/// control side (about 200 KB); [`Pvoc::frame`] never allocates.
#[derive(Debug)]
pub struct Pvoc {
    fft: Arc<Fft>,
    win: Vec<f32>,
    /// Scratch for the transforms.
    are: Vec<f32>,
    aim: Vec<f32>,
    bre: Vec<f32>,
    bim: Vec<f32>,
    /// This frame's spectra in the zero-phase view (odd bins' signs turned): the mid, left,
    /// right, and the mid's squared magnitudes.
    mid: [Vec<f32>; 2],
    lef: [Vec<f32>; 2],
    rig: [Vec<f32>; 2],
    mag2: Vec<f32>,
    /// What this frame puts out (zero-phase view): left, right and the mid, whose phases the
    /// next frame carries on from.
    out_l: [Vec<f32>; 2],
    out_r: [Vec<f32>; 2],
    out_m: [Vec<f32>; 2],
    /// The spectral peaks, and each one's phase advance as a unit complex number.
    peaks: Vec<u32>,
    turn: Vec<[f32; 2]>,
    /// The log spectral envelope (Complex Pro).
    env: Vec<f32>,
    /// The frame made: windowed, to be overlapped and added.
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    /// The source frame the next frame stops hearing the recording at ([`cut_at`];
    /// `isize::MAX`: none). Set by [`Pvoc::frame_cut`].
    cut: isize,
}

impl Pvoc {
    pub fn new() -> Self {
        let z = || vec![0.0f32; BINS];
        Self {
            fft: shared_fft(),
            win: hann(PN),
            are: vec![0.0; PN],
            aim: vec![0.0; PN],
            bre: vec![0.0; PN],
            bim: vec![0.0; PN],
            mid: [z(), z()],
            lef: [z(), z()],
            rig: [z(), z()],
            mag2: z(),
            out_l: [z(), z()],
            out_r: [z(), z()],
            out_m: [z(), z()],
            peaks: Vec::with_capacity(BINS),
            turn: Vec::with_capacity(BINS),
            env: z(),
            left: vec![0.0; PN],
            right: vec![0.0; PN],
            cut: isize::MAX,
        }
    }

    /// The window (frames are weighted by it twice: analysis and synthesis).
    pub fn window(&self) -> &[f32] {
        &self.win
    }

    /// [`Pvoc::frame`] for a frame that stops hearing the recording at source frame `cut` (a
    /// hit a later frame plays: [`cut_at`]), or the whole window with `None`.
    #[allow(clippy::too_many_arguments)]
    pub fn frame_cut(
        &mut self,
        left: &[f32],
        right: &[f32],
        a: isize,
        reset: bool,
        ratio: f32,
        formants: f32,
        cut: Option<isize>,
    ) {
        self.cut = cut.unwrap_or(isize::MAX);
        self.frame(left, right, a, reset, ratio, formants);
        self.cut = isize::MAX;
    }

    /// Makes the frame analysed at source frame `a` (its first frame) into [`Pvoc::left`] and
    /// [`Pvoc::right`]: windowed and scaled, to be overlapped and added at a hop of [`PH`] and
    /// divided by the windows' squares. `reset`: start the phases afresh (see [`resets`]).
    /// `ratio`: transposition (1: none). `formants` 0..1: how much of the spectral envelope
    /// stays in place when transposed (Complex Pro; 0 for Complex).
    pub fn frame(
        &mut self,
        left: &[f32],
        right: &[f32],
        a: isize,
        reset: bool,
        ratio: f32,
        formants: f32,
    ) {
        self.analyse(left, right, a);
        self.find_peaks();
        let shifting = (ratio - 1.0).abs() > 1e-6;
        let formants = if shifting {
            formants.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.advance(reset, ratio);
        if formants > 0.0 {
            self.envelope();
        }
        self.place(ratio, formants);
        self.synthesise();
    }

    /// The mid at `a` and [`PD`] earlier as one complex FFT; left and right at `a` as another;
    /// then the four real spectra pulled apart, in the zero-phase view.
    fn analyse(&mut self, left: &[f32], right: &[f32], a: isize) {
        let len = left.len().min(right.len());
        let win = &self.win;
        let cut = self.cut;
        let inside =
            a >= PD as isize && (a as usize) + PN <= len && cut >= a + (PN + CUT_FADE) as isize;
        if inside {
            let a = a as usize;
            let (l, r) = (&left[a..a + PN], &right[a..a + PN]);
            let (lp, rp) = (&left[a - PD..a - PD + PN], &right[a - PD..a - PD + PN]);
            for j in 0..PN {
                let w = win[j];
                self.are[j] = w * (l[j] + r[j]);
                self.aim[j] = w * (lp[j] + rp[j]);
                self.bre[j] = w * l[j];
                self.bim[j] = w * r[j];
            }
        } else {
            let at = |x: &[f32], i: isize| -> f32 {
                if i < 0 || i as usize >= len || i >= cut {
                    0.0
                } else if cut - i < CUT_FADE as isize {
                    x[i as usize] * cut_gain(i, cut)
                } else {
                    x[i as usize]
                }
            };
            for j in 0..PN {
                let w = win[j];
                let i = a + j as isize;
                let p = i - PD as isize;
                self.are[j] = w * (at(left, i) + at(right, i));
                self.aim[j] = w * (at(left, p) + at(right, p));
                self.bre[j] = w * at(left, i);
                self.bim[j] = w * at(right, i);
            }
        }
        self.fft.forward(&mut self.are, &mut self.aim);
        self.fft.forward(&mut self.bre, &mut self.bim);
        for k in 0..BINS {
            let nk = (PN - k) % PN;
            // Two real signals' spectra out of one: X = (Z[k] + conj Z[-k]) / 2, Y = (Z[k] -
            // conj Z[-k]) / 2i. Odd bins turned by π: the zero-phase view.
            let s = if k & 1 == 1 { -0.5 } else { 0.5 };
            let (xr, xi) = (
                s * (self.are[k] + self.are[nk]),
                s * (self.aim[k] - self.aim[nk]),
            );
            self.mid[0][k] = xr;
            self.mid[1][k] = xi;
            self.mag2[k] = xr * xr + xi * xi;
            self.lef[0][k] = s * (self.bre[k] + self.bre[nk]);
            self.lef[1][k] = s * (self.bim[k] - self.bim[nk]);
            self.rig[0][k] = s * (self.bim[k] + self.bim[nk]);
            self.rig[1][k] = -s * (self.bre[k] - self.bre[nk]);
        }
    }

    /// Local maxima (over two bins each way) above -100 dB of the loudest.
    fn find_peaks(&mut self) {
        self.peaks.clear();
        let top = self.mag2.iter().fold(0.0f32, |m, &x| m.max(x));
        let floor = top * 1e-10;
        let m = &self.mag2;
        for k in 0..BINS {
            let v = m[k];
            if v <= floor {
                continue;
            }
            let lo = k.saturating_sub(2);
            let hi = (k + 2).min(BINS - 1);
            if (lo..=hi).all(|j| j == k || m[j] < v || (m[j] == v && j > k)) {
                self.peaks.push(k as u32);
            }
        }
    }

    /// Each peak's turn: the unit complex number its region is multiplied by. Afresh (reset):
    /// none. Else the phase the mid had where this peak lands in the last frame put out,
    /// carried on by the peak's own frequency (times the transposition) over the hop, less
    /// the phase it has now.
    fn advance(&mut self, reset: bool, ratio: f32) {
        use std::f32::consts::TAU;
        self.turn.clear();
        for &pk in &self.peaks {
            let pk = pk as usize;
            if reset {
                self.turn.push([1.0, 0.0]);
                continue;
            }
            let (xr, xi) = (self.mid[0][pk], self.mid[1][pk]);
            // The mid PD earlier at this bin, in the zero-phase view too (from the first FFT).
            let nk = (PN - pk) % PN;
            let s = if pk & 1 == 1 { -0.5 } else { 0.5 };
            let (yr, yi) = (
                s * (self.aim[pk] + self.aim[nk]),
                -s * (self.are[pk] - self.are[nk]),
            );
            // Its phase change over PD: the expected turn plus the deviation, wrapped.
            let d = atan2(xi * yr - xr * yi, xr * yr + xi * yi);
            let wk = TAU * pk as f32 / PN as f32;
            let omega = wk + wrap(d - wk * PD as f32) / PD as f32;
            let adv = wrap(omega * ratio * PH as f32);
            let (sa, ca) = adv.sin_cos();
            // Where it lands, and the phase the last frame gave that bin.
            let tk = ((pk as f32 + shift_of(pk, ratio)).round() as usize).min(BINS - 1);
            let (pr, pi) = (self.out_m[0][tk], self.out_m[1][tk]);
            let pm = (pr * pr + pi * pi).sqrt();
            let xm = (xr * xr + xi * xi).sqrt();
            let (ur, ui) = if pm > 1e-20 {
                (pr / pm, pi / pm)
            } else {
                (xr / xm, xi / xm)
            };
            // New phase: u · e^(i adv); the turn: that over the peak's phase now.
            let (nr, ni) = (ur * ca - ui * sa, ur * sa + ui * ca);
            let (cr, ci) = (xr / xm, -xi / xm);
            self.turn.push([nr * cr - ni * ci, nr * ci + ni * cr]);
        }
    }

    /// Lays each peak's region out where it lands (moved by its transposition, a fraction of a
    /// bin read by interpolation), turned by its peak's turn, and (Complex Pro) scaled so the
    /// spectral envelope stays put.
    fn place(&mut self, ratio: f32, formants: f32) {
        for o in [&mut self.out_l, &mut self.out_r, &mut self.out_m] {
            o[0].fill(0.0);
            o[1].fill(0.0);
        }
        let shifting = (ratio - 1.0).abs() > 1e-6;
        let n = self.peaks.len();
        let mut lo = 0usize;
        for i in 0..n {
            let pk = self.peaks[i] as usize;
            let hi = match self.peaks.get(i + 1) {
                Some(&next) => (pk + next as usize) / 2 + 1,
                None => BINS,
            };
            let [tr, ti] = self.turn[i];
            if !shifting {
                for k in lo..hi {
                    for (src, dst) in [
                        (&self.lef, &mut self.out_l),
                        (&self.rig, &mut self.out_r),
                        (&self.mid, &mut self.out_m),
                    ] {
                        let (r, im) = (src[0][k], src[1][k]);
                        dst[0][k] = r * tr - im * ti;
                        dst[1][k] = r * ti + im * tr;
                    }
                }
            } else {
                let sh = shift_of(pk, ratio);
                let j0 = ((lo as f32 + sh).ceil().max(0.0)) as usize;
                let j1 = ((hi as f32 + sh).ceil().max(0.0) as usize).min(BINS);
                for j in j0..j1 {
                    let s = j as f32 - sh;
                    let k0 = (s.floor() as usize).min(BINS - 1);
                    let k1 = (k0 + 1).min(BINS - 1);
                    let fr = s - k0 as f32;
                    let g = if formants > 0.0 {
                        let e = self.env[k0] + (self.env[k1] - self.env[k0]) * fr;
                        (formants * (self.env[j] - e)).clamp(-4.0, 4.0).exp()
                    } else {
                        1.0
                    };
                    for (src, dst) in [
                        (&self.lef, &mut self.out_l),
                        (&self.rig, &mut self.out_r),
                        (&self.mid, &mut self.out_m),
                    ] {
                        let r = (src[0][k0] + (src[0][k1] - src[0][k0]) * fr) * g;
                        let im = (src[1][k0] + (src[1][k1] - src[1][k0]) * fr) * g;
                        dst[0][j] += r * tr - im * ti;
                        dst[1][j] += r * ti + im * tr;
                    }
                }
            }
            lo = hi;
        }
    }

    /// The log spectral envelope of the mid, from its real cepstrum with [`LIFTER`]
    /// coefficients kept, into `env` (natural log of magnitude).
    fn envelope(&mut self) {
        // Through the harmonics' tops, not the valleys between them: the loudest bin within
        // [`REACH`] each way (half the spacing of harmonics up to about 300 Hz) first, by
        // running maxima over blocks of the window's width (M. van Herk, "A fast algorithm
        // for local minimum and maximum filters on rectangular and octagonal kernels",
        // Pattern Recognition Letters 13, 1992): the scratch `are` and `aim` (free once the
        // turns are made) hold each block's maxima from its start and from its end.
        let w = 2 * REACH + 1;
        let (fwd, bwd) = (&mut self.are, &mut self.aim);
        for k in 0..BINS {
            let v = self.mag2[k];
            fwd[k] = if k % w == 0 { v } else { fwd[k - 1].max(v) };
        }
        for k in (0..BINS).rev() {
            let v = self.mag2[k];
            bwd[k] = if k % w == w - 1 || k == BINS - 1 {
                v
            } else {
                bwd[k + 1].max(v)
            };
        }
        let (re, im) = (&mut self.bre, &mut self.bim);
        for k in 0..BINS {
            let (lo, hi) = (k.saturating_sub(REACH), (k + REACH).min(BINS - 1));
            // [lo, hi] spans at most two blocks: the end of one and the start of the next.
            let top = bwd[lo].max(fwd[hi]);
            let v = 0.5 * (top + 1e-20).ln();
            re[k] = v;
            if k != 0 && k != PN / 2 {
                re[PN - k] = v;
            }
        }
        im.fill(0.0);
        // The log spectrum is real and even, so is its transform: the cepstrum (times PN).
        self.fft.forward(re, im);
        let scale = 1.0 / PN as f32;
        for q in 0..PN {
            let keep = !(LIFTER..=PN - LIFTER).contains(&q);
            re[q] = if keep { re[q] * scale } else { 0.0 };
            im[q] = 0.0;
        }
        self.fft.forward(re, im);
        self.env.copy_from_slice(&re[..BINS]);
    }

    /// Back to time: left and right as one complex spectrum Z = L + iR (and its mirror), out
    /// of the zero-phase view, the inverse by the forward transform (ifft(Z) = conj(fft(conj
    /// Z)) / N), windowed again.
    fn synthesise(&mut self) {
        for k in 0..BINS {
            let s = if k & 1 == 1 { -1.0 } else { 1.0 };
            // A real signal has no imaginary part at 0 Hz or at half the rate.
            let edge = if k == 0 || k == PN / 2 { 0.0 } else { s };
            let (lr, li) = (s * self.out_l[0][k], edge * self.out_l[1][k]);
            let (rr, ri) = (s * self.out_r[0][k], edge * self.out_r[1][k]);
            self.are[k] = lr - ri;
            self.aim[k] = -(li + rr);
            if k != 0 && k != PN / 2 {
                let nk = PN - k;
                self.are[nk] = lr + ri;
                self.aim[nk] = -(-li + rr);
            }
        }
        self.fft.forward(&mut self.are, &mut self.aim);
        let scale = 1.0 / PN as f32;
        for j in 0..PN {
            let w = self.win[j] * scale;
            self.left[j] = self.are[j] * w;
            self.right[j] = -self.aim[j] * w;
        }
    }
}

impl Default for Pvoc {
    fn default() -> Self {
        Self::new()
    }
}

/// Complex (and Complex Pro) a frame at a time for the audio thread: the hop of output being
/// heard, finished, and the frames already made that overlap what comes after it. Made with
/// its clip, on the control side.
#[derive(Debug)]
pub struct LiveVoc {
    pv: Pvoc,
    /// The windows' squares, summed where frames overlap.
    win2: Vec<f32>,
    /// What the frames made so far add up to, from `seg_start + PH` on, and their weights.
    acc: [Vec<f32>; 2],
    norm: Vec<f32>,
    /// The hop being heard and its first timeline frame (when `have`).
    seg: [Vec<f32>; 2],
    seg_start: i64,
    have: bool,
    /// Where in the recording the last frame was taken from (its middle).
    prev_c: Option<f64>,
}

impl LiveVoc {
    pub fn new() -> Self {
        let pv = Pvoc::new();
        let win2 = pv.win.iter().map(|w| w * w).collect();
        Self {
            pv,
            win2,
            acc: [vec![0.0; PN], vec![0.0; PN]],
            norm: vec![0.0; PN],
            seg: [vec![0.0; PH], vec![0.0; PH]],
            seg_start: 0,
            have: false,
            prev_c: None,
        }
    }

    /// The playhead moved by `delta` frames with the music keeping its place (a tempo change):
    /// what is being heard carries on, and the next frame is taken where the new tempo puts it.
    pub fn shift(&mut self, delta: i64) {
        self.seg_start += delta;
    }

    /// The first frame of the hop that holds timeline frame `frame`, on a grid of [`PH`] from
    /// `grid0`.
    pub fn hop_start(frame: i64, grid0: i64) -> i64 {
        frame - (frame - grid0).rem_euclid(PH as i64)
    }

    /// Fills `ol`, `or` with the output from timeline frame `t` on. `src_at`: the recording's
    /// frame heard at a timeline frame, `out_of` the other way; `marks` the hits (sorted source
    /// frames, see [`anchored`]). A frame
    /// outside the hop held, other than the next one's, starts afresh there (a jump).
    #[allow(clippy::too_many_arguments)]
    pub fn fill(
        &mut self,
        t: i64,
        grid0: i64,
        left: &[f32],
        right: &[f32],
        ol: &mut [f32],
        or: &mut [f32],
        src_at: impl Fn(f64) -> f64,
        out_of: impl Fn(f64) -> f64,
        marks: &[f64],
        ratio: f32,
        formants: f32,
    ) {
        let k = ol.len().min(or.len());
        let h = PH as i64;
        let mut i = 0;
        while i < k {
            let f = t + i as i64;
            if !self.have || f < self.seg_start || f >= self.seg_start + 2 * h {
                // A jump (or the start): the frame a hop before, then this hop's.
                let s = Self::hop_start(f, grid0);
                self.acc[0].fill(0.0);
                self.acc[1].fill(0.0);
                self.norm.fill(0.0);
                self.prev_c = None;
                self.frame(
                    s - h,
                    left,
                    right,
                    (&src_at, &out_of),
                    marks,
                    ratio,
                    formants,
                );
                self.emit();
                self.frame(s, left, right, (&src_at, &out_of), marks, ratio, formants);
                self.emit();
                self.seg_start = s;
                self.have = true;
            } else if f >= self.seg_start + h {
                let s = self.seg_start + h;
                self.frame(s, left, right, (&src_at, &out_of), marks, ratio, formants);
                self.emit();
                self.seg_start = s;
            }
            let o = (f - self.seg_start) as usize;
            let m = (PH - o).min(k - i);
            ol[i..i + m].copy_from_slice(&self.seg[0][o..o + m]);
            or[i..i + m].copy_from_slice(&self.seg[1][o..o + m]);
            i += m;
        }
    }

    /// Makes the frame laid down from timeline frame `p` (the start of the overlap held) and
    /// adds it in.
    #[allow(clippy::too_many_arguments)]
    fn frame(
        &mut self,
        p: i64,
        left: &[f32],
        right: &[f32],
        (src_at, out_of): (&impl Fn(f64) -> f64, &impl Fn(f64) -> f64),
        marks: &[f64],
        ratio: f32,
        formants: f32,
    ) {
        let c = src_at(p as f64 + (PN / 2) as f64);
        let (a, reset, plain) = match anchored(p as f64, c, marks, out_of) {
            Some(a) => (a, true, false),
            None => (
                (c - (PN / 2) as f64).round() as isize,
                resets(self.prev_c, c, marks),
                true,
            ),
        };
        let cut = if plain {
            cut_at(p as f64, a, marks, out_of)
        } else {
            None
        };
        self.pv
            .frame_cut(left, right, a, reset, ratio, formants, cut);
        for j in 0..PN {
            self.acc[0][j] += self.pv.left[j];
            self.acc[1][j] += self.pv.right[j];
            self.norm[j] += self.win2[j];
        }
        self.prev_c = Some(c);
    }

    /// The first hop of the overlap is finished: it becomes the hop heard, and the rest moves
    /// up a hop.
    fn emit(&mut self) {
        for j in 0..PH {
            let n = self.norm[j];
            let g = if n > 1e-3 { 1.0 / n } else { 0.0 };
            self.seg[0][j] = self.acc[0][j] * g;
            self.seg[1][j] = self.acc[1][j] * g;
        }
        let [al, ar] = &mut self.acc;
        for v in [al, ar, &mut self.norm] {
            v.copy_within(PH.., 0);
            v[PN - PH..].fill(0.0);
        }
    }
}

impl Default for LiveVoc {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_stops_short_of_a_hit_a_later_frame_plays() {
        // Twice as slow: output frame o hears source frame o / 2.
        let out_of = |m: f64| 2.0 * m;
        let marks = [10_000.0, 30_000.0];
        // A frame laid down from 15 000 (output ending before 20 000, where the hit is heard),
        // analysed from 9 000: it would hear the hit at 10 000 early, so it stops there.
        assert_eq!(cut_at(15_000.0, 9_000, &marks, out_of), Some(10_000));
        // One whose stretch of output holds the hit is anchored instead: no cut.
        assert_eq!(cut_at(18_000.0, 9_500, &marks, out_of), None);
        // No hit inside its window: no cut.
        assert_eq!(cut_at(1_000.0, 500, &marks, out_of), None);
        assert_eq!(cut_gain(9_000, 10_000), 1.0);
        assert_eq!(cut_gain(10_000, 10_000), 0.0);
        assert_eq!(cut_gain(10_000 - CUT_FADE as isize / 2, 10_000), 0.5);
    }

    #[test]
    fn the_fast_arctangent_is_within_a_hundred_thousandth_of_a_radian() {
        let mut worst = 0.0f32;
        for i in 0..3600 {
            let a = i as f32 * 0.1f32.to_radians() - std::f32::consts::PI;
            for r in [1e-3f32, 0.7, 1.0, 50.0] {
                let (y, x) = (a.sin() * r, a.cos() * r);
                let d = wrap(atan2(y, x) - y.atan2(x)).abs();
                worst = worst.max(d);
            }
        }
        assert!(worst < 2e-5, "worst {worst}");
        assert_eq!(atan2(0.0, 0.0), 0.0);
    }

    #[test]
    fn a_reset_comes_at_the_start_a_jump_or_a_hit() {
        let marks = [10_000.0, 20_000.0];
        assert!(resets(None, 0.0, &marks));
        assert!(!resets(Some(0.0), 1000.0, &marks));
        assert!(
            resets(Some(9_500.0), 10_000.0, &marks),
            "a hit at the frame"
        );
        assert!(!resets(Some(10_000.0), 10_500.0, &marks), "just past it");
        assert!(resets(Some(5_000.0), 4_000.0, &marks), "back");
        assert!(
            resets(Some(30_000.0), 30_000.0 + PN as f64 + 1.0, &marks),
            "a jump"
        );
    }

    #[test]
    fn transposing_moves_the_peaks_by_their_ratio() {
        assert!((semitone_ratio(12.0) - 2.0).abs() < 1e-6);
        assert!((semitone_ratio(-12.0) - 0.5).abs() < 1e-6);
        assert!((shift_of(100, semitone_ratio(7.0)) - 49.83).abs() < 0.01);
    }
}
