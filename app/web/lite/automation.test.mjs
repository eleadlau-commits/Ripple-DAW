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
