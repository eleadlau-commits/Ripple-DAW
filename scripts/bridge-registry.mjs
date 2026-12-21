// The page's device registry as data for ripple-bridge (engine/crates/ripple-bridge/src/registry.rs):
// what ripple-song asks the registry (core/song-devices.js deviceSchema, and each kind's,
// instrument's and pad's settings at their defaults) and what the engine sync reads of each kind
// (its code and `layout`, core/lite.js deviceFloats). Written to
// engine/crates/ripple-bridge/src/page_registry.json; `--check` fails when that file is out of
// date (the browser job runs it after scripts/build-web.sh).
//
//   node scripts/bridge-registry.mjs [--check]

import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as L from '../core/lite.js';
import { deviceSchema } from '../core/song-devices.js';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const out = join(root, 'engine/crates/ripple-bridge/src/page_registry.json');

const layoutOf = (k) => (k?.layout || []).map((e) => (Array.isArray(e) ? [e[0], e[1]] : [e, null]));
// The numbers a layout gives (core/lite.js deviceFloats without a kind's own floats).
const get = (o, path) => path.split('.').reduce((a, k) => (a == null ? a : a[k]), o);
const layoutFloats = (layout, d) => layout.map(([path, list]) => {
  const x = path === 'on' ? d.on : get(d, path);
  if (list) return Math.max(0, list.indexOf(x));
  return typeof x === 'boolean' ? (x ? 1 : 0) : Number.isFinite(Number(x)) ? Number(x) : 0;
});

export function registryData() {
  const kinds = {};
  for (const [key, k] of Object.entries(L.DEVICE_KINDS)) {
    const defaults = k.settings(null, false);
    const wet = k.settings(null, true);
    kinds[key] = {
      code: k.code ?? null,
      role: k.role,
      layout: layoutOf(k),
      custom: !!k.floats,
      defaults,
      ...(JSON.stringify(wet) !== JSON.stringify(defaults) ? { wet } : {}),
    };
  }
  const instruments = {};
  for (const [key, i] of Object.entries(L.INSTRUMENTS)) {
    const defaults = i.of(null);
    const entry = { code: i.code, media: !!i.media, synth3: !!i.floats, defaults };
    if (i.floats) {
      // A registered instrument's numbers are its holder's layout over its settings: checked here.
      const layout = layoutOf(i.device);
      const want = i.floats(defaults), got = layoutFloats(layout, defaults);
      if (JSON.stringify(want) !== JSON.stringify(got)) entry.custom = true;
      entry.layout = layout;
    }
    instruments[key] = entry;
  }
  return { schema: deviceSchema(), kinds, instruments, pad: L.padOf(null) };
}

const text = `${JSON.stringify(registryData(), null, 1)}\n`;
if (process.argv.includes('--check')) {
  if (!existsSync(out) || readFileSync(out, 'utf8') !== text) {
    console.error(`${out} is out of date: run node scripts/bridge-registry.mjs`);
    process.exit(1);
  }
  console.log('page_registry.json is up to date');
} else {
  writeFileSync(out, text);
  console.log(`wrote ${out} (${text.length} bytes)`);
}
