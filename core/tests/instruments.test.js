// The instrument registry (core/devices/registry.js registerInstrument): every instrument once,
// its engine code and its parameters' holder's matching the engine's, and the newest ones'
// settings held to their ranges in the engine's order (Looplet, Collision).
import { test, assert } from './testing.js';
import { readFileSync } from 'node:fs';
import * as L from '../lite.js';
import { registerInstrument } from '../devices/registry.js';
import { loopletOf, loopletFloats, loopletRegions, LOOPLET_LAYOUT } from '../devices/looplet.js';
import { collisionOf, collisionFloats, COLLISION_LAYOUT } from '../devices/collision.js';

const rust = (file) => readFileSync(new URL(`../../engine/crates/ripple-engine/src/${file}`, import.meta.url), 'utf8');
const constOf = (src, name) => Number(new RegExp(`pub const ${name}: \\w+ = (\\d+);`).exec(src)[1]);

test('every instrument is registered once, in picker order, with its engine code', () => {
  assert.deepEqual(L.INSTRUMENT_KINDS.slice(0, 4), ['synth', 'wavetable', 'drift', 'fm']);
  assert.deepEqual(L.INSTRUMENT_KINDS.slice(-2), ['sampler', 'drums']);
  const codes = L.INSTRUMENT_KINDS.map((k) => L.INSTRUMENTS[k].code);
  assert.equal(new Set(codes).size, codes.length);
  assert.ok(L.INSTRUMENT_DEVICES.includes('looplet') && !L.INSTRUMENT_DEVICES.includes('drums'));
  assert.throws(() => registerInstrument({ key: 'looplet', code: 99, of: (x) => x }), /twice/);
  assert.throws(() => registerInstrument({ key: 'newOne', code: 9, of: (x) => x }), /code 9/);
  for (const [k, file, code, params] of [['looplet', 'kinds/looplet.rs', 'CODE', 'PARAMS'], ['collision', 'kinds/collision.rs', 'CODE', 'PARAMS'], ['tension', 'kinds/tension.rs', 'CODE', 'PARAMS'], ['granulator', 'kinds/granulator.rs', 'CODE', 'PARAMS'], ['analog', 'analog.rs', null, 'PARAMS'], ['electric', 'electric.rs', null, 'PARAMS']]) {
    const src = rust(file);
    if (code) assert.equal(L.INSTRUMENTS[k].code, constOf(src, code), k);
    assert.equal(L.DEVICE_KINDS[k].code, constOf(src, params), k);
  }
});

test('Looplet\'s settings: held to their ranges, in the engine\'s order', () => {
  const src = rust('kinds/looplet.rs');
  // M25: the tape motor (3) and each head's ping-pong after the heads.
  const n = constOf(src, 'GLOBAL_FLOATS') + constOf(src, 'HEADS') * constOf(src, 'HEAD_FLOATS') + 3 + constOf(src, 'HEADS');
  const s = loopletOf({ root: 200, grain: 1, heads: [{ start: 2, length: 0, speed: 9, mode: 'bogus', pan: -3 }] });
  assert.equal(s.root, 127);
  assert.equal(s.grain, 10);
  assert.deepEqual([s.heads[0].start, s.heads[0].length, s.heads[0].speed, s.heads[0].mode, s.heads[0].pan], [1, 0.001, 4, 'tape', -1]);
  assert.equal(s.heads.length, 4);
  assert.equal(s.heads[1].mode, 'grain');
  assert.equal(loopletFloats(s).length, n);
  assert.equal(LOOPLET_LAYOUT.length, n);
  assert.equal(L.layoutIndex('looplet', 'heads.1.speed'), 8 + 9 + 3);
  // The new numbers keep the old ones in place (songs' automation and the engine agree).
  assert.equal(L.layoutIndex('looplet', 'spin'), 44);
  assert.equal(L.layoutIndex('looplet', 'heads.3.pingpong'), 50);
  const t = loopletOf({ spin: 9e9, stop: -1, turn: 120, heads: [{}, {}, { pingpong: 1 }] });
  assert.deepEqual([t.spin, t.stop, t.turn, t.heads[2].pingpong, t.heads[0].pingpong], [5000, 0, 120, true, false]);
  assert.deepEqual(loopletFloats(t).slice(44), [5000, 0, 120, 0, 0, 1, 0]);
  // The picture's loops: one past the end is two pieces.
  const r = loopletRegions(loopletOf({ heads: [{ start: 0.9, length: 0.3 }] })).filter((x) => x.head === 0);
  assert.equal(r.length, 2);
  assert.ok(Math.abs(r[1].to - 0.2) < 1e-9 && r[0].to === 1);
});

test('Collision\'s settings: held to their ranges, in the engine\'s order', () => {
  const src = rust('kinds/collision.rs');
  const s = collisionOf({ a: { body: 'plate', modes: 999 }, structure: 'series', mix: 3, tuneB: -99 });
  assert.equal(s.a.body, 'plate');
  assert.equal(s.a.modes, 64);
  assert.equal(s.b.body, 'membrane');
  assert.deepEqual([s.structure, s.mix, s.tuneB], ['series', 1, -48]);
  const v = collisionFloats(s);
  assert.equal(v.length, constOf(src, 'COLLISION_FLOATS'));
  assert.equal(COLLISION_LAYOUT.length, v.length);
  assert.equal(v[0], 4); // plate
  assert.equal(v[18], 1); // series
  // A change to one resonator keeps the other's settings (merged, not replaced).
  const d = L.deviceOf({ id: 'collision', kind: 'collision', on: true, ...collisionOf({}) });
  assert.equal(d.b.body, 'membrane');
});

test('Meld\'s settings: held to their ranges, in the engine\'s order', async () => {
  const { meldOf, meldFloats, MELD_LAYOUT, MELD_ENGINES, harmonicLevels } = await import('../devices/meld.js');
  const src = rust('kinds/meld.rs');
  assert.equal(L.INSTRUMENTS.meld.code, constOf(src, 'CODE'));
  assert.equal(L.DEVICE_KINDS.meld.code, constOf(src, 'PARAMS'));
  const s = meldOf({ a: { engine: 'noise', macro1: 4, tune: 99 }, b: { engine: 'bogus' }, cutoff: 1, gain: 50 });
  assert.deepEqual([s.a.engine, s.a.macro1, s.a.tune, s.b.engine, s.cutoff, s.gain], ['noise', 1, 24, 'harmonic', 20, 12]);
  const v = meldFloats(s);
  assert.equal(v.length, constOf(src, 'MELD_FLOATS'));
  assert.equal(MELD_LAYOUT.length, v.length);
  assert.equal(v[0], MELD_ENGINES.indexOf('noise'));
  assert.equal(L.layoutIndex('meld', 'b.level'), 11);
  assert.equal(L.layoutIndex('meld', 'cutoff'), 12);
  // The engine's engines in the engine's order.
  const order = /pub const ALL: \[Engine; \d+\] = \[([^\]]*)\]/.exec(src)[1].match(/Engine::(\w+)/g).map((e) => e.slice(8).toLowerCase().replace('phasedist', 'pd'));
  assert.deepEqual(order, MELD_ENGINES);
  const h = harmonicLevels(0.5, 1);
  assert.ok(Math.abs(h.reduce((a, b) => a + b) - 1) < 1e-9 && h[1] === 0);
  const d = L.deviceOf({ id: 'meld', kind: 'meld', on: true, ...meldOf({ a: { engine: 'fm' } }) });
  assert.equal(d.a.engine, 'fm');
  assert.equal(d.b.engine, 'harmonic');
});
