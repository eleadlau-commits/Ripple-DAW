import { test } from 'node:test';
import assert from 'node:assert/strict';
import { laneParams, laneView } from './retlanes.js';
import { stepDevice } from './chainnav.js';
import { infoParts } from './info.js';
import { pointY, valueAtY } from './automation.js';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';

test('a return lane offers its mixer controls (sends only to later returns) and its devices; the master its volume and devices', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Lanes' }, 1000);
  L.addReturn(w, room.id, 'delay');
  const rets = L.returnsOf(M.roomOf(w, room.id));
  const a = laneParams(rets[0], L.RETURN_LANE, rets.length);
  const mixer = a[0][1].map((x) => x.key);
  assert.ok(mixer.includes('gain') && mixer.includes('pan'));
  assert.ok(!mixer.includes('sendA'), 'not to itself');
  assert.ok(mixer.includes('sendB') && mixer.includes('sendC') && !mixer.includes('sendD'), 'to the returns after it, that there are');
  assert.ok(!laneParams(rets[2], L.RETURN_LANE + 2, 3)[0][1].some((x) => /^send/.test(x.key)), 'the last return sends nowhere');
  assert.ok(a.length > 1 && a[1][1].every((x) => L.devOfKey(x.key)), 'then its devices, by instance');
  const m = laneParams(L.masterOf(M.roomOf(w, room.id)), L.MASTER_LANE);
  assert.deepEqual(m[0][1].map((x) => x.key), ['gain']);
  assert.ok(m.some((g) => g[0] === 'EQ') && m.slice(1).every((g) => g[1].every((x) => L.devOfKey(x.key))), 'then its devices');
});

test('a lane draws its envelope in its own space (top at 0) on the song time scale', () => {
  const view = { x: (t) => (t - 1) * 100, time: (x) => 1 + x / 100, pps: 100 };
  const v = laneView(view);
  assert.equal(v.x(2), 100);
  assert.equal(v.y(), 0);
  const top = pointY(v, L.RETURN_LANE, 'pan', 1), bottom = pointY(v, L.RETURN_LANE, 'pan', -1);
  assert.equal(top, 8);
  assert.equal(bottom, 64);
  assert.equal(valueAtY(v, L.MASTER_LANE, 'gain', 64), 0);
});

test('← → Home End step along the chain, clamped at its ends', () => {
  assert.equal(stepDevice(0, 3, 'ArrowRight'), 1);
  assert.equal(stepDevice(2, 3, 'ArrowRight'), 2);
  assert.equal(stepDevice(0, 3, 'ArrowLeft'), 0);
  assert.equal(stepDevice(1, 3, 'Home'), 0);
  assert.equal(stepDevice(0, 3, 'End'), 2);
  assert.equal(stepDevice(-1, 3, 'ArrowLeft'), 2);
  assert.equal(stepDevice(-1, 3, 'ArrowRight'), 0);
  assert.equal(stepDevice(0, 0, 'ArrowRight'), -1);
});

test('the Info View splits a control\'s help into its name and what it does', () => {
  assert.deepEqual(infoParts('Volume: drag up or down, double-click for 0 dB'), ['Volume', 'drag up or down, double-click for 0 dB']);
  assert.deepEqual(infoParts('Play or stop (Space)', 'Play'), ['Play', 'Play or stop (Space)']);
  assert.deepEqual(infoParts('Arm for recording (A)'), ['Arm for recording (A)', 'Arm for recording (A)']);
  assert.equal(infoParts(''), null);
});
