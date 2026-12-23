//! WebM and Matroska audio: the first audio track's frames, decoded (Opus, Vorbis, AAC, PCM).
//!
//! Our own EBML reader, from the Matroska specification (RFC 9559) and the WebM container
//! guidelines. A browser's MediaRecorder writes the Segment and each Cluster with an unknown
//! size (it streams), so the reader doesn't nest: it walks the elements in order, entering the
//! few master elements it needs (Segment, Tracks, TrackEntry, Audio, Cluster, BlockGroup) and
//! skipping the rest by their size. An element of unknown size simply runs on until the next
//! one starts, which is what the specification says it means.

use super::codecs;
use super::from_interleaved;
use crate::media::Audio;

const SEGMENT: u32 = 0x1853_8067;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_TYPE: u32 = 0x83;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const CODEC_DELAY: u32 = 0x56AA;
const AUDIO: u32 = 0xE1;
const SAMPLING_FREQUENCY: u32 = 0xB5;
const CHANNELS: u32 = 0x9F;
const BIT_DEPTH: u32 = 0x6264;
const CLUSTER: u32 = 0x1F43_B675;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const DISCARD_PADDING: u32 = 0x75A2;
const EBML: u32 = 0x1A45_DFA3;

/// One track as its TrackEntry describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub number: u64,
    /// 2 is audio.
    pub kind: u64,
    pub codec: String,
    pub private: Vec<u8>,
    /// Nanoseconds the decoder's output runs ahead of the audio (Opus's pre-skip).
    pub codec_delay: u64,
    pub rate: f64,
    pub channels: u64,
    pub bit_depth: u64,
}

/// What a file holds: its tracks, and each block's frames for its track, in order.
#[derive(Debug, Default)]
pub struct Demuxed<'a> {
    pub tracks: Vec<Track>,
    /// (track, frame) for every frame of every block.
    pub frames: Vec<(u64, &'a [u8])>,
    /// Nanoseconds of padding to drop from the end (the last block's DiscardPadding).
    pub discard_ns: i64,
}

/// An EBML variable-length integer at `b[at..]`: (value with the marker bit removed, its
/// length, whether every value bit is one: an unknown size).
fn vint(b: &[u8], at: usize) -> Option<(u64, usize, bool)> {
    let first = *b.get(at)?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    let mut v = (first as u64) & (0xff >> len);
    for i in 1..len {
        v = (v << 8) | *b.get(at + i)? as u64;
    }
    let all_ones = v == (1u64 << (7 * len)) - 1;
    Some((v, len, all_ones))
}

/// An element ID (the marker bits kept, as IDs are written).
fn id(b: &[u8], at: usize) -> Option<(u32, usize)> {
    let first = *b.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 4 {
        return None;
    }
    let mut v = first as u32;
    for i in 1..len {
        v = (v << 8) | *b.get(at + i)? as u32;
    }
    Some((v, len))
}

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0, |v, x| (v << 8) | *x as u64)
}

fn sint(b: &[u8]) -> i64 {
    if b.is_empty() {
        return 0;
    }
    let n = b.len().min(8);
    let v = uint(&b[..n]);
    let shift = 64 - 8 * n as u32;
    ((v << shift) as i64) >> shift
}

fn float(b: &[u8]) -> f64 {
    match b.len() {
        4 => f32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64,
        8 => f64::from_be_bytes(b.try_into().unwrap_or([0; 8])),
        _ => 0.0,
    }
}

/// The frames of one Block or SimpleBlock body (lacing undone): its track and the frames.
fn block_frames(b: &[u8]) -> Option<(u64, Vec<&[u8]>)> {
    let (track, n, _) = vint(b, 0)?;
    let flags = *b.get(n + 2)?;
    let mut at = n + 3;
    let lacing = (flags >> 1) & 3;
    if lacing == 0 {
        return Some((track, vec![b.get(at..)?]));
    }
    let count = *b.get(at)? as usize + 1;
    at += 1;
    let mut sizes = Vec::with_capacity(count);
    match lacing {
        // Xiph: each size as a run of 255s and a last byte.
        1 => {
            for _ in 0..count - 1 {
                let mut s = 0usize;
                loop {
                    let x = *b.get(at)?;
                    at += 1;
                    s += x as usize;
                    if x != 255 {
                        break;
                    }
                }
                sizes.push(s);
            }
        }
        // EBML: the first size, then signed differences.
        3 => {
            let (first, l, _) = vint(b, at)?;
            at += l;
            sizes.push(first as usize);
            for _ in 1..count - 1 {
                let (v, l, _) = vint(b, at)?;
                at += l;
                let bias = (1i64 << (7 * l - 1)) - 1;
                let prev = *sizes.last()? as i64;
                sizes.push((prev + v as i64 - bias).max(0) as usize);
            }
        }
        // Fixed: all the same size.
        _ => {
            let each = b.len().checked_sub(at)? / count;
            sizes.extend(std::iter::repeat_n(each, count - 1));
        }
    }
    let used: usize = sizes.iter().sum();
    sizes.push(b.len().checked_sub(at + used)?);
    let mut frames = Vec::with_capacity(count);
    for s in sizes {
        frames.push(b.get(at..at + s)?);
        at += s;
    }
    Some((track, frames))
}

/// Reads a WebM or Matroska file's tracks and frames.
pub fn demux(b: &[u8]) -> Result<Demuxed<'_>, String> {
    let mut out = Demuxed::default();
    let mut at = 0usize;
    let mut saw_ebml = false;
    let mut seen_block = false;
    while at < b.len() {
        let Some((eid, il)) = id(b, at) else { break };
        let Some((size, sl, unknown)) = vint(b, at + il) else {
            break;
        };
        let body = at + il + sl;
        match eid {
            SEGMENT | TRACKS | AUDIO | CLUSTER | BLOCK_GROUP => {
                at = body;
                continue;
            }
            TRACK_ENTRY => {
                out.tracks.push(Track::default());
                at = body;
                continue;
            }
            _ => {}
        }
        if unknown {
            // Only master elements may have an unknown size, and those it needs are entered.
            break;
        }
        let end = body.saturating_add(size as usize);
        // The last element of a file cut short (a recording stopped mid-write): what's there.
        let v = &b[body.min(b.len())..end.min(b.len())];
        let t = out.tracks.last_mut();
        match (eid, t) {
            (EBML, _) => saw_ebml = true,
            (TRACK_NUMBER, Some(t)) => t.number = uint(v),
            (TRACK_TYPE, Some(t)) => t.kind = uint(v),
            (CODEC_ID, Some(t)) => {
                t.codec = String::from_utf8_lossy(v)
                    .trim_end_matches('\0')
                    .to_string()
            }
            (CODEC_PRIVATE, Some(t)) => t.private = v.to_vec(),
            (CODEC_DELAY, Some(t)) => t.codec_delay = uint(v),
            (SAMPLING_FREQUENCY, Some(t)) => t.rate = float(v),
            (CHANNELS, Some(t)) => t.channels = uint(v),
            (BIT_DEPTH, Some(t)) => t.bit_depth = uint(v),
            (SIMPLE_BLOCK | BLOCK, _) => {
                if let Some((track, frames)) = block_frames(v) {
                    out.frames.extend(frames.into_iter().map(|f| (track, f)));
                    seen_block = true;
                    out.discard_ns = 0;
                }
            }
            (DISCARD_PADDING, _) if seen_block => out.discard_ns = sint(v),
            _ => {}
        }
        at = end;
    }
    if !saw_ebml {
        return Err("no EBML header".into());
    }
    Ok(out)
}

/// The three Vorbis headers out of Matroska's CodecPrivate (Xiph-laced).
fn vorbis_headers(p: &[u8]) -> Option<[&[u8]; 3]> {
    if *p.first()? != 2 {
        return None;
    }
    let mut at = 1;
    let mut sizes = [0usize; 2];
    for s in &mut sizes {
        loop {
            let x = *p.get(at)?;
            at += 1;
            *s += x as usize;
            if x != 255 {
                break;
            }
        }
    }
    let a = p.get(at..at + sizes[0])?;
    let b = p.get(at + sizes[0]..at + sizes[0] + sizes[1])?;
    let c = p.get(at + sizes[0] + sizes[1]..)?;
    Some([a, b, c])
}

/// A WebM or Matroska file's first audio track at 48 kHz.
pub fn decode(b: &[u8]) -> Result<Audio, String> {
    let d = demux(b)?;
    let t = d
        .tracks
        .iter()
        .find(|t| t.kind == 2 || t.codec.starts_with("A_"))
        .ok_or("no audio track")?;
    let frames = d
        .frames
        .iter()
        .filter(|(n, _)| *n == t.number)
        .map(|(_, f)| *f);
    let pad = |rate: f64| (d.discard_ns.max(0) as f64 * rate / 1e9).round() as usize;
    match t.codec.as_str() {
        "A_OPUS" => {
            let head = codecs::OpusHead::parse(&t.private);
            let channels = head.map_or(t.channels.max(1) as usize, |h| h.channels);
            let skip = match head {
                Some(h) => h.pre_skip,
                None => (t.codec_delay as f64 * super::RATE as f64 / 1e9).round() as usize,
            };
            let mut x =
                codecs::opus_packets(frames, channels, head.map_or(0, |h| h.gain_q8), skip, None)?;
            let drop = pad(super::RATE as f64) * channels;
            x.truncate(x.len().saturating_sub(drop));
            from_interleaved(&x, channels, super::RATE)
        }
        "A_VORBIS" => {
            let h = vorbis_headers(&t.private).ok_or("no Vorbis headers")?;
            let (mut x, channels, rate) = codecs::vorbis_packets(h, frames)?;
            let drop = pad(rate as f64) * channels;
            x.truncate(x.len().saturating_sub(drop));
            from_interleaved(&x, channels, rate)
        }
        c if c.starts_with("A_AAC") => {
            let config = if t.private.is_empty() {
                rusty_aac::encode::audio_specific_config_bytes(
                    t.rate as u32,
                    t.channels.max(1) as u16,
                )
            } else {
                t.private.clone()
            };
            let (x, channels, rate) = codecs::aac_packets(&config, frames)?;
            from_interleaved(&x, channels, rate)
        }
        "A_PCM/INT/LIT" | "A_PCM/INT/BIG" | "A_PCM/FLOAT/IEEE" => {
            let channels = t.channels.max(1) as usize;
            let depth = t.bit_depth as usize;
            let w = depth.div_ceil(8);
            if !matches!(
                (t.codec.as_str(), depth),
                ("A_PCM/FLOAT/IEEE", 32 | 64) | (_, 8 | 16 | 24 | 32)
            ) {
                return Err(format!("{depth}-bit {} isn't read", t.codec));
            }
            let big = t.codec == "A_PCM/INT/BIG";
            let float = t.codec == "A_PCM/FLOAT/IEEE";
            let mut x = Vec::new();
            for f in frames {
                for s in f.chunks_exact(w) {
                    x.push(pcm_sample(s, big, float));
                }
            }
            from_interleaved(&x, channels, t.rate.round() as u32)
        }
        other => Err(format!(
            "the {other} codec isn't read (Opus, Vorbis, AAC and PCM are)"
        )),
    }
}

fn pcm_sample(s: &[u8], big: bool, float: bool) -> f32 {
    let mut le = s.to_vec();
    if big {
        le.reverse();
    }
    match (float, le.len()) {
        (true, 4) => f32::from_le_bytes([le[0], le[1], le[2], le[3]]),
        (true, _) => f64::from_le_bytes(le[..8].try_into().unwrap_or([0; 8])) as f32,
        (false, 1) => (le[0] as f32 - 128.0) / 128.0,
        (false, n) => {
            let mut v: i64 = 0;
            for &x in le.iter().rev() {
                v = (v << 8) | x as i64;
            }
            let shift = 64 - 8 * n;
            ((v << shift) >> shift) as f32 / (1u64 << (8 * n - 1)) as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vints_read_and_unknown_sizes_are_told() {
        assert_eq!(vint(&[0x81], 0), Some((1, 1, false)));
        assert_eq!(vint(&[0x40, 0x02], 0), Some((2, 2, false)));
        assert_eq!(vint(&[0xff], 0), Some((127, 1, true)));
        assert_eq!(
            vint(&[0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff], 0).map(|v| v.2),
            Some(true)
        );
        assert_eq!(id(&[0x1a, 0x45, 0xdf, 0xa3], 0), Some((EBML, 4)));
        assert_eq!(sint(&[0xff, 0x38]), -200);
    }

    #[test]
    fn laced_blocks_come_apart() {
        // Track 1, timecode 0, Xiph lacing, three frames of 2, 3 and 1 bytes.
        let b = [0x81, 0, 0, 0b0000_0010, 2, 2, 3, 1, 1, 2, 2, 2, 3];
        let (t, f) = block_frames(&b).unwrap();
        assert_eq!(t, 1);
        assert_eq!(f, vec![&[1u8, 1][..], &[2, 2, 2], &[3]]);
        // Fixed lacing: two frames of 2.
        let b = [0x81, 0, 0, 0b0000_0100, 1, 7, 7, 8, 8];
        assert_eq!(block_frames(&b).unwrap().1, vec![&[7u8, 7][..], &[8, 8]]);
        // EBML lacing: 3 frames, sizes 2, then +1 (3), the last what's left (1).
        let b = [0x81, 0, 0, 0b0000_0110, 2, 0x82, 0xc0, 5, 5, 6, 6, 6, 9];
        assert_eq!(
            block_frames(&b).unwrap().1,
            vec![&[5u8, 5][..], &[6, 6, 6], &[9]]
        );
    }

    #[test]
    fn pcm_samples_read() {
        assert_eq!(pcm_sample(&[0x00, 0x40], false, false), 0.5);
        assert_eq!(pcm_sample(&[0x40, 0x00], true, false), 0.5);
        assert_eq!(pcm_sample(&0.25f32.to_le_bytes(), false, true), 0.25);
    }
}
