//! The clips' colours: today's timeline's (`app/web/lite/timeline.js`, its `C` table and
//! `clipRects`/`drawNotes` shading), next to the design tokens they share (`crate::tokens`).
//! A clip's own colour is its track's.

use egui::Color32;

use crate::tokens;

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    // Premultiplied, as egui keeps colours.
    let k = a;
    Color32::from_rgba_premultiplied(
        (r as f32 * k) as u8,
        (g as f32 * k) as u8,
        (b as f32 * k) as u8,
        (a * 255.0) as u8,
    )
}

/// A clip on a track that isn't heard (muted, or another soloed): its colours at this alpha.
pub const INAUDIBLE: f32 = 0.35;
/// A clip being dragged, drawn where it would land.
pub const GHOST: f32 = 0.75;
/// The body under a recording not yet read (no waveform), and a MIDI clip's.
pub const PLAIN_AUDIO: f32 = 0.3;
pub const PLAIN_MIDI: f32 = 0.55;
/// The waveform's ground: the clip's colour this dark; its shape: the colour, a little lighter.
pub const WAVE_GROUND: f32 = 0.28;
pub const WAVE_LIGHTEN: f32 = 0.15;

/// The selection's outline (`C.select`) and handles (`C.handle`).
pub const SELECT: Color32 = rgba(255, 255, 255, 0.9);
pub const HANDLE: Color32 = rgba(255, 255, 255, 0.95);
/// What a fade quiets is shaded (`C.fade`); its curve drawn over it.
pub const FADE_SHADE: Color32 = rgba(0, 0, 0, 0.35);
pub const FADE_LINE: Color32 = rgba(255, 255, 255, 0.55);
/// A crossfade (`C.xfade`, `C.xfadeBg`).
pub const XFADE: Color32 = rgba(255, 207, 90, 0.85);
pub const XFADE_BG: Color32 = rgba(0, 0, 0, 0.3);
/// Warp markers (`C.warp`, `C.warpLine`, `C.warpHot`).
pub const WARP: Color32 = rgba(245, 197, 66, 0.95);
pub const WARP_LINE: Color32 = rgba(245, 197, 66, 0.55);
pub const WARP_HOT: Color32 = rgba(255, 255, 255, 0.95);
/// A MIDI note in the preview (drawNotes: near black on the clip's colour).
pub const NOTE: Color32 = Color32::from_rgb(5, 8, 13);
/// A clip's name on its header (`rgba(0,0,0,0.85)`).
pub const NAME: Color32 = rgba(0, 0, 0, 0.85);
/// A frozen track's clips: an icy hatch over them (Live greys and stripes frozen clips).
pub const FROZEN_HATCH: Color32 = rgba(200, 236, 255, 0.22);
pub const FROZEN_TINT: Color32 = rgba(150, 200, 230, 0.12);
/// Past full scale (gain pushing a peak over the body's edge): the edge drawn red.
pub const CLIPPING: Color32 = tokens::RECORD;
/// Take lanes: each take dim, what the comp plays from it bright (drawTakes).
pub const TAKE_DIM: f32 = 0.32;
pub const TAKE_DIM_OFF: f32 = 0.15;
pub const TAKE_LANE: Color32 = Color32::from_rgb(0x0a, 0x0b, 0x0f);
pub const TAKE_LANE_ALT: Color32 = Color32::from_rgb(0x0c, 0x0d, 0x12);

/// `c` at alpha `a`.
pub fn alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// `c` scaled toward black by `k` (0 black, 1 itself), alpha kept.
pub fn darken(c: Color32, k: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let f = |x: u8| (x as f32 * k).round() as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), a)
}

/// `c` mixed toward white by `k`, alpha kept.
pub fn lighten(c: Color32, k: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let f = |x: u8| (x as f32 + (255.0 - x as f32) * k).round() as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_colours() {
        let c = Color32::from_rgb(100, 200, 50);
        assert_eq!(darken(c, 0.5), Color32::from_rgb(50, 100, 25));
        assert_eq!(lighten(Color32::BLACK, 1.0), Color32::WHITE);
        assert_eq!(alpha(c, 0.5).a(), 128);
        assert_eq!(SELECT.a(), 229);
    }
}
