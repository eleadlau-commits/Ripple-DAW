//! Device faces (N7b): the drawings the page's cards have beside their controls
//! (`app/web/lite/devices*.js`, the canvases), as reusable painters a card draws at the left
//! of its body:
//!
//! - EQ Eight: its curve over the output's spectrum, a dot per band (drag: frequency left and
//!   right, gain up and down), the band tabs (click: show its knobs; again: on/off); the EQ's
//!   curve in the track's colour;
//! - Compressor, Gate, Glue Compressor, Limiter: the transfer curve and a gain reduction meter
//!   (the engine's: a track's deepest reduction, the master's compressors' and limiters');
//! - Spectrum: what reaches it (its probe); Utility: its level and stereo width;
//! - Saturator's curve, Auto Filter's response and sweep with its LFO;
//! - Echo's taps, Delay's echoes, Hybrid Reverb's and Reverb's tails;
//! - Wavetable's tables (frames back to front, the one playing bright; drag: its position),
//!   Drift's oscillator, FM's algorithm, Synth's envelope and filter;
//! - Sampler, Simpler and Drum Sampler: the sample's waveform with its start and end (top) and
//!   loop (bottom) markers, dragged.
//!
//! The arithmetic is in [`curves`] (tested). Meters come from the Workspace's read of
//! ripple-bridge each frame ([`Faces::feed`]); spectra from `EngineBridge::spectrum` and
//! `device_spectrum`, read while a face that shows one is drawn and the song sounds.
//! A face's edits are what [`Out`] lists: heard live while dragged, one `setDevice` when let go.

pub mod curves;

use std::collections::HashMap;

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Id, Pos2, Rect, Role, Sense, Shape};
use egui::{Stroke, Ui, WidgetInfo};
use ripple_song::json::{Obj, Value};

use crate::bridge::{Bridge, Meters};
use crate::clips::PeaksStore;
use crate::tokens as t;
use curves::Band;

use super::cards::{MASTER_LANE, RETURN_LANE};
use super::spec;

/// What a face asks of the card.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// Hear `field` (a dotted path) at `value` while dragging.
    Live(String, f64),
    /// The drag is over: the live change ends.
    EndLive(String),
    /// One `setDevice` with these changes (top-level keys, whole), named `label`.
    Set(Obj, String),
    /// A status line.
    Status(String),
}

/// A face being dragged: the device, what (a band, a marker, an oscillator), and the values
/// it shows until the song has them.
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    device: String,
    part: Part,
    held: Vec<(String, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Band(usize),
    Marker(&'static str),
    Table(usize, f64),
}

/// The faces' state: meters as shown (they fall back gently), spectra read, the samples'
/// overviews, EQ Eight's selected band per device, a drag.
#[derive(Default)]
pub struct Faces {
    /// Per track lane: the gain reduction shown (dB, positive), its level.
    reductions: Vec<f32>,
    levels: Vec<f32>,
    returns: Vec<f32>,
    /// The master's compressors' and limiters' reductions, its level.
    master_red: [f32; 2],
    master: f32,
    /// Frames since the song last sounded (spectra are read only while it does, and a second
    /// after).
    quiet: u32,
    /// The output's spectrum as shown (dB per band), and each Spectrum device's.
    spectrum: Option<Vec<f32>>,
    probes: HashMap<String, Vec<f32>>,
    /// The song's folder (the samples' files), set by the Workspace.
    pub folder: Option<std::path::PathBuf>,
    /// The samples' overviews: made for the song's file count and folder.
    waves: Option<(usize, Option<std::path::PathBuf>, PeaksStore)>,
    /// EQ Eight: the band whose knobs show, by device id.
    pub eq8_sel: HashMap<String, usize>,
    drag: Option<Drag>,
}

/// How far a meter falls a frame (dB), and a spectrum's.
const GR_FALL: f32 = 0.75;
const SPEC_FALL: f32 = 1.5;
/// EQ Eight's curve spans ±15 dB.
const EQ8_Y: f64 = 15.0;
/// EQ Eight's band tabs' row under its curve.
const TABS_H: f32 = 16.0;

impl Faces {
    /// The meters read this frame (the Workspace reads them once a frame).
    pub fn feed(&mut self, m: &Meters) {
        fit(&mut self.reductions, m.reductions.len());
        for (s, v) in self.reductions.iter_mut().zip(&m.reductions) {
            *s = curves::meter_fall(*s, v.abs(), GR_FALL);
        }
        fit(&mut self.levels, m.tracks.len());
        for (s, v) in self.levels.iter_mut().zip(&m.tracks) {
            *s = curves::meter_fall(*s, *v, 0.05);
        }
        fit(&mut self.returns, m.returns.len());
        for (s, v) in self.returns.iter_mut().zip(&m.returns) {
            *s = curves::meter_fall(*s, *v, 0.05);
        }
        for i in 0..2 {
            self.master_red[i] =
                curves::meter_fall(self.master_red[i], m.master_reductions[i].abs(), GR_FALL);
        }
        let master = m.master[0].max(m.master[1]);
        self.master = curves::meter_fall(self.master, master, 0.05);
        self.quiet = if master > 0.0 { 0 } else { self.quiet + 1 };
    }

    /// Whether the song sounds (or did within a second): spectra are worth reading.
    pub fn sounding(&self) -> bool {
        self.quiet < 60
    }

    /// The gain reduction a `kind` on `lane` shows (dB, positive).
    pub fn reduction(&self, lane: usize, kind: &str) -> f32 {
        if lane == MASTER_LANE {
            return self.master_red[usize::from(kind == "limiter")];
        }
        if lane >= RETURN_LANE || kind == "limiter" {
            return 0.0;
        }
        self.reductions.get(lane).copied().unwrap_or(0.0)
    }

    /// The level (linear peak) on `lane`.
    pub fn level(&self, lane: usize) -> f32 {
        if lane == MASTER_LANE {
            self.master
        } else if lane >= RETURN_LANE {
            self.returns.get(lane - RETURN_LANE).copied().unwrap_or(0.0)
        } else {
            self.levels.get(lane).copied().unwrap_or(0.0)
        }
    }

    /// Reads the output's spectrum (while the song sounds), falling back gently.
    fn read_spectrum(&mut self, bridge: &mut dyn Bridge) -> Option<&[f32]> {
        if self.sounding() {
            if let Some(b) = bridge.spectrum() {
                fall_into(&mut self.spectrum, &b);
            }
        } else if let Some(s) = self.spectrum.as_mut() {
            s.iter_mut().for_each(|v| *v = (*v - SPEC_FALL).max(-90.0));
        }
        self.spectrum.as_deref()
    }

    fn read_probe(&mut self, bridge: &mut dyn Bridge, id: &str) -> Option<&[f32]> {
        if let Some(b) = bridge.device_spectrum(id) {
            let mut cur = self.probes.remove(id);
            fall_into(&mut cur, &b);
            if let Some(c) = cur {
                self.probes.insert(id.to_string(), c);
            }
        }
        self.probes.get(id).map(Vec::as_slice)
    }

    /// The overview of a sample in the song.
    fn peaks(
        &mut self,
        song: &ripple_song::Song,
        media: &str,
    ) -> Option<std::sync::Arc<crate::clips::Peaks>> {
        let files = song.files().as_obj().map_or(0, |o| o.len());
        let stale = !matches!(&self.waves, Some((n, f, _)) if *n == files && *f == self.folder);
        if stale {
            let p = crate::clips::ClipPainter::for_song(song, self.folder.as_deref());
            self.waves = Some((files, self.folder.clone(), p.peaks));
        }
        self.waves.as_mut().and_then(|(_, _, s)| s.get(media))
    }

    /// Hands in a sample's overview (tests: no file to read it from).
    pub fn insert_peaks(
        &mut self,
        song: &ripple_song::Song,
        media: &str,
        peaks: std::sync::Arc<crate::clips::Peaks>,
    ) {
        let _ = self.peaks(song, media);
        if let Some((_, _, s)) = self.waves.as_mut() {
            s.insert(media, peaks);
        }
    }

    /// Whether a face is being dragged.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

fn fit(v: &mut Vec<f32>, n: usize) {
    if v.len() != n {
        v.resize(n, 0.0);
    }
}

fn fall_into(shown: &mut Option<Vec<f32>>, now: &[f32]) {
    match shown {
        Some(s) if s.len() == now.len() => {
            for (a, b) in s.iter_mut().zip(now) {
                *a = curves::meter_fall(*a, *b, SPEC_FALL);
            }
        }
        _ => *shown = Some(now.to_vec()),
    }
}

/// The width a kind's face takes at a card's left (0: it has none).
pub fn width(kind: &str) -> f32 {
    match kind {
        "eq8" => 240.0,
        "eq" | "autoFilter" | "echo" | "delay" | "hybrid" | "reverb" => 180.0,
        "comp" | "gate" | "glue" | "limiter" => 128.0,
        "saturator" | "drift" | "fm" => 110.0,
        "utility" => 96.0,
        "spectrum" => 260.0,
        "tuner" => 200.0,
        "synth" => 170.0,
        "wavetable" => 230.0,
        "sampler" | "drumSampler" => 260.0,
        _ => 0.0,
    }
}

/// Which of a kind's controls its card shows: EQ Eight shows its output and the selected
/// band's (the page's band tabs); every other kind all of them.
pub fn shown_controls(kind: &str, sp: &spec::Spec, sel: usize) -> Vec<usize> {
    let all = 0..sp.controls.len();
    if kind != "eq8" {
        return all.collect();
    }
    let band = format!("bands.{sel}.");
    all.filter(|&i| {
        let k = &sp.controls[i].key;
        !k.starts_with("bands.") || k.starts_with(&band)
    })
    .collect()
}

/// How many cells a kind's card shows (EQ Eight: its output and one band's five).
pub fn cell_count(kind: &str, n: usize) -> usize {
    if kind == "eq8" {
        n.min(6)
    } else {
        n
    }
}

/// A control's label on its card: EQ Eight's band knobs say what they are ("Freq"), the tabs
/// say which band; every other control its own name.
pub fn label<'a>(kind: &str, key: &str, name: &'a str) -> std::borrow::Cow<'a, str> {
    if kind == "eq8" {
        if let Some(field) = key
            .strip_prefix("bands.")
            .and_then(|k| k.split_once('.'))
            .map(|x| x.1)
        {
            return match field {
                "on" => "On",
                "type" => "Type",
                "freq" => "Freq",
                "gain" => "Gain",
                "q" => "Q",
                _ => name,
            }
            .into();
        }
    }
    name.into()
}

/// What a face is drawn for.
pub struct In<'a> {
    pub lane: usize,
    pub id: &'a str,
    pub kind: &'a str,
    pub title: &'a str,
    pub device: &'a Value,
    pub on: bool,
    pub enabled: bool,
    /// The track's colour (the plain EQ's curve).
    pub color: Color32,
    pub song: &'a ripple_song::Song,
}

impl In<'_> {
    fn num(&self, path: &str, or: f64) -> f64 {
        match spec::get_path(self.device, path) {
            Some(Value::Num(x)) => *x,
            Some(Value::Bool(b)) => f64::from(u8::from(*b)),
            _ => or,
        }
    }
    fn text(&self, path: &str) -> &str {
        spec::get_path(self.device, path)
            .and_then(Value::as_str)
            .unwrap_or("")
    }
    fn flag(&self, path: &str) -> bool {
        matches!(spec::get_path(self.device, path), Some(Value::Bool(true)))
    }
}

/// Draws `x`'s face in `r`; what it asks.
pub fn show(ui: &mut Ui, r: Rect, f: &mut Faces, x: &In<'_>, bridge: &mut dyn Bridge) -> Vec<Out> {
    let mut out = Vec::new();
    if !ui.is_rect_visible(r) || r.width() < 8.0 || r.height() < 8.0 {
        return out;
    }
    let p = ui.painter().clone();
    p.rect_filled(r, CornerRadius::same(4), t::BG);
    let what = match x.kind {
        "eq8" => "EQ curve",
        "eq" => "EQ curve",
        "comp" | "gate" | "glue" | "limiter" => "Transfer curve and gain reduction",
        "spectrum" => "Spectrum",
        "tuner" => "Tuner",
        "utility" => "Level and width",
        "saturator" => "Saturation curve",
        "autoFilter" => "Filter response",
        "echo" | "delay" => "Echoes",
        "hybrid" | "reverb" => "Reverb tail",
        "wavetable" => "Wavetables",
        "drift" => "Oscillator",
        "fm" => "Algorithm",
        "synth" => "Envelope and filter",
        _ => "Sample",
    };
    match x.kind {
        "eq8" => eq8(ui, r, f, x, bridge, &mut out),
        "eq" => eq(&p, r, x),
        "comp" | "gate" | "glue" | "limiter" => dynamics(&p, r, f, x),
        "spectrum" => {
            grid(&p, r, true);
            if x.on {
                if let Some(b) = f.read_probe(bridge, x.id) {
                    spectrum_line(&p, r, b, t::FACE_CYAN, true);
                }
            }
        }
        "tuner" => {
            let pitch = if x.on {
                bridge.device_pitch(x.id)
            } else {
                None
            };
            tuner(&p, r, pitch);
        }
        "utility" => utility(&p, r, f, x),
        "saturator" => saturator(&p, r, x),
        "autoFilter" => auto_filter(&p, r, x),
        "echo" | "delay" => echoes(&p, r, x),
        "hybrid" | "reverb" => tail(&p, r, x),
        "wavetable" => wavetable(ui, r, f, x, &mut out),
        "drift" => drift(&p, r, x),
        "fm" => fm(&p, r, x),
        "synth" => synth(&p, r, x),
        "sampler" | "drumSampler" => sample(ui, r, f, x, &mut out),
        _ => {}
    }
    // The face as a node of its own (the tests find it; a screen reader names it).
    let resp = ui.interact(r, Id::unique(("device-face", x.id)), Sense::hover());
    let name = format!("{}: {what}", x.title);
    // Its meter's reading as the node's value: the gain reduction (dB) or the level (dBFS).
    let value = match x.kind {
        "comp" | "gate" | "glue" | "limiter" => Some(f64::from(f.reduction(x.lane, x.kind))),
        "utility" => Some(crate::knob::to_db(f64::from(f.level(x.lane)))),
        _ => None,
    };
    resp.widget_info(|| {
        let mut w = WidgetInfo::labeled(Role::Image, true, &name);
        w.value = value;
        w
    });
    p.rect_stroke(
        r,
        CornerRadius::same(4),
        Stroke::new(1.0, t::LINE),
        egui::StrokeKind::Inside,
    );
    out
}

/// A heard pitch (Hz, and how sure) as the Tuner reads it (sound4.js pitchNote): the note
/// (MIDI), its name and how many cents off; None when unsure (0.5 or less) or silent.
pub fn tuner_note(pitch: Option<(f32, f32)>) -> Option<(u8, String, i32)> {
    let (hz, sure) = pitch?;
    if hz.is_nan() || hz <= 0.0 || sure <= 0.5 {
        return None;
    }
    let n = 69.0 + 12.0 * (hz as f64 / 440.0).log2();
    let note = n.round().clamp(0.0, 127.0);
    Some((
        note as u8,
        crate::devices::model::note_name(note as u8),
        ((n - note) * 100.0).round() as i32,
    ))
}

/// The Tuner's readout (devices4.js tuner): "A3 +4c · 441.0 Hz", or "–".
pub fn tuner_text(pitch: Option<(f32, f32)>) -> String {
    match (tuner_note(pitch), pitch) {
        (Some((_, name, cents)), Some((hz, _))) => format!(
            "{name} {}{cents}c \u{b7} {hz:.1} Hz",
            if cents > 0 { "+" } else { "" }
        ),
        _ => "\u{2013}".into(),
    }
}

/// The Tuner: a needle for how many cents off (green within 3 cents), the note under it.
fn tuner(p: &egui::Painter, r: Rect, pitch: Option<(f32, f32)>) {
    let bar = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - 18.0));
    grid(p, bar, false);
    p.line_segment(
        [
            pos2(bar.center().x, bar.min.y + 2.0),
            pos2(bar.center().x, bar.max.y - 2.0),
        ],
        Stroke::new(1.0, t::FACE_GRID),
    );
    if let Some((_, _, cents)) = tuner_note(pitch) {
        let half = bar.width() / 2.0 - 4.0;
        let x = bar.center().x + cents as f32 / 50.0 * half;
        let c = if cents.abs() <= 3 {
            t::FACE_GREEN
        } else {
            t::FACE_AMBER
        };
        p.rect_filled(
            Rect::from_min_max(
                pos2(x - 1.5, bar.min.y + 4.0),
                pos2(x + 1.5, bar.max.y - 4.0),
            ),
            CornerRadius::ZERO,
            c,
        );
    }
    p.text(
        pos2(r.center().x, r.max.y - 9.0),
        Align2::CENTER_CENTER,
        tuner_text(pitch),
        t::mono_small(),
        t::TEXT,
    );
}

// ---- Drawing helpers ----

fn curve_color(x: &In<'_>, c: Color32) -> Color32 {
    if x.on {
        c
    } else {
        t::FACE_OFF
    }
}

/// The grid: 100 Hz, 1 kHz and 10 kHz across (`freqs`), the middle line.
fn grid(p: &egui::Painter, r: Rect, freqs: bool) {
    let s = Stroke::new(1.0, t::FACE_GRID);
    if freqs {
        for fq in [100.0, 1000.0, 10_000.0] {
            let x = r.min.x + curves::x_of_freq(fq) as f32 * r.width();
            p.vline(x, r.y_range(), s);
        }
    }
    p.hline(r.x_range(), r.center().y, s);
}

/// A line across `r`: `y(fx)` for fx 0..1 gives a y in points, every 2 points.
fn plot(p: &egui::Painter, r: Rect, y: impl Fn(f64) -> f32, color: Color32, w: f32) {
    let n = ((r.width() / 2.0).ceil() as usize).max(2);
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let fx = i as f64 / n as f64;
            pos2(
                r.min.x + fx as f32 * r.width(),
                y(fx).clamp(r.min.y, r.max.y),
            )
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(w, color)));
}

/// A spectrum (dB per band, -90..0) as a line over `r`, filled beneath when `fill`.
fn spectrum_line(p: &egui::Painter, r: Rect, bands: &[f32], color: Color32, fill: bool) {
    let n = bands.len();
    if n == 0 {
        return;
    }
    let pts: Vec<Pos2> = bands
        .iter()
        .enumerate()
        .map(|(i, v)| {
            pos2(
                r.min.x + (i as f32 + 0.5) / n as f32 * r.width(),
                r.max.y - 1.0 - curves::spectrum_y(*v) * (r.height() - 4.0),
            )
        })
        .collect();
    if fill {
        // Columns rather than a concave polygon: egui fills convex shapes only.
        let w = r.width() / n as f32;
        for q in &pts {
            p.rect_filled(
                Rect::from_min_max(pos2(q.x - w / 2.0, q.y), pos2(q.x + w / 2.0, r.max.y)),
                CornerRadius::ZERO,
                t::FACE_FILL,
            );
        }
    }
    p.add(Shape::line(pts, Stroke::new(1.5, color)));
}

/// A horizontal gain reduction meter at `r` (`db` of 24).
fn gr_meter(p: &egui::Painter, r: Rect, db: f32) {
    p.rect_filled(r, CornerRadius::same(2), t::SUNKEN);
    let w = (db / 24.0).clamp(0.0, 1.0) * r.width();
    if w > 0.5 {
        // The reduction grows from the right, as Live's.
        p.rect_filled(
            Rect::from_min_max(pos2(r.max.x - w, r.min.y), r.max),
            CornerRadius::same(2),
            t::FACE_GR,
        );
    }
    p.text(
        pos2(r.min.x + 3.0, r.center().y),
        Align2::LEFT_CENTER,
        if db >= 0.05 {
            format!("GR -{db:.1}")
        } else {
            "GR".into()
        },
        t::tiny(),
        t::MUTED,
    );
}

// ---- The EQs ----

fn bands_of(d: &Value) -> Vec<Band> {
    d.get("bands")
        .and_then(Value::as_arr)
        .map(|l| {
            l.iter()
                .map(|b| Band {
                    on: !matches!(b.get("on"), Some(Value::Bool(false))),
                    kind: b
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("bell")
                        .to_string(),
                    freq: b.get("freq").and_then(Value::as_f64).unwrap_or(1000.0),
                    gain: b.get("gain").and_then(Value::as_f64).unwrap_or(0.0),
                    q: b.get("q").and_then(Value::as_f64).unwrap_or(0.71),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Where band `b`'s dot is in `r`.
fn dot_of(r: Rect, b: &Band) -> Pos2 {
    let g = if b.gainless() { 0.0 } else { b.gain };
    pos2(
        r.min.x + curves::x_of_freq(b.freq).clamp(0.0, 1.0) as f32 * r.width(),
        r.center().y - (g.clamp(-EQ8_Y, EQ8_Y) / EQ8_Y) as f32 * (r.height() / 2.0 - 4.0),
    )
}

/// Where band `band`'s dot of EQ Eight `device` is on its face at `face` (tests drag it).
pub fn eq8_dot(face: Rect, device: &Value, band: usize) -> Option<Pos2> {
    let curve = Rect::from_min_max(face.min, pos2(face.max.x, face.max.y - TABS_H - 2.0));
    bands_of(device).get(band).map(|b| dot_of(curve, b))
}

/// A dot dragged to `at` in `r`: the band's frequency (whole Hz) and gain (a tenth of a dB).
pub fn band_at(r: Rect, at: Pos2, gainless: bool, gain: f64) -> (f64, f64) {
    let fx = ((at.x - r.min.x) / r.width()).clamp(0.0, 1.0) as f64;
    let fy = ((at.y - r.min.y) / r.height()) as f64;
    let g = if gainless {
        gain
    } else {
        ((0.5 - fy) * 2.0 * EQ8_Y).clamp(-EQ8_Y, EQ8_Y)
    };
    (curves::freq_at(fx).round(), (g * 10.0).round() / 10.0)
}

fn eq8(
    ui: &mut Ui,
    r: Rect,
    f: &mut Faces,
    x: &In<'_>,
    bridge: &mut dyn Bridge,
    out: &mut Vec<Out>,
) {
    let p = ui.painter().clone();
    let curve = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - TABS_H - 2.0));
    grid(&p, curve, true);
    // The song's output spectrum, faint behind the curve.
    if let Some(s) = f.read_spectrum(bridge) {
        let s = s.to_vec();
        spectrum_line(&p, curve, &s, Color32::TRANSPARENT, true);
    }
    let mut bands = bands_of(x.device);
    let mut output = x.num("output", 0.0);
    // While a dot is dragged it shows where it is.
    if let Some(d) = f.drag.as_ref().filter(|d| d.device == x.id) {
        for (k, v) in &d.held {
            if let Some((i, field)) = k
                .strip_prefix("bands.")
                .and_then(|s| s.split_once('.'))
                .and_then(|(i, fl)| Some((i.parse::<usize>().ok()?, fl)))
            {
                if let Some(b) = bands.get_mut(i) {
                    match field {
                        "freq" => b.freq = *v,
                        "gain" => b.gain = *v,
                        _ => {}
                    }
                }
            } else if k == "output" {
                output = *v;
            }
        }
    }
    let sel = f
        .eq8_sel
        .get(x.id)
        .copied()
        .unwrap_or(1)
        .min(bands.len().saturating_sub(1));
    let y = |db: f64| {
        curve.center().y - (db.clamp(-EQ8_Y, EQ8_Y) / EQ8_Y) as f32 * (curve.height() / 2.0 - 4.0)
    };
    plot(
        &p,
        curve,
        |fx| y(curves::eq8_db(&bands, output, curves::freq_at(fx))),
        curve_color(x, t::TEXT),
        2.0,
    );
    for (i, b) in bands.iter().enumerate() {
        if !b.on {
            continue;
        }
        let c = dot_of(curve, b);
        p.circle_filled(c, if i == sel { 5.0 } else { 3.5 }, t::EQ8_BANDS[i % 8]);
    }
    // Drag a dot: its band's frequency and gain.
    let resp = ui.interact(
        curve,
        Id::unique(("eq8-curve", x.id)),
        Sense::click_and_drag(),
    );
    let resp = resp
        .on_hover_text("Drag a band's dot: left and right is its frequency, up and down its gain");
    if x.enabled {
        if resp.drag_started() {
            let at = resp.interact_pointer_pos().unwrap_or(curve.center());
            let best = bands
                .iter()
                .enumerate()
                .filter(|(_, b)| b.on)
                .map(|(i, b)| (i, dot_of(curve, b).distance_sq(at)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i);
            if let Some(i) = best {
                f.eq8_sel.insert(x.id.to_string(), i);
                f.drag = Some(Drag {
                    device: x.id.to_string(),
                    part: Part::Band(i),
                    held: Vec::new(),
                });
            }
        }
        if let Some(d) = f.drag.as_mut().filter(|d| d.device == x.id) {
            if let (Part::Band(i), Some(at)) = (d.part.clone(), resp.interact_pointer_pos()) {
                if resp.dragged() {
                    let b = &bands_of(x.device)[i];
                    let (fq, g) = band_at(curve, at, b.gainless(), b.gain);
                    let (kf, kg) = (format!("bands.{i}.freq"), format!("bands.{i}.gain"));
                    d.held = vec![(kf.clone(), fq), (kg.clone(), g)];
                    out.push(Out::Live(kf, fq));
                    out.push(Out::Live(kg, g));
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(d) = f.drag.take().filter(|d| d.device == x.id) {
                let pairs: Vec<(&str, Value)> = d
                    .held
                    .iter()
                    .map(|(k, v)| (k.as_str(), Value::Num(*v)))
                    .collect();
                let ch = spec::changes(x.device, &pairs);
                if !ch.is_empty() {
                    out.push(Out::Set(ch, "EQ Eight".into()));
                }
                for (k, _) in d.held {
                    out.push(Out::EndLive(k));
                }
            }
        }
    }
    // The band tabs: click to show its knobs, again to switch it on or off.
    let n = bands.len().max(1);
    let tw = (r.width() / n as f32).min(30.0);
    for (i, b) in bands.iter().enumerate() {
        let tr = Rect::from_min_size(
            pos2(r.min.x + i as f32 * tw + 1.0, r.max.y - TABS_H),
            vec2(tw - 2.0, TABS_H - 1.0),
        );
        let resp = ui.interact(tr, Id::unique(("eq8-band", x.id, i)), Sense::click());
        let on = b.on;
        resp.widget_info(|| {
            WidgetInfo::selected(Role::Button, true, i == sel, format!("Band {}", i + 1))
        });
        let c = t::EQ8_BANDS[i % 8];
        let fill = if i == sel {
            c.gamma_multiply(0.35)
        } else {
            t::SUNKEN
        };
        p.rect(
            tr,
            CornerRadius::same(3),
            fill,
            Stroke::new(1.0, if on { c } else { t::LINE }),
            egui::StrokeKind::Inside,
        );
        p.text(
            tr.center(),
            Align2::CENTER_CENTER,
            format!("{}", i + 1),
            t::tiny(),
            if on { t::TEXT } else { t::QUIET },
        );
        let resp = resp.on_hover_text(format!(
            "Band {}: click to show it, again to switch it {}",
            i + 1,
            if on { "off" } else { "on" }
        ));
        if resp.clicked() && x.enabled {
            if i != sel {
                f.eq8_sel.insert(x.id.to_string(), i);
            } else {
                let key = format!("bands.{i}.on");
                let ch = spec::changes(x.device, &[(&key, Value::Bool(!on))]);
                out.push(Out::Set(ch, "EQ Eight band".into()));
            }
        }
    }
}

fn eq(p: &egui::Painter, r: Rect, x: &In<'_>) {
    grid(p, r, true);
    let e = curves::Eq {
        cut: x.num("cut", 0.0),
        low: x.num("low", 0.0),
        low_freq: x.num("lowFreq", 120.0),
        mid: x.num("mid", 0.0),
        mid_freq: x.num("midFreq", 1000.0),
        mid_q: x.num("midQ", 0.9),
        high: x.num("high", 0.0),
        high_freq: x.num("highFreq", 8000.0),
    };
    let on = x.on;
    plot(
        p,
        r,
        |fx| {
            let db = if on {
                curves::eq_db(&e, curves::freq_at(fx))
            } else {
                0.0
            };
            r.center().y - (db / 24.0) as f32 * (r.height() / 2.0)
        },
        curve_color(x, x.color),
        2.0,
    );
}

// ---- Dynamics ----

fn dynamics(p: &egui::Painter, r: Rect, f: &Faces, x: &In<'_>) {
    let meter = Rect::from_min_max(
        pos2(r.min.x + 2.0, r.max.y - 14.0),
        pos2(r.max.x - 2.0, r.max.y - 2.0),
    );
    let plot_r = Rect::from_min_max(
        r.min + vec2(2.0, 2.0),
        pos2(r.max.x - 2.0, meter.min.y - 3.0),
    );
    // Square-ish: -60..0 dB in, -60..0 out.
    let lo = -60.0;
    let s = Stroke::new(1.0, t::FACE_GRID);
    p.line_segment([plot_r.left_bottom(), plot_r.right_top()], s);
    for db in [-48.0, -36.0, -24.0, -12.0] {
        let k = ((db - lo) / -lo) as f32;
        p.vline(plot_r.min.x + k * plot_r.width(), plot_r.y_range(), s);
    }
    let curve: Box<dyn Fn(f64) -> f64> = match x.kind {
        "gate" => {
            let (th, fl) = (x.num("threshold", -40.0), x.num("range", -80.0));
            Box::new(move |i| curves::gate_out(i, th, fl))
        }
        "limiter" => {
            let (g, c) = (x.num("gain", 0.0), x.num("ceiling", -0.3));
            Box::new(move |i| (i + g).min(c))
        }
        "glue" => {
            let (th, ra, mk) = (
                x.num("threshold", -12.0),
                x.num("ratio", 4.0),
                x.num("makeup", 0.0),
            );
            Box::new(move |i| curves::comp_out(i, th, ra, 3.0) + mk)
        }
        _ => {
            let (th, ra, kn, mk) = (
                x.num("threshold", -18.0),
                x.num("ratio", 4.0),
                x.num("knee", 6.0),
                x.num("makeup", 0.0),
            );
            Box::new(move |i| curves::comp_out(i, th, ra, kn) + mk)
        }
    };
    plot(
        p,
        plot_r,
        |fx| {
            let o = curve(lo + fx * -lo);
            plot_r.max.y - (((o - lo) / -lo) as f32).clamp(0.0, 1.0) * plot_r.height()
        },
        curve_color(x, t::FACE_AMBER),
        2.0,
    );
    // The threshold (or ceiling) as a tick.
    let th = if x.kind == "limiter" {
        x.num("ceiling", -0.3)
    } else {
        x.num("threshold", -18.0)
    };
    let k = (((th - lo) / -lo) as f32).clamp(0.0, 1.0);
    p.vline(
        plot_r.min.x + k * plot_r.width(),
        plot_r.y_range(),
        Stroke::new(1.0, t::QUIET),
    );
    gr_meter(
        p,
        meter,
        if x.on {
            f.reduction(x.lane, x.kind)
        } else {
            0.0
        },
    );
}

// ---- Meters ----

fn utility(p: &egui::Painter, r: Rect, f: &Faces, x: &In<'_>) {
    // Width: two lines spread from the centre (0 mono, 1 as is, up to 4 wide).
    let w = x.num("width", 1.0).clamp(0.0, 4.0) as f32;
    let top = Rect::from_min_max(
        r.min + vec2(4.0, 4.0),
        pos2(r.max.x - 4.0, r.center().y + 10.0),
    );
    let base = pos2(top.center().x, top.max.y);
    let spread = (w / 4.0).min(1.0) * top.width() / 2.0;
    let c = curve_color(x, t::FACE_CYAN);
    if x.flag("mono") || w <= 0.001 {
        p.line_segment([base, pos2(base.x, top.min.y)], Stroke::new(2.0, c));
    } else {
        p.line_segment(
            [base, pos2(base.x - spread, top.min.y)],
            Stroke::new(2.0, c),
        );
        p.line_segment(
            [base, pos2(base.x + spread, top.min.y)],
            Stroke::new(2.0, c),
        );
    }
    p.text(
        pos2(top.center().x, top.min.y + 2.0),
        Align2::CENTER_TOP,
        format!("{:.0}%", w * 100.0),
        t::tiny(),
        t::MUTED,
    );
    // The track's level, -60..0 dB, and the gain readout.
    let m = Rect::from_min_max(
        pos2(r.min.x + 4.0, r.max.y - 12.0),
        pos2(r.max.x - 4.0, r.max.y - 4.0),
    );
    p.rect_filled(m, CornerRadius::same(2), t::SUNKEN);
    let lv = f.level(x.lane);
    let db = if lv > 0.0 { 20.0 * lv.log10() } else { -90.0 };
    let k = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    if k > 0.0 {
        p.rect_filled(
            Rect::from_min_max(m.min, pos2(m.min.x + k * m.width(), m.max.y)),
            CornerRadius::same(2),
            if db > -0.1 { t::RECORD } else { t::FACE_GREEN },
        );
    }
    p.text(
        pos2(r.center().x, m.min.y - 3.0),
        Align2::CENTER_BOTTOM,
        format!("{:+.1} dB", x.num("gain", 0.0)),
        t::tiny(),
        t::TEXT,
    );
}

// ---- Effects' pictures ----

fn saturator(p: &egui::Painter, r: Rect, x: &In<'_>) {
    grid(p, r, false);
    p.vline(r.center().x, r.y_range(), Stroke::new(1.0, t::FACE_GRID));
    let (c, d, m) = (
        x.text("curve").to_string(),
        x.num("drive", 6.0),
        x.num("mix", 1.0),
    );
    plot(
        p,
        r.shrink(2.0),
        |fx| {
            let v = curves::saturator_at(&c, d, m, fx * 2.0 - 1.0);
            r.center().y - v as f32 * (r.height() / 2.0 - 2.0)
        },
        curve_color(x, t::FACE_AMBER),
        2.0,
    );
}

fn auto_filter(p: &egui::Painter, r: Rect, x: &In<'_>) {
    let curve = Rect::from_min_max(r.min, pos2(r.max.x, r.min.y + r.height() * 0.64));
    let wave = Rect::from_min_max(pos2(r.min.x, curve.max.y + 2.0), r.max);
    grid(p, curve, true);
    let (kind, cutoff, res) = (
        x.text("type").to_string(),
        x.num("cutoff", 2000.0),
        x.num("resonance", 0.3),
    );
    let (lfo, env) = (x.num("lfoAmount", 0.0), x.num("envAmount", 0.0));
    let reach = lfo * 4.0 + env.abs() * 4.0;
    if reach > 0.0 {
        let lo =
            curves::x_of_freq((cutoff / 2f64.powf(lfo * 4.0 + (-env).max(0.0) * 4.0)).max(20.0));
        let hi =
            curves::x_of_freq((cutoff * 2f64.powf(lfo * 4.0 + env.max(0.0) * 4.0)).min(20_000.0));
        p.rect_filled(
            Rect::from_min_max(
                pos2(curve.min.x + lo as f32 * curve.width(), curve.min.y),
                pos2(curve.min.x + hi as f32 * curve.width(), curve.max.y),
            ),
            CornerRadius::ZERO,
            t::FACE_VIOLET.gamma_multiply(0.10),
        );
    }
    let y =
        |db: f64| curve.min.y + curve.height() * 0.42 - (db / 24.0) as f32 * curve.height() * 0.42;
    plot(
        p,
        curve,
        |fx| y(curves::filter_db(&kind, cutoff, res, curves::freq_at(fx)).max(-30.0)),
        curve_color(x, t::FACE_VIOLET),
        2.0,
    );
    // The LFO's wave over two cycles (the right channel faint when it runs ahead).
    p.hline(
        wave.x_range(),
        wave.center().y,
        Stroke::new(1.0, t::FACE_GRID),
    );
    let (shape, stereo) = (x.text("lfoShape").to_string(), x.num("lfoStereo", 0.0));
    let wy = |v: f64| wave.center().y - v as f32 * (wave.height() / 2.0 - 2.0);
    if stereo > 0.0 {
        plot(
            p,
            wave,
            |fx| wy(curves::lfo_at(&shape, 2.0 * fx + stereo / 360.0)),
            Color32::from_rgb(0x3b, 0x4a, 0x5c),
            1.5,
        );
    }
    let c = if x.on && lfo > 0.0 {
        t::FACE_VIOLET
    } else {
        t::FACE_OFF
    };
    plot(p, wave, |fx| wy(curves::lfo_at(&shape, 2.0 * fx)), c, 1.5);
}

fn echoes(p: &egui::Painter, r: Rect, x: &In<'_>) {
    grid(p, r, false);
    let beat = 0.5; // seconds a beat, for the picture
    let (tl, tr, fb, pp) = if x.kind == "echo" {
        let sync = x.flag("sync");
        let tl = if sync {
            x.num("beatsL", 0.75) * beat
        } else {
            x.num("timeL", 375.0) / 1000.0
        };
        let tr = if x.flag("link") {
            tl
        } else if sync {
            x.num("beatsR", 0.75) * beat
        } else {
            x.num("timeR", 375.0) / 1000.0
        };
        (
            tl,
            tr,
            x.num("feedback", 0.45),
            x.text("mode") == "pingPong",
        )
    } else {
        let tm = if x.flag("sync") {
            x.num("beats", 0.75) * beat
        } else {
            x.num("time", 375.0) / 1000.0
        };
        (tm, tm, x.num("feedback", 0.35), x.flag("pingPong"))
    };
    let longer = tl.max(tr);
    let c = curve_color(x, t::FACE_GREEN);
    for (side, tm) in [(0usize, tl), (1, tr)] {
        for (at, a) in curves::echo_taps(tm, longer, fb, pp, side) {
            let h = a as f32 * (r.height() / 2.0 - 3.0);
            let px = r.min.x + at as f32 * r.width();
            let bar = if side == 0 {
                Rect::from_min_max(
                    pos2(px - 1.5, r.center().y - h),
                    pos2(px + 1.5, r.center().y),
                )
            } else {
                Rect::from_min_max(
                    pos2(px - 1.5, r.center().y),
                    pos2(px + 1.5, r.center().y + h),
                )
            };
            p.rect_filled(bar, CornerRadius::ZERO, c);
        }
    }
}

fn tail(p: &egui::Painter, r: Rect, x: &In<'_>) {
    grid(p, r, false);
    let span = 6.0;
    let pre = x.num("predelay", 10.0) / 1000.0;
    let damp = x.num("damp", 0.4);
    // Reverb has a size, Hybrid a decay: the size reads as up to about 6 s.
    let decay = if x.kind == "hybrid" {
        x.num("decay", 2.5)
    } else {
        0.3 + 5.0 * x.num("size", 0.7).powi(2)
    };
    let gated = x.text("space") == "gated";
    let inner = r.shrink(3.0);
    let y = |v: f64| inner.max.y - v as f32 * inner.height();
    plot(
        p,
        inner,
        |fx| y(curves::reverb_env(fx * span, pre, decay, 1.0, gated)),
        curve_color(x, t::FACE_BLUE),
        1.5,
    );
    plot(
        p,
        inner,
        |fx| {
            y(curves::reverb_env(
                fx * span,
                pre,
                decay,
                1.0 - 0.7 * damp,
                gated,
            ))
        },
        curve_color(x, t::FACE_BLUE_HI),
        1.5,
    );
}

// ---- Instruments ----

/// The wavetables (oscillator A, and B when on): frames back to front, the one playing bright.
/// Dragging one up or down moves through its table.
fn wavetable(ui: &mut Ui, r: Rect, f: &mut Faces, x: &In<'_>, out: &mut Vec<Out>) {
    let p = ui.painter().clone();
    let w = (r.width() - 4.0) / 2.0;
    for i in 0..2 {
        let tr = Rect::from_min_size(
            pos2(r.min.x + 2.0 + i as f32 * (w + 2.0), r.min.y + 2.0),
            vec2(w - 2.0, r.height() - 4.0),
        );
        let on = x.flag(&format!("osc.{i}.on"));
        let table = x.text(&format!("osc.{i}.table")).to_string();
        let key = format!("osc.{i}.position");
        let mut pos = x.num(&key, 0.0);
        if let Some(Drag {
            part: Part::Table(j, v),
            ..
        }) = f.drag.as_ref().filter(|d| d.device == x.id)
        {
            if *j == i {
                pos = *v;
            }
        }
        let frames = if table == "user" {
            1
        } else {
            curves::table_frames(&table)
        };
        let rows = frames.min(16);
        let (dx, dy) = (tr.width() * 0.22, tr.height() * 0.42);
        let fw = tr.width() - dx - 4.0;
        let amp = tr.height() * 0.2;
        let path = |fr: &[f32], ox: f32, oy: f32| -> Vec<Pos2> {
            fr.iter()
                .enumerate()
                .map(|(k, v)| pos2(ox + k as f32 / (fr.len() - 1) as f32 * fw, oy - v * amp))
                .collect()
        };
        let frame = |q: f64| -> Vec<f32> {
            if table == "user" {
                vec![0.0; 64]
            } else {
                curves::table_frame(&table, q, 64)
            }
        };
        for row in (0..rows).rev() {
            let q = if rows == 1 {
                0.0
            } else {
                row as f64 / (rows - 1) as f64
            };
            let (ox, oy) = (
                tr.min.x + 2.0 + q as f32 * dx,
                tr.max.y - amp - 4.0 - q as f32 * dy,
            );
            let a = 0.12 + 0.18 * (1.0 - q as f32);
            p.add(Shape::line(
                path(&frame(q), ox, oy),
                Stroke::new(1.0, t::FACE_CYAN.gamma_multiply(a)),
            ));
        }
        let (ox, oy) = (
            tr.min.x + 2.0 + pos as f32 * dx,
            tr.max.y - amp - 4.0 - pos as f32 * dy,
        );
        let c = if on && x.on {
            t::FACE_AMBER
        } else {
            t::FACE_OFF
        };
        p.add(Shape::line(path(&frame(pos), ox, oy), Stroke::new(2.0, c)));
        p.text(
            tr.min + vec2(3.0, 2.0),
            Align2::LEFT_TOP,
            if i == 0 { "A" } else { "B" },
            t::tiny(),
            t::MUTED,
        );
        let resp = ui.interact(tr, Id::unique(("wt-table", x.id, i)), Sense::drag());
        let resp = resp.on_hover_text("Drag up or down to move through the table");
        if !x.enabled {
            continue;
        }
        if resp.drag_started() {
            f.drag = Some(Drag {
                device: x.id.to_string(),
                part: Part::Table(i, pos),
                held: Vec::new(),
            });
        }
        if resp.dragged() {
            if let Some(d) = f.drag.as_mut().filter(|d| d.device == x.id) {
                if let Part::Table(j, v) = &mut d.part {
                    if *j == i {
                        *v = (*v - resp.drag_delta().y as f64 / 120.0).clamp(0.0, 1.0);
                        let v = (*v * 1000.0).round() / 1000.0;
                        d.held = vec![(key.clone(), v)];
                        out.push(Out::Live(key.clone(), v));
                    }
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(d) = f.drag.take().filter(|d| d.device == x.id) {
                let pairs: Vec<(&str, Value)> = d
                    .held
                    .iter()
                    .map(|(k, v)| (k.as_str(), Value::Num(*v)))
                    .collect();
                let ch = spec::changes(x.device, &pairs);
                if !ch.is_empty() {
                    out.push(Out::Set(ch, "Wavetable".into()));
                }
                for (k, _) in d.held {
                    out.push(Out::EndLive(k));
                }
            }
        }
    }
}

fn drift(p: &egui::Painter, r: Rect, x: &In<'_>) {
    grid(p, r, false);
    let (o, k) = (x.text("osc1").to_string(), x.num("shape", 0.0));
    plot(
        p,
        r.shrink(2.0),
        |fx| {
            r.center().y
                - curves::drift_wave(&o, k, (fx * 2.0) % 1.0) as f32 * (r.height() / 2.0 - 3.0)
        },
        curve_color(x, t::FACE_AMBER),
        2.0,
    );
}

fn fm(p: &egui::Painter, r: Rect, x: &In<'_>) {
    let alg = x.num("algorithm", 0.0).max(0.0) as usize;
    let (mods, heard) = curves::FM_WIRING[alg.min(curves::FM_WIRING.len() - 1)];
    let (depth, rows) = curves::fm_depths(alg);
    let mut pos = [Pos2::ZERO; 5];
    for row in 0..rows {
        let ops: Vec<usize> = (1..=4).filter(|&o| depth[o] == row).collect();
        for (i, &o) in ops.iter().enumerate() {
            pos[o] = pos2(
                r.min.x + (i + 1) as f32 / (ops.len() + 1) as f32 * r.width(),
                r.max.y - (row as f32 + 0.5) / rows as f32 * r.height(),
            );
        }
    }
    for &(from, to) in mods {
        p.line_segment(
            [pos[from as usize], pos[to as usize]],
            Stroke::new(1.5, t::QUIET),
        );
    }
    for (o, &at) in pos.iter().enumerate().skip(1).take(4) {
        let level = x.num(&format!("ops.{}.level", o - 1), 0.0);
        let fill = if level <= 0.0 {
            Color32::from_rgb(0x2b, 0x30, 0x3b)
        } else if heard.contains(&(o as u8)) {
            t::FACE_AMBER
        } else {
            t::FACE_CYAN
        };
        let b = Rect::from_center_size(at, vec2(16.0, 14.0));
        p.rect_filled(
            b,
            CornerRadius::same(2),
            if x.on { fill } else { t::FACE_OFF },
        );
        p.text(at, Align2::CENTER_CENTER, o.to_string(), t::tiny(), t::BG);
    }
}

/// An ADSR's outline in `r` (times ms).
fn adsr(p: &egui::Painter, r: Rect, a: f64, d: f64, s: f64, rel: f64, c: Color32) {
    let pts: Vec<Pos2> = curves::adsr_points(a, d, s, rel)
        .iter()
        .map(|(fx, fy)| {
            pos2(
                r.min.x + *fx as f32 * r.width(),
                r.max.y - *fy as f32 * r.height(),
            )
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(2.0, c)));
}

fn synth(p: &egui::Painter, r: Rect, x: &In<'_>) {
    // The filter's response above, the amp envelope (and the filter's, faint) below.
    let top = Rect::from_min_max(r.min, pos2(r.max.x, r.center().y - 1.0));
    let bot = Rect::from_min_max(pos2(r.min.x, r.center().y + 1.0), r.max).shrink(3.0);
    grid(p, top, true);
    let (cut, res) = (x.num("cutoff", 2400.0), x.num("resonance", 0.2));
    let y = |db: f64| top.min.y + top.height() * 0.42 - (db / 24.0) as f32 * top.height() * 0.42;
    plot(
        p,
        top,
        |fx| y(curves::filter_db("lowpass", cut, res, curves::freq_at(fx)).max(-30.0)),
        curve_color(x, t::FACE_VIOLET),
        1.5,
    );
    adsr(
        p,
        bot,
        x.num("filter.attack", 2.0),
        x.num("filter.decay", 400.0),
        x.num("filter.sustain", 0.2),
        x.num("filter.release", 300.0),
        t::FACE_VIOLET.gamma_multiply(0.4),
    );
    adsr(
        p,
        bot,
        x.num("amp.attack", 3.0),
        x.num("amp.decay", 300.0),
        x.num("amp.sustain", 0.7),
        x.num("amp.release", 250.0),
        curve_color(x, t::FACE_AMBER),
    );
}

/// The markers a sample face shows, in order: start and end at the top, the loop's at the
/// bottom while it loops.
fn markers(x: &In<'_>) -> Vec<(&'static str, f64, bool)> {
    let mut m = vec![
        ("start", x.num("start", 0.0), false),
        ("end", x.num("end", 1.0), false),
    ];
    if x.kind == "sampler" && x.flag("loop") && !x.flag("oneShot") {
        m.push(("loopStart", x.num("loopStart", 0.0), true));
        m.push(("loopEnd", x.num("loopEnd", 1.0), true));
    }
    m
}

/// A marker `key` moved to `v`: kept inside its partner (start before end, the loop's too).
pub fn marker_bound(key: &str, v: f64, vals: &[(&'static str, f64, bool)]) -> f64 {
    let get = |k: &str| vals.iter().find(|m| m.0 == k).map(|m| m.1);
    let mut v = v.clamp(0.0, 1.0);
    match key {
        "end" => v = v.max(get("start").unwrap_or(0.0) + 0.001),
        "start" => v = v.min(get("end").unwrap_or(1.0) - 0.001),
        "loopEnd" => v = v.max(get("loopStart").unwrap_or(0.0) + 0.001),
        "loopStart" => v = v.min(get("loopEnd").unwrap_or(1.0) - 0.001),
        _ => {}
    }
    (v * 10_000.0).round() / 10_000.0
}

fn sample(ui: &mut Ui, r: Rect, f: &mut Faces, x: &In<'_>, out: &mut Vec<Out>) {
    let p = ui.painter().clone();
    let media = x.text("media").to_string();
    let mut vals = markers(x);
    if let Some(d) = f.drag.as_ref().filter(|d| d.device == x.id) {
        for (k, v) in &d.held {
            if let Some(m) = vals.iter_mut().find(|m| m.0 == k) {
                m.1 = *v;
            }
        }
    }
    let get = |k: &str| vals.iter().find(|m| m.0 == k).map_or(0.0, |m| m.1);
    let inner = r.shrink(2.0);
    if vals.len() > 2 {
        let (a, b) = (get("loopStart") as f32, get("loopEnd") as f32);
        p.rect_filled(
            Rect::from_min_max(
                pos2(inner.min.x + a * inner.width(), inner.min.y),
                pos2(inner.min.x + b * inner.width(), inner.max.y),
            ),
            CornerRadius::ZERO,
            t::FACE_LOOP,
        );
    }
    let peaks = if media.is_empty() {
        None
    } else {
        f.peaks(x.song, &media)
    };
    match &peaks {
        Some(pk) => {
            let (a, b) = (get("start") as f32, get("end") as f32);
            let cols = inner.width().max(1.0) as usize;
            let per = pk.frames as f64 / cols as f64;
            let lv = pk.level_for(per);
            let mid = inner.center().y;
            let half = inner.height() / 2.0 - 2.0;
            for c in 0..cols {
                let (lo, hi) = pk.span(lv, 0, c as f64 * per, (c + 1) as f64 * per);
                let fx = c as f32 / cols as f32;
                let col = if fx >= a && fx <= b {
                    t::FACE_CYAN
                } else {
                    t::FACE_WAVE_OUT
                };
                let px = inner.min.x + c as f32 + 0.5;
                p.line_segment(
                    [
                        pos2(px, mid - hi.max(0.0) * half),
                        pos2(px, mid - lo.min(0.0) * half + 0.5),
                    ],
                    Stroke::new(1.0, if x.on { col } else { t::FACE_OFF }),
                );
            }
        }
        None => {
            p.text(
                inner.center(),
                Align2::CENTER_CENTER,
                if media.is_empty() {
                    "Drop audio here"
                } else {
                    "Loading…"
                },
                t::small(),
                t::QUIET,
            );
        }
    }
    if media.is_empty() {
        return;
    }
    for (k, v, bottom) in &vals {
        let px = inner.min.x + *v as f32 * inner.width();
        let c = if *bottom { t::FACE_AMBER } else { t::TEXT };
        p.vline(px, inner.y_range(), Stroke::new(1.5, c));
        let dir = if k.ends_with("nd") { -7.0 } else { 7.0 };
        let (y0, y1) = if *bottom {
            (inner.max.y, inner.max.y - 8.0)
        } else {
            (inner.min.y, inner.min.y + 8.0)
        };
        p.add(Shape::convex_polygon(
            vec![pos2(px, y0), pos2(px + dir, y0), pos2(px, y1)],
            c,
            Stroke::NONE,
        ));
    }
    // Drag a marker: the nearest within 8 points, the loop's ones by the lower half.
    let resp = ui.interact(inner, Id::unique(("sample-face", x.id)), Sense::drag());
    let resp =
        resp.on_hover_text("Drag the markers: start and end at the top, the loop's at the bottom");
    if !x.enabled {
        return;
    }
    if resp.drag_started() {
        if let Some(at) = resp.interact_pointer_pos() {
            let lower = at.y > inner.center().y;
            let best = vals
                .iter()
                .map(|(k, v, bottom)| {
                    let d = (inner.min.x + *v as f32 * inner.width() - at.x).abs()
                        - if *bottom == lower { 0.5 } else { 0.0 };
                    (*k, d)
                })
                .filter(|(_, d)| *d < 8.0)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((k, _)) = best {
                f.drag = Some(Drag {
                    device: x.id.to_string(),
                    part: Part::Marker(k),
                    held: Vec::new(),
                });
            }
        }
    }
    if resp.dragged() {
        if let (Some(d), Some(at)) = (
            f.drag.as_mut().filter(|d| d.device == x.id),
            resp.interact_pointer_pos(),
        ) {
            if let Part::Marker(k) = d.part {
                let v = marker_bound(k, ((at.x - inner.min.x) / inner.width()) as f64, &vals);
                d.held = vec![(k.to_string(), v)];
                out.push(Out::Live(k.to_string(), v));
            }
        }
    }
    if resp.drag_stopped() {
        if let Some(d) = f.drag.take().filter(|d| d.device == x.id) {
            let label = match d.part {
                Part::Marker(k) if k.starts_with("loop") => "Loop",
                _ => "Sample start/end",
            };
            let pairs: Vec<(&str, Value)> = d
                .held
                .iter()
                .map(|(k, v)| (k.as_str(), Value::Num(*v)))
                .collect();
            let ch = spec::changes(x.device, &pairs);
            if !ch.is_empty() {
                out.push(Out::Set(ch, label.into()));
            }
            for (k, _) in d.held {
                out.push(Out::EndLive(k));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_has_room_and_eq_eight_shows_one_band() {
        for k in [
            "eq8",
            "comp",
            "gate",
            "glue",
            "limiter",
            "spectrum",
            "utility",
            "wavetable",
            "sampler",
            "drumSampler",
            "synth",
            "drift",
            "fm",
            "echo",
            "hybrid",
        ] {
            assert!(width(k) > 0.0, "{k}");
        }
        assert_eq!(width("chorus"), 0.0);
        let sp = spec::spec("eq8");
        let shown = shown_controls("eq8", &sp, 2);
        let keys: Vec<&str> = shown.iter().map(|&i| sp.controls[i].key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "output",
                "bands.2.on",
                "bands.2.type",
                "bands.2.freq",
                "bands.2.gain",
                "bands.2.q"
            ]
        );
        assert_eq!(cell_count("eq8", sp.controls.len()), 6);
        assert_eq!(
            shown_controls("chorus", &spec::spec("chorus"), 0).len(),
            spec::spec("chorus").controls.len()
        );
    }

    #[test]
    fn a_dot_dragged_sets_frequency_and_gain() {
        let r = Rect::from_min_size(Pos2::ZERO, vec2(300.0, 100.0));
        let (fq, g) = band_at(r, pos2(150.0, 25.0), false, 0.0);
        assert_eq!(fq, 632.0);
        assert_eq!(g, 7.5);
        // A cut keeps its gain; the edges clamp.
        assert_eq!(band_at(r, pos2(-50.0, 0.0), true, 3.0), (20.0, 3.0));
        assert_eq!(band_at(r, pos2(300.0, 500.0), false, 0.0).1, -15.0);
    }

    #[test]
    fn markers_stay_inside_their_partners() {
        let vals = vec![
            ("start", 0.2, false),
            ("end", 0.6, false),
            ("loopStart", 0.3, true),
            ("loopEnd", 0.5, true),
        ];
        assert_eq!(marker_bound("start", 0.9, &vals), 0.599);
        assert_eq!(marker_bound("end", 0.1, &vals), 0.201);
        assert_eq!(marker_bound("loopEnd", 0.2, &vals), 0.301);
        assert_eq!(marker_bound("start", -1.0, &vals), 0.0);
    }

    #[test]
    fn meters_fall_back_and_read_by_owner() {
        let mut f = Faces::default();
        let m = Meters {
            tracks: vec![0.5, 0.0],
            reductions: vec![6.0, 0.0],
            returns: vec![0.25],
            master: [1.0, 0.5],
            master_reductions: [3.0, 2.0],
            loudness: [0.0; 3],
            power: None,
        };
        f.feed(&m);
        assert_eq!(f.reduction(0, "comp"), 6.0);
        assert_eq!(f.reduction(0, "limiter"), 0.0);
        assert_eq!(f.reduction(MASTER_LANE, "glue"), 3.0);
        assert_eq!(f.reduction(MASTER_LANE, "limiter"), 2.0);
        assert_eq!(f.reduction(RETURN_LANE, "comp"), 0.0);
        assert_eq!(f.level(RETURN_LANE), 0.25);
        assert!(f.sounding());
        f.feed(&Meters {
            reductions: vec![0.0, 0.0],
            ..Meters::default()
        });
        assert_eq!(f.reduction(0, "comp"), 5.25);
        for _ in 0..60 {
            f.feed(&Meters::default());
        }
        assert!(!f.sounding());
    }
}
