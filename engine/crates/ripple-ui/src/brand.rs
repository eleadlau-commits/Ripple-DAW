//! The Ripple Workspace logo (N7d) from `app/web/brand`, as the page's top bar shows it: the
//! wordmark, or only the mark when the bar is short of room (layout.js's "tight" logo). The
//! SVGs' paths (M, L, H, V, Q, Z) are filled here at the screen's pixel size (non-zero rule,
//! 4×4 samples a pixel) into a texture once, so the logo is crisp at any scaling with no image
//! decoder. The pane's blur is drawn as a plain 72% copy.

use egui::{Color32, ColorImage, Pos2, Rect, Response, Sense, TextureHandle, Ui, Vec2};

const WORDMARK: &str =
    include_str!("../../../../app/web/brand/ripple-workspace-wordmark-light.svg");
const MARK: &str = include_str!("../../../../app/web/brand/ripple-workspace-mark-light.svg");

/// The wordmark's and the mark's size in the bar (points): the page's 100 × 44 image, and its
/// tight mark (lite.css: 34 px).
pub const WORDMARK_W: f32 = 100.0;
pub const MARK_W: f32 = 34.0;
pub const LOGO_H: f32 = 44.0;

type Poly = Vec<(f32, f32)>;

/// A path's outlines (each closed), its curves flattened.
pub fn parse_path(d: &str) -> Vec<Poly> {
    let mut out: Vec<Poly> = Vec::new();
    let mut cur: Poly = Vec::new();
    let mut nums: Vec<f32> = Vec::new();
    let mut cmd = ' ';
    let mut pos = (0.0f32, 0.0f32);
    let mut start = pos;
    let flush = |cmd: char,
                 nums: &mut Vec<f32>,
                 cur: &mut Poly,
                 out: &mut Vec<Poly>,
                 pos: &mut (f32, f32),
                 start: &mut (f32, f32)| {
        match cmd {
            'M' => {
                for (i, c) in nums.chunks(2).enumerate() {
                    if c.len() < 2 {
                        break;
                    }
                    if i == 0 {
                        if cur.len() > 2 {
                            out.push(std::mem::take(cur));
                        }
                        cur.clear();
                        *start = (c[0], c[1]);
                    }
                    *pos = (c[0], c[1]);
                    cur.push(*pos);
                }
            }
            'L' => {
                for c in nums.chunks(2) {
                    if c.len() == 2 {
                        *pos = (c[0], c[1]);
                        cur.push(*pos);
                    }
                }
            }
            'H' => {
                for &x in nums.iter() {
                    pos.0 = x;
                    cur.push(*pos);
                }
            }
            'V' => {
                for &y in nums.iter() {
                    pos.1 = y;
                    cur.push(*pos);
                }
            }
            'Q' => {
                for c in nums.chunks(4) {
                    if c.len() < 4 {
                        break;
                    }
                    let p0 = *pos;
                    for k in 1..=8 {
                        let t = k as f32 / 8.0;
                        let u = 1.0 - t;
                        cur.push((
                            u * u * p0.0 + 2.0 * u * t * c[0] + t * t * c[2],
                            u * u * p0.1 + 2.0 * u * t * c[1] + t * t * c[3],
                        ));
                    }
                    *pos = (c[2], c[3]);
                }
            }
            'Z' => {
                if cur.len() > 2 {
                    out.push(std::mem::take(cur));
                }
                cur.clear();
                *pos = *start;
            }
            _ => {}
        }
        nums.clear();
    };
    let mut token = String::new();
    let push_num = |token: &mut String, nums: &mut Vec<f32>| {
        if !token.is_empty() {
            if let Ok(v) = token.parse() {
                nums.push(v);
            }
            token.clear();
        }
    };
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() && ch != 'e' && ch != 'E' {
            push_num(&mut token, &mut nums);
            flush(cmd, &mut nums, &mut cur, &mut out, &mut pos, &mut start);
            cmd = ch;
            if ch == 'Z' || ch == 'z' {
                flush('Z', &mut nums, &mut cur, &mut out, &mut pos, &mut start);
                cmd = ' ';
            }
        } else if ch == '-' && !token.is_empty() && !token.ends_with(['e', 'E']) {
            push_num(&mut token, &mut nums);
            token.push(ch);
        } else if ch == ' ' || ch == ',' || ch == '\n' {
            push_num(&mut token, &mut nums);
        } else {
            token.push(ch);
        }
    }
    push_num(&mut token, &mut nums);
    flush(cmd, &mut nums, &mut cur, &mut out, &mut pos, &mut start);
    if cur.len() > 2 {
        out.push(cur);
    }
    out
}

/// Every `d="..."` of the SVG's paths, in order.
fn paths_of(svg: &str) -> Vec<&str> {
    svg.split("<path d=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .collect()
}

/// One layer to fill: its outlines (or a rectangle), opacity, a shift and a clip in x.
struct Layer {
    polys: Vec<Poly>,
    alpha: f32,
    dx: f32,
    clip_x: (f32, f32),
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Poly {
    vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

const ALL: (f32, f32) = (f32::NEG_INFINITY, f32::INFINITY);

/// The wordmark's layers (its SVG: the R past the pane, the R seen through it, the other
/// letters, the pane's glass and edges, "workspace").
fn wordmark_layers() -> (Rect, Vec<Layer>) {
    let p = paths_of(WORDMARK);
    let get = |i: usize| p.get(i).map(|d| parse_path(d)).unwrap_or_default();
    let (y0, h) = (-1000.0, 1060.0);
    let layers = vec![
        Layer {
            polys: get(1),
            alpha: 1.0,
            dx: 0.0,
            clip_x: (380.0, f32::INFINITY),
        },
        Layer {
            polys: get(2),
            alpha: 1.0,
            dx: 0.0,
            clip_x: ALL,
        },
        Layer {
            polys: get(3),
            alpha: 0.72,
            dx: 70.0,
            clip_x: (20.0, 380.0),
        },
        Layer {
            polys: vec![rect(20.0, y0, 360.0, h)],
            alpha: 0.035,
            dx: 0.0,
            clip_x: ALL,
        },
        Layer {
            polys: vec![rect(20.0, y0, 16.0, h)],
            alpha: 0.6,
            dx: 0.0,
            clip_x: ALL,
        },
        Layer {
            polys: vec![rect(364.0, y0, 12.0, h)],
            alpha: 0.14,
            dx: 0.0,
            clip_x: ALL,
        },
        Layer {
            polys: get(4),
            alpha: 0.72,
            dx: 0.0,
            clip_x: ALL,
        },
    ];
    (
        Rect::from_min_size(egui::pos2(-40.0, -1000.0), Vec2::new(3402.0, 1500.0)),
        layers,
    )
}

/// The mark's layers (four bars, the pane and its glass and edges).
fn mark_layers() -> (Rect, Vec<Layer>) {
    let p = paths_of(MARK);
    let bars = p.first().map(|d| parse_path(d)).unwrap_or_default();
    let (y0, h) = (-582.687, 652.687);
    let layers = vec![
        Layer {
            polys: bars,
            alpha: 1.0,
            dx: 0.0,
            clip_x: ALL,
        },
        Layer {
            polys: vec![rect(70.0, -512.687, 124.0, 512.687)],
            alpha: 0.72,
            dx: 0.0,
            clip_x: (-40.0, 190.0),
        },
        Layer {
            polys: vec![rect(-40.0, y0, 230.0, h)],
            alpha: 0.035,
            dx: 0.0,
            clip_x: ALL,
        },
        Layer {
            polys: vec![rect(-40.0, y0, 14.0, h)],
            alpha: 0.6,
            dx: 0.0,
            clip_x: ALL,
        },
        Layer {
            polys: vec![rect(176.0, y0, 10.0, h)],
            alpha: 0.14,
            dx: 0.0,
            clip_x: ALL,
        },
    ];
    (
        Rect::from_min_size(egui::pos2(-60.0, -741.642), Vec2::new(1140.0, 1140.0)),
        layers,
    )
}

/// Fills the layers of a view box into a `w` × `h` pixel image (white, its alpha the cover).
fn raster(view: Rect, layers: &[Layer], w: usize, h: usize) -> ColorImage {
    const S: usize = 4;
    let sx = w as f32 / view.width();
    let sy = h as f32 / view.height();
    let s = sx.min(sy);
    // Centred in the image.
    let ox = (w as f32 - view.width() * s) / 2.0;
    let oy = (h as f32 - view.height() * s) / 2.0;
    let mut alpha = vec![0.0f32; w * h];
    let mut cover = vec![0.0f32; w * h];
    for l in layers {
        cover.iter_mut().for_each(|c| *c = 0.0);
        // Edges in pixels: (x0, y0, x1, y1, winding).
        let mut edges: Vec<(f32, f32, f32, f32, i32)> = Vec::new();
        for poly in &l.polys {
            for i in 0..poly.len() {
                let a = poly[i];
                let b = poly[(i + 1) % poly.len()];
                let pa = (
                    (a.0 + l.dx - view.min.x) * s + ox,
                    (a.1 - view.min.y) * s + oy,
                );
                let pb = (
                    (b.0 + l.dx - view.min.x) * s + ox,
                    (b.1 - view.min.y) * s + oy,
                );
                if pa.1 == pb.1 {
                    continue;
                }
                edges.push((pa.0, pa.1, pb.0, pb.1, if pb.1 > pa.1 { 1 } else { -1 }));
            }
        }
        let clip0 = ((l.clip_x.0 - view.min.x) * s + ox).max(0.0);
        let clip1 = ((l.clip_x.1 - view.min.x) * s + ox).min(w as f32);
        let mut xs: Vec<(f32, i32)> = Vec::new();
        for row in 0..h * S {
            let y = (row as f32 + 0.5) / S as f32;
            xs.clear();
            for e in &edges {
                let (ya, yb) = if e.1 < e.3 { (e.1, e.3) } else { (e.3, e.1) };
                if y < ya || y >= yb {
                    continue;
                }
                let t = (y - e.1) / (e.3 - e.1);
                xs.push((e.0 + t * (e.2 - e.0), e.4));
            }
            xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let py = row / S;
            let mut wind = 0;
            for k in 0..xs.len() {
                wind += xs[k].1;
                if wind == 0 || k + 1 >= xs.len() {
                    continue;
                }
                let a = xs[k].0.max(clip0);
                let b = xs[k + 1].0.min(clip1);
                if b <= a {
                    continue;
                }
                // Horizontal cover of [a, b) over the pixels it crosses.
                let (pa, pb) = (a.floor() as usize, (b.ceil() as usize).min(w));
                for px in pa..pb {
                    let lo = a.max(px as f32);
                    let hi = b.min(px as f32 + 1.0);
                    if hi > lo {
                        cover[py * w + px] += (hi - lo) / S as f32;
                    }
                }
            }
        }
        for (a, c) in alpha.iter_mut().zip(&cover) {
            let c = c.min(1.0) * l.alpha;
            *a += c * (1.0 - *a);
        }
    }
    let pixels = alpha
        .iter()
        .map(|a| {
            let v = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
            Color32::from_rgba_premultiplied(v, v, v, v)
        })
        .collect();
    ColorImage::new([w, h], pixels)
}

/// The logo's textures, made at the screen's pixel size.
#[derive(Clone, Default)]
pub struct Logo {
    made: Option<(f32, TextureHandle, TextureHandle)>,
}

impl std::fmt::Debug for Logo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Logo")
    }
}

impl Logo {
    fn textures(&mut self, ctx: &egui::Context) -> (TextureHandle, TextureHandle) {
        let ppp = ctx.pixels_per_point();
        if self.made.as_ref().is_none_or(|m| (m.0 - ppp).abs() > 1e-3) {
            let px = |pt: f32| (pt * ppp).round().max(1.0) as usize;
            let (v, l) = wordmark_layers();
            let word = raster(v, &l, px(WORDMARK_W), px(LOGO_H));
            let (v, l) = mark_layers();
            let mark = raster(v, &l, px(MARK_W), px(LOGO_H));
            let o = egui::TextureOptions::LINEAR;
            self.made = Some((
                ppp,
                ctx.load_texture("ripple-wordmark", word, o),
                ctx.load_texture("ripple-mark", mark, o),
            ));
        }
        let m = self.made.as_ref().expect("made");
        (m.1.clone(), m.2.clone())
    }

    /// The logo (the mark alone when `tight`), a button that opens Settings.
    pub fn show(&mut self, ui: &mut Ui, tight: bool, tint: Color32) -> Response {
        let (word, mark) = self.textures(ui.ctx());
        let w = if tight { MARK_W } else { WORDMARK_W };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, LOGO_H), Sense::click());
        if ui.is_rect_visible(r) {
            let p = ui.painter();
            if resp.hovered() || resp.has_focus() {
                p.rect_filled(
                    r.expand(2.0),
                    egui::CornerRadius::same(crate::tokens::RADIUS),
                    crate::tokens::PANEL_2,
                );
            }
            let tex = if tight { &mark } else { &word };
            p.image(
                tex.id(),
                r,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                tint,
            );
        }
        resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paths_parse_and_fill() {
        let (v, l) = mark_layers();
        assert_eq!(l[0].polys.len(), 4, "four bars");
        let img = raster(v, &l, 34, 44);
        let ink: usize = img.pixels().iter().filter(|p| p.a() > 128).count();
        assert!(ink > 100 && ink < 34 * 44 / 2, "{ink}");
        let (v, l) = wordmark_layers();
        assert!(l[1].polys.len() > 5, "the letters");
        let img = raster(v, &l, 100, 44);
        let ink: usize = img.pixels().iter().filter(|p| p.a() > 128).count();
        assert!(ink > 300, "{ink}");
        // Holes stay open: the inside of the 'e' at the end is clear somewhere.
        assert!(img.pixels().iter().any(|p| p.a() == 0));
    }

    #[test]
    fn numbers_run_together_as_svg_writes_them() {
        let p = parse_path("M0 0L10 0L10 -10ZM1-1H5V-5Z");
        assert_eq!(p.len(), 2);
        assert_eq!(p[0], vec![(0.0, 0.0), (10.0, 0.0), (10.0, -10.0)]);
        assert_eq!(p[1], vec![(1.0, -1.0), (5.0, -1.0), (5.0, -5.0)]);
    }
}
