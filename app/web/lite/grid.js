// Layout and palette from Novation's public programmer's reference manuals (Launchpad X, Mini MK3,
// Pro MK3); see THIRD_PARTY.md. The models and their SysEx are data in surfaces/launchpad.js.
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
// (steady), 2 (flashing) or 3 (pulsing). A Launchpad X, Mini MK3 or Pro MK3 is switched to its
// programmer mode by SysEx as soon as its output appears (surfaces/index.js), and back to Live
// mode when the grid is turned off.
//
// Three modes, as Live's Launchpad script, picked with the top row's buttons 5, 6 and 7 (CC 95
// Session, 96 Note, 97 Drum; lit for the mode it is in):
// - **Session**: the session box above.
// - **Note**: the pads play the target track (armed, else selected) in the scale, Push-style:
//   in key, each column a step of the scale and each row up a fourth (three steps), the root
//   lit in the track's colour and the other notes of the scale dim; or chromatic (right arrow
//   toggles), a semitone a column and a fourth a row, notes out of the scale off. Up and down
//   move an octave. The scale is the track's clip scale, or C major.
// - **Drum**: four 4 × 4 blocks as a Drum Rack's pads (Novation's drum layout): lower left
//   36..51, lower right 52..67, upper left 68..83, upper right 84..99, each block its own
//   colour; up and down move by 16 pads.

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

// ---- Note and drum modes ----

export const MODES = ['session', 'note', 'drum'];
export const MODE_CC = { session: 95, note: 96, drum: 97 };

// The note pad (col, row; row 0 the top) plays in note mode: `scale` { root 0..11, steps },
// `octave` (the bottom-left pad's octave; 4 → C4 = 48 + root), `inKey` (else chromatic).
export function notePad(col, row, { root = 0, steps = [0, 2, 4, 5, 7, 9, 11], octave = 4, inKey = true } = {}) {
  const up = SIZE - 1 - row;
  const base = 12 * octave + root;
  let p;
  if (inKey) {
    const i = col + 3 * up;
    p = base + 12 * Math.floor(i / steps.length) + steps[i % steps.length];
  } else p = base + col + 5 * up;
  return p >= 0 && p <= 127 ? p : null;
}

// What a note is in a scale: 'root', 'scale' or 'out'.
export function noteRole(p, { root = 0, steps = [0, 2, 4, 5, 7, 9, 11] } = {}) {
  const d = (((p - root) % 12) + 12) % 12;
  return d === 0 ? 'root' : steps.includes(d) ? 'scale' : 'out';
}

// The note a drum pad plays: Novation's drum layout, four 4 × 4 blocks from 36, moved by
// `offset` (a multiple of 16).
export function drumPad(col, row, offset = 0) {
  const up = SIZE - 1 - row;
  const block = (up >= 4 ? 2 : 0) + (col >= 4 ? 1 : 0);
  const p = 36 + offset + block * 16 + (up % 4) * 4 + (col % 4);
  return p >= 0 && p <= 127 ? p : null;
}
export const drumBlock = (col, row) => ((SIZE - 1 - row) >= 4 ? 2 : 0) + (col >= 4 ? 1 : 0);
const DRUM_COLORS = [45, 9, 53, 37];
export const NOTE_COLOR = { root: 45, scale: 3, out: 0, held: 21 };

// The lights for note or drum mode: pad(col, row) → [colour, mode]; the side column off and
// the top row's mode buttons lit for `mode`. Changes only, against `shown` (as lightsFor).
export function modeLights(pad, mode, shown) {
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
      const n = padNote(col, row);
      const [color, m] = pad(col, row);
      put(n, light('note', n, color, m || 0));
    }
    const cc = sceneCc(row);
    put(cc, light('cc', cc, 0));
  }
  for (const [name, cc] of Object.entries(MODE_CC)) put(cc, light('cc', cc, name === mode ? COLOR.playing : 1));
  return out;
}

// Whether a MIDI device's name looks like a grid controller.
export const looksLikeGrid = (name) => /launchpad|\blpx\b|lp ?mini|lp ?pro|grid/i.test(name || '');

// The glue: `session` (session.js: gridCells, launchSlotOf, launchSceneOf, setBox), `send(device,
// bytes)` (MIDI out), `notes` ({ on(pitch, velocity), off(pitch), scale() → { root, steps },
// color() → the target track's colour }) for note and drum modes.
export function createGrid({ session, send, toast = () => {}, notes = null }) {
  const st = { device: null, on: true, box: { track: 0, scene: 0 }, mode: 'session', octave: 4, inKey: true, drum: 0 };
  const shown = new Map();
  const held = new Map(); // pad note → the pitch it plays

  // The pitch the pad (col, row) plays in the mode it is in.
  function pitchOf(col, row) {
    if (st.mode === 'note') return notePad(col, row, { ...(notes?.scale?.() || {}), octave: st.octave, inKey: st.inKey });
    if (st.mode === 'drum') return drumPad(col, row, st.drum);
    return null;
  }

  function setMode(mode) {
    if (!MODES.includes(mode) || mode === st.mode) return;
    for (const p of held.values()) notes?.off(p);
    held.clear();
    st.mode = mode;
    session.setBox?.(st.device && mode === 'session' ? st.box : null);
    toast(mode === 'session' ? 'Grid: Session' : mode === 'note' ? `Grid: Note (${st.inKey ? 'in key' : 'chromatic'})` : 'Grid: Drum pads');
    refresh();
  }

  // Note and drum modes: a pad, the arrows.
  function playPad(p, m) {
    if (p.kind === 'pad') {
      const key = padNote(p.col, p.row);
      if (m.value > 0) {
        const pitch = pitchOf(p.col, p.row);
        if (pitch == null) return;
        held.set(key, pitch);
        notes?.on(pitch, Math.max(1, Math.round(m.value * 127)));
      } else if (held.has(key)) {
        notes?.off(held.get(key));
        held.delete(key);
      }
      refresh();
      return;
    }
    if (p.kind !== 'nav' || !(m.value > 0)) return;
    if (st.mode === 'note') {
      if (p.dir === 'up') st.octave = Math.min(9, st.octave + 1);
      else if (p.dir === 'down') st.octave = Math.max(0, st.octave - 1);
      else if (p.dir === 'right') { st.inKey = !st.inKey; toast(st.inKey ? 'Grid: in key' : 'Grid: chromatic'); }
    } else if (p.dir === 'up' || p.dir === 'down') st.drum = Math.max(-32, Math.min(64, st.drum + (p.dir === 'up' ? 16 : -16)));
    refresh();
  }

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
    if (m.type === 'cc' && m.value > 0) {
      const mode = Object.keys(MODE_CC).find((k) => MODE_CC[k] === m.number);
      if (mode) { setMode(mode); return true; }
    }
    const p = gridPress(m.type, m.number);
    if (!p) return false;
    if (st.mode !== 'session') { playPad(p, m); return true; }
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
    if (st.mode !== 'session') {
      const heldPitches = new Set(held.values());
      const scale = notes?.scale?.() || {};
      const pad = (col, row) => {
        const p = pitchOf(col, row);
        if (p == null) return [0];
        if (heldPitches.has(p)) return [NOTE_COLOR.held];
        if (st.mode === 'drum') return [DRUM_COLORS[drumBlock(col, row)]];
        const role = noteRole(p, scale);
        return [role === 'root' ? paletteOf(notes?.color?.()) || NOTE_COLOR.root : NOTE_COLOR[role]];
      };
      for (const msg of modeLights(pad, st.mode, shown)) send(st.device, msg);
      return;
    }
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
    for (const [name, cc] of Object.entries(MODE_CC)) {
      const msg = light('cc', cc, name === 'session' ? COLOR.playing : 1);
      const k = `${0xb0}:${cc}`;
      const was = shown.get(k);
      if (was && was[2] === msg[2]) continue;
      shown.set(k, msg);
      send(st.device, msg);
    }
  }

  return {
    state: st,
    handle,
    refresh,
    move,
    setMode,
    pitchOf,
    setDevice(name) { st.device = name; shown.clear(); session.setBox?.(name ? st.box : null); refresh(); },
    setOn(on) { st.on = on; if (!on) { st.device = null; session.setBox?.(null); } },
  };
}
