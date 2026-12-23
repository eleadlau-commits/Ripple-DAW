//! Every kind of audio file a song can hold, read to the engine's 48 kHz stereo floats (N7d).
//!
//! The page keeps imported files as they came (MP3, FLAC, Ogg, AIFF, M4A: the browser's
//! `decodeAudioData` reads them) and Flowstate's voice memos are WebM/Opus (Chrome, Firefox,
//! Android) or MP4/AAC (Safari, iPhone). The native app reads them all here, so a song opened
//! there plays as it does on the page, and the native UI converts them to the standard setup's
//! 48 kHz 32-bit float WAV on the way in (`ripple-ui` `import`).
//!
//! What is read, all in pure Rust (THIRD_PARTY.md "Audio decoding"):
//!
//! | Kind | Container | Codec |
//! |---|---|---|
//! | WAV | RIFF/RF64 (`media::decode_wav`) | PCM, float |
//! | AIFF, AIFF-C | ours ([`aiff`]) | PCM, `sowt`, `fl32`, `fl64` |
//! | FLAC | claxon | FLAC |
//! | MP3 | nanomp3 (minimp3) | MPEG-1/2/2.5 layers I to III |
//! | Ogg | lewton / opus-pure | Vorbis, Opus |
//! | WebM, Matroska | ours ([`webm`]) | Opus, Vorbis, AAC, PCM |
//! | MP4, M4A, MOV | ours ([`mp4`]), plain and fragmented | AAC (rusty_aac), Opus, MP3 |
//! | ADTS (`.aac`) | rusty_aac | AAC |
//!
//! Anything else is an error that says what the file is and that it can't be read (the UI
//! shows it; nothing fails silently).

pub mod aiff;
mod codecs;
pub mod mp4;
pub mod webm;

use crate::media::{resample, Audio};

/// The rate everything is converted to.
pub const RATE: u32 = 48_000;

/// The kinds of audio file read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wav,
    Aiff,
    Flac,
    Mp3,
    /// Ogg Vorbis.
    Ogg,
    /// Ogg Opus (`.opus`, Firefox's recordings).
    OggOpus,
    /// WebM or Matroska (Chrome's and Firefox's recordings).
    WebM,
    /// MP4, M4A or QuickTime (Safari's recordings, iTunes files).
    Mp4,
    /// A raw AAC stream in ADTS frames.
    Adts,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Wav => "WAV",
            Kind::Aiff => "AIFF",
            Kind::Flac => "FLAC",
            Kind::Mp3 => "MP3",
            Kind::Ogg => "Ogg Vorbis",
            Kind::OggOpus => "Ogg Opus",
            Kind::WebM => "WebM",
            Kind::Mp4 => "MP4",
            Kind::Adts => "AAC",
        }
    }
}

/// What a file's first bytes say it is (MP3 and ADTS also by their first frame's sync: a raw
/// MPEG stream has no other header).
pub fn sniff(bytes: &[u8], name: &str) -> Option<Kind> {
    let at = |i: usize, s: &[u8]| bytes.get(i..i + s.len()) == Some(s);
    if (at(0, b"RIFF") || at(0, b"RF64")) && at(8, b"WAVE") {
        return Some(Kind::Wav);
    }
    if at(0, b"FORM") && (at(8, b"AIFF") || at(8, b"AIFC")) {
        return Some(Kind::Aiff);
    }
    if at(0, b"fLaC") {
        return Some(Kind::Flac);
    }
    if at(0, b"OggS") {
        // The first page holds the identification header alone: Opus's or Vorbis's.
        let head = bytes.get(..bytes.len().min(256)).unwrap_or(&[]);
        if head.windows(8).any(|w| w == b"OpusHead") {
            return Some(Kind::OggOpus);
        }
        return Some(Kind::Ogg);
    }
    if at(0, &[0x1a, 0x45, 0xdf, 0xa3]) {
        return Some(Kind::WebM);
    }
    if at(4, b"ftyp")
        || at(4, b"moov")
        || at(4, b"free") && bytes.len() > 16 && mp4::looks_like(bytes)
    {
        return Some(Kind::Mp4);
    }
    if at(0, b"ID3") {
        return Some(Kind::Mp3);
    }
    if bytes.len() > 2 && bytes[0] == 0xff && bytes[1] & 0xf6 == 0xf0 {
        // 12 sync bits and layer 00: ADTS (an MPEG audio frame never has layer 00).
        return Some(Kind::Adts);
    }
    let mpeg_sync = bytes.len() > 2 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0;
    let lower = name.to_ascii_lowercase();
    if mpeg_sync && (lower.ends_with(".mp3") || !lower.contains('.')) {
        return Some(Kind::Mp3);
    }
    None
}

/// What the file is, in words, for a note that it can't be read.
pub fn describe(bytes: &[u8], mime: &str) -> String {
    if let Some(k) = sniff(bytes, "") {
        return format!("a {} file", k.name());
    }
    let mime = mime.split(';').next().unwrap_or("").trim();
    if mime.is_empty() {
        "a file of a kind not known".into()
    } else {
        format!("a file of type {mime}")
    }
}

/// A file decoded to 48 kHz stereo (one channel doubled; past two, the first two). `name`
/// (or a mime type) only helps tell a raw MP3 stream; everything else goes by its bytes.
pub fn decode(bytes: &[u8], name: &str) -> Result<Audio, String> {
    let kind = sniff(bytes, name).ok_or_else(|| {
        format!(
            "{} isn't audio Ripple reads (WAV, AIFF, FLAC, MP3, Ogg, Opus, WebM, M4A/MP4, AAC)",
            describe(bytes, name)
        )
    })?;
    decode_kind(bytes, kind)
}

/// A file of a known kind decoded to 48 kHz stereo.
pub fn decode_kind(bytes: &[u8], kind: Kind) -> Result<Audio, String> {
    let a = match kind {
        Kind::Wav => crate::media::decode_wav(bytes),
        Kind::Aiff => aiff::decode(bytes),
        Kind::Flac => codecs::flac(bytes),
        Kind::Mp3 => codecs::mp3(bytes),
        Kind::Ogg => codecs::ogg_vorbis(bytes),
        Kind::OggOpus => codecs::ogg_opus(bytes),
        Kind::WebM => webm::decode(bytes),
        Kind::Mp4 => mp4::decode(bytes),
        Kind::Adts => codecs::adts(bytes),
    };
    a.map_err(|e| format!("the {} file can't be read: {e}", kind.name()))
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

/// `x` (interleaved, `channels`) with `skip` frames off the front and at most `keep` frames
/// kept after that (an encoder's delay and padding).
pub(crate) fn trim(x: &mut Vec<f32>, channels: usize, skip: usize, keep: Option<usize>) {
    let skip = (skip * channels).min(x.len());
    x.drain(..skip);
    if let Some(k) = keep {
        x.truncate(k.saturating_mul(channels));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_told_by_their_first_bytes() {
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVEfmt ", "x"), Some(Kind::Wav));
        assert_eq!(sniff(b"FORM\0\0\0\0AIFFCOMM", "x"), Some(Kind::Aiff));
        assert_eq!(sniff(b"fLaC\0\0\0\x22", "x"), Some(Kind::Flac));
        assert_eq!(sniff(b"ID3\x03\0\0\0\0\0\0", "x"), Some(Kind::Mp3));
        assert_eq!(sniff(&[0xff, 0xfb, 0x90, 0x00], "a.mp3"), Some(Kind::Mp3));
        assert_eq!(
            sniff(&[0xff, 0xfb, 0x90, 0x00], "audio/mpeg"),
            Some(Kind::Mp3)
        );
        assert_eq!(sniff(&[0xff, 0xf1, 0x50, 0x80], "x"), Some(Kind::Adts));
        assert_eq!(sniff(b"OggS\0\0", "a.ogg"), Some(Kind::Ogg));
        assert_eq!(
            sniff(&[0x1a, 0x45, 0xdf, 0xa3, 0x9f], "x"),
            Some(Kind::WebM)
        );
        assert_eq!(sniff(b"\0\0\0\x20ftypM4A ", "a.m4a"), Some(Kind::Mp4));
        assert_eq!(sniff(b"hello", "a.txt"), None);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n", "image/png"), None);
    }

    #[test]
    fn a_file_not_read_says_what_it_is() {
        let e = decode(b"\x89PNG\r\n\x1a\n....", "image/png").unwrap_err();
        assert!(e.contains("image/png") && e.contains("isn't audio"), "{e}");
        let e = decode(b"fLaC\0\0\0\x22broken", "audio/flac").unwrap_err();
        assert!(e.starts_with("the FLAC file can't be read"), "{e}");
    }

    #[test]
    fn trim_takes_the_delay_and_the_padding_off() {
        let mut x: Vec<f32> = (0..20).map(|i| i as f32).collect();
        trim(&mut x, 2, 3, Some(4));
        assert_eq!(x, vec![6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0]);
        let mut y = vec![1.0; 4];
        trim(&mut y, 1, 9, None);
        assert!(y.is_empty());
    }
}
