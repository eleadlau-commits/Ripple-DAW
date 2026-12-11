import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song(tracks) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Chains' }, 1000);
  if (tracks) M.updateRoom(w, room.id, { tracks });
  return { w, room: M.roomOf(w, room.id) };
}

// A track as an older version saved it: the per-kind fields, `chain`, `midiChain`, automation
// under the old keys.
const OLD = {
  lane: 0, instrument: {}, chain: ['gate', 'plugins', 'eq', 'comp', 'reverb'], midiChain: ['midiChord', 'midiArp'],
  eq: { on: true, mid: 4 }, comp: { on: false, threshold: -30 }, gate: { on: true }, reverb: { on: true, mix: 0.2 },
  saturator: { on: true, drive: 12 }, // saved, but not in the chain: it never ran
  midiArp: { on: true, rate: 0.5 }, midiChord: { on: true },
  plugins: [{ slot: 1, path: 'C:/x.vst3', name: 'X' }],
  automation: { eqMid: [[0, 1], [2, 3]], gain: [[0, 1]] },
};

test('an older song reads as devices in the order it ran, with ids of their kinds', () => {
  const { w, room } = song([OLD]);
  const before = JSON.stringify(room.tracks);
  const t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.devices.map((d) => d.id), ['midiChord', 'midiArp', 'synth', 'gate', 'plug1', 'eq', 'comp', 'reverb']);
  assert.deepEqual(t.devices.map((d) => d.on), [true, true, true, true, true, true, false, true]);
  assert.equal(t.devices.find((d) => d.id === 'eq').mid, 4);
  assert.equal(t.devices.find((d) => d.id === 'reverb').mix, 0.2);
  assert.equal(t.devices.find((d) => d.id === 'plug1').slot, 1);
  assert.ok(!t.devices.some((d) => d.kind === 'saturator'), 'what never ran stays out');
  assert.deepEqual(t.automation['dev:eq:mid'], [[0, 1], [2, 3]], 'automation moves to the device');
  assert.equal(t.automation.eqMid, undefined);
  assert.deepEqual(t.automation.gain, [[0, 1]]);
  assert.equal(JSON.stringify(M.roomOf(w, room.id).tracks), before, 'reading writes nothing');
  // The old fields still read as before.
  assert.deepEqual(t.chain, ['gate', 'plugins', 'eq', 'comp', 'reverb']);
  assert.deepEqual(t.midiChain, ['midiChord', 'midiArp']);
  assert.equal(t.saturator.drive, 12, 'a kind it does not run keeps its saved settings');
});

test('saving writes devices[] and the old fields from the first device of each kind', () => {
  const { w, room } = song([OLD]);
  L.addDevice(w, room.id, 0, 'eq'); // a second EQ, at the end
  L.setDevice(w, room.id, 0, 'eq-2', { mid: -6 });
  const saved = M.roomOf(w, room.id).tracks.find((x) => x.lane === 0);
  assert.deepEqual(saved.devices.map((d) => d.id), ['midiChord', 'midiArp', 'synth', 'gate', 'plug1', 'eq', 'comp', 'reverb', 'eq-2']);
  assert.equal(saved.eq.mid, 4, 'eq: the first EQ, for older versions');
  assert.deepEqual(saved.chain, ['gate', 'plugins', 'eq', 'comp', 'reverb']);
  assert.ok(saved.automation['dev:eq:mid'], 'automation saved under its new key');
  // Read back, the same.
  const t = L.tracksOf(w, room.id)[0];
  assert.equal(t.devices.at(-1).mid, -6);
  // An old-style change lands on the first device of its kind.
  L.setTrack(w, room.id, 0, { eq: { mid: 2 } });
  const t2 = L.tracksOf(w, room.id)[0];
  assert.equal(t2.devices.find((d) => d.id === 'eq').mid, 2);
  assert.equal(t2.devices.find((d) => d.id === 'eq-2').mid, -6);
});

test('a Flowstate round trip keeps the devices: unknown fields pass through untouched', () => {
  const { w, room } = song([OLD]);
  L.addDevice(w, room.id, 0, 'chorus');
  // Flowstate keeps room fields it doesn't know as they are; a JSON round trip stands in for it.
  const copy = JSON.parse(JSON.stringify(M.roomOf(w, room.id)));
  const w2 = M.emptyWorld();
  w2.rooms.push(copy);
  assert.deepEqual(L.tracksOf(w2, copy.id)[0].devices, L.tracksOf(w, room.id)[0].devices);
});

test('devices: duplicate, toggle, delete with their automation, move, ids stay unique', () => {
  const { w, room } = song();
  L.addDevice(w, room.id, 0, 'comp');
  const t0 = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t0.devices.map((d) => d.id), ['eq', 'comp', 'comp-2']);
  const dup = L.duplicateDevice(w, room.id, 0, 'comp-2');
  assert.equal(dup.id, 'comp-3');
  L.setDevice(w, room.id, 0, 'comp-3', { on: false });
  L.setAutomation(w, room.id, 0, L.devKey('comp-3', 'threshold'), [[0, -20]]);
  let t = L.tracksOf(w, room.id)[0];
  assert.equal(t.devices[3].on, false);
  assert.ok(t.automation['dev:comp-3:threshold']);
  assert.equal(L.autoName(t, 'dev:comp-3:threshold'), 'Compressor threshold 3');
  L.moveDevice(w, room.id, 0, 'comp-3', 0);
  assert.deepEqual(L.tracksOf(w, room.id)[0].devices.map((d) => d.id), ['comp-3', 'eq', 'comp', 'comp-2']);
  L.removeDevice(w, room.id, 0, 'comp-3');
  t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.devices.map((d) => d.id), ['eq', 'comp', 'comp-2']);
  assert.equal(t.automation['dev:comp-3:threshold'], undefined, 'its automation goes with it');
  // MIDI effects stay first, and only on instrument tracks.
  assert.equal(L.insertDevice(w, room.id, 0, 'midiArp'), null);
  L.setTrack(w, room.id, 0, { instrument: L.synthOf(null) });
  L.insertDevice(w, room.id, 0, 'midiArp', { index: 99 });
  assert.equal(L.tracksOf(w, room.id)[0].devices[0].kind, 'midiArp');
});

test('racks: chains of devices, macros mapped with ranges, copies keep their own mappings', () => {
  const { w, room } = song();
  L.addDevice(w, room.id, 0, 'utility');
  const { id } = L.groupDevices(w, room.id, 0, ['eq', 'utility']);
  let t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.devices.map((d) => d.id), ['rack', 'comp']);
  assert.deepEqual(t.devices[0].chains[0].devices.map((d) => d.id), ['eq', 'utility']);
  L.addRackChain(w, room.id, 0, id);
  L.insertDevice(w, room.id, 0, 'reverb', { into: { rack: id, chain: 1 } });
  L.setRackChain(w, room.id, 0, id, 1, { volume: 0.5, solo: true });
  L.mapMacro(w, room.id, 0, id, 0, 'eq', 'mid', { min: -6, max: 6 });
  L.mapMacro(w, room.id, 0, id, 0, 'reverb', 'mix');
  L.setMacro(w, room.id, 0, id, 0, { value: 0.25, name: 'Tone' });
  t = L.tracksOf(w, room.id)[0];
  const r = t.devices[0];
  assert.deepEqual(r.chains.map((c) => [c.name, c.volume, c.solo, c.devices.length]), [['Chain 1', 1, false, 2], ['Chain 2', 0.5, true, 1]]);
  assert.deepEqual(r.macros[0].maps, [{ device: 'eq', field: 'mid', min: -6, max: 6 }, { device: 'reverb', field: 'mix', min: 0, max: 1 }]);
  assert.equal(L.macroValue(r.macros[0].maps[0], 0.25), -3);
  assert.equal(L.autoName(t, 'dev:rack:macro0'), 'Audio Effect Rack: Tone');
  // What the engine reads: slots for every device, the rack's chains as slots, its mappings.
  const slots = new L.DeviceSlots();
  const m = L.devicesMessage(t.devices, slots);
  assert.deepEqual(m.order, [slots.slot('rack'), slots.slot('comp')]);
  assert.deepEqual(m.racks[0].chains, [[slots.slot('eq'), slots.slot('utility')], [slots.slot('reverb')]]);
  assert.deepEqual(m.racks[0].maps[0], [0, slots.slot('eq'), L.layoutIndex('eq', 'mid'), -6, 6, 0, 0, 0]);
  const rackUnit = m.units.find((u) => u.slot === slots.slot('rack'));
  assert.equal(rackUnit.code, 64);
  assert.deepEqual(rackUnit.floats.slice(0, 2), [0.25, 0]);
  assert.deepEqual(rackUnit.floats.slice(L.MACROS, L.MACROS + 8), [1, 0, 0, 0, 0.5, 0, 0, 1]);
  // Duplicating a rack copies what it holds, and its macros move the copies.
  const copy = L.duplicateDevice(w, room.id, 0, 'rack');
  const c = L.findDevice(L.tracksOf(w, room.id)[0].devices, copy.id);
  const inner = c.chains[0].devices.map((d) => d.id);
  assert.ok(!inner.includes('eq'));
  assert.equal(c.macros[0].maps[0].device, inner[0]);
  // A device moves into a rack, and its slot is kept as the chain changes.
  const before = slots.slot('comp');
  L.placeDevice(w, room.id, 0, 'comp', 0, { rack: id, chain: 0 });
  const t3 = L.tracksOf(w, room.id)[0];
  assert.deepEqual(L.findDevice(t3.devices, id).chains[0].devices.map((d) => d.id), ['comp', 'eq', 'utility']);
  L.devicesMessage(t3.devices, slots);
  assert.equal(slots.slot('comp'), before, 'the same slot: its state lives on');
  // Removing the rack takes what it holds, and every slot is free again for others.
  L.removeDevice(w, room.id, 0, id);
  assert.deepEqual(L.flatDevices(L.tracksOf(w, room.id)[0].devices).map((d) => d.kind), ['rack', 'eq', 'utility', 'reverb']);
});

test('the engine numbers of each kind follow its layout; automation codes address an instance', () => {
  const eq = L.deviceOf({ id: 'eq-2', kind: 'eq', on: true, mid: 3, cut: 50 });
  assert.deepEqual(L.deviceFloats(eq), [1, 50, 120, 0, 1000, 3, 0.9, 8000, 0]);
  const sat = L.deviceOf({ id: 'saturator', kind: 'saturator', curve: 'tape' });
  assert.equal(L.deviceFloats(sat)[1], 3);
  for (const [k, info] of Object.entries(L.DEVICE_KINDS)) {
    if (info.role === 'plugin') continue;
    const d = L.deviceOf({ id: k, kind: k });
    const v = L.deviceFloats(d);
    assert.ok(v.length <= L.DEVICE_FLOATS && v.every(Number.isFinite), k);
    for (const p of L.kindParams(k)) assert.ok(L.layoutIndex(k, p.field) >= 0, `${k}.${p.field} is in its layout`);
  }
  assert.equal(L.deviceFloats(L.deviceOf({ id: 'delay', kind: 'delay', sync: true }), { automated: new Set(['time']) })[1], 0, 'automated time leaves the tempo');
  assert.equal(L.unitParam(2, 'comp', 'threshold'), L.UNIT_PARAMS_AT + 2 * L.DEVICE_FLOATS + 1);
  assert.equal(L.unitParam(null, 'comp', 'threshold'), null);
});

test('the master: an older song reads as EQ, compressor and limiter; any device can join', () => {
  const { w, room } = song();
  M.updateRoom(w, room.id, { master: { gain: 0.8, eq: { on: true, low: 2 }, limiter: { on: true, ceiling: -2 } } });
  let m = L.masterOf(M.roomOf(w, room.id));
  assert.deepEqual(m.devices.map((d) => d.id), ['eq', 'comp', 'limiter']);
  assert.equal(m.devices[2].ceiling, -2);
  assert.equal(m.devices[1].threshold, -12, 'the glue compressor at its defaults');
  L.addDevice(w, room.id, L.MASTER_LANE, 'saturator', 2);
  L.setMaster(w, room.id, { limiter: { gain: 3 } });
  m = L.masterOf(M.roomOf(w, room.id));
  assert.deepEqual(m.devices.map((d) => d.kind), ['eq', 'comp', 'saturator', 'limiter']);
  assert.equal(m.limiter.gain, 3, 'the limiter: the first one');
  assert.equal(M.roomOf(w, room.id).master.limiter.gain, 3, 'and saved where older versions look');
});

test('slots: kept per device, freed when it goes, the lowest free one for a new device', () => {
  const s = new L.DeviceSlots(4);
  s.keep(['a', 'b', 'c']);
  assert.deepEqual(['a', 'b', 'c'].map((x) => s.slot(x)), [0, 1, 2]);
  s.keep(['c', 'a']);
  assert.equal(s.slot('b'), null);
  s.keep(['c', 'a', 'd', 'e', 'f']);
  assert.deepEqual(['a', 'c', 'd', 'e', 'f'].map((x) => s.slot(x)), [0, 2, 1, 3, null]);
});
