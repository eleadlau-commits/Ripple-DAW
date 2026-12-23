//! A song's audio files as the engine takes them: the song keeps each recording as a file
//! (`files`: `{ mime, data }`, base64), the engine wants 48 kHz stereo floats. WAV of any rate
//! and depth is read here and converted to the standard rate (as the browser's decodeAudioData
//! does for the page); every other kind the page reads (AIFF, FLAC, MP3, Ogg, WebM, MP4/M4A, AAC)
//! through [`crate::decode`] (N7d).

use std::f64::consts::PI;

/// Decoded audio: left and right at 48 kHz.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Audio {
    pub fn frames(&self) -> usize {
        self.left.len()
    }
}

/// Standard base64 (with or without padding; whitespace skipped). None if it isn't.
pub fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// A WAV file (PCM 8/16/24/32-bit, float 32/64-bit, WAVE_FORMAT_EXTENSIBLE too; any rate, one
/// channel or more: the first two are kept, one is doubled) at 48 kHz.
pub fn decode_wav(b: &[u8]) -> Result<Audio, String> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let (mut fmt, mut data) = (None, None);
    let mut at = 12;
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let size = u32_at(b, at + 4).ok_or("a broken chunk")? as usize;
        let body = at + 8;
        let end = (body + size).min(b.len());
        match id {
            b"fmt " => fmt = Some(&b[body..end]),
            b"data" => data = Some(&b[body..end]),
            _ => {}
        }
        at = body + size + (size & 1);
    }
    let fmt = fmt.ok_or("no fmt chunk")?;
    let data = data.ok_or("no data chunk")?;
    let mut code = u16_at(fmt, 0).ok_or("a short fmt chunk")?;
    let channels = u16_at(fmt, 2).ok_or("a short fmt chunk")? as usize;
    let rate = u32_at(fmt, 4).ok_or("a short fmt chunk")?;
    let depth = u16_at(fmt, 14).ok_or("a short fmt chunk")?;
    if code == 0xfffe {
        code = u16_at(fmt, 24).ok_or("a short extensible fmt chunk")?;
    }
    if channels == 0 || rate == 0 {
        return Err("no channels or no rate".into());
    }
    let width = (depth as usize).div_ceil(8);
    let sample = |s: &[u8]| -> Option<f32> {
        Some(match (code, depth) {
            (1, 8) => (s[0] as f32 - 128.0) / 128.0,
            (1, 16) => i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0,
            (1, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
            (1, 32) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
            (3, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            (3, 64) => f64::from_le_bytes(s[..8].try_into().ok()?) as f32,
            _ => return None,
        })
    };
    let frame = width * channels;
    let n = data.len() / frame;
    let (mut left, mut right) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for f in 0..n {
        let base = f * frame;
        let l = sample(&data[base..base + width]).ok_or("a sample format this can't read")?;
        let r = if channels > 1 {
            sample(&data[base + width..base + 2 * width])
                .ok_or("a sample format this can't read")?
        } else {
            l
        };
        left.push(l);
        right.push(r);
    }
    let rate48 = ripple_song_rate();
    Ok(Audio {
        left: resample(&left, rate, rate48),
        right: resample(&right, rate, rate48),
    })
}

fn ripple_song_rate() -> u32 {
    crate::RATE as u32
}

/// An audio file as the engine takes it, told by its bytes (`mime` only helps with a raw MP3
/// stream): WAV here, everything else through [`crate::decode`]. An error says what the file
/// is and why it isn't read (the UI lists it as not played).
pub fn decode(bytes: &[u8], mime: &str) -> Result<Audio, String> {
    if bytes.starts_with(b"RIFF") {
        return decode_wav(bytes);
    }
    crate::decode::decode(bytes, mime)
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The zeroth-order modified Bessel function of the first kind (Kaiser window).
fn bessel0(x: f64) -> f64 {
    let (mut s, mut t) = (1.0, 1.0);
    for k in 1..50 {
        t *= (x / (2.0 * k as f64)).powi(2);
        s += t;
        if t < 1e-12 * s {
            break;
        }
    }
    s
}

/// (ripple-plugin-stems dsp.rs `resample`, the same filters.) Resamples `x` from rate `from` to rate `to` (whole Hz): ceil(len * to / from) samples,
/// band-limited to 95% of the lower rate's Nyquist (a Kaiser-windowed sinc, 32 zero crossings
/// each side, beta 8.6: about 90 dB down in the stop band). Polyphase: one filter per output
/// phase. Same filters and sums as the page's `resample`.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let g = gcd(from, to);
    let (up, down) = ((to / g) as usize, (from / g) as usize);
    let cutoff = 0.95 * (up as f64 / down as f64).min(1.0);
    let zeros = 32.0;
    let half = (zeros / cutoff).ceil() as i64;
    let taps = 2 * half as usize;
    let beta = 8.6;
    let i0b = bessel0(beta);
    let mut filters = vec![0.0f32; up * taps];
    for p in 0..up {
        let frac = p as f64 / up as f64;
        for j in 0..taps {
            let d = j as f64 - half as f64 + 1.0 - frac;
            let u = d / half as f64;
            let win = if u.abs() >= 1.0 {
                0.0
            } else {
                bessel0(beta * (1.0 - u * u).sqrt()) / i0b
            };
            let s = if d == 0.0 {
                1.0
            } else {
                (PI * cutoff * d).sin() / (PI * cutoff * d)
            };
            filters[p * taps + j] = (cutoff * s * win) as f32;
        }
    }
    let n = (x.len() * up).div_ceil(down);
    let len = x.len() as i64;
    let mut out = vec![0.0f32; n];
    for (i, y) in out.iter_mut().enumerate() {
        let pos = i * down;
        let base = (pos / up) as i64;
        let p = pos - base as usize * up;
        let f = &filters[p * taps..(p + 1) * taps];
        let first = base - half + 1;
        // The page sums in f64 (JavaScript numbers); so does this.
        let mut acc = 0.0f64;
        if first >= 0 && first + taps as i64 <= len {
            let xs = &x[first as usize..first as usize + taps];
            for (a, b) in xs.iter().zip(f) {
                acc += *a as f64 * *b as f64;
            }
        } else {
            for (j, b) in f.iter().enumerate() {
                let k = first + j as i64;
                if k >= 0 && k < len {
                    acc += x[k as usize] as f64 * *b as f64;
                }
            }
        }
        *y = acc as f32;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav16(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let data = samples.len() as u32 * 2;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2 * channels as u32).to_le_bytes());
        b.extend_from_slice(&(2 * channels).to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data.to_le_bytes());
        for s in samples {
            b.extend_from_slice(&s.to_le_bytes());
        }
        b
    }

    #[test]
    fn base64_reads_the_songs_files() {
        assert_eq!(base64("UklGRg==").unwrap(), b"RIFF");
        assert_eq!(base64("UklGRmE").unwrap(), b"RIFFa");
        assert!(base64("not base64!").is_none());
    }

    #[test]
    fn a_wav_at_the_standard_rate_comes_through_as_it_is() {
        let a = decode(&wav16(48_000, 2, &[16384, -16384, 0, 32767]), "audio/wav").unwrap();
        assert_eq!(a.left, vec![0.5, 0.0]);
        assert_eq!(a.right, vec![-0.5, 32767.0 / 32768.0]);
    }

    #[test]
    fn a_wav_at_another_rate_is_converted_and_mono_doubled() {
        // A second of a 441 Hz sine at 11025 Hz (the demo song's rate).
        let s: Vec<i16> = (0..11_025)
            .map(|i| ((2.0 * PI * 441.0 * i as f64 / 11_025.0).sin() * 16000.0) as i16)
            .collect();
        let a = decode(&wav16(11_025, 1, &s), "audio/wav").unwrap();
        assert_eq!(a.frames(), 48_000);
        assert_eq!(a.left, a.right);
        // Still a 441 Hz sine of the same level, away from the edges.
        let mid = &a.left[4_800..43_200];
        let rms = (mid.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / mid.len() as f64).sqrt();
        assert!(
            (rms - 16000.0 / 32768.0 / 2f64.sqrt()).abs() < 0.01,
            "{rms}"
        );
        let crossings = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((crossings as i64 - 353).abs() <= 1, "{crossings}");
    }

    #[test]
    fn a_file_not_read_says_so() {
        let e = decode(b"\x89PNG\r\n\x1a\n", "image/png").unwrap_err();
        assert!(e.contains("isn't audio"), "{e}");
    }
}
