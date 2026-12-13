//! Partitioned FFT convolution with no extra delay beyond one 128-frame hop, for the Hybrid
//! Reverb's impulse responses.
//!
//! The impulse response is cut into a non-uniform partition: a head of 128-frame pieces, then
//! 1024-frame pieces, then 8192-frame pieces (Gardner, "Efficient convolution without
//! input-output delay", JAES 43(3), 1995; García, "Optimal filter partition for efficient
//! convolution with short input/output delay", AES 113th Convention, 2002). Each part is a
//! uniformly partitioned overlap-save convolver with a frequency-domain delay line (Wefers,
//! "Partitioned convolution algorithms for real-time auralization", PhD thesis, RWTH Aachen,
//! 2015, ch. 5). A part with long pieces starts each piece's transform when its input is
//! complete and spreads the multiply-adds across the hops until its output is due (the head
//! covers that time), and each track starts its long parts at a different hop, so no single
//! block pays for all tracks' big transforms at once.
//!
//! Both channels share one complex FFT: the left in the real part, the right in the imaginary
//! part, separated afterwards by conjugate symmetry (the "two real FFTs for the price of one"
//! identity, e.g. Oppenheim & Schafer, "Discrete-Time Signal Processing", 3rd ed., problem 9.5;
//! J. O. Smith, "Mathematics of the DFT", 2007). The FFT is an iterative radix-2 Cooley-Tukey.
//!
//! Everything is sized when the convolver is made (on the control side); [`Convolver::process`]
//! never allocates.

/// The hop: input is gathered and output given out in pieces this long (also the latency).
pub const HOP: usize = 128;
/// The parts' piece sizes.
const SIZES: [usize; 3] = [HOP, 1024, 8192];

/// The points [`Fft::forward`] takes through its small passes at a time (16 KB of complex
/// floats: the nearest cache).
const BLOCK: usize = 2048;

/// An in-place complex FFT of a power-of-two size, the real and imaginary parts in separate
/// arrays. Iterative radix-2 decimation in time: the first two passes need no twiddles and are
/// done as one radix-4 pass; every later pass reads its twiddles from its own contiguous table
/// and runs its butterflies over contiguous halves, so the compiler vectorises them.
#[derive(Debug, Clone)]
pub struct Fft {
    n: usize,
    /// Per pass of size m >= 8: its m/2 twiddles, the passes one after another.
    cos: Vec<f32>,
    sin: Vec<f32>,
    /// The bit-reversal permutation as swaps (i < j).
    swaps: Vec<(u32, u32)>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 4);
        let bits = n.trailing_zeros();
        let (mut cos, mut sin) = (Vec::new(), Vec::new());
        let mut m = 8;
        while m <= n {
            for j in 0..m / 2 {
                let a = -std::f64::consts::TAU * j as f64 / m as f64;
                cos.push(a.cos() as f32);
                sin.push(a.sin() as f32);
            }
            m *= 2;
        }
        let swaps = (0..n as u32)
            .filter_map(|i| {
                let j = i.reverse_bits() >> (32 - bits);
                (j > i).then_some((i, j))
            })
            .collect();
        Self { n, cos, sin, swaps }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// X[k] = Σ x[n] e^(-2πikn/N), in place.
    pub fn forward(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        let (re, im) = (&mut re[..n], &mut im[..n]);
        for &(i, j) in &self.swaps {
            re.swap(i as usize, j as usize);
            im.swap(i as usize, j as usize);
        }
        // The passes up to BLOCK points run block by block, so a block stays in the nearest
        // cache through all of them; only the larger passes go over the whole array. Every
        // butterfly is the same as pass after pass over the whole array, so the result is too.
        // (Written out in place rather than as calls: so the loops are vectorised.)
        macro_rules! pass {
            ($re:expr, $im:expr, $m:expr) => {{
                let half = $m / 2;
                // The passes' twiddles lie one after another from m = 8: 4 + 8 + ... + m/4
                // before this one's.
                let tw = half - 4;
                let (wc, ws) = (&self.cos[tw..tw + half], &self.sin[tw..tw + half]);
                let (wc, ws) = (wc.as_chunks::<4>().0, ws.as_chunks::<4>().0);
                for (r, i) in $re.chunks_exact_mut($m).zip($im.chunks_exact_mut($m)) {
                    let (ar, br) = r.split_at_mut(half);
                    let (ai, bi) = i.split_at_mut(half);
                    // Four butterflies at a time, as fixed-size arrays: one vector each on SSE.
                    let (ar, br) = (ar.as_chunks_mut::<4>().0, br.as_chunks_mut::<4>().0);
                    let (ai, bi) = (ai.as_chunks_mut::<4>().0, bi.as_chunks_mut::<4>().0);
                    for ((((ar, br), ai), bi), (wc, ws)) in ar
                        .iter_mut()
                        .zip(br.iter_mut())
                        .zip(ai.iter_mut())
                        .zip(bi.iter_mut())
                        .zip(wc.iter().zip(ws))
                    {
                        // Loaded whole, then worked out, then stored whole: no store can
                        // touch what a later load reads, so the four lanes go as one vector.
                        let (xr, xi, yr, yi, c, s) = (*ar, *ai, *br, *bi, *wc, *ws);
                        let tr: [f32; 4] = std::array::from_fn(|j| c[j] * yr[j] - s[j] * yi[j]);
                        let ti: [f32; 4] = std::array::from_fn(|j| c[j] * yi[j] + s[j] * yr[j]);
                        *br = std::array::from_fn(|j| xr[j] - tr[j]);
                        *bi = std::array::from_fn(|j| xi[j] - ti[j]);
                        *ar = std::array::from_fn(|j| xr[j] + tr[j]);
                        *ai = std::array::from_fn(|j| xi[j] + ti[j]);
                    }
                }
            }};
        }
        let block = n.min(BLOCK);
        for (rb, ib) in re.chunks_exact_mut(block).zip(im.chunks_exact_mut(block)) {
            // Passes of size 2 and 4 together: twiddles 1 and -i only.
            for (r, i) in rb
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(ib.as_chunks_mut::<4>().0.iter_mut())
            {
                let (x, y) = (*r, *i);
                let (a0r, a0i) = (x[0] + x[1], y[0] + y[1]);
                let (a1r, a1i) = (x[0] - x[1], y[0] - y[1]);
                let (b0r, b0i) = (x[2] + x[3], y[2] + y[3]);
                let (b1r, b1i) = (x[2] - x[3], y[2] - y[3]);
                // b1 times -i: (x, y) -> (y, -x).
                *r = [a0r + b0r, a1r + b1i, a0r - b0r, a1r - b1i];
                *i = [a0i + b0i, a1i - b1r, a0i - b0i, a1i + b1r];
            }
            let mut m = 8;
            while m <= block {
                pass!(rb, ib, m);
                m *= 2;
            }
        }
        let mut m = 2 * block;
        while m <= n {
            pass!(re, im, m);
            m *= 2;
        }
    }

    /// N times the inverse transform, in place (swapping the parts turns the forward transform
    /// into the inverse).
    pub fn inverse_unscaled(&self, re: &mut [f32], im: &mut [f32]) {
        self.forward(im, re);
    }
}

/// Splits the transform `z` of `l + i r` (both real, length `n`) into the transforms of `l` and
/// `r`, bins 0..=n/2: returns ((L re, L im), (R re, R im)) for bin `k`.
#[inline]
fn split(re: &[f32], im: &[f32], n: usize, k: usize) -> ((f32, f32), (f32, f32)) {
    let j = (n - k) & (n - 1);
    let (a, b, c, d) = (re[k], im[k], re[j], im[j]);
    (
        (0.5 * (a + c), 0.5 * (b - d)),
        (0.5 * (b + d), -0.5 * (a - c)),
    )
}

/// a += x h over complex bins (real and imaginary parts apart), every slice as long as `ar`.
#[inline(always)]
fn mac(ar: &mut [f32], ai: &mut [f32], xr: &[f32], xi: &[f32], hr: &[f32], hi: &[f32]) {
    let n = ar.len();
    let (ai, xr, xi, hr, hi) = (&mut ai[..n], &xr[..n], &xi[..n], &hr[..n], &hi[..n]);
    for k in 0..n {
        ar[k] += xr[k] * hr[k] - xi[k] * hi[k];
        ai[k] += xr[k] * hi[k] + xi[k] * hr[k];
    }
}

/// [`split`] over bins 0..=n/2 into `out` (L re, L im, R re, R im), each n/2 + 1 long.
fn split_into(re: &[f32], im: &[f32], out: [&mut [f32]; 4]) {
    let n = re.len();
    let half = n / 2;
    let [lr, li, rr, ri] = out;
    let (lr, li, rr, ri) = (
        &mut lr[..=half],
        &mut li[..=half],
        &mut rr[..=half],
        &mut ri[..=half],
    );
    let im = &im[..n];
    for k in 0..=half {
        let ((a, b), (c, d)) = split(re, im, n, k);
        lr[k] = a;
        li[k] = b;
        rr[k] = c;
        ri[k] = d;
    }
}

/// One uniformly partitioned part: pieces of `b` frames from `offset` on in the response.
#[derive(Debug, Clone)]
struct Part {
    b: usize,
    bins: usize,
    parts: usize,
    offset: usize,
    fft: Fft,
    /// The response's pieces, transformed: per piece, `bins` bins, left and right.
    h: [Vec<f32>; 4],
    /// The input's pieces, transformed (the frequency-domain delay line), newest at `slot`.
    x: [Vec<f32>; 4],
    slot: usize,
    /// The last 2b input frames per channel (a ring; `pos` the oldest).
    input: [Vec<f32>; 2],
    pos: usize,
    acc: [Vec<f32>; 4],
    work: [Vec<f32>; 2],
    /// Hops per piece; which hop of the period this is; where its period starts.
    hops: usize,
    phase: usize,
    /// Whether a piece is being worked on, and the abs. frame its input ended at.
    busy: bool,
    end: u64,
    step: usize,
}

impl Part {
    fn new(ir: [&[f32]; 2], b: usize, offset: usize, len: usize, stagger: usize) -> Self {
        let parts = (len - offset).div_ceil(b);
        let n = 2 * b;
        let bins = b + 1;
        let fft = Fft::new(n);
        let mut h = [
            vec![0.0; parts * bins],
            vec![0.0; parts * bins],
            vec![0.0; parts * bins],
            vec![0.0; parts * bins],
        ];
        let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
        let scale = 1.0 / n as f32;
        for p in 0..parts {
            re.fill(0.0);
            im.fill(0.0);
            for i in 0..b {
                let at = offset + p * b + i;
                re[i] = ir[0].get(at).copied().unwrap_or(0.0);
                im[i] = ir[1].get(at).copied().unwrap_or(0.0);
            }
            fft.forward(&mut re, &mut im);
            for k in 0..bins {
                let ((lr, li), (rr, ri)) = split(&re, &im, n, k);
                h[0][p * bins + k] = lr * scale;
                h[1][p * bins + k] = li * scale;
                h[2][p * bins + k] = rr * scale;
                h[3][p * bins + k] = ri * scale;
            }
        }
        let hops = b / HOP;
        Self {
            b,
            bins,
            parts,
            offset,
            fft,
            h,
            x: std::array::from_fn(|_| vec![0.0; parts * bins]),
            slot: 0,
            input: [vec![0.0; n], vec![0.0; n]],
            pos: 0,
            acc: std::array::from_fn(|_| vec![0.0; bins]),
            work: [vec![0.0; n], vec![0.0; n]],
            hops,
            phase: (stagger * 5 + offset / HOP) % hops,
            busy: false,
            end: 0,
            step: 0,
        }
    }

    /// One hop: `l`/`r` (HOP frames) came in, ending at abs. frame `t`; finished output goes
    /// into `ring` (its frame `f` at `f + HOP`, the convolver's latency).
    fn hop(&mut self, l: &[f32], r: &[f32], t: u64, hop_index: u64, ring: &mut [Vec<f32>; 2]) {
        let n = 2 * self.b;
        self.input[0][self.pos..self.pos + HOP].copy_from_slice(l);
        self.input[1][self.pos..self.pos + HOP].copy_from_slice(r);
        self.pos = (self.pos + HOP) & (n - 1);
        if (hop_index as usize + self.phase).is_multiple_of(self.hops) {
            // A piece is complete: transform the last 2b frames into the delay line.
            debug_assert!(!self.busy);
            let [wr, wi] = &mut self.work;
            // The ring from its oldest frame on.
            let tail = n - self.pos;
            for (w, x) in [(&mut *wr, &self.input[0]), (&mut *wi, &self.input[1])] {
                w[..tail].copy_from_slice(&x[self.pos..n]);
                w[tail..n].copy_from_slice(&x[..self.pos]);
            }
            self.fft.forward(wr, wi);
            self.slot = (self.slot + 1) % self.parts;
            let (o, bins) = (self.slot * self.bins, self.bins);
            let [x0, x1, x2, x3] = &mut self.x;
            split_into(
                wr,
                wi,
                [
                    &mut x0[o..o + bins],
                    &mut x1[o..o + bins],
                    &mut x2[o..o + bins],
                    &mut x3[o..o + bins],
                ],
            );
            for a in &mut self.acc {
                a.fill(0.0);
            }
            self.busy = true;
            self.end = t;
            self.step = 0;
        }
        if !self.busy {
            return;
        }
        // This hop's share of the multiply-adds.
        let (from, to) = (
            self.step * self.parts / self.hops,
            (self.step + 1) * self.parts / self.hops,
        );
        let bins = self.bins;
        let [ar, ai, br, bi] = &mut self.acc;
        let (ar, ai, br, bi) = (
            &mut ar[..bins],
            &mut ai[..bins],
            &mut br[..bins],
            &mut bi[..bins],
        );
        for p in from..to {
            let s = (self.slot + self.parts - p) % self.parts;
            let (xo, ho) = (s * bins, p * bins);
            let (x0, x1) = (&self.x[0][xo..xo + bins], &self.x[1][xo..xo + bins]);
            let (x2, x3) = (&self.x[2][xo..xo + bins], &self.x[3][xo..xo + bins]);
            let (h0, h1) = (&self.h[0][ho..ho + bins], &self.h[1][ho..ho + bins]);
            let (h2, h3) = (&self.h[2][ho..ho + bins], &self.h[3][ho..ho + bins]);
            // Every slice is exactly `bins` long (and the accumulators are slices, not the
            // vectors that own them), so the loop runs without bounds checks, in vectors.
            mac(ar, ai, x0, x1, h0, h1);
            mac(br, bi, x2, x3, h2, h3);
        }
        self.step += 1;
        if self.step < self.hops {
            return;
        }
        // Done: back to the time domain; the last b frames are this piece's output.
        let [wr, wi] = &mut self.work;
        let [ar, ai, br, bi] = &self.acc;
        for k in 0..bins {
            wr[k] = ar[k] - bi[k];
            wi[k] = ai[k] + br[k];
        }
        for k in bins..n {
            let j = n - k;
            wr[k] = ar[j] + bi[j];
            wi[k] = -ai[j] + br[j];
        }
        self.fft.inverse_unscaled(wr, wi);
        let len = ring[0].len();
        let first =
            (self.end + self.offset as u64 + HOP as u64 - self.b as u64) as usize & (len - 1);
        // In at most two runs (where the ring wraps).
        let b = self.b;
        let run = (len - first).min(b);
        for (r, w) in ring.iter_mut().zip([&wr[b..2 * b], &wi[b..2 * b]]) {
            for (y, x) in r[first..first + run].iter_mut().zip(&w[..run]) {
                *y += x;
            }
            for (y, x) in r[..b - run].iter_mut().zip(&w[run..]) {
                *y += x;
            }
        }
        self.busy = false;
    }
}

/// A stereo convolver: the left input through the left response, the right through the right,
/// one hop late.
#[derive(Debug, Clone)]
pub struct Convolver {
    parts: Vec<Part>,
    inbuf: [[f32; HOP]; 2],
    outbuf: [[f32; HOP]; 2],
    pos: usize,
    ring: [Vec<f32>; 2],
    t: u64,
    hops: u64,
    len: usize,
}

impl Convolver {
    /// A convolver for these responses (the longer sets the length); `stagger` spreads the
    /// long parts' work differently for each instance. Allocates: the control side's.
    pub fn new(left: &[f32], right: &[f32], stagger: usize) -> Self {
        let len = left.len().max(right.len()).max(1);
        let mut parts = Vec::new();
        // Part k covers [2 SIZES[k], 2 SIZES[k+1]) (the head from 0), the last to the end.
        let mut start = 0;
        for (k, &b) in SIZES.iter().enumerate() {
            if start >= len {
                break;
            }
            let end = match SIZES.get(k + 1) {
                Some(&next) => (2 * next).min(len),
                None => len,
            };
            parts.push(Part::new([left, right], b, start, end, stagger));
            start = end;
        }
        let ring = 2 * SIZES[SIZES.len() - 1];
        Self {
            parts,
            inbuf: [[0.0; HOP]; 2],
            outbuf: [[0.0; HOP]; 2],
            pos: 0,
            ring: [vec![0.0; ring], vec![0.0; ring]],
            t: 0,
            hops: 0,
            len,
        }
    }

    /// The response's length, frames.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Replaces `left`/`right` with their convolution, [`HOP`] frames late.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut i = 0;
        while i < n {
            let m = (HOP - self.pos).min(n - i);
            for j in 0..m {
                let p = self.pos + j;
                self.inbuf[0][p] = left[i + j];
                self.inbuf[1][p] = right[i + j];
                left[i + j] = self.outbuf[0][p];
                right[i + j] = self.outbuf[1][p];
            }
            self.pos += m;
            i += m;
            if self.pos == HOP {
                self.pos = 0;
                self.run_hop();
            }
        }
    }

    fn run_hop(&mut self) {
        self.t += HOP as u64;
        let [il, ir] = &self.inbuf;
        for part in &mut self.parts {
            part.hop(il, ir, self.t, self.hops, &mut self.ring);
        }
        self.hops += 1;
        // The next hop's output: frames t..t+HOP of the ring, cleared for reuse.
        let mask = self.ring[0].len() - 1;
        for c in 0..2 {
            for j in 0..HOP {
                let at = (self.t as usize + j) & mask;
                self.outbuf[c][j] = self.ring[c][at];
                self.ring[c][at] = 0.0;
            }
        }
    }

    /// Bytes it holds (for tests and sizing).
    pub fn bytes(&self) -> usize {
        self.parts
            .iter()
            .map(|p| 4 * (8 * p.parts * p.bins + 8 * p.b + 4 * p.bins + 4 * p.b))
            .sum::<usize>()
            + 8 * self.ring[0].len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(seed: u32, n: usize) -> Vec<f32> {
        let mut x = seed;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32) - 0.5
            })
            .collect()
    }

    fn direct(x: &[f32], h: &[f32], n: usize) -> Vec<f32> {
        (0..n)
            .map(|t| {
                let mut s = 0.0f64;
                for (k, hk) in h.iter().enumerate().take(t + 1) {
                    s += *hk as f64 * x[t - k] as f64;
                }
                s as f32
            })
            .collect()
    }

    #[test]
    fn fft_matches_the_dft() {
        let n = 64;
        let fft = Fft::new(n);
        let x = noise(7, n);
        let (mut re, mut im) = (x.clone(), vec![0.0; n]);
        fft.forward(&mut re, &mut im);
        for k in [0, 1, 5, 31, 32, 63] {
            let (mut sr, mut si) = (0.0f64, 0.0f64);
            for (t, v) in x.iter().enumerate() {
                let a = -std::f64::consts::TAU * (k * t) as f64 / n as f64;
                sr += *v as f64 * a.cos();
                si += *v as f64 * a.sin();
            }
            assert!((re[k] as f64 - sr).abs() < 1e-4 && (im[k] as f64 - si).abs() < 1e-4);
        }
        fft.inverse_unscaled(&mut re, &mut im);
        for (a, b) in re.iter().zip(&x) {
            assert!((a / n as f32 - b).abs() < 1e-5);
        }
    }

    #[test]
    fn matches_direct_convolution_through_every_part() {
        // A response long enough to reach the 8192-frame part (it starts at 16,384).
        let len = 21_000;
        let hl: Vec<f32> = noise(1, len)
            .iter()
            .enumerate()
            .map(|(i, v)| v * (-(i as f32) / 6000.0).exp())
            .collect();
        let hr: Vec<f32> = noise(2, len)
            .iter()
            .enumerate()
            .map(|(i, v)| v * (-(i as f32) / 6000.0).exp())
            .collect();
        let frames = 40_000;
        let xl = noise(3, frames);
        let xr = noise(4, frames);
        for stagger in [0, 3] {
            let mut c = Convolver::new(&hl, &hr, stagger);
            let (mut l, mut r) = (xl.clone(), xr.clone());
            // Odd block sizes, as the engine may give.
            let mut i = 0;
            let mut k = 0;
            while i < frames {
                let m = [128, 37, 64, 1, 200][k % 5].min(frames - i);
                c.process(&mut l[i..i + m], &mut r[i..i + m]);
                i += m;
                k += 1;
            }
            let want_l = direct(&xl, &hl, frames - HOP);
            let want_r = direct(&xr, &hr, frames - HOP);
            let peak = want_l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            for t in (0..frames - HOP).step_by(7) {
                assert!(
                    (l[t + HOP] - want_l[t]).abs() < 2e-3 * peak,
                    "left at {t}: {} vs {}",
                    l[t + HOP],
                    want_l[t]
                );
                assert!((r[t + HOP] - want_r[t]).abs() < 2e-3 * peak, "right at {t}");
            }
            assert!(l[..HOP].iter().all(|v| *v == 0.0));
        }
    }

    #[test]
    fn short_responses_use_only_the_head() {
        let h = [1.0f32, 0.5, 0.25];
        let mut c = Convolver::new(&h, &h, 0);
        assert_eq!(c.parts.len(), 1);
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        l[10] = 1.0;
        c.process(&mut l, &mut r);
        assert!((l[10 + HOP] - 1.0).abs() < 1e-5);
        assert!((l[12 + HOP] - 0.25).abs() < 1e-5);
        assert!(r.iter().all(|v| v.abs() < 1e-6));
    }
}
