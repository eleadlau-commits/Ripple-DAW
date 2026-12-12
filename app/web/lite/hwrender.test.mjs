// node --test app/web/lite/hwrender.test.mjs
// Hardware in freeze and export (M23 referee bug 2): the mode a render takes, the desktop
// engine's real-time link, and the time left the bar shows.
import test from 'node:test';
import assert from 'node:assert/strict';
import { renderMode, realtimeLink, timeLeft } from './hwrender.js';

test('a render that hears hardware plays in real time on the desktop and is refused in the browser', () => {
  assert.equal(renderMode(false, false), 'offline');
  assert.equal(renderMode(false, true), 'offline');
  assert.equal(renderMode(true, true), 'realtime');
  assert.equal(renderMode(true, false), 'refuse');
});

test('the real-time link renders every pass through the interface', async () => {
  const asked = [];
  const engine = {
    renderKeep: async (...a) => { asked.push(a); return 5; },
    masterPass: async (o) => ({ lufs: -14, ...o }),
    rendered: async () => 'r',
    stem: async (i) => `s${i}`,
  };
  const link = realtimeLink(engine);
  const p = () => {};
  assert.equal(await link.renderKeep(['m'], 10, 20, p), 5);
  assert.deepEqual(asked[0], [['m'], 10, 20, p, [], { realtime: true }]);
  await link.renderKeep([], 0, 1, p, [3]);
  assert.deepEqual(asked[1][4], [3]);
  assert.equal((await link.masterPass({ keep: true })).keep, true);
  assert.equal(await link.rendered(), 'r');
  assert.equal(await link.stem(2), 's2');
});

test('the time left comes from how far it is', () => {
  assert.equal(timeLeft(0, 5), 'starting');
  assert.equal(timeLeft(0.5, 30), '0:30 left');
  assert.equal(timeLeft(0.25, 20), '1:00 left');
  assert.equal(timeLeft(1, 90), '0:00 left');
  assert.equal(timeLeft(0.1, 0), 'starting');
});
