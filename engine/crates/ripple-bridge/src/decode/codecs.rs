//! The codecs, each behind one small function: FLAC (claxon), MP3 (nanomp3), Vorbis (lewton),
//! Opus (opus-pure) and AAC (rusty_aac). The containers that carry them (WebM, MP4) hand their
//! packets to the packet-level decoders here.

use super::{from_interleaved, trim};
use crate::media::Audio;

pub fn flac(b: &[u8]) -> Result<Audio, String> {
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

pub fn mp3(b: &[u8]) -> Result<Audio, String> {
    let (x, channels, rate) = mp3_samples(b)?;
    from_interleaved(&x, channels, rate)
}

/// MPEG audio frames (a file, or MP3 packets out of an MP4) as interleaved samples.
pub fn mp3_samples(b: &[u8]) -> Result<(Vec<f32>, usize, u32), String> {
    let d = nanomp3::decode_all::<f32>(b);
    let channels = match d.channels {
        Some(c) => c.num() as usize,
        None if d.samples.is_empty() => return Err("no MP3 frames found".into()),
        None => 2,
    };
    Ok((d.samples, channels, d.sample_rate))
}

/// Ogg Vorbis (lewton), any rate and channel count.
pub fn ogg_vorbis(bytes: &[u8]) -> Result<Audio, String> {
    use lewton::inside_ogg::OggStreamReader;
    use lewton::samples::InterleavedSamples;
    let mut r = OggStreamReader::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("not an Ogg Vorbis stream ({e})"))?;
    let channels = r.ident_hdr.audio_channels as usize;
    let rate = r.ident_hdr.audio_sample_rate;
    let mut x: Vec<f32> = Vec::new();
    while let Some(p) = r
        .read_dec_packet_generic::<InterleavedSamples<f32>>()
        .map_err(|e| format!("the stream is damaged ({e})"))?
    {
        x.extend_from_slice(&p.samples);
    }
    from_interleaved(&x, channels, rate)
}

/// Ogg Opus (opus-pure's reader): the pre-skip and the end trim taken off, the header's
/// output gain applied, at 48 kHz.
pub fn ogg_opus(bytes: &[u8]) -> Result<Audio, String> {
    use opus_pure::{OggOpusReader, Trim, MAX_PACKET_SAMPLES};
    let mut reader = OggOpusReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let channels = reader.head().channel_count as usize;
    if !(1..=2).contains(&channels) {
        return Err(format!(
            "{channels}-channel Opus isn't read (mono and stereo are)"
        ));
    }
    let mut decoder = reader
        .head()
        .decoder(super::RATE as i32)
        .map_err(|e| e.to_string())?;
    let mut trim =
        Trim::new(reader.head(), super::RATE as i32, channels).map_err(|e| e.to_string())?;
    let mut block = vec![0.0f32; MAX_PACKET_SAMPLES * channels];
    let mut x = Vec::new();
    for packet in reader.packets() {
        let packet = packet.map_err(|e| e.to_string())?;
        let n = decoder
            .decode(&packet.data, MAX_PACKET_SAMPLES, &mut block)
            .map_err(|e| e.to_string())?;
        x.extend_from_slice(trim.keep(&packet, &block[..n * channels]));
    }
    if x.is_empty() {
        return Err("no Opus audio in it".into());
    }
    from_interleaved(&x, channels, super::RATE)
}

/// Opus's identification header (RFC 7845 5.1; Matroska's CodecPrivate for A_OPUS).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpusHead {
    pub channels: usize,
    pub pre_skip: usize,
    /// Output gain in Q7.8 dB.
    pub gain_q8: i16,
}

impl OpusHead {
    pub fn parse(b: &[u8]) -> Option<OpusHead> {
        if b.len() < 19 || &b[..8] != b"OpusHead" {
            return None;
        }
        Some(OpusHead {
            channels: b[9] as usize,
            pre_skip: u16::from_le_bytes([b[10], b[11]]) as usize,
            gain_q8: i16::from_le_bytes([b[16], b[17]]),
        })
    }
}

/// Raw Opus packets (from WebM or MP4) at 48 kHz, interleaved: `skip` frames off the front
/// (the pre-skip), at most `keep` frames after it.
pub fn opus_packets<'a>(
    packets: impl IntoIterator<Item = &'a [u8]>,
    channels: usize,
    gain_q8: i16,
    skip: usize,
    keep: Option<usize>,
) -> Result<Vec<f32>, String> {
    use opus_pure::{OpusDecoder, MAX_PACKET_SAMPLES};
    if !(1..=2).contains(&channels) {
        return Err(format!(
            "{channels}-channel Opus isn't read (mono and stereo are)"
        ));
    }
    let mut d = OpusDecoder::new(super::RATE as i32, channels).map_err(|e| e.to_string())?;
    let mut block = vec![0.0f32; MAX_PACKET_SAMPLES * channels];
    let mut x = Vec::new();
    for p in packets {
        let n = d
            .decode(p, MAX_PACKET_SAMPLES, &mut block)
            .map_err(|e| format!("a damaged Opus packet ({e})"))?;
        x.extend_from_slice(&block[..n * channels]);
    }
    if gain_q8 != 0 {
        let g = 10f32.powf(gain_q8 as f32 / 256.0 / 20.0);
        x.iter_mut().for_each(|v| *v *= g);
    }
    trim(&mut x, channels, skip, keep);
    if x.is_empty() {
        return Err("no Opus audio in it".into());
    }
    Ok(x)
}

/// Raw Vorbis packets (from WebM): the three headers, then the audio.
pub fn vorbis_packets<'a>(
    headers: [&[u8]; 3],
    packets: impl IntoIterator<Item = &'a [u8]>,
) -> Result<(Vec<f32>, usize, u32), String> {
    use lewton::audio::{read_audio_packet_generic, PreviousWindowRight};
    use lewton::header::{read_header_ident, read_header_setup};
    use lewton::samples::InterleavedSamples;
    let ident = read_header_ident(headers[0]).map_err(|e| format!("a bad Vorbis header ({e})"))?;
    let setup = read_header_setup(
        headers[2],
        ident.audio_channels,
        (ident.blocksize_0, ident.blocksize_1),
    )
    .map_err(|e| format!("a bad Vorbis header ({e})"))?;
    let mut pwr = PreviousWindowRight::new();
    let mut x = Vec::new();
    for p in packets {
        let s: InterleavedSamples<f32> = read_audio_packet_generic(&ident, &setup, p, &mut pwr)
            .map_err(|e| format!("a damaged Vorbis packet ({e})"))?;
        x.extend_from_slice(&s.samples);
    }
    Ok((x, ident.audio_channels as usize, ident.audio_sample_rate))
}

/// AAC access units (from MP4 or Matroska) with their AudioSpecificConfig: interleaved
/// samples, channels and the output rate (twice the core rate for HE-AAC).
pub fn aac_packets<'a>(
    config: &[u8],
    packets: impl IntoIterator<Item = &'a [u8]>,
) -> Result<(Vec<f32>, usize, u32), String> {
    let mut d = rusty_aac::AacDecoder::with_config_bytes(config)
        .map_err(|e| format!("an AAC configuration this can't read ({e})"))?;
    aac_run(&mut d, packets)
}

fn aac_run<'a>(
    d: &mut rusty_aac::AacDecoder,
    packets: impl IntoIterator<Item = &'a [u8]>,
) -> Result<(Vec<f32>, usize, u32), String> {
    let (mut x, mut channels, mut rate) = (Vec::new(), 0usize, 0u32);
    for p in packets {
        match d.decode(p, None) {
            Ok(f) => {
                if channels == 0 {
                    channels = f.channels as usize;
                    rate = f.sample_rate;
                }
                if f.channels as usize == channels {
                    x.extend_from_slice(&f.samples);
                }
            }
            Err(rusty_aac::Error::Again) => {}
            Err(e) => return Err(format!("a damaged AAC frame ({e})")),
        }
    }
    if channels == 0 {
        return Err("no AAC audio in it".into());
    }
    Ok((x, channels, rate))
}

/// A raw AAC stream of ADTS frames (`.aac`).
pub fn adts(b: &[u8]) -> Result<Audio, String> {
    let mut frames = Vec::new();
    let mut pos = 0;
    while pos + 7 <= b.len() {
        let Ok(h) = rusty_aac::parse_adts(&b[pos..]) else {
            break;
        };
        if h.frame_length < 7 || pos + h.frame_length > b.len() {
            break;
        }
        frames.push(&b[pos..pos + h.frame_length]);
        pos += h.frame_length;
    }
    if frames.is_empty() {
        return Err("no ADTS frames found".into());
    }
    let mut d = rusty_aac::AacDecoder::new();
    let (x, channels, rate) = aac_run(&mut d, frames)?;
    from_interleaved(&x, channels, rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_opus_header_reads() {
        let mut h = b"OpusHead".to_vec();
        h.extend([1, 2, 0x38, 0x01, 0x80, 0xbb, 0, 0, 0x00, 0x01, 0]);
        assert_eq!(
            OpusHead::parse(&h),
            Some(OpusHead {
                channels: 2,
                pre_skip: 312,
                gain_q8: 256
            })
        );
        assert_eq!(OpusHead::parse(b"OpusTags"), None);
    }
}
