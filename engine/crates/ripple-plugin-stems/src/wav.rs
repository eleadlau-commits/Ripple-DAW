//! WAV in and out for the offline pass: reads PCM (16, 24 or 32-bit) and 32-bit float, mono or
//! stereo, at any rate (converted to 48 kHz on the way in, the standard setup's rate), and
//! writes the house format: stereo 48 kHz 32-bit float.

use crate::demucs::{Stereo, RATE};
use crate::dsp::resample;

/// Reads a WAV file's audio as 48 kHz stereo.
pub fn read(bytes: &[u8]) -> Result<Stereo, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
    let u32_at =
        |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let mut at = 12;
    let mut format = None;
    let mut data = None;
    while at + 8 <= bytes.len() {
        let size = u32_at(at + 4) as usize;
        let body = at + 8;
        let end = (body + size).min(bytes.len());
        match &bytes[at..at + 4] {
            b"fmt " if size >= 16 => {
                let mut tag = u16_at(body);
                if tag == 0xFFFE && size >= 40 {
                    tag = u16_at(body + 24); // WAVE_FORMAT_EXTENSIBLE: the sub-format's tag
                }
                format = Some((
                    tag,
                    u16_at(body + 2) as usize,
                    u32_at(body + 4),
                    u16_at(body + 14) as usize,
                ));
            }
            b"data" => data = Some(&bytes[body..end]),
            _ => {}
        }
        at = body + size + (size & 1);
    }
    let (tag, channels, rate, bits) = format.ok_or("no fmt chunk")?;
    let data = data.ok_or("no data chunk")?;
    if channels == 0 {
        return Err("no channels".into());
    }
    let width = bits / 8;
    let sample = |b: &[u8]| -> Option<f32> {
        Some(match (tag, bits) {
            (3, 32) => f32::from_le_bytes(b.try_into().ok()?),
            (1, 16) => i16::from_le_bytes(b.try_into().ok()?) as f32 / 32_768.0,
            (1, 24) => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
            (1, 32) => i32::from_le_bytes(b.try_into().ok()?) as f32 / 2_147_483_648.0,
            _ => return None,
        })
    };
    let frames = data.len() / (width * channels).max(1);
    let (mut left, mut right) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
    for f in 0..frames {
        let o = f * width * channels;
        let l = sample(&data[o..o + width])
            .ok_or(format!("{bits}-bit WAV (format {tag}) isn't read"))?;
        let r = if channels > 1 {
            sample(&data[o + width..o + 2 * width]).unwrap_or(l)
        } else {
            l
        };
        left.push(l);
        right.push(r);
    }
    if rate != RATE {
        left = resample(&left, rate, RATE);
        right = resample(&right, rate, RATE);
    }
    Ok(Stereo { left, right })
}

/// A stereo 48 kHz 32-bit float WAV file.
pub fn write(s: &Stereo) -> Vec<u8> {
    let n = s.left.len();
    let data = (n * 8) as u32;
    let mut out = Vec::with_capacity(44 + n * 8);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 8).to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for i in 0..n {
        out.extend_from_slice(&s.left[i].to_le_bytes());
        out.extend_from_slice(&s.right.get(i).copied().unwrap_or(0.0).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_wav_round_trips_and_pcm_reads() {
        let s = Stereo {
            left: vec![0.5, -0.25, 1.0],
            right: vec![0.0, 0.125, -1.0],
        };
        assert_eq!(read(&write(&s)).unwrap(), s);
        // 16-bit mono at 48 kHz.
        let mut b = write(&Stereo {
            left: vec![],
            right: vec![],
        });
        b[20..22].copy_from_slice(&1u16.to_le_bytes());
        b[22..24].copy_from_slice(&1u16.to_le_bytes());
        b[34..36].copy_from_slice(&16u16.to_le_bytes());
        b[40..44].copy_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&16_384i16.to_le_bytes());
        b.extend_from_slice(&(-32_768i16).to_le_bytes());
        let m = read(&b).unwrap();
        assert_eq!(m.left, vec![0.5, -1.0]);
        assert_eq!(m.right, m.left);
        assert!(read(b"nonsense").is_err());
    }
}
