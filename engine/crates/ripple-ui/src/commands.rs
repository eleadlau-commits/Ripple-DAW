//! The command system: today's commands (`app/web/lite/fixtures/commands.json`, which
//! `scripts/check-lite-help.cjs` keeps in step with the page: the same ids, names and default
//! keys), the keys parsed into chords, and the keymap that finds what a key press runs.
//!
//! The same key runs different commands in different places (ArrowUp: the track above, the piano
//! roll's transpose, a tempo change's bpm...). Each command's place is read from its id, as the
//! page groups them; a key runs the first command, in the list's order, whose place is active.

use egui::{Key, Modifiers};
use ripple_song::json::{self, Value};

/// The page's command list, as the page writes it.
pub const COMMANDS_JSON: &str = include_str!("../../../../app/web/lite/fixtures/commands.json");

/// Where a command's keys work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// Anywhere (the arrangement, the transport, the song).
    Global,
    /// The piano roll is open.
    PianoRoll,
    /// An automation lane has the keyboard.
    AutomationLane,
    /// A tempo change is selected.
    TempoChange,
    /// A warp marker is selected.
    WarpMarker,
    /// A take range is selected (comping).
    Take,
    /// A device is picked.
    Device,
}

impl Place {
    /// The place of a command, from its id (the page's own grouping).
    pub fn of(id: &str) -> Place {
        const TEMPO: [&str; 5] = [
            "tempo-up",
            "tempo-down",
            "tempo-left",
            "tempo-right",
            "tempo-delete",
        ];
        const WARP: [&str; 5] = [
            "warp-prev",
            "warp-next",
            "warp-left",
            "warp-right",
            "warp-delete",
        ];
        if id.starts_with("roll-") {
            Place::PianoRoll
        } else if id.starts_with("auto-key-") {
            Place::AutomationLane
        } else if TEMPO.contains(&id) {
            Place::TempoChange
        } else if WARP.contains(&id) {
            Place::WarpMarker
        } else if id.starts_with("take-") && id != "take-lanes" {
            Place::Take
        } else if id.starts_with("device-") {
            Place::Device
        } else {
            Place::Global
        }
    }
}

/// A key with its modifiers, as the list writes it (`Ctrl+Shift+Z`). `Ctrl` is the command
/// key: Ctrl on Windows and Linux, Cmd on a Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: Key,
}

impl Chord {
    /// Reads `Ctrl+Alt+Shift+Key` (the modifiers in any order); None for a key egui doesn't have.
    pub fn parse(s: &str) -> Option<Chord> {
        let mut c = Chord {
            ctrl: false,
            alt: false,
            shift: false,
            key: Key::Space,
        };
        // The key is what follows the last `+` ("Ctrl++" would be the plus key).
        let (mods, key) = match s.rfind('+') {
            Some(i) if i + 1 < s.len() => (&s[..i], &s[i + 1..]),
            _ => ("", s),
        };
        for m in mods.split('+').filter(|m| !m.is_empty()) {
            match m {
                "Ctrl" | "Cmd" => c.ctrl = true,
                "Alt" => c.alt = true,
                "Shift" => c.shift = true,
                _ => return None,
            }
        }
        c.key = Key::from_name(key)?;
        Some(c)
    }

    /// Whether a key press with `m` held is this chord. A symbol typed with Shift (`?`) needs
    /// no Shift written.
    pub fn matches(&self, key: Key, m: Modifiers) -> bool {
        let symbol = matches!(
            self.key,
            Key::Questionmark | Key::Equals | Key::Minus | Key::Period | Key::Comma | Key::Plus
        );
        key == self.key
            && m.command == self.ctrl
            && m.alt == self.alt
            && (m.shift == self.shift || (symbol && !self.shift))
    }

    /// The chord as the page names a key press (commands.js keyName; how the list and the
    /// saved shortcuts write it): `Ctrl+Alt+Shift+Key`, arrows as `ArrowUp`, a symbol as typed
    /// (`=`, `?`: no Shift written), a letter capital.
    pub fn web_name(&self) -> String {
        let symbol = web_key(self.key);
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        if self.shift && !(symbol.len() == 1 && !symbol.chars().all(|c| c.is_ascii_alphanumeric()))
        {
            s.push_str("Shift+");
        }
        s.push_str(symbol);
        s
    }

    /// The chord of a key press (`key` with `m` held).
    pub fn of_press(key: Key, m: Modifiers) -> Chord {
        Chord {
            ctrl: m.command,
            alt: m.alt,
            shift: m.shift,
            key,
        }
    }

    /// The chord as people read it (`Ctrl+Shift+Z`, `Space`, `=`).
    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str(if cfg!(target_os = "macos") {
                "Cmd+"
            } else {
                "Ctrl+"
            });
        }
        if self.alt {
            s.push_str("Alt+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        s.push_str(key_name(self.key));
        s
    }
}

/// A key as the page names it (`ArrowUp`, `=`, `A`, `F1`, `Escape`).
pub fn web_key(k: Key) -> &'static str {
    match k {
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::Minus => "-",
        // keyName: "+" is the "=" key.
        Key::Plus | Key::Equals => "=",
        k if k.symbol_or_name().len() == 1 && k.symbol_or_name().is_ascii() => k.symbol_or_name(),
        k => k.name(),
    }
}

/// A key's name as shown (in characters every font has: arrows by name).
pub fn key_name(k: Key) -> &'static str {
    match k {
        Key::ArrowUp => "Up",
        Key::ArrowDown => "Down",
        Key::ArrowLeft => "Left",
        Key::ArrowRight => "Right",
        k if k.symbol_or_name().is_ascii() => k.symbol_or_name(),
        k => k.name(),
    }
}

/// One command of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub id: String,
    pub name: String,
    /// Its keys as the list writes them, and as chords (those egui can't read left out).
    pub keys: Vec<String>,
    pub chords: Vec<Chord>,
    pub place: Place,
}

impl Command {
    /// The keys, as shown beside the command (`Ctrl+Shift+Z, Ctrl+Y`).
    pub fn keys_label(&self) -> String {
        self.chords
            .iter()
            .map(Chord::label)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Every command, in the list's order.
#[derive(Clone, Debug)]
pub struct Commands {
    pub list: Vec<Command>,
}

impl Commands {
    /// Today's commands.
    pub fn standard() -> Commands {
        Commands::parse(COMMANDS_JSON).expect("fixtures/commands.json reads")
    }

    /// A command list in the fixture's form (`[{id, name, keys}]`).
    pub fn parse(text: &str) -> Result<Commands, String> {
        let v = json::parse(text).map_err(|e| e.0)?;
        let arr = v.as_arr().ok_or("not a list")?;
        let mut list = Vec::with_capacity(arr.len());
        for c in arr {
            let id = c
                .get("id")
                .and_then(Value::as_str)
                .ok_or("a command without an id")?;
            let name = c.get("name").and_then(Value::as_str).unwrap_or(id);
            let keys: Vec<String> = c
                .get("keys")
                .and_then(Value::as_arr)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            list.push(Command {
                id: id.to_string(),
                name: name.to_string(),
                chords: keys.iter().filter_map(|k| Chord::parse(k)).collect(),
                keys,
                place: Place::of(id),
            });
        }
        Ok(Commands { list })
    }

    pub fn get(&self, id: &str) -> Option<&Command> {
        self.list.iter().find(|c| c.id == id)
    }

    /// Puts command `id` on these keys (as the list writes them) and on no others (N7c: the
    /// shortcut editor). Whether there is such a command.
    pub fn set_keys(&mut self, id: &str, keys: &[String]) -> bool {
        let Some(c) = self.list.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        let mut seen = Vec::new();
        for k in keys {
            if !seen.contains(k) {
                seen.push(k.clone());
            }
        }
        c.chords = seen.iter().filter_map(|k| Chord::parse(k)).collect();
        c.keys = seen;
        true
    }

    /// The command a key press runs where `active` says which places are: the first in the
    /// list's order whose place is active and one of whose chords it is.
    pub fn for_key(
        &self,
        key: Key,
        m: Modifiers,
        active: impl Fn(Place) -> bool,
    ) -> Option<&Command> {
        self.list
            .iter()
            .find(|c| active(c.place) && c.chords.iter().any(|ch| ch.matches(key, m)))
    }

    /// The palette's search: the commands whose name, id or keys hold every word typed (any
    /// case), those whose name starts with the query first, then in the list's order. `usable`
    /// ones before the rest.
    pub fn search(&self, query: &str, usable: impl Fn(&str) -> bool) -> Vec<&Command> {
        let q = query.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut hits: Vec<(u8, usize, &Command)> = self
            .list
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                let hay = format!(
                    "{} {} {}",
                    c.name.to_lowercase(),
                    c.id,
                    c.keys.join(" ").to_lowercase()
                );
                words.iter().all(|w| hay.contains(w))
            })
            .map(|(i, c)| {
                let rank = u8::from(!usable(&c.id)) * 2
                    + u8::from(!(q.is_empty() || c.name.to_lowercase().starts_with(&q)));
                (rank, i, c)
            })
            .collect();
        hits.sort_by_key(|h| (h.0, h.1));
        hits.into_iter().map(|h| h.2).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_command_and_every_key() {
        let c = Commands::standard();
        assert!(c.list.len() > 200, "{}", c.list.len());
        for cmd in &c.list {
            assert_eq!(
                cmd.keys.len(),
                cmd.chords.len(),
                "{}: a key egui can't read ({:?})",
                cmd.id,
                cmd.keys
            );
        }
        let undo = c.get("undo").unwrap();
        assert_eq!(undo.name, "Undo");
        assert_eq!(undo.keys, vec!["Ctrl+Z"]);
    }

    #[test]
    fn parses_chords() {
        let z = Chord::parse("Ctrl+Shift+Z").unwrap();
        assert!(z.ctrl && z.shift && !z.alt && z.key == Key::Z);
        assert_eq!(Chord::parse("Space").unwrap().key, Key::Space);
        assert_eq!(Chord::parse("=").unwrap().key, Key::Equals);
        assert_eq!(Chord::parse("Ctrl+,").unwrap().key, Key::Comma);
        assert_eq!(Chord::parse("Alt+Shift+ArrowUp").unwrap().key, Key::ArrowUp);
        assert!(Chord::parse("Hyper+Z").is_none());
    }

    #[test]
    fn a_key_runs_the_first_command_of_an_active_place() {
        let c = Commands::standard();
        let global = |p: Place| p == Place::Global;
        let id = |k, m| c.for_key(k, m, global).map(|c| c.id.as_str());
        assert_eq!(id(Key::Space, Modifiers::NONE), Some("play"));
        assert_eq!(id(Key::Z, Modifiers::COMMAND), Some("undo"));
        assert_eq!(
            id(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
            Some("redo")
        );
        assert_eq!(id(Key::K, Modifiers::COMMAND), Some("palette"));
        assert_eq!(id(Key::ArrowUp, Modifiers::NONE), Some("up"));
        // The piano roll's own keys only while it is open.
        let roll = |p: Place| p == Place::PianoRoll;
        assert_eq!(
            c.for_key(Key::ArrowUp, Modifiers::NONE, roll)
                .map(|c| c.id.as_str()),
            Some("roll-up")
        );
        assert_eq!(id(Key::Z, Modifiers::ALT), None);
    }

    #[test]
    fn searches_by_words() {
        let c = Commands::standard();
        let all = |_: &str| true;
        let hits = c.search("undo", all);
        assert_eq!(hits[0].id, "undo");
        let hits = c.search("insert midi track", all);
        assert_eq!(hits[0].id, "insert-midi-track");
        assert!(c.search("ctrl+k", all).iter().any(|h| h.id == "palette"));
        // Usable commands first.
        let only_redo = |id: &str| id == "redo";
        assert_eq!(c.search("", only_redo)[0].id, "redo");
    }
}
