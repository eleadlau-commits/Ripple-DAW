//! A recording's waveform overview: min and max per block of frames, per channel, at several
//! resolutions (each level's blocks four times the last's), so a clip draws at any zoom by
//! reading a few blocks per pixel column.
//!
//! Built incrementally ([`PeaksBuilder`]: frames fed in slices, so a worker thread, or the
//! browser's frame budget, can make it a piece at a time), read from WAV ([`WavReader`]: the
//! project's 48 kHz 32-bit float, and the PCM and float files people bring), and saved as bytes
//! ([`Peaks::to_bytes`], [`Peaks::from_bytes`]) next to the project on the desktop or wherever
//! the browser keeps them. Pure Rust: the same code runs in the wasm32 build.

use std::io::{Read, Seek, SeekFrom};

/// Frames per block at the finest level (1500 blocks a second at 48 kHz).
pub const BASE_BLOCK: u32 = 32;
/// Each level's blocks hold this many of the level below's.
pub const LEVEL_STEP: u32 = 4;
/// At most this many levels (the coarsest: 32 · 4⁶ = 131072 frames a block, ~2.7 s).
pub const MAX_LEVELS: usize = 7;
/// Stored levels as i16: this many steps per 1.0 (so ±2.0 fits: float recordings past full
/// scale still draw their shape).
const SCALE: f32 = 16383.0;

/// The bytes' first four.
const MAGIC: &[u8; 4] = b"RPKS";
const FORMAT: u32 = 1;

/// What a cached overview was made from: the source's length and a hash of its first and last
/// 64 KB. A file changed in place no longer matches, and its overview is made again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourceKey {
    pub len: u64,
    pub hash: u64,
}

const KEY_SPAN: usize = 64 * 1024;

fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}
const FNV0: u64 = 0xcbf2_9ce4_8422_2325;

impl SourceKey {
    /// The key of a file's bytes held in memory.
    pub fn of_bytes(b: &[u8]) -> SourceKey {
        let head = &b[..b.len().min(KEY_SPAN)];
        let tail = &b[b.len().saturating_sub(KEY_SPAN)..];
        SourceKey {
            len: b.len() as u64,
            hash: fnv(fnv(FNV0, head), tail),
        }
    }

    /// The key of a file, reading only its two ends.
    pub fn of_reader<R: Read + Seek>(r: &mut R) -> std::io::Result<SourceKey> {
        let len = r.seek(SeekFrom::End(0))?;
        let mut buf = vec![0u8; (len as usize).min(KEY_SPAN)];
        r.seek(SeekFrom::Start(0))?;
        r.read_exact(&mut buf)?;
        let h = fnv(FNV0, &buf);
        r.seek(SeekFrom::Start(len.saturating_sub(buf.len() as u64)))?;
        r.read_exact(&mut buf)?;
        r.seek(SeekFrom::Start(0))?;
        Ok(SourceKey {
            len,
            hash: fnv(h, &buf),
        })
    }
}

/// One resolution: `block` frames a block; per block and channel a (min, max) pair.
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub block: u32,
    /// Block `i`, channel `c`: `data[i * channels + c]`.
    data: Vec<[i16; 2]>,
}

impl Level {
    pub fn blocks(&self, channels: usize) -> usize {
        self.data.len() / channels.max(1)
    }
}

/// A recording's overview (see the module's words).
#[derive(Clone, Debug, PartialEq)]
pub struct Peaks {
    /// 1 or 2 (more are folded into two: odd channels left, even right).
    pub channels: usize,
    /// Frames a second of the source.
    pub rate: u32,
    /// The source's length in frames.
    pub frames: u64,
    /// What it was made from (for the disk cache).
    pub key: SourceKey,
    /// Finest first.
    levels: Vec<Level>,
}

#[inline]
fn q(v: f32) -> i16 {
    (v * SCALE).round().clamp(-32767.0, 32767.0) as i16
}

impl Peaks {
    /// Seconds long.
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / self.rate.max(1) as f64
    }

    pub fn levels(&self) -> &[Level] {
        &self.levels
    }

    /// Bytes held (for a cache's budget).
    pub fn memory(&self) -> usize {
        self.levels.iter().map(|l| l.data.len() * 4).sum()
    }

    /// The level to read for spans of `frames_per_px` frames: the coarsest whose blocks are no
    /// longer than that (so each pixel reads at least one block).
    pub fn level_for(&self, frames_per_px: f64) -> usize {
        level_for(&self.levels, frames_per_px)
    }

    /// The lowest and highest sample of channel `ch` over frames `a..b` (a pixel column),
    /// read at level `lv`. A span inside one block reads that block. Past the end: (0, 0).
    #[inline]
    pub fn span(&self, lv: usize, ch: usize, a: f64, b: f64) -> (f32, f32) {
        let l = &self.levels[lv];
        let n = l.data.len() / self.channels;
        if n == 0 || b <= 0.0 || a >= self.frames as f64 {
            return (0.0, 0.0);
        }
        let blk = l.block as f64;
        let i0 = ((a.max(0.0) / blk) as usize).min(n - 1);
        let i1 = ((b / blk).ceil() as usize).clamp(i0 + 1, n);
        let ch = ch.min(self.channels - 1);
        let (mut lo, mut hi) = (i16::MAX, i16::MIN);
        for i in i0..i1 {
            let [mn, mx] = l.data[i * self.channels + ch];
            lo = lo.min(mn);
            hi = hi.max(mx);
        }
        (lo as f32 / SCALE, hi as f32 / SCALE)
    }

    /// The overview as bytes (little-endian; see [`Peaks::from_bytes`]).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(40 + self.memory() + self.levels.len() * 8);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT.to_le_bytes());
        out.extend_from_slice(&(self.channels as u32).to_le_bytes());
        out.extend_from_slice(&self.rate.to_le_bytes());
        out.extend_from_slice(&self.frames.to_le_bytes());
        out.extend_from_slice(&self.key.len.to_le_bytes());
        out.extend_from_slice(&self.key.hash.to_le_bytes());
        out.extend_from_slice(&(self.levels.len() as u32).to_le_bytes());
        for l in &self.levels {
            out.extend_from_slice(&l.block.to_le_bytes());
            out.extend_from_slice(&(l.data.len() as u32).to_le_bytes());
            for [a, b] in &l.data {
                out.extend_from_slice(&a.to_le_bytes());
                out.extend_from_slice(&b.to_le_bytes());
            }
        }
        out
    }

    /// An overview from [`Peaks::to_bytes`]'s bytes; None if they aren't one (or another
    /// format's).
    pub fn from_bytes(b: &[u8]) -> Option<Peaks> {
        let mut r = Bytes(b);
        if r.take(4)? != MAGIC || r.u32()? != FORMAT {
            return None;
        }
        let channels = r.u32()? as usize;
        let rate = r.u32()?;
        let frames = r.u64()?;
        let key = SourceKey {
            len: r.u64()?,
            hash: r.u64()?,
        };
        let n = r.u32()? as usize;
        if !(1..=2).contains(&channels) || n > MAX_LEVELS {
            return None;
        }
        let mut levels = Vec::with_capacity(n);
        for _ in 0..n {
            let block = r.u32()?;
            let len = r.u32()? as usize;
            if block == 0 || !len.is_multiple_of(channels) {
                return None;
            }
            let raw = r.take(len.checked_mul(4)?)?;
            let data = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| {
                    [
                        i16::from_le_bytes([c[0], c[1]]),
                        i16::from_le_bytes([c[2], c[3]]),
                    ]
                })
                .collect();
            levels.push(Level { block, data });
        }
        if !r.0.is_empty() || levels.is_empty() {
            return None;
        }
        Some(Peaks {
            channels,
            rate,
            frames,
            key,
            levels,
        })
    }

    /// An overview of planar channels held in memory (the browser's decoded audio, tests).
    pub fn of_planar(rate: u32, chans: &[&[f32]], key: SourceKey) -> Peaks {
        let mut b = PeaksBuilder::new(chans.len().max(1), rate);
        let n = chans.iter().map(|c| c.len()).min().unwrap_or(0);
        let mut frame = vec![0f32; chans.len().max(1)];
        let mut inter = Vec::with_capacity(4096 * frame.len());
        for start in (0..n).step_by(4096) {
            inter.clear();
            for i in start..(start + 4096).min(n) {
                for (c, ch) in chans.iter().enumerate() {
                    frame[c] = ch[i];
                }
                inter.extend_from_slice(&frame);
            }
            b.push(&inter);
        }
        b.finish(key)
    }
}

/// See [`Peaks::level_for`].
pub fn level_for(levels: &[Level], frames_per_px: f64) -> usize {
    let mut best = 0;
    for (i, l) in levels.iter().enumerate() {
        if l.block as f64 <= frames_per_px {
            best = i;
        }
    }
    best
}

struct Bytes<'a>(&'a [u8]);
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

/// Makes an overview from interleaved frames fed in any slices ([`PeaksBuilder::push`]).
pub struct PeaksBuilder {
    in_channels: usize,
    channels: usize,
    rate: u32,
    frames: u64,
    /// The block being filled (per output channel: min, max) and how many frames it has.
    cur: [[f32; 2]; 2],
    fill: u32,
    base: Vec<[i16; 2]>,
}

impl PeaksBuilder {
    pub fn new(in_channels: usize, rate: u32) -> PeaksBuilder {
        let in_channels = in_channels.max(1);
        PeaksBuilder {
            in_channels,
            channels: in_channels.min(2),
            rate,
            frames: 0,
            cur: [[f32::MAX, f32::MIN]; 2],
            fill: 0,
            base: Vec::new(),
        }
    }

    /// Frames so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Interleaved frames (`in_channels` samples each; a last partial frame is dropped).
    pub fn push(&mut self, inter: &[f32]) {
        let ic = self.in_channels;
        for f in inter.chunks_exact(ic) {
            for (c, &v) in f.iter().enumerate() {
                let o = if self.channels == 1 { 0 } else { c & 1 };
                let v = if v.is_finite() { v } else { 0.0 };
                let m = &mut self.cur[o];
                m[0] = m[0].min(v);
                m[1] = m[1].max(v);
            }
            self.fill += 1;
            if self.fill == BASE_BLOCK {
                self.flush();
            }
        }
        self.frames += (inter.len() / ic) as u64;
    }

    fn flush(&mut self) {
        for c in 0..self.channels {
            let [mn, mx] = self.cur[c];
            self.base.push([q(mn), q(mx)]);
        }
        self.cur = [[f32::MAX, f32::MIN]; 2];
        self.fill = 0;
    }

    /// The overview, its coarser levels made from the finest.
    pub fn finish(mut self, key: SourceKey) -> Peaks {
        if self.fill > 0 {
            self.flush();
        }
        let ch = self.channels;
        let mut levels = vec![Level {
            block: BASE_BLOCK,
            data: std::mem::take(&mut self.base),
        }];
        while levels.len() < MAX_LEVELS {
            let prev = levels.last().expect("one level");
            let n = prev.data.len() / ch;
            if n <= 1 {
                break;
            }
            let m = n.div_ceil(LEVEL_STEP as usize);
            let mut data = Vec::with_capacity(m * ch);
            for i in 0..m {
                for c in 0..ch {
                    let (mut lo, mut hi) = (i16::MAX, i16::MIN);
                    for j in i * LEVEL_STEP as usize..((i + 1) * LEVEL_STEP as usize).min(n) {
                        let [a, b] = prev.data[j * ch + c];
                        lo = lo.min(a);
                        hi = hi.max(b);
                    }
                    data.push([lo, hi]);
                }
            }
            levels.push(Level {
                block: prev.block * LEVEL_STEP,
                data,
            });
        }
        Peaks {
            channels: ch,
            rate: self.rate,
            frames: self.frames,
            key,
            levels,
        }
    }
}

/// A WAV file read in slices: PCM (16, 24, 32-bit) and float (32, 64-bit), plain or
/// WAVE_FORMAT_EXTENSIBLE. Project audio is 48 kHz 32-bit float; anything else reads too.
pub struct WavReader<R> {
    r: R,
    pub channels: usize,
    pub rate: u32,
    bits: u16,
    float: bool,
    /// Data bytes left.
    left: u64,
    buf: Vec<u8>,
}

fn bad(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_string())
}

impl<R: Read> WavReader<R> {
    /// Reads the header up to the samples.
    pub fn new(mut r: R) -> std::io::Result<WavReader<R>> {
        let mut h = [0u8; 12];
        r.read_exact(&mut h)?;
        if &h[0..4] != b"RIFF" || &h[8..12] != b"WAVE" {
            return Err(bad("not a WAV file"));
        }
        let mut fmt: Option<(u16, usize, u32, u16)> = None;
        loop {
            let mut ch = [0u8; 8];
            r.read_exact(&mut ch)?;
            let size = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
            match &ch[0..4] {
                b"fmt " => {
                    let mut f = vec![0u8; size as usize];
                    r.read_exact(&mut f)?;
                    if size & 1 == 1 {
                        r.read_exact(&mut [0u8; 1])?;
                    }
                    if f.len() < 16 {
                        return Err(bad("short fmt chunk"));
                    }
                    let mut tag = u16::from_le_bytes([f[0], f[1]]);
                    let channels = u16::from_le_bytes([f[2], f[3]]) as usize;
                    let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
                    let bits = u16::from_le_bytes([f[14], f[15]]);
                    if tag == 0xFFFE && f.len() >= 26 {
                        tag = u16::from_le_bytes([f[24], f[25]]);
                    }
                    fmt = Some((tag, channels, rate, bits));
                }
                b"data" => {
                    let (tag, channels, rate, bits) = fmt.ok_or_else(|| bad("data before fmt"))?;
                    let float = match (tag, bits) {
                        (1, 16 | 24 | 32) => false,
                        (3, 32 | 64) => true,
                        _ => return Err(bad("an unsupported WAV sample format")),
                    };
                    if channels == 0 || rate == 0 {
                        return Err(bad("a WAV with no channels"));
                    }
                    return Ok(WavReader {
                        r,
                        channels,
                        rate,
                        bits,
                        float,
                        // A streamed WAV's size may be 0 or all ones: read to the end then.
                        left: if size == 0 || size == u32::MAX as u64 {
                            u64::MAX
                        } else {
                            size
                        },
                        buf: Vec::new(),
                    });
                }
                _ => {
                    let skip = size + (size & 1);
                    std::io::copy(&mut (&mut r).take(skip), &mut std::io::sink())?;
                }
            }
        }
    }

    fn frame_bytes(&self) -> usize {
        self.channels * (self.bits as usize / 8)
    }

    /// Up to `frames` frames, interleaved, into `out` (cleared first). Returns how many; 0 at
    /// the end.
    pub fn read(&mut self, frames: usize, out: &mut Vec<f32>) -> std::io::Result<usize> {
        out.clear();
        let fb = self.frame_bytes();
        let want = (frames * fb).min(self.left.min(usize::MAX as u64) as usize);
        self.buf.resize(want, 0);
        let mut got = 0;
        while got < want {
            let n = self.r.read(&mut self.buf[got..])?;
            if n == 0 {
                break;
            }
            got += n;
        }
        got -= got % fb;
        self.left = self.left.saturating_sub(got as u64);
        let b = &self.buf[..got];
        out.reserve(got / (self.bits as usize / 8));
        match (self.float, self.bits) {
            (true, 32) => out.extend(
                b.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])),
            ),
            (true, _) => out.extend(b.as_chunks::<8>().0.iter().map(|c| {
                f64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]) as f32
            })),
            (false, 16) => out.extend(
                b.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0),
            ),
            (false, 24) => out.extend(
                b.as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0),
            ),
            (false, _) => out.extend(
                b.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2_147_483_648.0),
            ),
        }
        Ok(got / fb)
    }
}

/// A WAV read into an overview a slice at a time ([`PeaksJob::step`]): a worker thread runs
/// it to the end, the browser a budget of frames per frame.
pub struct PeaksJob<R> {
    wav: WavReader<R>,
    builder: PeaksBuilder,
    key: SourceKey,
    buf: Vec<f32>,
}

impl<R: Read> PeaksJob<R> {
    pub fn new(r: R, key: SourceKey) -> std::io::Result<PeaksJob<R>> {
        let wav = WavReader::new(r)?;
        let builder = PeaksBuilder::new(wav.channels, wav.rate);
        Ok(PeaksJob {
            wav,
            builder,
            key,
            buf: Vec::new(),
        })
    }

    /// Reads up to `frames` more; the overview once the file is read.
    pub fn step(&mut self, frames: usize) -> std::io::Result<bool> {
        let mut done = 0;
        while done < frames {
            let n = self.wav.read((frames - done).min(65536), &mut self.buf)?;
            if n == 0 {
                return Ok(true);
            }
            self.builder.push(&self.buf);
            done += n;
        }
        Ok(false)
    }

    pub fn finish(self) -> Peaks {
        self.builder.finish(self.key)
    }
}

/// A WAV file's bytes (48 kHz 32-bit float, the project's own) for tests and demos.
pub fn wav_f32(rate: u32, chans: &[&[f32]]) -> Vec<u8> {
    let c = chans.len().max(1);
    let n = chans.iter().map(|x| x.len()).min().unwrap_or(0);
    let data = (n * c * 4) as u32;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&(c as u16).to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * c as u32 * 4).to_le_bytes());
    b.extend_from_slice(&(c as u16 * 4).to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for i in 0..n {
        for ch in chans {
            b.extend_from_slice(&ch[i].to_le_bytes());
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(n: usize, f: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (i as f32 * f * std::f32::consts::TAU / 48000.0).sin())
            .collect()
    }

    #[test]
    fn levels_hold_min_and_max_at_each_resolution() {
        let l = sine(48000, 50.0, 0.5);
        let r: Vec<f32> = l.iter().map(|x| -x * 0.5).collect();
        let p = Peaks::of_planar(48000, &[&l, &r], SourceKey::default());
        assert_eq!(p.channels, 2);
        assert_eq!(p.frames, 48000);
        assert_eq!(p.levels()[0].blocks(2), 48000 / 32);
        assert!(p.levels().len() >= 5);
        for (i, lv) in p.levels().iter().enumerate() {
            assert_eq!(lv.block, BASE_BLOCK * LEVEL_STEP.pow(i as u32));
            let (lo, hi) = p.span(i, 0, 0.0, 48000.0);
            assert!(
                (hi - 0.5).abs() < 1e-3 && (lo + 0.5).abs() < 1e-3,
                "{lo} {hi}"
            );
            let (lo, hi) = p.span(i, 1, 0.0, 48000.0);
            assert!((hi - 0.25).abs() < 1e-3 && (lo + 0.25).abs() < 1e-3);
        }
        // A short span inside one block reads that block; past the end, silence.
        let (lo, hi) = p.span(0, 0, 100.0, 100.5);
        assert!(lo <= hi);
        assert_eq!(p.span(0, 0, 48000.0, 49000.0), (0.0, 0.0));
    }

    #[test]
    fn picks_the_coarsest_level_that_still_fills_a_pixel() {
        let l = vec![0.0f32; 48000 * 10];
        let p = Peaks::of_planar(48000, &[&l], SourceKey::default());
        assert_eq!(p.level_for(1.0), 0);
        assert_eq!(p.level_for(32.0), 0);
        assert_eq!(p.level_for(127.0), 0);
        assert_eq!(p.level_for(128.0), 1);
        assert_eq!(p.level_for(5000.0), 3);
        assert_eq!(p.level_for(1e9), p.levels().len() - 1);
    }

    #[test]
    fn round_trips_through_bytes_and_refuses_others() {
        let l = sine(10_000, 440.0, 0.9);
        let key = SourceKey { len: 7, hash: 9 };
        let p = Peaks::of_planar(48000, &[&l], key);
        let b = p.to_bytes();
        assert_eq!(Peaks::from_bytes(&b), Some(p));
        assert!(Peaks::from_bytes(&b[..b.len() - 1]).is_none());
        assert!(Peaks::from_bytes(b"RPKS\x02\0\0\0").is_none());
        assert!(Peaks::from_bytes(b"nope").is_none());
    }

    #[test]
    fn reads_wav_float_and_pcm() {
        let l = sine(3000, 1000.0, 0.75);
        let r = sine(3000, 1000.0, -0.25);
        let bytes = wav_f32(48000, &[&l, &r]);
        let key = SourceKey::of_bytes(&bytes);
        let mut job = PeaksJob::new(std::io::Cursor::new(&bytes), key).unwrap();
        let mut steps = 0;
        while !job.step(1000).unwrap() {
            steps += 1;
        }
        assert_eq!(steps, 3);
        let p = job.finish();
        assert_eq!(p, Peaks::of_planar(48000, &[&l, &r], key));
        assert_eq!(
            SourceKey::of_reader(&mut std::io::Cursor::new(&bytes)).unwrap(),
            key
        );
        // 16-bit PCM, mono, with a chunk before the samples.
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        for v in [1u16, 1] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&44100u32.to_le_bytes());
        b.extend_from_slice(&88200u32.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"LIST\x03\0\0\0abc\0data\x04\0\0\0");
        b.extend_from_slice(&16384i16.to_le_bytes());
        b.extend_from_slice(&(-32768i16).to_le_bytes());
        let mut w = WavReader::new(std::io::Cursor::new(&b)).unwrap();
        assert_eq!((w.channels, w.rate), (1, 44100));
        let mut out = Vec::new();
        assert_eq!(w.read(10, &mut out).unwrap(), 2);
        assert_eq!(out, vec![0.5, -1.0]);
        assert_eq!(w.read(10, &mut out).unwrap(), 0);
        assert!(WavReader::new(std::io::Cursor::new(b"RIFF\0\0\0\0AVI ")).is_err());
    }

    #[test]
    fn folds_many_channels_into_two() {
        let a = vec![0.1f32; 64];
        let b = vec![-0.2f32; 64];
        let c = vec![0.3f32; 64];
        let p = Peaks::of_planar(48000, &[&a, &b, &c], SourceKey::default());
        assert_eq!(p.channels, 2);
        let (_, hi) = p.span(0, 0, 0.0, 64.0);
        assert!((hi - 0.3).abs() < 1e-3);
        let (lo, _) = p.span(0, 1, 0.0, 64.0);
        assert!((lo + 0.2).abs() < 1e-3);
    }
}
