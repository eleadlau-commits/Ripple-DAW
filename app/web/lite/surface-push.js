// Ableton Push 2 and Push 3 in User mode, as data (see surfaces/index.js for the shape), from
// Ableton's published "Ableton Push 2 MIDI and Display Interface Manual"
// (github.com/Ableton/push-interface, see THIRD_PARTY.md). Nothing here comes from Live's own
// control surface scripts.
//
// - Ports: Push 2 has a Live port and a User port; Ripple uses the User port ("MIDIIN2 (Ableton
//   Push 2)" / "MIDIOUT2 (...)" on Windows, "Ableton Push 2 User Port" on a Mac, "...:1" on
//   Linux). Push 3 names its "Ableton Push 3 (User Port)".
// - User mode: SysEx F0 00 21 1D 01 01 0A <mode> F7 (0 Live, 1 User, 2 Dual), sent when its
//   output appears, and Live mode again when it is let go. In User mode the pads and buttons talk
//   on the User port only.
// - Pads: notes 36..99, eight a row from the bottom left (36 + 8 × row + column). Their velocity
//   is how hard they were hit.
// - Encoders: the eight above the display are CC 71..78, relative in two's complement (1..63
//   right, 127..64 left); touching one sends note 0..7 (127 touched, 0 let go).
// - Buttons: CCs, 127 pressed and 0 released (the mapping below). Scene launch buttons (the
//   column right of the pads) are CC 43 at the top to 36 at the bottom.
// - LEDs: a note-on (pads) or CC (buttons) whose velocity is a palette index; the channel is the
//   animation (0 steady, 6..10 pulsing, 11..15 blinking, timed by MIDI clock: Ripple sends a Start
//   so they run at 120 bpm). The palette's entries are set by SysEx 03h (index, then r, g, b, w
//   each as 7 low bits and 1 high bit) and applied with SysEx 05h, so a pad shows a track's own
//   colour: Ripple writes the colours it shows into entries 1..100 as it needs them.
//
// Push 3: Ableton documents its ports but not a User-mode MIDI map of its own; its pads, encoders
// and buttons sit where Push 2's do and Ripple reads them with Push 2's map. It is put into User
// mode with its own User button (no SysEx is sent), and its pads are lit through the documented
// default palette entries only (122 white, 123 light grey, 124 dark grey, 125 blue, 126 green,
// 127 red).

export const PUSH_SYSEX = [0xf0, 0x00, 0x21, 0x1d, 0x01, 0x01];
export const pushMode = (mode) => [...PUSH_SYSEX, 0x0a, mode, 0xf7];
export const PUSH_REAPPLY = [...PUSH_SYSEX, 0x05, 0xf7];

// Set palette entry `i` to an RGB colour (0..255 each); white from the brightest channel.
export function pushPaletteEntry(i, [r, g, b]) {
  const w = Math.max(r, g, b);
  const two = (v) => [v & 127, (v >> 7) & 1];
  return [...PUSH_SYSEX, 0x03, i & 127, ...two(r), ...two(g), ...two(b), ...two(w), 0xf7];
}

// The buttons Ripple uses, by CC (Push 2's MIDI mapping).
export const PUSH_BUTTONS = {
  up: 46, down: 47, left: 44, right: 45,
  octaveUp: 55, octaveDown: 54, pageLeft: 62, pageRight: 63,
  session: 51, note: 50, layout: 31, scale: 58, user: 59,
  device: 110, mix: 112, clip: 113, browse: 111,
  play: 85, record: 86, undo: 119, delete: 118, shift: 49, select: 48,
  mute: 60, solo: 61, stopClip: 29, metronome: 9, master: 28,
  // The display's upper row (CC 102..109) and lower row (CC 20..27) of buttons.
  ...Object.fromEntries(Array.from({ length: 8 }, (_, i) => [`upper${i}`, 102 + i])),
  ...Object.fromEntries(Array.from({ length: 8 }, (_, i) => [`lower${i}`, 20 + i])),
};

const PUSH_GRID = { layout: 'push', encoders: { ccs: [71, 72, 73, 74, 75, 76, 77, 78], mode: 'relative', touch: [0, 1, 2, 3, 4, 5, 6, 7] } };

export const PUSHES = [
  {
    id: 'push-2',
    name: 'Push 2',
    kind: 'grid',
    match: /push ?2/i,
    port: /midi(in|out)2|user port|:1$/i,
    init: [pushMode(1), [0xfa]],
    exit: [pushMode(0)],
    grid: PUSH_GRID,
    rgb: { kind: 'push' },
  },
  {
    id: 'push-3',
    name: 'Push 3',
    kind: 'grid',
    match: /push ?3/i,
    port: /user port|midi(in|out)2/i,
    init: [[0xfa]],
    exit: [],
    grid: PUSH_GRID,
    rgb: { kind: 'push-default' },
  },
];

// The documented default palette entries (Push 3, and Push 2 before its palette is written).
export const PUSH_DEFAULTS = [[0, [0, 0, 0]], [122, [204, 204, 204]], [123, [64, 64, 64]], [124, [20, 20, 20]], [125, [0, 0, 255]], [126, [0, 255, 0]], [127, [255, 0, 0]]];
