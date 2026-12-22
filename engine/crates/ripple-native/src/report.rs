//! What a problem report says about the plug-ins (the page's Report a problem,
//! `app/web/lite/report.js`, asks the desktop app, which asks here): each plug-in on a track,
//! whether it runs in a sandbox, whether that crashed, and how many blocks it was late.

use crate::plugin::Control;
use crate::Backend;
use ripple_vst3::ClassInfo;
use serde_json::{json, Value};

impl Backend {
    /// Every plug-in loaded on a track, by track then slot, and whether plug-ins loaded from
    /// now on go into sandboxes: `{ sandbox, list: [row] }` (rows as [`plugin_row`]).
    pub fn plugin_report(&self) -> Value {
        let mut keys: Vec<&(usize, i32)> = self.plugins.keys().collect();
        keys.sort();
        let list: Vec<Value> = keys
            .into_iter()
            .map(|k| {
                let p = &self.plugins[k];
                let late = match p {
                    Control::Sandboxed(s) => s.late(),
                    Control::Local(_) => 0,
                };
                plugin_row(k.0, k.1, p.info(), p.sandboxed(), p.crashed(), late)
            })
            .collect();
        json!({ "sandbox": self.sandbox, "list": list })
    }
}

/// A loaded plug-in as a native UI shows it on its card (ripple-bridge `plugin_status`).
#[derive(Clone, Debug, PartialEq)]
pub struct PluginState {
    pub track: usize,
    /// -1 the instrument, 0.. the effects.
    pub slot: i32,
    pub name: String,
    pub vendor: String,
    pub instrument: bool,
    /// Runs in a sandbox of its own (a crash only bypasses it).
    pub sandboxed: bool,
    /// Its sandbox crashed: bypassed until loaded again.
    pub crashed: bool,
    /// Blocks its sandbox answered too late for, of the blocks it played.
    pub late: (u64, u64),
    /// The delay it adds, frames (compensated).
    pub latency: u32,
    /// It has a window of its own that can be shown.
    pub editor: bool,
}

impl Backend {
    /// Every loaded plug-in, by track then slot ([`PluginState`]).
    pub fn plugin_states(&self) -> Vec<PluginState> {
        let mut keys: Vec<&(usize, i32)> = self.plugins.keys().collect();
        keys.sort();
        keys.into_iter()
            .map(|k| {
                let p = &self.plugins[k];
                let info = p.info();
                PluginState {
                    track: k.0,
                    slot: k.1,
                    name: info.name.clone(),
                    vendor: info.vendor.clone(),
                    instrument: info.is_instrument(),
                    sandboxed: p.sandboxed(),
                    crashed: p.crashed(),
                    late: p.late(),
                    latency: p.latency(),
                    editor: p.has_editor(),
                }
            })
            .collect()
    }

    /// The parameters of the plug-in in `slot` of `track` (none where there is none), with
    /// each value's text.
    pub fn plugin_params(&self, track: usize, slot: i32) -> Vec<(ripple_vst3::Param, String)> {
        self.plugins.get(&(track, slot)).map_or(Vec::new(), |p| {
            p.params()
                .into_iter()
                .map(|q| {
                    let text = p.param_text(q.id, q.value);
                    (q, text)
                })
                .collect()
        })
    }

    /// The text the plug-in shows for parameter `id` at `value`.
    pub fn plugin_param_text(
        &self,
        track: usize,
        slot: i32,
        id: u32,
        value: f64,
    ) -> Option<String> {
        self.plugins
            .get(&(track, slot))
            .map(|p| p.param_text(id, value))
    }

    /// The plug-in's settings as the song keeps them (`setPluginState`).
    pub fn plugin_state(&self, track: usize, slot: i32) -> Option<Vec<u8>> {
        self.plugins.get(&(track, slot)).map(|p| p.state())
    }

    /// Where [`Backend::handle`]'s `plugins` looks for VST3 plug-ins (the standard folders by
    /// default).
    pub fn set_plugin_folders(&mut self, folders: Vec<std::path::PathBuf>) {
        self.folders = folders;
    }

    /// Whether plug-ins loaded from now on go into sandboxes of their own.
    pub fn sandboxing(&self) -> bool {
        self.sandbox
    }
}

/// One plug-in's row: its track and slot (-1 the instrument), its name, vendor and categories,
/// whether it runs in a sandbox, whether that crashed, and the blocks its sandbox answered too
/// late for (bypassed, or silent for an instrument; always 0 in the app).
pub fn plugin_row(
    track: usize,
    slot: i32,
    info: &ClassInfo,
    sandboxed: bool,
    crashed: bool,
    late: u64,
) -> Value {
    json!({
        "track": track,
        "slot": slot,
        "name": info.name,
        "vendor": info.vendor,
        "categories": info.categories,
        "instrument": info.is_instrument(),
        "sandboxed": sandboxed,
        "crashed": crashed,
        "late": late,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_says_where_it_runs_and_how_late_it_was() {
        let info = ClassInfo {
            cid: [0; 16],
            name: "Verb".into(),
            vendor: "V".into(),
            categories: "Fx|Reverb".into(),
        };
        let r = plugin_row(3, -1, &info, true, false, 12);
        assert_eq!(r["track"], 3);
        assert_eq!(r["slot"], -1);
        assert_eq!(r["name"], "Verb");
        assert_eq!(r["sandboxed"], true);
        assert_eq!(r["crashed"], false);
        assert_eq!(r["late"], 12);
        assert_eq!(r["instrument"], false);
    }

    #[test]
    fn a_backend_with_no_plugins_reports_an_empty_list_and_its_sandbox_setting() {
        let (b, _engine) = Backend::new(crate::config(64));
        let r = b.plugin_report();
        assert_eq!(r["list"], json!([]));
        assert_eq!(r["sandbox"], crate::plugin::SANDBOX_BY_DEFAULT);
    }
}
