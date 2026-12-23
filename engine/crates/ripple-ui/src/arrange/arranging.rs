//! Arranging (N7a, the referee's blocker 5): moving tracks (Ctrl+Alt+Up/Down, or a head dragged
//! up or down: `canvas.rs`), deleting a return (`remove-return`, a return head's right-click
//! menu), the five time operations over the time selection (Insert, Delete, Duplicate, Cut and
//! Paste Time: core/arrange.js editTime, cutTime, pasteTime through ripple-song), Crop and the
//! Crossfade command (arrange-ui.js), and Add audio files (Ctrl+I, or audio dropped on a lane:
//! `crate::import`, converted to the project's WAV). Each is one ripple-song command, one undo
//! step, as the page's (`arrange-ui.js`, `tracks-ui.js`).

use ripple_song::json::Value;
use ripple_song::lite::Lanes;

use super::edit::{self, selection_span};
use super::obj;
use crate::app::Workspace;
use crate::automation::RETURN_LANE;

/// The commands this part runs (`add-audio` needs files: the desktop).
pub const USABLE: [&str; 11] = [
    "track-up",
    "track-down",
    "remove-return",
    "insert-time",
    "delete-time",
    "duplicate-time",
    "cut-time",
    "paste-time",
    "crossfade",
    "crop",
    "add-audio",
];

/// The default crossfade a command makes: 10 ms, as long as both clips allow
/// (arrange-ui.js XFADE).
pub const XFADE: f64 = 0.01;
/// song.js AUTO_WARP_SECONDS: an import this long or longer gets warp markers on its bars.
pub const AUTO_WARP_SECONDS: f64 = 30.0;

/// What arranging keeps between commands: what Cut Time took out, for Paste Time.
#[derive(Default)]
pub struct Arranging {
    pub time_clip: Option<Value>,
}

/// tracks-ui.js move: where the selected tracks (`picked`, with their groups' tracks) go one
/// step up (`dir` < 0) or down: the `to` of `moveTracks`. None at an end.
pub fn move_target(lanes: &Lanes, picked: &[usize], dir: i32) -> Option<usize> {
    let picked: Vec<f64> = picked.iter().map(|l| *l as f64).collect();
    let block = lanes.with_members(&picked);
    let (first, last) = (*block.first()?, *block.last()?);
    let t = &lanes.t;
    let visible = |l: usize| {
        t[l].output
            .is_none_or(|o| !t.get(o).is_some_and(|g| g.folded))
    };
    if dir < 0 {
        let mut above = first.checked_sub(1)?;
        while above > 0 && !visible(above) {
            above -= 1;
        }
        Some(above)
    } else {
        let below = last + 1;
        if below >= t.len() {
            return None;
        }
        let below = *lanes.with_members(&[below as f64]).last()?;
        Some(below + 1)
    }
}

/// Where lane `l` went by a track command's answer (its renumberings in turn); a lane that went
/// stays where it was (the arrangement keeps the focus in range).
pub fn relaned(v: &Value, l: usize) -> usize {
    let Some(rs) = v.get("relanes").and_then(Value::as_arr) else {
        return l;
    };
    rs.iter().fold(l, |l, r| {
        r.get("map")
            .and_then(Value::as_arr)
            .and_then(|m| m.get(l))
            .and_then(Value::as_f64)
            .filter(|n| *n >= 0.0)
            .map_or(l, |n| n as usize)
    })
}

/// `moveTracks` for `lanes` to just before the track at `to`.
pub fn move_command(lanes: &[usize], to: usize) -> Value {
    obj(&[
        ("cmd", "moveTracks".into()),
        (
            "lanes",
            Value::Arr(lanes.iter().map(|l| Value::Num(*l as f64)).collect()),
        ),
        ("to", Value::Num(to as f64)),
        (
            "label",
            if lanes.len() > 1 {
                "Move tracks"
            } else {
                "Move track"
            }
            .into(),
        ),
    ])
}

/// arrange-ui.js crossfade: each selected audio clip that meets (or overlaps) the clip before
/// it on its track crossfades with it (XFADE, or as long as it already is), and so does the
/// clip after a selected one. The `setCrossfade` commands.
pub fn crossfades(
    ix: &super::clips::Index,
    sel: &std::collections::BTreeSet<String>,
) -> Vec<Value> {
    let mut out = Vec::new();
    for list in &ix.lanes {
        let n = edit::neighbours(list);
        for (j, c) in list.iter().enumerate() {
            let Some(i) = n[j] else { continue };
            if !(sel.contains(&c.id) || sel.contains(&list[i].id)) {
                continue;
            }
            let most = c.len.min(list[i].len).max(0.0);
            let seconds = if c.xfade > 0.0 {
                c.xfade
            } else {
                XFADE.min(most)
            };
            out.push(obj(&[
                ("cmd", "setCrossfade".into()),
                ("id", Value::from(c.id.as_str())),
                ("seconds", Value::Num(seconds)),
            ]));
        }
    }
    out
}

impl Workspace {
    /// Whether one of [`USABLE`] can run now (the page's `when`s: Insert Time needs a time
    /// range, Paste Time something cut, Delete return a return picked).
    pub(crate) fn arranging_usable(&self, id: &str) -> bool {
        if !USABLE.contains(&id) {
            return false;
        }
        match id {
            "insert-time" => selection_span(&self.view.arrange).is_some() && !self.session.open,
            "paste-time" => self.arranging.time_clip.is_some(),
            "add-audio" => !cfg!(target_arch = "wasm32"),
            _ => true,
        }
    }

    fn arranged(&mut self, cmd: Value) -> Option<Value> {
        match self.apply(cmd) {
            Ok(v) => {
                self.view.arrange.answered(&v);
                Some(v)
            }
            Err(e) => {
                self.status = e.to_string();
                None
            }
        }
    }

    /// Runs one of [`USABLE`]; None when `id` isn't one of them.
    pub(crate) fn arranging_run(&mut self, id: &str) -> Option<()> {
        if !USABLE.contains(&id) {
            return None;
        }
        let sel = self.view.selected;
        match id {
            "track-up" | "track-down" => {
                let picked = self.view.arrange.sel.lanes_or(sel);
                let lanes = Lanes::of_song(self.mirror.song());
                let dir = if id == "track-up" { -1 } else { 1 };
                if let Some(to) = move_target(&lanes, &picked, dir) {
                    if let Some(v) = self.arranged(move_command(&picked, to)) {
                        self.view.selected = relaned(&v, sel);
                    }
                    self.view.reveal_selected = true;
                }
            }
            "remove-return" => match self.view.arrange.row {
                Some(l) if (RETURN_LANE..crate::automation::MASTER_LANE).contains(&l) => {
                    self.view.arrange.row = None;
                    self.arranged(obj(&[
                        ("cmd", "removeReturn".into()),
                        ("index", Value::Num((l - RETURN_LANE) as f64)),
                        ("label", "Remove return".into()),
                    ]));
                }
                _ => self.status = "Click a return track's head first".into(),
            },
            "insert-time" | "delete-time" | "duplicate-time" | "cut-time" => {
                self.view.arrange.refresh(&self.mirror);
                let Some((a, b)) = selection_span(&self.view.arrange) else {
                    self.status =
                        "Select a time range first: drag across empty space on the tracks".into();
                    return Some(());
                };
                let len = b - a;
                let name = match id {
                    "insert-time" => "Insert time",
                    "delete-time" => "Delete time",
                    "duplicate-time" => "Duplicate time",
                    _ => "Cut time",
                };
                if id == "cut-time" {
                    let v = self.arranged(obj(&[
                        ("cmd", "cutTime".into()),
                        ("a", Value::Num(a)),
                        ("b", Value::Num(b)),
                        ("label", name.into()),
                    ]));
                    if let Some(v) = v {
                        self.arranging.time_clip = Some(v.get("value").cloned().unwrap_or(v));
                        self.view.arrange.sel.clear();
                        self.status = "Cut time: paste it back with Ctrl+Shift+V".into();
                    }
                    return Some(());
                }
                let kind = &id[..id.len() - "-time".len()];
                let dup = kind == "duplicate";
                self.view.arrange.select_made = dup;
                let done = self.arranged(obj(&[
                    ("cmd", "editTime".into()),
                    ("kind", kind.into()),
                    ("a", Value::Num(a)),
                    ("b", Value::Num(b)),
                    ("label", name.into()),
                ]));
                if done.is_some() {
                    let s = &mut self.view.arrange.sel;
                    match kind {
                        "duplicate" => {
                            if let Some(t) = &mut s.time {
                                t.start = b;
                                t.end = b + len;
                            }
                        }
                        "delete" => s.clear(),
                        _ => {}
                    }
                    self.status = format!("{name}: {len:.2} s across every track");
                }
            }
            "paste-time" => {
                let Some(snap) = self.arranging.time_clip.clone() else {
                    return Some(());
                };
                let at = self.playhead();
                self.view.arrange.select_made = true;
                self.arranged(obj(&[
                    ("cmd", "pasteTime".into()),
                    ("at", Value::Num(at)),
                    ("snap", snap),
                    ("label", "Paste time".into()),
                ]));
            }
            "crossfade" => {
                self.view.arrange.refresh(&self.mirror);
                let a = &self.view.arrange;
                let cmds = match &a.index {
                    Some(ix) => crossfades(ix, &a.sel.clips),
                    None => Vec::new(),
                };
                if cmds.is_empty() {
                    self.status =
                        "Select audio clips that meet on a track to crossfade them".into();
                } else {
                    let n = cmds.len();
                    self.arranged(edit::batch("Crossfade", cmds));
                    self.status = format!(
                        "Crossfaded {n} edit{}: drag the crossfade's handle to lengthen it",
                        if n > 1 { "s" } else { "" }
                    );
                }
            }
            "crop" => self.crop(),
            "add-audio" => self.ask_audio_files(),
            _ => {}
        }
        Some(())
    }

    /// arrange-ui.js crop: the selected clips keep only what they show: audio as a new
    /// recording of just that part (a new take, the project's WAV), MIDI its notes inside it.
    fn crop(&mut self) {
        self.view.arrange.refresh(&self.mirror);
        let picked = edit::selected(&self.view.arrange);
        if picked.is_empty() {
            self.status = "Select clips to crop".into();
            return;
        }
        let mut cmds = Vec::new();
        let mut crops = Vec::new();
        let song = self.mirror.song();
        let room = song.room().as_obj().cloned().unwrap_or_default();
        for c in &picked {
            if c.is_midi() {
                crops.push(obj(&[
                    ("cmd", "cropMidi".into()),
                    ("id", Value::from(c.id.as_str())),
                ]));
                continue;
            }
            let Some(item) = song.items().iter().find(|i| {
                i.get("id").map(super::super::browser::content::value_text) == Some(c.id.clone())
            }) else {
                continue;
            };
            let Some(clip) = ripple_song::cmd::clips::clip_of(item, &room) else {
                continue;
            };
            let Some(media) = ripple_song::cmd::clips::active_take(item)
                .and_then(|t| t.get("media"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let Some(audio) = song
                .files()
                .get(media)
                .and_then(|f| f.get("data"))
                .and_then(Value::as_str)
                .and_then(ripple_bridge::media::base64)
                .and_then(|b| ripple_bridge::media::decode(&b, "audio/wav").ok())
            else {
                continue;
            };
            let rate = crate::bridge::RATE;
            let n = audio.frames();
            let s0 = ((clip.source(clip.offset) * rate).round().max(0.0) as usize).min(n);
            let s1 = ((clip.source(clip.offset + clip.len) * rate)
                .round()
                .max(0.0) as usize)
                .clamp(s0, n);
            let l = audio.left[s0..s1].to_vec();
            let r = audio.right[s0..s1].to_vec();
            if l.is_empty() {
                continue;
            }
            let id = crate::browser::load::fresh_media(song, "crop");
            let wav = if l == r {
                crate::clips::peaks::wav_f32(rate as u32, &[&l])
            } else {
                crate::clips::peaks::wav_f32(rate as u32, &[&l, &r])
            };
            let seconds = (l.len() as f64 / rate * 1000.0).round() / 1000.0;
            cmds.push(obj(&[
                ("cmd", "setFile".into()),
                ("media", Value::from(id.as_str())),
                (
                    "file",
                    obj(&[
                        ("mime", "audio/wav".into()),
                        ("data", Value::from(crate::devices::plugin::base64(&wav))),
                    ]),
                ),
            ]));
            crops.push(obj(&[
                ("cmd", "cropAudio".into()),
                ("id", Value::from(c.id.as_str())),
                ("media", Value::from(id.as_str())),
                ("mime", "audio/wav".into()),
                ("seconds", Value::Num(seconds)),
            ]));
        }
        let n = crops.len();
        if n == 0 {
            self.status = "Nothing to crop: the clips' audio isn't in the song".into();
            return;
        }
        cmds.extend(crops);
        self.arranged(edit::batch("Crop", cmds));
        self.status = format!("Cropped {n} clip{}", if n > 1 { "s" } else { "" });
    }

    /// Add audio files (Ctrl+I): the system's Open window (Windows), at the playhead on the
    /// selected track; elsewhere audio is dropped on a lane.
    fn ask_audio_files(&mut self) {
        #[cfg(windows)]
        if self.shell.files.dialogs {
            let files = rfd::FileDialog::new()
                .add_filter(
                    "Audio",
                    &[
                        "wav", "wave", "aif", "aiff", "aifc", "flac", "mp3", "ogg", "opus", "m4a",
                        "mp4", "aac", "webm",
                    ],
                )
                .pick_files();
            if let Some(files) = files {
                let at = self.playhead();
                let lane = self.view.selected;
                self.add_audio_files(&files, lane, at);
            }
            return;
        }
        self.status = "Drop audio files (WAV, AIFF, FLAC, MP3) on a track to add them".into();
    }

    /// app.js addFiles: each file converted to the project's WAV and added as a clip on
    /// `lane` from `at` (s), one after another; the last one selected. How many were added.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn add_audio_files(&mut self, files: &[std::path::PathBuf], lane: usize, at: f64) -> usize {
        let mut at = at.max(0.0);
        let mut added = 0;
        for f in files {
            let name = f
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bytes = match std::fs::read(f) {
                Ok(b) => b,
                Err(e) => {
                    self.status = format!("Can't read {}: {e}", f.display());
                    continue;
                }
            };
            match self.add_audio_bytes(&bytes, &name, lane, at) {
                Ok(end) => {
                    at = end;
                    added += 1;
                }
                Err(e) => self.status = e,
            }
        }
        added
    }

    /// One file's bytes as a clip on `lane` at `at`: where it ends.
    pub fn add_audio_bytes(
        &mut self,
        bytes: &[u8],
        name: &str,
        lane: usize,
        at: f64,
    ) -> Result<f64, String> {
        let c = crate::import::convert(bytes, name)?;
        let media = crate::browser::load::fresh_media(self.mirror.song(), name);
        let seconds = (c.seconds() * 1000.0).round() / 1000.0;
        let stem = crate::browser::content::stem(name);
        // A file with a clear beat warps to the song's tempo (song.js importFile).
        #[cfg(not(target_arch = "wasm32"))]
        let bpm = if c.seconds() <= 600.0 {
            ripple_engine::stretch::detect_tempo(&c.audio.left, &c.audio.right, crate::import::RATE)
        } else {
            None
        };
        #[cfg(target_arch = "wasm32")]
        let bpm: Option<f32> = None;
        // A long one gets a warp marker on every bar where its beats really are (song.js
        // autoWarp, from AUTO_WARP_SECONDS).
        #[cfg(not(target_arch = "wasm32"))]
        let markers: Vec<(f64, f64)> = match bpm {
            Some(b) if c.seconds() >= AUTO_WARP_SECONDS => {
                let hits = ripple_engine::stretch::transients(&c.audio.left, &c.audio.right);
                ripple_engine::autowarp::markers(&c.audio.left, &c.audio.right, Some(b), 4, &hits)
            }
            _ => Vec::new(),
        };
        #[cfg(target_arch = "wasm32")]
        let markers: Vec<(f64, f64)> = Vec::new();
        let mut add = vec![
            ("cmd", Value::from("addClip")),
            ("lane", Value::Num(lane as f64)),
            ("at", Value::Num(at)),
            ("media", Value::from(media.as_str())),
            ("mime", "audio/wav".into()),
            ("seconds", Value::Num(seconds)),
            ("takeName", "Take 1".into()),
            ("text", Value::from(stem)),
        ];
        if let Some(b) = bpm {
            add.push(("warp", {
                let mut w = vec![
                    ("on", Value::Bool(true)),
                    ("bpm", Value::Num((b as f64 * 100.0).round() / 100.0)),
                ];
                if !markers.is_empty() {
                    let ms = markers
                        .iter()
                        .map(|(s, b)| obj(&[("s", Value::Num(*s)), ("b", Value::Num(*b))]))
                        .collect();
                    w.push(("markers", Value::Arr(ms)));
                }
                obj(&w)
            }));
        }
        let file = obj(&[
            ("cmd", "setFile".into()),
            ("media", Value::from(media.as_str())),
            (
                "file",
                obj(&[
                    ("mime", "audio/wav".into()),
                    ("data", Value::from(crate::devices::plugin::base64(&c.wav))),
                ]),
            ),
        ]);
        self.bridge.add_media(&media, c.audio);
        self.view.arrange.select_made = true;
        let v = self
            .arranged(edit::batch("Add audio", vec![file, obj(&add)]))
            .ok_or_else(|| self.status.clone())?;
        let _ = v;
        self.status = format!("Added {name} ({}, converted to 48 kHz WAV)", c.kind.name());
        // Where it ends in the song (warped clips end at their beats).
        self.view.arrange.refresh(&self.mirror);
        let end = edit::selected(&self.view.arrange)
            .iter()
            .map(|e| e.end())
            .fold(at + seconds, f64::max);
        Ok(end)
    }

    /// Audio files dropped on the arrangement's lanes: added there, at the beat under the
    /// pointer. Whether the arrangement took them.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn arrange_dropped(
        &mut self,
        files: &[egui::DroppedFileHandle],
        at: Option<egui::Pos2>,
    ) -> bool {
        let Some(p) = at else { return false };
        let a = &self.view.arrange;
        if !a.lanes.contains(p) {
            return false;
        }
        let audio: Vec<std::path::PathBuf> = files
            .iter()
            .filter(|f| crate::devices::is_audio_file(f))
            .map(|f| f.path().to_path_buf())
            .collect();
        if audio.is_empty() {
            return false;
        }
        let row = a.rows.at(p.y - a.lanes.min.y + self.view.scroll_y);
        let lane = row.map(|r| a.rows.lanes[r]).unwrap_or(self.view.selected);
        let t = a.time.time((p.x - a.lanes.min.x) as f64);
        let t = self.view.arrange.snap(t, false);
        self.view.selected = lane;
        self.add_audio_files(&audio, lane, t);
        true
    }
}
