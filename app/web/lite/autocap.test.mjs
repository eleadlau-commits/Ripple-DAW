// Capture Automation (autocap.js). node --test app/web/lite/autocap.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { createAutoCapture, passesOf, writePasses } from './autocap.js';

function rig() {
  const s = { t: 0, w: 0, live: true, clip: null };
  const cap = createAutoCapture({ now: () => s.t, wall: () => s.w, live: () => s.live, window: (bars) => bars * 2, target: () => s.clip, before: () => 0.5 });
  return { s, cap };
}

test('moves are kept only while playing and not recording, for the last bars', () => {
  const { s, cap } = rig();
  cap.bars = 4; // 8 s at 2 s a bar
  s.live = false;
  cap.record(0, 'gain', 0.2);
  assert.equal(cap.size, 0);
  s.live = true;
  for (let i = 0; i <= 20; i++) { s.t = i; s.w = i * 1000; cap.record(0, 'gain', i / 20); }
  assert.equal(cap.size, 9); // 12..20 s: the last 8 s
  cap.bars = 3; // not a choice: 8
  assert.equal(cap.bars, 8);
  const got = cap.take();
  assert.equal(got.length, 1);
  assert.equal(got[0].passes.length, 1);
  assert.equal(cap.size, 0);
});

test('a loop coming round starts a new pass; passes are written in order over the old line', () => {
  const moves = [{ t: 1, v: 0.2 }, { t: 2, v: 0.4 }, { t: 3, v: 0.6 }, { t: 1.5, v: 0.9 }, { t: 2.5, v: 1 }];
  const ps = passesOf(moves);
  assert.equal(ps.length, 2);
  assert.deepEqual(ps[0], { t0: 1, t1: 3, pts: [[1, 0.2], [2, 0.4], [3, 0.6]] });
  const base = [[0, 0.5], [10, 0.5]];
  const out = writePasses(base, ps, 'pan', 0);
  const at = (t) => { for (let i = 1; i < out.length; i++) if (out[i][0] >= t) { const [a, b] = [out[i - 1], out[i]]; return a[1] + ((b[1] - a[1]) * (t - a[0])) / (b[0] - a[0] || 1); } return out.at(-1)[1]; };
  assert.ok(Math.abs(at(2.5) - 1) < 1e-6, 'the later pass wins');
  assert.ok(Math.abs(at(1.2) - 0.24) < 0.02, 'the first pass stays before it');
  assert.ok(Math.abs(at(8) - 0.5) < 1e-6, 'the old line after');
});

test('moves over a Session clip are kept apart, in the clip\'s own time', () => {
  const { s, cap } = rig();
  s.clip = { lane: 2, scene: 'a', local: (t) => t % 4 };
  for (const t of [1, 2, 5]) { s.t = t; s.w = t * 100; cap.record(2, 'pan', t / 10); }
  s.clip = null;
  s.t = 6; s.w = 600;
  cap.record(2, 'pan', 0.9);
  const got = cap.take();
  assert.equal(got.length, 2);
  const inClip = got.find((g) => g.clip);
  assert.deepEqual(inClip.passes.map((p) => p.pts.map((x) => x[0])), [[1, 2], [1]]);
  assert.equal(got.find((g) => !g.clip).passes[0].t0, 6);
  assert.equal(inClip.before, 0.5);
});
