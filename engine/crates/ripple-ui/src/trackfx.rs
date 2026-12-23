//! The track toggles and the returns' and master's commands (N7d), as the page's app.js:
//! EQ and Compressor on or off on the selected track (`eq` Ctrl+Alt+E, `comp` Ctrl+Alt+C:
//! toggleFx, `setTrack`), Insert a return track with a reverb or a delay (`add-return`
//! Ctrl+Alt+T, `add-return-delay`: `addReturn`, its chain shown in the device panel) and the
//! master chain in the device panel (`master` Ctrl+M: showMaster, again to go back to the
//! track's).

use ripple_song::json::Value;

use crate::app::Workspace;
use crate::automation::{MASTER_LANE, RETURN_LANE};

/// The commands this module runs.
pub const USABLE: [&str; 5] = ["eq", "comp", "add-return", "add-return-delay", "master"];

/// lite.js MAX_RETURNS.
pub const MAX_RETURNS: usize = 8;

/// Whether a saved track's built-in `part` ("eq", "comp") is on: its device in the chain if it
/// has one (lite.js keeps the two in step), else the field.
pub fn part_on(track: Option<&Value>, part: &str) -> bool {
    let Some(t) = track else { return false };
    if let Some(d) = t.get("devices").and_then(Value::as_arr).and_then(|a| {
        a.iter()
            .find(|d| d.get("id").and_then(Value::as_str) == Some(part))
    }) {
        return ripple_song::js::truthy(d.get("on"));
    }
    ripple_song::js::truthy(t.get(part).and_then(|p| p.get("on")))
}

impl Workspace {
    /// Runs one of [`USABLE`]: None if it isn't this module's.
    pub(crate) fn trackfx_run(&mut self, id: &str) -> Option<()> {
        match id {
            "eq" | "comp" => self.toggle_fx(id),
            "add-return" | "add-return-delay" => self.add_return(if id == "add-return" {
                "reverb"
            } else {
                "delay"
            }),
            "master" => self.show_master(),
            _ => return None,
        }
        Some(())
    }

    /// Whether `part` is on on track `lane`.
    pub fn fx_on(&self, lane: usize, part: &str) -> bool {
        let room = self.mirror.song().room();
        let saved = ripple_song::lite::saved_tracks(room);
        part_on(saved.get(&lane).copied(), part)
    }

    /// app.js toggleFx: the selected track's EQ or compressor on or off.
    fn toggle_fx(&mut self, part: &str) {
        let lane = self.view.selected;
        let Some(row) = self.mirror.tracks().get(lane).cloned() else {
            return;
        };
        let on = self.fx_on(lane, part);
        let label = if part == "eq" {
            "EQ on/off"
        } else {
            "Compressor on/off"
        };
        // song.js setTracks: a built-in device's settings go through `setTrackPart`.
        let cmd = crate::arrange::obj(&[
            ("cmd", "setTrackPart".into()),
            ("lane", Value::Num(lane as f64)),
            (
                "changes",
                crate::arrange::obj(&[(part, crate::arrange::obj(&[("on", Value::Bool(!on))]))]),
            ),
            ("label", label.into()),
        ]);
        match self.apply(cmd) {
            Ok(_) => {
                let what = if part == "eq" { "EQ" } else { "Compressor" };
                self.status = format!("{what} {}: {}", if on { "off" } else { "on" }, row.name);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// How many return tracks the song has.
    pub fn returns_count(&self) -> usize {
        ripple_song::devices::song_returns(self.mirror.song()).map_or(0, |r| r.len())
    }

    /// app.js addReturn: a return track with a reverb or a delay, its chain shown in the
    /// device panel.
    pub fn add_return(&mut self, kind: &str) {
        if self.returns_count() >= MAX_RETURNS {
            self.status = format!("{MAX_RETURNS} return tracks is the most");
            return;
        }
        let cmd = crate::arrange::obj(&[
            ("cmd", "addReturn".into()),
            ("kind", kind.into()),
            ("label", "Add return track".into()),
        ]);
        match self.apply(cmd) {
            Ok(v) => {
                let made = v
                    .get("value")
                    .and_then(Value::as_f64)
                    .or_else(|| v.as_f64());
                match made {
                    Some(n) => {
                        let n = n as usize;
                        // Its chain in the device panel (app.js selectReturn); the clips let go.
                        self.view.arrange.sel.clear();
                        self.view.arrange.row = Some(RETURN_LANE + n);
                        self.devices.shown = true;
                        self.status = format!(
                            "Return {} added: turn up its send on a track",
                            (b'A' + n as u8) as char
                        );
                    }
                    None => self.status = format!("{MAX_RETURNS} return tracks is the most"),
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Whether the device panel shows the master's chain.
    pub fn master_shown(&self) -> bool {
        self.view.arrange.row == Some(MASTER_LANE)
    }

    /// app.js showMaster (Ctrl+M): the master chain in the device panel in place of the
    /// selected track's; again, the track's.
    fn show_master(&mut self) {
        if self.master_shown() {
            self.view.arrange.row = None;
            self.status = "The selected track's devices".into();
        } else {
            self.view.arrange.row = Some(MASTER_LANE);
            self.devices.shown = true;
            self.status = "The master chain: EQ, glue compressor, limiter and loudness".into();
        }
    }
}
