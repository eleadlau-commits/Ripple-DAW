// M22's instruments (workstream 8): Meld's seventeen engines, its scale and its modulation
// matrix; the Drum Synth's 24 models; Poli and Bass. Each page module's settings are held to
// their ranges and laid out in the engine's order, with the engine's codes.
import { test, assert } from './testing.js';
import { readFileSync } from 'node:fs';
import * as L from '../lite.js';
import * as M from '../devices/meld.js';
import * as D from '../drumsynth.js';
import { poliOf, poliFloats, POLI_LAYOUT, poliResponse } from '../devices/poli.js';
import { bassOf, bassFloats, BASS_LAYOUT } from '../devices/bass.js';

const rust = (file) => readFileSync(new URL(`../../engine/crates/ripple-engine/src/${file}`, import.meta.url), 'utf8');
const constOf = (src, name) => Number(new RegExp(`pub const ${name}: \\w+ = (\\d+);`).exec(src)[1]);
const variants = (src, name) => new RegExp(`pub const ALL: \\[${name}; \\d+\\] = \\[([^\\]]*)\\]`).exec(src)[1].match(new RegExp(`${name}::(\\w+)`, 'g')).map((e) => e.slice(name.length + 2));

test('Meld: seventeen engines, the matrix\'s sources and targets, and the scales in the engine\'s order', () => {
  const src = rust('kinds/meld.rs');
  assert.equal(M.MELD_ENGINES.length, 17);
  assert.equal(variants(src, 'Source').length, M.MELD_SOURCES.length);
  assert.equal(variants(src, 'Target').length, M.MELD_TARGETS.length);
  assert.equal(variants(src, 'LfoShape').length, M.MELD_LFO_SHAPES.length);
  // Every engine has its macros named and sits in one group of the menu.
  for (const e of M.MELD_ENGINES) {
    assert.equal(M.MELD_MACROS[e].length, 2, e);
    assert.equal(M.MELD_ENGINE_GROUPS.filter(([, ks]) => ks.includes(e)).length, 1, e);
  }
  // The scales are core/lite.js's, in the engine's order.
  assert.deepEqual(Object.keys(M.MELD_SCALES), Object.keys(L.SCALES));
  for (const [k, steps] of Object.entries(M.MELD_SCALES)) assert.deepEqual(steps, L.SCALES[k].steps, k);
  const rows = /pub const SCALES: \[&\[u8\]; 14\] = \[([\s\S]*?)\n\];/.exec(src)[1].match(/&\[([\d, ]+)\]/g).map((r) => r.slice(2, -1).split(', ').map(Number));
  assert.deepEqual(rows, Object.values(M.MELD_SCALES));
});

test('Meld\'s new settings: held to their ranges, sent in order, old songs unchanged', () => {
  const src = rust('kinds/meld.rs');
  const s = M.meldOf({ scale: { on: 1, root: 15, mode: 'blues' }, lfo: { rate: 99, shape: 'random' }, mods: [{ source: 'pressure', target: 'cutoff', amount: 3 }, { source: 'nope' }] });
  assert.deepEqual(s.scale, { on: true, root: 11, mode: 'blues' });
  assert.deepEqual(s.lfo, { rate: 40, shape: 'random' });
  assert.deepEqual(s.mods[0], { source: 'pressure', target: 'cutoff', amount: 1 });
  assert.deepEqual(s.mods[1], { source: 'pressure', target: 'a.macro2', amount: 0.3 });
  const v = M.meldFloats(s);
  assert.equal(v.length, constOf(src, 'MELD_FLOATS'));
  assert.deepEqual(v.slice(24, 32), [1, 11, M.MELD_SCALE_MODES.indexOf('blues'), 40, 4, 3, 7, 1]);
  const d = { id: 'meld', kind: 'meld', ...L.DEVICE_KINDS.meld.settings(s) };
  assert.deepEqual(L.deviceFloats(d), v);
  // A song saved before M22 keeps its oscillators and plays out of key.
  const old = M.meldOf({ a: { engine: 'fold', macro1: 0.2 }, cutoff: 900 });
  assert.equal(old.scale.on, false);
  assert.equal(old.a.engine, 'fold');
  assert.ok(L.kindParams('meld').some((p) => p.field === 'mods.0.amount'));
  assert.ok(L.kindParams('meld').some((p) => p.field === 'lfo.rate'));
});

test('Meld\'s scale and chords on the page match the engine\'s', () => {
  // meld.rs the_scales_arithmetic: the same answers.
  assert.equal(M.snapToScale(61, 0, 'major'), 60);
  assert.equal(M.snapToScale(61.6, 0, 'major'), 62);
  assert.equal(M.scaleStep(60, 4, 0, 'major'), 67);
  assert.equal(M.scaleStep(64, -2, 0, 'major'), 60);
  assert.deepEqual(M.chordNotes(0.2, 62, { on: true, root: 0, mode: 'major' }), [0, 3, 7, 12]);
  assert.deepEqual(M.chordNotes(0.3, 67, { on: true, root: 0, mode: 'major' }), [0, 4, 7, 10]);
  assert.deepEqual(M.chordNotes(0.4, 62, null), [0, 3, 7, 12]);
  // Every engine's picture is finite.
  for (const engine of M.MELD_ENGINES) {
    for (let p = 0; p < 1; p += 0.05) assert.ok(Number.isFinite(M.meldWave({ engine, macro1: 0.6, macro2: 0.4 }, p)), engine);
  }
});

test('the Drum Synth\'s 42 models, each with its knobs named, and its presets', () => {
  const src = rust('kinds/drum_synth.rs');
  const count = Object.values(D.DRUM_MODELS).reduce((a, m) => a + m.length, 0);
  assert.equal(count, 42);
  // drum_synth.rs DrumKind::models (M25: Live 13's nine sound types).
  assert.match(src, /DrumKind::Kick \| DrumKind::Clap \| DrumKind::Cymbal => 4,\s*DrumKind::Snare \| DrumKind::HiHat \| DrumKind::Fx => 5,\s*DrumKind::Tom => 3,\s*DrumKind::Perc => 10,\s*DrumKind::Rim => 2,/);
  const want = { kick: 4, clap: 4, cymbal: 4, snare: 5, hihat: 5, fx: 5, tom: 3, perc: 10, rim: 2 };
  for (const [v, n] of Object.entries(want)) assert.equal(D.DRUM_MODELS[v].length, n, v);
  // The engine's voices in the saved order (DrumKind::ALL).
  assert.match(src, /DrumKind::Perc,\s*DrumKind::Rim,\s*DrumKind::Fx,\s*\];/);
  for (const [voice, models] of Object.entries(D.DRUM_MODELS)) {
    assert.equal(D.DRUM_KNOBS[voice].length, models.length, voice);
    assert.equal(D.drumSynthOf({ voice, model: 99 }).model, models.length - 1);
  }
  // Old songs' models are kept.
  assert.equal(D.drumSynthOf({ voice: 'kick', model: 1 }).model, 1);
  assert.equal(D.drumSynthOf({ voice: 'perc', model: 0.4 }).model, 0);
  assert.ok(D.FACTORY_DRUM_SYNTH.length >= 120);
  for (const [voice, models] of Object.entries(D.DRUM_MODELS)) {
    models.forEach((_, m) => assert.ok(D.FACTORY_DRUM_SYNTH.some(([, s]) => s.voice === voice && (s.model ?? 0) === m), `${voice} ${m} has a preset`));
  }
  assert.equal(new Set(D.FACTORY_DRUM_SYNTH.map(([n]) => n)).size, D.FACTORY_DRUM_SYNTH.length);
});

test('Poli and Bass: codes, ranges and the engine\'s order', () => {
  for (const [key, file, floats, layout, make] of [['poli', 'kinds/poli.rs', poliFloats, POLI_LAYOUT, poliOf], ['bass', 'kinds/bass.rs', bassFloats, BASS_LAYOUT, bassOf]]) {
    const src = rust(file);
    assert.equal(L.INSTRUMENTS[key].code, constOf(src, 'CODE'), key);
    assert.equal(L.DEVICE_KINDS[key].code, constOf(src, 'PARAMS'), key);
    const s = make({});
    assert.equal(floats(s).length, constOf(src, `${key.toUpperCase()}_FLOATS`), key);
    assert.equal(layout.length, floats(s).length, key);
    const d = { id: key, kind: key, ...L.DEVICE_KINDS[key].settings(s) };
    assert.deepEqual(L.deviceFloats(d), floats(s), key);
    assert.ok(L.kindParams(key).length >= 16, key);
  }
  assert.equal(L.INSTRUMENTS.poli.code, 16);
  assert.equal(L.INSTRUMENTS.bass.code, 17);
  const p = poliOf({ cutoff: 1e6, chorus: 'bogus', octave: 1.6, mono: 1 });
  assert.deepEqual([p.cutoff, p.chorus, p.octave, p.mono], [20000, 'I', 2, true]);
  assert.equal(poliFloats(poliOf({ chorus: 'I+II' }))[22], 3);
  // The picture: flat well below the cutoff, falling 24 dB an octave above it.
  const s = poliOf({ cutoff: 1000, resonance: 0 });
  assert.ok(Math.abs(poliResponse(s, 50)) < 0.5);
  assert.ok(poliResponse(s, 4000) < -40);
  const b = bassOf({ octave: -5, legato: false, resonance: 2 });
  assert.deepEqual([b.octave, b.legato, b.resonance], [-2, false, 1]);
  assert.equal(bassOf({}).legato, true);
});
