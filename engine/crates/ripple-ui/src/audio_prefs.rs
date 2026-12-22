//! What the app remembers of the audio interface and MIDI between launches (N7a, the referee's
//! bug 2), in `native-ui.json` beside the WebView2 app's `settings.json` and under the same
//! keys: the device (`device`, by its key: "Focusrite USB ASIO", "WASAPI: Speakers"), the
//! buffer (`buffer`), the MIDI inputs switched off (`midiOff`) and where projects were saved
//! last (`projectsAt`; the browser's places are its own `browser.places`).
//!
//! At start the device and buffer come from `--device` and `--buffer`, else native-ui.json,
//! else the WebView2 app's settings.json (the driver E chose there), else the default driver
//! at 128 frames; a saved device that doesn't open falls back to the default. They are written
//! whenever the audio setup, Settings or the first run changed them.

use ripple_song::json::{parse, Value};

use crate::app::Workspace;
use crate::bridge::BUFFERS;
use crate::prefs::Prefs;

pub const DEVICE: &str = "device";
pub const BUFFER: &str = "buffer";
pub const MIDI_OFF: &str = "midiOff";
pub const PROJECTS_AT: &str = "projectsAt";
/// The simulated interface (Linux without a sound card) is never remembered.
const SIMULATED: &str = "Simulated interface";

/// The device and buffer to open at start: native-ui.json's, else `fallback`'s (the WebView2
/// app's settings.json object). A buffer we don't offer is left out.
pub fn startup(prefs: &Prefs, fallback: Option<&Value>) -> (Option<String>, Option<u32>) {
    let from = |v: Option<&Value>, k: &str| v.and_then(|o| o.get(k)).cloned();
    let device = prefs
        .value(DEVICE)
        .cloned()
        .or_else(|| from(fallback, DEVICE))
        .and_then(|v| v.as_str().map(str::trim).map(String::from))
        .filter(|d| !d.is_empty() && d != SIMULATED);
    let buffer = prefs
        .value(BUFFER)
        .cloned()
        .or_else(|| from(fallback, BUFFER))
        .and_then(|v| v.as_f64())
        .map(|b| b as u32)
        .filter(|b| BUFFERS.contains(b));
    (device, buffer)
}

/// The MIDI inputs switched off: native-ui.json's, else the WebView2 app's.
pub fn midi_off(prefs: &Prefs, fallback: Option<&Value>) -> Vec<String> {
    if prefs.value(MIDI_OFF).is_some() {
        return prefs.strings(MIDI_OFF);
    }
    match fallback.and_then(|f| f.get(MIDI_OFF)) {
        Some(Value::Arr(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

/// The WebView2 app's settings (`%APPDATA%\Ripple Workspace\settings.json`), if there are any.
#[cfg(not(target_arch = "wasm32"))]
pub fn desktop_settings() -> Option<Value> {
    let dir = std::env::var_os("APPDATA")?;
    let path = std::path::PathBuf::from(dir)
        .join("Ripple Workspace")
        .join("settings.json");
    let text = std::fs::read_to_string(path).ok()?;
    parse(&text).ok().filter(|v| v.as_obj().is_some())
}

#[cfg(target_arch = "wasm32")]
pub fn desktop_settings() -> Option<Value> {
    let _ = parse;
    None
}

/// The audio interface for the desktop app at start: `device` and `buffer` as asked (the
/// command line), else as remembered; a remembered device that doesn't open gives way to the
/// default driver. The engine, and a note for the status line.
#[cfg(not(target_arch = "wasm32"))]
pub fn open_desktop(
    device: Option<String>,
    buffer: Option<u32>,
) -> (Box<dyn crate::bridge::Bridge>, Option<String>) {
    let prefs = Prefs::load();
    let saved = desktop_settings();
    let (kept_device, kept_buffer) = startup(&prefs, saved.as_ref());
    let asked = device.is_some();
    let device = device.or(kept_device);
    let buffer = buffer.or(kept_buffer).unwrap_or(crate::bridge::BUFFER);
    let (mut engine, note) = match (&device, asked) {
        (Some(d), false) => match ripple_bridge::NativeBridge::open(Some(d), buffer, true) {
            Ok(b) => (Box::new(b) as Box<dyn crate::bridge::Bridge>, None),
            Err(e) => {
                let (b, n) = crate::bridge::desktop(None, buffer);
                let why = format!("{d} didn't open ({e}): playing on the default driver");
                (b, Some(n.map_or(why.clone(), |n| format!("{why}. {n}"))))
            }
        },
        _ => crate::bridge::desktop(device.as_deref(), buffer),
    };
    engine.set_midi_off(midi_off(&prefs, saved.as_ref()));
    (engine, note)
}

impl Workspace {
    /// Remembers the device, buffer and MIDI inputs switched off while a place that changes
    /// them shows (the audio setup, Settings, the first run).
    pub(crate) fn remember_audio(&mut self) {
        if !(self.audio_setup_open() || self.shell_modal()) {
            return;
        }
        self.keep_audio_now();
    }

    /// Writes the interface's device, buffer and MIDI inputs off as they are now.
    pub fn keep_audio_now(&mut self) {
        if let Some(s) = self.bridge.audio_setup() {
            if s.device != SIMULATED && !s.device.is_empty() {
                self.prefs.set(DEVICE, Some(Value::Str(s.device)));
                if BUFFERS.contains(&s.buffer) {
                    self.prefs.set(BUFFER, Some(Value::Num(s.buffer as f64)));
                }
            }
        }
        let ports = self.bridge.midi_ports();
        if ports.error.is_none() || !ports.off.is_empty() {
            self.prefs.set(
                MIDI_OFF,
                Some(Value::Arr(ports.off.into_iter().map(Value::Str).collect())),
            );
        }
    }

    /// Where Open and Save start when the song has no project: where one was saved last.
    pub fn projects_at(&self) -> Option<std::path::PathBuf> {
        self.prefs
            .text(PROJECTS_AT)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_dir())
    }

    /// A project saved in `dir`: Open and Save start in its folder next time.
    pub fn keep_projects_at(&mut self, dir: &std::path::Path) {
        if let Some(parent) = dir.parent() {
            self.prefs.set(
                PROJECTS_AT,
                Some(Value::Str(parent.to_string_lossy().into_owned())),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_opens_what_it_remembers_else_what_the_webview_app_chose() {
        let mut p = Prefs::memory();
        let desktop =
            parse(r#"{"device":"Focusrite USB ASIO","buffer":256,"midiOff":["Launchpad X"]}"#)
                .unwrap();
        // Nothing of its own: the WebView2 app's choice (E's Scarlett on ASIO).
        assert_eq!(
            startup(&p, Some(&desktop)),
            (Some("Focusrite USB ASIO".into()), Some(256))
        );
        assert_eq!(midi_off(&p, Some(&desktop)), ["Launchpad X"]);
        // Its own wins.
        p.set(DEVICE, Some(Value::Str("WASAPI: Speakers".into())));
        p.set(BUFFER, Some(Value::Num(64.0)));
        p.set(MIDI_OFF, Some(Value::Arr(vec![])));
        assert_eq!(
            startup(&p, Some(&desktop)),
            (Some("WASAPI: Speakers".into()), Some(64))
        );
        assert!(midi_off(&p, Some(&desktop)).is_empty());
        // A buffer we don't offer, an empty name or the simulated interface: not used.
        p.set(BUFFER, Some(Value::Num(100.0)));
        p.set(DEVICE, Some(Value::Str(SIMULATED.into())));
        assert_eq!(startup(&p, None), (None, None));
        assert_eq!(startup(&Prefs::memory(), None), (None, None));
    }
}
