// The grid controller's layout, box and lights. node --test app/web/lite/grid.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { gridPress, padNote, sceneCc, moveBox, paletteOf, lightsFor, looksLikeGrid } from './grid.js';
import { createSurfaces } from './surfaces/index.js';

test('programmer layout: pads from the bottom row up, scene buttons on the right, arrows on top', () => {
  assert.deepEqual(gridPress('note', 81), { kind: 'pad', col: 0, row: 0 });
  assert.deepEqual(gridPress('note', 18), { kind: 'pad', col: 7, row: 7 });
  assert.deepEqual(gridPress('cc', 89), { kind: 'scene', row: 0 });
  assert.deepEqual(gridPress('cc', 92), { kind: 'nav', dir: 'down' });
  assert.equal(gridPress('note', 9), null);
  assert.equal(gridPress('note', 90), null);
  assert.equal(padNote(0, 0), 81);
  assert.equal(sceneCc(7), 19);
});

test('the box moves on the grid and stays on it', () => {
  assert.deepEqual(moveBox({ track: 0, scene: 0 }, 'right', 12, 4), { track: 1, scene: 0 });
  assert.deepEqual(moveBox({ track: 0, scene: 0 }, 'up', 12, 4), { track: 0, scene: 0 });
  assert.deepEqual(moveBox({ track: 3, scene: 3 }, 'down', 12, 4), { track: 3, scene: 3 });
  assert.deepEqual(moveBox({ track: 0, scene: 0 }, 'right', 12, 4, true), { track: 8, scene: 0 });
});

test('lights follow the slots, and only changes are sent', () => {
  assert.equal(paletteOf('#ff0000'), 5);
  assert.equal(paletteOf('#2f80ff'), 45);
  const shown = new Map();
  let playing = false;
  const cell = (col, row) => (col === 0 && row === 0 ? { state: playing ? 'playing' : 'full', color: '#00ff00' } : { state: 'empty' });
  const first = lightsFor(cell, () => 'scene', shown);
  assert.equal(first.length, 64 + 8, 'every light once');
  assert.deepEqual(first[0], [0x90, 81, 21]);
  assert.equal(lightsFor(cell, () => 'scene', shown).length, 0, 'nothing changed');
  playing = true;
  assert.deepEqual(lightsFor(cell, () => 'scene', shown), [[0x92, 81, 21]], 'pulsing on channel 3');
});

test('a grid controller launches the slot under a pad and moves its box', () => {
  const launched = [], sent = [];
  let box = null;
  const session = {
    gridCells: () => ({ cols: [0, 1, 2], scenes: ['a', 'b'], cell: () => ({ state: 'empty' }), scene: () => 'scene' }),
    launchSlotOf: (lane, id) => launched.push([lane, id]),
    launchSceneOf: (id) => launched.push(['scene', id]),
    setBox: (b) => { box = b; },
  };
  const g = createSurfaces({ session, send: (d, m) => sent.push(m) });
  g.state.mode = 'session';
  assert.ok(looksLikeGrid('Launchpad X'));
  assert.equal(g.handle({ type: 'note', number: 72, value: 1, device: 'Keys' }), false, 'not a grid');
  assert.equal(g.handle({ type: 'note', number: 72, value: 1, device: 'Launchpad X' }), true);
  assert.deepEqual(launched, [[1, 'b']]);
  assert.deepEqual(box, { track: 0, scene: 0 });
  g.handle({ type: 'cc', number: 94, value: 1, device: 'Launchpad X' });
  assert.deepEqual(box, { track: 1, scene: 0 });
  g.handle({ type: 'cc', number: 89, value: 1, device: 'Launchpad X' });
  assert.deepEqual(launched.at(-1), ['scene', 'a']);
  g.refresh();
  assert.ok(sent.filter((m) => m[0] === 0x90).length >= 64, 'every pad lit');
  assert.ok(sent.some((m) => m[0] === 0xf0 && m[6] === 0x03), 'the scene buttons in RGB (Launchpad X SysEx)');
});
