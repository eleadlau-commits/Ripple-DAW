// The device registry (core/devices): every kind once, by key and by engine code, and the
// reference module (Auto Pan) wired through like a built-in kind.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../lite.js';
import { registerDevice } from '../devices/registry.js';

test('every kind has a unique engine code; the menus are in code order', () => {
  const codes = Object.values(L.DEVICE_KINDS).map((k) => k.code).filter((c) => c != null);
  assert.equal(new Set(codes).size, codes.length);
  const code = (k) => L.DEVICE_KINDS[k].code;
  for (const list of [L.AUDIO_KINDS, L.MIDI_KINDS]) assert.deepEqual(list, [...list].sort((a, b) => code(a) - code(b)));
  assert.equal(L.AUDIO_KINDS.indexOf('autoPan'), L.AUDIO_KINDS.indexOf('hybrid') + 1);
});

test('a registered device is a kind like any other', () => {
  assert.equal(L.DEVICE_MODULES.autoPan.kind, L.DEVICE_KINDS.autoPan);
  assert.equal(L.DEVICE_KINDS.autoPan.code, 22);
  const d = L.deviceOf({ id: 'autoPan-1', kind: 'autoPan', on: true, amount: 3, shape: 'square' });
  assert.equal(d.amount, 1);
  assert.equal(d.shape, 'square');
  assert.deepEqual(L.deviceFloats(d), [1, 1, 4, 1, 1, 1, 180, 0, 0, 0]);
  assert.ok(L.kindParams('autoPan').some((p) => p.field === 'rate'));
  assert.equal(L.layoutIndex('autoPan', 'phase'), 6);
  assert.equal(typeof L.DEVICE_MODULES.autoPan.card, 'function');
});

test('a key or a code can only be registered once', () => {
  assert.throws(() => registerDevice({ key: 'autoPan', kind: { code: 999 } }), /twice/);
  assert.throws(() => registerDevice({ key: 'newThing', kind: { code: 22 } }), /code 22/);
  assert.throws(() => registerDevice({ key: 'eq', kind: { code: 998 } }), /twice/);
});
