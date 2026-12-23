//! N7d: a song whose audio isn't WAV (the page keeps MP3, FLAC, Ogg, AIFF and M4A as imported;
//! Flowstate's voice memos are WebM/Opus or MP4/AAC) plays in the native app: as it opens, each
//! such file becomes the project's 48 kHz 32-bit float WAV under the same media id, kept in the
//! project's Media folder, and a file that can't be read is named in the status line.

use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::bridge::NullBridge;
use ripple_ui::import::{convert_song, Kind};
use ripple_ui::Workspace;

fn fixture(name: &str) -> Vec<u8> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ripple-bridge/tests/fixtures/media")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn b64(b: &[u8]) -> String {
    ripple_ui::devices::plugin::base64(b)
}

/// The demo song's text with recording `id`'s file replaced by `bytes` of type `mime`.
fn demo_with(files: &[(&str, &[u8], &str)]) -> String {
    let mut v = parse(ripple_ui::open::DEMO).unwrap();
    let f = v
        .as_obj_mut()
        .unwrap()
        .get_mut("files")
        .unwrap()
        .as_obj_mut()
        .unwrap();
    for (id, bytes, mime) in files {
        let mut e = ripple_song::Obj::new();
        e.insert("mime", Value::from(*mime));
        e.insert("data", Value::from(b64(bytes)));
        f.insert(*id, Value::Obj(e));
    }
    v.to_json()
}

fn file_of(ws: &Workspace, id: &str) -> (String, Vec<u8>) {
    let f = ws.song().files().get(id).unwrap();
    let mime = f.get("mime").and_then(Value::as_str).unwrap().to_string();
    let data =
        ripple_bridge::media::base64(f.get("data").and_then(Value::as_str).unwrap()).unwrap();
    (mime, data)
}

/// A kept WAV: RIFF, format 3 (float), 32 bits, 48 kHz.
fn is_project_wav(w: &[u8]) -> bool {
    &w[0..4] == b"RIFF"
        && u16::from_le_bytes([w[20], w[21]]) == 3
        && u32::from_le_bytes([w[24], w[25], w[26], w[27]]) == 48_000
        && u16::from_le_bytes([w[34], w[35]]) == 32
}

#[test]
fn a_flowstate_memo_and_an_mp3_open_as_the_projects_wav() {
    let webm = fixture("tone.webm");
    let mp3 = fixture("tone.mp3");
    let text = demo_with(&[
        ("m-idea", &webm, "audio/webm;codecs=opus"),
        ("m-pad", &mp3, "audio/mpeg"),
    ]);
    let song = ripple_ui::open::open_text(&text).unwrap();
    let ws = Workspace::new(song, Box::new(NullBridge::default()));
    for id in ["m-idea", "m-pad"] {
        let (mime, data) = file_of(&ws, id);
        assert_eq!(mime, "audio/wav", "{id}");
        assert!(is_project_wav(&data), "{id}");
        let a = ripple_bridge::media::decode(&data, &mime).unwrap();
        assert!((a.frames() as f64 / 48_000.0 - 0.5).abs() < 0.08, "{id}");
    }
    // The WAVs it had stay as they were.
    let (mime, _) = file_of(&ws, "m-kick");
    assert_eq!(mime, "audio/wav");
    // Opening isn't an edit: nothing to undo, nothing unsaved.
    assert!(!ws.song().can_undo());
    assert!(!ws.dirty());
    let s = ws.status();
    assert!(
        s.contains("Converted 2 recordings (MP3, WebM) to 48 kHz WAV"),
        "{s}"
    );
}

#[test]
fn every_kind_converts() {
    for (name, mime, kind) in [
        ("tone.flac", "audio/flac", Kind::Flac),
        ("tone.ogg", "audio/ogg", Kind::Ogg),
        ("tone.opus", "audio/ogg", Kind::OggOpus),
        ("tone-mono-live.webm", "audio/webm", Kind::WebM),
        ("tone-vorbis.webm", "audio/webm", Kind::WebM),
        ("tone.m4a", "audio/mp4", Kind::Mp4),
        ("tone-frag.mp4", "audio/mp4", Kind::Mp4),
        ("tone-opus.mp4", "audio/mp4", Kind::Mp4),
        ("tone.aac", "audio/aac", Kind::Adts),
    ] {
        let b = fixture(name);
        let mut song = ripple_ui::open::open_text(&demo_with(&[("m-idea", &b, mime)])).unwrap();
        let c = convert_song(&mut song, None);
        assert_eq!(c.converted, vec![kind], "{name}");
        assert!(c.failed.is_empty(), "{name}: {:?}", c.failed);
    }
}

#[test]
fn a_file_that_cant_be_read_is_named_and_left_as_it_was() {
    let broken = b"\0\0\0\x20ftypM4A \0\0\0\0not really an mp4".to_vec();
    let text = demo_with(&[("m-idea", &broken, "audio/mp4")]);
    let song = ripple_ui::open::open_text(&text).unwrap();
    let ws = Workspace::new(song, Box::new(NullBridge::default()));
    let s = ws.status();
    assert!(
        s.contains("1 recording can't be played: m-idea (the MP4 file can't be read"),
        "{s}"
    );
    let (mime, data) = file_of(&ws, "m-idea");
    assert_eq!((mime.as_str(), data), ("audio/mp4", broken));
    // A kind not known at all says what it is.
    let text = demo_with(&[("m-idea", b"what is this", "audio/x-unknown")]);
    let ws = Workspace::new(
        ripple_ui::open::open_text(&text).unwrap(),
        Box::new(NullBridge::default()),
    );
    assert!(
        ws.status().contains("audio/x-unknown isn't audio"),
        "{}",
        ws.status()
    );
}

#[test]
fn a_projects_converted_file_is_kept_in_its_media_folder_and_used_again() {
    let dir = std::env::temp_dir().join(format!("ripple-n7d-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let m4a = fixture("tone.m4a");
    let text = demo_with(&[("m-idea", &m4a, "audio/mp4")]);
    // A project as the page's Save leaves it: the M4A in Media/ as it was imported.
    let target = ripple_native::project::plan(&dir.join("Memo song")).unwrap();
    ripple_native::project::save(&target.song, &text, None).unwrap();
    let media = target.song.dir.join("Media");
    assert!(media.join("m-idea.m4a").is_file());

    let mut ws = Workspace::demo();
    ws.open_file(&target.song.file).unwrap();
    assert!(
        ws.status().contains("Converted 1 recording (MP4)"),
        "{}",
        ws.status()
    );
    let kept = std::fs::read(media.join("m-idea.wav")).unwrap();
    assert!(is_project_wav(&kept));
    assert_eq!(file_of(&ws, "m-idea").1, kept);
    assert!(!ws.dirty());

    // Opened again, the kept file is used (not decoded again).
    let opened = ripple_native::project::open(&target.song.file).unwrap();
    let mut song = ripple_ui::open::open_text(&opened.text).unwrap();
    let c = convert_song(&mut song, Some(&target.song.dir));
    assert_eq!((c.converted.len(), c.reused), (1, 1));

    // A save writes the song's entry as the kept WAV (once: it's there already).
    ws.save_to(&target.song.file).unwrap();
    let saved: Value = parse(&std::fs::read_to_string(&target.song.file).unwrap()).unwrap();
    let entry = saved.get("files").and_then(|f| f.get("m-idea")).unwrap();
    assert_eq!(entry.get("mime").and_then(Value::as_str), Some("audio/wav"));
    assert_eq!(
        entry.get("path").and_then(Value::as_str),
        Some("Media/m-idea.wav")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
