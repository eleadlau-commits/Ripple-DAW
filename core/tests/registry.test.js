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

// The Help panel's device reference (core/devices/about.js): every device says what it is for.
test('every registered device has an about: one plain paragraph', async () => {
  const A = await import('../devices/about.js');
  const keys = A.deviceKeys();
  for (const k of Object.keys(L.DEVICE_KINDS)) assert.ok(keys.includes(k) || k === 'drums', `${k} is in the reference`);
  // A device in a module of its own carries its paragraph on its entry.
  for (const [k, m] of Object.entries(L.DEVICE_MODULES)) assert.equal(typeof m.about, 'string', `${k} (core/devices) has an about on its entry`);
  for (const [k, i] of Object.entries(L.INSTRUMENTS)) assert.ok(i.about || A.BUILTIN_ABOUT[k], `instrument ${k} has an about`);
  for (const k of keys) {
    const t = A.aboutOf(k);
    assert.ok(t.length >= 60 && t.length <= 520, `${k}'s about is a short paragraph (${t.length})`);
    assert.ok(!/\n/.test(t), `${k}'s about is one paragraph`);
    assert.ok(/[.]$/.test(t), `${k}'s about ends a sentence`);
  }
  // Each device's heading in the reference is its own anchor.
  const slugs = keys.map((k) => A.slug(A.nameOf(k)));
  assert.equal(new Set(slugs).size, slugs.length);
  assert.equal(A.aboutOf('drums'), A.aboutOf('drumRack'));
  assert.equal(A.aboutOf('nothing'), '');
});

test('the device reference lists parameters and presets, runs folded', async () => {
  const A = await import('../devices/about.js');
  const md = A.deviceMarkdown('autoPan', L.kindParams);
  assert.match(md, /^### Auto Pan\n\nMoves the sound/);
  assert.match(md, /- Rate: 0\.01 to 40 Hz/);
  assert.match(md, /Presets: Eighth Note Pan, /);
  assert.ok(A.deviceMarkdown('rack', L.kindParams).includes('- Macro 1 to 32: 0 to 1'));
  assert.equal(A.groupOf('midiArp'), 'midi');
  assert.equal(A.groupOf('drumRack'), 'rack');
  assert.equal(A.groupOf('analog'), 'instrument');
  assert.ok(A.desktopOnly('cvLfo') && A.desktopOnly('externalInstrument') && !A.desktopOnly('reverb'));
});
