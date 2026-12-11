import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song(tracks) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Racks' }, 1000);
  if (tracks) M.updateRoom(w, room.id, { tracks });
  return { w, room: M.roomOf(w, room.id) };
}
const saved = (w, room, lane = 0) => M.roomOf(w, room.id).tracks.find((x) => x.lane === lane);

test('an older instrument track reads with its instrument as a device, the old fields unchanged', () => {
  const old = { lane: 0, instrument: { cutoff: 900 }, instrumentKind: 'wavetable', wavetable: { gain: -3 }, sampler: { root: 48 } };
  const { w, room } = song([old]);
  const before = JSON.stringify(M.roomOf(w, room.id).tracks);
  const t = L.tracksOf(w, room.id)[0];
  const inst = L.topInstrument(t.devices);
  assert.equal(inst.kind, 'wavetable');
  assert.equal(inst.gain, -3);
  assert.equal(t.instrumentKind, 'wavetable');
  assert.equal(t.instrument.cutoff, 900, 'the synth settings stay');
  assert.equal(t.sampler.root, 48, 'what it does not play keeps its saved settings');
  assert.equal(JSON.stringify(M.roomOf(w, room.id).tracks), before, 'reading writes nothing');
  // The engine plays the same: one target, the track's own lane, the same kind and settings.
  const [x] = L.instrumentTargets(t);
  assert.equal(x.lane, 0);
  assert.equal(x.kind, 'wavetable');
  assert.deepEqual(x.settings, L.wavetableOf(old.wavetable));
});

test('an older synth track: the device carries its settings, and saving writes both forms', () => {
  const { w, room } = song([{ lane: 0, instrument: { cutoff: 700, gain: -6 } }]);
  let t = L.tracksOf(w, room.id)[0];
  assert.equal(L.topInstrument(t.devices).kind, 'synth');
  assert.deepEqual(L.instrumentTargets(t)[0].synth, L.synthOf({ cutoff: 700, gain: -6 }));
  // A card edits it in the per-kind form.
  L.setTrack(w, room.id, 0, { instrument: { cutoff: 1200 } });
  t = L.tracksOf(w, room.id)[0];
  assert.equal(L.topInstrument(t.devices).cutoff, 1200);
  const s = saved(w, room);
  assert.equal(s.instrument.cutoff, 1200, 'older versions read the synth field');
  assert.equal(s.devices.find((d) => d.kind === 'synth').cutoff, 1200);
  // Switching kinds swaps the device; the old kind's settings stay in its field.
  L.setInstrument(w, room.id, 0, 'fm');
  t = L.tracksOf(w, room.id)[0];
  assert.equal(L.topInstrument(t.devices).kind, 'fm');
  assert.equal(t.instrumentKind, 'fm');
  assert.equal(t.instrument.cutoff, 1200);
  L.setInstrument(w, room.id, 0, null);
  t = L.tracksOf(w, room.id)[0];
  assert.ok(!t.devices.some((d) => L.isInstrumentKind(d.kind)), 'an audio track has no instrument');
});

test('the old 16 pads read as a Drum Rack with a chain per loaded pad, and write back', () => {
  const pads = Array.from({ length: 16 }, () => null);
  pads[0] = { media: 'kick', name: 'Kick', gain: -2 };
  pads[2] = { media: 'hat', name: 'Hat', choke: 1 };
  pads[3] = { media: 'open', name: 'Open', choke: 1, tune: 3 };
  const { w, room } = song([{ lane: 0, instrument: {}, instrumentKind: 'drums', drums: { pads } }]);
  const t = L.tracksOf(w, room.id)[0];
  const r = L.topInstrument(t.devices);
  assert.equal(r.kind, 'drumRack');
  assert.deepEqual(r.chains.map((c) => c.note), [36, 38, 39]);
  assert.deepEqual(r.chains.map((c) => c.choke), [0, 1, 1]);
  const inst = L.chainInstrument(r.chains[2]);
  assert.equal(inst.kind, 'drumSampler');
  assert.equal(inst.tune, 3);
  assert.equal(inst.media, 'open');
  // Older versions still find their pads.
  assert.deepEqual(t.drums.pads.map((p) => p.media).slice(0, 4), ['kick', null, 'hat', 'open']);
  assert.equal(t.drums.pads[3].choke, 1);
  // The engine plays each pad's chain on its chain lane with a pad's settings.
  const targets = L.instrumentTargets(t);
  assert.ok(targets[0].rack, 'the track itself only holds the rack');
  assert.equal(targets[1].lane, L.chainLane(0, 0));
  assert.equal(targets[1].kind, 'drums');
  assert.equal(targets[3].pads[0].tune, 3);
  // Editing a pad the old way edits its chain.
  L.setPad(w, room.id, 0, 0, { gain: -9 });
  const r2 = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
  assert.equal(L.chainInstrument(r2.chains[0]).gain, -9);
  assert.equal(r2.chains.length, 3);
});

test('an Instrument Rack: chains with zones, the layout the engine reads, legacy fields from its first chain', () => {
  const { w, room } = song([{ lane: 0, instrument: {} }]);
  L.setInstrument(w, room.id, 0, 'instrumentRack');
  let t = L.tracksOf(w, room.id)[0];
  let r = L.topInstrument(t.devices);
  assert.equal(r.kind, 'instrumentRack');
  assert.equal(L.chainInstrument(r.chains[0]).kind, 'synth', 'the instrument became its first chain');
  L.addRackChain(w, room.id, 0, r.id);
  r = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
  L.insertDevice(w, room.id, 0, 'wavetable', { into: { rack: r.id, chain: 1 } });
  L.setRackChain(w, room.id, 0, r.id, 0, { key: { lo: 0, hi: 59, fadeLo: 0, fadeHi: 4 } });
  L.setRackChain(w, room.id, 0, r.id, 1, { key: { lo: 60, hi: 127 } });
  L.insertDevice(w, room.id, 0, 'reverb', { into: { rack: r.id, chain: 1 } });
  t = L.tracksOf(w, room.id)[0];
  r = L.topInstrument(t.devices);
  assert.deepEqual(r.chains[1].devices.map((d) => d.kind), ['wavetable', 'reverb']);
  assert.deepEqual(r.chains[0].key, { lo: 0, hi: 59, fadeLo: 0, fadeHi: 4 });
  const slots = new L.DeviceSlots();
  const m = L.devicesMessage(t.devices, slots);
  const rackSlot = slots.slot(r.id);
  assert.ok(m.order.includes(rackSlot), 'the rack runs at the top');
  assert.ok(!m.units.some((u) => u.code == null), 'instruments take no slot');
  const c = m.chains.find((x) => x.slot === rackSlot);
  assert.equal(c.chains, 2);
  // Chain 0: key 0..59 fade 0/4, then velocity, select, volume 1, pan 0, mute, solo, choke, play 255, 6 sends, no effects.
  assert.deepEqual(c.floats.slice(0, 4), [0, 59, 0, 4]);
  assert.equal(c.floats[17], 255);
  assert.equal(c.floats[24], 0);
  const second = c.floats.slice(25);
  assert.deepEqual(second.slice(0, 4), [60, 127, 0, 0]);
  assert.deepEqual(second.slice(24), [1, slots.slot(r.chains[1].devices[1].id), 0], 'the reverb runs in chain 2, and no Round Robin');
  // The chains play on their lanes.
  const targets = L.instrumentTargets(t);
  assert.deepEqual(targets.map((x) => x.kind), ['synth', 'synth', 'wavetable']);
  assert.deepEqual(targets.map((x) => x.lane), [0, L.chainLane(0, 0), L.chainLane(0, 1)]);
  // Older versions play its first chain's instrument.
  assert.equal(t.instrumentKind, 'synth');
  // The instrument of a chain is edited in its own form.
  L.setInstrumentDevice(w, room.id, 0, r.chains[1].devices[0].id, { wavetable: { gain: -9 } });
  assert.equal(L.chainInstrument(L.topInstrument(L.tracksOf(w, room.id)[0].devices).chains[1]).gain, -9);
  // The track's instrument is swapped, not deleted.
  assert.equal(L.deleteDevice(w, room.id, 0, r.id), null);
});

test('a MIDI Effect Rack holds MIDI effects only and runs before the instrument', () => {
  const { w, room } = song([{ lane: 0, instrument: {} }]);
  const { id } = L.insertDevice(w, room.id, 0, 'midiRack');
  L.insertDevice(w, room.id, 0, 'midiArp', { into: { rack: id, chain: 0 } });
  assert.equal(L.insertDevice(w, room.id, 0, 'reverb', { into: { rack: id, chain: 0 } }), null);
  L.insertDevice(w, room.id, 0, 'eq');
  const t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.devices.map((d) => d.kind).slice(0, 2), ['midiRack', 'synth']);
  assert.equal(t.devices.at(-1).kind, 'eq');
  assert.deepEqual(t.devices[0].chains[0].devices.map((d) => d.kind), ['midiArp']);
  // Not on an audio track.
  const s2 = song([{ lane: 0 }]);
  assert.equal(L.insertDevice(s2.w, s2.room.id, 0, 'midiRack'), null);
});

test('a Drum Rack pad: a sample loads, a reverb goes in its chain, sends and returns', () => {
  const { w, room } = song([{ lane: 0, instrument: {} }]);
  L.setInstrument(w, room.id, 0, 'drums');
  let r = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
  assert.equal(r.kind, 'drumRack');
  L.setDrumPad(w, room.id, 0, r.id, 36, { media: 'kick', name: 'Kick' });
  L.setDrumPad(w, room.id, 0, r.id, 120, { media: 'zap', name: 'Zap' });
  r = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
  assert.deepEqual(r.chains.map((c) => c.note), [36, 120]);
  L.insertDevice(w, room.id, 0, 'reverb', { into: { rack: r.id, chain: 0 } });
  L.addDrumReturn(w, room.id, 0, r.id);
  L.setRackChain(w, room.id, 0, r.id, 0, { sends: [0.5, 0, 0, 0, 0, 0] });
  const t = L.tracksOf(w, room.id)[0];
  r = L.topInstrument(t.devices);
  assert.deepEqual(r.chains[0].devices.map((d) => d.kind), ['drumSampler', 'reverb']);
  assert.equal(r.returns.length, 1);
  const slots = new L.DeviceSlots();
  const m = L.devicesMessage(t.devices, slots);
  const c = m.chains[0];
  assert.equal(c.returns, 1);
  assert.deepEqual(c.floats.slice(0, 4), [36, 36, 0, 0], 'a pad hears its note');
  assert.equal(c.floats[17], 36, 'a Drum Sampler plays at C1');
  assert.equal(c.floats[18], 0.5, 'its send');
  assert.ok(L.instrumentMedia(w, room.id).includes('zap'), 'a pad past the 16 keeps its sample in the song');
});

test('macros map plug-in parameters, and variations store, recall and randomise', () => {
  const { w, room } = song([{ lane: 0, instrument: {}, plugins: [{ slot: 0, path: 'C:/p.vst3', name: 'P' }] }]);
  L.setInstrument(w, room.id, 0, 'instrumentRack');
  let t = L.tracksOf(w, room.id)[0];
  const r = L.topInstrument(t.devices);
  const plug = t.devices.find((d) => d.kind === 'plugin');
  // The plug-in goes into the rack's chain, and macro 1 moves its parameter 7.
  L.placeDevice(w, room.id, 0, plug.id, 1, { rack: r.id, chain: 0 });
  t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(L.topInstrument(t.devices).chains[0].devices.map((d) => d.kind), ['synth', 'plugin']);
  assert.ok(!t.devices.some((d) => d.kind === 'plugin'), 'it runs once, in the chain');
  L.mapMacro(w, room.id, 0, r.id, 0, plug.id, 'param:7', { min: 0.2, max: 0.9 });
  t = L.tracksOf(w, room.id)[0];
  const slots = new L.DeviceSlots();
  const m = L.devicesMessage(t.devices, slots);
  const maps = m.racks.find((x) => x.slot === slots.slot(r.id)).maps;
  assert.deepEqual(maps, [[0, L.INSERT_BASE + 0, 7, 0.2, 0.9, 0, 0, 0]]);
  const chain = m.chains[0].floats;
  assert.deepEqual(chain.slice(24), [1, L.INSERT_BASE, 0], 'the plug-in runs in the chain');
  // Variations.
  L.setMacro(w, room.id, 0, r.id, 0, { value: 0.25 });
  L.storeVariation(w, room.id, 0, r.id, 'Soft');
  L.setMacro(w, room.id, 0, r.id, 0, { value: 0.75 });
  L.recallVariation(w, room.id, 0, r.id, 0);
  let rr = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
  assert.equal(rr.macros[0].value, 0.25);
  assert.equal(rr.variations[0].name, 'Soft');
  L.randomizeMacros(w, room.id, 0, r.id, () => 0.5);
  rr = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
  assert.equal(rr.macros[0].value, 0.5, 'a mapped macro moves');
  assert.equal(rr.macros[1].value, 0, 'an unmapped one stays');
  L.deleteVariation(w, room.id, 0, r.id, 0);
  assert.equal(L.topInstrument(L.tracksOf(w, room.id)[0].devices).variations.length, 0);
});

test('an older version reading a rack song still plays an instrument', () => {
  // What an older reader sees: the per-kind fields (it drops device kinds it doesn't know).
  const { w, room } = song([{ lane: 0, instrument: {} }]);
  L.setInstrument(w, room.id, 0, 'instrumentRack');
  const s = saved(w, room);
  assert.ok(s.instrument, 'still an instrument track');
  assert.ok(['synth', undefined].includes(s.instrumentKind));
  assert.ok(s.devices.some((d) => d.kind === 'instrumentRack'));
});

test('picking a plain instrument on a track playing an Instrument Rack replaces the rack', () => {
  const { w, room } = song([{ lane: 0, instrument: {} }]);
  L.setInstrument(w, room.id, 0, 'instrumentRack');
  assert.equal(L.topInstrument(L.tracksOf(w, room.id)[0].devices).kind, 'instrumentRack');
  L.setInstrument(w, room.id, 0, 'synth');
  let t = L.tracksOf(w, room.id)[0];
  assert.equal(L.topInstrument(t.devices).kind, 'synth');
  assert.equal(t.devices.filter((d) => L.isInstrumentKind(d.kind)).length, 1, 'one instrument');
  L.setInstrument(w, room.id, 0, 'drums');
  t = L.tracksOf(w, room.id)[0];
  assert.equal(L.topInstrument(t.devices).kind, 'drumRack');
  assert.equal(t.instrumentKind, 'drums');
});
