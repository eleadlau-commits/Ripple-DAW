// Automation lanes: where an envelope's points sit on the timeline and what a press on it
// grabs. Plain functions over a View-like object ({ x(t), time(x), y(lane) }) so Node tests them.

import { TRACK_H } from './view.js';
import * as L from '../../../core/lite.js';

export const AUTO_PAD = 8; // the envelope keeps this far from a lane's top and bottom
export const POINT_PX = 6; // how near a press must be to grab a point
export const LINE_PX = 5; // ...or a line between two

// A lane's envelope area, top and bottom in pixels.
export const band = (view, lane) => ({ top: view.y(lane) + AUTO_PAD, bottom: view.y(lane) + TRACK_H - AUTO_PAD });

export function pointY(view, lane, key, value) {
  const { top, bottom } = band(view, lane);
  return bottom - L.autoY(key, value) * (bottom - top);
}

export function valueAtY(view, lane, key, y) {
  const { top, bottom } = band(view, lane);
  return L.autoValue(key, (bottom - y) / (bottom - top));
}

// What a press at (x, y) on a lane's envelope grabs: { point: i }, { segment: i } (the line
// from point i to i + 1), or null.
export function grabAuto(points, view, lane, key, x, y) {
  let best = null, bestD = POINT_PX;
  points.forEach(([t, v], i) => {
    const d = Math.hypot(view.x(t) - x, pointY(view, lane, key, v) - y);
    if (d <= bestD) { best = { point: i }; bestD = d; }
  });
  if (best) return best;
  for (let i = 0; i + 1 < points.length; i++) {
    const xa = view.x(points[i][0]), xb = view.x(points[i + 1][0]);
    if (x <= xa || x >= xb) continue;
    // On the line, or on the curve where the segment is bent.
    const [, va, c] = points[i], vb = points[i + 1][1];
    const at = va + (vb - va) * L.curveShape((x - xa) / (xb - xa), c);
    if (Math.abs(pointY(view, lane, key, at) - y) <= LINE_PX) return { segment: i };
  }
  return null;
}

// Points with one added at (t, v), in time order; returns [points, its index].
export function addPoint(points, t, v) {
  const next = [...points.map((p) => [...p])];
  let i = next.findIndex((p) => p[0] > t);
  if (i < 0) i = next.length;
  next.splice(i, 0, [t, v]);
  return [next, i];
}

// Point i moved to (t, v), kept between its neighbours in time.
export function movePoint(points, i, t, v) {
  const lo = i > 0 ? points[i - 1][0] : 0;
  const hi = i + 1 < points.length ? points[i + 1][0] : Infinity;
  return points.map((p, k) => (k === i ? [Math.max(lo, Math.min(hi, Math.max(0, t))), v, ...p.slice(2)] : p));
}

// The line from point i to i + 1 moved up or down by dy (0..1 of the lane), both ends alike.
export function moveSegment(points, i, key, dy) {
  return points.map((p, k) => (k === i || k === i + 1 ? [p[0], L.autoValue(key, L.autoY(key, p[1]) + dy), ...p.slice(2)] : p));
}

// ---- Live 12's shapes and draw mode ----

// The shapes Insert Shape puts over a time selection (Live 12's envelope shapes).
export const SHAPES = [
  { id: 'rampUp', name: 'Ramp up' },
  { id: 'rampDown', name: 'Ramp down' },
  { id: 'sine', name: 'Sine' },
  { id: 'triangle', name: 'Triangle' },
  { id: 'square', name: 'Square' },
  { id: 'sawUp', name: 'Sawtooth' },
  { id: 'adsr', name: 'ADSR' },
];
const EPS = 0.001;
const SINE_STEPS = 16; // points a cycle: the lane draws it smooth, the engine plays the lines

// A shape's points over a..b (seconds) for an envelope of `key`, between lo and hi (0..1 of the
// lane, bottom to top): the repeating ones (sine, triangle, square, sawtooth) once every
// `period` seconds (whole cycles, at least one), the ramps and ADSR once across.
export function shapePoints(kind, a, b, key, { period = b - a, lo = 0, hi = 1 } = {}) {
  if (!(b > a)) return [];
  const v = (y) => L.autoValue(key, lo + (hi - lo) * Math.max(0, Math.min(1, y)));
  const len = b - a;
  const cycles = Math.max(1, Math.round(len / Math.max(EPS, period)));
  const cl = len / cycles;
  const pts = [];
  const each = (f) => { for (let k = 0; k < cycles; k++) f(a + k * cl, k === cycles - 1); };
  switch (kind) {
    case 'rampUp': return [[a, v(0)], [b, v(1)]];
    case 'rampDown': return [[a, v(1)], [b, v(0)]];
    case 'sine':
      each((s) => { for (let i = 0; i < SINE_STEPS; i++) pts.push([s + (i / SINE_STEPS) * cl, v(0.5 + 0.5 * Math.sin((2 * Math.PI * i) / SINE_STEPS))]); });
      pts.push([b, v(0.5)]);
      return pts;
    case 'triangle':
      each((s) => { pts.push([s, v(0)], [s + cl / 2, v(1)]); });
      pts.push([b, v(0)]);
      return pts;
    case 'square':
      each((s) => { pts.push([s, v(1)], [s + cl / 2 - EPS, v(1)], [s + cl / 2, v(0)], [s + cl - EPS, v(0)]); });
      return pts;
    case 'sawUp':
      each((s, last) => { pts.push([s, v(0)], [s + cl - EPS, v(1)]); if (last) pts.push([b, v(1)]); });
      return pts;
    case 'adsr':
      return [[a, v(0)], [a + len * 0.1, v(1)], [a + len * 0.3, v(0.6)], [a + len * 0.8, v(0.6)], [b, v(0)]];
    default: return [];
  }
}

// An envelope with `shape` (points inside a..b) in place of what it had over a..b: outside it
// is kept, and just outside each edge the old line's value, so the rest still plays as before.
// With no old envelope, the shape's last value holds after it.
export function insertShape(points, shape, a, b, key) {
  if (!shape.length) return points.map((p) => [...p]);
  // (The old edge points are written again, so painting the same place twice adds nothing.)
  const before = points.filter((p) => p[0] < a - EPS * 1.5).map((p) => [...p]);
  const after = points.filter((p) => p[0] > b + EPS * 1.5).map((p) => [...p]);
  const out = [...before];
  if (points.length && a - EPS >= 0) out.push([a - EPS, L.valueAt(points, a - EPS)]);
  out.push(...shape.map((p) => [Math.max(a, Math.min(b, p[0])), ...p.slice(1)]));
  if (points.length) out.push([b + EPS, L.valueAt(points, b + EPS)]);
  out.push(...after);
  return L.pointsOf(out, key);
}

// Draw mode (Live's pencil with the grid on): a press dragged across a lane paints steps, one
// per grid cell under the pointer, at the pointer's value. The cell holding `t` gets value v.
export function paintStep(points, t, grid, v, key) {
  if (!(grid > 0)) return points;
  const k = Math.floor(t / grid + 1e-9);
  const a = Math.max(0, k * grid), b = (k + 1) * grid;
  return insertShape(points, [[a, v], [b - EPS, v]], a, b, key);
}

// ---- Editing from the keyboard (Live 12.2's "Automation and Modulation Keyboard Workflow") ----
// A focused lane has an insert marker (seconds) and at most one selected breakpoint. With none
// selected: Left/Right move the marker along the grid, Alt+Left/Right jump it to the previous or
// next breakpoint, Enter selects the breakpoint at the marker or makes one there, Tab/Shift+Tab
// select the next/previous one. With one selected: Left/Right move it in time by the grid,
// Up/Down change its value, typing a number sets it, Delete deletes it, Enter commits, Escape
// cancels. Alt+Up/Down show the track's next/previous automated parameter (Shift: any of them).

// A breakpoint this close (seconds) to the insert marker is the one at it.
export const AT_EPS = 0.0015;
// What Up/Down change a value by, as a part of the lane's height (Shift: a tenth of that).
export const VALUE_STEP = 0.01;

// The breakpoint at time t (within AT_EPS, the nearest), or -1.
export function pointAt(points, t) {
  let best = -1, d = AT_EPS;
  points.forEach((p, i) => { const x = Math.abs(p[0] - t); if (x <= d) { best = i; d = x; } });
  return best;
}

// The breakpoint Tab (dir 1) or Shift+Tab (-1) selects: the one after (before) the selected one,
// or with none selected the first after (last before) the insert marker at t. -1 when there is none.
export function nextPoint(points, t, dir, sel = null) {
  if (sel != null) { const i = sel + dir; return i >= 0 && i < points.length ? i : -1; }
  if (dir > 0) return points.findIndex((p) => p[0] > t + AT_EPS);
  return points.findLastIndex((p) => p[0] < t - AT_EPS);
}

// The next grid line from time t towards dir (±1), seconds, on the song's bars under its tempo
// map. `unit` is the grid: { beats } (quarter notes, a beat or a part of one) or { bars }. A time
// on a line goes to the next; one between lines to the nearer line that way. Never before 0.
export function gridMove(map, t, dir, unit) {
  const b = L.beatAt(map, Math.max(0, t));
  let nb;
  if (unit.bars) {
    const ub = Math.max(1, Math.round(unit.bars));
    const { bar } = L.barAt(map, b + 1e-9);
    const lo = Math.floor(bar / ub) * ub;
    if (dir > 0) nb = L.barBeatOf(map, lo + ub);
    else nb = L.barBeatOf(map, b > L.barBeatOf(map, lo) + 1e-6 ? lo : lo - ub);
  } else {
    const step = unit.beats > 0 ? unit.beats : 1;
    const bar = L.barAt(map, b + 1e-9);
    const k = (b - bar.b0) / step;
    if (dir > 0) nb = Math.min(bar.b0 + bar.beats, bar.b0 + (Math.floor(k + 1e-6) + 1) * step);
    else if (k > 1e-6) nb = bar.b0 + (Math.ceil(k - 1e-6) - 1) * step;
    else {
      const prev = L.barAt(map, bar.b0 - 1e-6);
      nb = prev.b0 + Math.floor((prev.beats - 1e-6) / step) * step;
    }
  }
  return Math.max(0, L.timeAt(map, nb));
}

// Enter with nothing selected: the breakpoint at t, or a new one there on the envelope's line
// (or at `fallback`, the setting it has without automation). [points, index, added].
export function enterAt(points, t, fallback) {
  const i = pointAt(points, t);
  if (i >= 0) return [points, i, false];
  const v = L.valueAt(points, t) ?? fallback;
  const [next, k] = addPoint(points, t, v);
  return [next, k, true];
}

// Point i's value moved by dy (a part of the lane's height, as the lane draws it: dB for
// volume, a log scale for frequencies), in range.
export function stepValue(points, i, key, dy) {
  return points.map((p, k) => (k === i ? [p[0], L.autoValue(key, L.autoY(key, p[1]) + dy), ...p.slice(2)] : p));
}

// The lowest and highest values an envelope of `key` can be drawn at.
export const autoRange = (key) => [L.autoValue(key, 0), L.autoValue(key, 1)];

// Point i's value set to v (kept in the parameter's range, as the song keeps it).
export function setValue(points, i, key, v) {
  const x = L.pointsOf([[0, v]], key)[0]?.[1] ?? v;
  return points.map((p, k) => (k === i ? [p[0], x, ...p.slice(2)] : p));
}

// A value as the lane's readout shows it: volume and sends in dB, pan as 50L..C..50R, a
// plug-in's 0..1 as a percentage, a device setting in its unit.
export function autoValueText(key, v) {
  if (key === 'gain' || /^send[A-H]$/.test(key)) return v <= 0 ? '-inf dB' : `${(20 * Math.log10(v)).toFixed(1)} dB`;
  if (key === 'pan') { const p = Math.round(v * 50); return p === 0 ? 'C' : `${Math.abs(p)}${p < 0 ? 'L' : 'R'}`; }
  if (L.plugOfKey(key)) return `${Math.round(v * 100)}%`;
  return L.autoText(key, v) ?? `${+v.toFixed(3)}`;
}

// What a typed value means, in the units autoValueText shows: dB for volume and sends ("-inf",
// or a lone "-", is silence), -50..50 for pan (negative left; "12L", "12R" and "C" too), percent
// where the readout is a percentage, else the setting's own unit ("1.2k" is 1200). null when it
// isn't a number. Not clamped (setValue does that).
export function parseAutoValue(key, text) {
  const s = String(text ?? '').trim().toLowerCase().replace(/\s+/g, '');
  if (!s) return null;
  if (key === 'gain' || /^send[A-H]$/.test(key)) {
    if (s === '-' || /^-?inf/.test(s)) return 0;
    const db = Number(s.replace(/db$/, ''));
    return Number.isFinite(db) ? 10 ** (db / 20) : null;
  }
  if (key === 'pan') {
    if (s === 'c') return 0;
    const m = s.match(/^(-?\d*\.?\d+)([lr]?)$/);
    if (!m) return null;
    const n = Number(m[1]) * (m[2] === 'l' ? -1 : 1);
    return n / 50;
  }
  const m = s.match(/^(-?\d*\.?\d+)(k?)/);
  if (!m) return null;
  const n = Number(m[1]) * (m[2] ? 1000 : 1);
  const percent = L.plugOfKey(key) || /%$/.test(autoValueText(key, autoRange(key)[1]));
  return percent ? n / 100 : n;
}

// The parameters a track's lane can show, in the lane picker's order: the mixer's, each
// device's in the chain, any automated device that has left the chain, automated plug-in
// parameters (and `current`, when it is a plug-in's).
export function laneParamKeys(t, current = null) {
  const keys = L.AUTOMATABLE.filter((a) => !a.device).map((a) => a.key);
  for (const d of L.flatDevices(t.devices || [])) for (const p of L.deviceParams(d)) keys.push(L.devKey(d.id, p.field));
  const auto = Object.keys(t.automation || {});
  for (const k of auto) if (L.devOfKey(k) && !L.findDevice(t.devices || [], L.devOfKey(k).id)) keys.push(k);
  for (const k of new Set([...auto, current])) if (k && L.plugOfKey(k)) keys.push(k);
  return [...new Set(keys)];
}

// Alt+Up/Down: the next (dir 1) or previous (-1) of the track's automated parameters after
// `current`, round and round; with `all`, of every parameter it has (Shift+Alt). `current` when
// there is no other.
export function cycleParam(t, current, dir, all = false) {
  const every = laneParamKeys(t, current);
  const list = all ? every : every.filter((k) => t.automation?.[k]?.length || k === current);
  if (list.length < 2) return current;
  const i = list.indexOf(current);
  const at = i < 0 ? (dir > 0 ? -1 : 0) : i;
  return list[(at + dir + list.length) % list.length];
}
