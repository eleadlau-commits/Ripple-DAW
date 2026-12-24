// node --test app/web/lite/uikits.test.mjs
// The native UI's Drum Rack kits (engine/crates/ripple-ui/src/devices/kits.json, written by
// scripts/gen-ui-kits.mjs) are the page's: the same pads, notes, chokes and Drum Synth voices.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { FACTORY_DRUM_SYNTH_KIT } from './presets.js';
import { drumSynthKit } from '../../../scripts/gen-ui-kits.mjs';

test('kits.json is up to date (node scripts/gen-ui-kits.mjs)', () => {
  const saved = JSON.parse(readFileSync(new URL('../../../engine/crates/ripple-ui/src/devices/kits.json', import.meta.url), 'utf8'));
  assert.deepEqual(saved.drumSynthKit, drumSynthKit());
});

test('the native Drum Synth Kit plays the page\'s pads', () => {
  const mine = drumSynthKit().settings.chains;
  const page = FACTORY_DRUM_SYNTH_KIT.settings.chains;
  assert.equal(mine.length, page.length);
  mine.forEach((c, i) => {
    const p = page[i];
    assert.equal(c.note, p.note);
    assert.equal(c.name, p.name);
    assert.equal(c.choke, p.choke ?? 0);
    const [d] = c.devices, [q] = p.devices;
    for (const k of ['kind', 'voice', 'model', 'tune', 'tone', 'decay', 'a', 'b', 'c', 'gain']) assert.equal(d[k], q[k], `${c.name} ${k}`);
  });
});
