//! The clip view's controls column: the clip's warp, pitch, gain, fades, Reverse, warp markers,
//! envelopes and what its recording is (devices.js clipDevice, clipenv.js's bar). Each knob
//! commits when let go, as the page's card does: one command, one undo step.

use egui::{vec2, Id, RichText, Ui};
use ripple_song::Value;

use super::jobs::Kind;
use super::model::{self, ClipInfo};
use super::{clip_cmd, env_cmd, set_warp, ClipView};
use crate::arrange::menus::{Item, Menu, MenuKind};
use crate::arrange::Action;
use crate::knob::{db_text, from_db, to_db};
use crate::mirror::Mirror;
use crate::tokens as t;
use crate::widgets::{self, KnobSpec, Turn};

fn id(name: &str) -> Id {
    Id::unique(("clip-view", name))
}

/// A knob laid out in a row; `Some(v)` when let go at `v`.
fn knob(ui: &mut Ui, k: KnobSpec<'_>) -> Option<f64> {
    let key = id(&k.name);
    match widgets::knob_cell(ui, key, &k).1 {
        Turn::Done(v) => Some(v),
        _ => None,
    }
}

fn spec<'a>(
    label: &'a str,
    name: &str,
    value: f64,
    range: (f64, f64),
    reset: f64,
    fmt: &'a dyn Fn(f64) -> String,
) -> KnobSpec<'a> {
    let mut k = KnobSpec::new(label, name.to_string(), value, range);
    k.reset = reset;
    k.text = fmt(value);
    k.fmt = Some(fmt);
    k
}

/// Draws the column and pushes what it asked into `out`.
pub fn show(ui: &mut Ui, cv: &mut ClipView, c: &ClipInfo, mirror: &Mirror, out: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
    // ---- The clip: its name, close ----
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&c.name)
                .font(t::body())
                .strong()
                .color(t::TEXT),
        );
        if c.reversed {
            ui.label(RichText::new("Reversed").font(t::small()).color(t::MUTED));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::button(ui, "Close the clip view", "×", true)
                .on_hover_text("Back to the devices (Esc)")
                .clicked()
            {
                cv.close();
            }
        });
    });
    // ---- Warp: on, mode, tempo ----
    ui.horizontal(|ui| {
        let w = widgets::toggle(ui, "Warp", "Warp", c.warp_on, t::ACCENT)
            .on_hover_text("Warp: the clip follows the song's tempo (Ctrl+Alt+W)");
        if w.clicked() {
            out.push(set_warp(
                c,
                if c.warp_on { "Warp off" } else { "Warp on" },
                vec![("on", Value::Bool(!c.warp_on))],
            ));
        }
        let (rect, _) = ui.allocate_exact_size(vec2(104.0, 18.0), egui::Sense::hover());
        let chip = widgets::menu_chip(
            ui,
            rect,
            id("mode"),
            "Warp mode",
            model::mode_name(&c.mode),
            true,
        )
        .on_hover_text(
            "Warp mode: Beats (drums, loops), Tones (one voice), Complex (whole mixes), \
             Re-Pitch (like a tape), Complex Pro (keeps voices' formants when transposed), \
             Texture (grains: pads, noise, textures)",
        );
        if chip.clicked() {
            cv.menu = Some(Menu {
                kind: MenuKind::Named("Warp mode menu"),
                items: model::MODES
                    .iter()
                    .map(|&(k, n)| Item::toggle(k, n, k == c.mode))
                    .collect(),
                pos: rect.left_bottom(),
                fresh: true,
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        if widgets::button(ui, "Detect tempo", "Detect", true)
            .on_hover_text("Find the clip's tempo from its beat and warp it")
            .clicked()
        {
            out.push(cv.start(Kind::Detect, c, mirror));
        }
        if widgets::button(ui, "Song tempo", "Song tempo", true)
            .on_hover_text("Set the song's tempo to this clip's")
            .clicked()
        {
            out.push(Action::Apply(crate::arrange::edit::batch(
                "Tempo from clip",
                vec![
                    crate::arrange::obj(&[
                        ("cmd", "setWarp".into()),
                        ("id", c.id_value.clone()),
                        ("changes", crate::arrange::obj(&[("on", Value::Bool(true))])),
                    ]),
                    crate::arrange::obj(&[
                        ("cmd", "setTempo".into()),
                        (
                            "changes",
                            crate::arrange::obj(&[("bpm", Value::Num(c.bpm))]),
                        ),
                    ]),
                ],
            )));
        }
    });
    // ---- Knobs: tempo, the mode's own, Transpose and Detune ----
    let bpm_fmt = |v: f64| format!("{v:.2} bpm");
    let pct = |v: f64| format!("{}%", v.round());
    let whole = |v: f64| format!("{}", v.round());
    let grain_fmt = |v: f64| format!("{} ms", model::grain_ms(v));
    let st = |v: f64| model::st_text(v);
    let ct = |v: f64| model::ct_text(v);
    let (semis, cents) = model::split_transpose(c.transpose);
    ui.horizontal(|ui| {
        if let Some(v) = knob(
            ui,
            spec(
                "Seg. BPM",
                "Clip tempo",
                c.bpm,
                (20.0, 999.0),
                c.song_bpm,
                &bpm_fmt,
            ),
        ) {
            out.push(set_warp(
                c,
                "Clip tempo",
                vec![("bpm", Value::Num((v * 100.0).round() / 100.0))],
            ));
        }
        match c.mode.as_str() {
            "beats" => {
                if let Some(v) = knob(
                    ui,
                    spec(
                        "Envelope",
                        "Transient envelope",
                        c.envelope,
                        (0.0, 100.0),
                        100.0,
                        &whole,
                    ),
                ) {
                    out.push(set_warp(
                        c,
                        "Transient envelope",
                        vec![("envelope", Value::Num(v.round()))],
                    ));
                }
            }
            "texture" => {
                if let Some(v) = knob(
                    ui,
                    spec(
                        "Grain",
                        "Grain size",
                        c.grain,
                        (0.0, 100.0),
                        40.0,
                        &grain_fmt,
                    ),
                ) {
                    out.push(set_warp(
                        c,
                        "Grain size",
                        vec![("grain", Value::Num(v.round()))],
                    ));
                }
                if let Some(v) = knob(ui, spec("Flux", "Flux", c.flux, (0.0, 100.0), 0.0, &pct)) {
                    out.push(set_warp(c, "Flux", vec![("flux", Value::Num(v.round()))]));
                }
            }
            _ => {}
        }
        if c.transposable() {
            if let Some(v) = knob(
                ui,
                spec(
                    "Transpose",
                    "Clip transpose",
                    semis,
                    (-48.0, 48.0),
                    0.0,
                    &st,
                ),
            ) {
                out.push(set_warp(
                    c,
                    "Clip transpose",
                    vec![("transpose", Value::Num(model::join_transpose(v, cents)))],
                ));
            }
            let mut k = spec("Detune", "Clip detune", cents, (-50.0, 50.0), 0.0, &ct);
            k.centred = true;
            if let Some(v) = knob(ui, k) {
                out.push(set_warp(
                    c,
                    "Clip detune",
                    vec![("transpose", Value::Num(model::join_transpose(semis, v)))],
                ));
            }
        }
        if c.mode == "complexpro" {
            if let Some(v) = knob(
                ui,
                spec(
                    "Formants",
                    "Formants",
                    c.formants,
                    (0.0, 100.0),
                    100.0,
                    &pct,
                ),
            ) {
                out.push(set_warp(
                    c,
                    "Formants",
                    vec![("formants", Value::Num(v.round()))],
                ));
            }
        }
    });
    // ---- Gain, fades, Reverse ----
    let db = |v: f64| db_text(v);
    let ms = |v: f64| model::ms_text(v);
    let fade_max = c.len.clamp(0.01, 60.0);
    ui.horizontal(|ui| {
        if let Some(v) = knob(
            ui,
            spec("Gain", "Clip gain", to_db(c.gain), (-70.0, 12.0), 0.0, &db),
        ) {
            let g = (from_db(v).clamp(0.0, 4.0) * 10000.0).round() / 10000.0;
            out.push(clip_cmd(
                c,
                "updateItem",
                "Clip gain",
                vec![("changes", crate::arrange::obj(&[("gain", Value::Num(g))]))],
            ));
        }
        let fade = |fi: f64, fo: f64| {
            clip_cmd(
                c,
                "fadeClip",
                "Fade",
                vec![
                    ("fadeIn", Value::Num((fi * 1000.0).round() / 1000.0)),
                    ("fadeOut", Value::Num((fo * 1000.0).round() / 1000.0)),
                ],
            )
        };
        if let Some(v) = knob(
            ui,
            spec("Fade in", "Fade in", c.fade_in, (0.0, fade_max), 0.0, &ms),
        ) {
            out.push(fade(v.min(c.len - c.fade_out).max(0.0), c.fade_out));
        }
        if let Some(v) = knob(
            ui,
            spec("Fade out", "Fade out", c.fade_out, (0.0, fade_max), 0.0, &ms),
        ) {
            out.push(fade(c.fade_in, v.min(c.len - c.fade_in).max(0.0)));
        }
        ui.vertical(|ui| {
            ui.add_space(6.0);
            let busy = cv.jobs.iter().any(|j| j.clip == c.id && j.kind != Kind::Hits);
            if widgets::button(ui, "Reverse", "Reverse", !busy)
                .on_hover_text("Play the recording backwards: a reversed copy kept with the song (Ctrl+Alt+R)")
                .clicked()
            {
                out.push(cv.start(Kind::Reverse, c, mirror));
            }
            let n = c.markers.len();
            let text = if n > 0 {
                format!("Clear {n} marker{}", if n > 1 { "s" } else { "" })
            } else {
                "No markers".to_string()
            };
            if widgets::button(ui, "Clear warp markers", &text, n > 0)
                .on_hover_text("Warp markers: double-click the waveform to add one, drag one to stretch, Delete to remove; Alt+I adds one at the playhead")
                .clicked()
            {
                out.push(set_warp(
                    c,
                    "Clear warp markers",
                    vec![("markers", Value::Arr(Vec::new()))],
                ));
            }
            #[cfg(not(target_arch = "wasm32"))]
            if widgets::button(ui, "Auto-warp", "Auto-warp", !busy)
                .on_hover_text("Find the clip's tempo and put a warp marker on each bar where its beats really are")
                .clicked()
            {
                out.push(cv.start(Kind::AutoWarp, c, mirror));
            }
        });
    });
    // ---- Groove (N7f; devices.js clipGroove): from the pool while warp is on, Commit ----
    ui.horizontal(|ui| {
        ui.label(RichText::new("Groove").font(t::small()).color(t::MUTED));
        let pool = ripple_song::cmd::groove::list(mirror.song().room().get("groove"));
        let list: Vec<(String, String)> = pool
            .get("grooves")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .filter_map(|g| {
                        Some((
                            g.get("id")?.as_str()?.to_string(),
                            g.get("name")?.as_str()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cur = c.groove.clone().unwrap_or_default();
        let shown = list
            .iter()
            .find(|g| g.0 == cur)
            .map_or("No groove".to_string(), |g| g.1.clone());
        let (rect, _) = ui.allocate_exact_size(vec2(150.0, 18.0), egui::Sense::hover());
        let chip = widgets::menu_chip(ui, rect, id("groove"), "Clip groove", &shown, true)
            .on_hover_text(if c.warp_on {
                "Groove: from the groove pool, moving this clip's transients as it plays"
            } else {
                "Groove: applies while warp is on"
            });
        if chip.clicked() {
            let mut ids = vec![String::new()];
            let mut items = vec![Item::toggle(
                crate::devices::IDX[0],
                "No groove",
                cur.is_empty(),
            )];
            for (i, (gid, name)) in list.iter().take(crate::devices::IDX.len() - 1).enumerate() {
                ids.push(gid.clone());
                items.push(Item::toggle(crate::devices::IDX[i + 1], name, *gid == cur));
            }
            cv.groove_menu = Some(ids);
            cv.menu = Some(Menu {
                kind: MenuKind::Named("Groove menu"),
                items,
                pos: rect.left_bottom(),
                fresh: true,
            });
        }
        let busy = cv
            .jobs
            .iter()
            .any(|j| j.clip == c.id && j.kind == Kind::Commit);
        if widgets::button(
            ui,
            "Commit groove",
            "Commit",
            !cur.is_empty() && c.warp_on && !busy,
        )
        .on_hover_text(
            "Write the groove into warp markers at the transients and take it off the clip",
        )
        .clicked()
        {
            out.push(cv.start(Kind::Commit, c, mirror));
        }
    });
    // ---- Envelopes ----
    ui.horizontal(|ui| {
        ui.label(RichText::new("Envelope").font(t::small()).color(t::MUTED));
        for (k, name) in model::ENVELOPES {
            let has = !c.envelope(k).is_empty();
            let short = if k == "gain" { "Volume" } else { "Pan" };
            let text = if has { format!("{short} •") } else { short.into() };
            let on = cv.env_key == Some(k);
            if widgets::toggle(ui, name, &text, on, t::ENVELOPE)
                .on_hover_text(format!("{name}: show it over the waveform (Alt+E)"))
                .clicked()
            {
                cv.env_key = if on { None } else { Some(k) };
                cv.sel_point = None;
            }
        }
        let unlinked = c.env_loop.is_some();
        let has_any = !c.envelopes.is_empty();
        if widgets::toggle(ui, "Unlinked envelopes", "Unlinked", unlinked, t::ENVELOPE)
            .on_hover_text("Linked: the envelopes loop with the clip. Unlinked: they loop on a length of their own")
            .clicked()
        {
            if unlinked {
                out.push(clip_cmd(
                    c,
                    "setClipEnvLoop",
                    "Linked envelopes",
                    vec![("beats", Value::Num(0.0))],
                ));
            } else if has_any {
                out.push(clip_cmd(
                    c,
                    "setClipEnvLoop",
                    "Unlinked envelopes",
                    vec![("beats", Value::Num(c.len_beats()))],
                ));
            } else {
                out.push(Action::Status("Draw an envelope first, then unlink it".into()));
            }
        }
        if let Some(k) = cv.env_key {
            let has = !c.envelope(k).is_empty();
            if widgets::button(ui, "Clear envelope", "Clear", has)
                .on_hover_text("Remove this envelope")
                .clicked()
            {
                cv.sel_point = None;
                out.push(env_cmd(c, k, &[], "Clear clip envelope"));
            }
        }
    });
    if let Some(l) = c.env_loop {
        let beats = |v: f64| format!("{v:.2} beats");
        ui.horizontal(|ui| {
            if let Some(v) = knob(
                ui,
                spec(
                    "Env. length",
                    "Unlinked envelope length",
                    l,
                    (0.25, 64.0),
                    c.len_beats(),
                    &beats,
                ),
            ) {
                out.push(clip_cmd(
                    c,
                    "setClipEnvLoop",
                    "Unlinked envelopes",
                    vec![("beats", Value::Num(((v * 4.0).round() / 4.0).max(0.25)))],
                ));
            }
        });
    }
    // ---- What the recording is ----
    let channels =
        cv.painter(mirror)
            .peaks
            .get(&c.media)
            .map(|p| if p.channels > 1 { "stereo" } else { "mono" });
    let mut info = format!(
        "{} · 48 kHz{} · {}",
        model::length_text(c.raw),
        channels.map(|c| format!(" · {c}")).unwrap_or_default(),
        if c.warp_on {
            format!("warped at {:.2} bpm", c.bpm)
        } else {
            "unwarped".into()
        }
    );
    if c.takes > 1 {
        info.push_str(&format!(" · {} takes", c.takes));
    }
    let line2 = format!(
        "{}{}{}",
        if c.take_name.is_empty() {
            c.media.clone()
        } else {
            format!("{} ({})", c.take_name, c.media)
        },
        if c.markers.is_empty() {
            String::new()
        } else {
            format!(" · {} warp markers", c.markers.len())
        },
        match cv
            .jobs
            .iter()
            .find(|j| j.clip == c.id && j.kind != Kind::Hits)
        {
            Some(j) => format!(" · {}", j.kind.busy_text()),
            None => String::new(),
        }
    );
    let r = ui
        .label(RichText::new(&info).font(t::small()).color(t::MUTED))
        .on_hover_text("The recording: its length, rate and channels");
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("Sample: {info}")));
    ui.label(RichText::new(line2).font(t::small()).color(t::QUIET));
}
