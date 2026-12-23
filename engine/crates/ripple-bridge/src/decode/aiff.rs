//! AIFF and AIFF-C (big-endian PCM 8 to 32 bits, AIFF-C `NONE`/`twos`/`in24`/`in32`, little-endian
//! `sowt`, float `fl32`/`fl64`), from Apple's "Audio Interchange File Format" specification
//! (1989) and the AIFF-C draft (1991). (Moved here from ripple-ui's import, N7d.)

use super::from_interleaved;
use crate::media::Audio;

fn be_u16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn be_u32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// An 80-bit IEEE extended float (AIFF's sample rate).
pub fn extended(b: &[u8]) -> f64 {
    if b.len() < 10 {
        return 0.0;
    }
    let sign = if b[0] & 0x80 != 0 { -1.0 } else { 1.0 };
    let exp = (((b[0] & 0x7f) as i32) << 8) | b[1] as i32;
    let mant = u64::from_be_bytes(b[2..10].try_into().unwrap_or([0; 8]));
    if exp == 0 && mant == 0 {
        return 0.0;
    }
    sign * (mant as f64) * 2f64.powi(exp - 16383 - 63)
}

/// Reads one sample's bytes as a float.
type Sample = Box<dyn Fn(&[u8]) -> f32>;

/// An AIFF or AIFF-C file (uncompressed PCM, little-endian `sowt`, float `fl32`/`fl64`).
pub fn decode(b: &[u8]) -> Result<Audio, String> {
    if b.len() < 12 || &b[0..4] != b"FORM" {
        return Err("not an AIFF file".into());
    }
    let aifc = &b[8..12] == b"AIFC";
    let (mut comm, mut ssnd) = (None, None);
    let mut at = 12;
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let size = be_u32(b, at + 4).ok_or("a broken chunk")? as usize;
        let body = at + 8;
        let end = (body + size).min(b.len());
        match id {
            b"COMM" => comm = Some(&b[body..end]),
            b"SSND" => ssnd = Some(&b[body..end]),
            _ => {}
        }
        at = body + size + (size & 1);
    }
    let comm = comm.ok_or("no COMM chunk")?;
    let ssnd = ssnd.ok_or("no sound data")?;
    let channels = be_u16(comm, 0).ok_or("a short COMM chunk")? as usize;
    let frames = be_u32(comm, 2).ok_or("a short COMM chunk")? as usize;
    let bits = be_u16(comm, 6).ok_or("a short COMM chunk")? as usize;
    let rate = extended(comm.get(8..18).ok_or("a short COMM chunk")?);
    let codec: [u8; 4] = if aifc {
        comm.get(18..22)
            .and_then(|c| c.try_into().ok())
            .unwrap_or(*b"NONE")
    } else {
        *b"NONE"
    };
    let offset = be_u32(ssnd, 0).ok_or("a short SSND chunk")? as usize;
    let data = ssnd.get(8 + offset..).ok_or("a short SSND chunk")?;
    if channels == 0 || !(1.0..=1_000_000.0).contains(&rate) {
        return Err("a file with no channels or no rate".into());
    }
    let (width, read): (usize, Sample) = match &codec {
        b"NONE" | b"twos" | b"in24" | b"in32" => {
            let w = bits.div_ceil(8);
            if !(1..=4).contains(&w) {
                return Err(format!("{bits}-bit AIFF isn't read"));
            }
            let scale = 1.0 / (1u64 << (w * 8 - 1)) as f64;
            (
                w,
                Box::new(move |s: &[u8]| {
                    let mut v: i64 = 0;
                    for &x in s {
                        v = (v << 8) | x as i64;
                    }
                    // Sign-extend from the sample's width.
                    let shift = 64 - 8 * s.len();
                    (((v << shift) >> shift) as f64 * scale) as f32
                }),
            )
        }
        b"sowt" => {
            let w = bits.div_ceil(8);
            if !(1..=4).contains(&w) {
                return Err(format!("{bits}-bit AIFF isn't read"));
            }
            let scale = 1.0 / (1u64 << (w * 8 - 1)) as f64;
            (
                w,
                Box::new(move |s: &[u8]| {
                    let mut v: i64 = 0;
                    for &x in s.iter().rev() {
                        v = (v << 8) | x as i64;
                    }
                    let shift = 64 - 8 * s.len();
                    (((v << shift) >> shift) as f64 * scale) as f32
                }),
            )
        }
        b"fl32" | b"FL32" => (
            4,
            Box::new(|s: &[u8]| f32::from_be_bytes([s[0], s[1], s[2], s[3]])),
        ),
        b"fl64" | b"FL64" => (
            8,
            Box::new(|s: &[u8]| {
                f64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]) as f32
            }),
        ),
        other => {
            return Err(format!(
                "compressed AIFF-C ({}) isn't read",
                String::from_utf8_lossy(other)
            ))
        }
    };
    let frame = width * channels;
    let frames = frames.min(data.len() / frame);
    let mut x = Vec::with_capacity(frames * channels);
    for f in data[..frames * frame].chunks_exact(width) {
        x.push(read(f));
    }
    from_interleaved(&x, channels, rate.round() as u32)
}
