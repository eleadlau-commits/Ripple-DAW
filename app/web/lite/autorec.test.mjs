import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../../../core/lite.js';
import { thinnedSoFar } from './autorec.js';

test('a long automation pass previews as cheaply as a short one, and draws the same line', () => {
  // Five minutes of a hand on a fader (120 moves a second): the preview is drawn every frame.
  // Thinned twice (in pieces, then whole) it stays within 2% of the lane of the written line.
  // Unthinned it took about 22 ms a frame; the bound leaves room for slow CI runners.
  const pts = [];
  let v = 0.5;
  for (let i = 0; i < 36_000; i++) {
    v = Math.min(1, Math.max(0.01, v + Math.sin(i / 37) * 0.01 + Math.sin(i * 12.9898) * 0.002));
    pts.push([i / 120, v]);
  }
  const t1 = pts.at(-1)[0];
  const cache = { upto: 0, pts: [] };
  L.writeAutomation([], thinnedSoFar(cache, pts, 'gain'), 'gain', 0, t1, 0.5); // the pass so far, once
  const t0 = performance.now();
  let shown;
  for (let i = 0; i < 20; i++) shown = L.writeAutomation([], thinnedSoFar(cache, pts, 'gain'), 'gain', 0, t1, 0.5);
  const ms = (performance.now() - t0) / 20;
  assert.ok(ms < 6, `a frame's preview took ${ms.toFixed(2)} ms`);
  const written = L.writeAutomation([], pts, 'gain', 0, t1, 0.5);
  for (let t = 0; t < t1; t += 0.37) {
    const a = L.autoY('gain', L.valueAt(shown, t)), b = L.autoY('gain', L.valueAt(written, t));
    assert.ok(Math.abs(a - b) < 0.02, `at ${t.toFixed(2)} s: ${a} vs ${b}`);
  }
  // A short pass is left as it is.
  assert.equal(thinnedSoFar({ upto: 0, pts: [] }, pts.slice(0, 100), 'gain').length, 100);
});
