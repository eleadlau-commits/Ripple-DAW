// Racks round three (M21, Live 13): 32 macros (songs from before keep their 8 shown), mapping
// curves, reordering, macros as modulation sources, Round Robin, variations sized to 32.
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song(tracks) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Macros' }, 1000);
  if (tracks) M.updateRoom(w, room.id, { tracks });
  return { w, room: M.roomOf(w, room.id) };
}
const rackOf = (w, room, id) => L.findDevice(L.tracksOf(w, room.id)[0].devices, id);

// A track with an Audio Effect Rack of an EQ and a Utility, as a song from before saved it:
// eight macros, the first mapped, a variation of eight values.
function oldRack() {
  const macros = Array.from({ length: 8 }, (_, i) => ({ name: `M${i + 1}`, value: i / 10, maps: [] }));
  macros[0].maps = [{ device: 'eq', field: 'mid', min: -6, max: 6 }];
  const rack = {
    id: 'rack', kind: 'rack', on: true, name: 'Rack', macros,
    chains: [{ id: 'c1', name: 'A', volume: 1, pan: 0, devices: [{ id: 'eq', kind: 'eq', on: true }, { id: 'utility', kind: 'utility', on: true }] }],
  };
  return song([{ lane: 0, devices: [rack] }]);
}

test('a song from before reads with its 8 macros shown, 32 in all, and its variations kept at 8', () => {
  const { w, room } = oldRack();
  const r = rackOf(w, room, 'rack');
  assert.equal(r.macros.length, L.MACROS);
  assert.equal(L.MACROS, 32);
  assert.equal(L.macroCountOf(r), 8, 'old songs show their 8');
  assert.equal(r.macroCount, undefined, 'nothing new is written for them');
  assert.equal(r.macros[7].name, 'M8');
  assert.equal(r.macros[8].name, 'Macro 9');
  assert.deepEqual(r.macros[0].maps, [{ device: 'eq', field: 'mid', min: -6, max: 6 }], 'a map without a curve reads as before');
  // A chain rack's variation from before keeps its 8 values; recalling it leaves the rest.
  const ir = { id: 'instrumentRack', kind: 'instrumentRack', on: true, chains: [], macros: [], variations: [{ name: 'Old', values: [0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5] }] };
  const s = song([{ lane: 0, instrument: {}, devices: [ir] }]);
  let x = L.topInstrument(L.tracksOf(s.w, s.room.id)[0].devices);
  assert.equal(x.variations[0].values.length, 8);
  L.setMacro(s.w, s.room.id, 0, x.id, 20, { value: 0.9 });
  L.recallVariation(s.w, s.room.id, 0, x.id, 0);
  x = L.topInstrument(L.tracksOf(s.w, s.room.id)[0].devices);
  assert.equal(x.macros[0].value, 0.5);
  assert.equal(x.macros[20].value, 0.9, 'a macro past the variation keeps its value');
  // A new variation holds all 32.
  L.storeVariation(s.w, s.room.id, 0, x.id);
  assert.equal(L.topInstrument(L.tracksOf(s.w, s.room.id)[0].devices).variations[1].values.length, 32);
  // The engine's numbers: 32 macros, then the selector.
  const m = L.devicesMessage(L.tracksOf(s.w, s.room.id)[0].devices, new L.DeviceSlots());
  assert.equal(m.units.find((u) => u.code === 65).floats.length, 33);
});

test('the macros shown go from 1 to 32, and automation lists only those', () => {
  const { w, room } = oldRack();
  assert.equal(L.deviceParams(rackOf(w, room, 'rack')).length, 8);
  L.setMacroCount(w, room.id, 0, 'rack', 16);
  let r = rackOf(w, room, 'rack');
  assert.equal(r.macroCount, 16);
  assert.equal(L.deviceParams(r).length, 16);
  L.setMacroCount(w, room.id, 0, 'rack', 99);
  assert.equal(L.macroCountOf(rackOf(w, room, 'rack')), 32);
  L.setMacroCount(w, room.id, 0, 'rack', 0);
  r = rackOf(w, room, 'rack');
  assert.equal(L.macroCountOf(r), 1);
  assert.equal(r.macros[0].maps.length, 1, 'hiding macros keeps their mappings');
  // Macro 32 is automatable and named.
  assert.equal(L.layoutIndex('rack', 'macro31'), 31);
  assert.equal(L.layoutIndex('rack', 'macro32'), -1);
  L.setAutomation(w, room.id, 0, L.devKey('rack', 'macro31'), [[0, 0.2], [4, 0.8]]);
  const t = L.tracksOf(w, room.id)[0];
  assert.ok(t.automation[L.devKey('rack', 'macro31')], 'kept');
  assert.equal(L.autoName(t, L.devKey('rack', 'macro31')), 'Rack: Macro 32');
  assert.equal(L.autoText(L.devKey('rack', 'macro31'), 0.5), '50%');
});

test('mapping curves bend the way the engine does, and round-trip through the song', () => {
  // The engine's numbers (ripple_engine::dsp::macro_curve): an amount of 1/3 is an exponent of 2.
  assert.ok(Math.abs(L.macroCurve(0.5, 1 / 3) - 0.25) < 1e-9);
  assert.equal(L.macroCurve(0.5, 0.7, 's'), 0.5);
  assert.ok(L.macroCurve(0.1, 0.7, 's') < 0.1 && L.macroCurve(0.9, 0.7, 's') > 0.9);
  for (const shape of [undefined, 's']) {
    for (const a of [-1, -0.3, 0, 0.5, 1]) {
      for (let i = 0; i <= 20; i++) {
        const x = i / 20;
        const y = L.macroCurve(x, a, shape);
        assert.ok(Math.abs(L.macroCurveInverse(y, a, shape) - x) < 1e-6, `${a} ${shape} ${x}`);
      }
    }
  }
  const { w, room } = oldRack();
  L.setMacroMap(w, room.id, 0, 'rack', 0, 'eq', 'mid', { curve: 0.5, shape: 's' });
  let r = rackOf(w, room, 'rack');
  assert.deepEqual(r.macros[0].maps[0], { device: 'eq', field: 'mid', min: -6, max: 6, curve: 0.5, shape: 's' });
  // Saved and read back (a .briktion is the room as JSON).
  const back = song(JSON.parse(JSON.stringify(M.roomOf(w, room.id).tracks)));
  assert.deepEqual(rackOf(back.w, back.room, 'rack').macros[0].maps[0], r.macros[0].maps[0]);
  // Out of range: clamped; a shape it doesn't know: a power curve.
  L.setMacroMap(w, room.id, 0, 'rack', 0, 'eq', 'mid', { curve: 4, shape: 'zigzag' });
  r = rackOf(w, room, 'rack');
  assert.equal(r.macros[0].maps[0].curve, 1);
  assert.equal(r.macros[0].maps[0].shape, undefined);
  // The engine gets the curve and the shape after the log flag.
  L.setMacroMap(w, room.id, 0, 'rack', 0, 'eq', 'mid', { curve: -0.25, shape: 's' });
  const slots = new L.DeviceSlots();
  const msg = L.devicesMessage(L.tracksOf(w, room.id)[0].devices, slots);
  assert.deepEqual(msg.racks[0].maps[0], [0, slots.slot('eq'), L.layoutIndex('eq', 'mid'), -6, 6, 0, -0.25, 1]);
  // What the page shows a mapped parameter at.
  assert.ok(Math.abs(L.macroValue({ device: 'eq', field: 'mid', min: -6, max: 6, curve: 1 / 3 }, 0.5) - -3) < 1e-9);
});

test('a macro modulates another macro, which moves what it maps', () => {
  const { w, room } = oldRack();
  assert.equal(L.mapMacro(w, room.id, 0, 'rack', 2, 'rack', 'macro2'), null, 'not itself');
  L.mapMacro(w, room.id, 0, 'rack', 2, 'rack', 'macro0', { min: 0, max: 0.5 });
  let r = rackOf(w, room, 'rack');
  assert.deepEqual(r.macros[2].maps, [{ device: 'rack', field: 'macro0', min: 0, max: 0.5 }]);
  // Macro 1 is set to 0; macro 3 at 0.2 adds 0.1.
  const mods = L.modulatedMacros(r);
  assert.ok(Math.abs(mods[0] - 0.1) < 1e-9, `${mods[0]}`);
  assert.equal(mods[2], 0.2, 'the source keeps its own value');
  const slots = new L.DeviceSlots();
  const msg = L.devicesMessage(L.tracksOf(w, room.id)[0].devices, slots);
  assert.deepEqual(msg.racks[0].maps.find((x) => x[0] === 2), [2, slots.slot('rack'), 0, 0, 0.5, 0, 0, 0], 'a modulation targets the rack itself');
  // Taking the rack's own mapping off works like any other.
  L.unmapMacro(w, room.id, 0, 'rack', 2, 'rack', 'macro0');
  r = rackOf(w, room, 'rack');
  assert.deepEqual(r.macros[2].maps, []);
});

test('reordering macros carries their names, maps, automation, envelopes, MIDI mappings and variations', () => {
  const { w, room } = oldRack();
  L.setMacro(w, room.id, 0, 'rack', 0, { value: 0.9 });
  L.mapMacro(w, room.id, 0, 'rack', 3, 'rack', 'macro0');
  L.setAutomation(w, room.id, 0, L.devKey('rack', 'macro0'), [[0, 0.1], [2, 0.6]]);
  L.addMapping(w, room.id, { type: 'cc', channel: 0, number: 21, target: `track:0:${L.devKey('rack', 'macro0')}` });
  M.updateRoom(w, room.id, { midi: [{ id: 'm1', lane: 0, at: 0, len: 4, offset: 0, name: 'Clip', notes: [], envelopes: { [L.devKey('rack', 'macro0')]: [[0, 0.3]] } }] });
  // Move macro 1 to place 3: 2 and 3 move up one.
  L.moveMacro(w, room.id, 0, 'rack', 0, 2);
  const t = L.tracksOf(w, room.id)[0];
  const r = L.findDevice(t.devices, 'rack');
  assert.deepEqual(r.macros.slice(0, 4).map((m) => m.name), ['M2', 'M3', 'M1', 'M4']);
  assert.equal(r.macros[2].value, 0.9);
  assert.deepEqual(r.macros[2].maps.map((p) => p.field), ['mid'], 'its mapping went with it');
  assert.deepEqual(r.macros[3].maps, [{ device: 'rack', field: 'macro2', min: 0, max: 1 }], 'a modulation of it follows it');
  assert.ok(t.automation[L.devKey('rack', 'macro2')] && !t.automation[L.devKey('rack', 'macro0')], 'its automation moved');
  const room2 = M.roomOf(w, room.id);
  assert.ok(room2.midi[0].envelopes[L.devKey('rack', 'macro2')], 'clip envelopes follow');
  assert.equal(L.midiMapOf(room2)[0].target, `track:0:${L.devKey('rack', 'macro2')}`, 'MIDI mappings follow');
  // Variations: an old one of 8 values is sized to 32 and reordered.
  const ir = { id: 'instrumentRack', kind: 'instrumentRack', on: true, chains: [], macros: [], variations: [{ name: 'V', values: [1, 0, 0, 0, 0, 0, 0, 0.5] }] };
  const s = song([{ lane: 0, instrument: {}, devices: [ir] }]);
  L.moveMacro(s.w, s.room.id, 0, 'instrumentRack', 7, 0);
  const v = L.topInstrument(L.tracksOf(s.w, s.room.id)[0].devices).variations[0].values;
  assert.equal(v.length, 32);
  assert.deepEqual(v.slice(0, 3), [0.5, 1, 0]);
  assert.equal(L.moveMacro(s.w, s.room.id, 0, 'instrumentRack', 3, 3), null, 'nowhere to go');
});

test('Round Robin is saved on Instrument and MIDI Effect Racks and reaches the engine', () => {
  const s = song([{ lane: 0, instrument: {} }]);
  L.setInstrument(s.w, s.room.id, 0, 'instrumentRack');
  const id = L.topInstrument(L.tracksOf(s.w, s.room.id)[0].devices).id;
  const last = () => L.devicesMessage(L.tracksOf(s.w, s.room.id)[0].devices, new L.DeviceSlots()).chains[0].floats.at(-1);
  assert.equal(last(), 0);
  L.setDevice(s.w, s.room.id, 0, id, { roundRobin: true });
  assert.equal(L.topInstrument(L.tracksOf(s.w, s.room.id)[0].devices).roundRobin, true);
  assert.equal(last(), 1, 'the last number of the layout');
  L.setDevice(s.w, s.room.id, 0, id, { roundRobin: false });
  assert.equal(L.topInstrument(L.tracksOf(s.w, s.room.id)[0].devices).roundRobin, undefined, 'off is not written');
  // A Drum Rack's pads are its notes: it has none.
  const d = song([{ lane: 0, instrument: {}, devices: [{ id: 'drumRack', kind: 'drumRack', on: true, chains: [], roundRobin: true }] }]);
  assert.equal(L.topInstrument(L.tracksOf(d.w, d.room.id)[0].devices).roundRobin, undefined);
});
