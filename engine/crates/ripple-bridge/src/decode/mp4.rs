//! MP4, M4A and QuickTime audio (ISO/IEC 14496-12 boxes): the first sound track's samples,
//! decoded (AAC with rusty_aac, Opus with opus-pure, MP3 with nanomp3).
//!
//! Our own box reader. It reads a plain file (the sample table: `stsz`, `stsc`, `stco`/`co64`)
//! and a fragmented one (`moof`/`traf`/`tfhd`/`trun`, as Safari's MediaRecorder writes), and
//! takes the encoder's delay and padding off with the edit list (`elst`) where there is one.

use super::codecs;
use super::from_interleaved;
use crate::media::Audio;

fn be16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn be32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn be64(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

/// The boxes in `b[from..to]`: (type, the box's start, its body's start, its end).
fn boxes(b: &[u8], from: usize, to: usize) -> Vec<([u8; 4], usize, usize, usize)> {
    let to = to.min(b.len());
    let mut out = Vec::new();
    let mut at = from;
    while at + 8 <= to {
        let Some(size) = be32(b, at) else { break };
        let kind: [u8; 4] = b[at + 4..at + 8].try_into().unwrap_or([0; 4]);
        let (body, end) = match size {
            0 => (at + 8, to),
            1 => match be64(b, at + 8) {
                Some(s) if s >= 16 => (at + 16, at.saturating_add(s as usize)),
                _ => break,
            },
            s if s >= 8 => (at + 8, at + s as usize),
            _ => break,
        };
        // A box cut short (a recording stopped mid-write): what's there.
        let end = end.min(to);
        out.push((kind, at, body, end));
        at = end;
    }
    out
}

/// The first `kind` box in `b[from..to]`: its body's start and its end.
fn child(b: &[u8], from: usize, to: usize, kind: &[u8; 4]) -> Option<(usize, usize)> {
    boxes(b, from, to)
        .into_iter()
        .find(|x| &x.0 == kind)
        .map(|x| (x.2, x.3))
}

/// Whether a file that starts with a `free` box goes on as an MP4.
pub fn looks_like(b: &[u8]) -> bool {
    boxes(b, 0, b.len())
        .iter()
        .any(|x| matches!(&x.0, b"ftyp" | b"moov" | b"mdat" | b"moof"))
}

/// What a sound track's sample entry says.
#[derive(Clone, Debug, PartialEq)]
pub enum Codec {
    /// AAC with its AudioSpecificConfig.
    Aac(Vec<u8>),
    Opus {
        channels: usize,
        pre_skip: usize,
        gain_q8: i16,
    },
    Mp3,
    Other(String),
}

/// A sound track: its codec, its timescale, where its samples are, and the edit list's trim.
#[derive(Debug)]
pub struct Track {
    pub id: u32,
    pub codec: Codec,
    pub timescale: u32,
    /// (offset, size) of each sample in the file, in order.
    pub samples: Vec<(usize, usize)>,
    /// The edit list's first media time (the encoder's delay), in the track's timescale.
    pub skip: Option<u64>,
    /// How long the edit plays, in the track's timescale (None: to the end).
    pub length: Option<u64>,
}

/// The descriptor length of an `esds` (up to four bytes of 7 bits).
fn desc_len(b: &[u8], at: &mut usize) -> Option<usize> {
    let mut n = 0usize;
    for _ in 0..4 {
        let x = *b.get(*at)?;
        *at += 1;
        n = (n << 7) | (x & 0x7f) as usize;
        if x & 0x80 == 0 {
            break;
        }
    }
    Some(n)
}

/// An `esds` body: (objectTypeIndication, DecoderSpecificInfo).
fn esds(b: &[u8]) -> Option<(u8, Vec<u8>)> {
    let mut at = 4; // version and flags
    let mut oti = 0u8;
    while at < b.len() {
        let tag = b[at];
        at += 1;
        let len = desc_len(b, &mut at)?;
        match tag {
            0x03 => {
                let flags = *b.get(at + 2)?;
                at += 3;
                if flags & 0x80 != 0 {
                    at += 2;
                }
                if flags & 0x40 != 0 {
                    at += 1 + *b.get(at)? as usize;
                }
                if flags & 0x20 != 0 {
                    at += 2;
                }
            }
            0x04 => {
                oti = *b.get(at)?;
                at += 13;
            }
            0x05 => return Some((oti, b.get(at..at + len)?.to_vec())),
            _ => at += len,
        }
    }
    Some((oti, Vec::new()))
}

/// A sound sample entry (`mp4a`, `Opus`, `.mp3`): its codec.
fn sample_entry(b: &[u8], kind: &[u8; 4], body: usize, end: usize) -> Codec {
    // SampleEntry (8) + AudioSampleEntry (20); QuickTime's version 1 and 2 add 16 and 36.
    let version = be16(b, body + 8).unwrap_or(0);
    let channels = be16(b, body + 16).unwrap_or(2) as usize;
    let rate = be32(b, body + 24).unwrap_or(0) >> 16;
    let kids = body
        + 28
        + match version {
            1 => 16,
            2 => 36,
            _ => 0,
        };
    match kind {
        b"mp4a" => {
            // The esds may sit inside a QuickTime `wave` box.
            let found = child(b, kids, end, b"esds").or_else(|| {
                let (wb, we) = child(b, kids, end, b"wave")?;
                child(b, wb, we, b"esds")
            });
            match found.and_then(|(s, e)| esds(&b[s..e])) {
                Some((0x69 | 0x6b, _)) => Codec::Mp3,
                Some((_, asc)) if !asc.is_empty() => Codec::Aac(asc),
                _ if rate > 0 => Codec::Aac(rusty_aac::encode::audio_specific_config_bytes(
                    rate,
                    channels as u16,
                )),
                _ => Codec::Other("AAC with no configuration".into()),
            }
        }
        b"Opus" => match child(b, kids, end, b"dOps") {
            Some((s, _)) => Codec::Opus {
                channels: *b.get(s + 1).unwrap_or(&2) as usize,
                pre_skip: be16(b, s + 2).unwrap_or(0) as usize,
                gain_q8: be16(b, s + 8).unwrap_or(0) as i16,
            },
            None => Codec::Opus {
                channels,
                pre_skip: 0,
                gain_q8: 0,
            },
        },
        b".mp3" => Codec::Mp3,
        other => Codec::Other(String::from_utf8_lossy(other).trim().to_string()),
    }
}

/// The sound track of a `trak` box, its samples from the sample table.
fn track(b: &[u8], body: usize, end: usize, movie_scale: u32) -> Option<Track> {
    let (mb, me) = child(b, body, end, b"mdia")?;
    let (hb, he) = child(b, mb, me, b"hdlr")?;
    if b.get(hb + 8..hb + 12) != Some(b"soun") || he < hb + 12 {
        return None;
    }
    let (tb, _) = child(b, body, end, b"tkhd")?;
    let id = if b[tb] == 1 {
        be32(b, tb + 20)?
    } else {
        be32(b, tb + 12)?
    };
    let (db, _) = child(b, mb, me, b"mdhd")?;
    let timescale = if b[db] == 1 {
        be32(b, db + 20)?
    } else {
        be32(b, db + 12)?
    };
    let (nb, ne) = child(b, mb, me, b"minf")?;
    let (sb, se) = child(b, nb, ne, b"stbl")?;
    let (db, de) = child(b, sb, se, b"stsd")?;
    let entry = boxes(b, db + 8, de).into_iter().next()?;
    let codec = sample_entry(b, &entry.0, entry.2, entry.3);
    // The sample table.
    let mut samples = Vec::new();
    if let (Some((zb, _)), Some((cb, _))) = (child(b, sb, se, b"stsz"), child(b, sb, se, b"stsc")) {
        let fixed = be32(b, zb + 4)? as usize;
        let count = be32(b, zb + 8)? as usize;
        let size = |i: usize| -> Option<usize> {
            if fixed != 0 {
                Some(fixed)
            } else {
                be32(b, zb + 12 + 4 * i).map(|s| s as usize)
            }
        };
        let chunks: Vec<usize> = if let Some((ob, _)) = child(b, sb, se, b"stco") {
            let n = be32(b, ob + 4)? as usize;
            (0..n)
                .filter_map(|i| be32(b, ob + 8 + 4 * i).map(|x| x as usize))
                .collect()
        } else if let Some((ob, _)) = child(b, sb, se, b"co64") {
            let n = be32(b, ob + 4)? as usize;
            (0..n)
                .filter_map(|i| be64(b, ob + 8 + 8 * i).map(|x| x as usize))
                .collect()
        } else {
            Vec::new()
        };
        let runs = be32(b, cb + 4)? as usize;
        let run = |i: usize| -> Option<(usize, usize)> {
            Some((
                be32(b, cb + 8 + 12 * i)? as usize,
                be32(b, cb + 12 + 12 * i)? as usize,
            ))
        };
        let mut s = 0usize;
        for r in 0..runs {
            let (first, per) = run(r)?;
            let last = if r + 1 < runs {
                run(r + 1)?.0
            } else {
                chunks.len() + 1
            };
            for c in first..last {
                let Some(&off) = chunks.get(c.wrapping_sub(1)) else {
                    break;
                };
                let mut off = off;
                for _ in 0..per {
                    if s >= count {
                        break;
                    }
                    let z = size(s)?;
                    samples.push((off, z));
                    off += z;
                    s += 1;
                }
            }
        }
    }
    // The edit list: the first edit that plays media.
    let (mut skip, mut length) = (None, None);
    if let Some((eb, ee)) = child(b, body, end, b"edts").and_then(|(s, e)| child(b, s, e, b"elst"))
    {
        let v1 = b[eb] == 1;
        let n = be32(b, eb + 4).unwrap_or(0) as usize;
        let w = if v1 { 20 } else { 12 };
        for i in 0..n {
            let at = eb + 8 + i * w;
            if at + w > ee {
                break;
            }
            let (dur, time) = if v1 {
                (be64(b, at)?, be64(b, at + 8)? as i64)
            } else {
                (be32(b, at)? as u64, be32(b, at + 4)? as i32 as i64)
            };
            if time >= 0 {
                skip = Some(time as u64);
                if dur > 0 && movie_scale > 0 {
                    length = Some(dur * timescale as u64 / movie_scale as u64);
                }
                break;
            }
        }
    }
    Some(Track {
        id,
        codec,
        timescale,
        samples,
        skip,
        length,
    })
}

/// The samples of `track` in the file's fragments (`moof` boxes), in order.
fn fragments(b: &[u8], t: &Track, trex_size: u32) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (kind, start, body, end) in boxes(b, 0, b.len()) {
        if &kind != b"moof" {
            continue;
        }
        for (k, _, tb, te) in boxes(b, body, end) {
            if &k != b"traf" {
                continue;
            }
            let Some((hb, _)) = child(b, tb, te, b"tfhd") else {
                continue;
            };
            let flags = be32(b, hb).unwrap_or(0) & 0xff_ffff;
            if be32(b, hb + 4) != Some(t.id) {
                continue;
            }
            let mut at = hb + 8;
            let mut base = start;
            if flags & 0x1 != 0 {
                base = be64(b, at).unwrap_or(0) as usize;
                at += 8;
            }
            if flags & 0x2 != 0 {
                at += 4;
            }
            if flags & 0x8 != 0 {
                at += 4;
            }
            let mut default_size = trex_size;
            if flags & 0x10 != 0 {
                default_size = be32(b, at).unwrap_or(0);
            }
            for (rk, _, rb, _) in boxes(b, tb, te) {
                if &rk != b"trun" {
                    continue;
                }
                let rf = be32(b, rb).unwrap_or(0) & 0xff_ffff;
                let n = be32(b, rb + 4).unwrap_or(0) as usize;
                let mut at = rb + 8;
                let mut off = base;
                if rf & 0x1 != 0 {
                    off = (base as i64 + be32(b, at).unwrap_or(0) as i32 as i64) as usize;
                    at += 4;
                }
                if rf & 0x4 != 0 {
                    at += 4;
                }
                for _ in 0..n {
                    if rf & 0x100 != 0 {
                        at += 4;
                    }
                    let size = if rf & 0x200 != 0 {
                        let s = be32(b, at).unwrap_or(0);
                        at += 4;
                        s
                    } else {
                        default_size
                    } as usize;
                    if rf & 0x400 != 0 {
                        at += 4;
                    }
                    if rf & 0x800 != 0 {
                        at += 4;
                    }
                    out.push((off, size));
                    off += size;
                }
            }
        }
    }
    out
}

/// An MP4 file's first sound track at 48 kHz.
pub fn decode(b: &[u8]) -> Result<Audio, String> {
    let (vb, ve) = child(b, 0, b.len(), b"moov").ok_or("no moov box (the file isn't finished)")?;
    let movie_scale = child(b, vb, ve, b"mvhd")
        .and_then(|(s, _)| {
            if b[s] == 1 {
                be32(b, s + 20)
            } else {
                be32(b, s + 12)
            }
        })
        .unwrap_or(0);
    let mut t = boxes(b, vb, ve)
        .into_iter()
        .filter(|x| &x.0 == b"trak")
        .find_map(|x| track(b, x.2, x.3, movie_scale))
        .ok_or("no sound track")?;
    // Fragmented (`mvex`): the samples are in the fragments; trex has their default size.
    if let Some((xb, xe)) = child(b, vb, ve, b"mvex") {
        let size = boxes(b, xb, xe)
            .into_iter()
            .find(|x| &x.0 == b"trex" && be32(b, x.2 + 4) == Some(t.id))
            .and_then(|x| be32(b, x.2 + 16))
            .unwrap_or(0);
        t.samples.extend(fragments(b, &t, size));
    }
    let packets: Vec<&[u8]> = t
        .samples
        .iter()
        .filter_map(|&(o, s)| b.get(o..o.checked_add(s)?))
        .collect();
    if packets.is_empty() {
        return Err("no audio samples in it".into());
    }
    let (mut x, channels, rate) = match &t.codec {
        Codec::Aac(asc) => codecs::aac_packets(asc, packets.iter().copied())?,
        Codec::Opus {
            channels,
            pre_skip,
            gain_q8,
        } => {
            // Opus in MP4 counts at 48 kHz; the edit list, when there is one, says the delay.
            let x = codecs::opus_packets(packets.iter().copied(), *channels, *gain_q8, 0, None)?;
            let rate = super::RATE;
            let scale =
                |v: u64| (v as f64 * rate as f64 / t.timescale.max(1) as f64).round() as usize;
            let skip = t.skip.map(scale).unwrap_or(*pre_skip);
            let mut x = x;
            super::trim(&mut x, *channels, skip, t.length.map(scale));
            return from_interleaved(&x, *channels, rate);
        }
        Codec::Mp3 => {
            let all: Vec<u8> = packets.concat();
            codecs::mp3_samples(&all)?
        }
        Codec::Other(c) => return Err(format!("the {c} codec isn't read (AAC, Opus and MP3 are)")),
    };
    // The edit list in the track's timescale, at the decoder's output rate (HE-AAC doubles it).
    let scale = |v: u64| (v as f64 * rate as f64 / t.timescale.max(1) as f64).round() as usize;
    super::trim(
        &mut x,
        channels,
        t.skip.map_or(0, scale),
        t.length.map(scale),
    );
    from_interleaved(&x, channels, rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn esds_gives_the_codec_config() {
        // ES_Descr (tag 3) → DecoderConfig (tag 4, AAC 0x40) → DecSpecificInfo (tag 5).
        let b = [
            0, 0, 0, 0, 0x03, 0x19, 0, 1, 0, 0x04, 0x11, 0x40, 0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0x05, 0x02, 0x12, 0x10,
        ];
        assert_eq!(esds(&b), Some((0x40, vec![0x12, 0x10])));
    }

    #[test]
    fn boxes_of_any_size_read() {
        let mut b = Vec::new();
        b.extend(16u32.to_be_bytes());
        b.extend(b"ftypM4A \0\0\0\0");
        b.extend(1u32.to_be_bytes());
        b.extend(b"free");
        b.extend(20u64.to_be_bytes());
        b.extend([0; 4]);
        b.extend(0u32.to_be_bytes());
        b.extend(b"mdat");
        b.extend([1, 2, 3]);
        let x = boxes(&b, 0, b.len());
        assert_eq!(x.len(), 3);
        assert_eq!(&x[1].0, b"free");
        assert_eq!((x[2].2, x[2].3), (44, 47));
        assert!(looks_like(&b));
    }
}
