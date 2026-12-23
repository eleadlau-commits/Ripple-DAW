//! The instrument picker (N7b; devices.js instrumentPicker): the track's box at the device
//! panel's left lists what a track can play — Audio, every instrument in the registry's order,
//! Instrument Rack, a VST3 plug-in — the one playing checked. A pick is one undo step
//! (`setInstrument`; a VST3 instrument in the slot makes way first, `setPlugin` slot -1 null).
//! VST3 opens the Plug-ins card's list for the instrument slot (the desktop's alone).

use egui::{vec2, Id, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo};
use ripple_song::json::Value;

use super::model::{self, command, n, s};
use super::{Chain, Section};
use crate::tokens as t;

/// One row: the kind (`audio`, an instrument's, `instrumentRack`, `vst3`), its text, its
/// tooltip.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub kind: String,
    pub text: String,
    pub full: String,
}

/// Every choice, in the page's order (Audio, the registry's instruments by code, Instrument
/// Rack, VST3).
pub fn choices() -> Vec<Choice> {
    let mut out = vec![Choice {
        kind: "audio".into(),
        text: "Audio".into(),
        full: "Audio: the track plays its recordings".into(),
    }];
    let data = ripple_bridge::registry::data();
    let mut insts: Vec<(&String, u16)> =
        data.instruments.iter().map(|(k, d)| (k, d.code)).collect();
    insts.sort_by_key(|(k, c)| (*c, (*k).clone()));
    for (k, _) in insts {
        let name = name_of(k);
        out.push(Choice {
            kind: k.clone(),
            text: name.clone(),
            full: name,
        });
    }
    out.push(Choice {
        kind: "instrumentRack".into(),
        text: "Instrument Rack".into(),
        full: "Instrument Rack: chains of instruments, split or layered by key, velocity and chain select".into(),
    });
    out.push(Choice {
        kind: "vst3".into(),
        text: "VST3 plug-in".into(),
        full: "A VST3 instrument".into(),
    });
    out
}

fn name_of(kind: &str) -> String {
    match kind {
        "drums" => "Drum Rack".into(),
        "synth" => "Synth".into(),
        k => super::spec::kind_name(k),
    }
}

/// What the track plays now, as a choice's kind.
pub fn current(chain: &Chain) -> String {
    if !chain.instrument {
        return "audio".into();
    }
    let vst = chain
        .plugins
        .iter()
        .any(|p| p.get("slot").and_then(Value::as_f64) == Some(-1.0));
    if vst {
        return "vst3".into();
    }
    match chain
        .cards
        .iter()
        .find(|c| c.section == Section::Instrument)
    {
        Some(c) if c.kind == "drumRack" => "drums".into(),
        Some(c) => c.kind.clone(),
        None => "synth".into(),
    }
}

/// What picking `kind` on `lane` does, when it changes anything: the command, and whether
/// the plug-in list opens for the instrument slot (VST3).
pub fn pick(lane: usize, now: &str, kind: &str, vst: bool) -> Option<(Value, bool)> {
    if kind == now {
        return None;
    }
    let ln = n(lane as f64);
    if kind == "vst3" {
        if now == "audio" {
            let c = command(
                "setInstrument",
                "Instrument track",
                vec![("lane", ln), ("kind", s("synth"))],
            );
            return Some((c, true));
        }
        return Some((Value::Null, true));
    }
    let label = match kind {
        "audio" => "Audio track".to_string(),
        k => name_of(k),
    };
    let set = model::obj(vec![
        ("cmd", s("setInstrument")),
        ("lane", ln.clone()),
        (
            "kind",
            if kind == "audio" {
                Value::Null
            } else {
                s(kind)
            },
        ),
    ]);
    let mut cmds = Vec::new();
    if vst {
        cmds.push(model::obj(vec![
            ("cmd", s("setPlugin")),
            ("lane", ln),
            ("slot", n(-1.0)),
            ("plugin", Value::Null),
        ]));
    }
    cmds.push(set);
    Some((
        command("batch", &label, vec![("cmds", Value::Arr(cmds))]),
        false,
    ))
}

/// The picker in `r` (the track's box under its name); a row's click picks.
pub fn show(ui: &mut Ui, r: Rect, chain: &Chain, enabled: bool) -> Option<(Value, bool)> {
    let now = current(chain);
    let vst = now == "vst3";
    let native = cfg!(not(target_arch = "wasm32"));
    let mut picked = None;
    let mut child = ui.new_child(UiBuilder::new().max_rect(r));
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    let resp = child.interact(r, Id::unique("inst-picker"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, true, "Instrument"));
    egui::ScrollArea::vertical()
        .id_salt(("inst-picker", chain.lane))
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
            for c in choices() {
                let on = c.kind == now;
                let ok = enabled && (c.kind != "vst3" || native);
                let (row, resp) =
                    ui.allocate_exact_size(vec2(r.width() - 10.0, 16.0), Sense::click());
                let text = c.text.clone();
                resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ok, on, &text));
                if on {
                    ui.painter().rect_filled(row, 3.0, t::SELECTED);
                    ui.painter().rect_stroke(
                        row,
                        3.0,
                        Stroke::new(1.0, t::ACCENT),
                        egui::StrokeKind::Inside,
                    );
                } else if resp.hovered() && ok {
                    ui.painter().rect_filled(row, 3.0, t::PANEL_2);
                }
                ui.painter().text(
                    row.left_center() + vec2(6.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &c.text,
                    t::small(),
                    if !ok {
                        t::QUIET
                    } else if on {
                        t::TEXT
                    } else {
                        t::MUTED
                    },
                );
                if on
                    && ui.data(|d| {
                        d.get_temp::<String>(Id::unique(("inst-picker-shown", chain.lane)))
                    }) != Some(now.clone())
                {
                    resp.scroll_to_me(Some(egui::Align::Center));
                    ui.data_mut(|d| {
                        d.insert_temp(Id::unique(("inst-picker-shown", chain.lane)), now.clone())
                    });
                }
                let full = if c.kind == "vst3" && !native {
                    "VST3 instruments play in Ripple Workspace for Windows".to_string()
                } else {
                    c.full.clone()
                };
                if resp.on_hover_text(full).clicked() && ok {
                    picked = pick(chain.lane, &now, &c.kind, vst);
                }
            }
        });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choices_run_audio_instruments_rack_vst() {
        ripple_bridge::registry::install();
        let c = choices();
        assert_eq!(c[0].kind, "audio");
        assert_eq!(c.last().unwrap().kind, "vst3");
        assert_eq!(c[c.len() - 2].kind, "instrumentRack");
        for k in [
            "synth",
            "sampler",
            "wavetable",
            "drift",
            "fm",
            "drums",
            "analog",
        ] {
            assert!(c.iter().any(|x| x.kind == k), "{k}");
        }
        assert!(c.iter().any(|x| x.text == "Drum Rack"));
    }

    #[test]
    fn a_pick_is_one_command() {
        assert_eq!(pick(2, "synth", "synth", false), None);
        let (c, open) = pick(2, "synth", "audio", false).unwrap();
        assert!(!open);
        let cmds = c.get("cmds").and_then(Value::as_arr).unwrap();
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].get("kind"), Some(&Value::Null));
        // From a VST3 instrument: the slot is emptied in the same step.
        let (c, _) = pick(2, "vst3", "wavetable", true).unwrap();
        let cmds = c.get("cmds").and_then(Value::as_arr).unwrap();
        assert_eq!(
            cmds[0].get("cmd").and_then(Value::as_str),
            Some("setPlugin")
        );
        assert_eq!(
            cmds[1].get("kind").and_then(Value::as_str),
            Some("wavetable")
        );
        // VST3 on an audio track makes it an instrument track and opens the list.
        let (c, open) = pick(2, "audio", "vst3", false).unwrap();
        assert!(open);
        assert_eq!(c.get("cmd").and_then(Value::as_str), Some("setInstrument"));
        assert_eq!(pick(2, "synth", "vst3", false), Some((Value::Null, true)));
    }
}
