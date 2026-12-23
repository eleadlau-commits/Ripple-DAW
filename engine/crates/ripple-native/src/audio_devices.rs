//! Which audio device to open, and what to say about it: the rules both of the desktop's UIs
//! (the page in WebView2 and the native one through ripple-bridge) use, kept apart from the
//! drivers themselves ([`crate::audio`]) so they are tested everywhere.
//!
//! The standard setup prefers ASIO (the interface maker's own driver). WASAPI, Windows' own
//! audio, is the fallback that needs no driver: any interface and the PC's speakers play
//! through it. A device is named by a key, one string: an ASIO driver by its name alone (as
//! settings saved before WASAPI came keep it), a WASAPI endpoint as `WASAPI: <name>`.

use serde_json::{json, Value};

/// How a device is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Driver {
    /// The interface maker's ASIO driver (or a generic one such as ASIO4ALL).
    Asio,
    /// Windows' own audio, shared mode: no driver needed.
    Wasapi,
    /// Another system's default audio (a development build off Windows).
    System,
}

/// What the key of a WASAPI device starts with.
pub const WASAPI_PREFIX: &str = "WASAPI: ";

impl Driver {
    /// Its name as people see it.
    pub fn label(self) -> &'static str {
        match self {
            Driver::Asio => "ASIO",
            Driver::Wasapi => "WASAPI",
            Driver::System => "System audio",
        }
    }

    /// The short name the page and settings use.
    pub fn id(self) -> &'static str {
        match self {
            Driver::Asio => "asio",
            Driver::Wasapi => "wasapi",
            Driver::System => "system",
        }
    }

    /// Whether the app opens its inputs to record. WASAPI's inputs are endpoints of their own,
    /// on another clock than its outputs, so through WASAPI the app only plays (recording
    /// needs ASIO, which runs an interface's inputs and outputs on one clock).
    pub fn records(self) -> bool {
        !matches!(self, Driver::Wasapi)
    }
}

/// One device to open: how, and its name as the driver lists it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Choice {
    pub driver: Driver,
    pub name: String,
}

impl Choice {
    pub fn new(driver: Driver, name: impl Into<String>) -> Self {
        Choice {
            driver,
            name: name.into(),
        }
    }

    /// The key that names it in settings, the page and ripple-bridge's `AudioRequest`.
    pub fn key(&self) -> String {
        match self.driver {
            Driver::Wasapi => format!("{WASAPI_PREFIX}{}", self.name),
            _ => self.name.clone(),
        }
    }

    /// The device a key names: `WASAPI: …` is WASAPI, anything else the build's main driver
    /// (`main`: ASIO in the standard build), as keys saved before WASAPI came are.
    pub fn parse(key: &str, main: Driver) -> Choice {
        match key.strip_prefix(WASAPI_PREFIX) {
            Some(name) => Choice::new(Driver::Wasapi, name.trim()),
            None => Choice::new(main, key.trim()),
        }
    }

    /// How it shows in a list: its name, then how it is reached.
    pub fn label(&self) -> String {
        match self.driver {
            Driver::Asio => format!("{} (ASIO)", self.name),
            Driver::Wasapi => format!("{} (Windows audio)", self.name),
            Driver::System => self.name.clone(),
        }
    }
}

/// Generic ASIO drivers: they wrap Windows' own drivers rather than an interface maker's, and
/// a real interface's driver is preferred over them.
pub fn generic_asio(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "asio4all",
        "flexasio",
        "generic low latency",
        "realtek asio",
        "asio2wasapi",
        "voicemeeter",
        "asio4all v2",
    ]
    .iter()
    .any(|g| n.contains(g))
}

/// A device as a driver lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub choice: Choice,
    /// Windows' default output (WASAPI only).
    pub default: bool,
}

impl Listed {
    pub fn new(driver: Driver, name: impl Into<String>, default: bool) -> Self {
        Listed {
            choice: Choice::new(driver, name),
            default,
        }
    }
}

/// The order devices are offered and tried in when nothing is saved: interfaces' own ASIO
/// drivers first, then generic ASIO drivers (ASIO4ALL), then WASAPI with Windows' default
/// output first, then anything else. Otherwise each driver's own order is kept, and a name
/// listed twice is listed once.
pub fn order(list: Vec<Listed>) -> Vec<Listed> {
    let rank = |l: &Listed| match l.choice.driver {
        Driver::Asio if !generic_asio(&l.choice.name) => 0,
        Driver::Asio => 1,
        Driver::Wasapi if l.default => 2,
        Driver::Wasapi => 3,
        Driver::System if l.default => 4,
        Driver::System => 5,
    };
    let mut out: Vec<Listed> = Vec::with_capacity(list.len());
    for l in list {
        if !out.iter().any(|o| o.choice == l.choice) {
            out.push(l);
        }
    }
    out.sort_by_key(rank); // stable: each driver's own order stays
    out
}

/// What to try opening at start, in turn: the device saved last time (if any), then every
/// device in [`order`]. Each with its inputs first (where its driver records), then without.
pub fn startup_tries(saved: Option<&str>, ordered: &[Listed], main: Driver) -> Vec<(Choice, bool)> {
    let mut choices: Vec<Choice> = Vec::new();
    if let Some(k) = saved.filter(|k| !k.trim().is_empty()) {
        let want = Choice::parse(k, main);
        // The listed name it means (the driver may list it with other case).
        let listed = ordered
            .iter()
            .find(|l| {
                l.choice.driver == want.driver
                    && l.choice.name.to_lowercase() == want.name.to_lowercase()
            })
            .map(|l| l.choice.clone());
        choices.push(listed.unwrap_or(want));
    }
    for l in ordered {
        if !choices.contains(&l.choice) {
            choices.push(l.choice.clone());
        }
    }
    let mut tries = Vec::with_capacity(choices.len() * 2);
    for c in choices {
        if c.driver.records() {
            tries.push((c.clone(), true));
        }
        tries.push((c, false));
    }
    tries
}

/// Where the sound goes, in a sentence: the device, how it is reached, the outputs the master
/// plays on, and (for ASIO) that the PC's own speakers stay silent.
pub fn route(choice: &Choice, outputs: u32, inputs: u32) -> String {
    let outs = match outputs {
        0 => "its outputs".to_string(),
        1 => "output 1".to_string(),
        2 => "outputs 1/2".to_string(),
        n => format!("outputs 1/2 of {n}"),
    };
    match choice.driver {
        Driver::Asio => {
            let ins = match inputs {
                0 => "Recording is off (no inputs open).".to_string(),
                1 => "Records from input 1.".to_string(),
                n => format!("Records from inputs 1 to {n}."),
            };
            let generic = if generic_asio(&choice.name) {
                " It is a generic driver: your interface's own ASIO driver gives lower latency."
            } else {
                ""
            };
            format!(
                "Sound goes to {} through ASIO, on {outs}. ASIO plays only through this device: \
                 the PC's own speakers and other programs' sound stay separate, so plug \
                 headphones or monitors into it. {ins}{generic}",
                choice.name
            )
        }
        Driver::Wasapi => format!(
            "Sound goes to {} through Windows audio (WASAPI, shared), on {outs}. Windows mixes \
             it with other programs and converts the app's 48 kHz to the device's own rate. \
             Recording needs an ASIO driver; for the lowest latency install your interface's \
             own ASIO driver.",
            choice.name
        ),
        Driver::System => format!("Sound goes to {} on {outs}.", choice.name),
    }
}

/// Why a device didn't open, in words that say what to do: the driver's own message, with a
/// hint for the usual causes.
pub fn explain(choice: &Choice, error: &str) -> String {
    let e = error.to_lowercase();
    let hint = if e.contains("already") || e.contains("in use") || e.contains("exclusive") {
        "Another program may be using it: close other audio programs (or their ASIO driver) and try again."
    } else if e.contains("sample rate") || e.contains("samplerate") || e.contains("48000") {
        "It can't run at 48 kHz: set the interface to 48 kHz in its control panel."
    } else if e.contains("no inputs") {
        "It has no inputs; it can still play."
    } else if e.contains("not found")
        || e.contains("no driver named")
        || e.contains("didn't load")
        || e.contains("load")
        || e.contains("not available")
        || e.contains("disconnected")
    {
        match choice.driver {
            Driver::Asio => "Is the interface plugged in and switched on? Its ASIO driver is installed but didn't start.",
            _ => "Is the device plugged in and switched on? Windows doesn't list it now.",
        }
    } else if e.contains("buffer") {
        "It refused the buffer size: pick another, or set it in the interface's control panel."
    } else {
        ""
    };
    let base = format!("{} didn't open: {}", choice.label(), error.trim());
    if hint.is_empty() {
        base
    } else {
        format!("{base}. {hint}")
    }
}

/// A device that opened for playback only because its inputs wouldn't open (the driver's
/// `error` for the try with them), in a sentence a UI shows: it plays, recording is off, and
/// what to do about it.
pub fn inputs_lost(choice: &Choice, error: &str) -> String {
    let e = error.to_lowercase();
    let hint = if e.contains("already") || e.contains("in use") || e.contains("exclusive") {
        "another program may be using them: close it, then Restart audio"
    } else if e.contains("sample rate") || e.contains("samplerate") || e.contains("48000") {
        "they can't run at 48 kHz: set the interface to 48 kHz in its control panel, then Restart audio"
    } else {
        "check the interface's inputs in its control panel, then Restart audio"
    };
    format!(
        "{} opened for playback only: its inputs didn't open ({}), so recording and monitoring are off. To record, {hint}.",
        choice.label(),
        error.trim().trim_end_matches('.')
    )
}

/// The audio settings the app keeps (in its settings file, beside others).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Saved {
    /// The device last chosen, by key ([`Choice::key`]).
    pub device: Option<String>,
    /// Frames per callback.
    pub buffer: Option<u32>,
}

impl Saved {
    /// From the settings file's object (keys it doesn't know are left to others).
    pub fn read(settings: &Value) -> Saved {
        Saved {
            device: settings["device"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            buffer: settings["buffer"].as_u64().map(|b| b as u32),
        }
    }

    /// Into the settings file's object, keeping its other keys.
    pub fn write(&self, settings: &mut Value) {
        if !settings.is_object() {
            *settings = json!({});
        }
        if let Some(d) = &self.device {
            settings["device"] = json!(d);
        }
        if let Some(b) = self.buffer {
            settings["buffer"] = json!(b);
        }
    }
}

/// A settings file (JSON): read whole (an object, empty if missing or unreadable) and written
/// a key at a time, the other keys kept.
pub mod file {
    use serde_json::{json, Value};
    use std::path::Path;

    pub fn read(path: &Path) -> Value {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}))
    }

    /// Changes the object read from `path` with `change` and writes it back (through a
    /// temporary file, so a crash never leaves half a file).
    pub fn update(path: &Path, change: impl FnOnce(&mut Value)) -> std::io::Result<()> {
        let mut s = read(path);
        change(&mut s);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, s.to_string())?;
        std::fs::rename(&tmp, path)
    }
}

/// A device for the page or the native UI's list.
pub fn listed_json(l: &Listed) -> Value {
    json!({
        "key": l.choice.key(),
        "name": l.choice.name,
        "driver": l.choice.driver.id(),
        "label": l.choice.label(),
        "generic": l.choice.driver == Driver::Asio && generic_asio(&l.choice.name),
        "default": l.default,
        "records": l.choice.driver.records(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asio(n: &str) -> Listed {
        Listed::new(Driver::Asio, n, false)
    }
    fn wasapi(n: &str, d: bool) -> Listed {
        Listed::new(Driver::Wasapi, n, d)
    }

    #[test]
    fn keys_round_trip_and_old_keys_are_asio() {
        let a = Choice::new(Driver::Asio, "Focusrite USB ASIO");
        let w = Choice::new(Driver::Wasapi, "Speakers (Realtek(R) Audio)");
        assert_eq!(a.key(), "Focusrite USB ASIO");
        assert_eq!(w.key(), "WASAPI: Speakers (Realtek(R) Audio)");
        assert_eq!(Choice::parse(&a.key(), Driver::Asio), a);
        assert_eq!(Choice::parse(&w.key(), Driver::Asio), w);
        // A setting saved before WASAPI: an ASIO driver's bare name.
        assert_eq!(
            Choice::parse("ASIO4ALL v2", Driver::Asio),
            Choice::new(Driver::Asio, "ASIO4ALL v2")
        );
        // A build without ASIO reads a bare name as its own driver's.
        assert_eq!(Choice::parse("x", Driver::Wasapi).driver, Driver::Wasapi);
    }

    #[test]
    fn generic_drivers_are_known() {
        for g in [
            "ASIO4ALL v2",
            "FlexASIO",
            "Generic Low Latency ASIO Driver",
            "Realtek ASIO",
        ] {
            assert!(generic_asio(g), "{g}");
        }
        for r in [
            "Focusrite USB ASIO",
            "Yamaha Steinberg USB ASIO",
            "MOTU Pro Audio",
        ] {
            assert!(!generic_asio(r), "{r}");
        }
    }

    #[test]
    fn an_interfaces_own_driver_comes_before_asio4all_and_wasapi() {
        // As E's computer lists them: ASIO4ALL first (alphabetical), the Scarlett's after.
        let list = vec![
            asio("ASIO4ALL v2"),
            asio("Focusrite USB ASIO"),
            wasapi("Speakers (Realtek(R) Audio)", false),
            wasapi("Speakers (Focusrite USB Audio)", true),
            asio("Focusrite USB ASIO"), // listed twice: once
        ];
        let names: Vec<String> = order(list).iter().map(|l| l.choice.key()).collect();
        assert_eq!(
            names,
            [
                "Focusrite USB ASIO",
                "ASIO4ALL v2",
                "WASAPI: Speakers (Focusrite USB Audio)",
                "WASAPI: Speakers (Realtek(R) Audio)",
            ]
        );
    }

    #[test]
    fn startup_tries_the_saved_device_then_the_order() {
        let ordered = order(vec![
            asio("ASIO4ALL v2"),
            asio("Focusrite USB ASIO"),
            wasapi("Speakers", true),
        ]);
        // Nothing saved: the interface's own driver first, with inputs then without; WASAPI
        // only plays.
        let t = startup_tries(None, &ordered, Driver::Asio);
        let k: Vec<(String, bool)> = t.iter().map(|(c, r)| (c.key(), *r)).collect();
        assert_eq!(
            k,
            [
                ("Focusrite USB ASIO".to_string(), true),
                ("Focusrite USB ASIO".to_string(), false),
                ("ASIO4ALL v2".to_string(), true),
                ("ASIO4ALL v2".to_string(), false),
                ("WASAPI: Speakers".to_string(), false),
            ]
        );
        // Saved ASIO4ALL (chosen by hand): it first, then the rest without repeating it.
        let t = startup_tries(Some("asio4all v2"), &ordered, Driver::Asio);
        assert_eq!(t[0].0, Choice::new(Driver::Asio, "ASIO4ALL v2"));
        assert_eq!(t.len(), 5);
        // A saved device that isn't listed now (unplugged) is still tried first.
        let t = startup_tries(Some("WASAPI: USB Headset"), &ordered, Driver::Asio);
        assert_eq!(t[0], (Choice::new(Driver::Wasapi, "USB Headset"), false));
        assert_eq!(t.len(), 6);
        // Nothing listed and nothing saved: nothing to try.
        assert!(startup_tries(Some("  "), &[], Driver::Asio).is_empty());
    }

    #[test]
    fn the_route_says_where_sound_goes() {
        let r = route(&Choice::new(Driver::Asio, "Focusrite USB ASIO"), 4, 2);
        assert!(r.contains("Focusrite USB ASIO through ASIO"), "{r}");
        assert!(r.contains("outputs 1/2 of 4"), "{r}");
        assert!(r.contains("PC's own speakers"), "{r}");
        assert!(r.contains("inputs 1 to 2"), "{r}");
        assert!(!r.contains("generic"), "{r}");
        let r = route(&Choice::new(Driver::Asio, "ASIO4ALL v2"), 2, 0);
        assert!(
            r.contains("outputs 1/2.") || r.contains("outputs 1/2 "),
            "{r}"
        );
        assert!(r.contains("generic driver"), "{r}");
        let r = route(&Choice::new(Driver::Wasapi, "Speakers"), 2, 0);
        assert!(r.contains("Windows audio (WASAPI, shared)"), "{r}");
        assert!(r.contains("Recording needs an ASIO driver"), "{r}");
    }

    #[test]
    fn a_device_without_its_inputs_says_so() {
        let a = Choice::new(Driver::Asio, "Focusrite USB ASIO");
        let n = inputs_lost(&a, "the device is in use by another application.");
        assert!(
            n.starts_with("Focusrite USB ASIO (ASIO) opened for playback only"),
            "{n}"
        );
        assert!(
            n.contains("(the device is in use by another application)"),
            "{n}"
        );
        assert!(n.contains("recording and monitoring are off"), "{n}");
        assert!(n.contains("close it, then Restart audio"), "{n}");
        let n = inputs_lost(&a, "unsupported config");
        assert!(n.contains("control panel"), "{n}");
    }

    #[test]
    fn open_errors_say_what_to_do() {
        let a = Choice::new(Driver::Asio, "Focusrite USB ASIO");
        let e = explain(&a, "no driver named like \"focusrite usb asio\"");
        assert!(
            e.starts_with("Focusrite USB ASIO (ASIO) didn't open"),
            "{e}"
        );
        assert!(e.contains("plugged in"), "{e}");
        assert!(explain(&a, "The sample rate 48000 is not supported").contains("48 kHz"));
        assert!(explain(&a, "device already in use").contains("Another program"));
        let plain = explain(&a, "something odd");
        assert_eq!(
            plain,
            "Focusrite USB ASIO (ASIO) didn't open: something odd"
        );
    }

    #[test]
    fn settings_keep_the_device_and_other_keys() {
        let mut s = json!({ "midiOff": ["X"], "buffer": 256 });
        let saved = Saved::read(&s);
        assert_eq!(saved.device, None);
        assert_eq!(saved.buffer, Some(256));
        Saved {
            device: Some("WASAPI: Speakers".into()),
            buffer: None,
        }
        .write(&mut s);
        assert_eq!(s["midiOff"], json!(["X"]));
        assert_eq!(s["buffer"], json!(256));
        assert_eq!(Saved::read(&s).device.as_deref(), Some("WASAPI: Speakers"));
        // A broken file reads as nothing saved.
        assert_eq!(Saved::read(&json!("junk")), Saved::default());
        let mut bad = json!(3);
        Saved {
            device: Some("A".into()),
            buffer: Some(64),
        }
        .write(&mut bad);
        assert_eq!(Saved::read(&bad).buffer, Some(64));
    }

    #[test]
    fn the_settings_file_round_trips() {
        let dir = std::env::temp_dir().join(format!("ripple-settings-{}", std::process::id()));
        let path = dir.join("sub").join("settings.json");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(file::read(&path), json!({}));
        file::update(&path, |s| s["midiOff"] = json!([])).unwrap();
        file::update(&path, |s| {
            Saved {
                device: Some("Focusrite USB ASIO".into()),
                buffer: Some(128),
            }
            .write(s)
        })
        .unwrap();
        let back = file::read(&path);
        assert_eq!(back["midiOff"], json!([]));
        assert_eq!(
            Saved::read(&back).device.as_deref(),
            Some("Focusrite USB ASIO")
        );
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(file::read(&path), json!({}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn listed_json_has_what_the_page_shows() {
        let v = listed_json(&asio("ASIO4ALL v2"));
        assert_eq!(v["key"], "ASIO4ALL v2");
        assert_eq!(v["driver"], "asio");
        assert_eq!(v["generic"], true);
        assert_eq!(v["records"], true);
        let v = listed_json(&wasapi("Speakers", true));
        assert_eq!(v["key"], "WASAPI: Speakers");
        assert_eq!(v["records"], false);
        assert_eq!(v["default"], true);
    }
}
