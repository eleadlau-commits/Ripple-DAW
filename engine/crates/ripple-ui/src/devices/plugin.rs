//! VST3 plug-ins (devices.js pluginsDevice, pluginCard, picker, paramKnobs): a track's Plug-ins
//! card, a slot a row (the instrument's when it is an instrument track, then the four effect
//! slots), and a plug-in entry's card in the chain.
//!
//! - "+" lists the plug-ins on this computer (ripple-bridge `plugin_list`, read once: a scan)
//!   that fit the slot (instruments for the instrument's, effects for the others); one picked
//!   is `setPlugin`.
//! - A loaded plug-in's row says how it runs (ripple-bridge `plugin_status`): in a sandbox or
//!   in the app, its latency, late blocks, a crash, or why it didn't load. "In app" runs it in
//!   the app or back in a sandbox (`setPlugin` with its settings kept); × takes it out.
//! - Edit opens its own window: on Windows through ripple-bridge `open_plugin_window` in the
//!   app's window (a sandboxed one's opens above it, in its sandbox); elsewhere the bridge says
//!   why there is none (the tests run this path on the null engine's simulated plug-ins).
//! - Its name shows its parameters as knobs, heard as they turn (`LiveTarget::Plugin`); the
//!   plug-in keeps them, and its settings go into the song when it is saved ([`keep_states`]:
//!   `setPluginState`, not an undo step, as the page's keepPluginStates).

use egui::{Id, Ui};
use ripple_bridge::{PluginStatus, WindowParent};
use ripple_song::{Song, Value};

use super::model::{self, command, list, n, num, obj, s, text, INSERTS};
use super::{Act, Cx, DeviceUi};
use crate::bridge::Bridge;
use crate::knob::Turn;
use crate::tokens as t;
use crate::widgets::{self, KnobSpec};

/// Bytes as base64 (the song keeps plug-in settings and files so).
pub fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let v = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(v >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// How a plug-in runs, in a few words: "Sandboxed · 2.7 ms" (its latency at 48 kHz).
pub fn status_text(st: &PluginStatus) -> String {
    if let Some(e) = &st.error {
        return format!("Didn't load: {e}");
    }
    if st.crashed {
        return "Crashed: bypassed".into();
    }
    let mut parts = vec![if st.sandboxed {
        "Sandboxed"
    } else {
        "In the app"
    }
    .to_string()];
    if st.latency > 0 {
        parts.push(format!("{:.1} ms latency", st.latency as f64 / 48.0));
    }
    if st.late.0 > 0 {
        parts.push(format!("late {} of {} blocks", st.late.0, st.late.1));
    }
    parts.join(" · ")
}

fn set_plugin(lane: usize, slot: i32, plugin: Value, label: &str) -> Value {
    command(
        "setPlugin",
        label,
        vec![
            ("lane", n(lane as f64)),
            ("slot", n(slot as f64)),
            ("plugin", plugin),
        ],
    )
}

/// The owner's plug-in in `slot`.
fn plugin_in(plugins: &[Value], slot: i32) -> Option<&Value> {
    plugins
        .iter()
        .find(|p| num(p, "slot", f64::NAN) == slot as f64)
}

/// A track's Plug-ins card: a row per slot.
pub fn plugins_card(ui: &mut Ui, cx: &mut Cx<'_>) {
    if cx.lane == model::MASTER_LANE {
        return;
    }
    let slots: Vec<i32> = cx
        .instrument
        .then_some(-1)
        .into_iter()
        .chain(0..INSERTS)
        .collect();
    widgets::card(
        ui,
        Id::unique(("plugins", cx.lane)),
        "Plug-ins",
        None,
        |ui| {
            if cfg!(target_arch = "wasm32") {
                ui.label(
                egui::RichText::new("VST3 plug-ins play in Ripple Workspace for Windows; they stay in the song here.")
                    .font(t::small())
                    .color(t::MUTED),
            );
            }
            ui.horizontal_top(|ui| {
                // Two columns of slots: the panel's default height holds them unclipped.
                let rows = slots.len().div_ceil(2).max(1);
                for (k, column) in slots.chunks(rows).enumerate() {
                    if k > 0 {
                        ui.add_space(t::GAP);
                    }
                    ui.vertical(|ui| {
                        for slot in column {
                            slot_row(ui, cx, *slot);
                        }
                    });
                }
                if let Some((lane, slot)) = cx.state.open_params {
                    if lane == cx.lane && plugin_in(cx.plugins, slot).is_some() {
                        widgets::vrule(ui);
                        param_knobs(ui, cx, slot);
                    }
                }
            });
        },
    );
}

fn slot_row(ui: &mut Ui, cx: &mut Cx<'_>, slot: i32) {
    let lane = cx.lane;
    let p = plugin_in(cx.plugins, slot).cloned();
    let label = if slot == -1 {
        "Inst".to_string()
    } else {
        (slot + 1).to_string()
    };
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(&label).font(t::small()).color(t::QUIET));
        let Some(p) = p else {
            ui.label(egui::RichText::new(if slot == -1 { "Built-in instrument" } else { "Empty" }).font(t::small()).color(t::MUTED));
            let what = if slot == -1 { "Play this track with a VST3 instrument" } else { "Add a VST3 effect" };
            if widgets::button(ui, &format!("Add plug-in to slot {label}"), "+", true)
                .on_hover_text(what)
                .clicked()
            {
                cx.state.picking = if cx.state.picking == Some((lane, slot)) { None } else { Some((lane, slot)) };
            }
            return;
        };
        let name = text(&p, "name").to_string();
        let open = cx.state.open_params == Some((lane, slot));
        if widgets::toggle(ui, &format!("{name} parameters"), &name, open, t::ACCENT)
            .on_hover_text("Show its parameters")
            .clicked()
        {
            cx.state.open_params = if open { None } else { Some((lane, slot)) };
        }
        let st = cx.bridge.plugin_status(lane, slot);
        if let Some(st) = &st {
            let warn = st.error.is_some() || st.crashed;
            ui.label(
                egui::RichText::new(status_text(st))
                    .font(t::small())
                    .color(if warn { t::RECORD } else { t::MUTED }),
            );
            // N7e: an ARA plug-in (Melodyne...) that plays the track's clips itself (ara.js).
            if cx.bridge.ara_lanes(cx.song).contains(&(lane, slot)) {
                ui.label(
                    egui::RichText::new("ARA: plays this track's clips")
                        .font(t::small())
                        .color(t::ACCENT),
                )
                .on_hover_text(
                    "The plug-in reads the track's recordings and plays its clips itself; its edits are kept in the project's ARA folder when the song is saved",
                );
            }
            // N7a: a crashed plug-in loaded again (its settings as the song last kept them).
            if st.crashed
                && widgets::button(ui, &format!("Restart {name}"), "Restart", true)
                    .on_hover_text("Load it again: a crash only bypassed it")
                    .clicked()
            {
                cx.bridge.reload_plugins(cx.song, Some((lane, slot)));
                cx.state.params.remove(&(lane, slot));
                cx.push(Act::Do(crate::arrange::Action::Status(format!(
                    "Restarted {name}"
                ))));
            }
            if st.editor && widgets::button(ui, &format!("Edit {name}"), "Edit", true)
                .on_hover_text(format!("Open {name}'s window"))
                .clicked()
            {
                cx.push(Act::OpenEditor { lane, slot });
            }
        }
        // N7a: with "stable plug-ins in the app" on, a plug-in marked stable runs in the app.
        if let Some(marks) = &cx.state.stable_marks {
            let id = p
                .get("cid")
                .and_then(Value::as_str)
                .or_else(|| p.get("path").and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            let on = marks.contains(&id);
            if widgets::toggle(ui, &format!("{name} stable"), "Stable", on, t::ACCENT)
                .on_hover_text(if on {
                    "Marked stable on this computer: runs in the app. Click to sandbox it again"
                } else {
                    "Mark it stable on this computer: it runs in the app, where it costs nothing to reach"
                })
                .clicked()
                && !id.is_empty()
            {
                cx.state.stable_asked.push((id, !on));
            }
        }
        let in_app = model::flag(&p, "inApp");
        if widgets::toggle(ui, &format!("{name} in app"), "In app", in_app, t::ACCENT)
            .on_hover_text(if in_app {
                "Runs in the app: its own window opens, but a crash can close the app. Click to sandbox it"
            } else {
                "Runs in a sandbox: a crash only bypasses it. Click to run it in the app"
            })
            .clicked()
        {
            // Its settings kept, so it comes back as it is.
            let mut next = p.as_obj().cloned().unwrap_or_default();
            next.insert("inApp", Value::Bool(!in_app));
            if let Some(b) = cx.bridge.plugin_state(lane, slot).filter(|b| !b.is_empty()) {
                next.insert("state", Value::from(base64(&b)));
            }
            cx.state.params.remove(&(lane, slot));
            cx.apply(set_plugin(
                lane,
                slot,
                Value::Obj(next),
                if in_app { "Sandbox plug-in" } else { "Run plug-in in the app" },
            ));
        }
        if widgets::button(ui, &format!("Remove {name}"), "×", true).clicked() {
            cx.state.params.remove(&(lane, slot));
            cx.state.windows.remove(&(lane, slot));
            if cx.state.open_params == Some((lane, slot)) {
                cx.state.open_params = None;
            }
            cx.apply(set_plugin(lane, slot, Value::Null, "Remove plug-in"));
        }
    });
    if cx.state.picking == Some((lane, slot)) {
        picker(ui, cx, slot);
    }
}

/// The plug-ins that fit `slot`, to pick one.
fn picker(ui: &mut Ui, cx: &mut Cx<'_>, slot: i32) {
    let lane = cx.lane;
    if cx.state.installed.is_none() {
        cx.state.installed = Some(cx.bridge.plugin_list());
    }
    let fits: Vec<_> = cx
        .state
        .installed
        .iter()
        .flatten()
        .filter(|p| p.error.is_none() && p.instrument == (slot == -1))
        .cloned()
        .collect();
    ui.indent(Id::unique(("picker", lane, slot)), |ui| {
        if fits.is_empty() {
            ui.label(
                egui::RichText::new(if slot == -1 {
                    "No VST3 instruments installed."
                } else {
                    "No VST3 effects installed."
                })
                .font(t::small())
                .color(t::MUTED),
            );
        }
        for p in fits {
            if widgets::button(ui, &format!("Choose {}", p.name), &p.name, true)
                .on_hover_text(format!("{} · {}\n{}", p.vendor, p.categories, p.path))
                .clicked()
            {
                cx.state.picking = None;
                cx.state.open_params = Some((lane, slot));
                cx.state.params.remove(&(lane, slot));
                cx.apply(set_plugin(
                    lane,
                    slot,
                    obj(vec![
                        ("path", s(&p.path)),
                        ("cid", s(&p.cid)),
                        ("name", s(&p.name)),
                        ("instrument", Value::Bool(p.instrument)),
                    ]),
                    "Add plug-in",
                ));
            }
        }
    });
}

/// A plug-in's parameters as knobs (the first 16), read once from the engine.
fn param_knobs(ui: &mut Ui, cx: &mut Cx<'_>, slot: i32) {
    let lane = cx.lane;
    if !cx.state.params.contains_key(&(lane, slot)) {
        let list = cx.bridge.plugin_params(lane, slot);
        if list.is_empty() && cx.bridge.plugin_status(lane, slot).is_none() {
            ui.label(
                egui::RichText::new("Plug-ins play in the desktop app.")
                    .font(t::small())
                    .color(t::MUTED),
            );
            return;
        }
        cx.state.params.insert((lane, slot), list);
    }
    let params = cx
        .state
        .params
        .get(&(lane, slot))
        .cloned()
        .unwrap_or_default();
    if params.is_empty() {
        ui.label(
            egui::RichText::new("This plug-in shows no parameters.")
                .font(t::small())
                .color(t::MUTED),
        );
        return;
    }
    // The owner's saved automation (plug:<slot>:<id> envelopes), for the knobs to show.
    let saved = ripple_song::lite::saved_tracks(cx.song.room())
        .get(&lane)
        .and_then(|t| t.get("automation"))
        .cloned();
    let playhead = cx.state.auto_playhead;
    ui.horizontal_wrapped(|ui| {
        for (i, q) in params.iter().take(16).enumerate() {
            let key = crate::automation::env::plug_key(slot, q.id);
            let points =
                crate::automation::env::points_from(saved.as_ref().and_then(|a| a.get(&key)));
            let overridden = cx.state.auto_overrides.contains(&(lane, key.clone()));
            let written = cx.state.auto_written.get(&(lane, key.clone())).copied();
            // As shown: a pass's value, else the envelope's where the song plays, else as set.
            let shown = match written {
                Some(v) => v,
                None if !points.is_empty() && !overridden => {
                    crate::automation::env::value_at(&points, playhead).unwrap_or(q.value)
                }
                None => q.value,
            };
            let label: String = q.name.chars().take(12).collect();
            let mut k = KnobSpec::new(&label, q.name.clone(), shown, (0.0, 1.0));
            k.reset = q.default;
            k.automated = !points.is_empty();
            k.overridden = overridden;
            k.text = if q.text.is_empty() || (shown - q.value).abs() > 1e-9 {
                format!("{}%", (shown * 100.0).round())
            } else {
                q.text.clone()
            };
            let (resp, turn) =
                widgets::knob_cell(ui, Id::unique(("plug-param", lane, slot, q.id)), &k);
            crate::midimap::mark_resp(ui, &resp, || format!("track:{lane}:{key}"));
            // Right-click: Show automation (the page's plugAuto).
            if resp.secondary_clicked() {
                cx.push(Act::PlugShowAuto {
                    lane,
                    slot,
                    id: q.id,
                    name: q.name.clone(),
                    value: q.value,
                });
            }
            let (v, done) = match turn {
                Turn::None => continue,
                Turn::Moved(v) => (v, false),
                Turn::Done(v) => (v, true),
            };
            let v = if q.steps > 0 {
                (v * q.steps as f64).round() / q.steps as f64
            } else {
                v
            };
            cx.push(Act::PlugTurn {
                lane,
                slot,
                id: q.id,
                name: q.name.clone(),
                value: v,
                shown,
                done,
            });
            if let Some(list) = cx.state.params.get_mut(&(lane, slot)) {
                list[i].value = v;
                list[i].text.clear();
            }
        }
    });
}

/// The name a plug-in entry's card shows: its plug-in's (or "Plug-in N" while the slot is
/// empty).
pub fn entry_title(plugins: &[Value], d: &Value) -> String {
    let slot = num(d, "slot", 0.0) as i32;
    plugin_in(plugins, slot)
        .map(|p| text(p, "name").to_string())
        .unwrap_or_else(|| format!("Plug-in {}", slot + 1))
}

/// A plug-in's entry in the chain (`{ kind: "plugin", slot }`), under the panel's head: how it
/// runs, Edit, its parameters.
pub fn entry_body(ui: &mut Ui, cx: &mut Cx<'_>, d: &Value) {
    let slot = num(d, "slot", 0.0) as i32;
    let lane = cx.lane;
    let p = plugin_in(cx.plugins, slot).cloned();
    let title = p
        .as_ref()
        .map(|p| text(p, "name").to_string())
        .unwrap_or_else(|| format!("Plug-in {}", slot + 1));
    ui.vertical(|ui| {
        if p.is_none() {
            ui.label(
                egui::RichText::new("Empty slot")
                    .font(t::small())
                    .color(t::MUTED),
            );
            return;
        }
        if let Some(st) = cx.bridge.plugin_status(lane, slot) {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(status_text(&st))
                        .font(t::small())
                        .color(t::MUTED),
                );
                if st.editor
                    && widgets::button(ui, &format!("Edit {title}"), "Edit", true).clicked()
                {
                    cx.push(Act::OpenEditor { lane, slot });
                }
            });
        }
        param_knobs(ui, cx, slot);
    });
}

/// Opens the plug-in's own window in the app's (`parent`; none: the bridge says why).
pub fn open_editor(
    bridge: &mut dyn Bridge,
    state: &mut DeviceUi,
    lane: usize,
    slot: i32,
) -> Result<String, String> {
    let parent = state.parent.unwrap_or(WindowParent(0));
    // SAFETY: `parent` is the app's own window, handed in by the App on the UI thread that
    // owns it (or 0: no window, which the bridges refuse without touching it).
    let w = unsafe { bridge.open_plugin_window(lane, slot, parent) }?;
    let name = w.name.clone();
    if w.handle.is_some() {
        state.windows.insert((lane, slot), w);
    }
    Ok(name)
}

/// The commands that put every running plug-in's settings into the song before it is saved
/// (`setPluginState`, applied quietly: not an undo step).
pub fn keep_states(song: &Song, bridge: &mut dyn Bridge) -> Vec<Value> {
    let mut out = Vec::new();
    let tracks = list(song.room(), "tracks");
    for t in tracks {
        let lane = num(t, "lane", -1.0);
        if lane < 0.0 || model::flag(t, "frozen") {
            continue;
        }
        for p in list(t, "plugins") {
            let slot = num(p, "slot", f64::NAN);
            if !slot.is_finite() {
                continue;
            }
            let st = bridge.plugin_status(lane as usize, slot as i32);
            if st.as_ref().is_none_or(|s| s.error.is_some() || s.crashed) {
                continue;
            }
            if let Some(b) = bridge
                .plugin_state(lane as usize, slot as i32)
                .filter(|b| !b.is_empty())
            {
                out.push(command(
                    "setPluginState",
                    "Keep plug-in settings",
                    vec![
                        ("lane", n(lane)),
                        ("slot", n(slot)),
                        ("state", s(&base64(&b))),
                    ],
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_standard_alphabet_with_padding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe]), "//4=");
    }

    #[test]
    fn a_status_says_where_it_runs_and_its_latency() {
        let st = PluginStatus {
            name: "Verb".into(),
            sandboxed: true,
            latency: 128,
            ..Default::default()
        };
        assert_eq!(status_text(&st), "Sandboxed · 2.7 ms latency");
        let st = PluginStatus {
            error: Some("no such file".into()),
            ..Default::default()
        };
        assert_eq!(status_text(&st), "Didn't load: no such file");
    }
}
