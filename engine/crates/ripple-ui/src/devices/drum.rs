//! The Drum Rack (racks-ui.js drumRack): the macros, 16 pads at a time (Live's layout: the
//! lowest bottom left, banks of 16 up and down the 128 notes), the selected pad's chain (its
//! name, Mute, Solo, volume, pan, choke group, sends to the rack's returns, its devices) and
//! the rack's return chains.
//!
//! A pad pressed plays its note (heard, not recorded) and shows its chain. An audio file
//! dropped on a pad loads it there (a Drum Sampler: `setFile` and `setDrumPad`, one undo
//! step); a pad's right-click menu gives an empty pad a Drum Sampler or a Drum Synth, or takes
//! a pad's chain away.

use egui::{
    pos2, vec2, Align2, CornerRadius, Id, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
};
use ripple_song::Value;

use super::model::{self, command, id, list, n, num, obj, s, text, FIRST_PAD, PADS};
use super::widgets::{self, KnobSpec, Menu, MenuItem};
use super::{macros, rack, Act, Cx};
use crate::knob::{db_text, from_db, to_db, Turn};
use crate::tokens as t;

fn pad_cmd(lane: usize, rack: &str, note: u8, label: &str, changes: Vec<(&str, Value)>) -> Value {
    command(
        "setDrumPad",
        label,
        vec![
            ("lane", n(lane as f64)),
            ("rack", s(rack)),
            ("note", n(note as f64)),
            ("changes", obj(changes)),
        ],
    )
}

/// The commands that keep `bytes` (a WAV file) with the song as media `media` and load it on
/// pad `note`: one undo step.
pub fn load_sample(
    lane: usize,
    rack: &str,
    note: u8,
    media: &str,
    name: &str,
    bytes: &[u8],
) -> Value {
    let file = command(
        "setFile",
        "Load pad",
        vec![
            ("media", s(media)),
            (
                "file",
                obj(vec![
                    ("mime", s("audio/wav")),
                    ("data", s(&super::plugin::base64(bytes))),
                ]),
            ),
        ],
    );
    let pad = pad_cmd(
        lane,
        rack,
        note,
        "Load pad",
        vec![
            ("media", s(media)),
            ("name", s(name)),
            ("start", n(0.0)),
            ("end", n(1.0)),
        ],
    );
    command(
        "batch",
        "Load pad",
        vec![("cmds", Value::Arr(vec![file, pad]))],
    )
}

/// Whether `bytes` is a WAV file (RIFF … WAVE): what a pad takes.
pub fn is_wav(bytes: &[u8]) -> bool {
    bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

/// A new media id for a file the song keeps (as the page's `newId('m')`).
fn media_id(seed: f64) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let k = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("m{:x}{k:x}", (seed * 1000.0) as u64)
}

/// A Drum Rack's card.
pub fn card(ui: &mut Ui, cx: &mut Cx<'_>, r: &Value) {
    let rack = id(r).to_string();
    let key = (cx.lane, rack.clone());
    let first = cx.state.bank.get(&key).copied().unwrap_or(FIRST_PAD);
    let sel = cx.state.pad.get(&key).copied().unwrap_or(first);
    let on = r.get("on") != Some(&Value::Bool(false));
    let name = match text(r, "name") {
        "" => "Drum Rack".to_string(),
        x => x.to_string(),
    };
    let (toggled, _) = widgets::card(
        ui,
        Id::unique(("drum", cx.lane, &rack)),
        &name,
        Some(on),
        |ui| {
            ui.horizontal_top(|ui| {
                macros::panel(ui, cx, r);
                ui.separator();
                ui.vertical(|ui| {
                    pads(ui, cx, r, &rack, first, sel);
                    ui.horizontal(|ui| {
                        if widgets::button(ui, "Pads above", "Up", first < 112).clicked() {
                            cx.state.bank.insert(key.clone(), (first + 16).min(112));
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "{}–{}",
                                model::note_name(first),
                                model::note_name(first.saturating_add(15).min(127))
                            ))
                            .font(t::small())
                            .color(t::MUTED),
                        );
                        if widgets::button(ui, "Pads below", "Down", first > 0).clicked() {
                            cx.state.bank.insert(key.clone(), first.saturating_sub(16));
                        }
                    });
                });
                ui.separator();
                pad_chain(ui, cx, r, &rack, sel);
                returns(ui, cx, r, &rack);
            });
        },
    );
    if toggled {
        cx.apply(rack::set_device(
            cx.lane,
            &rack,
            "Rack on/off",
            vec![("on", Value::Bool(!on))],
        ));
    }
    macros::menu_ui(ui.ctx(), cx, &rack);
    pad_menu_ui(ui.ctx(), cx, &rack);
}

/// The 4 × 4 pads from `first`.
fn pads(ui: &mut Ui, cx: &mut Cx<'_>, r: &Value, rack: &str, first: u8, sel: u8) {
    let chains = list(r, "chains");
    let size = 46.0;
    let (area, _) =
        ui.allocate_exact_size(vec2(size * 4.0 + 6.0, size * 4.0 + 6.0), Sense::hover());
    let key = (cx.lane, rack.to_string());
    let dropped = ui.input(|i| i.raw.dropped_files.clone());
    let pointer = ui.input(|i| i.pointer.hover_pos());
    for row in 0..4u8 {
        for col in 0..4u8 {
            let note = first as u32 + row as u32 * 4 + col as u32;
            if note > 127 {
                continue;
            }
            let note = note as u8;
            let rect = Rect::from_min_size(
                pos2(
                    area.min.x + col as f32 * (size + 2.0),
                    area.max.y - (row as f32 + 1.0) * (size + 2.0),
                ),
                vec2(size, size),
            );
            let c = chains.iter().find(|c| num(c, "note", -1.0) == note as f64);
            let label = c.map_or(String::new(), |c| text(c, "name").to_string());
            let name = format!("Pad {}", model::note_name(note));
            let resp = ui.interact(
                rect,
                Id::unique(("pad", cx.lane, rack, note)),
                Sense::click(),
            );
            resp.widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::Button, true, &name);
                i.selected = Some(note == sel);
                i.current_text_value = Some(if label.is_empty() {
                    "Empty".into()
                } else {
                    label.clone()
                });
                i
            });
            resp.ctx
                .accesskit_node_builder(resp.id, |b| b.set_selected(note == sel));
            // Pressed: heard and shown; let go: the note ends.
            let held = resp.is_pointer_button_down_on();
            if held && cx.state.sounding != Some((cx.lane, note)) {
                cx.state.pad.insert(key.clone(), note);
                cx.state.sounding = Some((cx.lane, note));
                cx.push(Act::Note {
                    lane: cx.lane,
                    pitch: note,
                    velocity: 0.8,
                });
            } else if !held && cx.state.sounding == Some((cx.lane, note)) {
                cx.state.sounding = None;
                cx.push(Act::Note {
                    lane: cx.lane,
                    pitch: note,
                    velocity: 0.0,
                });
            } else if resp.clicked() {
                // Pressed and let go within a frame.
                cx.push(Act::Note {
                    lane: cx.lane,
                    pitch: note,
                    velocity: 0.8,
                });
                cx.push(Act::Note {
                    lane: cx.lane,
                    pitch: note,
                    velocity: 0.0,
                });
            }
            if resp.clicked() {
                cx.state.pad.insert(key.clone(), note);
            }
            if resp.secondary_clicked() {
                let mut items = vec![
                    MenuItem {
                        id: "sampler".into(),
                        label: "Drum Sampler".into(),
                        on: None,
                    },
                    MenuItem {
                        id: "synth".into(),
                        label: "Drum Synth".into(),
                        on: None,
                    },
                ];
                if c.is_some() {
                    items.push(MenuItem {
                        id: "clear".into(),
                        label: "Clear pad".into(),
                        on: None,
                    });
                }
                #[cfg(windows)]
                items.push(MenuItem {
                    id: "load".into(),
                    label: "Load sample…".into(),
                    on: None,
                });
                cx.state.pad.insert(key.clone(), note);
                cx.state.menu = Some(Menu {
                    what: format!("pad\u{1f}{rack}\u{1f}{note}"),
                    items,
                    pos: resp.interact_pointer_pos().unwrap_or(rect.center()),
                    fresh: true,
                });
            }
            // An audio file dropped here.
            if pointer.is_some_and(|p| rect.contains(p)) {
                for f in &dropped {
                    if let Some(bytes) = file_bytes(f) {
                        load_bytes(
                            cx,
                            rack,
                            note,
                            "Sample",
                            Some(f.path()),
                            &bytes,
                            ui.input(|i| i.time),
                        );
                    }
                }
            }
            if ui.is_rect_visible(rect) {
                let p = ui.painter();
                let fill = if note == sel {
                    t::SELECTED
                } else if c.is_some() {
                    t::PANEL_2
                } else {
                    t::SUNKEN
                };
                let stroke = if note == sel {
                    t::ACCENT
                } else if resp.hovered() {
                    t::LINE_HOVER
                } else {
                    t::LINE
                };
                p.rect(
                    rect,
                    CornerRadius::same(t::RADIUS_CHIP),
                    fill,
                    Stroke::new(1.0, stroke),
                    StrokeKind::Inside,
                );
                let muted = c.is_some_and(|c| model::flag(c, "mute"));
                p.with_clip_rect(rect.shrink(2.0)).text(
                    pos2(rect.min.x + 4.0, rect.min.y + 9.0),
                    Align2::LEFT_CENTER,
                    &label,
                    t::small(),
                    if muted { t::QUIET } else { t::TEXT },
                );
                p.text(
                    pos2(rect.min.x + 4.0, rect.max.y - 8.0),
                    Align2::LEFT_CENTER,
                    model::note_name(note),
                    t::small(),
                    t::QUIET,
                );
            }
        }
    }
}

/// A dropped file's bytes, read from its path (the desktop; the browser reads them later).
fn file_bytes(f: &egui::DroppedFileHandle) -> Option<Vec<u8>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        f.bytes().ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = f;
        None
    }
}

/// Loads `bytes` on pad `note` if it is a WAV file; else says so.
fn load_bytes(
    cx: &mut Cx<'_>,
    rack: &str,
    note: u8,
    name: &str,
    path: Option<&std::path::Path>,
    bytes: &[u8],
    time: f64,
) {
    let name = path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .to_string();
    if !is_wav(bytes) {
        cx.push(Act::Do(crate::arrange::Action::Status(format!(
            "{name} isn't a WAV file: a pad takes WAV"
        ))));
        return;
    }
    cx.state.pad.insert((cx.lane, rack.to_string()), note);
    cx.apply(load_sample(
        cx.lane,
        rack,
        note,
        &media_id(time),
        &name,
        bytes,
    ));
}

fn pad_menu_ui(ctx: &egui::Context, cx: &mut Cx<'_>, rack: &str) {
    let Some(menu) = cx.state.menu.as_mut() else {
        return;
    };
    let mut parts = menu.what.split('\u{1f}');
    if parts.next() != Some("pad") || parts.next() != Some(rack) {
        return;
    }
    let Some(note) = parts.next().and_then(|x| x.parse::<u8>().ok()) else {
        return;
    };
    let mut close = false;
    let picked = widgets::show_menu(ctx, menu, &mut close);
    if close {
        cx.state.menu = None;
    }
    let Some(r) = model::find(cx.devices, rack) else {
        return;
    };
    let ci = list(r, "chains")
        .iter()
        .position(|c| num(c, "note", -1.0) == note as f64);
    let lane = cx.lane;
    match picked.as_deref() {
        Some("sampler") => cx.apply(match ci {
            None => pad_cmd(lane, rack, note, "Add pad", vec![]),
            Some(ci) => instrument_in(lane, rack, ci, "drumSampler"),
        }),
        Some("synth") => cx.apply(match ci {
            // A new pad's chain (a Drum Sampler), then its instrument a Drum Synth: one step.
            None => {
                let n_after = list(r, "chains")
                    .iter()
                    .filter(|c| num(c, "note", -1.0) < note as f64)
                    .count();
                command(
                    "batch",
                    "Add pad",
                    vec![(
                        "cmds",
                        Value::Arr(vec![
                            pad_cmd(lane, rack, note, "Add pad", vec![]),
                            instrument_in(lane, rack, n_after, "drumSynth"),
                        ]),
                    )],
                )
            }
            Some(ci) => instrument_in(lane, rack, ci, "drumSynth"),
        }),
        Some("clear") => {
            if let Some(ci) = ci {
                cx.apply(command(
                    "removeRackChain",
                    "Remove pad",
                    vec![
                        ("lane", n(lane as f64)),
                        ("rack", s(rack)),
                        ("index", n(ci as f64)),
                    ],
                ));
            }
        }
        #[cfg(windows)]
        Some("load") => {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("WAV", &["wav"])
                .pick_file()
            {
                if let Ok(bytes) = std::fs::read(&p) {
                    let name = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Sample")
                        .to_string();
                    load_bytes(cx, rack, note, &name, Some(&p), &bytes, 0.0);
                }
            }
        }
        _ => {}
    }
}

/// Chain `ci`'s instrument replaced by a new `kind`.
fn instrument_in(lane: usize, rack: &str, ci: usize, kind: &str) -> Value {
    command(
        "insertDevice",
        "Pad instrument",
        vec![
            ("lane", n(lane as f64)),
            ("kind", s(kind)),
            (
                "into",
                obj(vec![("rack", s(rack)), ("chain", n(ci as f64))]),
            ),
        ],
    )
}

fn set_chain(
    lane: usize,
    rack: &str,
    ci: usize,
    label: &str,
    changes: Vec<(&str, Value)>,
) -> Value {
    command(
        "setRackChain",
        label,
        vec![
            ("lane", n(lane as f64)),
            ("rack", s(rack)),
            ("index", n(ci as f64)),
            ("changes", obj(changes)),
        ],
    )
}

/// The selected pad's chain.
fn pad_chain(ui: &mut Ui, cx: &mut Cx<'_>, r: &Value, rack: &str, note: u8) {
    let chains = list(r, "chains");
    let Some(ci) = chains
        .iter()
        .position(|c| num(c, "note", -1.0) == note as f64)
    else {
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(format!(
                    "{} is empty: drop a sample on it, or",
                    model::note_name(note)
                ))
                .font(t::small())
                .color(t::MUTED),
            );
            if widgets::button(ui, "Add pad chain", "+ Pad chain", true)
                .on_hover_text("Give this pad a chain with a Drum Sampler")
                .clicked()
            {
                cx.apply(pad_cmd(cx.lane, rack, note, "Add pad", vec![]));
            }
        });
        return;
    };
    let c = &chains[ci];
    let who = format!("{} {}", model::note_name(note), text(c, "name"));
    let lane = cx.lane;
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(&who)
                    .font(t::body())
                    .strong()
                    .color(t::TEXT),
            );
            let mute = model::flag(c, "mute");
            let solo = model::flag(c, "solo");
            if widgets::toggle(ui, "Pad on", "M", !mute, t::MUTE)
                .on_hover_text(if mute {
                    "This pad is muted"
                } else {
                    "Mute this pad"
                })
                .clicked()
            {
                cx.apply(set_chain(
                    lane,
                    rack,
                    ci,
                    "Pad mute",
                    vec![("mute", Value::Bool(!mute))],
                ));
            }
            if widgets::toggle(ui, "Pad solo", "S", solo, t::SOLO).clicked() {
                cx.apply(set_chain(
                    lane,
                    rack,
                    ci,
                    "Pad solo",
                    vec![("solo", Value::Bool(!solo))],
                ));
            }
            let rk = rack.to_string();
            rack::vol_pan(ui, cx, rack, "chains", ci, c, "Pad", &|label, k, v| {
                set_chain(lane, &rk, ci, label, vec![(k, n(v))])
            });
            // The choke group: a pad cuts the others of its group (Live's).
            let choke = num(c, "choke", 0.0);
            let mut k = KnobSpec::new("Choke", "Choke group".into(), choke, (0.0, 16.0));
            k.text = if choke.round() > 0.0 {
                format!("Group {}", choke.round())
            } else {
                "None".into()
            };
            let (_, turn) = widgets::knob_cell(ui, Id::unique(("choke", lane, rack, ci)), &k);
            if let Turn::Done(v) = turn {
                cx.apply(set_chain(
                    lane,
                    rack,
                    ci,
                    "Choke group",
                    vec![("choke", n(v.round()))],
                ));
            }
            // Sends to the rack's returns.
            let sends: Vec<f64> = list(c, "sends")
                .iter()
                .map(|v| v.as_f64().unwrap_or(0.0))
                .collect();
            for (ri, ret) in list(r, "returns").iter().enumerate() {
                let v = sends.get(ri).copied().unwrap_or(0.0);
                let db = if v > 0.0 { to_db(v) } else { -70.0 };
                let label = format!("Send {}", text(ret, "name"));
                let mut k = KnobSpec::new(
                    &label,
                    format!("Send to {}", text(ret, "name")),
                    db,
                    (-70.0, 0.0),
                );
                k.reset = -70.0;
                k.text = db_text(db);
                let (_, turn) =
                    widgets::knob_cell(ui, Id::unique(("send", lane, rack, ci, ri)), &k);
                let target = rack::chain_target(lane, rack, "chains", ci, &format!("sends.{ri}"));
                let with = |x: f64| {
                    Value::Arr(
                        (0..sends.len().max(ri + 1))
                            .map(|j| {
                                n(if j == ri {
                                    x
                                } else {
                                    sends.get(j).copied().unwrap_or(0.0)
                                })
                            })
                            .collect(),
                    )
                };
                match turn {
                    Turn::None => {}
                    Turn::Moved(v) => cx.push(Act::live(target, from_db(v))),
                    Turn::Done(v) => {
                        cx.apply(set_chain(
                            lane,
                            rack,
                            ci,
                            "Pad send",
                            vec![("sends", with(from_db(v)))],
                        ));
                        cx.push(Act::end_live(target));
                    }
                }
            }
            if widgets::button(ui, &format!("Remove {who}"), "×", true).clicked() {
                cx.apply(command(
                    "removeRackChain",
                    "Remove pad",
                    vec![
                        ("lane", n(lane as f64)),
                        ("rack", s(rack)),
                        ("index", n(ci as f64)),
                    ],
                ));
            }
        });
        rack::chain_devices(ui, cx, list(c, "devices"));
    });
}

/// The rack's return chains: volume, pan, mute, their devices; "+ Return".
fn returns(ui: &mut Ui, cx: &mut Cx<'_>, r: &Value, rack: &str) {
    let rets = list(r, "returns");
    let lane = cx.lane;
    ui.vertical(|ui| {
        for (ri, ret) in rets.iter().enumerate() {
            let who = text(ret, "name").to_string();
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&who).font(t::small()).color(t::TEXT));
                let rk = rack.to_string();
                let set = move |label: &str, k: &str, v: f64| {
                    command(
                        "setDrumReturn",
                        label,
                        vec![
                            ("lane", n(lane as f64)),
                            ("rack", s(&rk)),
                            ("index", n(ri as f64)),
                            ("changes", obj(vec![(k, n(v))])),
                        ],
                    )
                };
                rack::vol_pan(ui, cx, rack, "returns", ri, ret, &who, &set);
                let mute = model::flag(ret, "mute");
                if widgets::toggle(ui, &format!("{who} on"), "M", !mute, t::MUTE).clicked() {
                    cx.apply(command(
                        "setDrumReturn",
                        "Return mute",
                        vec![
                            ("lane", n(lane as f64)),
                            ("rack", s(rack)),
                            ("index", n(ri as f64)),
                            ("changes", obj(vec![("mute", Value::Bool(!mute))])),
                        ],
                    ));
                }
                if widgets::button(ui, &format!("Remove {who}"), "×", true).clicked() {
                    cx.apply(command(
                        "removeDrumReturn",
                        "Remove return",
                        vec![
                            ("lane", n(lane as f64)),
                            ("rack", s(rack)),
                            ("index", n(ri as f64)),
                        ],
                    ));
                }
            });
            rack::chain_devices(ui, cx, list(ret, "devices"));
        }
        if rets.len() < 6
            && widgets::button(ui, "Add return", "+ Return", true)
                .on_hover_text("Add a return chain the pads can send to (up to 6)")
                .clicked()
        {
            cx.apply(command(
                "addDrumReturn",
                "Add return",
                vec![("lane", n(lane as f64)), ("rack", s(rack))],
            ));
        }
    });
    let _ = PADS;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wav_files_load_on_a_pad() {
        assert!(is_wav(b"RIFF\0\0\0\0WAVEfmt "));
        assert!(!is_wav(b"ID3\x03\0\0\0\0\0\0\0\0\0"));
    }
}
