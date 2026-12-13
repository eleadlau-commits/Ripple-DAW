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

// ---- Live 12.2's keyboard workflow ----
import { pointAt, nextPoint, gridMove, enterAt, stepValue, setValue, parseAutoValue, autoValueText, laneParamKeys, cycleParam, AT_EPS, VALUE_STEP } from './automation.js';

test('keys: the breakpoint at the insert marker, and Tab/Shift+Tab from it', () => {
  const pts = [[1, 0.2], [2, 0.5], [3, 0.9]];
  assert.equal(pointAt(pts, 2), 1);
  assert.equal(pointAt(pts, 2 + AT_EPS / 2), 1);
  assert.equal(pointAt(pts, 2.01), -1);
  // Nothing selected: the first after (last before) the marker; a breakpoint at it doesn't count.
  assert.equal(nextPoint(pts, 0, 1), 0);
  assert.equal(nextPoint(pts, 2, 1), 2);
  assert.equal(nextPoint(pts, 2, -1), 0);
  assert.equal(nextPoint(pts, 2.5, -1), 1);
  assert.equal(nextPoint(pts, 3.5, 1), -1);
  assert.equal(nextPoint(pts, 0.5, -1), -1);
  // One selected: its neighbours, and none past the ends.
  assert.equal(nextPoint(pts, 9, 1, 0), 1);
  assert.equal(nextPoint(pts, 9, -1, 1), 0);
  assert.equal(nextPoint(pts, 9, 1, 2), -1);
  assert.equal(nextPoint(pts, 9, -1, 0), -1);
});

test('keys: Left/Right step along the grid, on the bars of the tempo map', () => {
  // 120 bpm (0.5 s a beat), 4/4, bar one at 0.
  const map = L.tempoMap(L.tempoOf({ tempo: { bpm: 120, beats: 4 } }));
  assert.equal(gridMove(map, 0, 1, { beats: 1 }), 0.5);
  assert.equal(gridMove(map, 0.5, -1, { beats: 1 }), 0);
  assert.equal(gridMove(map, 0, -1, { beats: 1 }), 0, 'never before the start');
  // Between lines: to the nearer line that way.
  assert.equal(gridMove(map, 0.6, 1, { beats: 1 }), 1);
  assert.equal(gridMove(map, 0.6, -1, { beats: 1 }), 0.5);
  assert.equal(gridMove(map, 0.6, 1, { beats: 0.25 }), 0.625);
  // Shift: a bar.
  assert.equal(gridMove(map, 0.6, 1, { bars: 1 }), 2);
  assert.equal(gridMove(map, 2, 1, { bars: 1 }), 4);
  assert.equal(gridMove(map, 2, -1, { bars: 1 }), 0);
  assert.equal(gridMove(map, 4.3, -1, { bars: 2 }), 4);
  assert.equal(gridMove(map, 4, -1, { bars: 2 }), 0);
  // A 7/8 bar (3.5 quarters) after two 4/4 bars: a beat step stops at its end, then goes on
  // from the next bar line; back over the line lands on the bar's last whole beat.
  const odd = L.tempoMap(L.tempoOf({ tempo: { bpm: 60, beats: 4, sigs: [{ bar: 3, beats: 7, unit: 8 }] } }));
  assert.equal(gridMove(odd, 11, 1, { beats: 1 }), 11.5);
  assert.equal(gridMove(odd, 11.5, 1, { beats: 1 }), 12.5);
  assert.equal(gridMove(odd, 11.5, -1, { beats: 1 }), 11);
  // Under a ramp, a step is a beat of the song, not of seconds.
  const ramp = L.tempoMap(L.tempoOf({ tempo: { bpm: 60, beats: 4, ramp: true, points: [{ b: 8, bpm: 120 }] } }));
  let t = 0;
  for (let i = 0; i < 6; i++) t = gridMove(ramp, t, 1, { beats: 1 });
  assert.ok(Math.abs(t - L.timeAt(ramp, 6)) < 1e-9);
});

test('keys: Enter selects the breakpoint at the marker, or makes one on the line', () => {
  const pts = [[1, 0.2], [3, 0.6]];
  const [same, i, added] = enterAt(pts, 3, 0.5);
  assert.equal(same, pts);
  assert.deepEqual([i, added], [1, false]);
  const [more, k, made] = enterAt(pts, 2, 0.5);
  assert.deepEqual(more, [[1, 0.2], [2, 0.4], [3, 0.6]]);
  assert.deepEqual([k, made], [1, true]);
  // No envelope yet: the setting it has without one.
  assert.deepEqual(enterAt([], 2, 0.75), [[[2, 0.75]], 0, true]);
});

test('keys: Up/Down step the value as the lane draws it; typed values in its units', () => {
  // Volume: a step is 1% of the lane, which is drawn from -60 to +6 dB.
  const up = stepValue([[0, 1]], 0, 'gain', VALUE_STEP)[0][1];
  assert.ok(Math.abs(20 * Math.log10(up) - 0.66) < 1e-9);
  assert.ok(Math.abs(stepValue([[0, 0]], 0, 'pan', VALUE_STEP)[0][1] - 0.02) < 1e-12);
  assert.equal(stepValue([[0, 1, 0.5]], 0, 'pan', 1)[0][2], 0.5, 'the curve is kept');
  // Kept in range.
  assert.equal(stepValue([[0, 1]], 0, 'pan', 1)[0][1], 1);
  assert.equal(setValue([[0, 0]], 0, 'pan', 3)[0][1], 1);
  assert.equal(setValue([[0, 0]], 0, 'gain', 9)[0][1], 4);
  // Typed: dB for volume and sends, -50..50 or L/R for pan, the unit (with k) for devices.
  assert.ok(Math.abs(parseAutoValue('gain', '-6') - 10 ** (-6 / 20)) < 1e-12);
  assert.equal(parseAutoValue('gain', '-inf'), 0);
  assert.equal(parseAutoValue('gain', '-'), 0);
  assert.equal(parseAutoValue('sendA', '0'), 1);
  assert.equal(parseAutoValue('pan', '-25'), -0.5);
  assert.equal(parseAutoValue('pan', '25L'), -0.5);
  assert.equal(parseAutoValue('pan', '10r'), 0.2);
  assert.equal(parseAutoValue('pan', 'c'), 0);
  assert.equal(parseAutoValue('eqMidFreq', '1.2k'), 1200);
  assert.equal(parseAutoValue('eqMid', '-3.5'), -3.5);
  assert.equal(parseAutoValue('plug:0:3', '40'), 0.4);
  assert.equal(parseAutoValue('gain', 'x'), null);
  assert.equal(parseAutoValue('gain', ''), null);
  // The readout says it the same way.
  assert.equal(autoValueText('gain', 10 ** (-6 / 20)), '-6.0 dB');
  assert.equal(autoValueText('pan', -0.5), '25L');
  assert.equal(autoValueText('pan', 0), 'C');
  assert.equal(autoValueText('eqMidFreq', 1200), '1.20 kHz');
  assert.equal(autoValueText('plug:0:3', 0.4), '40%');
});

test('keys: Alt+Up/Down go round the automated parameters, Shift+Alt round all of them', () => {
  const eq = { id: 'e1', kind: 'eq', on: true };
  const t = { devices: [eq], automation: { gain: [[0, 1]], [L.devKey('e1', 'mid')]: [[0, 3]], 'plug:0:7': [[0, 0.5]] } };
  const keys = laneParamKeys(t);
  assert.deepEqual(keys.slice(0, 4), ['gain', 'pan', 'sendA', 'sendB']);
  assert.ok(keys.includes(L.devKey('e1', 'mid')) && keys.at(-1) === 'plug:0:7');
  const mid = L.devKey('e1', 'mid');
  assert.equal(cycleParam(t, 'gain', 1), mid);
  assert.equal(cycleParam(t, mid, 1), 'plug:0:7');
  assert.equal(cycleParam(t, 'plug:0:7', 1), 'gain', 'round');
  assert.equal(cycleParam(t, 'gain', -1), 'plug:0:7');
  // From a parameter with no envelope, onto the automated ones.
  assert.equal(cycleParam(t, 'pan', 1), mid);
  // All: the next in the picker's order.
  assert.equal(cycleParam(t, 'gain', 1, true), 'pan');
  assert.equal(cycleParam({ devices: [], automation: { gain: [[0, 1]] } }, 'gain', 1), 'gain', 'nothing else automated');
});
