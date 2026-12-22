//! Audio and MIDI setup's MIDI part (N6): the MIDI inputs the app plays (USB class-compliant
//! keyboards and pads, opened by ripple-bridge's `midi_in` on the desktop) and the outputs
//! there are, as the bridge lists them; why there is none; the computer keyboard's key.

use egui::{Role, WidgetInfo};

use crate::bridge::Bridge;
use crate::tokens as t;

/// The lines the setup shows for the MIDI ports (tested apart from drawing).
pub fn lines(p: &ripple_bridge::MidiPorts) -> (String, String) {
    let list = |v: &[String], off: &[String]| {
        if v.is_empty() {
            "none".to_string()
        } else {
            v.iter()
                .map(|n| {
                    if off.contains(n) {
                        format!("{n} (off)")
                    } else {
                        n.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    (list(&p.inputs, &p.off), list(&p.outputs, &[]))
}

/// Draws the MIDI ports under the audio setup.
pub fn section(ui: &mut egui::Ui, bridge: &mut dyn Bridge) {
    let ports = bridge.midi_ports();
    let (ins, outs) = lines(&ports);
    ui.add_space(6.0);
    ui.label(egui::RichText::new("MIDI").strong().color(t::TEXT));
    for (name, shown, value) in [
        ("MIDI inputs", "Inputs", ins),
        ("MIDI outputs", "Outputs", outs),
    ] {
        let r = ui.label(
            egui::RichText::new(format!("{shown}: {value}"))
                .font(t::small())
                .color(t::MUTED),
        );
        r.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Status, true, name);
            i.current_text_value = Some(value.clone());
            i
        });
    }
    let note = match &ports.error {
        Some(e) if ports.inputs.is_empty() => format!(
            "No MIDI keyboard here ({e}). Ctrl+Shift+K plays notes on the computer keyboard."
        ),
        _ => "Keyboards and pads (USB class-compliant MIDI 1.0) play the armed instrument tracks. Ctrl+Shift+K plays notes on the computer keyboard.".into(),
    };
    ui.label(egui::RichText::new(note).font(t::small()).color(t::QUIET));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_are_listed_with_the_ones_off() {
        let p = ripple_bridge::MidiPorts {
            inputs: vec!["Keystation 49".into(), "Launchpad X".into()],
            off: vec!["Launchpad X".into()],
            outputs: vec![],
            error: None,
        };
        assert_eq!(
            lines(&p),
            (
                "Keystation 49, Launchpad X (off)".to_string(),
                "none".to_string()
            )
        );
    }
}
