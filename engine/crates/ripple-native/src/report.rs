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
