// Session loop recording's takes: passes cut from one recording, the pass a slot plays, and a
// comp rendered from the takes with equal-power crossfades. node --test app/web/lite/slottakes.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { slotPasses, playedPass, renderComp } from './takes.js';
import { snapTo, takeBeat } from './slottakes-ui.js';
import { recordLength } from './session.js';
import * as L from '../../../core/lite.js';

const tempo = { bpm: 120, beats: 4, startOffset: 0 }; // a bar is 2 s: 96000 frames

test('a record length counts bars from where the recording starts', () => {
  assert.equal(recordLength(96000, 0, tempo), null, 'Free');
  assert.equal(recordLength(96000, 1, tempo), 96000);
  assert.equal(recordLength(0, 4, { ...tempo, beats: 3 }), 4 * 72000);
});

test('three loop passes make three takes; the last full one plays', () => {
  const len = 96000;
  const passes = slotPasses(1000, 1000 + 3 * len, len);
  assert.deepEqual(passes, [{ from: 1000, to: 97000, full: true }, { from: 97000, to: 193000, full: true }, { from: 193000, to: 289000, full: true }]);
  assert.equal(playedPass(passes), 2);
  // Stopped a bar into a fourth: it is a take too (padded), but the third still plays.
  const more = slotPasses(0, 3 * len + 24000, len);
  assert.equal(more.length, 4);
  assert.equal(more[3].full, false);
  assert.equal(playedPass(more), 2);
  // Stopped just after a wrap: the sliver is dropped.
  assert.equal(slotPasses(0, 2 * len + 100, len).length, 2);
  assert.deepEqual(slotPasses(0, 0, len), []);
});

test('a swipe comp plays the chosen spans, crossfading with equal power where they meet', () => {
  const n = 48000, rate = 48000;
  const one = (v) => ({ left: new Float32Array(n).fill(v), right: new Float32Array(n).fill(v) });
  const takes = new Map([['a', one(1)], ['b', one(-1)]]);
  // Take b from 0.25 s to 0.5 s in a comp of a.
  const comp = L.compSpans({ kind: 'audio', takes: [{ id: 'a', seconds: 1 }, { id: 'b', seconds: 1 }], comp: [{ from: 0, to: 1, take: 'a' }] }, 'b', 0.25, 0.5);
  const { left, right } = renderComp(comp, takes, n, rate, 0.01);
  assert.equal(left[100], 1, 'a before');
  assert.equal(left[Math.round(0.375 * rate)], -1, 'b in its span');
  assert.equal(left[Math.round(0.75 * rate)], 1, 'a after');
  assert.equal(right[Math.round(0.375 * rate)], -1);
  // At the cut, each side is at -3 dB (equal power): sin² + cos² = 1 through the fade.
  const cut = Math.round(0.25 * rate), h = 240;
  const gIn = Math.sin(((h + 0.5) / (2 * h)) * (Math.PI / 2)), gOut = Math.cos(((h + 0.5) / (2 * h)) * (Math.PI / 2));
  assert.ok(Math.abs(left[cut] - (gOut - gIn)) < 1e-6, `a fades out as b fades in: ${left[cut]}`);
  assert.ok(Math.abs(gIn * gIn + gOut * gOut - 1) < 1e-9);
  assert.equal(left[cut - h - 1], 1, 'the fade is 10 ms, centred on the cut');
  assert.equal(left[cut + h + 1], -1);
  // One take for the whole comp: it plays as it is.
  const whole = renderComp([{ from: 0, to: 1, take: 'b' }], takes, n, rate);
  assert.ok(whole.left.every((v) => v === -1));
});

test('swipes snap to sixteenths in the takes\' unit', () => {
  const audio = { kind: 'audio', warp: { on: true, bpm: 120 }, loop: 4, takes: [{ id: 'a', seconds: 2 }] };
  assert.equal(takeBeat(audio), 0.5);
  assert.equal(snapTo(0.3, takeBeat(audio), 2), 0.25);
  assert.equal(snapTo(1.99, takeBeat(audio), 2), 2);
  assert.equal(takeBeat({ kind: 'midi' }), 1);
  assert.equal(snapTo(1.1, 1, 4), 1);
});
