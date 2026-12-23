//! The clip view's work that reads the whole recording, done off the UI thread (desktop: a
//! thread; the browser has none, so there it runs at once): Reverse (a reversed copy of the
//! recording kept with the song: arrange-ui.js reverse), Detect (the clip's tempo:
//! `ripple_engine::stretch::detect_tempo`, devices.js Detect) and Auto-warp (a warp marker on
//! every bar where its beats really are: `ripple_engine::autowarp::markers`, song.js
//! autoWarp). Each ends in the command it makes, which the view runs as one undo step.

use std::sync::Arc;

use ripple_song::{Obj, Song, Value};

use super::model::ClipInfo;
use crate::arrange::edit::batch;

/// A recording's audio at 48 kHz, as the engine decodes it.
pub struct Audio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// Where a recording's bytes are: in the song (base64, as saved) or its folder (desktop).
#[derive(Clone)]
pub enum Source {
    Bytes(Arc<[u8]>, String),
    #[cfg(not(target_arch = "wasm32"))]
    File(std::path::PathBuf),
}

/// Finds recording `media` in the song's files, else its folder's `<media>.media` or `.wav`.
pub fn source(song: &Song, folder: Option<&std::path::Path>, media: &str) -> Option<Source> {
    if let Some(f) = song.files().get(media) {
        if let Some(Value::Str(data)) = f.get("data") {
            let mime = f
                .get("mime")
                .and_then(Value::as_str)
                .unwrap_or("audio/wav")
                .to_string();
            return ripple_bridge::media::base64(data).map(|b| Source::Bytes(b.into(), mime));
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(dir) = folder {
        let stem = crate::clips::store::media_file_stem(media);
        for d in [dir.to_path_buf(), dir.join("Versions")] {
            for ext in ["media", "wav"] {
                let p = d.join(format!("{stem}.{ext}"));
                if p.is_file() {
                    return Some(Source::File(p));
                }
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = folder;
    None
}

/// Decodes a recording (at 48 kHz, stereo: a mono one twice).
pub fn decode(src: &Source) -> Result<Audio, String> {
    let a = match src {
        Source::Bytes(b, mime) => ripple_bridge::media::decode(b, mime)?,
        #[cfg(not(target_arch = "wasm32"))]
        Source::File(p) => {
            let b = std::fs::read(p).map_err(|e| format!("Couldn't read the recording: {e}"))?;
            ripple_bridge::media::decode(&b, "audio/wav")?
        }
    };
    Ok(Audio {
        left: a.left,
        right: a.right,
    })
}

/// What a job makes.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    /// A command to run (one undo step), with what the status line says.
    Apply(Value, String),
    /// Nothing to do, and why.
    Nothing(String),
    /// A recording's transients (its seconds; N7f: the ticks the clip view shows and snaps
    /// warp markers to).
    Hits(String, Vec<f64>),
}

/// What a job is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Reverse,
    Detect,
    AutoWarp,
    /// The recording's transients (N7f).
    Hits,
    /// Commit the groove: warp markers where it plays the transients (N7f; devices.js
    /// clipGroove's Commit).
    Commit,
}

impl Kind {
    pub fn busy_text(self) -> &'static str {
        match self {
            Kind::Reverse => "Reversing…",
            Kind::Detect => "Finding the tempo…",
            Kind::AutoWarp => "Warping…",
            Kind::Hits => "Finding the transients…",
            Kind::Commit => "Committing the groove…",
        }
    }
}

/// A job under way.
pub struct Job {
    pub kind: Kind,
    pub clip: String,
    #[cfg(not(target_arch = "wasm32"))]
    rx: std::sync::mpsc::Receiver<Done>,
    #[cfg(target_arch = "wasm32")]
    done: Option<Done>,
}

impl Job {
    /// Starts `kind` on clip `c` whose recording is at `src`.
    pub fn start(kind: Kind, c: &ClipInfo, src: Source, beats_per_bar: usize) -> Job {
        let c2 = c.clone();
        let work = move || run(kind, &c2, &src, beats_per_bar);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(work());
            });
            Job {
                kind,
                clip: c.id.clone(),
                rx,
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Job {
                kind,
                clip: c.id.clone(),
                done: Some(work()),
            }
        }
    }

    /// What it made, once it has.
    pub fn poll(&mut self) -> Option<Done> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            match self.rx.try_recv() {
                Ok(d) => Some(d),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Done::Nothing("The job stopped".into())),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.done.take()
        }
    }

    /// Waits for it (tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait(&mut self, timeout: std::time::Duration) -> Option<Done> {
        self.rx.recv_timeout(timeout).ok()
    }
}

fn obj(fields: Vec<(&str, Value)>) -> Value {
    let mut o = Obj::new();
    for (k, v) in fields {
        o.insert(k, v);
    }
    Value::Obj(o)
}

#[cfg(not(target_arch = "wasm32"))]
fn set_warp(c: &ClipInfo, changes: Value) -> Value {
    obj(vec![
        ("cmd", "setWarp".into()),
        ("id", c.id_value.clone()),
        ("changes", changes),
    ])
}

fn run(kind: Kind, c: &ClipInfo, src: &Source, beats_per_bar: usize) -> Done {
    let a = match decode(src) {
        Ok(a) => a,
        Err(e) => return Done::Nothing(e),
    };
    match kind {
        Kind::Reverse => reverse(c, a),
        Kind::Detect => detect(c, &a),
        Kind::AutoWarp => auto_warp(c, &a, beats_per_bar),
        Kind::Hits => Done::Hits(c.media.clone(), hits_of(&a)),
        Kind::Commit => Done::Apply(
            obj(vec![
                ("cmd", "commitGroove".into()),
                ("id", c.id_value.clone()),
                (
                    "hits",
                    Value::Arr(hits_of(&a).into_iter().map(Value::Num).collect()),
                ),
                ("label", "Commit groove".into()),
            ]),
            format!("{}: the groove is in its warp markers", c.name),
        ),
    }
}

/// A recording's transients in seconds (song.js hitsNow: `ripple_engine::stretch::transients`;
/// the browser build links no engine: none there).
fn hits_of(a: &Audio) -> Vec<f64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        ripple_engine::stretch::transients(&a.left, &a.right)
            .into_iter()
            .map(|f| (f as f64 / ripple_bridge::RATE * 1e5).round() / 1e5)
            .collect()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = a;
        Vec::new()
    }
}

/// A new media id for a reversed copy of `media` (unique enough: the song's own ids are made
/// the same way, from the time).
fn reversed_id(media: &str) -> String {
    let t = crate::open::now_ms() as u64;
    format!(
        "m-rev-{t:x}-{}",
        crate::clips::store::media_file_stem(media)
    )
}

/// The recording backwards, kept with the song (`setFile`), and the clip playing it
/// (`reverseAudio`: trims, fades and envelopes mirrored, a new take), as one step.
pub fn reverse(c: &ClipInfo, mut a: Audio) -> Done {
    a.left.reverse();
    a.right.reverse();
    let seconds = a.left.len() as f64 / ripple_bridge::RATE;
    let wav = crate::clips::peaks::wav_f32(ripple_bridge::RATE as u32, &[&a.left, &a.right]);
    let media = reversed_id(&c.media);
    let file = obj(vec![
        ("cmd", "setFile".into()),
        ("media", media.as_str().into()),
        (
            "file",
            obj(vec![
                ("mime", "audio/wav".into()),
                ("data", crate::devices::plugin::base64(&wav).into()),
            ]),
        ),
    ]);
    let rev = obj(vec![
        ("cmd", "reverseAudio".into()),
        ("id", c.id_value.clone()),
        ("media", media.as_str().into()),
        ("mime", "audio/wav".into()),
        ("seconds", Value::Num((seconds * 1000.0).round() / 1000.0)),
    ]);
    Done::Apply(
        batch("Reverse", vec![file, rev]),
        format!("Reversed {}", c.name),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn detect(c: &ClipInfo, a: &Audio) -> Done {
    match ripple_engine::stretch::detect_tempo(&a.left, &a.right, ripple_bridge::RATE as u32) {
        Some(bpm) => {
            let bpm = (bpm as f64 * 100.0).round() / 100.0;
            Done::Apply(
                batch(
                    "Detect tempo",
                    vec![set_warp(
                        c,
                        obj(vec![("on", Value::Bool(true)), ("bpm", Value::Num(bpm))]),
                    )],
                ),
                format!("{}: {bpm:.2} bpm", c.name),
            )
        }
        None => Done::Nothing(format!("{}: no clear beat to find a tempo from", c.name)),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn auto_warp(c: &ClipInfo, a: &Audio, beats_per_bar: usize) -> Done {
    use ripple_engine::{autowarp, stretch};
    let bpm = stretch::detect_tempo(&a.left, &a.right, ripple_bridge::RATE as u32);
    let Some(bpm) = bpm else {
        return Done::Nothing(format!("{}: no clear beat to warp to", c.name));
    };
    let hits = stretch::transients(&a.left, &a.right);
    let ms = autowarp::markers(&a.left, &a.right, Some(bpm), beats_per_bar.max(1), &hits);
    let bpm = (bpm as f64 * 100.0).round() / 100.0;
    let mut changes = vec![("on", Value::Bool(true)), ("bpm", Value::Num(bpm))];
    let n = ms.len();
    changes.push((
        "markers",
        Value::Arr(
            ms.iter()
                .map(|(s, b)| obj(vec![("s", Value::Num(*s)), ("b", Value::Num(*b))]))
                .collect(),
        ),
    ));
    let say = if n > 0 {
        format!(
            "{}: warped at {bpm:.2} bpm, a marker on each of {n} bars",
            c.name
        )
    } else {
        format!(
            "{}: warped at {bpm:.2} bpm (shorter than {} s: no markers needed)",
            c.name,
            autowarp::LONG
        )
    };
    Done::Apply(batch("Auto-warp", vec![set_warp(c, obj(changes))]), say)
}

// The browser build has no engine linked in (docs/native-ui.md): no tempo detection there.
#[cfg(target_arch = "wasm32")]
fn detect(c: &ClipInfo, _a: &Audio) -> Done {
    Done::Nothing(format!("{}: Detect is on the desktop", c.name))
}
#[cfg(target_arch = "wasm32")]
fn auto_warp(c: &ClipInfo, _a: &Audio, _beats_per_bar: usize) -> Done {
    Done::Nothing(format!("{}: Auto-warp is on the desktop", c.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    #[test]
    fn reverse_makes_a_file_and_a_take() {
        let mut s = Song::new_song("Rev", 1_765_000_000_000.0, 1);
        s.apply(
            &parse(r#"{"cmd":"addClip","lane":0,"at":0,"media":"m-a","seconds":1,"text":"A"}"#)
                .unwrap(),
        )
        .unwrap();
        let item = s.items().iter().find(|i| i.get("at").is_some()).unwrap();
        let id = item.get("id").unwrap().as_str().unwrap().to_string();
        let c = ClipInfo::read(&s, &id).unwrap();
        let a = Audio {
            left: (0..48_000).map(|i| i as f32 / 48_000.0).collect(),
            right: vec![0.0; 48_000],
        };
        let Done::Apply(cmd, _) = reverse(&c, a) else {
            panic!("a command")
        };
        s.apply(&cmd).unwrap();
        let c = ClipInfo::read(&s, &id).unwrap();
        assert!(c.reversed);
        assert_eq!(c.takes, 2);
        assert!(c.media.starts_with("m-rev-"));
        let src = source(&s, None, &c.media).expect("kept with the song");
        let back = decode(&src).unwrap();
        assert_eq!(back.left.len(), 48_000);
        assert!(back.left[0] > 0.99 && back.left[47_999] < 1e-3);
    }
}
