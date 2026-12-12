// Push 2's display: what it shows, drawn by the page and sent to the desktop app, which writes
// it over USB (ripple-native push_display.rs; the format is Ableton's published "Ableton Push 2
// MIDI and Display Interface Manual", see surface-push.js). The Control Surface panel shows the
// same picture, so it can be seen without a Push.
//
// 960 × 160, in eight columns of 120 that sit over the encoders and the buttons above and below:
// - the upper row: what the upper buttons pick (the device's banks, or the mixer's pages);
// - the middle: the eight encoders' names, values and bars (the selected device's bank, or the
//   box's tracks' volume, pan or a send), the bars in the track's colour;
// - a band with the target track's clip (its notes, the playhead) and what the surface is doing
//   (the pad mode, Repeat and its rate, the touch strip, Fixed Length);
// - the lower row: the box's tracks (the lower buttons select them), or Fixed Length's lengths
//   while it is held.
//
// A frame is sent only when what it shows changes (the playhead by sixteenths), 15 a second at
// most, as 16-bit pixels packed as runs (pack()).

import { DISPLAY } from './surface-push.js';
import { MIX_PAGES } from './surface.js';
import { bankOf } from './surfaces/devices.js';
import { FIXED_BARS } from './surface-depth.js';
import { REPEAT_RATES } from './surface-push.js';

const { width: W, height: H } = DISPLAY;
const COL = W / 8;
export const MIN_GAP = 1 / 15; // seconds between frames at most

// ---- Pixels ----

// RGBA bytes (a canvas's ImageData) as the display's 16-bit pixels (blue in the top 5 bits, green
// the middle 6, red the low 5).
export function to565(rgba) {
  const out = new Uint16Array(rgba.length / 4);
  for (let i = 0, j = 0; j < out.length; i += 4, j++) out[j] = ((rgba[i + 2] >> 3) << 11) | ((rgba[i + 1] >> 2) << 5) | (rgba[i] >> 3);
  return out;
}

// Pixels packed as runs: [count u16 LE, pixel u16 LE]... (what push_display.rs unpacks).
export function pack(px) {
  const out = new Uint8Array(px.length * 4);
  let o = 0;
  for (let i = 0; i < px.length;) {
    let n = 1;
    while (i + n < px.length && px[i + n] === px[i] && n < 65535) n++;
    out[o++] = n & 255; out[o++] = n >> 8; out[o++] = px[i] & 255; out[o++] = px[i] >> 8;
    i += n;
  }
  return out.subarray(0, o);
}

export function unpack(bytes) {
  const out = [];
  for (let i = 0; i + 3 < bytes.length; i += 4) {
    const n = bytes[i] | (bytes[i + 1] << 8), p = bytes[i + 2] | (bytes[i + 3] << 8);
    for (let k = 0; k < n; k++) out.push(p);
  }
  return Uint16Array.from(out);
}

export function base64(bytes) {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

// ---- What it shows ----

const pct = (v) => `${Math.round(v * 100)}`;
const panText = (v) => (Math.abs(v - 0.5) < 0.01 ? 'C' : v < 0.5 ? `${Math.round((0.5 - v) * 200)}L` : `${Math.round((v - 0.5) * 200)}R`);
const MODE_NAMES = { session: 'Session', note: 'Note', drum: 'Drum', steps: 'Steps', custom: 'Custom' };

// The picture as data: st (surface.js's state), depth (surface-depth.js's state), device() and
// control (devices.js), mixer (surface-app.js: lanes, name, color, selected, sends), clip() →
// { name, color, notes, len, at } | null.
export function displayModel({ st, depth = null, device = () => null, control = null, mixer = null, clip = () => null }) {
  const lanes = (mixer?.lanes() || []).slice(st.box.track, st.box.track + 8);
  const get = (t) => control?.get(t) ?? 0;
  let head, upper, sel, cells;
  if (st.enc === 'mix') {
    const pages = Math.min(MIX_PAGES.length, 2 + (mixer?.sends?.() ?? 2));
    const [key, name] = MIX_PAGES[st.mix];
    head = `Mixer · ${name}`;
    upper = MIX_PAGES.slice(0, pages).map((p) => p[1]);
    sel = st.mix;
    cells = lanes.map((lane) => {
      const v = get(`track:${lane}:${key}`);
      return { name: mixer?.name?.(lane) || `${lane + 1}`, value: v, text: key === 'pan' ? panText(v) : pct(v), color: mixer?.color(lane) || null, centre: key === 'pan' };
    });
  } else {
    const d = device();
    if (d) {
      const b = bankOf(d.params, st.devId === d.id ? st.bank : 0);
      head = `${d.name} · bank ${b.bank + 1} of ${b.banks}`;
      upper = Array.from({ length: b.banks }, (_, i) => `Bank ${i + 1}`);
      sel = b.bank;
      cells = b.params.map((p) => { const v = get(p.target); return { name: p.name, value: v, text: pct(v), color: null }; });
    } else {
      head = 'Select a device';
      upper = [];
      sel = -1;
      cells = [];
    }
  }
  const hold = depth?.held?.has('fixedLength');
  const lower = hold
    ? FIXED_BARS.map((n) => ({ name: `${n} bar${n === 1 ? '' : 's'}`, color: null, sel: n === depth.bars }))
    : lanes.map((lane) => ({ name: mixer?.name?.(lane) || `${lane + 1}`, color: mixer?.color(lane) || null, sel: lane === mixer?.selected() }));
  const mode = [MODE_NAMES[st.mode] + (st.mode === 'note' ? (st.inKey ? ' · in key' : ' · chromatic') : '')];
  if (depth?.repeat) mode.push(`Repeat ${REPEAT_RATES[depth.rate].name}`);
  if (depth) mode.push(depth.strip === 'mod' ? 'Strip: mod' : 'Strip: bend');
  const c = clip();
  return {
    head,
    upper: upper.slice(0, 8),
    sel,
    cells: cells.slice(0, 8),
    mode: mode.join(' · '),
    clip: c ? { name: c.name, color: c.color, len: c.len, at: c.at == null ? null : Math.floor(c.at * 4) / 4, notes: c.notes.slice(0, 512).map((n) => [n.p, n.t, n.d]) } : null,
    lower,
    hold: !!hold,
  };
}

// ---- Drawing ----

const FONT = 'system-ui, "Segoe UI", sans-serif';

function text(ctx, s, x, y, w, { size = 15, color = '#e8e8e8', bold = false, align = 'left' } = {}) {
  ctx.font = `${bold ? '600 ' : ''}${size}px ${FONT}`;
  ctx.fillStyle = color;
  ctx.textAlign = align;
  ctx.textBaseline = 'alphabetic';
  let t = String(s);
  while (t.length > 1 && ctx.measureText(t).width > w) t = t.slice(0, -1);
  if (t !== String(s)) t = `${t.slice(0, -1)}…`;
  ctx.fillText(t, align === 'center' ? x + w / 2 : x, y);
}

// Draws the model on a 960 × 160 2D context.
export function drawDisplay(ctx, m) {
  ctx.fillStyle = '#000';
  ctx.fillRect(0, 0, W, H);
  // The upper row.
  for (let i = 0; i < 8; i++) {
    const x = i * COL;
    if (m.upper[i] == null) continue;
    if (i === m.sel) { ctx.fillStyle = '#e8e8e8'; ctx.fillRect(x + 6, 2, COL - 12, 20); }
    text(ctx, m.upper[i], x + 6, 17, COL - 12, { size: 13, color: i === m.sel ? '#000' : '#9a9a9a', align: 'center' });
  }
  text(ctx, m.head, 8, 42, W - 16, { size: 13, color: '#9a9a9a' });
  // The encoders.
  for (let i = 0; i < 8; i++) {
    const c = m.cells[i];
    if (!c) continue;
    const x = i * COL + 8, w = COL - 16;
    text(ctx, c.name, x, 62, w, { size: 15, bold: true });
    text(ctx, c.text, x, 82, w, { size: 14, color: '#bdbdbd' });
    ctx.fillStyle = '#2a2a2a';
    ctx.fillRect(x, 90, w, 6);
    ctx.fillStyle = c.color || '#46d1e0';
    const v = Math.max(0, Math.min(1, c.value ?? 0));
    if (c.centre) { const a = Math.min(0.5, v), b = Math.max(0.5, v); ctx.fillRect(x + a * w, 90, Math.max(2, (b - a) * w), 6); }
    else ctx.fillRect(x, 90, v * w, 6);
  }
  // The clip band.
  const y0 = 102, h = 34;
  ctx.fillStyle = '#111';
  ctx.fillRect(0, y0, W, h);
  text(ctx, m.clip ? m.clip.name : 'No clip', 8, y0 + 15, COL * 2 - 16, { size: 13, bold: true, color: m.clip?.color || '#9a9a9a' });
  text(ctx, m.mode, 8, y0 + 30, COL * 2 - 16, { size: 12, color: '#9a9a9a' });
  if (m.clip && m.clip.len > 0) {
    const x0 = COL * 2, w = W - x0 - 8;
    const ps = m.clip.notes.map((n) => n[0]);
    const lo = ps.length ? Math.min(...ps) : 60, hi = ps.length ? Math.max(...ps) : 60;
    const rows = Math.max(1, hi - lo + 1), rh = Math.max(1, Math.min(4, (h - 4) / rows));
    ctx.fillStyle = m.clip.color || '#46d1e0';
    for (const [p, t, d] of m.clip.notes) {
      if (t >= m.clip.len) continue;
      ctx.fillRect(x0 + (t / m.clip.len) * w, y0 + h - 2 - (p - lo + 1) * rh, Math.max(2, (Math.min(d, m.clip.len - t) / m.clip.len) * w - 1), Math.max(1, rh - 1));
    }
    if (m.clip.at != null) {
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(x0 + ((((m.clip.at % m.clip.len) + m.clip.len) % m.clip.len) / m.clip.len) * w, y0, 2, h);
    }
  }
  // The lower row.
  for (let i = 0; i < 8; i++) {
    const c = m.lower[i];
    if (!c) continue;
    const x = i * COL;
    if (c.sel) { ctx.fillStyle = '#e8e8e8'; ctx.fillRect(x + 6, 140, COL - 12, 18); }
    else if (c.color) { ctx.fillStyle = c.color; ctx.fillRect(x + 6, 156, COL - 12, 3); }
    text(ctx, c.name, x + 6, 154, COL - 12, { size: 13, color: c.sel ? '#000' : '#e8e8e8', align: 'center' });
  }
}

// ---- The display ----

// grid (surface.js), depth (surface-depth.js), device(), control, mixer, clip() as for
// displayModel; out(base64 | '') sends a frame to the desktop app (null: none); canvas() a fresh
// 960 × 160 canvas (null where there is none: the model is still made, for the tests); now() in
// seconds.
export function createPushDisplay({ grid, depth = null, device = () => null, control = null, mixer = null, clip = () => null, out = null, canvas = defaultCanvas, now = () => performance.now() / 1000 }) {
  // The canvas is made when it is first needed (no Push, no panel: none).
  let cv, ctx = null;
  const surfaceOf = () => {
    if (cv === undefined) {
      cv = canvas?.() || null;
      if (cv) { cv.width = W; cv.height = H; }
      ctx = cv?.getContext('2d', { willReadFrequently: true }) || null;
    }
    return cv;
  };
  const st = { key: '', at: -Infinity, sent: false, frames: 0, last: null, model: null, preview: false };

  // Whether there is anything to draw for: a Push 2 on the desktop app, or the panel's picture.
  const wanted = () => (!!grid.state.device && !!grid.state.surface?.display && !!out) || st.preview;

  function frame() {
    if (!wanted()) {
      if (st.sent) { out?.(''); st.sent = false; st.key = ''; }
      return false;
    }
    const model = displayModel({ st: grid.state, depth: depth?.state || null, device, control, mixer, clip });
    const key = JSON.stringify(model);
    const t = now();
    if (key === st.key || t - st.at < MIN_GAP) return false;
    st.key = key;
    st.at = t;
    st.model = model;
    st.frames++;
    surfaceOf();
    if (!ctx) return true;
    drawDisplay(ctx, model);
    if (out && grid.state.device && grid.state.surface?.display) {
      st.last = pack(to565(ctx.getImageData(0, 0, W, H).data));
      out(base64(st.last));
      st.sent = true;
    }
    return true;
  }

  return {
    state: st,
    frame,
    get canvas() { return surfaceOf(); },
    // The panel shows the picture while it is open.
    setPreview(on) { st.preview = !!on; if (on) st.key = ''; },
  };
}

function defaultCanvas() {
  return typeof document !== 'undefined' && typeof document.createElement === 'function' ? document.createElement('canvas') : null;
}
