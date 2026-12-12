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
// 127 red). M25: Ableton's Push 3 manual and its Push 3 MIDI FAQ (help.ableton.com) still name
// only the three ports (Live, User, External) and the expression modes (MPE, poly or mono
// aftertouch, set on Push itself), and no SysEx, so nothing more is sent to it.

export const PUSH_SYSEX = [0xf0, 0x00, 0x21, 0x1d, 0x01, 0x01];
export const pushMode = (mode) => [...PUSH_SYSEX, 0x0a, mode, 0xf7];
export const PUSH_REAPPLY = [...PUSH_SYSEX, 0x05, 0xf7];

// Set palette entry `i` to an RGB colour (0..255 each); white from the brightest channel.
export function pushPaletteEntry(i, [r, g, b]) {
  const w = Math.max(r, g, b);
  const two = (v) => [v & 127, (v >> 7) & 1];
  return [...PUSH_SYSEX, 0x03, i & 127, ...two(r), ...two(g), ...two(b), ...two(w), 0xf7];
}

// The touch strip: touching it sends note 12 (127 touched, 0 let go); its position comes as
// pitch bend (14 bits, 8 used; 8192 the centre) or as the mod wheel (CC 1), as its
// configuration says (SysEx 17h, one byte of flags):
//   bit 0 LEDs by Push (0) or host, 1 host sends values (0) or SysEx, 2 pitch bend (0) or mod
//   wheel, 3 LEDs a bar (0) or a point, 4 bar from the bottom (0) or centre, 5 autoreturn,
//   6 autoreturn to the bottom (0) or centre.
// Ripple uses the manual's two examples: 0x68 (a point that springs back to the centre, pitch
// bend: the default) and 0x0C (a bar from the bottom that stays, mod wheel).
export const TOUCH_STRIP_NOTE = 12;
export const STRIP_CONFIG = { bend: 0x68, mod: 0x0c };
export const pushStripConfig = (mode) => [...PUSH_SYSEX, 0x17, STRIP_CONFIG[mode] ?? STRIP_CONFIG.bend, 0xf7];
// The display's backlight (SysEx 08h, 0..255 as 7 low bits and 1 high bit): off until set.
export const pushDisplayBrightness = (b) => [...PUSH_SYSEX, 0x08, b & 127, (b >> 7) & 1, 0xf7];

// Note repeat's rates, by scene button (Push 2's map labels them: CC 36 1/4 at the bottom to
// CC 43 1/32t at the top), in beats.
export const REPEAT_RATES = [
  { cc: 36, name: '1/4', beats: 1 }, { cc: 37, name: '1/4t', beats: 2 / 3 },
  { cc: 38, name: '1/8', beats: 1 / 2 }, { cc: 39, name: '1/8t', beats: 1 / 3 },
  { cc: 40, name: '1/16', beats: 1 / 4 }, { cc: 41, name: '1/16t', beats: 1 / 6 },
  { cc: 42, name: '1/32', beats: 1 / 8 }, { cc: 43, name: '1/32t', beats: 1 / 12 },
];

// Push 2's display over USB (vendor 0x2982, product 0x1967, interface 0, bulk OUT endpoint 1):
// 960 × 160 pixels; the desktop app sends the frames (ripple-native push_display.rs), the page
// draws them (push-display.js).
export const DISPLAY = { width: 960, height: 160 };

// The buttons Ripple uses, by CC (Push 2's MIDI mapping).
export const PUSH_BUTTONS = {
  up: 46, down: 47, left: 44, right: 45,
  octaveUp: 55, octaveDown: 54, pageLeft: 62, pageRight: 63,
  session: 51, note: 50, layout: 31, scale: 58, user: 59,
  device: 110, mix: 112, clip: 113, browse: 111,
  play: 85, record: 86, undo: 119, delete: 118, shift: 49, select: 48,
  mute: 60, solo: 61, stopClip: 29, metronome: 9, master: 28,
  // Push depth (surface-depth.js): Repeat, Duplicate, Quantize, Fixed Length.
  repeat: 56, duplicate: 88, quantize: 116, fixedLength: 90,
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
    init: [pushMode(1), [0xfa], pushStripConfig('bend'), pushDisplayBrightness(255)],
    exit: [pushStripConfig('bend'), pushMode(0)],
    grid: PUSH_GRID,
    rgb: { kind: 'push' },
    strip: true,
    display: true,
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
    strip: true,
  },
];

// Push 3 with its full palette: Push 2's palette SysEx (03h entries, 05h reapply), which
// Ableton documents for Push 2; Push 3's own manual documents no SysEx, so this is the user's
// choice (the Control Surface panel's "Push 3: full colours"), off by default. Off, its pads
// keep to the documented default entries below.
export function push3Colours(full) {
  const p3 = PUSHES.find((s) => s.id === 'push-3');
  p3.rgb = { kind: full ? 'push' : 'push-default' };
  return p3;
}

// The documented default palette entries (Push 3, and Push 2 before its palette is written).
export const PUSH_DEFAULTS = [[0, [0, 0, 0]], [122, [204, 204, 204]], [123, [64, 64, 64]], [124, [20, 20, 20]], [125, [0, 0, 255]], [126, [0, 255, 0]], [127, [255, 0, 0]]];
