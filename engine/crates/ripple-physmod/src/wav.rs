//! A WAV writer for listening to renders: mono, 48 kHz, 32-bit float, Ripple's project format.

use crate::SAMPLE_RATE;
use std::io::{self, Write};

/// Writes `samples` as a WAV file's bytes.
pub fn write(mut w: impl Write, samples: &[f32]) -> io::Result<()> {
    let data = (samples.len() * 4) as u32;
    let rate = SAMPLE_RATE as u32;
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&3u16.to_le_bytes())?; // IEEE float
    w.write_all(&1u16.to_le_bytes())?; // mono
    w.write_all(&rate.to_le_bytes())?;
    w.write_all(&(rate * 4).to_le_bytes())?;
    w.write_all(&4u16.to_le_bytes())?;
    w.write_all(&32u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data.to_le_bytes())?;
    for s in samples {
        w.write_all(&s.to_le_bytes())?;
    }
    Ok(())
}

/// Writes `left` and `right` as an interleaved stereo WAV file's bytes (as long as the shorter).
pub fn write_stereo(mut w: impl Write, left: &[f32], right: &[f32]) -> io::Result<()> {
    let frames = left.len().min(right.len());
    let data = (frames * 8) as u32;
    let rate = SAMPLE_RATE as u32;
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&3u16.to_le_bytes())?; // IEEE float
    w.write_all(&2u16.to_le_bytes())?; // stereo
    w.write_all(&rate.to_le_bytes())?;
    w.write_all(&(rate * 8).to_le_bytes())?;
    w.write_all(&8u16.to_le_bytes())?;
    w.write_all(&32u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data.to_le_bytes())?;
    for (l, r) in left.iter().zip(right) {
        w.write_all(&l.to_le_bytes())?;
        w.write_all(&r.to_le_bytes())?;
    }
    Ok(())
}

/// Scales `samples` so the loudest is at `peak` (linear).
pub fn normalize(samples: &mut [f32], peak: f32) {
    let max = samples.iter().fold(0f32, |m, x| m.max(x.abs()));
    if max > 0.0 {
        for s in samples {
            *s *= peak / max;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn header_is_44_bytes() {
        let mut v = Vec::new();
        super::write(&mut v, &[0.0, 0.5]).unwrap();
        assert_eq!(v.len(), 44 + 8);
        assert_eq!(&v[..4], b"RIFF");
    }
}
