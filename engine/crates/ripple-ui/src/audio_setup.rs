//! Audio and MIDI setup (the palette's "Audio output and MIDI…", the engine's name in the status
//! line, Settings' "Audio and MIDI setup…" and the first-run flow's first step), as the page's
//! (`app/web/lite/firstrun.js` driverPicker, inUse): the audio devices (ASIO drivers, then
//! Windows audio, WASAPI, the shared fallback) with Refresh for one plugged in since, why a pick
//! didn't open, where the sound goes (the device, its driver, its outputs), the buffer, the
//! "In use" line saying what actually plays, Restart audio (Ctrl+Alt+Shift+R) and Stop all
//! sound (Ctrl+.). The browser picks its own output and buffer: there only the line shows.

use crate::bridge::{in_use_line, AudioRequest, Bridge, BUFFERS};
use crate::tokens as t;
use egui::{Id, Role, Stroke, WidgetInfo};

/// What the key of a WASAPI device starts with (ripple-native audio_devices).
pub const WASAPI_PREFIX: &str = "WASAPI: ";

/// A device's key as the list shows it (firstrun.js deviceOptions): Windows audio's devices
/// by name, "(Windows audio)" after it; ASIO drivers as they are.
pub fn device_label(key: &str) -> String {
    match key.strip_prefix(WASAPI_PREFIX) {
        Some(name) => format!("{} (Windows audio)", name.trim()),
        None => key.to_string(),
    }
}

/// The "In use" line, with what Windows audio and a driver that runs another buffer add
/// (report.js audioInUse).
pub fn in_use(bridge: &dyn Bridge, web: Option<Option<f64>>) -> String {
    let setup = bridge.audio_setup();
    let mut line = in_use_line(setup.as_ref(), web);
    if setup
        .as_ref()
        .is_some_and(|s| s.device.starts_with(WASAPI_PREFIX))
    {
        line.push_str(" Windows sets the buffer.");
    }
    line
}

/// Why a device didn't open, with what to try (ripple-native audio_devices::explain on the
/// desktop; the error as it is in the browser).
pub fn explain(key: &str, error: &str) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if error.contains("didn't open") {
            return error.to_string();
        }
        use ripple_native::audio_devices::{explain, Choice, Driver};
        explain(&Choice::parse(key, Driver::Asio), error)
    }
    #[cfg(target_arch = "wasm32")]
    {
        format!("{key} didn't open: {error}")
    }
}

/// The setup's state: the devices as listed when it opened (listing asks the driver host, too
/// slow for every frame), and the last note (a device opened, or why it didn't).
#[derive(Default)]
pub struct AudioSetupState {
    devices: Vec<String>,
    listed: bool,
    /// What happened last, and whether it went wrong.
    pub note: Option<(String, bool)>,
}

impl AudioSetupState {
    /// Lists the devices again (Refresh, or the first time it shows).
    pub fn refresh(&mut self, bridge: &dyn Bridge) {
        self.devices = bridge.audio_devices();
        self.listed = true;
    }

    pub fn devices(&self) -> &[String] {
        &self.devices
    }

    /// Draws the device picker, Refresh, the route, the buffer, the "In use" line, Restart audio
    /// and Stop all sound; a choice goes to the bridge at once. `web`: the browser's output
    /// latency (only the line shows there).
    pub fn body(&mut self, ui: &mut egui::Ui, bridge: &mut dyn Bridge, web: Option<Option<f64>>) {
        if !self.listed {
            self.refresh(bridge);
        }
        let setup = bridge.audio_setup();
        let mut request = None;
        let line = in_use(bridge, web);
        let r = ui.label(egui::RichText::new(&line).font(t::small()).color(t::MUTED));
        r.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Status, true, "In use");
            i.current_text_value = Some(line.clone());
            i
        });
        if web.is_some() {
            return;
        }
        let current = setup.as_ref().map(|s| s.device.clone());
        let mut refresh = false;
        egui::Grid::new("audio-grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                let l = ui.label(egui::RichText::new("Driver").color(t::MUTED));
                ui.horizontal(|ui| {
                    let shown = current
                        .as_deref()
                        .map_or("No audio device found".to_string(), device_label);
                    let r = egui::ComboBox::from_id_salt("driver")
                        .width(300.0)
                        .selected_text(&shown)
                        .show_ui(ui, |ui| {
                            if self.devices.is_empty() {
                                ui.label(egui::RichText::new("No drivers found").color(t::QUIET));
                            }
                            for d in &self.devices {
                                let on = current.as_deref() == Some(d.as_str());
                                let b = ui.selectable_label(on, device_label(d));
                                if b.clicked() && !on {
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
                    if crate::widgets::button(ui, "Refresh", "Refresh", true)
                        .on_hover_text(
                            "Refresh: list the audio devices again (one plugged in since)",
                        )
                        .clicked()
                    {
                        refresh = true;
                    }
                });
                ui.end_row();
                let l = ui.label(egui::RichText::new("Buffer").color(t::MUTED));
                let buffer = setup.as_ref().map(|s| s.buffer);
                let text = |b: u32| format!("{b} frames ({:.1} ms)", b as f64 / 48.0);
                let shown = buffer.map_or("—".into(), text);
                let r = egui::ComboBox::from_id_salt("buffer")
                    .width(300.0)
                    .selected_text(&shown)
                    .show_ui(ui, |ui| {
                        for b in BUFFERS {
                            let on = buffer == Some(b);
                            if ui.selectable_label(on, text(b)).clicked() && !on {
                                request = Some(AudioRequest {
                                    device: None,
                                    buffer: Some(b),
                                });
                            }
                        }
                    });
                let r = r.response.labelled_by(l.id);
                r.widget_info(|| {
                    let mut i = WidgetInfo::labeled(Role::ComboBox, true, "Buffer size");
                    i.current_text_value = Some(shown.clone());
                    i
                });
                ui.end_row();
            });
        if self.devices.is_empty() && current.is_none() {
            ui.label(
                egui::RichText::new("No audio device found. Plug one in and Refresh, or install your interface\u{2019}s ASIO driver.")
                    .font(t::small())
                    .color(t::RECORD),
            );
        }
        if let Some((note, bad)) = &self.note {
            let r = ui.label(egui::RichText::new(note).font(t::small()).color(if *bad {
                t::RECORD
            } else {
                t::MUTED
            }));
            let note = note.clone();
            r.widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::Status, true, "Audio note");
                i.current_text_value = Some(note.clone());
                i
            });
        }
        if let Some(route) = bridge.audio_route() {
            let r = ui.label(egui::RichText::new(&route).font(t::small()).color(t::MUTED));
            r.widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::Status, true, "Where the sound goes");
                i.current_text_value = Some(route.clone());
                i
            });
        }
        ui.horizontal(|ui| {
            if crate::widgets::button(ui, "Restart audio", "Restart audio", true)
                .on_hover_text("Restart audio: close the audio device and open it again; the song stays (Ctrl+Alt+Shift+R)")
                .clicked()
            {
                self.note = Some(restart(bridge));
            }
            if crate::widgets::button(ui, "Stop all sound", "Stop all sound", true)
                .on_hover_text("Stop all sound: stop, release every note, clear the effects\u{2019} tails (Ctrl+.)")
                .clicked()
            {
                bridge.stop_all_sound();
                self.note = Some(("Stopped all sound".into(), false));
            }
        });
        crate::record::midi_setup::section(ui, bridge);
        ui.label(
            egui::RichText::new(
                "48 kHz, always (the standard setup). A smaller buffer answers sooner; a larger one plays more tracks without dropouts. ASIO plays through the interface's own outputs, not the PC's speakers.",
            )
            .font(t::small())
            .color(t::QUIET),
        );
        if refresh {
            self.refresh(bridge);
            self.note = None;
        }
        if let Some(r) = request {
            self.note = Some(set_note(&r, bridge.set_audio(&r)));
        }
    }
}

/// What a change of device or buffer leaves as the setup's note (and whether it warns): a
/// device that opened without the inputs asked for says so (`Ok(Some)`: never a silent
/// fallback to playback only).
pub fn set_note(r: &AudioRequest, result: Result<Option<String>, String>) -> (String, bool) {
    match result {
        Ok(Some(n)) => (n, true),
        Ok(None) => match &r.device {
            Some(d) => (format!("{} is open.", device_label(d)), false),
            None => (format!("Buffer: {} frames", r.buffer.unwrap_or(0)), false),
        },
        Err(e) => match &r.device {
            Some(d) => (explain(d, &e), true),
            None => (
                format!("The driver refused {} frames: {e}", r.buffer.unwrap_or(0)),
                true,
            ),
        },
    }
}

/// Restart audio: the note it leaves.
pub fn restart(bridge: &mut dyn Bridge) -> (String, bool) {
    match bridge.restart_audio() {
        Ok(()) => ("Audio restarted".into(), false),
        Err(e) => (format!("Audio didn't restart: {e}"), true),
    }
}

/// The panel (a modal over the app).
#[derive(Default)]
pub struct AudioPanel {
    pub open: bool,
    pub state: AudioSetupState,
}

impl AudioPanel {
    pub fn show(&mut self, bridge: &dyn Bridge) {
        self.open = true;
        self.state.refresh(bridge);
        self.state.note = None;
    }

    /// Draws the panel; a driver or buffer chosen goes to the bridge at once.
    pub fn ui(&mut self, ctx: &egui::Context, bridge: &mut dyn Bridge, web: Option<Option<f64>>) {
        if !self.open {
            return;
        }
        let mut close = false;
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
                ui.set_width(560.0);
                ui.label(
                    egui::RichText::new("Audio and MIDI setup")
                        .strong()
                        .color(t::TEXT),
                );
                ui.add_space(8.0);
                self.state.body(ui, bridge, web);
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        if close || modal.should_close() {
            self.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_labelled_as_the_page_labels_them() {
        assert_eq!(
            device_label("WASAPI: Speakers (Realtek)"),
            "Speakers (Realtek) (Windows audio)"
        );
        assert_eq!(device_label("Focusrite USB ASIO"), "Focusrite USB ASIO");
    }

    #[test]
    fn a_device_opened_for_playback_only_says_so() {
        let r = AudioRequest {
            device: Some("Focusrite USB ASIO".into()),
            buffer: None,
        };
        let why = "Focusrite USB ASIO (ASIO) opened for playback only: its inputs didn't open";
        assert_eq!(set_note(&r, Ok(Some(why.into()))), (why.to_string(), true));
        assert_eq!(
            set_note(&r, Ok(None)),
            ("Focusrite USB ASIO is open.".to_string(), false)
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_device_that_didnt_open_says_why() {
        let e = explain("Focusrite USB ASIO", "device in use");
        assert!(e.starts_with("Focusrite USB ASIO (ASIO) didn't open: device in use."));
        assert!(e.contains("close other audio programs"));
        assert_eq!(explain("x", "x didn't open: y"), "x didn't open: y");
    }
}
