//! The design tokens: one set of colours, sizes and type that every widget draws with, taken
//! from today's look (`app/web/lite/lite.css`: its `:root` variables and the colours its rules
//! use most). A widget never names a colour of its own; it asks for a token.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, Vec2};

/// `--bg`: the window behind everything.
pub const BG: Color32 = Color32::from_rgb(0x0b, 0x0c, 0x10);
/// `--panel`: the top bar, the track heads.
pub const PANEL: Color32 = Color32::from_rgb(0x12, 0x14, 0x1a);
/// `--panel-2`: buttons, raised fields.
pub const PANEL_2: Color32 = Color32::from_rgb(0x18, 0x1b, 0x23);
/// The sunken fields (selects, the palette's list): lite.css `#0d0f14`.
pub const SUNKEN: Color32 = Color32::from_rgb(0x0d, 0x0f, 0x14);
/// `--line`: borders and separators.
pub const LINE: Color32 = Color32::from_rgb(0x22, 0x26, 0x2f);
/// A border under the pointer (`button:hover`).
pub const LINE_HOVER: Color32 = Color32::from_rgb(0x3a, 0x40, 0x50);
/// `--text`.
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xea, 0xf0);
/// `--muted`: secondary text, readouts' units.
pub const MUTED: Color32 = Color32::from_rgb(0x8a, 0x90, 0xa0);
/// The quietest text (disabled commands, hints): lite.css `#5b6070`.
pub const QUIET: Color32 = Color32::from_rgb(0x5b, 0x60, 0x70);
/// `--accent`: the playhead, focus, what is on.
pub const ACCENT: Color32 = Color32::from_rgb(0x46, 0xd1, 0xe0);
/// Text on the accent (`button.on`).
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x03, 0x13, 0x16);
/// Record and errors (lite.css `#ff4d5e`).
pub const RECORD: Color32 = Color32::from_rgb(0xff, 0x4d, 0x5e);
/// Mute (lite.css `#f5e663`) and solo (the accent's blue, `#46b3ff`).
pub const MUTE: Color32 = Color32::from_rgb(0xf5, 0xe6, 0x63);
pub const SOLO: Color32 = Color32::from_rgb(0x46, 0xb3, 0xff);
/// A selected row: the accent, faint.
pub const SELECTED: Color32 = Color32::from_rgba_premultiplied(0x0b, 0x22, 0x25, 0xff);

/// `--bar-h`: the top bar.
pub const BAR_H: f32 = 52.0;
/// `--head-w`: the track heads' width.
pub const HEAD_W: f32 = 208.0;
/// `--track-h`: a track's height.
pub const TRACK_H: f32 = 72.0;
/// The smallest a track is drawn (folded rows, zoomed out).
pub const TRACK_H_MIN: f32 = 22.0;
/// How far in a group's tracks are drawn, per level.
pub const INDENT: f32 = 14.0;
/// The colour strip at a track head's left edge.
pub const STRIP_W: f32 = 4.0;
/// Corner radii: buttons (7 px), fields (6 px), small chips (3 px).
pub const RADIUS: u8 = 7;
pub const RADIUS_FIELD: u8 = 6;
pub const RADIUS_CHIP: u8 = 3;
/// `.bar`'s gap and padding.
pub const GAP: f32 = 12.0;
pub const PAD: f32 = 14.0;

/// The body text (13 px system UI), the readouts (15 px monospace) and small labels (11 px).
pub fn body() -> FontId {
    FontId::new(13.0, FontFamily::Proportional)
}
pub fn readout() -> FontId {
    FontId::new(15.0, FontFamily::Monospace)
}
pub fn small() -> FontId {
    FontId::new(11.0, FontFamily::Proportional)
}

/// A colour from the song (`#rrggbb` or `#rgb`, as tracks save theirs); None if it isn't one.
pub fn parse_hex(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    let digit = |i: usize, n: usize| u8::from_str_radix(h.get(i..i + n)?, 16).ok();
    match h.len() {
        6 => Some(Color32::from_rgb(digit(0, 2)?, digit(2, 2)?, digit(4, 2)?)),
        3 => {
            let d = |i| digit(i, 1).map(|x| x * 17);
            Some(Color32::from_rgb(d(0)?, d(1)?, d(2)?))
        }
        _ => None,
    }
}

/// Puts the tokens into egui's style: every built-in widget (buttons, fields, the palette's
/// list) then draws in today's look.
pub fn apply(ctx: &egui::Context) {
    use egui::TextStyle;
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, small()),
            (TextStyle::Body, body()),
            (TextStyle::Button, body()),
            (
                TextStyle::Heading,
                FontId::new(17.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.item_spacing = Vec2::new(6.0, 6.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.window_margin = Margin::same(PAD as i8);
        style.spacing.interact_size.y = 28.0;
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = SUNKEN;
        v.faint_bg_color = PANEL_2;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(10);
        v.override_text_color = Some(TEXT);
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = SELECTED;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.text_cursor.stroke = Stroke::new(2.0, ACCENT);
        let w = &mut v.widgets;
        for (state, border) in [
            (&mut w.noninteractive, LINE),
            (&mut w.inactive, LINE),
            (&mut w.hovered, LINE_HOVER),
            (&mut w.active, ACCENT),
            (&mut w.open, LINE_HOVER),
        ] {
            state.bg_fill = PANEL_2;
            state.weak_bg_fill = PANEL_2;
            state.bg_stroke = Stroke::new(1.0, border);
            state.corner_radius = CornerRadius::same(RADIUS);
            state.fg_stroke = Stroke::new(1.0, TEXT);
            state.expansion = 0.0;
        }
        w.noninteractive.weak_bg_fill = PANEL;
        w.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_songs_colours() {
        assert_eq!(parse_hex("#46d1e0"), Some(ACCENT));
        assert_eq!(parse_hex("#fff"), Some(Color32::WHITE));
        assert_eq!(parse_hex("46d1e0"), None);
        assert_eq!(parse_hex("#46d1e"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
    }
}
