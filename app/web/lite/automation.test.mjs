import test from 'node:test';
import assert from 'node:assert/strict';
import { grabAuto, addPoint, movePoint, moveSegment, pointY, valueAtY, band } from './automation.js';

// 100 px per second, lane 0 starting at y 0.
const view = { x: (t) => t * 100, time: (x) => x / 100, y: (lane) => lane * 72 };

test('points and lines are grabbed where they are drawn', () => {
  const pts = [[1, 0], [3, 1]];
  const y0 = pointY(view, 0, 'pan', 0), y1 = pointY(view, 0, 'pan', 1);
  assert.equal(y1, band(view, 0).top);
  assert.deepEqual(grabAuto(pts, view, 0, 'pan', 102, y0 + 2), { point: 0 });
  assert.deepEqual(grabAuto(pts, view, 0, 'pan', 300, y1), { point: 1 });
  assert.deepEqual(grabAuto(pts, view, 0, 'pan', 200, (y0 + y1) / 2 + 3), { segment: 0 });
  assert.equal(grabAuto(pts, view, 0, 'pan', 200, y1), null);
  assert.ok(Math.abs(valueAtY(view, 0, 'pan', (y0 + y1) / 2) - 0.5) < 1e-9);
});

test('adding, moving and lifting points', () => {
  const [pts, i] = addPoint([[0, 0], [2, 1]], 1, 0.5);
  assert.equal(i, 1);
  assert.deepEqual(pts, [[0, 0], [1, 0.5], [2, 1]]);
  assert.deepEqual(movePoint(pts, 1, 5, 0.2)[1], [2, 0.2], 'kept before the next point');
  assert.deepEqual(movePoint(pts, 0, -3, 0)[0], [0, 0]);
  const up = moveSegment([[0, 0], [1, 0.5], [2, 1]], 0, 'pan', 0.25);
  assert.deepEqual(up.map((p) => p[1]), [0.5, 1, 1], 'a quarter of the lane up');
});

import { shapePoints, insertShape, paintStep, SHAPES } from './automation.js';
import * as L from '../../../core/lite.js';

test('Live 12 shapes fill a time selection, keeping the envelope around it', () => {
  for (const s of SHAPES) assert.ok(shapePoints(s.id, 1, 3, 'pan').length >= 2, s.id);
  const sine = shapePoints('sine', 0, 2, 'pan', { period: 1 });
  assert.equal(sine.length, 33, 'two cycles of 16 points and the end');
  assert.ok(Math.abs(L.valueAt(sine, 0.25) - 1) < 1e-9, 'top a quarter in');
  assert.ok(Math.abs(L.valueAt(sine, 0.75) + 1) < 1e-9, 'bottom three quarters in');
  // Over an envelope: the old line stays outside, its values meet the shape's edges.
  const old = [[0, -0.5], [10, -0.5]];
  const out = insertShape(old, shapePoints('rampUp', 2, 4, 'pan'), 2, 4, 'pan');
  assert.equal(L.valueAt(out, 1), -0.5);
  assert.equal(L.valueAt(out, 5), -0.5);
  assert.equal(L.valueAt(out, 3), 0);
  const sq = shapePoints('square', 0, 1, 'pan');
  assert.equal(L.valueAt(sq, 0.25), 1);
  assert.equal(L.valueAt(sq, 0.75), -1);
  const adsr = shapePoints('adsr', 0, 10, 'gain', { lo: 0, hi: 1 });
  assert.equal(adsr[0][1], 0);
  assert.equal(adsr.at(-1)[1], 0);
});

test('draw mode paints a step per grid cell, and painting again adds nothing', () => {
  let pts = paintStep([], 0.3, 0.5, 0.8, 'pan');
  assert.equal(L.valueAt(pts, 0.1), 0.8);
  pts = paintStep(pts, 0.7, 0.5, -0.2, 'pan');
  assert.equal(L.valueAt(pts, 0.2), 0.8);
  assert.equal(L.valueAt(pts, 0.8), -0.2);
  const n = pts.length;
  pts = paintStep(pts, 0.6, 0.5, -0.2, 'pan');
  assert.equal(pts.length, n);
});
