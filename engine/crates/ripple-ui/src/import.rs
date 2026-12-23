//! Audio files brought into a song (N7a): WAV of any rate and depth, AIFF and AIFF-C, FLAC,
//! MP3 and (N7c) Ogg Vorbis, decoded here and converted on the way in to the standard setup's 48 kHz 32-bit float
//! WAV (CLAUDE.md: "imports converted, the converted file is kept"). The song keeps the
//! converted file (`setFile`, `audio/wav`); a save writes it into the project's `Media/` folder.
//! The browser, drops (on the arrangement, the browser, a Drum Rack's pad) and Add audio files
//! (Ctrl+I) all come through [`convert`].
//!
//! Decoders: WAV through ripple-bridge's `media::decode_wav` (any rate; resampled there);
//! AIFF here (big-endian PCM 8 to 32 bits, AIFF-C `NONE`, `sowt`, `fl32`, `fl64`); FLAC with
//! claxon (Apache-2.0); MP3 with nanomp3 (MIT OR Apache-2.0, a port of minimp3, CC0); Ogg
//! Vorbis with lewton (MIT OR Apache-2.0). M4A (AAC) isn't read yet: no AAC decoder under a
//! licence the project takes (the page has the browser's). Other
//! rates are resampled with ripple-bridge's windowed-sinc `media::resample`.

use ripple_bridge::media::{resample, Audio};

/// The rate everything is converted to.
pub const RATE: u32 = 48_000;

/// The kinds of audio file read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wav,
    Aiff,
    Flac,
    Mp3,
    Ogg,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Wav => "WAV",
            Kind::Aiff => "AIFF",
            Kind::Flac => "FLAC",
            Kind::Mp3 => "MP3",
            Kind::Ogg => "Ogg Vorbis",
        }
    }
}

/// What a file's first bytes say it is (MP3 also by its name: a raw MPEG stream has no
/// header to tell it by but its first frame's sync).
pub fn sniff(bytes: &[u8], name: &str) -> Option<Kind> {
    let at = |i: usize, s: &[u8]| bytes.get(i..i + s.len()) == Some(s);
    if at(0, b"RIFF") && at(8, b"WAVE") || at(0, b"RF64") && at(8, b"WAVE") {
        return Some(Kind::Wav);
    }
    if at(0, b"FORM") && (at(8, b"AIFF") || at(8, b"AIFC")) {
        return Some(Kind::Aiff);
    }
    if at(0, b"fLaC") {
        return Some(Kind::Flac);
    }
    if at(0, b"OggS") {
        return Some(Kind::Ogg);
    }
    if at(0, b"ID3") {
        return Some(Kind::Mp3);
    }
    let lower = name.to_ascii_lowercase();
    let mpeg_sync = bytes.len() > 2 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0;
    if mpeg_sync && (lower.ends_with(".mp3") || lower.is_empty() || !lower.contains('.')) {
        return Some(Kind::Mp3);
    }
    if lower.ends_with(".mp3") && mpeg_sync {
        return Some(Kind::Mp3);
    }
    None
}

/// Whether this build reads the file (by its first bytes and name).
pub fn readable(bytes: &[u8], name: &str) -> bool {
    sniff(bytes, name).is_some()
}

/// Why a file isn't read, for the status line.
pub fn unreadable(name: &str) -> String {
    format!("{name}: only WAV, AIFF, FLAC, MP3 and Ogg Vorbis files can be imported (convert it to one of those first)")
}

/// A file decoded to 48 kHz stereo (one channel doubled; past two, the first two).
pub fn decode(bytes: &[u8], name: &str) -> Result<Audio, String> {
    match sniff(bytes, name) {
        Some(Kind::Wav) => ripple_bridge::media::decode_wav(bytes),
        Some(Kind::Aiff) => decode_aiff(bytes),
        Some(Kind::Flac) => decode_flac(bytes),
        Some(Kind::Mp3) => decode_mp3(bytes),
        Some(Kind::Ogg) => decode_ogg(bytes),
        None => Err(unreadable(name)),
    }
}

/// Ogg Vorbis (lewton), any rate and channel count.
fn decode_ogg(bytes: &[u8]) -> Result<Audio, String> {
    use lewton::inside_ogg::OggStreamReader;
    use lewton::samples::InterleavedSamples;
    let mut r = OggStreamReader::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("not an Ogg Vorbis file we can read ({e})"))?;
    let channels = r.ident_hdr.audio_channels as usize;
    let rate = r.ident_hdr.audio_sample_rate;
    let mut x: Vec<f32> = Vec::new();
    while let Some(p) = r
        .read_dec_packet_generic::<InterleavedSamples<f32>>()
        .map_err(|e| format!("the Ogg Vorbis stream is damaged ({e})"))?
    {
        x.extend_from_slice(&p.samples);
    }
    from_interleaved(&x, channels, rate)
}

/// A file converted for the song: its audio at 48 kHz and the project's WAV of it (32-bit
/// float, mono kept mono).
pub struct Converted {
    pub audio: Audio,
    pub wav: Vec<u8>,
    pub kind: Kind,
}

impl Converted {
    pub fn seconds(&self) -> f64 {
        self.audio.frames() as f64 / RATE as f64
    }
}

/// Decodes `bytes` (named `name`) and makes the project's WAV of it.
pub fn convert(bytes: &[u8], name: &str) -> Result<Converted, String> {
    let kind = sniff(bytes, name).ok_or_else(|| unreadable(name))?;
    let audio = decode(bytes, name).map_err(|e| format!("{name}: {e}"))?;
    if audio.frames() == 0 {
        return Err(format!("{name} has no audio in it"));
    }
    let wav = if audio.left == audio.right {
        crate::clips::peaks::wav_f32(RATE, &[&audio.left])
    } else {
        crate::clips::peaks::wav_f32(RATE, &[&audio.left, &audio.right])
    };
    Ok(Converted { audio, wav, kind })
}

/// Interleaved samples with `channels` channels at `rate` → 48 kHz left and right.
pub fn from_interleaved(x: &[f32], channels: usize, rate: u32) -> Result<Audio, String> {
    if channels == 0 {
        return Err("no channels".into());
    }
    if rate == 0 {
        return Err("no sample rate".into());
    }
    let frames = x.len() / channels;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for f in x.chunks_exact(channels) {
        left.push(f[0]);
        right.push(if channels > 1 { f[1] } else { f[0] });
    }
    if rate != RATE {
        let mono = left == right;
        left = resample(&left, rate, RATE);
        right = if mono {
            left.clone()
        } else {
            resample(&right, rate, RATE)
        };
    }
    Ok(Audio { left, right })
}

// ---- AIFF ----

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
pub fn decode_aiff(b: &[u8]) -> Result<Audio, String> {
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

// ---- FLAC ----

pub fn decode_flac(b: &[u8]) -> Result<Audio, String> {
    let mut r = claxon::FlacReader::new(std::io::Cursor::new(b)).map_err(|e| e.to_string())?;
    let info = r.streaminfo();
    let channels = info.channels as usize;
    let bits = info.bits_per_sample;
    let scale = 1.0 / (1u64 << (bits - 1)) as f32;
    let mut x = Vec::with_capacity(info.samples.unwrap_or(0) as usize * channels);
    for s in r.samples() {
        x.push(s.map_err(|e| e.to_string())? as f32 * scale);
    }
    from_interleaved(&x, channels, info.sample_rate)
}

// ---- MP3 ----

pub fn decode_mp3(b: &[u8]) -> Result<Audio, String> {
    let d = nanomp3::decode_all::<f32>(b);
    let channels = match d.channels {
        Some(c) => c.num() as usize,
        None if d.samples.is_empty() => return Err("no MP3 frames found".into()),
        None => 2,
    };
    from_interleaved(&d.samples, channels, d.sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16-bit AIFF of `x` (mono) at `rate`.
    pub fn aiff16(x: &[f32], rate: u32) -> Vec<u8> {
        let mut comm = Vec::new();
        comm.extend(1u16.to_be_bytes());
        comm.extend((x.len() as u32).to_be_bytes());
        comm.extend(16u16.to_be_bytes());
        comm.extend(ext80(rate as f64));
        let mut ssnd = vec![0u8; 8];
        for v in x {
            ssnd.extend(((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_be_bytes());
        }
        let mut body = b"AIFF".to_vec();
        for (id, c) in [(b"COMM", comm), (b"SSND", ssnd)] {
            body.extend(id);
            body.extend((c.len() as u32).to_be_bytes());
            body.extend(&c);
            if c.len() % 2 == 1 {
                body.push(0);
            }
        }
        let mut out = b"FORM".to_vec();
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
        out
    }

    fn ext80(v: f64) -> [u8; 10] {
        let exp = v.log2().floor() as i32;
        let mant = (v / 2f64.powi(exp) * 2f64.powi(63)) as u64;
        let e = (exp + 16383) as u16;
        let mut o = [0u8; 10];
        o[0..2].copy_from_slice(&e.to_be_bytes());
        o[2..10].copy_from_slice(&mant.to_be_bytes());
        o
    }

    #[test]
    fn the_extended_rate_reads() {
        assert_eq!(extended(&ext80(44100.0)), 44100.0);
        assert_eq!(extended(&ext80(48000.0)), 48000.0);
    }

    #[test]
    fn files_are_told_by_their_first_bytes() {
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVEfmt ", "x"), Some(Kind::Wav));
        assert_eq!(sniff(b"FORM\0\0\0\0AIFFCOMM", "x"), Some(Kind::Aiff));
        assert_eq!(sniff(b"FORM\0\0\0\0AIFCCOMM", "x"), Some(Kind::Aiff));
        assert_eq!(sniff(b"fLaC\0\0\0\x22", "x"), Some(Kind::Flac));
        assert_eq!(sniff(b"ID3\x03\0\0\0\0\0\0", "x"), Some(Kind::Mp3));
        assert_eq!(sniff(&[0xff, 0xfb, 0x90, 0x00], "a.mp3"), Some(Kind::Mp3));
        assert_eq!(sniff(b"OggS\0\0", "a.ogg"), Some(Kind::Ogg));
        assert_eq!(sniff(b"\0\0\0\x20ftypM4A ", "a.m4a"), None);
        assert!(!readable(b"hello", "a.txt"));
    }

    #[test]
    fn aiff_at_44k1_comes_in_at_48k() {
        let x: Vec<f32> = (0..44100)
            .map(|i| (i as f32 / 44100.0 * 440.0 * std::f32::consts::TAU).sin() * 0.5)
            .collect();
        let a = decode_aiff(&aiff16(&x, 44100)).unwrap();
        assert!((a.frames() as i64 - 48000).abs() <= 2, "{}", a.frames());
        assert_eq!(a.left, a.right);
        let peak = a.left.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.5).abs() < 0.02, "{peak}");
    }

    #[test]
    fn a_converted_file_is_the_projects_wav() {
        let x: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.01).sin() * 0.25).collect();
        let c = convert(&aiff16(&x, 48000), "Tone.aif").unwrap();
        assert_eq!(c.kind, Kind::Aiff);
        assert!((c.seconds() - 0.1).abs() < 1e-6);
        // 48 kHz, 32-bit float (format 3), one channel.
        let w = &c.wav;
        assert_eq!(&w[0..4], b"RIFF");
        let back = ripple_bridge::media::decode_wav(w).unwrap();
        assert_eq!(back.frames(), 4800);
        assert!((back.left[100] - c.audio.left[100]).abs() < 1e-7);
        assert!(convert(b"OggS....", "a.ogg").is_err());
    }

    fn tone(frames: usize) -> Audio {
        let left: Vec<f32> = (0..frames)
            .map(|i| (i as f32 / 48000.0 * 440.0 * std::f32::consts::TAU).sin() * 0.5)
            .collect();
        let right = left.iter().map(|v| v * 0.5).collect();
        Audio { left, right }
    }

    #[test]
    fn ogg_vorbis_comes_in_at_48k() {
        // ffmpeg's libvorbis: a 440 Hz tone, stereo, 0.5 s at 44.1 kHz.
        let b = include_bytes!("../tests/fixtures/tone.ogg");
        assert_eq!(sniff(b, "tone.ogg"), Some(Kind::Ogg));
        let c = convert(b, "tone.ogg").unwrap();
        assert_eq!(c.kind, Kind::Ogg);
        assert!((c.seconds() - 0.5).abs() < 0.03, "{}", c.seconds());
        let peak = c.audio.left.iter().fold(0f32, |a, v| a.max(v.abs()));
        assert!(peak > 0.05, "{peak}");
        assert!(convert(b"OggS not really", "x.ogg").is_err());
    }

    #[test]
    fn flac_and_mp3_come_in() {
        use ripple_bridge::encode::{encode, Format};
        let a = tone(48000);
        let flac = encode(&a, Format::Flac { bits: 24 }, false).unwrap();
        assert_eq!(sniff(&flac, "x.flac"), Some(Kind::Flac));
        let f = convert(&flac, "Tone.flac").unwrap();
        assert_eq!(f.audio.frames(), 48000);
        assert!((f.audio.left[1234] - a.left[1234]).abs() < 1e-4);
        assert!((f.audio.right[1234] - a.right[1234]).abs() < 1e-4);
        let mp3 = encode(&a, Format::Mp3 { kbps: 192 }, false).unwrap();
        assert_eq!(sniff(&mp3, "x.mp3"), Some(Kind::Mp3));
        let m = convert(&mp3, "Tone.mp3").unwrap();
        // An MP3 keeps about the length (its encoder's delay and padding) and the level.
        assert!(
            (m.audio.frames() as i64 - 48000).abs() < 4000,
            "{}",
            m.audio.frames()
        );
        let peak = m.audio.left.iter().fold(0f32, |x, v| x.max(v.abs()));
        assert!((peak - 0.5).abs() < 0.08, "{peak}");
    }

    /// A 16-bit PCM WAV at `rate` (one channel).
    fn wav16(x: &[f32], rate: u32) -> Vec<u8> {
        let data: Vec<u8> = x
            .iter()
            .flat_map(|v| ((v * 32767.0) as i16).to_le_bytes())
            .collect();
        let mut w = b"RIFF".to_vec();
        w.extend((36 + data.len() as u32).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(rate.to_le_bytes());
        w.extend((rate * 2).to_le_bytes());
        w.extend(2u16.to_le_bytes());
        w.extend(16u16.to_le_bytes());
        w.extend(b"data");
        w.extend((data.len() as u32).to_le_bytes());
        w.extend(data);
        w
    }

    #[test]
    fn wav_at_another_rate_and_depth_becomes_48k_float() {
        let x: Vec<f32> = (0..22050).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        let c = convert(&wav16(&x, 22050), "Low.wav").unwrap();
        assert_eq!(c.kind, Kind::Wav);
        assert!((c.audio.frames() as i64 - 48000).abs() <= 2);
        // The kept file: format 3 (float), 48 kHz.
        assert_eq!(u16::from_le_bytes([c.wav[20], c.wav[21]]), 3);
        assert_eq!(
            u32::from_le_bytes([c.wav[24], c.wav[25], c.wav[26], c.wav[27]]),
            48000
        );
    }

    #[test]
    fn interleaved_stereo_splits_and_resamples() {
        let x: Vec<f32> = (0..2 * 24000)
            .map(|i| if i % 2 == 0 { 0.25 } else { -0.25 })
            .collect();
        let a = from_interleaved(&x, 2, 24000).unwrap();
        assert!((a.frames() as i64 - 48000).abs() <= 2);
        assert!((a.left[24000] - 0.25).abs() < 0.01 && (a.right[24000] + 0.25).abs() < 0.01);
    }
}
