//! A render as a file in the export formats (render.js `encode`): WAV (32-bit float, or 16 or
//! 24 bit), FLAC (16 or 24 bit: the page's own encoder, flac.js, ported line for line, so
//! the two write the same bytes for the same samples) and MP3 (ripple-mp3: rusty_mp3, pure
//! Rust, Apache-2.0, the module the page's export worker runs). 48 kHz stereo throughout.

use crate::media::Audio;

/// An export format (render.js `format`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// WAV, 32-bit float (the project's own format).
    Wav32,
    /// WAV, 16 or 24 bit integers (dithered).
    Wav { bits: u32 },
    /// FLAC, 16 or 24 bit (dithered).
    Flac { bits: u32 },
    /// MP3, CBR at `kbps`.
    Mp3 { kbps: u32 },
}

impl Format {
    /// The file's extension and MIME type.
    pub fn ext(&self) -> (&'static str, &'static str) {
        match self {
            Format::Wav32 | Format::Wav { .. } => ("wav", "audio/wav"),
            Format::Flac { .. } => ("flac", "audio/flac"),
            Format::Mp3 { .. } => ("mp3", "audio/mpeg"),
        }
    }
}

/// `audio` as a file in `format`. `dither`: the triangular dither integers get (off: plain
/// rounding, as the tests compare).
pub fn encode(audio: &Audio, format: Format, dither: bool) -> Result<Vec<u8>, String> {
    match format {
        Format::Wav32 => Ok(wav_float(audio)),
        Format::Wav { bits } | Format::Flac { bits } if bits != 16 && bits != 24 => {
            Err(format!("{bits}-bit integers aren't exported (16 or 24)"))
        }
        Format::Wav { bits } => {
            let mut rng = Dither::new(dither);
            let l = quantise(&audio.left, bits, &mut rng);
            let r = quantise(&audio.right, bits, &mut rng);
            Ok(wav_pcm(&l, &r, bits))
        }
        Format::Flac { bits } => {
            let mut rng = Dither::new(dither);
            let l = quantise(&audio.left, bits, &mut rng);
            let r = quantise(&audio.right, bits, &mut rng);
            Ok(flac(&l, &r, bits))
        }
        Format::Mp3 { kbps } => {
            let mut x = Vec::with_capacity(audio.frames() * 2);
            for i in 0..audio.frames() {
                x.push(audio.left[i]);
                x.push(audio.right[i]);
            }
            ripple_mp3::encode(&x, kbps).map_err(|e| format!("the MP3 encoder failed: {e:?}"))
        }
    }
}

/// WAV, 48 kHz, 32-bit float, stereo (wav.js wavFloat32).
pub fn wav_float(audio: &Audio) -> Vec<u8> {
    let n = audio.frames();
    let data = n * 8;
    let mut out = Vec::with_capacity(44 + data);
    header(&mut out, 3, 32, data);
    for i in 0..n {
        out.extend_from_slice(&audio.left[i].to_le_bytes());
        out.extend_from_slice(&audio.right[i].to_le_bytes());
    }
    out
}

fn header(out: &mut Vec<u8>, code: u16, bits: u32, data: usize) {
    let bytes = bits / 8;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&code.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&48_000u32.to_le_bytes());
    out.extend_from_slice(&(48_000 * 2 * bytes).to_le_bytes());
    out.extend_from_slice(&(2 * bytes as u16).to_le_bytes());
    out.extend_from_slice(&(bits as u16).to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data as u32).to_le_bytes());
}

/// WAV of 16 or 24 bit integers (wav.js wavPcm).
pub fn wav_pcm(left: &[i32], right: &[i32], bits: u32) -> Vec<u8> {
    let bytes = (bits / 8) as usize;
    let data = left.len() * 2 * bytes;
    let mut out = Vec::with_capacity(44 + data);
    header(&mut out, 1, bits, data);
    for (l, r) in left.iter().zip(right) {
        for x in [l, r] {
            out.extend_from_slice(&x.to_le_bytes()[..bytes]);
        }
    }
    out
}

/// Triangular dither from a small generator of its own (the page draws Math.random).
pub struct Dither {
    on: bool,
    s: u64,
}

impl Dither {
    pub fn new(on: bool) -> Self {
        Dither {
            on,
            s: 0x9e37_79b9_7f4a_7c15,
        }
    }
    fn unit(&mut self) -> f64 {
        // xorshift64*
        self.s ^= self.s >> 12;
        self.s ^= self.s << 25;
        self.s ^= self.s >> 27;
        (self.s.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn next(&mut self) -> f64 {
        if self.on {
            self.unit() - self.unit()
        } else {
            0.0
        }
    }
}

/// Float samples (-1..1) to integers of `bits` (flac.js quantise): with triangular dither,
/// rounded half up, clamped.
pub fn quantise(x: &[f32], bits: u32, dither: &mut Dither) -> Vec<i32> {
    let scale = 2f64.powi(bits as i32 - 1);
    let (lo, hi) = (-scale, scale - 1.0);
    x.iter()
        .map(|&v| {
            let d = dither.next();
            (v as f64 * scale + d + 0.5).floor().clamp(lo, hi) as i32
        })
        .collect()
}

const BLOCK: usize = 4096;

/// The bits of a FLAC stream, most significant first.
struct Bits {
    buf: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    /// The low `n` (at most 32) bits of `v`.
    fn put(&mut self, v: u64, n: u32) {
        if n == 0 {
            return;
        }
        self.acc = (self.acc << n) | (v & ((1u64 << n) - 1));
        self.n += n;
        while self.n >= 8 {
            self.n -= 8;
            self.buf.push((self.acc >> self.n) as u8);
        }
        self.acc &= (1u64 << self.n) - 1;
    }
    /// A signed value in `n` bits, two's complement.
    fn signed(&mut self, v: i64, n: u32) {
        self.put(v as u64, n);
    }
    /// `q` zeros, then a one.
    fn unary(&mut self, mut q: u64) {
        while q >= 24 {
            self.put(0, 24);
            q -= 24;
        }
        self.put(1, q as u32 + 1);
    }
    fn align(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }
}

fn crc8(b: &[u8]) -> u8 {
    let mut c = 0u8;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
        }
    }
    c
}

fn crc16(b: &[u8]) -> u16 {
    let mut c = 0u16;
    for &x in b {
        c ^= (x as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x8005
            } else {
                c << 1
            };
        }
    }
    c
}

/// The residual of a fixed predictor of `order` over x[0..n).
fn residual(x: &[i64], n: usize, order: usize, out: &mut [i64]) {
    for i in order..n {
        out[i] = match order {
            0 => x[i],
            1 => x[i] - x[i - 1],
            2 => x[i] - 2 * x[i - 1] + x[i - 2],
            3 => x[i] - 3 * x[i - 1] + 3 * x[i - 2] - x[i - 3],
            _ => x[i] - 4 * x[i - 1] + 6 * x[i - 2] - 4 * x[i - 3] + x[i - 4],
        };
    }
}

fn zig(r: i64) -> u64 {
    if r >= 0 {
        2 * r as u64
    } else {
        (-2 * r - 1) as u64
    }
}

/// Rice parameter and estimated bits for `count` values summing to `sum`.
fn rice(sum: u64, count: usize) -> (u32, u64) {
    if count == 0 {
        return (0, 0);
    }
    let mean = sum as f64 / count as f64;
    let k = if mean >= 2.0 {
        (mean.log2().floor() as u32).min(30)
    } else {
        0
    };
    (k, count as u64 * (k as u64 + 1) + (sum >> k))
}

/// The cheapest partition order and Rice parameters for zigzagged residuals u[order..n).
fn plan(u: &[u64], n: usize, order: usize) -> (u32, Vec<u32>, u64) {
    let mut max_p = 0;
    while max_p < 8 && n.is_multiple_of(1 << (max_p + 1)) && n >> (max_p + 1) > order {
        max_p += 1;
    }
    let size = n >> max_p;
    let mut sums: Vec<u64> = (0..1usize << max_p)
        .map(|j| {
            let from = if j == 0 { order } else { j * size };
            u[from..(j + 1) * size].iter().sum()
        })
        .collect();
    let mut best: Option<(u32, Vec<u32>, u64)> = None;
    for p in (0..=max_p).rev() {
        let parts = 1usize << p;
        let sz = n >> p;
        let mut bits = 0;
        let mut ks = Vec::with_capacity(parts);
        for (j, &s) in sums.iter().enumerate().take(parts) {
            let (k, b) = rice(s, sz - if j == 0 { order } else { 0 });
            ks.push(k);
            bits += 5 + b;
        }
        if best.as_ref().is_none_or(|b| bits < b.2) {
            best = Some((p as u32, ks, bits));
        }
        if p > 0 {
            sums = (0..parts >> 1)
                .map(|j| sums[2 * j] + sums[2 * j + 1])
                .collect();
        }
    }
    best.unwrap_or((0, vec![0], 0))
}

/// Chooses and writes one channel's subframe; `bps` is this channel's sample size.
fn subframe(w: &mut Bits, x: &[i64], n: usize, bps: u32, r: &mut [i64], u: &mut [u64]) {
    if x[..n].iter().all(|&v| v == x[0]) {
        w.put(0, 1);
        w.put(0, 6);
        w.put(0, 1);
        w.signed(x[0], bps);
        return;
    }
    let mut order = 0;
    let mut best = u64::MAX;
    for o in 0..=4.min(n - 1) {
        residual(x, n, o, r);
        let t: u64 = r[o..n].iter().map(|v| v.unsigned_abs()).sum();
        if t < best {
            best = t;
            order = o;
        }
    }
    residual(x, n, order, r);
    for i in order..n {
        u[i] = zig(r[i]);
    }
    let (p, ks, bits) = plan(u, n, order);
    if (order as u64) * bps as u64 + 6 + bits >= n as u64 * bps as u64 {
        w.put(0, 1);
        w.put(1, 6);
        w.put(0, 1);
        for &v in &x[..n] {
            w.signed(v, bps);
        }
        return;
    }
    w.put(0, 1);
    w.put(8 + order as u64, 6);
    w.put(0, 1);
    for &v in &x[..order] {
        w.signed(v, bps);
    }
    w.put(1, 2); // RICE2: 5-bit parameters
    w.put(p as u64, 4);
    let parts = 1usize << p;
    let size = n / parts;
    for (j, &k) in ks.iter().enumerate() {
        w.put(k as u64, 5);
        let from = if j == 0 { order } else { j * size };
        for &v in &u[from..(j + 1) * size] {
            let q = v >> k;
            w.unary(q);
            if k > 0 {
                w.put(v & ((1 << k) - 1), k);
            }
        }
    }
}

/// FLAC's UTF-8-style coded number (a frame's number): 7 bits in one byte, then a lead byte
/// with n + 1 high bits set and 6 - n bits of the number, and n bytes of 6 bits.
fn utf8_number(w: &mut Bits, mut v: u64) {
    if v < 0x80 {
        w.put(v, 8);
        return;
    }
    let mut bytes = Vec::new();
    let mut n = 0u32;
    loop {
        bytes.insert(0, 0x80 | (v & 0x3f));
        v >>= 6;
        n += 1;
        if v <= 0x3f >> n {
            break;
        }
    }
    w.put(((0xffu64 << (7 - n)) & 0xff) | v, 8);
    for b in bytes {
        w.put(b, 8);
    }
}

/// Rough cost of a channel, to pick the stereo decorrelation: sum of order-2 residuals.
fn rough_cost(x: &[i64], n: usize) -> u64 {
    (2..n)
        .map(|i| (x[i] - 2 * x[i - 1] + x[i - 2]).unsigned_abs())
        .sum()
}

/// FLAC (flac.js flacEncode) of samples already quantised to `bits`: fixed predictors of
/// orders 0 to 4, the best of the four stereo decorrelations per frame, Rice-coded residuals
/// with a searched partition order.
pub fn flac(left: &[i32], right: &[i32], bits: u32) -> Vec<u8> {
    let total = left.len();
    let mut w = Bits {
        buf: Vec::with_capacity((total * 2).max(1 << 16)),
        acc: 0,
        n: 0,
    };
    w.put(0x664c_6143, 32); // "fLaC"
    w.put(1, 1);
    w.put(0, 7);
    w.put(34, 24);
    w.put(BLOCK as u64, 16);
    w.put(BLOCK as u64, 16);
    w.put(0, 24);
    w.put(0, 24);
    w.put(48_000, 20);
    w.put(1, 3);
    w.put(bits as u64 - 1, 5);
    w.put((total as u64) >> 32, 4);
    w.put(total as u64 & 0xffff_ffff, 32);
    for _ in 0..16 {
        w.put(0, 8);
    }
    let (mut l, mut r, mut m, mut s) = (
        vec![0i64; BLOCK],
        vec![0i64; BLOCK],
        vec![0i64; BLOCK],
        vec![0i64; BLOCK],
    );
    let mut res = vec![0i64; BLOCK];
    let mut u = vec![0u64; BLOCK];
    let mut start = 0;
    let mut f = 0u64;
    while start < total {
        let n = BLOCK.min(total - start);
        for i in 0..n {
            l[i] = left[start + i] as i64;
            r[i] = right[start + i] as i64;
            s[i] = l[i] - r[i];
            m[i] = (l[i] + r[i]) >> 1;
        }
        let (cl, cr, cs, cm) = (
            rough_cost(&l, n),
            rough_cost(&r, n),
            rough_cost(&s, n),
            rough_cost(&m, n),
        );
        // (A stable sort by cost, as the page's: ties keep this order.)
        let options = [(cl + cr, 1u64), (cl + cs, 8), (cs + cr, 9), (cm + cs, 10)];
        let mut best = options[0];
        for o in &options[1..] {
            if o.0 < best.0 {
                best = *o;
            }
        }
        let assign = best.1;
        let (a, abits, b, bbits): (&[i64], u32, &[i64], u32) = match assign {
            1 => (&l, bits, &r, bits),
            8 => (&l, bits, &s, bits + 1),
            9 => (&s, bits + 1, &r, bits),
            _ => (&m, bits, &s, bits + 1),
        };
        w.align();
        let head = w.buf.len();
        w.put(0xfff8, 16);
        w.put(if n == BLOCK { 12 } else { 7 }, 4);
        w.put(10, 4);
        w.put(assign, 4);
        w.put(if bits == 16 { 4 } else { 6 }, 3);
        w.put(0, 1);
        utf8_number(&mut w, f);
        if n != BLOCK {
            w.put(n as u64 - 1, 16);
        }
        let c = crc8(&w.buf[head..]);
        w.put(c as u64, 8);
        subframe(&mut w, a, n, abits, &mut res, &mut u);
        subframe(&mut w, b, n, bbits, &mut res, &mut u);
        w.align();
        let c = crc16(&w.buf[head..]);
        w.put(c as u64, 16);
        start += BLOCK;
        f += 1;
    }
    w.buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_numbers_are_coded_as_utf8_is() {
        for v in [
            0u64, 0x7f, 0x80, 0x17f, 0x7ff, 0x800, 0xffff, 0x10000, 0x1f_ffff, 0x20_0000,
        ] {
            let mut w = Bits {
                buf: Vec::new(),
                acc: 0,
                n: 0,
            };
            utf8_number(&mut w, v);
            let want: Vec<u8> = match v {
                0x1f_ffff => vec![0xf7, 0xbf, 0xbf, 0xbf],
                0x20_0000 => vec![0xf8, 0x88, 0x80, 0x80, 0x80],
                _ => char::from_u32(v as u32).unwrap().to_string().into_bytes(),
            };
            assert_eq!(w.buf, want, "{v:#x}");
        }
    }

    #[test]
    fn integers_round_half_up_and_clamp() {
        let mut d = Dither::new(false);
        assert_eq!(
            quantise(&[0.0, 1.0, -1.0, 0.5], 16, &mut d),
            vec![0, 32767, -32768, 16384]
        );
    }

    #[test]
    fn a_flac_stream_starts_as_flac_does() {
        let x: Vec<i32> = (0..5000)
            .map(|i| ((i as f64 * 0.01).sin() * 3000.0) as i32)
            .collect();
        let b = flac(&x, &x, 16);
        assert_eq!(&b[..4], b"fLaC");
        // Two frames, the second short: its header says so.
        assert!(b.len() < 5000 * 4, "it compresses");
    }

    #[test]
    fn wav_headers_say_their_format() {
        let a = Audio {
            left: vec![0.0; 10],
            right: vec![0.0; 10],
        };
        let w = encode(&a, Format::Wav { bits: 24 }, false).unwrap();
        assert_eq!(w.len(), 44 + 10 * 6);
        assert_eq!(u16::from_le_bytes([w[34], w[35]]), 24);
        assert!(encode(&a, Format::Flac { bits: 32 }, false).is_err());
        let m = encode(&a, Format::Mp3 { kbps: 192 }, false).unwrap();
        assert!(!m.is_empty());
    }
}
