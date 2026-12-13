// The 53 legacy kinds, now built from their manifests (core/devices/legacy.js, M29), are the same
// on the page as the hand-written tables were (legacy-pages.json, written before the switch):
// the same kind (code, name, role, layout, automatable parameters), about, defaults (a return's
// too), settings (key order included) and engine numbers for every probe input, and the same
// factory presets for each device, in the same order.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { pages, LEGACY as KEYS } from './legacy-pages.js';
import { LEGACY } from '../devices/legacy.js';
import * as L from '../lite.js';
import * as About from '../devices/about.js';
import * as P from '../../app/web/lite/presets.js';

const before = JSON.parse(fs.readFileSync(new URL('./legacy-pages.json', import.meta.url)));
const now = pages(L, P, About);

test('every legacy kind has a generated module', () => {
  assert.deepEqual(Object.keys(LEGACY), KEYS);
  for (const k of KEYS) assert.equal(LEGACY[k].default.kind.code, L.DEVICE_KINDS[k].code, k);
});

for (const key of KEYS) {
  test(`${key}: the manifest's kind is the hand-written one's`, () => {
    const was = before.devices[key], is = now.devices[key];
    for (const k of ['defaults', 'wetDefaults']) assert.equal(JSON.stringify(is[k]), JSON.stringify(was[k]), `${key} ${k}`);
    for (const k of ['probes', 'wet', 'floats']) is[k].forEach((h, i) => assert.equal(h, was[k][i], `${key}: ${k} of probe ${i}`));
    for (const k of ['code', 'name', 'role', 'modulator', 'layout', 'params', 'about']) assert.deepEqual(is[k], was[k], `${key}.${k}`);
  });
}

test('the factory presets are the same, device by device', () => {
  const byKind = (lists) => {
    const out = {};
    for (const p of Object.values(lists).flat()) (out[p.kind] ||= []).push(p);
    return out;
  };
  assert.deepEqual(byKind(now.presets), byKind(before.presets));
});
