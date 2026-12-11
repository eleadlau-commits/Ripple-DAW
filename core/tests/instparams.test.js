// The built-in instruments' parameters (M19, referee gap G1): each instrument kind lists what
// automation, macros, clip envelopes and knob surfaces move, in the order of the engine's
// holder (ripple_engine::instparams), and the engine message puts each holder in its slot.
import { test, assert } from './testing.js';
import { readFileSync } from 'node:fs';
import * as M from '../model.js';
import * as L from '../lite.js';

const RUST = readFileSync(new URL('../../engine/crates/ripple-engine/src/instparams.rs', import.meta.url), 'utf8');
const rustFields = (name) => {
  const m = new RegExp(`pub const ${name}_FIELDS: \\[&str; \\d+\\] = \\[([^\\]]*)\\]`).exec(RUST);
  return [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]);
};
const rustCode = (name) => Number(new RegExp(`pub const ${name}: u16 = (\\d+);`).exec(RUST)[1]);
const KINDS = { synth: 'SYNTH', sampler: 'SAMPLER', wavetable: 'WAVETABLE', drift: 'DRIFT', fm: 'FM', drumSampler: 'DRUM_SAMPLER' };

function song(tracks) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Params' }, 1000);
  if (tracks) M.updateRoom(w, room.id, { tracks });
  return { w, room: M.roomOf(w, room.id) };
}

test('every built-in instrument has parameters, in the engine holder\'s order and code', () => {
  for (const [kind, name] of Object.entries(KINDS)) {
    const fields = L.kindParams(kind).map((p) => p.field);
    assert.ok(fields.length >= 8, `${kind} has parameters`);
    assert.deepEqual(fields, rustFields(name), kind);
    assert.equal(L.DEVICE_KINDS[kind].code, rustCode(name), kind);
    // Each reads a number from the instrument's own settings, inside its range.
    const d = { id: kind, kind, ...L.DEVICE_KINDS[kind].settings({}) };
    const v = L.deviceFloats(d);
    assert.equal(v.length, fields.length);
    L.kindParams(kind).forEach((p, i) => assert.ok(Number.isFinite(v[i]) && v[i] >= p.min && v[i] <= p.max, `${kind} ${p.field} = ${v[i]}`));
  }
});

test('the engine message puts the instrument\'s holder past the devices, and rack chains\' after it', () => {
  const synth = { id: 'synth', kind: 'synth', on: true, ...L.synthOf({ cutoff: 700 }) };
  const eq = { id: 'eq', kind: 'eq', on: true, ...L.eqOf({}) };
  const slots = new L.DeviceSlots();
  const m = L.devicesMessage([synth, eq], slots);
  const holder = m.units.find((u) => u.code === 96);
  assert.equal(holder.slot, L.DEVICE_SLOTS);
  assert.equal(holder.floats[0], 700);
  assert.deepEqual(m.order, [slots.slot('eq')], 'a holder runs nothing');
  assert.ok(slots.slot('eq') < L.DEVICE_SLOTS);
  assert.equal(L.unitParam(slots.slot('synth'), 'synth', 'gain'), L.UNIT_PARAMS_AT + L.DEVICE_SLOTS * L.DEVICE_FLOATS + 12);
  // An Instrument Rack: chain c's instrument at DEVICE_SLOTS + 1 + c; a macro maps one.
  const rack = L.deviceOf({
    id: 'instrumentRack', kind: 'instrumentRack', on: true, selector: 0,
    chains: [
      { id: 'c1', devices: [{ id: 'fm', kind: 'fm', on: true, ...L.fmOf({}) }] },
      { id: 'c2', devices: [{ id: 'drift', kind: 'drift', on: true, ...L.driftOf({}) }, { id: 'eq-2', kind: 'eq', on: true, ...L.eqOf({}) }] },
    ],
    macros: Array.from({ length: 8 }, (_, i) => ({ name: '', value: 0, maps: i === 0 ? [{ device: 'drift', field: 'cutoff', min: 100, max: 5000 }] : [] })),
  });
  const s2 = new L.DeviceSlots();
  const m2 = L.devicesMessage([rack], s2);
  assert.equal(s2.slot('fm'), L.DEVICE_SLOTS + 1);
  assert.equal(s2.slot('drift'), L.DEVICE_SLOTS + 2);
  const map = m2.racks[0].maps[0];
  assert.deepEqual(map, [0, L.DEVICE_SLOTS + 2, L.kindParams('drift').findIndex((p) => p.field === 'cutoff'), 100, 5000, 1, 0, 0]);
  // The chains' entries hold their effects, never a holder.
  assert.ok(!m2.chains[0].floats.includes(L.DEVICE_SLOTS + 1));
  assert.deepEqual(m2.order, [s2.slot('instrumentRack')]);
});

test('a song automates, maps and sets an instrument\'s parameters by key', () => {
  const { w, room } = song([{ lane: 0, instrument: {}, instrumentKind: 'fm' }]);
  let t = L.tracksOf(w, room.id)[0];
  const fm = L.topInstrument(t.devices);
  const key = L.devKey(fm.id, 'ops.1.level');
  assert.equal(L.autoName(t, key), 'FM operator 2 level');
  L.setAutomation(w, room.id, 0, key, [[0, 0.1], [2, 0.9]]);
  t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.automation[key], [[0, 0.1], [2, 0.9]]);
  // A controller or a knob surface sets it: the nested setting moves, the others stay.
  L.setStaticValue(w, room.id, 0, key, 0.42);
  t = L.tracksOf(w, room.id)[0];
  const d = L.topInstrument(t.devices);
  assert.equal(d.ops[1].level, 0.42);
  assert.equal(d.ops[0].level, L.fmOf({}).ops[0].level);
  assert.equal(L.staticValue(t, key), 0.42);
  assert.equal(t.fm.ops[1].level, 0.42, 'the per-kind field older versions read follows');
  // The macro of an Instrument Rack maps a chain's synth's cutoff.
  L.setInstrument(w, room.id, 0, 'instrumentRack');
  t = L.tracksOf(w, room.id)[0];
  const rack = L.topInstrument(t.devices);
  const inner = rack.chains[0].devices[0];
  assert.ok(L.mapMacro(w, room.id, 0, rack.id, 0, inner.id, 'cutoff'));
  t = L.tracksOf(w, room.id)[0];
  assert.equal(L.topInstrument(t.devices).macros[0].maps[0].field, 'cutoff');
  assert.equal(L.pathChange({ amp: { attack: 1, decay: 2 } }, 'amp.attack', 5).amp.decay, 2);
});
