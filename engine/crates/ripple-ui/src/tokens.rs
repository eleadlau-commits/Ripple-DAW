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

// ---- The arrangement (timeline.js's colours: `C`) ----

/// A lane, every other lane, a group's lane, the selected track's lane, the line between.
pub const LANE: Color32 = Color32::from_rgb(0x10, 0x12, 0x18);
pub const LANE_ALT: Color32 = Color32::from_rgb(0x0d, 0x0f, 0x14);
pub const LANE_GROUP: Color32 = Color32::from_rgb(0x14, 0x18, 0x22);
pub const LANE_SEL: Color32 = Color32::from_rgb(0x16, 0x1a, 0x22);
pub const LANE_SEP: Color32 = Color32::from_rgb(0x1d, 0x21, 0x2b);
/// The grid: a beat's line, a bar's.
pub const GRID_BEAT: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 10);
pub const GRID_BAR: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 26);
/// The ruler and its lines.
pub const RULER: Color32 = Color32::from_rgb(0x0b, 0x0c, 0x10);
pub const RULER_LINE: Color32 = Color32::from_rgb(0x26, 0x2a, 0x33);
/// The loop brace (on, off) and the loop's span over the lanes.
pub const LOOP: Color32 = Color32::from_rgba_unmultiplied_const(0x46, 0xd1, 0xe0, 140);
pub const LOOP_OFF: Color32 = Color32::from_rgba_unmultiplied_const(0x8a, 0x90, 0xa0, 89);
pub const LOOP_LANE: Color32 = Color32::from_rgba_unmultiplied_const(0x46, 0xd1, 0xe0, 9);
/// Sections: a band each (every other one fainter), its mark.
pub const SECTION: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 13);
pub const SECTION_ALT: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 6);
pub const SECTION_MARK: Color32 = Color32::from_rgba_unmultiplied_const(0xf5, 0xe6, 0x63, 230);
/// Section names (timeline.js `#d8dbe4`).
pub const SECTION_TEXT: Color32 = Color32::from_rgb(0xd8, 0xdb, 0xe4);
/// The time selection over the lanes, and in the ruler.
pub const RANGE: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 23);
pub const RANGE_RULER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 71);
/// A clip's name on its header band.
pub const CLIP_NAME: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 217);
/// An armed track's lane.
pub const ARMED_LANE: Color32 = Color32::from_rgba_unmultiplied_const(0xff, 0x4d, 0x5e, 13);
/// The ruler's height, its loop strip and where its sections strip starts (view.js).
/// An automation envelope (timeline.js drawAutomation), one overridden by hand (greyed, as
/// Live's), the lane's name, and the clips stepped back behind it.
pub const AUTO_LINE: Color32 = Color32::from_rgb(0xff, 0x5c, 0x6c);
pub const AUTO_OVERRIDDEN: Color32 = Color32::from_rgb(0x6b, 0x70, 0x7c);
pub const AUTO_LABEL: Color32 = Color32::from_rgba_unmultiplied_const(255, 140, 150, 204);
pub const AUTO_SHADE: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 102);
/// A knob's arc, and its ring when automation moves it.
pub const KNOB: Color32 = Color32::from_rgb(0x8a, 0x90, 0xa0);
/// The monitor switch's lit mode.
/// Play while playing: white, not the accent (21 Dec: the blue flash was too loud; lite.css
/// button.play.on), with its soft glow.
pub const PLAY_ON: Color32 = Color32::from_rgb(0xf4, 0xf6, 0xfa);
pub const ON_PLAY: Color32 = Color32::from_rgb(0x10, 0x13, 0x1a);
pub const PLAY_GLOW: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 71);
/// The Automation Arm while on (lite.css button.auto-arm.on).
pub const ON_RECORD: Color32 = Color32::from_rgb(0x1f, 0x03, 0x06);
pub const MONITOR: Color32 = Color32::from_rgb(0xff, 0xb5, 0x47);

pub const RULER_H: f32 = 50.0;
pub const LOOP_H: f32 = 12.0;
pub const SECTION_Y: f32 = 32.0;
/// The scroll bars' thickness.
pub const SCROLLBAR: f32 = 10.0;

/// `--bar-h`: the top bar.
pub const BAR_H: f32 = 52.0;
/// `--head-w`: the track heads' width.
pub const HEAD_W: f32 = 208.0;
/// `--bin-w`: the Bin's width (N7d).
pub const BIN_W: f32 = 220.0;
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

/// The selection box dragged over empty lanes (timeline.js C.box, C.boxLine).
pub const BOX: Color32 = Color32::from_rgba_unmultiplied_const(0x46, 0xd1, 0xe0, 31);
pub const BOX_LINE: Color32 = Color32::from_rgba_unmultiplied_const(0x46, 0xd1, 0xe0, 204);
/// A crossfade being dragged (its span).
pub const XFADE_DRAG: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 46);
/// Ripple's own menus and popovers (lite.css .br-menu, .loop-pop).
pub const MENU_LINE: Color32 = Color32::from_rgb(0x33, 0x39, 0x49);
pub const MENU_W: f32 = 190.0;
pub const MENU_ITEM_H: f32 = 24.0;
pub const RADIUS_MENU: u8 = 8;

// ---- The clip view (N3, editors/audio) ----

/// The clip view's controls column.
pub const CLIP_VIEW_W: f32 = 330.0;
/// Its ruler over the waveform.
pub const CLIP_RULER_H: f32 = 20.0;
/// A clip envelope's line and points (clipenv.js `#ffcf5a`).
pub const ENVELOPE: Color32 = Color32::from_rgb(0xff, 0xcf, 0x5a);
/// What of the recording the clip doesn't play (before Start, after End): shaded.
pub const OUTSIDE: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 140);
/// The Start and End markers.
pub const CLIP_MARK: Color32 = Color32::from_rgb(0xe8, 0xea, 0xf0);

/// The piano roll (pianoroll.js): rows (white and black keys, in and out of the scale, its
/// root), the folded rows' lines, the keys, its finest grid lines, the shade outside the
/// clip's markers, and the slide and pressure lines drawn on notes.
pub const ROLL_ROW: Color32 = Color32::from_rgb(0x12, 0x14, 0x1a);
pub const ROLL_ROW_BLACK: Color32 = Color32::from_rgb(0x0b, 0x0c, 0x10);
pub const ROLL_ROW_SCALE: Color32 = Color32::from_rgb(0x15, 0x19, 0x22);
pub const ROLL_ROW_OUT: Color32 = Color32::from_rgb(0x0a, 0x0b, 0x0e);
pub const ROLL_ROOT: Color32 = Color32::from_rgba_unmultiplied_const(0x46, 0xd1, 0xe0, 18);
pub const ROLL_FOLD_LINE: Color32 = Color32::from_rgb(0x1a, 0x1d, 0x25);
pub const ROLL_KEY_WHITE: Color32 = Color32::from_rgb(0xd8, 0xdb, 0xe3);
pub const ROLL_KEY_BLACK: Color32 = Color32::from_rgb(0x1d, 0x21, 0x2b);
pub const ROLL_GRID: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 8);
pub const ROLL_OUTSIDE: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 115);
pub const ROLL_SLIDE: Color32 = Color32::from_rgb(0x7c, 0xf2, 0xff);
pub const ROLL_PRESSURE: Color32 = Color32::from_rgb(0xff, 0xd3, 0x6b);

// ---- The Session View (lite.css .session, .slot, .scene) ----

/// A clip playing: its border, ▶, ring and loop bar (#5ee3a1).
pub const SES_PLAY: Color32 = Color32::from_rgb(0x5e, 0xe3, 0xa1);
/// Back to Arrangement lit (a track left the arrangement), "Session" on a head.
pub const SES_BACK: Color32 = Color32::from_rgb(0xff, 0xb5, 0x47);
pub const ON_SES_BACK: Color32 = Color32::from_rgb(0x1a, 0x12, 0x05);
/// An empty slot, and a return's.
pub const SLOT: Color32 = Color32::from_rgb(0x11, 0x13, 0x19);
pub const SLOT_RET: Color32 = Color32::from_rgb(0x0f, 0x11, 0x16);
/// A full slot's ground the track's colour is mixed into.
pub const SLOT_FULL: Color32 = Color32::from_rgb(0x12, 0x14, 0x1a);
pub const SLOT_HOVER: Color32 = Color32::from_rgb(0x2a, 0x2f, 0x3a);
/// A group's head.
pub const SES_GROUP: Color32 = Color32::from_rgb(0x12, 0x15, 0x1d);
/// The grid's rows and columns.
pub const SES_ROW_H: f32 = 30.0;
pub const SES_GAP: f32 = 2.0;
pub const SES_COL_W: f32 = 112.0;
pub const SES_SCENE_W: f32 = 150.0;
pub const SES_TOP_H: f32 = 36.0;
pub const SES_PROPS_H: f32 = 64.0;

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
/// A value box's text (the page's `.knob`: 11 px monospace).
pub fn mono_small() -> FontId {
    FontId::new(11.0, FontFamily::Monospace)
}
/// The track heads' value boxes (N7e, lite.css `.head .knobs .vol` and `.pan`).
pub const HEAD_VOL_W: f32 = 58.0;
pub const HEAD_PAN_W: f32 = 34.0;
pub const HEAD_FIELD_H: f32 = 16.0;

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

// ---- The mixer (N4, `src/mixer/`; lite.css .mixer, .strip, .fader) ----

/// A strip's face, a group's, the master's, a selected one's.
pub const STRIP: Color32 = Color32::from_rgb(0x12, 0x14, 0x1a);
pub const STRIP_GROUP: Color32 = Color32::from_rgb(0x12, 0x15, 0x1d);
pub const STRIP_MASTER: Color32 = Color32::from_rgb(0x10, 0x13, 0x1a);
pub const STRIP_SEL: Color32 = Color32::from_rgb(0x15, 0x19, 0x22);
/// The fader's thumb, and while held or hovered.
pub const FADER_THUMB: Color32 = Color32::from_rgb(0xae, 0xb3, 0xbe);
pub const FADER_THUMB_HOT: Color32 = Color32::from_rgb(0xe0, 0xe3, 0xea);
/// The track activator (lit while the track plays: Live's numbered button), the crossfader's
/// sides and the send's Pre.
pub const ACTIVATOR: Color32 = Color32::from_rgb(0xff, 0xb5, 0x47);
pub const XFADE: Color32 = Color32::from_rgb(0xf2, 0xc1, 0x4e);
/// A strip's corner radius, the gap between strips.
pub const RADIUS_STRIP: u8 = 9;
pub const STRIP_GAP: f32 = 4.0;

/// The fader's scale and the value boxes (9 and 10 px).
pub fn tiny() -> FontId {
    FontId::new(9.0, FontFamily::Monospace)
}
pub fn tiny_mono() -> FontId {
    FontId::new(10.0, FontFamily::Monospace)
}

// ---- MIDI map mode (N6 surfaces; lite.css `--map` and `body.midi-map [data-map]`) ----

/// The map mode's blue (its button, the table's border and title, a mapping's label).
pub const MAP: Color32 = Color32::from_rgb(0x6f, 0x8c, 0xff);
/// A mappable control's tint and outline in map mode.
pub const MAP_FILL: Color32 = Color32::from_rgba_unmultiplied_const(0x6f, 0x8c, 0xff, 41);
pub const MAP_MAPPED: Color32 = Color32::from_rgba_unmultiplied_const(0x6f, 0x8c, 0xff, 87);
pub const MAP_SELECTED: Color32 = Color32::from_rgba_unmultiplied_const(0x6f, 0x8c, 0xff, 128);
pub const MAP_OUTLINE: Color32 = Color32::from_rgba_unmultiplied_const(0x6f, 0x8c, 0xff, 191);

/// A frozen track (lite.css .head.frozen, .frozen-tag): its head's edge and its ❄ tag.
pub const FROZEN_EDGE: Color32 = Color32::from_rgb(0x6f, 0xb6, 0xe0);
pub const FROZEN: Color32 = Color32::from_rgb(0x8f, 0xd0, 0xff);
/// Take lanes under a track (timeline.js takeLane, takeLaneAlt, takeSel, takeSelLine).
pub const TAKE_LANE: Color32 = Color32::from_rgb(0x0a, 0x0b, 0x0f);
pub const TAKE_LANE_ALT: Color32 = Color32::from_rgb(0x0c, 0x0d, 0x12);
pub const TAKE_SEL: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 41);
pub const TAKE_SEL_LINE: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 217);
/// A take lane's height (view.js TAKE_H).
pub const TAKE_H: f32 = 30.0;

// ---- Device faces (N7b, `devices/faces/`; the page's canvas colours in devices*.js) ----

/// A face's grid lines (`#22262f`, as [`LINE`]) and its dimmed curve when off (`#5b6070`).
pub const FACE_GRID: Color32 = LINE;
pub const FACE_OFF: Color32 = QUIET;
/// The faces' curves: amber (Saturator, the oscillators, the bright wavetable frame), violet
/// (Auto Filter), green (echoes, in tune), blue (reverbs), cyan (spectra, waveforms).
pub const FACE_AMBER: Color32 = Color32::from_rgb(0xff, 0xb5, 0x47);
pub const FACE_VIOLET: Color32 = Color32::from_rgb(0xc5, 0x8c, 0xff);
pub const FACE_GREEN: Color32 = Color32::from_rgb(0x5e, 0xe3, 0xa1);
pub const FACE_BLUE: Color32 = Color32::from_rgb(0x7d, 0x8c, 0xff);
pub const FACE_BLUE_HI: Color32 = Color32::from_rgb(0xc9, 0xd0, 0xff);
pub const FACE_CYAN: Color32 = ACCENT;
/// A spectrum's fill and a waveform outside its start..end.
pub const FACE_FILL: Color32 = Color32::from_rgba_unmultiplied_const(0x46, 0xd1, 0xe0, 46);
pub const FACE_WAVE_OUT: Color32 = Color32::from_rgb(0x2a, 0x3a, 0x44);
/// A sampler's loop region.
pub const FACE_LOOP: Color32 = Color32::from_rgba_unmultiplied_const(0xff, 0xb5, 0x47, 31);
/// A gain reduction meter's bar.
pub const FACE_GR: Color32 = Color32::from_rgb(0xff, 0xb5, 0x47);
/// EQ Eight's bands, one colour each.
pub const EQ8_BANDS: [Color32; 8] = [
    Color32::from_rgb(0xff, 0x6b, 0x6b),
    Color32::from_rgb(0xff, 0xb5, 0x47),
    Color32::from_rgb(0xf5, 0xe6, 0x63),
    Color32::from_rgb(0x5e, 0xe3, 0xa1),
    Color32::from_rgb(0x46, 0xd1, 0xe0),
    Color32::from_rgb(0x7d, 0x8c, 0xff),
    Color32::from_rgb(0xb7, 0x7d, 0xff),
    Color32::from_rgb(0xff, 0x7a, 0xc6),
];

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
