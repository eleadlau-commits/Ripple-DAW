//! The Workspace's side of the browser (a child of `app`, so it reaches the song, the mirror
//! and the bridge): the panel on the left, where a load goes, the drops, the preview, hot-swap.

use egui::{Pos2, Stroke, Ui};
use ripple_song::json::Value;

use super::Workspace;
use crate::bridge::RATE;
use crate::browser::content::{Context, Item, Side, Src};
use crate::browser::load::{self, Target};
use crate::browser::{self, Act};
use crate::tokens as t;
use ripple_bridge::Audio;

impl Workspace {
    /// The browser on the left (while it shows): drawn before the bottom panel and the
    /// arrangement, which move over (as the page's `--browser-w`).
    pub(super) fn browser_ui(&mut self, ui: &mut Ui) {
        // N7e: in a window of its own, it is drawn there (`src/windows.rs`).
        if self.windows.browser {
            return;
        }
        self.browser_ui_in(ui, false);
    }

    /// The browser at the left of the main window, or filling its own (`window`).
    pub(crate) fn browser_ui_in(&mut self, ui: &mut Ui, window: bool) {
        if !self.browser.open && !window {
            self.browser.rect = egui::Rect::NOTHING;
            self.browser.keep(&mut self.prefs);
            return;
        }
        self.browser.follow_song(&self.song, self.mirror.version);
        if self.browser.needs_plugins() {
            let found = self.bridge.plugin_list();
            self.browser.set_plugins(&found);
        }
        // N7b: the person's presets, read when the browser is built and after a card's Save
        // (the one saved is shown).
        if self.browser.needs_user_presets() || self.devices.preset_saved.is_some() {
            let list = crate::devices::presets::list(self.devices.presets_dir.as_deref());
            self.browser.set_user_presets(&list);
            self.devices.user_presets = list;
            if let Some(path) = self.devices.preset_saved.take() {
                self.browser
                    .show(&crate::browser::content::user_preset_id(&path));
            }
        }
        self.preview_on_beat(ui.ctx());
        if std::mem::take(&mut self.browser.analyse_wanted) {
            let n = self.hear_listed();
            if n > 0 {
                self.status = format!("Heard {n} sounds");
            }
            self.browser.dirty();
        }
        // N7d: the person's clips (User Clips).
        if self.browser.needs_user_clips() {
            self.browser.read_user_clips(None);
        }
        let screen = ui.ctx().content_rect().width();
        let width = if window {
            ui.max_rect().width()
        } else {
            browser::clamp_width(self.browser.width, screen)
        };
        let enabled = !self.palette.open && !self.prompt_open();
        let track = self.hot_track_name();
        let now = self
            .browser
            .previewing
            .as_ref()
            .and_then(|id| self.browser.node(id))
            .map(|n| n.name.clone());
        let mut acts = Vec::new();
        if window {
            let cx = browser::view::ViewCx {
                enabled,
                track: &track,
                now: now.as_deref(),
            };
            let r = ui.max_rect();
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r));
            acts = browser::view::show(&mut inner, &mut self.browser, cx);
        } else {
            egui::Panel::left("browser")
                .exact_size(width)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(t::PANEL)
                        .stroke(Stroke::new(1.0, t::LINE)),
                )
                .show(ui, |ui| {
                    acts = browser::view::show(
                        ui,
                        &mut self.browser,
                        browser::view::ViewCx {
                            enabled,
                            track: &track,
                            now: now.as_deref(),
                        },
                    );
                });
        }
        self.browser_acts(acts);
        self.devices.hot_on = self
            .browser
            .hot
            .as_ref()
            .and_then(|c| c.id.clone().map(|id| (c.lane, id)));
        self.browser.keep(&mut self.prefs);
    }

    fn hot_track_name(&mut self) -> String {
        let Some(lane) = self.browser.hot.as_ref().map(|c| c.lane) else {
            return String::new();
        };
        if lane == crate::automation::MASTER_LANE {
            return "Master".into();
        }
        if lane >= crate::automation::RETURN_LANE {
            return format!(
                "Return {}",
                (b'A' + (lane - crate::automation::RETURN_LANE) as u8) as char
            );
        }
        self.mirror
            .tracks()
            .get(lane)
            .map_or(String::new(), |r| r.name.clone())
    }

    /// Does what the browser asked.
    pub(crate) fn browser_acts(&mut self, acts: Vec<Act>) {
        for a in acts {
            match a {
                Act::Status(s) => self.status = s,
                Act::Load(id, target) => self.browser_load(&id, target),
                Act::Drop(id, at) => match self.drop_target(&id, at) {
                    Some(target) => self.browser_load(&id, Some(target)),
                    None => {
                        self.status = if self.session.open && !self.mixer.inline() {
                            "Drop it on a slot, a track or the devices".into()
                        } else {
                            "Drop it on a track, the empty space under them or the devices".into()
                        }
                    }
                },
                Act::Preview(id) => self.preview(id),
                Act::AddFolder => self.add_folder(),
                Act::Similar(id) => self.status = self.show_similar(&id),
                Act::Rename(id, name) => self.rename_own(&id, &name),
                Act::Delete(id) => self.delete_own(&id),
            }
        }
    }

    /// The system's folder picker, then the folder in Places (Windows).
    fn add_folder(&mut self) {
        #[cfg(windows)]
        if let Some(p) = rfd::FileDialog::new().pick_folder() {
            self.browser.add_place(p);
        }
    }

    /// A card's ⇄: the browser shows what fits that device's place, Enter loads there.
    pub(super) fn hot_swap(&mut self, h: crate::devices::HotSwap) {
        let side = if h.inst {
            Side::Instrument
        } else {
            browser::content::side_of(&h.kind)
        };
        let lane = h.lane;
        let c = Context {
            lane,
            id: (!h.inst).then(|| h.id.clone()),
            kind: Some(h.kind.clone()),
            side,
            name: h.title.clone(),
            audio_only: lane >= crate::automation::RETURN_LANE,
        };
        let same = self
            .browser
            .hot
            .as_ref()
            .is_some_and(|x| x.lane == c.lane && x.id == c.id && x.kind == c.kind);
        self.browser.hot_swap(Some(c));
        self.status = if same {
            "Hot-Swap ended".into()
        } else {
            format!(
                "Hot-Swap: {} · Enter loads in its place · Esc ends",
                h.title
            )
        };
    }

    /// The lane whose chain the device panel shows.
    fn chain_lane(&self) -> usize {
        self.view.arrange.row.unwrap_or(self.view.selected)
    }

    /// Where Enter (or a double-click) loads a row: the hot-swapped place; a device, a preset or
    /// a plug-in into the chain shown; a sample or a clip into the Session View's selected slot
    /// while the grid shows; anything else onto the selected track at the playhead.
    fn default_target(&self, item: &Item) -> Target {
        if let Some(c) = &self.browser.hot {
            return Target::Replace {
                lane: c.lane,
                id: c.id.clone(),
                inst: c.id.is_none() && c.side == Side::Instrument,
            };
        }
        match item {
            Item::Device(_)
            | Item::Preset(..)
            | Item::Plugin(_)
            | Item::MidiFx(_)
            | Item::UserPreset(_) => Target::Chain {
                lane: self.chain_lane(),
                index: None,
                into: None,
            },
            Item::Sample(_) | Item::Clip { .. } | Item::UserClip(_) if !self.mixer.inline() => {
                match self.session.selected_slot() {
                    Some((lane, scene)) => Target::Slot { lane, scene },
                    None => Target::Track {
                        lane: self.view.selected,
                        at: None,
                    },
                }
            }
            _ => Target::Track {
                lane: self.view.selected,
                at: None,
            },
        }
    }

    /// What is under a point a row was let go at: a Drum Rack's pad, a rack's chain or the
    /// device panel; a Session View slot; a track's head or lane (at that time, on the beat);
    /// the empty space under the tracks (a new track).
    pub fn drop_target(&mut self, _id: &str, at: Pos2) -> Option<Target> {
        if self.devices.shown
            && !self.windows.devices
            && self.devices.rect.contains(at)
            && !self.roll.showing()
            && !self.clip_view.showing()
        {
            if let Some((_, lane, rack, note)) = self
                .devices
                .cards
                .pad_zones
                .iter()
                .find(|z| z.0.contains(at))
            {
                return Some(Target::Pad {
                    lane: *lane,
                    rack: rack.clone(),
                    note: *note,
                });
            }
            let lane = self.chain_lane();
            if let Some(z) = self
                .devices
                .cards
                .drops
                .iter()
                .rev()
                .find(|z| z.rect.contains(at))
            {
                return Some(Target::Chain {
                    lane,
                    index: None,
                    into: Some((z.rack.clone(), z.chain)),
                });
            }
            return Some(Target::Chain {
                lane,
                index: None,
                into: None,
            });
        }
        if self.mixer.inline() {
            return None;
        }
        // The Session View's grid (all of the window, or above the arrangement).
        if self.session.covers(at) {
            return self
                .session
                .slot_at(at)
                .map(|(lane, scene)| Target::Slot { lane, scene });
        }
        if self.session.open && self.session.full {
            return None;
        }
        let lanes = self.view.arrange.lanes;
        // The heads sit left of the lanes, in the same rows.
        let area =
            egui::Rect::from_min_max(egui::pos2(self.browser.rect.max.x, lanes.min.y), lanes.max);
        if !area.contains(at) {
            return None;
        }
        let time = (at.x >= lanes.min.x).then(|| {
            let t = self
                .view
                .arrange
                .time
                .time((at.x - lanes.min.x) as f64)
                .max(0.0);
            let empty = ripple_song::Obj::new();
            let map =
                ripple_song::tempo::TempoMap::of_room(self.song.room().as_obj().unwrap_or(&empty));
            map.time_at(map.beat_at(t).round()).max(0.0)
        });
        let rows = self.view.arrange.rows();
        match rows.at(at.y - lanes.min.y + self.view.scroll_y) {
            Some(r) => Some(Target::Track {
                lane: rows.lanes[r],
                at: time,
            }),
            None => Some(Target::NewTrack { at: time }),
        }
    }

    /// Loads browser row `id` onto `target` (None: where Enter loads it), one undo step.
    pub fn browser_load(&mut self, id: &str, target: Option<Target>) {
        let Some(node) = self.browser.node(id).cloned() else {
            return;
        };
        if !node.item.loadable() {
            return;
        }
        let target = target.unwrap_or_else(|| self.default_target(&node.item));
        let sample = match self.sample_for(&node.item, &node.name, &target) {
            Ok(s) => s,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let lane_of = |t: &Target| match t {
            Target::Track { lane, .. }
            | Target::Chain { lane, .. }
            | Target::Pad { lane, .. }
            | Target::Slot { lane, .. }
            | Target::Replace { lane, .. } => Some(*lane),
            Target::NewTrack { .. } => None,
        };
        let pad = lane_of(&target).and_then(|l| {
            self.devices
                .cards
                .pad
                .iter()
                .find(|((pl, _), _)| *pl == l)
                .map(|((_, rack), note)| (rack.clone(), *note))
        });
        let cx = load::Cx {
            song: &self.song,
            playhead: self.playhead(),
            native: cfg!(not(target_arch = "wasm32")),
            pad,
        };
        let new_lane = ripple_song::lite::track_count(&self.song);
        match load::plan(&node.item, &node.name, &target, &cx, sample.as_ref()) {
            Ok(plan) => match self.command(plan.cmd) {
                Ok(()) => {
                    self.status = plan.status;
                    match target {
                        Target::NewTrack { .. } => {
                            self.view.selected = new_lane;
                            self.view.reveal_selected = true;
                        }
                        Target::Track { lane, .. } if lane < crate::automation::RETURN_LANE => {
                            self.view.selected = lane;
                        }
                        _ => {}
                    }
                    if let Target::Replace { .. } = target {
                        self.follow_hot_swap(&node.item);
                    }
                    if let Target::Slot { lane, scene } = &target {
                        self.with_session(|s, cx, _| s.loaded_into(cx, *lane, scene));
                    }
                }
                Err(e) => self.status = e,
            },
            Err(e) => self.status = e,
        }
    }

    /// After a hot-swap the device in that place may have a new id (another kind took its
    /// place): the browser swaps that one next.
    fn follow_hot_swap(&mut self, item: &Item) {
        let Some(c) = self.browser.hot.clone() else {
            return;
        };
        let Some(old) = c.id.clone() else { return };
        let owners = ripple_song::devices::song_owners(&self.song).ok();
        let devs = owners
            .and_then(|o| o.tracks.into_iter().nth(c.lane))
            .map(|o| o.devices)
            .unwrap_or_default();
        let still = devs.iter().any(|d| {
            d.get("id").map(browser::content::value_text).as_deref() == Some(old.as_str())
        });
        if still {
            return;
        }
        let kind = browser::content::row_kind(item);
        let fresh = devs
            .iter()
            .rev()
            .find(|d| d.get("kind").and_then(Value::as_str) == kind.as_deref())
            .and_then(|d| d.get("id").map(browser::content::value_text));
        if let Some(h) = self.browser.hot.as_mut() {
            h.id = fresh;
            h.kind = kind;
        }
    }

    /// The audio a row loads as a sample (a sample row; an audio clip loaded onto a pad), read
    /// and made the project's WAV.
    fn sample_for(
        &self,
        item: &Item,
        name: &str,
        target: &Target,
    ) -> Result<Option<load::Sample>, String> {
        match item {
            Item::Sample(src) => {
                let bytes = self.read_src(src)?;
                load::sample_of(&self.song, src, name, bytes.as_deref()).map(Some)
            }
            // (Into a slot a song's clip is copied as it is: `clipToSlot`.)
            Item::Clip { id, midi: false } if matches!(target, Target::Pad { .. }) => {
                let (media, name) = load::clip_media(&self.song, id)
                    .ok_or("That clip's audio isn't in the song")?;
                load::sample_of(&self.song, &Src::Media { media, item: None }, &name, None)
                    .map(Some)
            }
            _ => Ok(None),
        }
    }

    /// A file's bytes (the desktop reads it from its folder).
    pub(crate) fn read_src(&self, src: &Src) -> Result<Option<Vec<u8>>, String> {
        match src {
            #[cfg(not(target_arch = "wasm32"))]
            Src::File(p) => std::fs::read(p)
                .map(Some)
                .map_err(|e| format!("Can't read {}: {e}", p.display())),
            _ => Ok(None),
        }
    }

    /// A row's audio, decoded (the preview).
    pub(crate) fn row_audio(&self, item: &Item) -> Option<Audio> {
        let decode_media = |media: &str| {
            let f = self.song.files().get(media)?;
            let data = f.get("data").and_then(Value::as_str)?;
            let b = ripple_bridge::media::base64(data)?;
            ripple_bridge::media::decode(&b, "audio/wav").ok()
        };
        match item {
            Item::Sample(Src::Factory(k)) => {
                let s = browser::kit::sound(k)?;
                Some(Audio {
                    right: s.clone(),
                    left: s,
                })
            }
            Item::Sample(Src::Media { media, .. }) => decode_media(media),
            Item::Sample(src @ (Src::File(_) | Src::Bytes(_))) => {
                let bytes = match src {
                    Src::Bytes(b) => b.as_ref().clone(),
                    _ => self.read_src(src).ok()??,
                };
                let name = match src {
                    Src::File(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()),
                    _ => None,
                };
                crate::import::decode(&bytes, name.as_deref().unwrap_or("")).ok()
            }
            Item::Clip { id, midi: false } => {
                let (media, _) = load::clip_media(&self.song, id)?;
                decode_media(&media)
            }
            _ => None,
        }
    }

    /// Hears row `id` on the preview (None: stops it).
    fn preview(&mut self, id: Option<browser::index::Id>) {
        let Some(id) = id else {
            self.bridge.preview(None, 0.0);
            self.browser.previewing = None;
            return;
        };
        let Some(item) = self.browser.node(&id).map(|n| n.item.clone()) else {
            return;
        };
        self.browser.pending = None;
        match self.row_audio(&item) {
            Some(a) => {
                let (a, delay) = self.synced(&id, a);
                if delay > 0.0 {
                    // Heard on the next beat (the playhead's frame it starts at).
                    self.bridge.preview(None, 0.0);
                    let at = self.bridge.transport().position + delay * RATE;
                    self.browser.pending = Some((a, at, id.clone()));
                } else {
                    self.bridge.preview(Some(a), self.browser.volume);
                }
                self.browser.previewing = Some(id);
            }
            None => {
                self.bridge.preview(None, 0.0);
                self.browser.previewing = None;
                if let Item::Sample(Src::File(p)) = item {
                    self.status = format!(
                        "{}: couldn't be read (WAV, AIFF, FLAC and MP3 play)",
                        p.display()
                    );
                }
            }
        }
    }

    /// Audio files dropped on the browser (the desktop): listed in Places › Dropped Files.
    /// Whether the browser took them.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn browser_dropped(
        &mut self,
        files: &[egui::DroppedFileHandle],
        at: Option<Pos2>,
    ) -> bool {
        if !self.browser.open || !at.is_some_and(|p| self.browser.rect.contains(p)) {
            return false;
        }
        let mut any = false;
        for f in files {
            let path = f.path().to_path_buf();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if !browser::content::is_audio_name(&name) {
                continue;
            }
            self.browser.add_dropped(&name, Src::File(path));
            any = true;
        }
        any
    }
}

impl Workspace {
    /// N7d Sync (preview.js playNative): sound `a` of row `id` at the song's tempo with its
    /// pitch kept, and the seconds to wait for the next beat while the song plays (0: now).
    fn synced(&mut self, id: &str, a: Audio) -> (Audio, f64) {
        use crate::browser::sync;
        let secs = a.frames() as f64 / RATE;
        if !self.browser.sync || !(sync::MIN_SECONDS..=sync::MAX_SECONDS).contains(&secs) {
            return (a, 0.0);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let bpm = *self
            .browser
            .tempos
            .entry(id.to_string())
            .or_insert_with(|| {
                ripple_engine::stretch::detect_tempo(&a.left, &a.right, RATE as u32)
            });
        #[cfg(target_arch = "wasm32")]
        let bpm: Option<f32> = None;
        let Some(bpm) = bpm else {
            return (a, 0.0);
        };
        let tempo = ripple_song::time::tempo_of(self.song.room().get("tempo"));
        let song_bpm = tempo.get("bpm").and_then(Value::as_f64).unwrap_or(120.0);
        let offset = tempo
            .get("startOffset")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let rate = sync::sync_rate(Some(bpm as f64), song_bpm);
        let tr = self.bridge.transport();
        let delay = if tr.playing {
            sync::to_next_beat(tr.position / RATE, song_bpm, offset)
        } else {
            0.0
        };
        if (rate - 1.0).abs() < 1e-4 {
            return (a, delay);
        }
        if let Some((k, r, s)) = &self.browser.synced {
            if k == id && (r - rate).abs() < 1e-6 {
                return (s.clone(), delay);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let out = {
            let (left, right) = ripple_engine::stretch::stretch(&a.left, &a.right, 1.0 / rate);
            Audio { left, right }
        };
        #[cfg(target_arch = "wasm32")]
        let out = a;
        self.browser.synced = Some((id.to_string(), rate, out.clone()));
        (out, delay)
    }

    /// A synced preview starts once the playhead reaches its beat (called each frame).
    pub(super) fn preview_on_beat(&mut self, ctx: &egui::Context) {
        let Some((_, at, _)) = &self.browser.pending else {
            return;
        };
        let tr = self.bridge.transport();
        if !tr.playing || tr.position + 0.5 >= *at {
            if let Some((a, _, id)) = self.browser.pending.take() {
                if self.browser.previewing.as_ref() == Some(&id) {
                    self.bridge.preview(Some(a), self.browser.volume);
                }
            }
        } else {
            ctx.request_repaint();
        }
    }
}
