//! The audio setup panel (the palette's "Audio and MIDI setup…", or the engine's name in the
//! status line): the driver and the buffer size, and the first-run flow's "In use" line saying
//! what actually plays. The browser picks its own output and buffer: there only the line shows.

use crate::bridge::{in_use_line, AudioRequest, Bridge, BUFFERS};
use crate::tokens as t;
use egui::{Id, Role, Stroke, WidgetInfo};

/// The panel's state: open or not, the drivers as listed when it opened (listing asks the
/// driver host, too slow for every frame), and the last error.
#[derive(Default)]
pub struct AudioPanel {
    pub open: bool,
    devices: Vec<String>,
    pub error: Option<String>,
}

impl AudioPanel {
    pub fn show(&mut self, bridge: &dyn Bridge) {
        self.open = true;
        self.devices = bridge.audio_devices();
        self.error = None;
    }

    /// Draws the panel; a driver or buffer chosen goes to the bridge at once.
    pub fn ui(&mut self, ctx: &egui::Context, bridge: &mut dyn Bridge, web: Option<Option<f64>>) {
        if !self.open {
            return;
        }
        let setup = bridge.audio_setup();
        let mut close = false;
        let mut request = None;
        let id = Id::unique("audio-setup");
        let modal = egui::Modal::new(id)
            .frame(
                egui::Frame::new()
                    .fill(t::PANEL)
                    .stroke(Stroke::new(1.0, t::LINE))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.label(egui::RichText::new("Audio setup").strong().color(t::TEXT));
                ui.add_space(8.0);
                if web.is_none() {
                    let current = setup.as_ref().map(|s| s.device.clone());
                    egui::Grid::new("audio-grid")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            let l = ui.label(egui::RichText::new("Driver").color(t::MUTED));
                            let shown = current.clone().unwrap_or_else(|| "None".into());
                            let r = egui::ComboBox::from_id_salt("driver")
                                .width(320.0)
                                .selected_text(&shown)
                                .show_ui(ui, |ui| {
                                    if self.devices.is_empty() {
                                        ui.label(
                                            egui::RichText::new("No drivers found")
                                                .color(t::QUIET),
                                        );
                                    }
                                    for d in &self.devices {
                                        let on = current.as_deref() == Some(d.as_str());
                                        if ui.selectable_label(on, d).clicked() && !on {
                                            request = Some(AudioRequest {
                                                device: Some(d.clone()),
                                                buffer: None,
                                            });
                                        }
                                    }
                                });
                            let r = r.response.labelled_by(l.id);
                            r.widget_info(|| {
                                let mut i = WidgetInfo::labeled(Role::ComboBox, true, "Driver");
                                i.current_text_value = Some(shown.clone());
                                i
                            });
                            ui.end_row();
                            let l = ui.label(egui::RichText::new("Buffer").color(t::MUTED));
                            let buffer = setup.as_ref().map(|s| s.buffer);
                            let shown = buffer.map_or("—".into(), |b| {
                                format!("{b} frames ({:.1} ms)", b as f64 / 48.0)
                            });
                            let r = egui::ComboBox::from_id_salt("buffer")
                                .width(320.0)
                                .selected_text(&shown)
                                .show_ui(ui, |ui| {
                                    for b in BUFFERS {
                                        let on = buffer == Some(b);
                                        let text = format!("{b} frames ({:.1} ms)", b as f64 / 48.0);
                                        if ui.selectable_label(on, text).clicked() && !on {
                                            request = Some(AudioRequest {
                                                device: None,
                                                buffer: Some(b),
                                            });
                                        }
                                    }
                                });
                            let r = r.response.labelled_by(l.id);
                            r.widget_info(|| {
                                let mut i =
                                    WidgetInfo::labeled(Role::ComboBox, true, "Buffer size");
                                i.current_text_value = Some(shown.clone());
                                i
                            });
                            ui.end_row();
                        });
                    ui.add_space(8.0);
                }
                let line = in_use_line(setup.as_ref(), web);
                let r = ui.label(egui::RichText::new(&line).color(t::TEXT));
                r.widget_info(|| {
                    let mut i = WidgetInfo::labeled(Role::Status, true, "In use");
                    i.current_text_value = Some(line.clone());
                    i
                });
                if let Some(e) = &self.error {
                    ui.label(egui::RichText::new(e).color(t::RECORD));
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "48 kHz, always (the standard setup). A smaller buffer answers sooner; a larger one plays more tracks without dropouts.",
                    )
                    .font(t::small())
                    .color(t::QUIET),
                );
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        if let Some(r) = request {
            self.error = bridge.set_audio(&r).err();
        }
        if close || modal.should_close() {
            self.open = false;
        }
    }
}
