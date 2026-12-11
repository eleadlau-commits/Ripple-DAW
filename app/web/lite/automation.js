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
