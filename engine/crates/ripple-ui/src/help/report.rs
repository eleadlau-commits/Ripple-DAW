//! Report a problem (the palette's "report"), as the page's `app/web/lite/report.js`: one zip with
//! what someone helping needs to see, in the page's layout. The log (the notes the app showed and
//! what it did with the audio interface), the audio settings as they run, the plug-ins with their
//! sandboxes and late blocks, this computer's settings and the song. On the desktop it is saved
//! in Documents\Ripple Workspace\Problem reports (and shown in Explorer on Windows). Nothing is
//! sent anywhere: the person attaches the file themselves.

use super::zip::{self, File, When};
use ripple_song::json::{Obj, Value};

/// The most lines a log keeps (the oldest go first).
pub const LOG_MAX: usize = 1000;
/// The folder reports go in, inside the app's own folder in Documents.
pub const FOLDER: &str = "Problem reports";

/// A ring of timestamped lines, as report.js createLog keeps them.
#[derive(Clone, Debug, Default)]
pub struct Log {
    lines: std::collections::VecDeque<(f64, &'static str, String)>,
}

impl Log {
    /// Adds a line: `t` seconds since the app started, its level (info, warn, error).
    pub fn add(&mut self, t: f64, level: &'static str, text: impl Into<String>) {
        let text: String = text.into().chars().take(2000).collect();
        if self.lines.len() == LOG_MAX {
            self.lines.pop_front();
        }
        self.lines.push_back((t, level, text));
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// `[   12.345] error  text` a line, as the page and the desktop app write them.
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|(t, level, text)| format!("[{t:9.3}] {level:<6} {text}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The time now in UTC as (year, month, day, hour, minute, second).
pub fn utc_now() -> When {
    when_of(crate::open::now_ms() / 1000.0)
}

/// Seconds since 1970 as a UTC date and time (Howard Hinnant's civil-from-days).
pub fn when_of(secs: f64) -> When {
    let secs = secs.max(0.0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (yoe + era * 400 + i64::from(m <= 2)) as i32;
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        ((rem / 60) % 60) as u32,
        (rem % 60) as u32,
    )
}

/// `2026-12-22T14:05:00Z`.
pub fn iso(w: When) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        w.0, w.1, w.2, w.3, w.4, w.5
    )
}

/// The file's name: "Ripple report 2026-12-13 14.05 My song.zip" (report.js reportName).
pub fn report_name(title: &str, w: When) -> String {
    let song: String = title
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let song: String = song
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(60)
        .collect();
    let when = format!("{:04}-{:02}-{:02} {:02}.{:02}", w.0, w.1, w.2, w.3, w.4);
    if song.is_empty() {
        format!("Ripple report {when}.zip")
    } else {
        format!("Ripple report {when} {song}.zip")
    }
}

/// A plug-in as the report lists it (report.js pluginRows).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginRow {
    pub track: usize,
    pub track_name: String,
    /// -1 the instrument, else the effect slot.
    pub slot: i32,
    pub name: String,
    pub vendor: Option<String>,
    pub path: Option<String>,
    pub runs: String,
    pub in_app: bool,
    pub crashed: bool,
    pub late: Option<(u64, u64)>,
    pub error: Option<String>,
}

impl PluginRow {
    fn slot_label(&self) -> String {
        if self.slot == -1 {
            "instrument".into()
        } else {
            (self.slot + 1).to_string()
        }
    }

    pub fn to_value(&self) -> Value {
        let mut o = Obj::new();
        o.insert("track", Value::Num(self.track as f64));
        o.insert("trackName", Value::Str(self.track_name.clone()));
        o.insert(
            "slot",
            if self.slot == -1 {
                Value::Str("instrument".into())
            } else {
                Value::Num(self.slot as f64 + 1.0)
            },
        );
        o.insert("name", Value::Str(self.name.clone()));
        let opt = |s: &Option<String>| s.clone().map_or(Value::Null, Value::Str);
        o.insert("vendor", opt(&self.vendor));
        o.insert("path", opt(&self.path));
        o.insert("runs", Value::Str(self.runs.clone()));
        o.insert("inApp", Value::Bool(self.in_app));
        o.insert("crashed", Value::Bool(self.crashed));
        o.insert(
            "late",
            self.late.map_or(Value::Null, |(a, _)| Value::Num(a as f64)),
        );
        o.insert("error", opt(&self.error));
        Value::Obj(o)
    }
}

/// The plug-in list as text, one line each (report.js pluginTable).
pub fn plugin_table(rows: &[PluginRow]) -> String {
    if rows.is_empty() {
        return "No plug-ins in this song.\n".into();
    }
    let mut out = String::new();
    for r in rows {
        let mut parts = vec![format!(
            "{} / {}: {}{}",
            r.track_name,
            if r.slot == -1 {
                "Inst".to_string()
            } else {
                format!("slot {}", r.slot_label())
            },
            r.name,
            r.vendor
                .as_ref()
                .map_or(String::new(), |v| format!(" ({v})"))
        )];
        parts.push(format!("runs: {}", r.runs));
        if let Some((late, _)) = r.late {
            parts.push(format!("late blocks: {late}"));
        }
        if r.crashed {
            parts.push("CRASHED".into());
        }
        if let Some(e) = &r.error {
            parts.push(format!("error: {e}"));
        }
        out.push_str(&parts.join(" · "));
        out.push('\n');
    }
    out
}

/// What goes into a report.
pub struct Inputs {
    pub about: Value,
    pub log: String,
    pub app_log: String,
    pub audio_midi: Value,
    pub plugins: Vec<PluginRow>,
    pub settings: Value,
    /// The song's file name and text, as Save writes it.
    pub song: (String, String),
}

fn readme(song: &str) -> String {
    format!(
        "Ripple Workspace problem report

Nothing in this file was sent anywhere. Attach it to your message about the problem.
It holds:
- about.json: the app's version, the build (desktop), the system and the screen.
- log.txt: what the app logged: errors, warnings and the notes it showed.
- app-log.txt: what the desktop app did with the audio interface and plug-ins.
- audio-midi.json: the audio and MIDI settings as they run.
- plugins.txt and plugins.json: each plug-in, where it runs (a sandbox or the app), its late blocks and crashes.
- settings.json: Ripple's settings on this computer.
- {song}: the song, with its audio. Remove it before sending if it is private.
"
    )
}

/// The report's files, in the page's order (report.js reportFiles).
pub fn report_files(i: Inputs) -> Vec<File> {
    let text = |name: &str, s: String| File {
        name: name.into(),
        bytes: s.into_bytes(),
    };
    let json = |name: &str, v: &Value| text(name, format!("{}\n", v.to_json()));
    let or_nothing = |s: String| {
        if s.trim().is_empty() {
            "(nothing logged)".to_string()
        } else {
            s
        }
    };
    vec![
        text("README.txt", readme(&i.song.0)),
        json("about.json", &i.about),
        text("log.txt", format!("{}\n", or_nothing(i.log))),
        text("app-log.txt", format!("{}\n", or_nothing(i.app_log))),
        json("audio-midi.json", &i.audio_midi),
        text("plugins.txt", plugin_table(&i.plugins)),
        json(
            "plugins.json",
            &Value::Arr(i.plugins.iter().map(PluginRow::to_value).collect()),
        ),
        json("settings.json", &i.settings),
        text(&i.song.0, i.song.1),
    ]
}

/// The report as a zip.
pub fn make(i: Inputs, w: When) -> Vec<u8> {
    zip::zip(&report_files(i), w)
}

/// Where a report named `name` goes: `base\Problem reports\name`, the name made safe.
#[cfg(not(target_arch = "wasm32"))]
pub fn report_path(base: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    let clean = ripple_native::export::safe_name(name)?;
    let file = if clean.to_lowercase().ends_with(".zip") {
        clean
    } else {
        format!("{clean}.zip")
    };
    Some(base.join(FOLDER).join(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_report_by_its_date_and_song() {
        let w = when_of(1_766_412_300.0); // 2025-12-22 14:05 UTC
        assert_eq!(w, (2025, 12, 22, 14, 5, 0));
        assert_eq!(iso(w), "2025-12-22T14:05:00Z");
        assert_eq!(
            report_name("My: song?", w),
            "Ripple report 2025-12-22 14.05 My song.zip"
        );
        assert_eq!(report_name("  ", w), "Ripple report 2025-12-22 14.05.zip");
        assert_eq!(when_of(0.0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(when_of(951_782_400.0), (2000, 2, 29, 0, 0, 0));
    }

    #[test]
    fn the_log_keeps_its_newest_lines() {
        let mut l = Log::default();
        for i in 0..LOG_MAX + 5 {
            l.add(i as f64, "info", format!("line {i}"));
        }
        assert_eq!(l.len(), LOG_MAX);
        assert!(l.text().starts_with("[    5.000] info   line 5"));
    }

    #[test]
    fn the_files_are_the_pages() {
        let rows = vec![PluginRow {
            track: 0,
            track_name: "Bass".into(),
            slot: -1,
            name: "Synth".into(),
            vendor: Some("Acme".into()),
            runs: "sandbox".into(),
            late: Some((3, 1000)),
            crashed: true,
            ..Default::default()
        }];
        assert_eq!(
            plugin_table(&rows),
            "Bass / Inst: Synth (Acme) · runs: sandbox · late blocks: 3 · CRASHED\n"
        );
        assert_eq!(plugin_table(&[]), "No plug-ins in this song.\n");
        let files = report_files(Inputs {
            about: Value::Obj(Obj::new()),
            log: String::new(),
            app_log: "x".into(),
            audio_midi: Value::Null,
            plugins: rows,
            settings: Value::Obj(Obj::new()),
            song: ("Song.ripple".into(), "{}".into()),
        });
        let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "README.txt",
                "about.json",
                "log.txt",
                "app-log.txt",
                "audio-midi.json",
                "plugins.txt",
                "plugins.json",
                "settings.json",
                "Song.ripple"
            ]
        );
        assert_eq!(files[2].bytes, b"(nothing logged)\n");
    }
}
