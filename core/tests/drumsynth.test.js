// Drum Synth, Mallet and Modal Resonator settings (core/drumsynth.js).
// node --test core/tests/drumsynth.test.js
import { test, assert } from './testing.js';
import * as D from '../drumsynth.js';

test('drum synth settings hold to range and keep each voice its defaults', () => {
  const s = D.drumSynthOf({ voice: 'bogus', tune: 99, tone: -1, model: 7, gain: 50 });
  assert.equal(s.voice, 'kick');
  assert.equal(s.tune, 36);
  assert.equal(s.tone, 0);
  assert.equal(s.model, 3); // the kick's last model (M25: four)
  assert.equal(s.gain, 12);
  assert.equal(D.drumSynthOf({ voice: 'cymbal' }).model, 1);
  assert.equal(D.drumSynthOf({ voice: 'hihat' }).decay, 0.3);
  assert.deepEqual(D.drumSynthOf(D.drumSynthOf({ voice: 'clap', a: 0.2 })), D.drumSynthOf({ voice: 'clap', a: 0.2 }));
});

test('engine numbers are in drumsynth.rs and modal.rs order and length', () => {
  const s = D.drumSynthOf({ voice: 'tom', model: 1, tune: -3, key: 1 });
  const f = D.drumSynthFloats(s);
  assert.equal(f.length, 11);
  assert.deepEqual(f.slice(0, 3), [4, 1, -3]);
  assert.equal(f[9], 1);
  const m = D.malletFloats(D.malletOf({ body: 'plate', modes: 47.6, sympathetic: 0.5, tune: 7 }));
  assert.equal(m.length, 19);
  assert.equal(m[0], 4);
  assert.equal(m[7], 48);
  assert.equal(m[16], 0.5);
  assert.equal(m[17], 7);
  const x = D.modalFxFloats(D.modalFxOf({ on: true, note: 300, body: 'pipe', mix: 2 }));
  assert.equal(x.length, 12);
  assert.deepEqual(x.slice(0, 3), [1, 108, 5]);
  assert.equal(x[10], 1);
  assert.equal(D.MODAL_FX_LAYOUT.length, 12);
});

test('every voice names its knobs for each of its models', () => {
  for (const v of D.DRUM_VOICES) {
    assert.ok(D.DRUM_MODELS[v].length >= 2, v);
    assert.equal(D.DRUM_KNOBS[v].length, D.DRUM_MODELS[v].length, v);
    for (const k of D.DRUM_KNOBS[v]) assert.equal(k.length, 3, v);
    assert.ok(D.DRUM_VOICE_NAMES[v]);
  }
});

test('automatable params are fields of the settings, with sane ranges', () => {
  const groups = [[D.DRUM_SYNTH_PARAMS, D.drumSynthOf({}), D.DRUM_SYNTH_LAYOUT], [D.MALLET_KIND_PARAMS, D.malletOf({}), D.MALLET_LAYOUT]];
  for (const [params, s, layout] of groups) {
    const fields = layout.map((e) => (Array.isArray(e) ? e[0] : e));
    for (const [k, name, lo, hi] of params) {
      assert.ok(k in s, k);
      assert.ok(name && lo < hi && s[k] >= lo && s[k] <= hi, k);
      assert.ok(fields.includes(k), k);
    }
  }
});

test('the layouts read the settings as the engine numbers do', () => {
  const read = (layout, s) => layout.map((e) => (Array.isArray(e) ? e[1].indexOf(s[e[0]]) : s[e]));
  const d = D.drumSynthOf({ voice: 'clap', model: 1, tune: 4, c: 0.3 });
  assert.deepEqual(read(D.DRUM_SYNTH_LAYOUT, d), D.drumSynthFloats(d));
  const m = D.malletOf({ body: 'pipe', noise: 0.4, tune: -2 });
  assert.deepEqual(read(D.MALLET_LAYOUT, m), D.malletFloats(m));
  assert.equal(D.DS_INSTRUMENTS.drumSynth.code, 12);
  assert.equal(D.DS_INSTRUMENTS.mallet.code, 13);
});

test('factory presets are valid and the kit names real presets', () => {
  const names = new Set();
  for (const [name, p] of D.FACTORY_DRUM_SYNTH) {
    assert.ok(!names.has(name), name);
    names.add(name);
    const s = D.drumSynthOf(p);
    assert.equal(s.voice, p.voice, name);
    for (const [k, v] of Object.entries(p)) assert.equal(s[k], v, `${name}.${k}`);
  }
  for (const v of D.DRUM_VOICES) assert.ok(D.FACTORY_DRUM_SYNTH.some(([, p]) => p.voice === v), v);
  for (const [note, name] of D.DRUM_SYNTH_KIT) {
    assert.ok(names.has(name), name);
    assert.ok(note >= 36 && note <= 60);
  }
  for (const [name, p] of D.FACTORY_MALLET) for (const [k, v] of Object.entries(p)) assert.equal(D.malletOf(p)[k], v, `${name}.${k}`);
  for (const [name, p] of D.FACTORY_MODAL_FX) for (const [k, v] of Object.entries(p)) assert.equal(D.modalFxOf(p)[k], v, `${name}.${k}`);
});

test('mode ratios match the engine bodies (modal.rs base_ratio, stretched_ratio)', () => {
  assert.equal(D.modeRatio('string', 2), 3);
  assert.equal(D.modeRatio('pipe', 2), 5);
  assert.equal(D.modeRatio('marimba', 1), 4);
  assert.ok(Math.abs(D.modeRatio('beam', 1) - 2.778) < 0.01);
  assert.ok(Math.abs(D.modeRatio('membrane', 1) - 1.5933) < 1e-4);
  assert.equal(D.modeRatio('plate', 1), 2.5);
  assert.ok(D.modeRatio('string', 9, 0.5) > 10.5);
  assert.ok(D.modeRatio('string', 9, -0.5) < 9.5);
  assert.ok(Math.abs(D.bankSeconds(0) - 0.03) < 1e-9 && Math.abs(D.bankSeconds(1) - 30) < 1e-9);
  assert.ok(D.modeLevel({ body: 'string', inharmonicity: 0, position: 0, brightness: 1 }, 5) === 1);
});

test('the page\'s codes are the engine\'s (instruments and their parameters\' holders)', async () => {
  const { readFileSync } = await import('node:fs');
  const L = await import('../lite.js');
  const rs = (f) => readFileSync(new URL(`../../engine/crates/ripple-engine/src/kinds/${f}`, import.meta.url), 'utf8');
  const code = (src, name, ty) => Number(new RegExp(`pub const ${name}: ${ty} = (\\d+);`).exec(src)[1]);
  const ds = rs('drum_synth.rs'), md = rs('modal.rs');
  assert.equal(D.DS_INSTRUMENTS.drumSynth.code, code(ds, 'CODE', 'u8'));
  assert.equal(D.DS_INSTRUMENTS.mallet.code, code(md, 'MALLET_CODE', 'u8'));
  assert.equal(L.DEVICE_KINDS.drumSynth.code, code(ds, 'PARAMS', 'u16'));
  assert.equal(L.DEVICE_KINDS.mallet.code, code(md, 'MALLET_PARAMS', 'u16'));
  assert.equal(L.DEVICE_KINDS.modalFx.code, code(md, 'FX_CODE', 'u16'));
  // The holder's numbers are the instrument's settings', in order.
  const d = { id: 'drumSynth', kind: 'drumSynth', on: true, ...D.drumSynthOf({ voice: 'perc', model: 1, gain: -3 }) };
  assert.deepEqual(L.deviceFloats(d), D.drumSynthFloats(d));
  const m = { id: 'mallet', kind: 'mallet', on: true, ...D.malletOf({ body: 'beam', release: 0.2 }) };
  assert.deepEqual(L.deviceFloats(m), D.malletFloats(m));
  // A parameter's automation code lands on its number.
  assert.equal(L.layoutIndex('drumSynth', 'gain'), 10);
  assert.equal(L.layoutIndex('mallet', 'sympathetic'), 16);
});

test('an instrument track playing the Drum Synth keeps it through save and load, and its card edits merge', async () => {
  const L = await import('../lite.js');
  const M = await import('../model.js');
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Drums' }, 1000);
  L.setInstrument(w, room.id, 0, 'drumSynth');
  L.setTrack(w, room.id, 0, { drumSynth: { voice: 'snare', decay: 0.8 } });
  let t = L.tracksOf(w, room.id)[0];
  assert.equal(t.instrumentKind, 'drumSynth');
  assert.equal(t.drumSynth.voice, 'snare');
  assert.equal(L.topInstrument(t.devices).kind, 'drumSynth');
  assert.equal(L.topInstrument(t.devices).decay, 0.8);
  L.setTrack(w, room.id, 0, { drumSynth: { tone: 0.9 } });
  t = L.tracksOf(w, room.id)[0];
  assert.equal(t.drumSynth.decay, 0.8);
  assert.equal(L.topInstrument(t.devices).tone, 0.9);
  const copy = M.mend(JSON.parse(JSON.stringify(w)));
  const back = L.tracksOf(copy, room.id)[0];
  assert.equal(back.instrumentKind, 'drumSynth');
  assert.equal(L.topInstrument(back.devices).voice, 'snare');
  const [x] = L.instrumentTargets(back);
  assert.equal(x.kind, 'drumSynth');
  assert.equal(x.settings.tone, 0.9);
  // The Mallet too.
  L.setInstrument(w, room.id, 1, 'mallet');
  const m = L.tracksOf(w, room.id)[1];
  assert.equal(L.topInstrument(m.devices).kind, 'mallet');
  assert.equal(L.instrumentTargets(m)[0].settings.body, 'marimba');
});

test('a Drum Rack macro maps a pad\'s Drum Synth parameter onto its holder', async () => {
  const L = await import('../lite.js');
  const kick = { id: 'ds-kick', kind: 'drumSynth', on: true, ...D.drumSynthOf({ voice: 'kick' }) };
  const rack = L.deviceOf({
    id: 'drumRack', kind: 'drumRack', on: true, selector: 0, returns: [],
    chains: [{ id: 'p0', note: 36, devices: [kick] }],
    macros: Array.from({ length: 8 }, (_, i) => ({ name: '', value: 0, maps: i === 0 ? [{ device: 'ds-kick', field: 'decay', min: 0.1, max: 0.9 }] : [] })),
  });
  const m = L.devicesMessage([rack], new L.DeviceSlots());
  const holder = m.units.find((u) => u.code === 120);
  assert.equal(holder.slot, L.DEVICE_SLOTS + 1);
  const map = m.racks[0].maps[0];
  assert.deepEqual(map.slice(0, 3), [0, L.DEVICE_SLOTS + 1, 4]);
});

test('M25: Live 13\'s nine sound types, in the picker\'s order, saved after the first seven', () => {
  assert.deepEqual(D.DRUM_VOICES.slice(0, 7), ['kick', 'snare', 'hihat', 'clap', 'tom', 'cymbal', 'perc']);
  assert.equal(D.DRUM_VOICES.indexOf('rim'), 7);
  assert.equal(D.DRUM_VOICES.indexOf('fx'), 8);
  assert.deepEqual([...D.DRUM_VOICE_ORDER].sort(), [...D.DRUM_VOICES].sort());
  assert.equal(D.DRUM_VOICE_ORDER[2], 'rim');
  const fx = D.drumSynthOf({ voice: 'fx', model: 3, a: 0.6 });
  assert.deepEqual(D.drumSynthFloats(fx).slice(0, 2), [8, 3]);
  assert.equal(D.drumSynthOf({ voice: 'rim' }).tone, 0.6);
  // Every sound type has at least three presets, and every model one.
  for (const v of D.DRUM_VOICES) assert.ok(D.FACTORY_DRUM_SYNTH.filter(([, p]) => p.voice === v).length >= 3, v);
  // Old songs keep their models.
  assert.equal(D.drumSynthOf({ voice: 'perc', model: 6 }).model, 6);
});
