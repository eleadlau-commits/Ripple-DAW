//! A grid controller's arithmetic (app/web/lite/grid.js and surfaces/launchpad.js, ported and
//! tested): the programmer layout (a Launchpad's, or any grid's that uses it), the session box,
//! the pads' notes in Note and Drum modes, the palette lights and the Launchpads' mode SysEx.
//! Layout and palette from Novation's public programmer's reference manuals (Launchpad X, Mini
//! MK3, Pro MK3; see THIRD_PARTY.md).
//!
//! Programmer layout: pads are notes 11..88, ten a row from the bottom (row r, column c is note
//! 10r + c); the right-hand column is CCs 19, 29, ... 89 and the top row CCs 91..98. Lights are
//! note-ons (CCs for the side buttons) whose velocity picks a palette colour, on channel 1
//! (steady), 2 (flashing) or 3 (pulsing).

use ripple_bridge::ControlKind;

pub const SIZE: usize = 8;

/// A pad or button pressed (row 0 the top).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Pad {
        col: usize,
        row: usize,
    },
    Scene(usize),
    Nav(Dir),
    /// The top row's mode buttons (CC 95..98).
    Mode(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// grid.js gridPress (and the mode buttons 95..98).
pub fn press_of(kind: ControlKind, number: u8) -> Option<Press> {
    let (r, c) = ((number / 10) as usize, (number % 10) as usize);
    match kind {
        ControlKind::Note if (1..=SIZE).contains(&r) && (1..=SIZE).contains(&c) => {
            Some(Press::Pad {
                col: c - 1,
                row: SIZE - r,
            })
        }
        ControlKind::Cc if c == 9 && (1..=SIZE).contains(&r) => Some(Press::Scene(SIZE - r)),
        ControlKind::Cc if (91..=94).contains(&number) => Some(Press::Nav(
            [Dir::Up, Dir::Down, Dir::Left, Dir::Right][(number - 91) as usize],
        )),
        ControlKind::Cc if (95..=98).contains(&number) => Some(Press::Mode((number - 95) as usize)),
        _ => None,
    }
}

/// grid.js padNote: the note of the pad at `col`, `row`.
pub fn pad_note(col: usize, row: usize) -> u8 {
    (10 * (SIZE - row) + col + 1) as u8
}
/// grid.js sceneCc: the CC of the scene button on `row`.
pub fn scene_cc(row: usize) -> u8 {
    (10 * (SIZE - row) + 9) as u8
}

/// grid.js moveBox: the box (track, scene) moved a step (or a page), kept on the grid.
pub fn move_box(
    b: (usize, usize),
    dir: Dir,
    tracks: usize,
    scenes: usize,
    page: bool,
) -> (usize, usize) {
    let step = if page { SIZE as i64 } else { 1 };
    let (dx, dy) = match dir {
        Dir::Up => (0, -step),
        Dir::Down => (0, step),
        Dir::Left => (-step, 0),
        Dir::Right => (step, 0),
    };
    let clamp = |v: i64, n: usize| v.clamp(0, (n as i64 - 1).max(0)) as usize;
    (
        clamp(b.0 as i64 + dx, tracks),
        clamp(b.1 as i64 + dy, scenes),
    )
}

const PALETTE: [(u8, u8, u8, u8); 11] = [
    (5, 255, 0, 0),
    (9, 255, 128, 0),
    (13, 255, 255, 0),
    (21, 0, 255, 0),
    (29, 0, 255, 128),
    (37, 0, 255, 255),
    (45, 0, 64, 255),
    (49, 128, 0, 255),
    (53, 255, 0, 255),
    (57, 255, 0, 128),
    (3, 255, 255, 255),
];

/// grid.js COLOR.
pub mod color {
    pub const OFF: u8 = 0;
    pub const PLAYING: u8 = 21;
    pub const RECORDING: u8 = 5;
    pub const SCENE: u8 = 1;
    pub const DIM: u8 = 1;
    pub const ROOT: u8 = 45;
    pub const SCALE: u8 = 3;
}

/// grid.js paletteOf: the nearest palette colour to an RGB one (by hue).
pub fn palette_of(rgb: [u8; 3]) -> u8 {
    let max = *rgb.iter().max().unwrap_or(&0) as f64;
    if max < 40.0 {
        return 3;
    }
    let full: Vec<f64> = rgb.iter().map(|&x| x as f64 * 255.0 / max).collect();
    let mut best = PALETTE[0];
    let mut dist = f64::INFINITY;
    for p in PALETTE {
        let d = (p.1 as f64 - full[0]).powi(2)
            + (p.2 as f64 - full[1]).powi(2)
            + (p.3 as f64 - full[2]).powi(2);
        if d < dist {
            dist = d;
            best = p;
        }
    }
    best.0
}

/// grid.js light: a pad's note-on or a side button's CC; `mode` 0 steady, 1 flashing, 2
/// pulsing (the channel).
pub fn light(cc: bool, number: u8, color: u8, mode: u8) -> [u8; 3] {
    [
        (if cc { 0xb0 } else { 0x90 }) | (mode & 15),
        number,
        color & 127,
    ]
}

/// grid.js notePad: Push's 4ths layout in key (each column a step of the scale, a row three
/// steps up) or chromatic (a semitone a column, a fourth a row).
pub fn note_pad(
    col: usize,
    row: usize,
    root: i32,
    steps: &[i32],
    octave: i32,
    in_key: bool,
) -> Option<u8> {
    let up = (SIZE - 1 - row) as i32;
    let base = 12 * octave + root;
    let p = if in_key {
        let i = col as i32 + 3 * up;
        let n = steps.len() as i32;
        base + 12 * (i / n) + steps[(i % n) as usize]
    } else {
        base + col as i32 + 5 * up
    };
    (0..=127).contains(&p).then_some(p as u8)
}

/// grid.js noteRole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Root,
    Scale,
    Out,
}
pub fn note_role(p: u8, root: i32, steps: &[i32]) -> Role {
    let d = ((p as i32 - root) % 12 + 12) % 12;
    if d == 0 {
        Role::Root
    } else if steps.contains(&d) {
        Role::Scale
    } else {
        Role::Out
    }
}

/// grid.js drumPad: four 4 × 4 blocks from 36 (Novation's drum layout), moved by `offset`.
pub fn drum_pad(col: usize, row: usize, offset: i32) -> Option<u8> {
    let up = SIZE - 1 - row;
    let block = (if up >= 4 { 2 } else { 0 }) + (if col >= 4 { 1 } else { 0 });
    let p = 36 + offset + (block * 16 + (up % 4) * 4 + col % 4) as i32;
    (0..=127).contains(&p).then_some(p as u8)
}
/// grid.js drumBlock and its colours.
pub fn drum_block(col: usize, row: usize) -> usize {
    (if SIZE - 1 - row >= 4 { 2 } else { 0 }) + usize::from(col >= 4)
}
pub const DRUM_COLORS: [u8; 4] = [45, 9, 53, 37];

/// grid.js looksLikeGrid: a MIDI device's name that looks like a grid controller.
pub fn looks_like_grid(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("launchpad")
        || n.split(|c: char| !c.is_alphanumeric()).any(|w| w == "lpx")
        || n.contains("lp mini")
        || n.contains("lpmini")
        || n.contains("lp pro")
        || n.contains("lppro")
        || n.contains("grid")
}

/// launchpad.js NOVATION: every Launchpad SysEx starts so.
const NOVATION: [u8; 5] = [0xf0, 0x00, 0x20, 0x29, 0x02];

/// The Launchpad model a device's name names, with its byte (launchpad.js LAUNCHPADS; the first
/// Launchpad Pro, 0x10, has its own layout message).
pub fn launchpad_of(name: &str) -> Option<(&'static str, u8)> {
    let n = name.to_lowercase();
    if n.contains("launchpad pro mk3") || n.contains("lppromk3") || n.contains("lp pro mk3") {
        Some(("Launchpad Pro MK3", 0x0e))
    } else if n.contains("launchpad pro") {
        Some(("Launchpad Pro", 0x10))
    } else if n.contains("launchpad mini") || n.contains("lpminimk3") || n.contains("lp mini") {
        Some(("Launchpad Mini MK3", 0x0d))
    } else if n.contains("launchpad x")
        || n.split(|c: char| !c.is_alphanumeric()).any(|w| w == "lpx")
    {
        Some(("Launchpad X", 0x0c))
    } else {
        None
    }
}

/// The SysEx that puts a Launchpad in programmer mode (or back to Live mode).
pub fn programmer_mode(model: u8, on: bool) -> Vec<u8> {
    let mut m = NOVATION.to_vec();
    if model == 0x10 {
        // launchpad.js proLayout: 2Ch to Programmer (03h) or Note (00h).
        m.extend([0x10, 0x2c, if on { 3 } else { 0 }, 0xf7]);
    } else {
        m.extend([model, 0x0e, u8::from(on), 0xf7]);
    }
    m
}

/// lite.js parseNote: "C3", "F#2", "Bb1" or 0..127; None for anything else.
pub fn parse_note(text: &str) -> Option<u8> {
    let s = text.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.parse::<i32>() {
        return (0..=127).contains(&n).then_some(n as u8);
    }
    let mut chars = s.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let base = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: String = chars.collect();
    let (acc, oct) = if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix('b') {
        (-1, r)
    } else {
        (0, rest.as_str())
    };
    let o: i32 = oct.trim().parse().ok()?;
    let n = base + acc + 12 * (o + 2);
    (0..=127).contains(&n).then_some(n as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programmer_layout_reads_as_grid_js() {
        assert_eq!(
            press_of(ControlKind::Note, 11),
            Some(Press::Pad { col: 0, row: 7 })
        );
        assert_eq!(
            press_of(ControlKind::Note, 88),
            Some(Press::Pad { col: 7, row: 0 })
        );
        assert_eq!(press_of(ControlKind::Note, 19), None);
        assert_eq!(press_of(ControlKind::Cc, 89), Some(Press::Scene(0)));
        assert_eq!(press_of(ControlKind::Cc, 92), Some(Press::Nav(Dir::Down)));
        assert_eq!(press_of(ControlKind::Cc, 98), Some(Press::Mode(3)));
        assert_eq!(pad_note(0, 7), 11);
        assert_eq!(scene_cc(0), 89);
        assert_eq!(move_box((0, 0), Dir::Down, 4, 20, false), (0, 1));
        assert_eq!(move_box((0, 0), Dir::Up, 4, 20, false), (0, 0));
        assert_eq!(move_box((0, 0), Dir::Right, 4, 20, true), (3, 0));
    }

    #[test]
    fn notes_and_drums_as_live() {
        let major = [0, 2, 4, 5, 7, 9, 11];
        // The bottom-left pad is the root; a row up is three steps of the scale.
        assert_eq!(note_pad(0, 7, 0, &major, 4, true), Some(48));
        assert_eq!(note_pad(1, 7, 0, &major, 4, true), Some(50));
        assert_eq!(note_pad(0, 6, 0, &major, 4, true), Some(53));
        // Chromatic: a fourth a row.
        assert_eq!(note_pad(0, 6, 0, &major, 4, false), Some(53));
        assert_eq!(note_pad(1, 7, 0, &major, 4, false), Some(49));
        assert_eq!(note_role(48, 0, &major), Role::Root);
        assert_eq!(note_role(49, 0, &major), Role::Out);
        assert_eq!(drum_pad(0, 7, 0), Some(36));
        assert_eq!(drum_pad(4, 7, 0), Some(52));
        assert_eq!(drum_pad(0, 3, 0), Some(68));
        assert_eq!(drum_block(7, 0), 3);
    }

    #[test]
    fn lights_and_launchpads() {
        assert_eq!(palette_of([255, 0, 0]), 5);
        assert_eq!(palette_of([0, 200, 0]), 21);
        assert_eq!(palette_of([10, 10, 10]), 3);
        assert_eq!(light(false, 11, 21, 2), [0x92, 11, 21]);
        assert_eq!(light(true, 89, 1, 0), [0xb0, 89, 1]);
        assert!(looks_like_grid("LPX MIDI"));
        assert!(looks_like_grid("Launchpad Mini MK3 LPMiniMK3 MIDI"));
        assert!(!looks_like_grid("nanoKONTROL2"));
        assert_eq!(launchpad_of("LPX MIDI"), Some(("Launchpad X", 0x0c)));
        assert_eq!(
            programmer_mode(0x0c, true),
            vec![0xf0, 0x00, 0x20, 0x29, 0x02, 0x0c, 0x0e, 1, 0xf7]
        );
        assert_eq!(programmer_mode(0x10, false)[6..], [0x2c, 0, 0xf7]);
        assert_eq!(parse_note("C3"), Some(60));
        assert_eq!(parse_note("F#2"), Some(54));
        assert_eq!(parse_note("Bb-1"), Some(22));
        assert_eq!(parse_note("61"), Some(61));
        assert_eq!(parse_note("H2"), None);
    }
}
