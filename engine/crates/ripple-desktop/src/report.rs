//! The desktop app's part of a problem report (the page's Report a problem,
//! `app/web/lite/report.js`): a log of what the app did with the audio interface, MIDI and
//! plug-ins, the buffer the driver actually runs at, and where a report is saved. Nothing is
//! sent anywhere: the report is a zip in Documents\Ripple Workspace\Problem reports for the
//! person to attach.
//!
//! Kept apart from `app.rs` (Windows only) so its rules are tested on every platform.

#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

/// The most lines the log keeps (the oldest go first).
pub const LOG_LINES: usize = 2000;
/// The folder reports go in, inside the app's own folder in Documents.
pub const FOLDER: &str = "Problem reports";

/// What the app did, line by line, each with the seconds since it started.
pub struct Log {
    start: Instant,
    lines: Mutex<VecDeque<String>>,
}

impl Default for Log {
    fn default() -> Self {
        Log {
            start: Instant::now(),
            lines: Mutex::new(VecDeque::new()),
        }
    }
}

impl Log {
    /// Adds a line (never from the audio thread: it allocates and locks).
    pub fn add(&self, text: impl AsRef<str>) {
        let line = stamp(self.start.elapsed().as_secs_f64(), text.as_ref());
        if let Ok(mut l) = self.lines.lock() {
            if l.len() == LOG_LINES {
                l.pop_front();
            }
            l.push_back(line);
        }
    }

    /// The lines so far, oldest first.
    pub fn lines(&self) -> Vec<String> {
        self.lines
            .lock()
            .map(|l| l.iter().cloned().collect())
            .unwrap_or_default()
    }
}

/// A log line: `[   12.345] text`.
pub fn stamp(secs: f64, text: &str) -> String {
    format!("[{secs:9.3}] {text}")
}

/// The frames per callback the driver runs at, measured: `callbacks` in `secs` at 48 kHz,
/// rounded to the frame. None until there is enough to go on (half a second and 8 callbacks).
pub fn measured_frames(callbacks: u64, secs: f64, rate: f64) -> Option<u32> {
    (secs >= 0.5 && callbacks >= 8).then(|| (rate * secs / callbacks as f64).round() as u32)
}

/// Measures the driver's buffer every couple of seconds from the callback count.
#[derive(Default)]
pub struct FrameMeter {
    from: Option<(Instant, u64)>,
    /// The last measure: frames per callback.
    pub frames: Option<u32>,
}

impl FrameMeter {
    /// Call each tick with the callbacks so far. A count that went back (the stream reopened
    /// with another buffer) starts again.
    pub fn update(&mut self, now: Instant, callbacks: u64) -> Option<u32> {
        match self.from {
            Some((t, c)) if callbacks >= c => {
                let secs = now.duration_since(t).as_secs_f64();
                if secs >= 2.0 {
                    if let Some(f) = measured_frames(callbacks - c, secs, 48_000.0) {
                        self.frames = Some(f);
                    }
                    self.from = Some((now, callbacks));
                }
            }
            _ => self.from = Some((now, callbacks)),
        }
        self.frames
    }

    /// The buffer changed: measure again from now.
    pub fn restart(&mut self) {
        self.from = None;
        self.frames = None;
    }
}

/// Where a report named `name` goes: `base\Problem reports\name`, the name made safe for
/// Windows and ending in `.zip`; None for a name with nothing left.
pub fn report_path(base: &Path, name: &str) -> Option<PathBuf> {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let clean = clean.trim().trim_matches('.').trim();
    if clean.is_empty() {
        return None;
    }
    let file = if clean.to_lowercase().ends_with(".zip") {
        clean.to_string()
    } else {
        format!("{clean}.zip")
    };
    Some(base.join(FOLDER).join(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_log_keeps_its_newest_lines_with_their_time() {
        let log = Log::default();
        for i in 0..LOG_LINES + 5 {
            log.add(format!("line {i}"));
        }
        let lines = log.lines();
        assert_eq!(lines.len(), LOG_LINES);
        assert!(lines[0].ends_with("] line 5"), "{}", lines[0]);
        assert!(lines
            .last()
            .unwrap()
            .ends_with(&format!("line {}", LOG_LINES + 4)));
        assert_eq!(stamp(12.3456, "opened"), "[   12.346] opened");
    }

    #[test]
    fn the_buffer_is_measured_from_the_callbacks() {
        // 128 frames at 48 kHz: 375 callbacks a second.
        assert_eq!(measured_frames(750, 2.0, 48_000.0), Some(128));
        assert_eq!(measured_frames(749, 2.0, 48_000.0), Some(128));
        assert_eq!(measured_frames(1500, 2.0, 48_000.0), Some(64));
        assert_eq!(measured_frames(3, 2.0, 48_000.0), None, "too few callbacks");
        assert_eq!(measured_frames(100, 0.1, 48_000.0), None, "too short");

        let t = Instant::now();
        let mut m = FrameMeter::default();
        assert_eq!(m.update(t, 1000), None);
        assert_eq!(
            m.update(t + Duration::from_secs(1), 1375),
            None,
            "waits two seconds"
        );
        assert_eq!(m.update(t + Duration::from_secs(2), 1750), Some(128));
        // The stream reopened at 256 frames: the count starts again.
        assert_eq!(m.update(t + Duration::from_secs(3), 10), Some(128));
        assert_eq!(
            m.update(t + Duration::from_secs(5), 10 + 375),
            Some(256),
            "measured again"
        );
        m.restart();
        assert_eq!(m.frames, None);
    }

    #[test]
    fn a_report_goes_in_its_folder_with_a_safe_name() {
        let base = Path::new("docs");
        assert_eq!(
            report_path(base, "Ripple report 2026-12-13 14.05 My song.zip"),
            Some(
                base.join(FOLDER)
                    .join("Ripple report 2026-12-13 14.05 My song.zip")
            )
        );
        assert_eq!(
            report_path(base, "a/b\\..\\c:d"),
            Some(base.join(FOLDER).join("a b .. c d.zip"))
        );
        assert_eq!(report_path(base, " .. "), None);
        assert_eq!(report_path(base, ""), None);
    }
}
