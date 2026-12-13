// What the page knows of the 53 legacy kinds (core/lite.js DEVICE_KINDS: the first effects, the
// MIDI effects, the racks, the modulators, the built-in instruments' parameters' holders and
// effects rounds two to four), as data: kind (code, name, role, layout, automatable parameters),
// about, defaults (a return's too for the Reverb and Delay), what the settings maker makes of the
// probe inputs (device-pages.js probes, key order included), the engine's numbers for each, and
// the factory presets the browser lists. legacy-pages.json was written from the hand-written
// tables before the manifests (M29) replaced them; legacy-manifests.test.js checks they agree.
//
//   node core/tests/legacy-pages.js > core/tests/legacy-pages.json   (only to start a new snapshot)

import { createHash } from 'node:crypto';
import { probes as deviceProbes } from './device-pages.js';

// The legacy kinds by their page key, with the engine's kind name where it differs.
export const LEGACY = [
  'eq', 'comp', 'saturator', 'gate', 'utility', 'reverb', 'delay', 'autoFilter', 'chorus', 'phaser', 'multiband', 'glue', 'limiter', 'eq8', 'redux',
  'midiArp', 'midiChord', 'midiScale', 'midiLength', 'midiRandom', 'midiVelocity',
  'rack', 'instrumentRack', 'drumRack', 'midiRack',
  'lfo', 'envFollower', 'shaper',
  'synth', 'sampler', 'wavetable', 'drift', 'fm', 'drumSampler',
  'echo', 'drumBuss', 'roar', 'shifter', 'vocoder', 'hybrid', 'beatRepeat', 'grainDelay', 'amp', 'cabinet', 'corpus', 'spectralResonator', 'spectralTime',
  'pedal', 'erosion', 'vinyl', 'resonators', 'spectrum', 'tuner',
];

// device-pages.js's probes, but a path that is also a list of numbers' entries (a Chord's
// `shifts` and `shifts.0`) is probed as the list only.
function probes(layout, def) {
  const paths = (layout || []).map((e) => (Array.isArray(e) ? e[0] : e));
  const lists = Object.keys(def).filter((k) => Array.isArray(def[k]) && def[k].every((v) => typeof v !== 'object'));
  const keep = (e) => !lists.some((k) => (Array.isArray(e) ? e[0] : e).startsWith(`${k}.`));
  return paths.some((p) => !keep(p)) ? deviceProbes(layout.filter(keep), def) : deviceProbes(layout, def);
}

const lists = (layout) => (layout || []).map((e) => (Array.isArray(e) ? [e[0], [...e[1]]] : e));
const hash = (v) => createHash('sha256').update(JSON.stringify(v)).digest('hex').slice(0, 16);
const floatsOf = (L, key, s) => {
  try {
    return L.deviceFloats({ id: key, kind: key, ...s });
  } catch {
    return 'none';
  }
};

export function pages(L, P, About) {
  const out = { devices: {}, presets: {} };
  for (const key of LEGACY) {
    const k = L.DEVICE_KINDS[key];
    const def = k.settings({});
    const xs = probes(k.layout, def);
    out.devices[key] = {
      code: k.code, name: k.name, role: k.role, modulator: L.isModulator(key), layout: lists(k.layout), params: L.kindParams(key),
      about: About.aboutOf(key),
      defaults: def,
      wetDefaults: k.settings({}, true),
      probes: xs.map((x) => hash(k.settings(x))),
      wet: xs.map((x) => hash(k.settings(x, true))),
      floats: xs.map((x) => hash(floatsOf(L, key, k.settings(x)))),
    };
  }
  for (const list of ['FACTORY_FX', 'FACTORY_FX3', 'FACTORY_FX4']) out.presets[list] = P[list];
  return out;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const L = await import('../lite.js');
  const About = await import('../devices/about.js');
  const P = await import('../../app/web/lite/presets.js');
  process.stdout.write(`${JSON.stringify(pages(L, P, About), null, 1)}\n`);
}
