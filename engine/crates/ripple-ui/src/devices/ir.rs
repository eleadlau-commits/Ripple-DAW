//! A Hybrid Reverb's own impulse response (devices4.js withUserIr): in space "User" the
//! reverb plays a file of the person's own as its convolution. "IR" on the card's head loads
//! one (WAV, AIFF, FLAC, MP3, Ogg..., converted to the project's 48 kHz float WAV and kept in
//! the song), one undo step: `setFile` and `setDevice { space: "user", ir, irName }`.

use super::model::{command, n, obj, s};
use ripple_song::Value;

/// Whether a Hybrid Reverb plays an impulse response of its own, and its name.
pub fn of(d: &Value) -> Option<String> {
    let ir = d
        .get("ir")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())?;
    let name = d.get("irName").and_then(Value::as_str).unwrap_or("");
    Some(if name.is_empty() {
        ir.to_string()
    } else {
        name.to_string()
    })
}

/// What the IR button says when hovered.
pub fn tooltip(d: &Value) -> String {
    match of(d) {
        Some(name) => format!("Replace the impulse response ({name}): a file of your own, kept in the song"),
        None => "Load an impulse response: a file of your own (WAV or any audio file), kept in the song and played as the Hybrid Reverb's convolution".into(),
    }
}

/// The commands that keep `wav` (the converted file) as media `media` and set the reverb `id`
/// on `lane` to play it: one undo step.
pub fn load(lane: usize, id: &str, media: &str, name: &str, wav: &[u8]) -> Value {
    let label = "Load impulse response";
    let file = command(
        "setFile",
        label,
        vec![
            ("media", s(media)),
            (
                "file",
                obj(vec![
                    ("mime", s("audio/wav")),
                    ("data", s(&super::plugin::base64(wav))),
                ]),
            ),
        ],
    );
    let name: String = name.chars().take(80).collect();
    let set = command(
        "setDevice",
        label,
        vec![
            ("lane", n(lane as f64)),
            ("id", s(id)),
            (
                "changes",
                obj(vec![
                    ("space", s("user")),
                    ("ir", s(media)),
                    ("irName", s(&name)),
                ]),
            ),
        ],
    );
    command("batch", label, vec![("cmds", Value::Arr(vec![file, set]))])
}

/// The file the person picks (the system's Open window, Windows), as the commands that load
/// it (or why it can't be read).
#[cfg(not(windows))]
pub fn pick(_lane: usize, _id: &str) -> Option<Result<Value, String>> {
    Some(Err(
        "Loading an impulse response needs the Open window of the Windows app".into(),
    ))
}

/// The file the person picks (the system's Open window), as the commands that load it (or why
/// it can't be read).
#[cfg(windows)]
pub fn pick(lane: usize, id: &str) -> Option<Result<Value, String>> {
    let path = rfd::FileDialog::new()
        .set_title("Load impulse response")
        .add_filter(
            "Audio",
            &[
                "wav", "aif", "aiff", "flac", "mp3", "ogg", "opus", "m4a", "mp4", "aac", "webm",
            ],
        )
        .pick_file()?;
    let file = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("impulse.wav")
        .to_string();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Impulse response")
        .to_string();
    Some(
        std::fs::read(&path)
            .map_err(|e| format!("{file}: {e}"))
            .and_then(|b| crate::import::convert(&b, &file))
            .map(|c| load(lane, id, &media_id(), &stem, &c.wav)),
    )
}

/// A new media id (the page's `newId('m')`).
#[cfg(windows)]
fn media_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let k = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    format!("m{t:x}i{k:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_impulse_response_loads_as_one_step() {
        let c = load(2, "hybrid", "m1", "Hall", b"RIFF....WAVE");
        assert_eq!(c.get("cmd").and_then(Value::as_str), Some("batch"));
        let cmds = c.get("cmds").and_then(Value::as_arr).unwrap();
        assert_eq!(cmds[0].get("cmd").and_then(Value::as_str), Some("setFile"));
        let ch = cmds[1].get("changes").unwrap();
        assert_eq!(ch.get("ir").and_then(Value::as_str), Some("m1"));
        assert_eq!(ch.get("space").and_then(Value::as_str), Some("user"));
        let d = ripple_song::json::parse(r#"{"kind":"hybrid","ir":"m1","irName":"Hall"}"#).unwrap();
        assert_eq!(of(&d).as_deref(), Some("Hall"));
        assert!(tooltip(&d).contains("Hall"));
        assert_eq!(
            of(&ripple_song::json::parse(r#"{"kind":"hybrid"}"#).unwrap()),
            None
        );
    }
}
