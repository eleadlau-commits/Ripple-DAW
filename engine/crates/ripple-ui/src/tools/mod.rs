//! Separate to Stems and Convert to MIDI (N7c), as the page's convert.js (Live 12.3's Separate
//! Stems to New Audio Tracks and Convert Harmony / Melody / Drums to New MIDI Track), from the
//! palette (and the audio clip's right-click menu) on the selected audio clips:
//!
//! - **Separate to stems** (`separate-stems`): the audible part of each selected clip (Live
//!   12.4; ripple-song's `stemParts`), or with **Separate stems for time selection**
//!   (`separate-stems-selection`) only what the time selection covers of the audio clips on its
//!   tracks. A dialog picks the stems (Vocals, Drums, Bass, Other; the last picked remembered),
//!   Merge to Single Track (two or three picked) and the quality (Fast, or Best: two passes);
//!   it says when the model is downloaded first (once, 174 MB). Each distinct part is
//!   separated by the desktop's Demucs (ripple-stems' jobs, [`backend::Demucs`]) with a second
//!   of context each side, with progress and Cancel; the stems are kept with the song (48 kHz
//!   float WAV) and in the song's `Stems` folder, then one undo step (`separateStems`) puts
//!   them on new tracks below each clip's track and mutes the original (with a time selection:
//!   silences only its part).
//! - **Convert harmony / melody / drums** (`convert-*`): the part of the recording the first
//!   selected audio clip plays (and 50 ms before) is transcribed on a thread (harmony: Basic
//!   Pitch; melody and drums: tomidi), then one undo step (`convertToMidi`, then the kind's
//!   instrument: Keys, Lead, or the Ripple Kit on a Drum Rack) makes a new MIDI track below.
//!
//! The browser build says these need the desktop app (the page runs them in a worker).

#[cfg(not(target_arch = "wasm32"))]
pub mod backend;

use egui::{Id, Role, WidgetInfo};
use ripple_song::json::{Obj, Value};

use crate::app::Workspace;
use crate::arrange::obj;
use crate::tokens as t;

/// The commands this file runs.
pub const USABLE: [&str; 5] = [
    "separate-stems",
    "separate-stems-selection",
    "convert-harmony",
    "convert-melody",
    "convert-drums",
];

/// The stems offered, in track order, top down (convert.js STEMS).
pub const STEMS: [(&str, &str); 4] = [
    ("vocals", "Vocals"),
    ("drums", "Drums"),
    ("bass", "Bass"),
    ("other", "Other"),
];
/// The prefs' keys (the page's localStorage ones).
pub const QUALITY_KEY: &str = "ripple:stems-quality";
pub const PICK_KEY: &str = "ripple:stems-pick";
/// Frames of context each side of a part (demucs.js CONTEXT).
pub const CONTEXT: usize = 48000;
#[cfg(not(target_arch = "wasm32"))]
const RATE: f64 = 48000.0;

/// stemrange.js canMerge: two or three stems picked.
pub fn can_merge(keys: &[&str]) -> bool {
    (2..=3).contains(&keys.len())
}

/// stemrange.js stemRows: one row per new track (key, label), or one merged row.
pub fn stem_rows(keys: &[&str], merge: bool) -> Vec<(String, String)> {
    let picked: Vec<(&str, &str)> = STEMS
        .iter()
        .copied()
        .filter(|(k, _)| keys.contains(k))
        .collect();
    if merge && can_merge(keys) {
        let label = picked
            .iter()
            .map(|(_, l)| *l)
            .collect::<Vec<_>>()
            .join(" + ");
        return vec![("merged".into(), label)];
    }
    picked
        .into_iter()
        .map(|(k, l)| (k.to_string(), l.to_string()))
        .collect()
}

/// demucs.js contextRange: the frames sent (start..end) and the part kept within them.
pub fn context_range(
    frames: usize,
    from: f64,
    to: f64,
) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let a = (from.floor().max(0.0) as usize).min(frames);
    let b = (to.ceil().max(0.0) as usize).min(frames).max(a);
    let start = a.saturating_sub(CONTEXT);
    let end = (b + CONTEXT).min(frames);
    (start..end, a - start..b - start)
}

/// The dialog's choices.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// With a time selection: (start, end, first lane, last lane).
    pub range: Option<(f64, f64, usize, usize)>,
    /// The clips asked about.
    pub ids: Vec<String>,
    pub picks: [bool; 4],
    pub merge: bool,
    pub best: bool,
    /// The model is downloaded first.
    pub download: bool,
}

impl Ask {
    pub fn keys(&self) -> Vec<&'static str> {
        STEMS
            .iter()
            .zip(self.picks)
            .filter(|(_, on)| *on)
            .map(|((k, _), _)| *k)
            .collect()
    }
}

/// A part to separate (ripple-song's stemParts answer).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: String,
    pub lane: usize,
    pub media: String,
    pub name: String,
    pub from: f64,
    pub to: f64,
}

/// A separation under way.
#[cfg(not(target_arch = "wasm32"))]
pub struct Separating {
    pub ask: Ask,
    pub parts: Vec<Part>,
    pub rows: Vec<(String, String)>,
    /// The distinct (media, from, to) jobs, in order, and the one running.
    pub jobs: Vec<(String, f64, f64, String)>,
    pub at: usize,
    pub id: Option<u64>,
    pub share: f32,
    pub phase: String,
    /// Each job's stems kept: per row (media, seconds); and their setFile commands.
    pub kept: Vec<Vec<(String, f64)>>,
    pub files: Vec<Value>,
    /// Decoded recordings, by media.
    audio: std::collections::HashMap<String, Decoded>,
}

/// A recording decoded: its left and right.
#[cfg(not(target_arch = "wasm32"))]
type Decoded = (std::sync::Arc<Vec<f32>>, std::sync::Arc<Vec<f32>>);

/// A conversion under way.
#[cfg(not(target_arch = "wasm32"))]
pub struct Converting {
    pub kind: backend::Kind,
    pub id: String,
    /// The first frame sent (the notes come back from there).
    pub from: usize,
    pub job: backend::Conversion,
}

/// The tools' state.
pub struct Tools {
    pub ask: Option<Ask>,
    #[cfg(not(target_arch = "wasm32"))]
    pub separator: Box<dyn backend::Separator>,
    #[cfg(not(target_arch = "wasm32"))]
    pub pitch: backend::PitchMaker,
    #[cfg(not(target_arch = "wasm32"))]
    pub separating: Option<Separating>,
    #[cfg(not(target_arch = "wasm32"))]
    pub converting: Option<Converting>,
}

#[cfg_attr(target_arch = "wasm32", allow(clippy::derivable_impls))]
impl Default for Tools {
    fn default() -> Self {
        Tools {
            ask: None,
            #[cfg(not(target_arch = "wasm32"))]
            separator: Box::new(backend::Demucs::default()),
            #[cfg(not(target_arch = "wasm32"))]
            pitch: backend::basic_pitch(),
            #[cfg(not(target_arch = "wasm32"))]
            separating: None,
            #[cfg(not(target_arch = "wasm32"))]
            converting: None,
        }
    }
}

impl Tools {
    /// The page's stand-ins (tests): no model, no download.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn use_mock(&mut self) {
        self.separator = Box::new(backend::Mock::default());
        self.pitch = backend::mock_pitch();
    }

    /// A separation or conversion is running.
    pub fn busy(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.separating.is_some() || self.converting.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    /// Holds the keyboard (a dialog or a progress box).
    pub fn modal(&self) -> bool {
        self.ask.is_some() || self.busy()
    }
}

/// Keys and Lead (presets.js FACTORY): the instruments the harmony's and the melody's tracks
/// play.
const KEYS: &str = r#"{"osc1":"triangle","osc2":"sine","semis":12,"cents":2,"mix":0.25,"sub":0.2,"cutoff":2600,"resonance":0.1,"filterEnv":1.2,"velocityFilter":1,"amp":{"attack":2,"decay":900,"sustain":0.35,"release":400},"filter":{"attack":1,"decay":600,"sustain":0.2,"release":400},"gain":-12}"#;
const LEAD: &str = r#"{"osc1":"square","osc2":"saw","semis":7,"cents":6,"mix":0.35,"sub":0,"cutoff":3200,"resonance":0.3,"filterEnv":1.5,"velocityFilter":1,"amp":{"attack":4,"decay":300,"sustain":0.8,"release":180},"filter":{"attack":2,"decay":350,"sustain":0.4,"release":200},"gain":-14}"#;
/// The Ripple Kit's pads (kit.js KIT_PADS: pad, sound, choke).
const KIT_PADS: [(usize, &str, u8); 11] = [
    (0, "kick", 0),
    (1, "rim", 0),
    (2, "snare", 0),
    (3, "clap", 0),
    (5, "tomLow", 0),
    (6, "hatClosed", 1),
    (7, "tomMid", 0),
    (9, "tomHigh", 0),
    (10, "hatOpen", 1),
    (12, "cowbell", 0),
    (13, "crash", 0),
];

/// The kind's instrument as a preset (`{kind, settings}`), and the factory sounds it plays.
pub fn preset_of(kind: &str) -> (Value, Vec<&'static str>) {
    let parse = |s: &str| ripple_song::json::parse(s).expect("a factory preset");
    match kind {
        "Drums" => {
            // presets.js settingsOf('drums'): every pad whole, the empty ones without a sound.
            let pad = |media: Value, name: &str, choke: u8| {
                obj(&[
                    ("media", media),
                    ("name", name.into()),
                    ("gain", Value::Num(0.0)),
                    ("pan", Value::Num(0.0)),
                    ("tune", Value::Num(0.0)),
                    (
                        "amp",
                        obj(&[
                            ("attack", Value::Num(0.1)),
                            ("decay", Value::Num(1000.0)),
                            ("sustain", Value::Num(1.0)),
                            ("release", Value::Num(60.0)),
                        ]),
                    ),
                    ("oneShot", Value::Bool(true)),
                    ("choke", Value::Num(choke as f64)),
                    ("velocity", Value::Num(0.6)),
                    ("start", Value::Num(0.0)),
                    ("end", Value::Num(1.0)),
                ])
            };
            let pads: Vec<Value> = (0..16)
                .map(|i| match KIT_PADS.iter().find(|p| p.0 == i) {
                    Some((_, key, choke)) => pad(
                        crate::browser::kit::media_id(key).into(),
                        sound_name(key),
                        *choke,
                    ),
                    None => pad(Value::Null, "", 0),
                })
                .collect();
            (
                obj(&[
                    ("kind", "drums".into()),
                    ("settings", obj(&[("pads", Value::Arr(pads))])),
                ]),
                KIT_PADS.iter().map(|p| p.1).collect(),
            )
        }
        "Melody" => (
            obj(&[("kind", "synth".into()), ("settings", parse(LEAD))]),
            Vec::new(),
        ),
        _ => (
            obj(&[("kind", "synth".into()), ("settings", parse(KEYS))]),
            Vec::new(),
        ),
    }
}

/// kit.js SOUND_NAMES.
fn sound_name(key: &str) -> &'static str {
    match key {
        "kick" => "Kick",
        "rim" => "Rim",
        "snare" => "Snare",
        "clap" => "Clap",
        "tomLow" => "Tom Low",
        "hatClosed" => "Hat Closed",
        "tomMid" => "Tom Mid",
        "tomHigh" => "Tom High",
        "hatOpen" => "Hat Open",
        "cowbell" => "Cowbell",
        _ => "Crash",
    }
}

impl Workspace {
    /// The selected audio clips (not MIDI, not on a frozen track), in the song's order.
    fn tool_clips(&self) -> Vec<String> {
        let sel = &self.view.arrange.sel.clips;
        let room = self.song.room();
        let frozen = ripple_song::frozen::frozen_lanes_of(room);
        let Some(r) = room.as_obj() else {
            return Vec::new();
        };
        self.song
            .items()
            .iter()
            .filter_map(|i| {
                let id = i.get("id").and_then(Value::as_str)?;
                if !sel.contains(id) || i.get("media").is_none() {
                    return None;
                }
                let c = ripple_song::cmd::clips::clip_of(i, r)?;
                (!frozen.contains_key(&(c.lane as usize))).then(|| id.to_string())
            })
            .collect()
    }

    /// The audio clips the time selection covers, on its tracks.
    fn range_clips(&mut self) -> Vec<String> {
        let Some(ts) = self.view.arrange.sel.time.filter(|t| t.is_range()) else {
            return Vec::new();
        };
        let frozen = ripple_song::frozen::frozen_lanes_of(self.song.room());
        let ids: Vec<Value> = self
            .song
            .items()
            .iter()
            .filter(|i| i.get("media").is_some())
            .filter(|i| {
                i.get("lane")
                    .and_then(Value::as_f64)
                    .is_some_and(|l| !frozen.contains_key(&(l as usize)))
            })
            .filter_map(|i| i.get("id").cloned())
            .collect();
        self.stem_parts(ids, Some((ts.start, ts.end, ts.first, ts.last)))
            .into_iter()
            .map(|p| p.id)
            .collect()
    }

    /// ripple-song's stemParts: the parts the clips `ids` would separate.
    fn stem_parts(
        &mut self,
        ids: Vec<Value>,
        range: Option<(f64, f64, usize, usize)>,
    ) -> Vec<Part> {
        let mut q = Obj::new();
        q.insert("ask", "stemParts");
        q.insert("ids", Value::Arr(ids));
        if let Some((a, b, l0, l1)) = range {
            q.insert(
                "range",
                obj(&[
                    ("start", Value::Num(a)),
                    ("end", Value::Num(b)),
                    (
                        "lanes",
                        Value::Arr((l0..=l1).map(|l| Value::Num(l as f64)).collect()),
                    ),
                ]),
            );
        }
        let Ok(Some(Value::Arr(a))) = self.song.read(&Value::Obj(q)) else {
            return Vec::new();
        };
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        a.iter()
            .map(|p| Part {
                id: s(p, "id"),
                lane: n(p, "lane") as usize,
                media: s(p, "media"),
                name: s(p, "name"),
                from: n(p, "from"),
                to: n(p, "to"),
            })
            .collect()
    }

    /// Runs one of these commands; None when `id` isn't one of them.
    /// setFile commands for the Ripple Kit's sounds `sounds` the song doesn't hold yet.
    pub(crate) fn kit_files(&self, sounds: Vec<&'static str>) -> Vec<Value> {
        let mut files = Vec::new();
        for key in sounds {
            let media = crate::browser::kit::media_id(key);
            if self.song.files().get(&media).is_none() {
                if let Some(wav) = crate::browser::kit::wav(key) {
                    files.push(obj(&[
                        ("cmd", "setFile".into()),
                        ("media", media.as_str().into()),
                        (
                            "file",
                            obj(&[
                                ("mime", "audio/wav".into()),
                                ("data", crate::devices::plugin::base64(&wav).into()),
                            ]),
                        ),
                    ]));
                }
            }
        }
        files
    }

    /// The commands that put the preset for `kind` (Keys, Lead, Drums: the Ripple Kit) on
    /// track `lane`, its sounds first.
    pub(crate) fn kit_cmds(&self, lane: usize, kind: &str) -> Vec<Value> {
        let (preset, sounds) = preset_of(kind);
        let mut cmds = self.kit_files(sounds);
        let mut p = Obj::new();
        p.insert("cmd", "applyPreset");
        p.insert("lane", lane as f64);
        p.insert("preset", preset);
        cmds.push(Value::Obj(p));
        cmds
    }

    pub(crate) fn tools_run(&mut self, id: &str) -> Option<()> {
        if !USABLE.contains(&id) {
            // N7c: the lessons (Help → Lessons).
            return self.lessons_run(id);
        }
        if cfg!(target_arch = "wasm32") {
            self.status = "Separate to Stems and Convert to MIDI need the desktop app for now (the web app runs them in the browser)".into();
            return Some(());
        }
        if self.tools.busy() {
            self.status = "Wait for the separation or conversion that is running".into();
            return Some(());
        }
        match id {
            "separate-stems" => {
                let ids = self.tool_clips();
                self.ask_stems(ids, None);
            }
            "separate-stems-selection" => {
                let range = self
                    .view
                    .arrange
                    .sel
                    .time
                    .filter(|t| t.is_range())
                    .map(|t| (t.start, t.end, t.first, t.last));
                let ids = self.range_clips();
                if range.is_none() || ids.is_empty() {
                    self.status = "No audio clip plays in the time selection".into();
                } else {
                    self.ask_stems(ids, range);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            _ => {
                let kind = match id {
                    "convert-harmony" => backend::Kind::Harmony,
                    "convert-melody" => backend::Kind::Melody,
                    _ => backend::Kind::Drums,
                };
                if let Err(e) = self.start_convert(kind) {
                    self.status = e;
                }
            }
            #[cfg(target_arch = "wasm32")]
            _ => {}
        }
        Some(())
    }

    /// Opens the Separate dialog on clips `ids` (none: says what to select).
    fn ask_stems(&mut self, ids: Vec<String>, range: Option<(f64, f64, usize, usize)>) {
        let vals: Vec<Value> = ids.iter().map(|i| Value::Str(i.clone())).collect();
        if self.stem_parts(vals, range).is_empty() {
            self.status = if range.is_some() {
                "No audio clip plays in the time selection".into()
            } else {
                "Select an audio clip to separate".into()
            };
            return;
        }
        let saved: Vec<String> = self
            .prefs
            .text(PICK_KEY)
            .unwrap_or_default()
            .split(',')
            .filter(|k| STEMS.iter().any(|(x, _)| x == k))
            .map(String::from)
            .collect();
        let picks = STEMS.map(|(k, _)| saved.is_empty() || saved.iter().any(|s| s == k));
        #[cfg(not(target_arch = "wasm32"))]
        let download = self.tools.separator.model_missing();
        #[cfg(target_arch = "wasm32")]
        let download = false;
        self.tools.ask = Some(Ask {
            range,
            ids,
            picks,
            merge: false,
            best: self.prefs.text(QUALITY_KEY).as_deref() == Some("best"),
            download,
        });
    }

    /// The dialog's Separate: remembers the choices and starts the jobs.
    pub fn separate_go(&mut self) {
        let Some(ask) = self.tools.ask.take() else {
            return;
        };
        let keys = ask.keys();
        if keys.is_empty() {
            self.tools.ask = Some(ask);
            return;
        }
        self.prefs.set(PICK_KEY, Some(keys.join(",").into()));
        self.prefs.set(
            QUALITY_KEY,
            Some(if ask.best { "best" } else { "fast" }.into()),
        );
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(e) = self.start_separate(ask) {
            self.status = e;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_separate(&mut self, ask: Ask) -> Result<(), String> {
        let vals: Vec<Value> = ask.ids.iter().map(|i| Value::Str(i.clone())).collect();
        let parts = self.stem_parts(vals, ask.range);
        if parts.is_empty() {
            return Err("Select an audio clip to separate".into());
        }
        let keys = ask.keys();
        let rows = stem_rows(&keys, ask.merge);
        let mut lanes: Vec<usize> = parts.iter().map(|p| p.lane).collect();
        lanes.sort();
        lanes.dedup();
        let new = rows.len() * lanes.len();
        if ripple_song::lite::track_count(&self.song) + new > ripple_song::lite::MAX_TRACKS as usize
        {
            return Err(format!("No room for {new} more tracks"));
        }
        let mut jobs: Vec<(String, f64, f64, String)> = Vec::new();
        for p in &parts {
            if !jobs
                .iter()
                .any(|j| j.0 == p.media && j.1 == p.from && j.2 == p.to)
            {
                jobs.push((p.media.clone(), p.from, p.to, p.name.clone()));
            }
        }
        self.tools.separating = Some(Separating {
            ask,
            parts,
            rows,
            jobs,
            at: 0,
            id: None,
            share: 0.0,
            phase: "load".into(),
            kept: Vec::new(),
            files: Vec::new(),
            audio: Default::default(),
        });
        self.next_stem_job()
    }

    /// Starts the next job of the separation (decoding its recording).
    #[cfg(not(target_arch = "wasm32"))]
    fn next_stem_job(&mut self) -> Result<(), String> {
        let folder = self.song_folder();
        let Some(s) = self.tools.separating.as_mut() else {
            return Ok(());
        };
        let (media, from, to, _) = s.jobs[s.at].clone();
        if !s.audio.contains_key(&media) {
            let src = crate::editors::audio::jobs::source(&self.song, folder.as_deref(), &media)
                .ok_or("Separation failed: this clip's audio can't be read")?;
            let a = crate::editors::audio::jobs::decode(&src)
                .map_err(|e| format!("Separation failed: {e}"))?;
            s.audio
                .insert(media.clone(), (a.left.into(), a.right.into()));
        }
        let (l, r) = s.audio[&media].clone();
        let (send, keep) = context_range(l.len(), from, to);
        let quality = if s.ask.best {
            ripple_plugin_stems::demucs::Quality::Best
        } else {
            ripple_plugin_stems::demucs::Quality::Fast
        };
        s.id = Some(self.tools.separator.start(
            l[send.clone()].to_vec(),
            r[send].to_vec(),
            quality,
            keep,
        ));
        s.share = 0.0;
        s.phase = "load".into();
        Ok(())
    }

    /// Follows the running separation or conversion (every frame while one runs).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn tools_poll(&mut self) {
        if let Some(c) = &self.tools.converting {
            if let Some(r) = c.job.take() {
                let c = self.tools.converting.take().expect("converting");
                match r {
                    Ok(notes) => {
                        if let Err(e) = self.land_conversion(&c, notes) {
                            self.status = e;
                        }
                    }
                    Err(e) if e == "cancelled" => self.status = "Conversion cancelled".into(),
                    Err(e) => self.status = format!("Conversion failed: {e}"),
                }
            }
        }
        let Some(id) = self.tools.separating.as_ref().and_then(|s| s.id) else {
            return;
        };
        let Some(st) = self.tools.separator.status(id) else {
            self.tools.separating = None;
            self.status = "Separation failed: the job is gone".into();
            return;
        };
        match st.phase.as_str() {
            "done" => {
                let Some(stems) = self.tools.separator.take(id) else {
                    self.tools.separating = None;
                    self.status = "Separation failed: the stems are gone".into();
                    return;
                };
                self.keep_stems(stems);
                let s = self.tools.separating.as_mut().expect("separating");
                s.at += 1;
                s.id = None;
                if s.at < s.jobs.len() {
                    if let Err(e) = self.next_stem_job() {
                        self.tools.separating = None;
                        self.status = e;
                    }
                } else if let Err(e) = self.land_stems() {
                    self.status = e;
                }
            }
            "error" => {
                self.tools.separating = None;
                self.status = format!(
                    "Separation failed: {}",
                    st.error.unwrap_or_else(|| "the separation failed".into())
                );
            }
            "cancelled" => {
                self.tools.separating = None;
                self.status = "Separation cancelled".into();
            }
            _ => {
                let s = self.tools.separating.as_mut().expect("separating");
                s.phase = st.phase;
                s.share = st.share;
            }
        }
    }

    /// A job's stems kept with the song (and in its Stems folder), per row.
    #[cfg(not(target_arch = "wasm32"))]
    fn keep_stems(&mut self, stems: ripple_plugin_stems::demucs::Stems) {
        use ripple_plugin_stems::demucs::SOURCES;
        let s = self.tools.separating.as_ref().expect("separating");
        let rows = s.rows.clone();
        let keys = s.ask.keys();
        let name = s.jobs[s.at].3.clone();
        let of = |k: &str| &stems[SOURCES.iter().position(|x| *x == k).expect("a stem")];
        let mut files = Vec::new();
        let mut kept = Vec::new();
        for (key, label) in &rows {
            let (left, right) = if key == "merged" {
                let n = of(keys[0]).left.len();
                let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
                for k in &keys {
                    let st = of(k);
                    for i in 0..n {
                        l[i] += st.left[i];
                        r[i] += st.right[i];
                    }
                }
                (l, r)
            } else {
                let st = of(key);
                (st.left.clone(), st.right.clone())
            };
            self.save_stem(&format!("{name} ({label}).wav"), &left, &right);
            let (media, seconds) = self.keep_audio(left, right, &mut files);
            kept.push((media, seconds));
        }
        let s = self.tools.separating.as_mut().expect("separating");
        s.files.extend(files);
        s.kept.push(kept);
    }

    /// The desktop keeps the stems in the song's Stems folder too (once it has a folder).
    #[cfg(not(target_arch = "wasm32"))]
    fn save_stem(&self, file: &str, left: &[f32], right: &[f32]) {
        let Some(dir) = self.song_folder().map(|d| d.join("Stems")) else {
            return;
        };
        let safe: String = file
            .chars()
            .map(|c| {
                if "\\/:*?\"<>|".contains(c) || c.is_control() {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let wav = crate::clips::peaks::wav_f32(RATE as u32, &[left, right]);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(safe.trim()), wav);
    }

    /// The separation's one undo step: the stems' files, then `separateStems`.
    #[cfg(not(target_arch = "wasm32"))]
    fn land_stems(&mut self) -> Result<(), String> {
        let s = self.tools.separating.take().expect("separating");
        let range = s.ask.range;
        let parts: Vec<Value> = s
            .parts
            .iter()
            .map(|p| {
                let j = s
                    .jobs
                    .iter()
                    .position(|j| j.0 == p.media && j.1 == p.from && j.2 == p.to)
                    .expect("a job");
                obj(&[
                    ("id", p.id.as_str().into()),
                    (
                        "stems",
                        Value::Arr(
                            s.kept[j]
                                .iter()
                                .map(|(m, secs)| {
                                    obj(&[
                                        ("media", m.as_str().into()),
                                        ("seconds", Value::Num(*secs)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect();
        let mut cmd = Obj::new();
        cmd.insert("cmd", "separateStems");
        cmd.insert(
            "rows",
            Value::Arr(s.rows.iter().map(|(_, l)| l.as_str().into()).collect()),
        );
        if let Some((a, b, _, _)) = range {
            cmd.insert(
                "range",
                obj(&[("start", Value::Num(a)), ("end", Value::Num(b))]),
            );
        }
        cmd.insert("parts", Value::Arr(parts));
        let label = if range.is_some() {
            "Separate stems for time selection"
        } else if s.parts.len() > 1 {
            "Separate clips to stems"
        } else {
            "Separate to stems"
        };
        let mut cmds = s.files;
        cmds.push(Value::Obj(cmd));
        let v = self
            .apply(crate::arrange::edit::batch(label, cmds))
            .map_err(|e| format!("Separation failed: {e}"))?;
        let made = match &v {
            Value::Arr(a) => a.last().cloned().unwrap_or_default(),
            v => v.clone(),
        };
        self.view.arrange.answered(&made);
        let ids: Vec<String> = made
            .get("value")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(first) = ids.first() {
            self.view.arrange.sel.only(first);
            for id in &ids[1..] {
                self.view.arrange.sel.toggle(id);
            }
        }
        let mut lanes: Vec<usize> = s.parts.iter().map(|p| p.lane).collect();
        lanes.sort();
        lanes.dedup();
        let tracks = s.rows.len() * lanes.len();
        self.status = format!(
            "Separated to {tracks} new track{}; {}",
            if tracks == 1 { "" } else { "s" },
            if range.is_some() {
                "the selected part of the original is silenced"
            } else {
                "the original is muted"
            }
        );
        Ok(())
    }

    /// Convert to MIDI: the part of the first selected audio clip's recording it plays, to the
    /// conversion's thread.
    #[cfg(not(target_arch = "wasm32"))]
    fn start_convert(&mut self, kind: backend::Kind) -> Result<(), String> {
        let Some(id) = self.tool_clips().into_iter().next() else {
            return Err("Select an audio clip to convert".into());
        };
        if ripple_song::lite::track_count(&self.song) + 1 > ripple_song::lite::MAX_TRACKS as usize {
            return Err("No room for another track".into());
        }
        let room = self.song.room().as_obj().cloned().unwrap_or_default();
        let item = self
            .song
            .items()
            .iter()
            .find(|i| i.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .cloned()
            .ok_or("Select an audio clip to convert")?;
        let c = ripple_song::cmd::clips::clip_of(&item, &room)
            .ok_or("Select an audio clip to convert")?;
        let media = ripple_song::cmd::clips::active_take(&item)
            .and_then(|t| t.get("media"))
            .and_then(Value::as_str)
            .ok_or("Select an audio clip to convert")?
            .to_string();
        let folder = self.song_folder();
        let src = crate::editors::audio::jobs::source(&self.song, folder.as_deref(), &media)
            .ok_or("Conversion failed: this clip's audio can't be read")?;
        let a = crate::editors::audio::jobs::decode(&src)
            .map_err(|e| format!("Conversion failed: {e}"))?;
        // Only what the clip plays (and a little before, for the first attack).
        let s0 = (c.source(c.offset) - 0.05).max(0.0);
        let s1 = c.source(c.offset + c.len);
        let from = (s0 * RATE).floor() as usize;
        let to = ((s1 * RATE).ceil() as usize).min(a.left.len());
        if to < from + 4800 {
            return Err("The clip is too short to convert".into());
        }
        let job = backend::Conversion::start(
            kind,
            a.left[from..to].to_vec(),
            a.right[from..to].to_vec(),
            self.tools.pitch.clone(),
        );
        self.tools.converting = Some(Converting {
            kind,
            id,
            from,
            job,
        });
        Ok(())
    }

    /// The conversion's one undo step: `convertToMidi`, then the kind's instrument (and the
    /// kit's sounds) on the new track.
    #[cfg(not(target_arch = "wasm32"))]
    fn land_conversion(
        &mut self,
        c: &Converting,
        notes: Vec<ripple_plugin_stems::tomidi::Note>,
    ) -> Result<(), String> {
        let name = c.kind.name();
        let label = format!("Convert {} to MIDI", name.to_lowercase());
        let off = c.from as f64 / RATE;
        let notes: Vec<Value> = notes
            .iter()
            .map(|n| {
                obj(&[
                    ("p", Value::Num(n.p as f64)),
                    ("t", Value::Num(n.t + off)),
                    ("d", Value::Num(n.d)),
                    ("v", Value::Num(n.v as f64)),
                ])
            })
            .collect();
        let (preset, sounds) = preset_of(name);
        self.song.begin_step(&label);
        let mut files = self.kit_files(sounds);
        let mut cmd = Obj::new();
        cmd.insert("cmd", "convertToMidi");
        cmd.insert("id", c.id.as_str());
        cmd.insert("kind", name);
        cmd.insert("notes", Value::Arr(notes));
        let r = self.apply(Value::Obj(cmd));
        let made = match r {
            Ok(v) => v,
            Err(e) => {
                self.song.end_step();
                return Err(format!("Conversion failed: {e}"));
            }
        };
        self.view.arrange.answered(&made);
        let clip = made.get("value").cloned().unwrap_or(made.clone());
        let lane = clip.get("lane").and_then(Value::as_f64);
        let count = clip
            .get("notes")
            .and_then(Value::as_arr)
            .map_or(0, |a| a.len());
        if let Some(lane) = lane {
            let mut p = Obj::new();
            p.insert("cmd", "applyPreset");
            p.insert("lane", lane);
            p.insert("preset", preset);
            files.push(Value::Obj(p));
            let _ = self.apply(crate::arrange::edit::batch(&label, files));
        }
        self.song.end_step();
        self.follow();
        if let Some(id) = clip.get("id").and_then(Value::as_str) {
            self.view.arrange.sel.only(id);
        }
        if let Some(lane) = lane {
            self.view.selected = lane as usize;
            self.view.reveal_selected = true;
        }
        self.status = if count > 0 {
            format!(
                "{count} note{} on a new MIDI track",
                if count == 1 { "" } else { "s" }
            )
        } else {
            "No notes found; the new MIDI clip is empty".into()
        };
        Ok(())
    }

    /// Cancels what is running.
    pub fn tools_cancel(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(id) = self.tools.separating.as_ref().and_then(|s| s.id) {
                self.tools.separator.cancel(id);
            }
            if let Some(c) = &self.tools.converting {
                c.job.cancel();
            }
            // A melody or drum conversion doesn't stop between steps: it is dropped.
            if self
                .tools
                .converting
                .as_ref()
                .is_some_and(|c| c.kind != backend::Kind::Harmony)
            {
                self.tools.converting = None;
                self.status = "Conversion cancelled".into();
            }
        }
    }

    /// Draws the dialog and the progress box.
    pub(crate) fn tools_ui(&mut self, ctx: &egui::Context) {
        self.lessons_ui(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        if self.tools.busy() {
            self.tools_poll();
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(mut ask) = self.tools.ask.take() {
            let mut go = false;
            let mut cancel = false;
            let title = if ask.range.is_some() {
                "Separate stems for time selection"
            } else {
                "Separate to stems"
            };
            let m = egui::Modal::new(Id::unique("stems-ask")).show(ctx, |ui| {
                ui.set_width(420.0);
                let h = ui.label(egui::RichText::new(title).strong().size(16.0));
                h.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, title));
                ui.horizontal(|ui| {
                    for (i, (_, name)) in STEMS.iter().enumerate() {
                        let r = ui.checkbox(&mut ask.picks[i], *name);
                        let what = format!("{name} stem");
                        let on = ask.picks[i];
                        r.widget_info(|| {
                            WidgetInfo::selected(Role::CheckBox, true, on, &what)
                        });
                    }
                });
                let keys = ask.keys();
                let can = can_merge(&keys);
                if !can {
                    ask.merge = false;
                }
                ui.add_enabled(can, egui::Checkbox::new(&mut ask.merge, "Merge to Single Track"))
                    .on_hover_text("Sums the picked stems into one clip on one new track (two or three stems)");
                ui.horizontal(|ui| {
                    ui.label("Quality");
                    ui.radio_value(&mut ask.best, false, "Fast");
                    ui.radio_value(&mut ask.best, true, "Best (two passes, about twice as long)");
                });
                if ask.download {
                    ui.label(
                        egui::RichText::new(
                            "This downloads Demucs v4 (htdemucs) once (174 MB), then keeps it on this computer.",
                        )
                        .font(t::small())
                        .color(t::MUTED),
                    );
                }
                let subject = if ask.range.is_some() {
                    "the selected part"
                } else {
                    "the part of the clip that plays"
                };
                ui.label(
                    egui::RichText::new(format!(
                        "Demucs v4 by Meta (MIT licence) splits {subject} into vocals, drums, bass and other; the stems picked go on new tracks."
                    ))
                    .font(t::small())
                    .color(t::QUIET),
                );
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    let text = if ask.download { "Download and separate" } else { "Separate" };
                    let b = ui.add_enabled(!keys.is_empty(), egui::Button::new(text));
                    b.widget_info(|| WidgetInfo::labeled(Role::Button, !keys.is_empty(), "Separate"));
                    if b.clicked() {
                        go = true;
                    }
                });
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !keys.is_empty() {
                    go = true;
                }
            });
            if cancel || m.should_close() {
                return;
            }
            self.tools.ask = Some(ask);
            if go {
                self.separate_go();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.tools_progress(ctx);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn tools_progress(&mut self, ctx: &egui::Context) {
        let (title, line, share) = if let Some(s) = &self.tools.separating {
            let title = if s.jobs.len() > 1 {
                format!("Separating {} of {}…", s.at + 1, s.jobs.len())
            } else {
                "Separating…".into()
            };
            let pct = (s.share * 100.0).round();
            let line = match s.phase.as_str() {
                "download" => format!("Downloading the model… {pct}%"),
                "load" => "Loading the model…".into(),
                _ => format!("{}… {pct}%", title.trim_end_matches('…')),
            };
            (title, line, s.share)
        } else if let Some(c) = &self.tools.converting {
            let share = *c.job.share.lock().unwrap();
            let title = format!("Converting {} to MIDI…", c.kind.name().to_lowercase());
            let line = format!(
                "{}… {}%",
                title.trim_end_matches('…'),
                (share * 100.0).round()
            );
            (title, line, share)
        } else {
            return;
        };
        let mut cancel = false;
        egui::Modal::new(Id::unique("tools-progress")).show(ctx, |ui| {
            ui.set_width(380.0);
            let h = ui.label(egui::RichText::new(&title).strong().size(16.0));
            h.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, &title));
            let l = ui.label(egui::RichText::new(&line).color(t::MUTED));
            l.widget_info(|| WidgetInfo::labeled(Role::Status, true, &line));
            ui.add(egui::ProgressBar::new(share.clamp(0.0, 1.0)));
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
        if cancel {
            self.tools_cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_and_merging_as_the_page() {
        assert_eq!(stem_rows(&["drums", "vocals"], false).len(), 2);
        assert_eq!(stem_rows(&["vocals", "drums"], false)[0].1, "Vocals");
        assert_eq!(
            stem_rows(&["drums", "bass"], true),
            [("merged".to_string(), "Drums + Bass".to_string())]
        );
        // One or four can't merge.
        assert_eq!(stem_rows(&["drums"], true)[0].0, "drums");
        assert_eq!(
            stem_rows(&["vocals", "drums", "bass", "other"], true).len(),
            4
        );
    }

    #[test]
    fn context_is_a_second_each_side() {
        let (send, keep) = context_range(480000, 100000.4, 200000.2);
        assert_eq!(send, 52000..248001);
        assert_eq!(keep, 48000..148001);
        let (send, keep) = context_range(60000, 1000.0, 59000.0);
        assert_eq!(send, 0..60000);
        assert_eq!(keep, 1000..59000);
    }
}
