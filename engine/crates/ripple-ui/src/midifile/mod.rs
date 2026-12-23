//! MIDI files in the song (N7d), as the page's `midifile.js`: Import a MIDI file (or drop one
//! on a track) adds its parts as MIDI tracks with the file's tempo map and time signatures, in
//! one undo step (ripple-song `importMidi`, then the synth on each new track that has no
//! instrument); Export writes the selected MIDI clip, the selected track or the whole song as
//! a type 1 file with the tempo map into the song's Exports folder. The bytes are `smf.rs`.

pub mod smf;

use ripple_song::json::Value;

use crate::app::Workspace;

/// The commands this module runs.
pub const USABLE: [&str; 4] = [
    "import-midi",
    "export-midi-clip",
    "export-midi-track",
    "export-midi-song",
];

/// What an import did (midifile.js importMidi's answer).
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub tracks: usize,
    pub notes: usize,
    pub tempo: bool,
    pub warnings: Vec<String>,
    /// The lanes the parts went on.
    pub lanes: Vec<usize>,
}

impl Imported {
    /// app.js addMidiFile's note.
    pub fn note(&self, file: &str) -> String {
        format!(
            "Imported {file}: {} MIDI track{}, {} notes{}{}",
            self.tracks,
            if self.tracks == 1 { "" } else { "s" },
            self.notes,
            if self.tempo {
                ", its tempo map and time signatures"
            } else {
                ""
            },
            if self.warnings.is_empty() {
                String::new()
            } else {
                format!(" ({})", self.warnings.join("; "))
            }
        )
    }
}

/// The song's most tracks (lite.js MAX_TRACKS).
const MAX_TRACKS: usize = 128;

impl Workspace {
    /// Runs one of [`USABLE`]: None if it isn't this module's.
    pub(crate) fn midifile_run(&mut self, id: &str) -> Option<()> {
        let what = match id {
            "import-midi" => {
                self.ask_midi_file();
                return Some(());
            }
            "export-midi-clip" => {
                let clip = self.view.arrange.sel.clips.iter().find(|c| {
                    smf::Clip::all_of(self.mirror.song().room())
                        .iter()
                        .any(|m| &m.id == *c)
                });
                match clip {
                    Some(c) => smf::What::Clip(c.clone()),
                    None => {
                        self.status = "Select a MIDI clip first".into();
                        return Some(());
                    }
                }
            }
            "export-midi-track" => smf::What::Track(self.view.selected),
            "export-midi-song" => smf::What::Song,
            _ => return None,
        };
        match self.export_midi(&what) {
            Ok(note) => self.status = note,
            Err(e) => self.status = e,
        }
        Some(())
    }

    /// Import a MIDI file: the system's Open window (Windows); elsewhere a file is dropped on a
    /// track.
    fn ask_midi_file(&mut self) {
        #[cfg(windows)]
        if self.shell.files.dialogs {
            let file = rfd::FileDialog::new()
                .add_filter("MIDI file", &["mid", "midi", "smf", "kar", "rmi"])
                .pick_file();
            if let Some(f) = file {
                let lane = self.view.selected;
                self.import_midi_path(&f, lane);
            }
            return;
        }
        self.status = "Drop a MIDI file (.mid) on a track to import it".into();
    }

    /// A MIDI file on disk imported from `lane` on; the note goes to the status line.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn import_midi_path(&mut self, path: &std::path::Path, lane: usize) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match std::fs::read(path) {
            Ok(b) => match self.import_midi_bytes(&b, &name, lane) {
                Ok(r) => self.status = r.note(&name),
                Err(e) => self.status = e,
            },
            Err(e) => self.status = format!("Can't read {}: {e}", path.display()),
        }
    }

    /// midifile.js importMidi: a MIDI file's bytes into the song, its parts as MIDI tracks on
    /// free lanes from `lane` on, with its tempo map; one undo step.
    pub fn import_midi_bytes(
        &mut self,
        bytes: &[u8],
        file_name: &str,
        lane: usize,
    ) -> Result<Imported, String> {
        let name = smf::base_name(file_name);
        let file = smf::smf_to_song(&smf::parse_smf(bytes)?, &name);
        if file.tracks.is_empty() {
            return Err(format!("{file_name} has no notes"));
        }
        let label = "Import MIDI file";
        let cmd = crate::arrange::obj(&[
            ("cmd", "importMidi".into()),
            ("lane", Value::Num(lane as f64)),
            ("tempo", file.tempo.clone().unwrap_or(Value::Null)),
            (
                "parts",
                Value::Arr(file.tracks.iter().map(smf::Part::to_value).collect()),
            ),
            ("label", label.into()),
        ]);
        self.song.begin_step(label);
        let r = self.apply(cmd);
        let made = match r {
            Ok(v) => v,
            Err(e) => {
                self.song.end_step();
                self.follow();
                return Err(format!("Couldn't import {file_name}: {e}"));
            }
        };
        let value = made.get("value").cloned().unwrap_or(made.clone());
        let placed = value.get("placed").and_then(Value::as_f64).unwrap_or(0.0) as usize;
        let lanes: Vec<usize> = value
            .get("lanes")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_f64)
                    .map(|l| l as usize)
                    .collect()
            })
            .unwrap_or_default();
        // Each new track plays the synth if it has no instrument (presets.js synthCommands).
        let bare: Vec<usize> = {
            let rows = self.mirror.tracks();
            lanes
                .iter()
                .copied()
                .filter(|&l| !rows.get(l).is_some_and(|r| r.instrument))
                .collect()
        };
        if !bare.is_empty() {
            let cmds = bare
                .iter()
                .map(|&l| {
                    crate::arrange::obj(&[
                        ("cmd", "setInstrument".into()),
                        ("lane", Value::Num(l as f64)),
                        ("kind", "synth".into()),
                    ])
                })
                .collect();
            let _ = self.apply(crate::arrange::edit::batch(label, cmds));
        }
        self.song.end_step();
        self.follow();
        if let Some(&first) = lanes.first() {
            self.view.selected = first;
            self.view.reveal_selected = true;
        }
        let mut warnings = file.warnings.clone();
        if placed < file.tracks.len() {
            warnings.push(format!(
                "{} parts left out: the song has {MAX_TRACKS} tracks at most",
                file.tracks.len() - placed
            ));
        }
        Ok(Imported {
            tracks: placed,
            notes: file.notes,
            tempo: file.tempo.is_some(),
            warnings,
            lanes,
        })
    }

    /// midifile.js exportMidi: the file's name and bytes for `what`, or why there is none.
    pub fn midi_file_of(&mut self, what: &smf::What) -> Result<(String, Vec<u8>), String> {
        let tracks: Vec<smf::TrackInfo> = {
            let room = self.mirror.song().room().clone();
            let saved = ripple_song::lite::saved_tracks(&room);
            let drums: Vec<bool> = (0..self.mirror.tracks().len())
                .map(|l| {
                    saved.get(&l).is_some_and(|t| {
                        t.get("instrumentKind").and_then(Value::as_str) == Some("drums")
                    })
                })
                .collect();
            self.mirror
                .tracks()
                .iter()
                .zip(drums)
                .map(|(r, drums)| smf::TrackInfo {
                    name: r.name.clone(),
                    drums,
                })
                .collect()
        };
        let room = self.mirror.song().room();
        let clips = smf::Clip::all_of(room);
        let Some(out) = smf::midi_export(what, room, &clips, &tracks) else {
            return Err(match what {
                smf::What::Clip(_) => "Select a MIDI clip first",
                smf::What::Track(_) => "The selected track has no MIDI clips",
                smf::What::Song => "The song has no MIDI clips",
            }
            .into());
        };
        let bytes = smf::write_smf(&out.name, &out.tempo, &out.tracks);
        Ok((smf::file_name(&out.name), bytes))
    }

    /// Writes `what` as a MIDI file into the song's Exports folder: the note for the status
    /// line.
    pub fn export_midi(&mut self, what: &smf::What) -> Result<String, String> {
        let (name, bytes) = self.midi_file_of(what)?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = self.exports_dir().join(&name);
            let at = ripple_native::export::write_export(&path, &bytes)
                .map_err(|e| format!("Couldn't export {name}: {e}"))?;
            Ok(format!("Exported {}", at.display()))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = bytes;
            Err(format!(
                "{name}: exporting files comes with the desktop app"
            ))
        }
    }

    /// MIDI files dropped on a track's lane are imported there. Whether any were.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn midi_dropped(
        &mut self,
        files: &[egui::DroppedFileHandle],
        at: Option<egui::Pos2>,
    ) -> bool {
        let midi: Vec<std::path::PathBuf> = files
            .iter()
            .map(|f| f.path().to_path_buf())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| smf::is_midi_name(&n.to_string_lossy()))
            })
            .collect();
        if midi.is_empty() {
            return false;
        }
        let lane = at
            .and_then(|p| self.lane_time_at(p))
            .map_or(self.view.selected, |(l, _)| l);
        for p in midi {
            self.import_midi_path(&p, lane);
        }
        true
    }
}
