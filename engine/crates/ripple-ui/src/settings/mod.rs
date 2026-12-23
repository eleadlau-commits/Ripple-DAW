//! Settings (N5), as the page's (#181, E's ask: the logo opens Settings): click the logo at the
//! transport bar's left, or the palette's "Settings". Its links open Audio and MIDI setup and the
//! keyboard shortcuts (Ctrl+,: every command with its keys, searchable); its Audio part has the
//! buffer and the latency the driver reports; Appearance has the theme (one, dark, from the
//! tokens) and the interface's size, kept on this computer.
//!
//! `shell.rs` is where the N5 parts meet the Workspace: [`Shell`] holds Settings, the first run,
//! Help, the Info View, Export and the files' state, and runs their commands.

pub mod keymap;
pub mod keys;
pub mod shell;

pub use keys::Keys;

pub use shell::Shell;

use crate::bridge::{Bridge, BUFFERS};
use crate::tokens as t;
use egui::{Id, Role, Sense, Stroke, Vec2, WidgetInfo};

/// The prefs' key for the interface's size (a zoom factor).
pub const SCALE: &str = "ui-scale";
/// The sizes offered.
pub const SCALES: [(f32, &str); 4] = [(0.9, "90%"), (1.0, "100%"), (1.1, "110%"), (1.25, "125%")];

/// What Settings asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsAct {
    AudioSetup,
    Keys,
    Scale(f32),
    /// The Sync rows changed (N6: Link, MIDI clock out).
    Sync(ripple_bridge::SyncSettings),
    /// N7a: the Plug-ins or Autosave rows.
    Safety(crate::safety::RowAct),
}

/// The logo at the transport bar's left: a button that opens Settings.
pub fn logo(ui: &mut egui::Ui) -> egui::Response {
    let font = egui::FontId::proportional(15.0);
    let galley = ui
        .painter()
        .layout_no_wrap("Ripple Workspace".into(), font, t::TEXT);
    let size = galley.size() + Vec2::new(12.0, 10.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_text("Settings: audio, MIDI, keyboard shortcuts and sync");
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Ripple Workspace: Settings"));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if resp.hovered() || resp.has_focus() {
            p.rect_filled(rect, egui::CornerRadius::same(t::RADIUS), t::PANEL_2);
        }
        p.galley(rect.left_top() + Vec2::new(6.0, 5.0), galley, t::TEXT);
    }
    resp
}

/// The latency line (app.js showAudio): output, input, dropouts, as the driver reports them.
pub fn latency_line(bridge: &dyn Bridge) -> String {
    let Some(s) = bridge.audio_setup() else {
        return "Play something to measure the latency.".into();
    };
    let mut parts = Vec::new();
    if let Some(o) = s.out_ms {
        parts.push(format!("Output {o:.1} ms"));
    }
    if let Some(i) = s.in_ms {
        parts.push(format!("input {i:.1} ms"));
    }
    if s.late > 0 {
        parts.push(format!(
            "{} dropout{} so far",
            s.late,
            if s.late == 1 { "" } else { "s" }
        ));
    }
    if parts.is_empty() {
        "Play something to measure the latency.".into()
    } else {
        format!("{}, as the driver reports it.", parts.join(", "))
    }
}

/// Settings' state.
#[derive(Default)]
pub struct Settings {
    pub open: bool,
    /// What the buffer's change did.
    pub note: Option<(String, bool)>,
    /// The sync settings and what the sync side says (where there is one: the desktop), for
    /// the Sync section's rows (`link::rows`); set by the Workspace each frame.
    pub sync: Option<(ripple_bridge::SyncSettings, ripple_bridge::SyncState)>,
    /// N7a: the Plug-ins and Autosave rows (the desktop), set by the Workspace each frame.
    pub safety: Option<crate::safety::Rows>,
}

impl Settings {
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        bridge: &mut dyn Bridge,
        scale: f32,
        web: bool,
    ) -> Vec<SettingsAct> {
        let mut acts = Vec::new();
        if !self.open {
            return acts;
        }
        let mut close = false;
        let id = Id::unique("settings");
        let modal = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, [0.0, 80.0]))
            .frame(frame())
            .show(ctx, |ui| {
                ui.set_width(520.0);
                let head = ui.label(egui::RichText::new("Settings").strong().size(16.0));
                head.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, "Settings"));
                ui.horizontal(|ui| {
                    if crate::widgets::button(ui, "Audio and MIDI setup…", "Audio and MIDI setup…", true)
                        .clicked()
                    {
                        acts.push(SettingsAct::AudioSetup);
                    }
                    if crate::widgets::button(ui, "Keyboard shortcuts…", "Keyboard shortcuts…", true)
                        .clicked()
                    {
                        acts.push(SettingsAct::Keys);
                    }
                });
                ui.add_space(8.0);
                section(ui, "Audio");
                if !web {
                    if let Some(s) = bridge.audio_setup() {
                        let l = ui.label(egui::RichText::new("Buffer size").color(t::MUTED));
                        let text = |b: u32| format!("{b} frames ({:.2} ms)", b as f64 / 48.0);
                        let shown = text(s.buffer);
                        let mut pick = None;
                        let r = egui::ComboBox::from_id_salt("settings-buffer")
                            .width(260.0)
                            .selected_text(&shown)
                            .show_ui(ui, |ui| {
                                for b in BUFFERS {
                                    if ui.selectable_label(b == s.buffer, text(b)).clicked()
                                        && b != s.buffer
                                    {
                                        pick = Some(b);
                                    }
                                }
                            })
                            .response
                            .labelled_by(l.id);
                        r.widget_info(|| {
                            let mut i = WidgetInfo::labeled(Role::ComboBox, true, "Buffer size");
                            i.current_text_value = Some(shown.clone());
                            i
                        });
                        if let Some(b) = pick {
                            let req = crate::bridge::AudioRequest {
                                device: None,
                                buffer: Some(b),
                            };
                            self.note = Some(match bridge.set_audio(&req) {
                                Ok(Some(n)) => (format!("Buffer: {b} frames. {n}"), true),
                                Ok(None) => (format!("Buffer: {b} frames"), false),
                                Err(e) => (format!("The driver refused {b} frames: {e}"), true),
                            });
                        }
                    }
                }
                let line = latency_line(bridge);
                let r = ui.label(egui::RichText::new(&line).font(t::small()).color(t::MUTED));
                r.widget_info(|| {
                    let mut i = WidgetInfo::labeled(Role::Status, true, "Latency");
                    i.current_text_value = Some(line.clone());
                    i
                });
                if let Some((n, bad)) = &self.note {
                    ui.label(
                        egui::RichText::new(n)
                            .font(t::small())
                            .color(if *bad { t::RECORD } else { t::MUTED }),
                    );
                }
                ui.label(
                    egui::RichText::new(if web {
                        "The browser and the system set this latency. For the lowest, use Ripple Workspace for Windows with your interface\u{2019}s ASIO driver."
                    } else {
                        "Smaller buffers answer sooner but need more of the computer: if you hear crackles, pick a bigger one."
                    })
                    .font(t::small())
                    .color(t::QUIET),
                );
                ui.add_space(8.0);
                section(ui, "Appearance");
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Theme").color(t::MUTED));
                    let r = ui.add_enabled(false, egui::Button::new("Dark"));
                    r.on_disabled_hover_text("One theme for now, made from the app's design tokens")
                        .widget_info(|| WidgetInfo::labeled(Role::Button, false, "Theme: Dark"));
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Interface size").color(t::MUTED));
                    for (s, name) in SCALES {
                        let on = (scale - s).abs() < 0.01;
                        let label = format!("Interface size {name}");
                        let r = crate::widgets::toggle(ui, &label, name, on, t::ACCENT);
                        if r.clicked() && !on {
                            acts.push(SettingsAct::Scale(s));
                        }
                    }
                });
                ui.add_space(8.0);
                if let Some(r) = &self.safety {
                    if let Some(a) = crate::safety::rows(ui, r) {
                        acts.push(SettingsAct::Safety(a));
                    }
                    ui.add_space(8.0);
                }
                section(ui, "Sync");
                if let Some((s, st)) = &self.sync {
                    if let Some(changed) = crate::link::rows(ui, s, st) {
                        acts.push(SettingsAct::Sync(changed));
                    }
                    ui.add_space(4.0);
                }
                ui.label(
                    egui::RichText::new("Shared songs sync in Flowstate and the browser app. Here a song is a project folder: share it, or open it from a synced folder.")
                        .font(t::small())
                        .color(t::QUIET),
                );
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::firstrun::primary(ui, "Done").clicked() {
                        close = true;
                    }
                });
            });
        if close || modal.should_close() {
            self.open = false;
        }
        acts
    }
}

fn section(ui: &mut egui::Ui, name: &str) {
    ui.label(egui::RichText::new(name).strong().color(t::TEXT));
}

fn frame() -> egui::Frame {
    egui::Frame::new()
        .fill(t::PANEL)
        .stroke(Stroke::new(1.0, t::LINE))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latency_line_reads_the_driver() {
        let b = crate::bridge::NullBridge::default();
        assert_eq!(latency_line(&b), "Play something to measure the latency.");
    }
}
