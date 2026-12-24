//! A Drum Rack's kits (N7f; drumpads.js KITS and loadKit): an empty rack's card offers the
//! Ripple Kit (the factory one-shots on the pads, `tools::preset_of("Drums")`) and the Drum
//! Synth Kit (a Drum Synth voice on each pad, presets.js FACTORY_DRUM_SYNTH_KIT, kept in
//! `kits.json` by `node scripts/gen-ui-kits.mjs`). Either loads in one undo step
//! (`applyPreset` on the track, the kit's sounds first).

use ripple_song::json::Value;

use crate::app::Workspace;

/// The kits, in the page's order: (name, what `tools::preset_of` or kits.json calls it).
pub const KITS: [&str; 2] = ["Ripple Kit", "Drum Synth Kit"];

/// The Drum Synth Kit as a preset (`{kind: "drumRack", settings}`).
pub fn drum_synth_kit() -> Value {
    let all = ripple_song::json::parse(include_str!("kits.json")).expect("kits.json");
    let k = all.get("drumSynthKit").cloned().unwrap_or(Value::Null);
    let mut o = ripple_song::Obj::new();
    o.insert("kind", k.get("kind").cloned().unwrap_or(Value::Null));
    o.insert(
        "settings",
        k.get("settings").cloned().unwrap_or(Value::Null),
    );
    Value::Obj(o)
}

impl Workspace {
    /// The commands that load kit `name` onto the track on `lane`.
    pub(crate) fn kit_load_cmds(&self, lane: usize, name: &str) -> Vec<Value> {
        if name == "Ripple Kit" {
            return self.kit_cmds(lane, "Drums");
        }
        let mut p = ripple_song::Obj::new();
        p.insert("cmd", "applyPreset");
        p.insert("lane", lane as f64);
        p.insert("preset", drum_synth_kit());
        vec![Value::Obj(p)]
    }

    /// Loads the kit a Drum Rack's card asked for.
    pub(crate) fn kit_frame(&mut self) {
        let Some((lane, name)) = self.devices.cards.kit.take() else {
            return;
        };
        let cmds = self.kit_load_cmds(lane, name);
        match self.apply(crate::arrange::edit::batch(&format!("Load {name}"), cmds)) {
            Ok(_) => self.status = format!("Loaded {name}: a sound on each pad"),
            Err(e) => self.status = format!("Couldn't load {name}: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drum_synth_kit_puts_a_voice_on_each_pad() {
        let k = drum_synth_kit();
        assert_eq!(k.get("kind").and_then(Value::as_str), Some("drumRack"));
        let chains = k
            .get("settings")
            .and_then(|s| s.get("chains"))
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default();
        assert_eq!(chains.len(), 11);
        assert_eq!(chains[0].get("note").and_then(Value::as_f64), Some(36.0));
        assert!(chains.iter().all(
            |c| c
                .get("devices")
                .and_then(Value::as_arr)
                .is_some_and(|d| d[0].get("kind").and_then(Value::as_str) == Some("drumSynth"))
        ));
    }
}
