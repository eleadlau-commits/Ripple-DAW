//! Audio files brought into a song (N7a; N7d every kind the page reads): WAV of any rate and
//! depth, AIFF and AIFF-C, FLAC, MP3, Ogg Vorbis and Opus, WebM (Opus, Vorbis), MP4/M4A (AAC,
//! Opus) and ADTS AAC, decoded by ripple-bridge's [`ripple_bridge::decode`] and converted on the
//! way in to the standard setup's 48 kHz 32-bit float WAV (CLAUDE.md: "imports converted, the
//! converted file is kept"). The song keeps the converted file (`setFile`, `audio/wav`); a save
//! writes it into the project's `Media/` folder. The browser, drops (on the arrangement, the
//! browser, a Drum Rack's pad) and Add audio files (Ctrl+I) all come through [`convert`]; a
//! song opened with files in other formats (the page keeps imports as they came; Flowstate's
//! voice memos are WebM/Opus or MP4/AAC) comes through [`convert_song`].

pub use ripple_bridge::decode::aiff::{decode as decode_aiff, extended};
pub use ripple_bridge::decode::{from_interleaved, sniff, Kind, RATE};
use ripple_bridge::media::Audio;
use ripple_song::{Obj, Song, Value};

/// Whether this build reads the file (by its first bytes and name).
pub fn readable(bytes: &[u8], name: &str) -> bool {
    sniff(bytes, name).is_some()
}

/// Why a file isn't read, for the status line.
pub fn unreadable(name: &str) -> String {
    format!("{name}: only WAV, AIFF, FLAC, MP3, Ogg (Vorbis, Opus), WebM, M4A/MP4 and AAC files can be imported (convert it to one of those first)")
}

/// A file decoded to 48 kHz stereo (one channel doubled; past two, the first two).
pub fn decode(bytes: &[u8], name: &str) -> Result<Audio, String> {
    match sniff(bytes, name) {
        Some(k) => ripple_bridge::decode::decode_kind(bytes, k),
        None => Err(unreadable(name)),
    }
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
    Ok(Converted {
        wav: wav_of(&audio),
        audio,
        kind,
    })
}

/// The project's WAV of `audio`: 48 kHz 32-bit float, mono kept mono.
pub fn wav_of(audio: &Audio) -> Vec<u8> {
    if audio.left == audio.right {
        crate::clips::peaks::wav_f32(RATE, &[&audio.left])
    } else {
        crate::clips::peaks::wav_f32(RATE, &[&audio.left, &audio.right])
    }
}

/// What [`convert_song`] did.
#[derive(Debug, Default, PartialEq)]
pub struct SongConversion {
    /// The kinds converted (one entry per file).
    pub converted: Vec<Kind>,
    /// Files whose converted WAV was in the project's `Media/` folder already.
    pub reused: usize,
    /// Audio files that couldn't be read: (media id, why).
    pub failed: Vec<(String, String)>,
}

impl SongConversion {
    /// The status line's note ("" when nothing was converted or failed).
    pub fn note(&self) -> String {
        let mut parts = Vec::new();
        if !self.converted.is_empty() {
            let mut kinds: Vec<&str> = self.converted.iter().map(|k| k.name()).collect();
            kinds.sort_unstable();
            kinds.dedup();
            let n = self.converted.len();
            parts.push(format!(
                "converted {n} recording{} ({}) to 48 kHz WAV",
                if n == 1 { "" } else { "s" },
                kinds.join(", ")
            ));
        }
        if !self.failed.is_empty() {
            let n = self.failed.len();
            parts.push(format!(
                "{n} recording{} can't be played: {}",
                if n == 1 { "" } else { "s" },
                self.failed
                    .iter()
                    .map(|(id, why)| format!("{id} ({why})"))
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }
        parts.join("; ")
    }
}

/// The song's audio files that aren't WAV (MP3, FLAC, Ogg, AIFF, M4A as the page imported
/// them; Flowstate's WebM/Opus and MP4/AAC voice memos), converted in place to 48 kHz 32-bit
/// float WAV under the same media id, so every clip, take and slot that names it plays it
/// unchanged (no saved field changes: the file entry becomes `{ mime: "audio/wav", data }`, as
/// an import makes it). A WAV plays as it is. Not an undo step: it is the song as it opens.
/// With `project` (the song's project folder) the converted file is kept in its `Media/`
/// folder at once (`<id>.wav`) and found there the next time, so a song is converted once; a
/// save then writes the song file's entry as that file. Files that aren't audio (pictures) are
/// left alone; audio that can't be read is left as it is and listed.
pub fn convert_song(song: &mut Song, project: Option<&std::path::Path>) -> SongConversion {
    let mut out = SongConversion::default();
    let Some(files) = song.files().as_obj() else {
        return out;
    };
    let mut ids: Vec<String> = files.keys().cloned().collect();
    ids.sort_unstable();
    let mut sets: Vec<(String, Vec<u8>)> = Vec::new();
    for id in ids {
        let Some(f) = files.get(&id) else { continue };
        let mime = f
            .get("mime")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let Some(data) = f.get("data").and_then(Value::as_str) else {
            continue;
        };
        // A WAV (most of a song's files) is told by its first bytes, without decoding it all.
        let head = data.get(..data.len().min(64)).unwrap_or("");
        if ripple_bridge::media::base64(head).is_some_and(|h| sniff(&h, &mime) == Some(Kind::Wav)) {
            continue;
        }
        let Some(bytes) = ripple_bridge::media::base64(data) else {
            continue;
        };
        let kind = match sniff(&bytes, &mime) {
            // WAV plays as it is (the engine converts its rate as the page's decoder does);
            // a wavetable's WAV must keep its cycles as written.
            Some(Kind::Wav) => continue,
            Some(k) => k,
            None => {
                if mime.starts_with("audio/") || mime.starts_with("video/") {
                    let why = ripple_bridge::decode::decode(&bytes, &mime)
                        .err()
                        .unwrap_or_default();
                    out.failed.push((id, why));
                }
                continue;
            }
        };
        if let Some(w) = project.and_then(|d| kept_wav(d, &id)) {
            sets.push((id, w));
            out.reused += 1;
            out.converted.push(kind);
            continue;
        }
        match ripple_bridge::decode::decode_kind(&bytes, kind) {
            Ok(a) if a.frames() > 0 => {
                let wav = wav_of(&a);
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(d) = project {
                    keep_wav(d, &id, &wav);
                }
                sets.push((id, wav));
                out.converted.push(kind);
            }
            Ok(_) => out
                .failed
                .push((id, format!("the {} file has no audio in it", kind.name()))),
            Err(e) => out.failed.push((id, e)),
        }
    }
    if sets.is_empty() {
        return out;
    }
    let cmds: Vec<Value> = sets
        .into_iter()
        .map(|(id, wav)| {
            let mut file = Obj::new();
            file.insert("mime", Value::from("audio/wav"));
            file.insert("data", Value::from(crate::devices::plugin::base64(&wav)));
            let mut c = Obj::new();
            c.insert("cmd", Value::from("setFile"));
            c.insert("media", Value::from(id.as_str()));
            c.insert("file", Value::Obj(file));
            Value::Obj(c)
        })
        .collect();
    for c in &cmds {
        if let Err(e) = song.apply_quiet(c) {
            out.failed.push(("a file".into(), e.to_string()));
        }
    }
    out
}

/// Whether a WAV is the project's kind already: 48 kHz, 32-bit float.
// (The browser keeps no project folder.)
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn is_project_wav(b: &[u8]) -> bool {
    let mut at = 12;
    while at + 8 <= b.len() {
        let size = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap_or([0; 4])) as usize;
        if &b[at..at + 4] == b"fmt " && at + 24 <= b.len() {
            let f = &b[at + 8..];
            let mut code = u16::from_le_bytes([f[0], f[1]]);
            if code == 0xfffe && f.len() >= 26 {
                code = u16::from_le_bytes([f[24], f[25]]);
            }
            let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
            let depth = u16::from_le_bytes([f[14], f[15]]);
            return code == 3 && depth == 32 && rate == RATE;
        }
        at += 8 + size + (size & 1);
    }
    false
}

/// The converted WAV kept for `id` in the project's `Media/` folder, if it is one.
fn kept_wav(dir: &std::path::Path, id: &str) -> Option<Vec<u8>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let p = dir
            .join(ripple_native::project::MEDIA)
            .join(ripple_native::project::media_name(id, "audio/wav"));
        let b = std::fs::read(p).ok()?;
        is_project_wav(&b).then_some(b)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (dir, id);
        None
    }
}

/// Keeps a converted WAV in the project's `Media/` folder (written beside and moved over, so
/// it is never half there). A failure only means it's converted again next time.
#[cfg(not(target_arch = "wasm32"))]
fn keep_wav(dir: &std::path::Path, id: &str, wav: &[u8]) {
    let media = dir.join(ripple_native::project::MEDIA);
    let path = media.join(ripple_native::project::media_name(id, "audio/wav"));
    let tmp = path.with_extension("wav.part");
    let _ = std::fs::create_dir_all(&media)
        .and_then(|_| std::fs::write(&tmp, wav))
        .and_then(|_| std::fs::rename(&tmp, &path));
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
        assert_eq!(sniff(b"\0\0\0\x20ftypM4A ", "a.m4a"), Some(Kind::Mp4));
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
