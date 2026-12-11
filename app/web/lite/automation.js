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
