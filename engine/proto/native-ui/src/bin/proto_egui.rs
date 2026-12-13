//! The arrangement view of a 500-track song in egui (immediate mode, on wgpu): every frame is
//! laid out and painted from the song, only what is on screen. Plays the shared script once,
//! writes its report and closes (`--hold` keeps it open, looping).

// Visible lanes are a range of track indices: indexing reads plainer than skip/take here.
#![allow(clippy::needless_range_loop)]

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use ripple_ui_proto::*;
use std::time::{Duration, Instant};

struct App {
    song: Vec<Track>,
    run: Run,
    reported: bool,
}

fn rgb(c: [u8; 3], a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], a)
}

const LANE: Color32 = Color32::from_rgb(0x10, 0x12, 0x18);
const LANE_ALT: Color32 = Color32::from_rgb(0x0d, 0x0f, 0x14);
const RULER: Color32 = Color32::from_rgb(0x0b, 0x0c, 0x10);
const HEAD: Color32 = Color32::from_rgb(0x16, 0x19, 0x21);
const TEXT: Color32 = Color32::from_rgb(0xc9, 0xcf, 0xdb);
const QUIET: Color32 = Color32::from_rgb(0x5b, 0x60, 0x70);
const PLAYHEAD: Color32 = Color32::from_rgb(0x46, 0xd1, 0xe0);

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if let Some(cpu) = frame.info().cpu_usage {
            if self.run.step > 0 {
                self.run.add_work(Duration::from_secs_f32(cpu));
            }
        }
        let step = match self.run.frame() {
            Some(s) => s,
            None => {
                if !self.reported {
                    self.reported = true;
                    let r = ui.ctx().content_rect();
                    write_report(&self.run.report(
                        r.width(),
                        r.height(),
                        ui.ctx().pixels_per_point(),
                    ));
                    if !hold() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }
                }
                self.run = Run::new("egui", Duration::ZERO);
                self.run.frame().unwrap_or(0)
            }
        };
        let window = ui.max_rect();
        let p = ui.painter();
        let chrome =
            Rect::from_min_max(window.min, Pos2::new(window.max.x, window.min.y + CHROME_H));
        p.rect_filled(chrome, 0, Color32::from_rgb(0x0b, 0x0c, 0x10));
        p.text(
            chrome.left_center() + Vec2::new(16.0, 0.0),
            Align2::LEFT_CENTER,
            "Ripple UI prototype (egui)",
            FontId::proportional(13.0),
            QUIET,
        );
        let full = Rect::from_min_max(Pos2::new(window.min.x, window.min.y + CHROME_H), window.max);
        let v = view_at(step, full.height());
        draw(p, full, &self.song, &v, step);
        ui.ctx().request_repaint();
    }
}

fn draw(p: &egui::Painter, full: Rect, song: &[Track], v: &ViewAt, step: usize) {
    let small = FontId::proportional(11.0);
    let name_font = FontId::proportional(12.5);
    let tl = Rect::from_min_max(
        Pos2::new(full.min.x + HEAD_W, full.min.y + RULER_H),
        full.max,
    );
    let x_of = |b: f32| tl.min.x + (b - v.scroll_x) * v.ppb;
    let first = (v.scroll_y / TRACK_H).floor().max(0.0) as usize;
    let last = (((v.scroll_y + tl.height()) / TRACK_H).ceil() as usize).min(TRACKS);
    let b0 = v.scroll_x.floor().max(0.0);
    let b1 = v.scroll_x + tl.width() / v.ppb;

    // Lanes and the grid.
    for l in first..last {
        let y = tl.min.y + l as f32 * TRACK_H - v.scroll_y;
        let r = Rect::from_min_size(Pos2::new(tl.min.x, y), Vec2::new(tl.width(), TRACK_H));
        p.rect_filled(r, 0, if l % 2 == 0 { LANE } else { LANE_ALT });
    }
    let beat_px = v.ppb;
    let every = if beat_px >= 12.0 { 1.0 } else { 4.0 };
    let mut b = (b0 / every).floor() * every;
    while b <= b1 {
        let bar = (b as i64) % 4 == 0;
        let a = if bar { 26 } else { 10 };
        p.vline(
            x_of(b),
            tl.y_range(),
            Stroke::new(1.0, Color32::from_white_alpha(a)),
        );
        b += every;
    }

    // Clips, with their notes.
    let clip_clip = p.with_clip_rect(tl);
    for l in first..last {
        let t = &song[l];
        let y = tl.min.y + l as f32 * TRACK_H - v.scroll_y;
        for c in &t.clips {
            if c.at + c.len < v.scroll_x || c.at > b1 {
                continue;
            }
            let x0 = x_of(c.at);
            let x1 = x_of(c.at + c.len);
            let body = Rect::from_min_max(Pos2::new(x0, y + 2.0), Pos2::new(x1, y + TRACK_H - 2.0));
            clip_clip.rect_filled(body, 3, rgb(t.colour, 60));
            let bar = Rect::from_min_max(body.min, Pos2::new(x1, y + 18.0));
            clip_clip.rect_filled(bar, 3, rgb(t.colour, 200));
            if x1 - x0 > 48.0 {
                clip_clip.text(
                    Pos2::new(x0.max(tl.min.x) + 4.0, y + 10.0),
                    Align2::LEFT_CENTER,
                    &c.name,
                    small.clone(),
                    Color32::BLACK,
                );
            }
            let span = (c.hi - c.lo).max(1) as f32;
            let nh = ((TRACK_H - 24.0) / (span + 1.0)).max(1.5);
            for n in &c.notes {
                let nx0 = x_of(c.at + n.t);
                let nx1 = x_of(c.at + n.t + n.d);
                if nx1 < tl.min.x || nx0 > tl.max.x {
                    continue;
                }
                let ny = y + 20.0 + (c.hi - n.p) as f32 / span * (TRACK_H - 26.0 - nh);
                clip_clip.rect_filled(
                    Rect::from_min_max(Pos2::new(nx0, ny), Pos2::new(nx1.max(nx0 + 1.0), ny + nh)),
                    0,
                    rgb(t.colour, 230),
                );
            }
        }
    }

    // Ruler with bar numbers.
    let ruler = Rect::from_min_max(
        Pos2::new(tl.min.x, full.min.y),
        Pos2::new(full.max.x, tl.min.y),
    );
    p.rect_filled(ruler, 0, RULER);
    let bars_every = ((48.0 / (4.0 * v.ppb)).ceil().max(1.0)) as i64;
    let mut bar = (b0 / 4.0).floor() as i64;
    while (bar as f32) * 4.0 <= b1 {
        let x = x_of(bar as f32 * 4.0);
        if bar % bars_every == 0 && bar >= 0 && x >= tl.min.x {
            p.text(
                Pos2::new(x + 3.0, full.min.y + 20.0),
                Align2::LEFT_CENTER,
                format!("{}", bar + 1),
                small.clone(),
                QUIET,
            );
            p.vline(x, full.min.y + 30.0..=tl.min.y, Stroke::new(1.0, QUIET));
        }
        bar += 1;
    }

    // Track heads: name, mute / solo / arm, volume and a meter.
    let heads = Rect::from_min_max(
        Pos2::new(full.min.x, tl.min.y),
        Pos2::new(tl.min.x, full.max.y),
    );
    p.rect_filled(heads, 0, HEAD);
    let hp = p.with_clip_rect(heads);
    for l in first..last {
        let t = &song[l];
        let y = tl.min.y + l as f32 * TRACK_H - v.scroll_y;
        hp.rect_filled(
            Rect::from_min_size(Pos2::new(heads.min.x, y), Vec2::new(4.0, TRACK_H - 1.0)),
            0,
            rgb(t.colour, 255),
        );
        hp.hline(
            heads.x_range(),
            y + TRACK_H - 0.5,
            Stroke::new(1.0, Color32::from_rgb(0x1d, 0x21, 0x2b)),
        );
        hp.text(
            Pos2::new(heads.min.x + 12.0, y + 14.0),
            Align2::LEFT_CENTER,
            &t.name,
            name_font.clone(),
            TEXT,
        );
        for (i, (label, on, col)) in [
            ("M", t.mute, [0xf5, 0xe6, 0x63]),
            ("S", t.solo, [0x46, 0xd1, 0xe0]),
            ("R", t.arm, [0xff, 0x4d, 0x5e]),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_size(
                Pos2::new(heads.min.x + 12.0 + i as f32 * 24.0, y + 28.0),
                Vec2::new(20.0, 18.0),
            );
            hp.rect_filled(
                r,
                3,
                if on {
                    rgb(col, 255)
                } else {
                    Color32::from_rgb(0x22, 0x26, 0x30)
                },
            );
            hp.text(
                r.center(),
                Align2::CENTER_CENTER,
                label,
                small.clone(),
                if on { Color32::BLACK } else { TEXT },
            );
        }
        let vol = Rect::from_min_size(
            Pos2::new(heads.min.x + 92.0, y + 33.0),
            Vec2::new(110.0, 8.0),
        );
        hp.rect_filled(vol, 2, Color32::from_rgb(0x22, 0x26, 0x30));
        hp.rect_filled(
            Rect::from_min_size(vol.min, Vec2::new(110.0 * t.volume, 8.0)),
            2,
            QUIET,
        );
        let m = meter_at(step, l);
        let meter = Rect::from_min_size(
            Pos2::new(heads.min.x + 12.0, y + 54.0),
            Vec2::new(190.0 * m, 4.0),
        );
        hp.rect_filled(meter, 0, Color32::from_rgb(0x7c, 0xd9, 0x92));
        hp.text(
            Pos2::new(heads.max.x - 8.0, y + 14.0),
            Align2::RIGHT_CENTER,
            format!("{:.1} dB", 20.0 * t.volume.log10()),
            small.clone(),
            QUIET,
        );
    }

    // The playhead.
    let px = x_of(v.playhead);
    if px >= tl.min.x && px <= tl.max.x {
        p.vline(px, full.min.y..=full.max.y, Stroke::new(1.0, PLAYHEAD));
    }
}

fn main() -> eframe::Result {
    let t = Instant::now();
    let song = song();
    let build = t.elapsed();
    let mut wgpu_options = eframe::WgpuConfiguration::default();
    wgpu_options.surface.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1600.0, 900.0])
            .with_title("Ripple UI prototype: egui"),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        ..Default::default()
    };
    eframe::run_native(
        "ripple-ui-proto-egui",
        options,
        Box::new(move |_cc| {
            Ok(Box::new(App {
                song,
                run: Run::new("egui", build),
                reported: false,
            }))
        }),
    )
}
