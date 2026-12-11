// Layout and palette from Novation's public programmer's reference manuals (Launchpad X, Mini MK3);
// see THIRD_PARTY.md.
// A grid controller (Launchpad-style, in its class-compliant programmer layout) as Live's
// session box: an 8 × 8 window on Session View, outlined there. A pad launches its slot (or
// records into an empty one on an armed track, as clicking it does); the right-hand column
// launches the box's scenes; the top row's first four buttons move the box (up, down, left,
// right), and so do MIDI-mappable commands (Transport: Session box up...). Every pad's light
// follows the slot: off when empty, the track's colour when it has a clip, green while it
// plays, flashing while it waits, red while it records (only changed lights are sent).
//
// Programmer layout: pads are notes 11..88, ten a row from the bottom (row r, column c is note
// 10r + c); the right-hand column is CCs 19, 29, ... 89 and the top row CCs 91..98. Lights
// are note-ons (CCs for the side buttons) whose velocity picks a palette colour, on channel 1
// (steady), 2 (flashing) or 3 (pulsing). Put the controller in its programmer mode.

export const SIZE = 8;

// A pad or button pressed: { kind: 'pad', col, row } (row 0 the top), { kind: 'scene', row },
// { kind: 'nav', dir: 'up' | 'down' | 'left' | 'right' }, or null.
export function gridPress(type, number) {
  const r = Math.floor(number / 10), c = number % 10;
  if (type === 'note' && r >= 1 && r <= SIZE && c >= 1 && c <= SIZE) return { kind: 'pad', col: c - 1, row: SIZE - r };
  if (type === 'cc' && c === 9 && r >= 1 && r <= SIZE) return { kind: 'scene', row: SIZE - r };
  if (type === 'cc' && number >= 91 && number <= 94) return { kind: 'nav', dir: ['up', 'down', 'left', 'right'][number - 91] };
  return null;
}

// The note of the pad at `col`, `row` (row 0 the top), and the CC of the scene button on `row`.
export const padNote = (col, row) => 10 * (SIZE - row) + col + 1;
export const sceneCc = (row) => 10 * (SIZE - row) + 9;

// The box moved one step `dir` (or a whole page with `page`), kept on the grid of `tracks`
// columns and `scenes` rows.
export function moveBox(box, dir, tracks, scenes, page = false) {
  const step = page ? SIZE : 1;
  const d = { up: [0, -step], down: [0, step], left: [-step, 0], right: [step, 0] }[dir] || [0, 0];
  const clampTo = (v, n) => Math.max(0, Math.min(Math.max(0, n - 1), v));
  return { track: clampTo(box.track + d[0], tracks), scene: clampTo(box.scene + d[1], scenes) };
}

// The palette's colours (a Launchpad's indices) and the nearest one to a CSS hex colour.
const PALETTE = [[5, 255, 0, 0], [9, 255, 128, 0], [13, 255, 255, 0], [21, 0, 255, 0], [29, 0, 255, 128], [37, 0, 255, 255], [45, 0, 64, 255], [49, 128, 0, 255], [53, 255, 0, 255], [57, 255, 0, 128], [3, 255, 255, 255]];
export const COLOR = { off: 0, playing: 21, queued: 21, recording: 5, armed: 7, scene: 1 };
export function paletteOf(hex) {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex || '');
  if (!m) return 3;
  const v = parseInt(m[1], 16);
  const rgb = [(v >> 16) & 255, (v >> 8) & 255, v & 255];
  const max = Math.max(...rgb);
  if (max < 40) return 3;
  // Compare hues: scale the colour up to full brightness first.
  const full = rgb.map((x) => (x * 255) / max);
  let best = PALETTE[0], dist = Infinity;
  for (const p of PALETTE) {
    const d = (p[1] - full[0]) ** 2 + (p[2] - full[1]) ** 2 + (p[3] - full[2]) ** 2;
    if (d < dist) { dist = d; best = p; }
  }
  return best[0];
}

// One light: [status, number, velocity]: a pad's note-on, or a side button's CC; `mode` 0
// steady, 1 flashing, 2 pulsing (the channel).
export function light(kind, number, color, mode = 0) {
  return [(kind === 'cc' ? 0xb0 : 0x90) | mode, number, color & 127];
}

// What every pad and scene button should show: cell(col, row) → { state, color } for the box,
// with state 'empty' | 'full' | 'playing' | 'queued' | 'recording' | 'armed'; scene(row) →
// 'none' | 'scene' | 'playing' | 'queued'. Returns the messages that change what `shown` (a
// Map, number key → message) last sent, and updates it.
export function lightsFor(cell, scene, shown) {
  const out = [];
  const put = (key, msg) => {
    const k = `${msg[0] & 0xf0}:${key}`;
    const was = shown.get(k);
    if (was && was[0] === msg[0] && was[2] === msg[2]) return;
    shown.set(k, msg);
    out.push(msg);
  };
  for (let row = 0; row < SIZE; row++) {
    for (let col = 0; col < SIZE; col++) {
      const c = cell(col, row);
      const n = padNote(col, row);
      const msg = !c || c.state === 'empty' ? light('note', n, COLOR.off)
        : c.state === 'playing' ? light('note', n, COLOR.playing, 2)
          : c.state === 'queued' ? light('note', n, COLOR.queued, 1)
            : c.state === 'recording' ? light('note', n, COLOR.recording, 2)
              : c.state === 'armed' ? light('note', n, COLOR.armed)
                : light('note', n, paletteOf(c.color));
      put(n, msg);
    }
    const s = scene(row);
    const cc = sceneCc(row);
    put(cc, s === 'playing' ? light('cc', cc, COLOR.playing, 2) : s === 'queued' ? light('cc', cc, COLOR.queued, 1) : light('cc', cc, s === 'none' ? 0 : COLOR.scene));
  }
  return out;
}

// Whether a MIDI device's name looks like a grid controller.
export const looksLikeGrid = (name) => /launchpad|\blpx\b|lp ?mini|lp ?pro|grid/i.test(name || '');

// The glue: `session` (session.js: gridCells, launchSlotOf, launchSceneOf, setBox), `send(device,
// bytes)` (MIDI out), `devices()` (the MIDI inputs' names).
export function createGrid({ session, send, toast = () => {} }) {
  const st = { device: null, on: true, box: { track: 0, scene: 0 } };
  const shown = new Map();

  function size() {
    const g = session.gridCells?.();
    return { tracks: g?.cols.length || 0, scenes: g?.scenes.length || 0 };
  }

  function move(dir, page = false) {
    const { tracks, scenes } = size();
    st.box = moveBox(st.box, dir, tracks, scenes, page);
    session.setBox?.(st.device ? st.box : null);
    refresh();
  }

  // A message from a controller ({ type, number, value, device }): true if the grid took it.
  function handle(m) {
    if (!st.on || !m.device) return false;
    if (!st.device && looksLikeGrid(m.device)) {
      st.device = m.device;
      shown.clear();
      session.setBox?.(st.box);
      toast(`Grid controller: ${m.device} (the session box shows in Session View)`);
    }
    if (m.device !== st.device) return false;
    const p = gridPress(m.type, m.number);
    if (!p) return false;
    if (!(m.value > 0)) return true; // a release
    const g = session.gridCells?.();
    if (!g) return true;
    if (p.kind === 'nav') move(p.dir);
    else if (p.kind === 'scene') {
      const id = g.scenes[st.box.scene + p.row];
      if (id) session.launchSceneOf(id);
    } else {
      const lane = g.cols[st.box.track + p.col], id = g.scenes[st.box.scene + p.row];
      if (lane != null && id) session.launchSlotOf(lane, id);
    }
    return true;
  }

  // Sends the lights that changed; call it every frame or so.
  function refresh() {
    if (!st.device) return;
    const g = session.gridCells?.();
    if (!g) return;
    const cell = (col, row) => {
      const lane = g.cols[st.box.track + col], id = g.scenes[st.box.scene + row];
      return lane != null && id ? g.cell(lane, id) : null;
    };
    const scene = (row) => {
      const id = g.scenes[st.box.scene + row];
      return id ? g.scene(id) : 'none';
    };
    for (const msg of lightsFor(cell, scene, shown)) send(st.device, msg);
  }

  return {
    state: st,
    handle,
    refresh,
    move,
    setDevice(name) { st.device = name; shown.clear(); session.setBox?.(name ? st.box : null); refresh(); },
    setOn(on) { st.on = on; if (!on) { st.device = null; session.setBox?.(null); } },
  };
}
