// A grid controller's hardware, as two things: where its pads and buttons are (a layout: the
// Launchpads' programmer layout or Push's), and how a light is sent (a driver: Launchpad RGB
// SysEx, Push palette entries, or plain palette note-ons for any other grid). The controller
// (surface.js) only says what colour each light should be; this turns that into the fewest
// messages, against what was last sent.
//
// A light is [hex colour or null (off), animation: 0 steady, 1 flashing, 2 pulsing].

import { PUSH_BUTTONS, PUSH_REAPPLY, pushPaletteEntry, PUSH_DEFAULTS } from './surface-push.js';
import { rgbSysex, proRgbSysex } from './surfaces/launchpad.js';
import { paletteOf } from './grid.js';

export const SIZE = 8;

// ---- Layouts ----

// Launchpad programmer layout: pads are notes 11..88 (row r from the bottom, column c: 10r + c),
// the right-hand column CCs 19..89 (scene launch) and the top row CCs 91..98.
const PROGRAMMER = {
  id: 'programmer',
  pad: (col, row) => 10 * (SIZE - row) + col + 1,
  padAt(n) {
    const r = Math.floor(n / 10), c = n % 10;
    return r >= 1 && r <= SIZE && c >= 1 && c <= SIZE ? { col: c - 1, row: SIZE - r } : null;
  },
  scene: (row) => 10 * (SIZE - row) + 9,
  sceneAt(n) { const r = Math.floor(n / 10); return n % 10 === 9 && r >= 1 && r <= SIZE ? SIZE - r : null; },
  buttons: { up: 91, down: 92, left: 93, right: 94, session: 95, note: 96, drum: 97, custom: 98 },
  encoders: null,
  rgbButtons: null, // every button is RGB
};

// Push 2 (and 3): pads 36..99 from the bottom left, scene buttons CC 43 (top) .. 36 (bottom).
const PUSH = {
  id: 'push',
  pad: (col, row) => 36 + 8 * (SIZE - 1 - row) + col,
  padAt(n) { return n >= 36 && n <= 99 ? { col: (n - 36) % 8, row: SIZE - 1 - Math.floor((n - 36) / 8) } : null; },
  scene: (row) => 43 - row,
  sceneAt(n) { return n >= 36 && n <= 43 ? 43 - n : null; },
  buttons: PUSH_BUTTONS,
  encoders: { ccs: [71, 72, 73, 74, 75, 76, 77, 78], touch: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10] },
  // Buttons with an RGB LED (the rest are white: their velocity is a brightness).
  rgbButtons: new Set([...Array.from({ length: 8 }, (_, i) => 102 + i), ...Array.from({ length: 8 }, (_, i) => 20 + i), 60, 61, 29, 85, 86, 89, 36, 37, 38, 39, 40, 41, 42, 43]),
};

export const LAYOUTS = { programmer: PROGRAMMER, push: PUSH };
export const layoutOf = (surface) => LAYOUTS[surface?.grid?.layout] || PROGRAMMER;

// What a message is on `layout`: { kind: 'pad', col, row } (row 0 the top), { kind: 'pressure',
// col, row } (a pad's polyphonic aftertouch), { kind: 'scene', row }, { kind: 'button', name },
// { kind: 'encoder', i }, { kind: 'touch', i }, or null.
export function pressOf(layout, type, number) {
  if (type === 'pressure') {
    const p = layout.padAt(number);
    return p ? { kind: 'pressure', ...p } : null;
  }
  if (type === 'note') {
    const p = layout.padAt(number);
    if (p) return { kind: 'pad', ...p };
    const t = layout.encoders?.touch.indexOf(number) ?? -1;
    return t >= 0 ? { kind: 'touch', i: t } : null;
  }
  if (type !== 'cc') return null;
  const e = layout.encoders?.ccs.indexOf(number) ?? -1;
  if (e >= 0) return { kind: 'encoder', i: e };
  const row = layout.sceneAt(number);
  if (row != null) return { kind: 'scene', row };
  const name = Object.keys(layout.buttons).find((k) => layout.buttons[k] === number);
  return name ? { kind: 'button', name } : null;
}

// Every message a layout's controls send (what the desktop app mustn't play): [{ type, number }].
export function layoutMessages(layout) {
  const out = [];
  for (let n = 0; n < 128; n++) {
    if (pressOf(layout, 'note', n)) out.push({ type: 'note', number: n });
    if (pressOf(layout, 'cc', n)) out.push({ type: 'cc', number: n });
  }
  return out;
}

// ---- Colours ----

export const rgbOf = (hex) => {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex || '');
  if (!m) return [0, 0, 0];
  const v = parseInt(m[1], 16);
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
};
const hexOf = (rgb) => `#${rgb.map((x) => Math.max(0, Math.min(255, Math.round(x))).toString(16).padStart(2, '0')).join('')}`;

// A colour at `k` of its brightness (0..1).
export const dimmed = (hex, k) => hexOf(rgbOf(hex).map((x) => x * k));

// The Launchpads' palette index nearest a colour: greys by brightness (1 dark, 2 mid, 3 white),
// hues by hue (grid.js paletteOf), dim hues two entries on (each hue's dim shade).
export function lpIndex(hex) {
  if (!hex) return 0;
  const rgb = rgbOf(hex);
  const max = Math.max(...rgb), min = Math.min(...rgb);
  if (max < 16) return 0;
  if (max - min < 0.25 * max) return max < 80 ? 1 : max < 170 ? 2 : 3;
  const base = paletteOf(hex);
  return max < 128 && base !== 3 ? base + 2 : base;
}

// The nearest of Push's documented default palette entries.
export function pushDefaultIndex(hex) {
  if (!hex) return 0;
  const rgb = rgbOf(hex);
  let best = 0, dist = Infinity;
  for (const [i, c] of PUSH_DEFAULTS) {
    const d = (c[0] - rgb[0]) ** 2 + (c[1] - rgb[1]) ** 2 + (c[2] - rgb[2]) ** 2;
    if (d < dist) { dist = d; best = i; }
  }
  return best;
}

// A white LED's brightness for a colour (Push's white palette: 0 off .. 127 white).
const whiteOf = (hex) => {
  if (!hex) return 0;
  const max = Math.max(...rgbOf(hex));
  return max < 16 ? 0 : max < 100 ? 16 : max < 180 ? 48 : 127;
};

// ---- Drivers ----

// A driver for `surface` (its `rgb`): diff(lights, shown) → messages. `lights`: Map key →
// [hex, anim], key `n<number>` for a note-addressed LED (pads) and `c<number>` for a CC one.
export function createDriver(surface) {
  const kind = surface?.rgb?.kind || 'palette';
  const layout = layoutOf(surface);
  const pushSlots = new Map(); // hex → palette index (Push 2: entries 1..100, oldest reused)
  let nextSlot = 1;

  const status = (key, anim) => (key[0] === 'n' ? 0x90 : 0xb0) | (anim === 1 ? 1 : anim === 2 ? 2 : 0);

  function pushIndex(hex, out) {
    if (!hex) return 0;
    if (kind === 'push-default') return pushDefaultIndex(hex);
    let i = pushSlots.get(hex);
    if (i != null) return i;
    i = nextSlot;
    nextSlot = nextSlot >= 100 ? 1 : nextSlot + 1;
    for (const [h, j] of pushSlots) if (j === i) pushSlots.delete(h);
    pushSlots.set(hex, i);
    out.palette.push(pushPaletteEntry(i, rgbOf(hex)));
    return i;
  }

  function diff(lights, shown) {
    const msgs = [], rgb = [];
    const out = { palette: [] };
    for (const [key, [hex, anim = 0]] of lights) {
      const sig = `${hex || ''}|${anim}`;
      if (shown.get(key) === sig) continue;
      shown.set(key, sig);
      const num = Number(key.slice(1));
      if (kind === 'push' || kind === 'push-default') {
        const isCc = key[0] === 'c';
        if (isCc && !layout.rgbButtons?.has(num)) { msgs.push([0xb0, num, whiteOf(hex)]); continue; }
        const idx = pushIndex(hex, out);
        const st = isCc ? 0xb0 : 0x90;
        if (!anim || !hex) { msgs.push([st, num, idx]); continue; }
        // An animation from black to the colour: pulsing (channel 8: an eighth) or blinking (13).
        msgs.push([st, num, 0], [st | (anim === 2 ? 8 : 13), num, idx]);
        continue;
      }
      if ((kind === 'mk3' || kind === 'pro') && hex && !anim) {
        rgb.push([num, ...rgbOf(hex)]);
        continue;
      }
      msgs.push([status(key, anim), num, lpIndex(hex)]);
    }
    const head = [...out.palette];
    if (out.palette.length) head.push(PUSH_REAPPLY);
    for (let i = 0; i < rgb.length; i += 80) {
      const part = rgb.slice(i, i + 80);
      head.push(kind === 'pro' ? proRgbSysex(part) : rgbSysex(surface.rgb.model, part.map(([n, r, g, b]) => [n, r >> 1, g >> 1, b >> 1])));
    }
    return [...head, ...msgs];
  }

  return { diff, kind, layout };
}
