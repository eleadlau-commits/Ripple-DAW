//! Keyboard shortcuts people choose (N7c), as the page's keymap.js: every command's keys can be
//! moved; the choices are the commands whose keys differ from their defaults (`id → keys`, the
//! keys written as the page names them), kept on this computer under the page's own key
//! (`ripple-lite:keys`, in the prefs file on the desktop, localStorage in the browser), and
//! carried between computers as the page's file (`{ format: "ripple-keys/1", bindings }`), so a
//! file exported from either app imports into the other.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use ripple_song::json::{parse, Obj, Value};

use crate::commands::{Command, Commands, Place};
use crate::prefs::Prefs;

/// Where the choices are kept (keymap.js KEYS_STORE).
pub const KEYS_STORE: &str = "ripple-lite:keys";
/// The file's format (keymap.js KEYS_FORMAT).
pub const KEYS_FORMAT: &str = "ripple-keys/1";
/// The most keys one command keeps (cleanOverrides).
const MAX_KEYS: usize = 8;

/// The choices: id → keys.
pub type Overrides = BTreeMap<String, Vec<String>>;

/// Every command's default keys (the list's, and the native app's own extra commands).
pub fn defaults() -> &'static BTreeMap<String, Vec<String>> {
    static D: OnceLock<BTreeMap<String, Vec<String>>> = OnceLock::new();
    D.get_or_init(|| {
        let mut m = BTreeMap::new();
        let mut list = Commands::standard().list;
        list.extend(crate::arrange::extra_commands());
        for c in list {
            m.entry(c.id).or_insert(c.keys);
        }
        m
    })
}

/// Command `id`'s default keys.
pub fn default_keys(id: &str) -> &'static [String] {
    defaults().get(id).map(Vec::as_slice).unwrap_or(&[])
}

/// Whether a command's keys are its defaults.
pub fn is_default(c: &Command) -> bool {
    c.keys == default_keys(&c.id)
}

/// keymap.js normKey: a key name with its modifiers in one order (`shift+ctrl+z` →
/// `Ctrl+Shift+Z`); None if it is not a key.
pub fn norm_key(name: &str) -> Option<String> {
    let mut parts: Vec<String> = name.split('+').map(String::from).collect();
    if name.ends_with("++") {
        let n = parts.len();
        parts.truncate(n.saturating_sub(2));
        parts.push("=".into());
    }
    let key = parts.pop()?;
    if key.is_empty() || key.chars().count() > 24 {
        return None;
    }
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    for p in &parts {
        match p.trim().to_lowercase().as_str() {
            "ctrl" | "cmd" | "meta" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            _ => return None,
        }
    }
    let k = if key.chars().count() == 1 {
        key.to_uppercase()
    } else if key == " " {
        "Space".into()
    } else {
        key
    };
    let mut out = String::new();
    for (on, m) in [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")] {
        if on {
            out.push_str(m);
        }
    }
    out.push_str(&k);
    Some(out)
}

/// keymap.js cleanOverrides: only known commands (with `ids`), only key names, no key twice
/// on one command, at most eight.
pub fn clean(raw: &Value, ids: Option<&dyn Fn(&str) -> bool>) -> Overrides {
    let mut out = Overrides::new();
    let Some(o) = raw.as_obj() else {
        return out;
    };
    for (id, keys) in o.iter() {
        if ids.is_some_and(|known| !known(id)) {
            continue;
        }
        let Some(a) = keys.as_arr() else { continue };
        let mut list: Vec<String> = Vec::new();
        for k in a.iter().filter_map(Value::as_str).filter_map(norm_key) {
            if !list.contains(&k) {
                list.push(k);
            }
        }
        list.truncate(MAX_KEYS);
        out.insert(id.to_string(), list);
    }
    out
}

/// The choices as kept: the commands whose keys differ from their defaults.
pub fn overrides_of(list: &[Command]) -> Overrides {
    let mut out = Overrides::new();
    for c in list {
        if defaults().contains_key(&c.id) && !is_default(c) {
            out.entry(c.id.clone()).or_insert_with(|| c.keys.clone());
        }
    }
    out
}

fn to_value(o: &Overrides) -> Value {
    let mut m = Obj::new();
    for (id, keys) in o {
        m.insert(
            id.as_str(),
            Value::Arr(keys.iter().map(|k| Value::Str(k.clone())).collect()),
        );
    }
    Value::Obj(m)
}

/// keymap.js applyOverrides: the choices on their commands, every other command back on its
/// defaults.
pub fn apply(commands: &mut Commands, o: &Overrides) {
    let ids: Vec<String> = commands.list.iter().map(|c| c.id.clone()).collect();
    for id in ids {
        let keys = o
            .get(&id)
            .cloned()
            .unwrap_or_else(|| default_keys(&id).to_vec());
        commands.set_keys(&id, &keys);
    }
}

/// The choices kept on this computer.
pub fn load(prefs: &Prefs) -> Overrides {
    prefs.value(KEYS_STORE).map_or_else(Overrides::new, |v| {
        clean(v, Some(&|id: &str| defaults().contains_key(id)))
    })
}

/// Keeps the choices (none: forgets them, as saveOverrides).
pub fn save(prefs: &mut Prefs, list: &[Command]) {
    let o = overrides_of(list);
    prefs.set(KEYS_STORE, (!o.is_empty()).then(|| to_value(&o)));
}

/// keymap.js exportKeys: the file Export writes.
pub fn export(list: &[Command]) -> String {
    let mut f = Obj::new();
    f.insert("format", KEYS_FORMAT);
    f.insert("bindings", to_value(&overrides_of(list)));
    Value::Obj(f).to_json()
}

/// keymap.js importKeys: (the choices, how many were for commands this version doesn't
/// have), or why the file can't be read, in words for people.
pub fn import(text: &str) -> Result<(Overrides, usize), String> {
    let j = parse(text).map_err(|_| "This file is not a shortcuts file (it is not JSON).")?;
    let bindings = j
        .get("format")
        .and_then(Value::as_str)
        .filter(|f| *f == KEYS_FORMAT)
        .and(j.get("bindings"))
        .filter(|b| b.as_obj().is_some())
        .ok_or("This file is not a Ripple Workspace shortcuts file.")?;
    let o = clean(bindings, Some(&|id: &str| defaults().contains_key(id)));
    let all = bindings.as_obj().map_or(0, |b| b.len());
    Ok((o.clone(), all - o.len()))
}

/// Where a command's keys work, as the editor names it ('' everywhere: the page's scopeOf).
pub fn scope(place: Place) -> &'static str {
    match place {
        Place::Global => "",
        Place::PianoRoll => "Piano roll",
        Place::AutomationLane => "Automation lane",
        Place::TempoChange => "Tempo change",
        Place::WarpMarker => "Warp marker",
        Place::Take => "Take lanes",
        Place::Device => "Device",
    }
}

/// keymap.js conflictsOf: the other commands of the same place that are on `key`.
pub fn conflicts<'a>(list: &'a [Command], id: &str, key: &str) -> Vec<&'a Command> {
    let Some(place) = list.iter().find(|c| c.id == id).map(|c| c.place) else {
        return Vec::new();
    };
    list.iter()
        .filter(|c| c.id != id && c.place == place && c.keys.iter().any(|k| k == key))
        .collect()
}

/// Gives `key` to command `id`; with `take`, takes it off the others of its place first.
pub fn give(commands: &mut Commands, id: &str, key: &str, take: bool) {
    if take {
        let others: Vec<(String, Vec<String>)> = conflicts(&commands.list, id, key)
            .into_iter()
            .map(|c| {
                (
                    c.id.clone(),
                    c.keys.iter().filter(|k| *k != key).cloned().collect(),
                )
            })
            .collect();
        for (o, keys) in others {
            commands.set_keys(&o, &keys);
        }
    }
    if let Some(c) = commands.get(id) {
        let mut keys: Vec<String> = c.keys.iter().filter(|k| *k != key).cloned().collect();
        keys.push(key.to_string());
        commands.set_keys(id, &keys);
    }
}

/// Takes `key` off command `id`.
pub fn take_off(commands: &mut Commands, id: &str, key: &str) {
    if let Some(c) = commands.get(id) {
        let keys: Vec<String> = c.keys.iter().filter(|k| *k != key).cloned().collect();
        commands.set_keys(id, &keys);
    }
}

/// Command `id` back on its defaults.
pub fn reset(commands: &mut Commands, id: &str) {
    commands.set_keys(id, default_keys(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_key_names_as_the_page() {
        assert_eq!(norm_key("shift+ctrl+z").as_deref(), Some("Ctrl+Shift+Z"));
        assert_eq!(norm_key("Cmd+k").as_deref(), Some("Ctrl+K"));
        assert_eq!(norm_key("Ctrl++").as_deref(), Some("Ctrl+="));
        assert_eq!(norm_key("ArrowUp").as_deref(), Some("ArrowUp"));
        assert_eq!(norm_key("Hyper+Z"), None);
        assert_eq!(norm_key(""), None);
    }

    #[test]
    fn keeps_only_what_differs_and_reads_it_back() {
        let mut c = Commands::standard();
        assert!(overrides_of(&c.list).is_empty());
        give(&mut c, "metronome", "Alt+C", false);
        take_off(&mut c, "metronome", "C");
        let o = overrides_of(&c.list);
        assert_eq!(o.get("metronome"), Some(&vec!["Alt+C".to_string()]));
        assert_eq!(o.len(), 1);
        // The file round trip, as the page writes it.
        let text = export(&c.list);
        assert!(text.contains("\"format\":\"ripple-keys/1\""), "{text}");
        let (back, dropped) = import(&text).unwrap();
        assert_eq!(back, o);
        assert_eq!(dropped, 0);
        // Applied to a fresh list, every other command stays on its defaults.
        let mut fresh = Commands::standard();
        apply(&mut fresh, &back);
        assert_eq!(fresh.get("metronome").unwrap().keys, ["Alt+C"]);
        assert_eq!(fresh.get("undo").unwrap().keys, ["Ctrl+Z"]);
        apply(&mut fresh, &Overrides::new());
        assert_eq!(fresh.get("metronome").unwrap().keys, ["C"]);
    }

    #[test]
    fn a_page_file_imports_and_unknown_commands_are_dropped() {
        let text = r#"{"format":"ripple-keys/1","bindings":{"play":["shift+Space"],"nope":["X"],"undo":["ctrl+z","Ctrl+Z"]}}"#;
        let (o, dropped) = import(text).unwrap();
        assert_eq!(dropped, 1);
        assert_eq!(o["play"], ["Shift+Space"]);
        assert_eq!(o["undo"], ["Ctrl+Z"]);
        assert!(import("nope").unwrap_err().contains("not JSON"));
        assert!(import(r#"{"format":"x"}"#)
            .unwrap_err()
            .contains("not a Ripple Workspace"));
    }

    #[test]
    fn conflicts_are_within_a_place_and_can_be_taken() {
        let mut c = Commands::standard();
        let on_m: Vec<&str> = conflicts(&c.list, "solo", "M")
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(on_m, ["mute"]);
        // The piano roll's ArrowUp is no conflict for the arrangement's.
        assert!(conflicts(&c.list, "up", "ArrowUp").is_empty());
        give(&mut c, "solo", "M", true);
        assert!(c.get("mute").unwrap().keys.is_empty());
        assert_eq!(c.get("solo").unwrap().keys, ["S", "M"]);
        reset(&mut c, "solo");
        assert_eq!(c.get("solo").unwrap().keys, ["S"]);
    }

    #[test]
    fn kept_in_the_prefs_under_the_pages_key() {
        let mut p = Prefs::memory();
        let mut c = Commands::standard();
        give(&mut c, "loop", "Ctrl+Shift+O", false);
        save(&mut p, &c.list);
        assert!(p.value(KEYS_STORE).is_some());
        assert_eq!(load(&p)["loop"], ["Ctrl+L", "Ctrl+Shift+O"]);
        reset(&mut c, "loop");
        save(&mut p, &c.list);
        assert!(p.value(KEYS_STORE).is_none());
    }

    #[test]
    fn chords_are_named_as_the_page_names_key_presses() {
        use crate::commands::Chord;
        use egui::{Key, Modifiers};
        let n = |k, m| Chord::of_press(k, m).web_name();
        assert_eq!(
            n(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
            "Ctrl+Shift+Z"
        );
        assert_eq!(n(Key::ArrowUp, Modifiers::ALT), "Alt+ArrowUp");
        assert_eq!(n(Key::Questionmark, Modifiers::SHIFT), "?");
        assert_eq!(n(Key::Equals, Modifiers::NONE), "=");
        assert_eq!(n(Key::Minus, Modifiers::NONE), "-");
        assert_eq!(n(Key::Comma, Modifiers::COMMAND), "Ctrl+,");
        assert_eq!(n(Key::F1, Modifiers::NONE), "F1");
        assert_eq!(n(Key::Space, Modifiers::NONE), "Space");
        // Every name reads back as its chord.
        for c in Commands::standard().list {
            for (k, ch) in c.keys.iter().zip(&c.chords) {
                assert_eq!(
                    crate::commands::Chord::parse(&ch.web_name()),
                    Some(*ch),
                    "{}: {k}",
                    c.id
                );
            }
        }
    }
}
