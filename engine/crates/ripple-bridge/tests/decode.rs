//! Every audio kind a song can hold, read to 48 kHz (N7d). The fixtures in `fixtures/media`
//! are half a second of two tones (ffmpeg's `sine` is 1/8 of full scale: left 440 Hz at
//! 1/16, right 660 Hz at 1/32; mono: 440 Hz at 1/16), made by ffmpeg:
//!
//! ```text
//! L=sine=f=440:r=44100:d=0.5  R=sine=f=660:r=44100:d=0.5  (48000 for the Opus ones)
//! -filter_complex "[0:a]volume=0.5[l];[1:a]volume=0.25[r];[l][r]join=inputs=2:channel_layout=stereo"
//! tone.flac        -c:a flac -sample_fmt s16
//! tone.mp3         -c:a libmp3lame -b:a 64k
//! tone.ogg         -c:a libvorbis -q:a 0
//! tone.opus        -c:a libopus -b:a 48k                       (Ogg Opus: Firefox's memos)
//! tone.webm        -c:a libopus -b:a 48k                       (Chrome's memos)
//! tone-mono-live.webm  mono, -b:a 32k -live 1 -cluster_time_limit 100
//! tone-vorbis.webm -c:a libvorbis -q:a 0
//! tone.m4a         -c:a aac -b:a 128k                          (iTunes, Safari's memos)
//! tone-frag.mp4    -c:a aac -b:a 128k -movflags frag_keyframe+empty_moov+default_base_moof -frag_duration 100000
//! tone.aac         -c:a aac -b:a 128k (ADTS)
//! tone-opus.mp4    -c:a libopus -b:a 48k
//! ```

mod common;
use ripple_bridge::decode::{self, Kind};
use ripple_bridge::media;
use ripple_bridge::Audio;
use ripple_bridge::EngineBridge;

fn fixture(name: &str) -> Vec<u8> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/media")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The RMS and the rising zero crossings per second of `x`, away from its edges.
fn level_and_pitch(x: &[f32]) -> (f64, f64) {
    let mid = &x[x.len() / 5..x.len() * 4 / 5];
    let rms = (mid.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / mid.len() as f64).sqrt();
    let ups = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    (rms, ups as f64 * 48_000.0 / mid.len() as f64)
}

/// The tones' peaks.
const LEFT: f64 = 0.0625;
const RIGHT: f64 = 0.031_25;

fn assert_tone(a: &Audio, what: &str, stereo: bool, tolerance_s: f64) {
    let secs = a.frames() as f64 / 48_000.0;
    assert!((secs - 0.5).abs() <= tolerance_s, "{what}: {secs} s");
    let (rms, hz) = level_and_pitch(&a.left);
    assert!(
        (rms / (LEFT / 2f64.sqrt()) - 1.0).abs() < 0.06,
        "{what}: left rms {rms}"
    );
    assert!((hz - 440.0).abs() < 6.0, "{what}: left {hz} Hz");
    let (rms, hz) = level_and_pitch(&a.right);
    if stereo {
        assert!(
            (rms / (RIGHT / 2f64.sqrt()) - 1.0).abs() < 0.06,
            "{what}: right rms {rms}"
        );
        assert!((hz - 660.0).abs() < 6.0, "{what}: right {hz} Hz");
    } else {
        assert_eq!(a.left, a.right, "{what}: mono is doubled");
    }
}

fn check(name: &str, mime: &str, kind: Kind, stereo: bool, tolerance_s: f64) {
    let b = fixture(name);
    assert_eq!(decode::sniff(&b, mime), Some(kind), "{name}");
    // Through the bridge's own entry point: what the engine plays.
    let a = media::decode(&b, mime).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_tone(&a, name, stereo, tolerance_s);
}

#[test]
fn flac_is_read() {
    check("tone.flac", "audio/flac", Kind::Flac, true, 0.001);
}

#[test]
fn mp3_is_read() {
    // MP3 keeps its encoder delay and padding (as the browser's decoder does).
    check("tone.mp3", "audio/mpeg", Kind::Mp3, true, 0.08);
}

#[test]
fn ogg_vorbis_is_read() {
    check("tone.ogg", "audio/ogg", Kind::Ogg, true, 0.001);
}

#[test]
fn ogg_opus_is_read_with_its_delay_and_padding_off() {
    check(
        "tone.opus",
        "audio/ogg;codecs=opus",
        Kind::OggOpus,
        true,
        0.001,
    );
}

#[test]
fn webm_opus_is_read_with_its_delay_and_padding_off() {
    check(
        "tone.webm",
        "audio/webm;codecs=opus",
        Kind::WebM,
        true,
        0.001,
    );
}

#[test]
fn webm_vorbis_is_read() {
    check("tone-vorbis.webm", "audio/webm", Kind::WebM, true, 0.01);
}

#[test]
fn m4a_aac_is_read_with_its_edit_list() {
    check("tone.m4a", "audio/mp4", Kind::Mp4, true, 0.001);
}

#[test]
fn fragmented_mp4_aac_is_read() {
    // Safari's MediaRecorder writes fragments; this one has no edit list to trim by.
    check("tone-frag.mp4", "audio/mp4", Kind::Mp4, true, 0.05);
}

#[test]
fn mp4_opus_is_read() {
    check(
        "tone-opus.mp4",
        "audio/mp4;codecs=opus",
        Kind::Mp4,
        true,
        0.001,
    );
}

#[test]
fn adts_aac_is_read() {
    check("tone.aac", "audio/aac", Kind::Adts, true, 0.05);
}

/// The file with each Segment and Cluster size rewritten as unknown (all ones, the same
/// width): what a browser's MediaRecorder streams out.
fn unknown_sizes(mut b: Vec<u8>) -> Vec<u8> {
    let ids: [&[u8]; 2] = [&[0x18, 0x53, 0x80, 0x67], &[0x1f, 0x43, 0xb6, 0x75]];
    let mut at = 0;
    let mut n = 0;
    while at + 5 < b.len() {
        if ids.iter().any(|id| b[at..].starts_with(id)) {
            let s = at + 4;
            let len = b[s].leading_zeros() as usize + 1;
            if len <= 8 && s + len <= b.len() {
                b[s] = 0xff >> (len - 1);
                for x in &mut b[s + 1..s + len] {
                    *x = 0xff;
                }
                n += 1;
            }
            at = s + len;
        } else {
            at += 1;
        }
    }
    assert!(n >= 2, "segment and clusters found");
    b
}

#[test]
fn a_streamed_webm_with_unknown_sizes_is_read() {
    let b = unknown_sizes(fixture("tone-mono-live.webm"));
    let a = media::decode(&b, "audio/webm").unwrap();
    assert_tone(&a, "live webm", false, 0.03);
    let b = unknown_sizes(fixture("tone.webm"));
    let a = media::decode(&b, "audio/webm").unwrap();
    assert_tone(&a, "webm, unknown sizes", true, 0.001);
}

#[test]
fn a_recording_cut_short_still_reads_what_is_there() {
    let b = fixture("tone.webm");
    let a = media::decode(&b[..b.len() * 3 / 4], "audio/webm").unwrap();
    assert!(a.frames() > 12_000 && a.frames() < 24_000, "{}", a.frames());
}

#[test]
fn files_that_cant_be_read_say_why() {
    let e = media::decode(b"\0\0\0\x20ftypM4A \0\0\0\0", "audio/mp4").unwrap_err();
    assert!(e.starts_with("the MP4 file can't be read"), "{e}");
    let e = media::decode(b"just text", "text/plain").unwrap_err();
    assert!(e.contains("text/plain") && e.contains("isn't audio"), "{e}");
}

/// The demo song with the files of recordings `ids` replaced by `bytes` of type `mime`.
fn demo_with(ids: &[&str], bytes: &[u8], mime: &str) -> ripple_song::Song {
    use ripple_song::Value;
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../core/samples/demo.briktion"
    );
    let mut v = ripple_song::json::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let files = v
        .as_obj_mut()
        .and_then(|o| o.get_mut("files"))
        .and_then(Value::as_obj_mut)
        .unwrap();
    for id in ids {
        let mut e = ripple_song::Obj::new();
        e.insert("mime", Value::from(mime));
        e.insert("data", Value::from(b64(bytes).as_str()));
        files.insert(*id, Value::Obj(e));
    }
    ripple_bridge::registry::install();
    ripple_song::Song::open(&v.to_json(), 1_765_000_000_000.0, 7).unwrap()
}

/// Standard base64, as the song keeps its files.
fn b64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn a_song_whose_recordings_are_memos_plays_whole_on_the_bridge() {
    // Every recording of the demo as another kind: nothing is skipped, and it's heard.
    for (name, mime) in [
        ("tone.webm", "audio/webm;codecs=opus"),
        ("tone.m4a", "audio/mp4"),
        ("tone.mp3", "audio/mpeg"),
    ] {
        let b = fixture(name);
        assert_eq!(media::base64(&b64(&b)).unwrap(), b);
        let song = demo_with(&["m-kick", "m-bass", "m-pad", "m-idea"], &b, mime);
        let mut br = common::manual();
        br.open_song(&song);
        assert!(br.skipped().is_empty(), "{name}: {:?}", br.skipped());
        let out = common::play_from_start(&mut br, 48_000 * 2);
        assert!(common::rms(&out.left) > 1e-3, "{name}: heard");
    }
}

#[test]
fn a_recording_the_bridge_cant_read_is_listed_as_not_played() {
    let song = demo_with(&["m-kick"], b"\0\0\0\x20ftypM4A \0\0\0\0cut", "audio/mp4");
    let mut br = common::manual();
    br.open_song(&song);
    let s = br.skipped();
    assert!(
        s.iter()
            .any(|x| x.starts_with("the MP4 file can't be read")),
        "{s:?}"
    );
}
