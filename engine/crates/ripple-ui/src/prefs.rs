//! What this computer remembers between visits that isn't the song's (the page keeps the same
//! in localStorage): the device panel's height and whether it shows, the devices added lately.
//! On the desktop a small JSON file in the user's settings folder (`%APPDATA%\Ripple
//! Workspace\native-ui.json` on Windows); in the browser localStorage. A Workspace made for a
//! test keeps them in memory only ([`Prefs::memory`]).

use ripple_song::json::{parse, Obj, Value};

/// The remembered values.
#[derive(Clone, Debug, Default)]
pub struct Prefs {
    values: Obj,
    /// Kept on disk or in the browser (not in memory only).
    kept: bool,
}

#[cfg(target_arch = "wasm32")]
const STORE: &str = "ripple-native:prefs";

impl Prefs {
    /// Remembered in memory only (tests, the bench).
    pub fn memory() -> Prefs {
        Prefs::default()
    }

    /// From what was kept last time (none: empty, and kept from now on).
    pub fn load() -> Prefs {
        let text = read();
        let values = text
            .and_then(|t| parse(&t).ok())
            .and_then(|v| match v {
                Value::Obj(o) => Some(o),
                _ => None,
            })
            .unwrap_or_default();
        Prefs { values, kept: true }
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        self.values
            .get(key)
            .and_then(Value::as_f64)
            .filter(|x| x.is_finite())
    }

    /// A remembered value as kept (an object, a list).
    pub fn value(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn flag(&self, key: &str) -> Option<bool> {
        match self.values.get(key) {
            Some(Value::Bool(b)) => Some(*b),
            _ => None,
        }
    }

    pub fn strings(&self, key: &str) -> Vec<String> {
        self.values
            .get(key)
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.values
            .get(key)
            .and_then(Value::as_str)
            .map(String::from)
    }

    /// Everything remembered (a problem report's settings.json).
    pub fn to_value(&self) -> Value {
        Value::Obj(self.values.clone())
    }

    /// Sets `key` (none: forgets it) and keeps the lot.
    pub fn set(&mut self, key: &str, v: Option<Value>) {
        if self.values.get(key) == v.as_ref() {
            return;
        }
        match v {
            Some(v) => {
                self.values.insert(key, v);
            }
            None => {
                self.values.remove(key);
            }
        }
        if self.kept {
            write(&Value::Obj(self.values.clone()).to_json());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn file() -> Option<std::path::PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(|a| std::path::PathBuf::from(a).join("Ripple Workspace"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
            })
            .map(|c| c.join("ripple-workspace"))
    }?;
    Some(base.join("native-ui.json"))
}

#[cfg(not(target_arch = "wasm32"))]
fn read() -> Option<String> {
    std::fs::read_to_string(file()?).ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn write(text: &str) {
    if let Some(f) = file() {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(f, text);
    }
}

#[cfg(target_arch = "wasm32")]
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

#[cfg(target_arch = "wasm32")]
fn read() -> Option<String> {
    storage()?.get_item(STORE).ok()?
}

#[cfg(target_arch = "wasm32")]
fn write(text: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(STORE, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_in_memory() {
        let mut p = Prefs::memory();
        assert_eq!(p.num("h"), None);
        p.set("h", Some(Value::Num(240.0)));
        p.set("shown", Some(Value::Bool(false)));
        p.set("r", Some(Value::Arr(vec![Value::Str("eq".into())])));
        assert_eq!(p.num("h"), Some(240.0));
        assert_eq!(p.flag("shown"), Some(false));
        assert_eq!(p.strings("r"), ["eq"]);
        p.set("h", None);
        assert_eq!(p.num("h"), None);
    }
}
