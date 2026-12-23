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

/// The inputs off once `name` is switched on or off.
pub fn toggled(off: &[String], name: &str) -> Vec<String> {
    if off.iter().any(|n| n == name) {
        off.iter().filter(|n| *n != name).cloned().collect()
    } else {
        let mut v = off.to_vec();
        v.push(name.to_string());
        v
    }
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
    // Each input on or off (the page's MIDI-off list; remembered between launches).
    if !ports.inputs.is_empty() {
        let mut off = ports.off.clone();
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for n in &ports.inputs {
                let on = !off.contains(n);
                let r = crate::widgets::toggle(ui, &format!("MIDI input {n}"), n, on, t::ACCENT)
                    .on_hover_text(if on {
                        "Plays the armed tracks: click to switch it off"
                    } else {
                        "Switched off: click to play the armed tracks with it"
                    });
                if r.clicked() {
                    off = toggled(&off, n);
                    changed = true;
                }
            }
        });
        if changed {
            bridge.set_midi_off(off);
        }
    }
    // N7e: MPE (the `mpe-input` command sets it; a controller that configures itself is MPE).
    let mpe = if bridge.mpe() { "on" } else { "off" };
    let r = ui.label(
        egui::RichText::new(format!("MPE: {mpe} (the mpe-input command, Ctrl+K)"))
            .font(t::small())
            .color(t::MUTED),
    );
    r.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::Status, true, "MPE input");
        i.current_text_value = Some(mpe.into());
        i
    });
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
    fn an_input_is_switched_off_and_on() {
        let off = toggled(&[], "Launchpad X");
        assert_eq!(off, ["Launchpad X"]);
        assert!(toggled(&off, "Launchpad X").is_empty());
    }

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
