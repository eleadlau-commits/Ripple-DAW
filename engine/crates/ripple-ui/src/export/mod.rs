//! Export audio (Ctrl+Shift+R, `export`) and the song's files (N5), as the page's
//! (`app/web/lite/exporter.js`, the desktop app's Save, Save As and Open):
//!
//! - the Export dialog: WAV (24, 16-bit, 32-bit float), FLAC (24, 16-bit), MP3 (320, 192 kbps);
//!   the master, every track as its own file, the selected tracks, or one track (a stem is the
//!   track soloed through the returns and the master, as the page's "Include return and master
//!   effects"); the whole song, the loop or the time selection; a loudness target (-14, -11, -9,
//!   -16, -23 LUFS with the true peak at or under -1 dBTP, or a peak at -0.3 dB: `loudness.rs`);
//!   file names from a pattern ({song}, {track}, {n}, {range}, {date}); "Make it the song's
//!   draft" (the master's file kept with the song: `setFile` and `setDraft`, one undo step).
//!   Rendered by ripple-bridge's `render` (the engine you hear, offline) and encoded by its
//!   `encode`; every file goes into the song's Exports folder. Desktop only (the browser build
//!   has no offline render yet).
//! - `files.rs`: Save, Save As and Open on ripple-native's project folders, the title bar with
//!   its unsaved mark, and the prompt before unsaved changes are lost.

pub mod files;
#[cfg(not(target_arch = "wasm32"))]
pub mod loudness;

use crate::tokens as t;
use egui::{Id, Role, Stroke, WidgetInfo};

/// The formats, as the dialog lists them: (key, name).
pub const FORMATS: [(&str, &str); 7] = [
    ("wav-24", "WAV, 24-bit"),
    ("wav-16", "WAV, 16-bit (CD)"),
    ("wav-32", "WAV, 32-bit float"),
    ("flac-24", "FLAC, 24-bit"),
    ("flac-16", "FLAC, 16-bit"),
    ("mp3-320", "MP3, 320 kbps"),
    ("mp3-192", "MP3, 192 kbps"),
];

/// The loudness choices: (key, name).
pub const LOUDNESS: [(&str, &str); 7] = [
    ("none", "As mixed"),
    ("-14", "-14 LUFS: streaming (Spotify, YouTube, Apple Music)"),
    ("-11", "-11 LUFS: loud"),
    ("-9", "-9 LUFS: club"),
    ("-16", "-16 LUFS: podcasts"),
    ("-23", "-23 LUFS: broadcast (EBU R128)"),
    ("peak", "Peak at -0.3 dB (normalize)"),
];

/// The format a key names (ripple-bridge's encoder).
pub fn format_of(key: &str) -> ripple_bridge::encode::Format {
    use ripple_bridge::encode::Format;
    match key {
        "wav-16" => Format::Wav { bits: 16 },
        "wav-32" => Format::Wav32,
        "flac-24" => Format::Flac { bits: 24 },
        "flac-16" => Format::Flac { bits: 16 },
        "mp3-320" => Format::Mp3 { kbps: 320 },
        "mp3-192" => Format::Mp3 { kbps: 192 },
        _ => Format::Wav { bits: 24 },
    }
}

/// What is rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Master,
    /// Every track (with clips) as its own file.
    All,
    /// The selected tracks, each its own file.
    Selected,
    Track(usize),
}

/// Over what time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Song,
    Loop,
    Selection,
}

impl Range {
    pub fn name(self) -> &'static str {
        match self {
            Range::Song => "Song",
            Range::Loop => "Loop",
            Range::Selection => "Selection",
        }
    }
}

/// An export to run.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub format: String,
    pub source: Source,
    pub range: Range,
    pub loudness: String,
    pub pattern: String,
    pub draft: bool,
}

/// A stem's file name from the pattern (stems.js stemName): `{song}`, `{track}`, `{n}` (two
/// digits), `{range}`, `{date}` (YYYY-MM-DD); what Windows refuses taken out.
pub fn stem_name(
    pattern: &str,
    song: &str,
    track: &str,
    n: usize,
    range: &str,
    date: &str,
    ext: &str,
) -> String {
    let p = if pattern.trim().is_empty() {
        "{song} {track}"
    } else {
        pattern
    };
    let name = p
        .replace("{song}", song)
        .replace("{track}", track)
        .replace("{n}", &format!("{n:02}"))
        .replace("{range}", range)
        .replace("{date}", date);
    let cleaned: String = name
        .chars()
        .map(|c| {
            if "\\/:*?\"<>|".contains(c) || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let safe = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let safe = safe.trim_end_matches(['.', ' ']);
    format!("{}.{ext}", if safe.is_empty() { "Untitled" } else { safe })
}

/// The dialog's state.
#[derive(Clone, Debug)]
pub struct ExportDialog {
    pub open: bool,
    pub job: Job,
    /// The last export's note (where it went, its loudness) or why it failed.
    pub note: Option<(String, bool)>,
}

impl Default for ExportDialog {
    fn default() -> Self {
        ExportDialog {
            open: false,
            job: Job {
                format: "wav-24".into(),
                source: Source::Master,
                range: Range::Song,
                loudness: "none".into(),
                pattern: "{song} {track}".into(),
                draft: false,
            },
            note: None,
        }
    }
}

/// What the dialog shows of the song: its tracks (lane, name), whether there is a loop and a
/// time selection.
pub struct Choices {
    pub tracks: Vec<(usize, String)>,
    pub has_loop: bool,
    pub has_selection: bool,
}

impl ExportDialog {
    /// Draws the dialog; the job to run when Export is pressed.
    pub fn ui(&mut self, ctx: &egui::Context, c: &Choices) -> Option<Job> {
        if !self.open {
            return None;
        }
        let mut go = None;
        let mut close = false;
        let id = Id::unique("export-audio");
        // Anchored at the top: it grows downward as its options change, never jumps.
        let modal = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, [0.0, 80.0]))
            .frame(
                egui::Frame::new()
                    .fill(t::PANEL)
                    .stroke(Stroke::new(1.0, t::LINE))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.label(egui::RichText::new("Export audio").strong().size(16.0));
                ui.add_space(6.0);
                let j = &mut self.job;
                egui::Grid::new("export-grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        combo(ui, "Format", &mut j.format, &FORMATS);
                        ui.end_row();
                        let mut sources: Vec<(Source, String)> = vec![
                            (Source::Master, "Master".into()),
                            (Source::All, "All individual tracks".into()),
                            (Source::Selected, "Selected tracks only".into()),
                        ];
                        sources.extend(c.tracks.iter().map(|(l, n)| (Source::Track(*l), n.clone())));
                        let l = ui.label(egui::RichText::new("Rendered track").color(t::MUTED));
                        let shown = sources
                            .iter()
                            .find(|s| s.0 == j.source)
                            .map_or("Master".to_string(), |s| s.1.clone());
                        let r = egui::ComboBox::from_id_salt("export-track")
                            .width(320.0)
        .height(480.0)
                            .selected_text(&shown)
                            .show_ui(ui, |ui| {
                                for (s, n) in &sources {
                                    if ui.selectable_label(j.source == *s, n).clicked() {
                                        j.source = *s;
                                    }
                                }
                            })
                            .response
                            .labelled_by(l.id);
                        r.widget_info(|| {
                            let mut i = WidgetInfo::labeled(Role::ComboBox, true, "Rendered track");
                            i.current_text_value = Some(shown.clone());
                            i
                        });
                        ui.end_row();
                        let mut ranges = vec![(Range::Song, "The whole song")];
                        if c.has_loop {
                            ranges.push((Range::Loop, "The loop"));
                        }
                        if c.has_selection {
                            ranges.push((Range::Selection, "The time selection"));
                        }
                        if !ranges.iter().any(|r| r.0 == j.range) {
                            j.range = Range::Song;
                        }
                        let l = ui.label(egui::RichText::new("Range").color(t::MUTED));
                        let shown = ranges
                            .iter()
                            .find(|r| r.0 == j.range)
                            .map_or("The whole song", |r| r.1);
                        let r = egui::ComboBox::from_id_salt("export-range")
                            .width(320.0)
        .height(480.0)
                            .selected_text(shown)
                            .show_ui(ui, |ui| {
                                for (r, n) in &ranges {
                                    if ui.selectable_label(j.range == *r, *n).clicked() {
                                        j.range = *r;
                                    }
                                }
                            })
                            .response
                            .labelled_by(l.id);
                        r.widget_info(|| {
                            let mut i = WidgetInfo::labeled(Role::ComboBox, true, "Range");
                            i.current_text_value = Some(shown.to_string());
                            i
                        });
                        ui.end_row();
                        combo(ui, "Loudness", &mut j.loudness, &LOUDNESS);
                        ui.end_row();
                        if j.source != Source::Master {
                            let l = ui.label(egui::RichText::new("File names").color(t::MUTED));
                            let r = ui
                                .add(egui::TextEdit::singleline(&mut j.pattern).desired_width(320.0))
                                .labelled_by(l.id)
                                .on_hover_text("{song}, {track}, {n} (its number), {range} (Song, Loop or Selection), {date}");
                            let _ = r;
                            ui.end_row();
                        }
                    });
                if j.source == Source::Master {
                    let r = ui.checkbox(&mut j.draft, "Make it the song's draft (Flowstate plays it on Home)");
                    r.widget_info(|| {
                        WidgetInfo::selected(Role::CheckBox, true, j.draft, "Make it the song's draft")
                    });
                } else {
                    ui.label(
                        egui::RichText::new("Each track is rendered soloed through the returns and the master.")
                            .font(t::small())
                            .color(t::QUIET),
                    );
                }
                ui.label(
                    egui::RichText::new("48 kHz, rendered by the same engine you hear, faster than real time. A LUFS target drives a limiter after the master and keeps true peak at or under -1 dBTP. Files go into the song's Exports folder.")
                        .font(t::small())
                        .color(t::QUIET),
                );
                if let Some((n, bad)) = &self.note {
                    let r = ui.label(
                        egui::RichText::new(n)
                            .font(t::small())
                            .color(if *bad { t::RECORD } else { t::MUTED }),
                    );
                    let n = n.clone();
                    r.widget_info(|| {
                        let mut i = WidgetInfo::labeled(Role::Status, true, "Export note");
                        i.current_text_value = Some(n.clone());
                        i
                    });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if crate::widgets::button(ui, "Cancel", "Cancel", true).clicked() {
                        close = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::firstrun::primary(ui, "Export").clicked() {
                            go = Some(self.job.clone());
                        }
                    });
                });
            });
        if close || modal.should_close() {
            self.open = false;
        }
        go
    }
}

/// A labelled menu of (key, name) choices.
fn combo(ui: &mut egui::Ui, name: &str, value: &mut String, choices: &[(&str, &str)]) {
    let l = ui.label(egui::RichText::new(name).color(t::MUTED));
    let shown = choices
        .iter()
        .find(|c| c.0 == value)
        .map_or(choices[0].1, |c| c.1)
        .to_string();
    let r = egui::ComboBox::from_id_salt(("export", name))
        .width(320.0)
        .height(480.0)
        .selected_text(&shown)
        .show_ui(ui, |ui| {
            for (k, n) in choices {
                if ui.selectable_label(value == k, *n).clicked() {
                    *value = k.to_string();
                }
            }
        })
        .response
        .labelled_by(l.id);
    r.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::ComboBox, true, name);
        i.current_text_value = Some(shown.clone());
        i
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_files_as_the_page_does() {
        assert_eq!(
            stem_name(
                "{song} {track}",
                "My: Song",
                "Bass",
                2,
                "Song",
                "2026-12-22",
                "wav"
            ),
            "My Song Bass.wav"
        );
        assert_eq!(
            stem_name(
                "{n} {track} {range} {date}",
                "S",
                "Keys",
                3,
                "Loop",
                "2026-12-22",
                "flac"
            ),
            "03 Keys Loop 2026-12-22.flac"
        );
        assert_eq!(
            stem_name("...", "S", "T", 1, "Song", "d", "mp3"),
            "Untitled.mp3"
        );
        assert_eq!(stem_name("", "S", "T", 1, "Song", "d", "wav"), "S T.wav");
    }

    #[test]
    fn formats_map_to_the_encoder() {
        use ripple_bridge::encode::Format;
        assert_eq!(format_of("wav-24"), Format::Wav { bits: 24 });
        assert_eq!(format_of("wav-32"), Format::Wav32);
        assert_eq!(format_of("mp3-192"), Format::Mp3 { kbps: 192 });
        assert_eq!(format_of("flac-16").ext().0, "flac");
    }
}
