//! Saving to the User Library from the palette (N7d; app.js save-preset and save-clip,
//! browser.js savePreset and saveClip): the selected track's instrument as a user preset
//! (listed under its instrument's row), the selected clip to User Clips (a MIDI clip's notes, or
//! the part of the recording an audio clip plays). Both shown in the browser once saved.

use ripple_song::json::Value;

use crate::app::Workspace;

/// The commands it runs.
pub const USABLE: [&str; 3] = ["save-preset", "save-clip", "show-similar"];

impl Workspace {
    /// Runs `save-preset` or `save-clip`: Some(the status) when it was one of them.
    pub(crate) fn save_run(&mut self, id: &str) -> Option<String> {
        match id {
            "save-preset" => Some(self.save_instrument_preset().unwrap_or_else(|e| e)),
            "save-clip" => Some(self.save_clip().unwrap_or_else(|e| e)),
            // The browser's selected row (its menu's Show Similar names its own).
            "show-similar" => {
                let id = self.browser.selected().map(|n| n.id.clone());
                Some(match id {
                    Some(id) => self.show_similar(&id),
                    None => "Select a sample or a clip in the browser".into(),
                })
            }
            _ => None,
        }
    }

    /// The selected track's instrument as a user preset (browser.js savePreset with the
    /// track's instrumentKind, absent: the synth).
    fn save_instrument_preset(&mut self) -> Result<String, String> {
        use crate::devices::presets;
        let lane = self.view.selected;
        let saved = ripple_song::lite::saved_tracks(self.song.room());
        let t = saved
            .get(&lane)
            .copied()
            .filter(|t| ripple_song::js::truthy(t.get("instrument")))
            .ok_or("Select a track that plays an instrument")?;
        let kind = t
            .get("instrumentKind")
            .and_then(Value::as_str)
            .unwrap_or("synth")
            .to_string();
        let field = if kind == "synth" {
            "instrument"
        } else {
            kind.as_str()
        };
        // The instrument's own field, or (an instrument that plays a chain) the chain's first
        // device of its kind (presets.js capture).
        let in_chain = || {
            t.get("devices")
                .and_then(Value::as_arr)
                .and_then(|a| {
                    a.iter()
                        .find(|d| d.get("kind").and_then(Value::as_str) == Some(kind.as_str()))
                })
                .cloned()
        };
        let device = t
            .get(field)
            .filter(|v| v.as_obj().is_some())
            .cloned()
            .or_else(in_chain)
            .ok_or_else(|| {
                format!(
                    "This track has no {}.",
                    crate::devices::spec::kind_name(&kind)
                )
            })?;
        let dir = self
            .devices
            .presets_dir
            .clone()
            .ok_or("Presets are kept in the desktop app")?;
        let have = presets::list(Some(&dir));
        let name = presets::next_name(&kind, &have);
        let preset = presets::capture(
            &kind,
            &name,
            &device,
            &self.song,
            self.devices.faces.folder.as_deref(),
        );
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = presets::save(&dir, &preset)?;
            self.devices.user_presets = presets::list(Some(&dir));
            self.devices.preset_saved = Some(path);
            self.browser.set_open(true);
            Ok(format!(
                "Saved {name} (the browser lists it under {})",
                crate::devices::spec::kind_name(&kind)
            ))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = preset;
            Err("Presets are kept in the desktop app".into())
        }
    }

    /// The selected clip to User Clips (browser.js saveClip).
    fn save_clip(&mut self) -> Result<String, String> {
        let sel = &self.view.arrange.sel.clips;
        let id = match sel.len() {
            1 => sel.iter().next().cloned().unwrap_or_default(),
            _ => return Err("Select a clip to save".into()),
        };
        let x =
            ripple_song::cmd::rec::clip_as_slot(&self.song, &id).ok_or("Select a clip to save")?;
        let dir = self
            .browser
            .clips_dir
            .clone()
            .ok_or("User Clips are kept in the desktop app")?;
        let name = x
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or("Clip")
            .to_string();
        let (ext, bytes) = if x.get("kind").and_then(Value::as_str) == Some("midi") {
            (
                "json",
                super::userclips::encode_midi(&x).to_json().into_bytes(),
            )
        } else {
            ("wav", self.clip_audio(&x)?)
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = super::userclips::save(&dir, &name, ext, &bytes)?;
            self.browser.read_user_clips(Some(&path));
            Ok(format!("Saved {name} to User Clips"))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (dir, ext, bytes, name);
            Err("User Clips are kept in the desktop app".into())
        }
    }

    /// The part of the recording audio slot `x` plays (`offset`, `len` seconds), as a 48 kHz
    /// float WAV.
    fn clip_audio(&self, x: &ripple_song::json::Obj) -> Result<Vec<u8>, String> {
        let media = x.get("media").and_then(Value::as_str).unwrap_or("");
        let data = self
            .song
            .files()
            .get(media)
            .and_then(|f| f.get("data"))
            .and_then(Value::as_str)
            .and_then(ripple_bridge::media::base64)
            .ok_or("That clip's audio isn't loaded")?;
        let c = crate::import::convert(&data, "clip.wav")?;
        let rate = crate::import::RATE as f64;
        let n = c.audio.left.len();
        let offset = x
            .get("offset")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let len = x.get("len").and_then(Value::as_f64).unwrap_or(0.0).max(0.0);
        let from = ((offset * rate).floor() as usize).min(n);
        let to = (((offset + len) * rate).ceil() as usize).clamp(from, n);
        if to <= from {
            return Err("That clip plays no audio".into());
        }
        let a = ripple_bridge::Audio {
            left: c.audio.left[from..to].to_vec(),
            right: c.audio.right[from..to].to_vec(),
        };
        ripple_bridge::encode::encode(&a, ripple_bridge::encode::Format::Wav32, false)
    }
}
