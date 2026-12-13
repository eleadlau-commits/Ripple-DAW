// The devices whose page modules come from their manifests (core/devices/generated, M28,
// docs/device-sdk.md) are the same on the page as their hand-written modules were
// (device-pages.json, written before the switch): the same kind (code, name, role, layout,
// parameters), about, presets and check-lite hints, the same defaults, and the same settings
// (key order included) for every probe input.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { pages } from './device-pages.js';
import * as R from '../devices/index.js';
import { LEGACY } from '../devices/legacy.js';
import '../lite.js';

const before = JSON.parse(fs.readFileSync(new URL('./device-pages.json', import.meta.url)));
// The legacy kinds' modules (core/devices/legacy.js) are checked by legacy-manifests.test.js.
const legacy = new Set(Object.values(LEGACY).map((m) => m.default.key));
const generated = fs.readdirSync(new URL('../devices/generated/', import.meta.url)).filter((f) => f.endsWith('.js')).map((f) => f.slice(0, -3)).filter((k) => !legacy.has(k));
const now = pages(R, generated);

test('every generated module belongs to a registered device', () => {
  assert.ok(generated.length > 0);
  for (const key of generated) assert.ok(now.devices[key] || now.instruments[key], key);
});

for (const group of ['devices', 'instruments']) {
  for (const [key, was] of Object.entries(before[group])) {
    if (!generated.includes(key)) continue;
    test(`${key}: the manifest's page module is the hand-written one's`, () => {
      const is = now[group][key];
      assert.ok(is, key);
      // Defaults written out, key order and all (a new device saves them as they are).
      assert.equal(JSON.stringify(is.defaults), JSON.stringify(was.defaults), `${key} defaults`);
      if (was.deviceDefaults) assert.equal(JSON.stringify(is.deviceDefaults), JSON.stringify(was.deviceDefaults), `${key} device defaults`);
      is.probes.forEach((h, i) => assert.equal(h, was.probes[i], `${key}: settings of probe ${i}`));
      if (was.floats) is.floats.forEach((h, i) => assert.equal(h, was.floats[i], `${key}: numbers of probe ${i}`));
      for (const k of Object.keys(was)) {
        if (['defaults', 'deviceDefaults', 'probes', 'floats'].includes(k)) continue;
        assert.deepEqual(is[k], was[k], `${key}.${k}`);
      }
    });
  }
}
