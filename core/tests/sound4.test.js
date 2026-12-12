// Round four (core/sound4.js): new devices, modulators, instruments, the Sampler's Simpler
// modes and Hybrid Reverb's own impulse response. node --test core/tests/sound4.test.js
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Round four' }, 1000);
  M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 4, at: 0, lane: 3 });
  return { w, room };
}

const SOUND4 = ['pedal', 'erosion', 'vinyl', 'resonators', 'spectrum', 'tuner', 'lfo', 'envFollower', 'shaper'];
// ripple_engine::chain::KINDS floats per kind (fx4.rs and modulators.rs *_N).
const FLOATS = { pedal: 10, erosion: 5, vinyl: 11, resonators: 28, spectrum: 2, tuner: 2, lfo: 10, envFollower: 6, shaper: 40 };

test('round four devices are chain kinds with codes 78..86 (68..76 are effects round six), held to range', () => {
  const { w, room } = song();
  for (const k of SOUND4) assert.ok(L.insertDevice(w, room.id, 2, k), k);
  assert.deepEqual(SOUND4.map((k) => L.DEVICE_KINDS[k].code), [78, 79, 80, 81, 82, 83, 84, 85, 86]);
  const used = Object.values(L.DEVICE_KINDS).map((k) => k.code).filter((c) => c != null);
  assert.equal(new Set(used).size, used.length, 'codes are unique');
  // 68..76 went to effects round six (M22) once the instruments' holders moved to 96 on.
  const six = ['overdrive', 'alignDelay', 'spectralBlur', 'reEnveloper', 'pitchHack', 'gatedDelay', 'colorLimiter', 'pitchLoop89'];
  // 69, free after round six, went to the External Audio Effect (M23).
  assert.ok(used.filter((c) => c >= 68 && c <= 77).every((c) => [...six, 'externalFx'].some((k) => L.DEVICE_KINDS[k]?.code === c)), 'only round six (and External Audio Effect) in 68..77');
  const set = {
    pedal: { type: 'fuzz', gain: 4, midFreq: 'bogus' }, erosion: { freq: 1, mode: 'wide' }, vinyl: { crackle: -1 },
    resonators: { note: 200, res: [{ semis: 99 }] }, lfo: { wave: 'smooth', rate: 1000 }, envFollower: { rise: 0 },
    shaper: { points: [{ x: 0.5, y: 2 }, { x: 0.2, y: 0.5 }, { x: 1, y: 0 }] },
  };
  for (const [k, v] of Object.entries(set)) L.setDevice(w, room.id, 2, k, v);
  const t = L.tracksOf(w, room.id)[2];
  const d = (id) => L.findDevice(t.devices, id);
  assert.equal(d('pedal').type, 'fuzz');
  assert.equal(d('pedal').gain, 1);
  assert.equal(d('pedal').midFreq, 'mid');
  assert.equal(d('erosion').freq, 800);
  assert.equal(d('vinyl').crackle, 0);
  assert.equal(d('resonators').note, 108);
  assert.equal(d('resonators').res[0].semis, 24);
  assert.equal(d('resonators').res[1].semis, 7, 'the others keep their defaults');
  assert.equal(d('lfo').wave, 'smooth');
  assert.equal(d('lfo').rate, 40);
  assert.equal(d('envFollower').rise, 0.1);
  assert.deepEqual(d('shaper').points.map((p) => p.x), [0.5, 0.5, 1], 'in order along the cycle');
  assert.equal(d('shaper').points[0].y, 1);
  for (const k of SOUND4) assert.equal(L.deviceFloats(d(k)).length, FLOATS[k], k);
  assert.equal(L.deviceFloats(d('pedal'))[1], 2);
  assert.equal(L.deviceFloats(d('lfo'))[1], L.LFO_WAVES.indexOf('smooth'));
  assert.equal(L.deviceFloats(d('shaper'))[6], 3, 'the point count');
  // Every automatable parameter sits in its kind's layout.
  for (const k of SOUND4) for (const p of L.kindParams(k)) assert.ok(L.layoutIndex(k, p.field) >= 0, `${k}.${p.field}`);
});

test('a modulator maps to any device parameter of its owner through the macro path', () => {
  const { w, room } = song();
  L.insertDevice(w, room.id, 2, 'autoFilter');
  L.insertDevice(w, room.id, 2, 'lfo', { settings: { maps: [{ device: 'autoFilter', field: 'cutoff', min: 200, max: 8000 }, { device: 'gone', field: 'x', min: 0, max: 1 }] } });
  L.insertDevice(w, room.id, 2, 'rack');
  const t = L.tracksOf(w, room.id)[2];
  const slots = new L.DeviceSlots();
  const m = L.devicesMessage(t.devices, slots);
  const lfo = m.racks.find((r) => r.slot === slots.slot('lfo'));
  assert.deepEqual(lfo.chains, []);
  assert.deepEqual(lfo.maps, [[0, slots.slot('autoFilter'), L.layoutIndex('autoFilter', 'cutoff'), 200, 8000, 1, 0, 0]], 'a map to nothing is left out');
  assert.ok(m.racks.some((r) => r.slot === slots.slot('rack')), 'racks still go');
  // Saved as written; dropped maps are only those that aren't maps at all.
  assert.equal(L.findDevice(t.devices, 'lfo').maps.length, 2);
  assert.ok(L.isModulator('shaper') && !L.isModulator('pedal'));
});

test('meters get probes of their own, given back when they go', () => {
  const { w, room } = song();
  L.insertDevice(w, room.id, 2, 'spectrum');
  L.insertDevice(w, room.id, 2, 'tuner');
  const slots = new L.DeviceSlots();
  let t = L.tracksOf(w, room.id)[2];
  let m = L.devicesMessage(t.devices, slots);
  const a = L.probeOf(slots, 'spectrum'), b = L.probeOf(slots, 'tuner');
  assert.ok(a >= 1 && b >= 1 && a !== b);
  assert.equal(m.units.find((u) => u.code === 82).floats[1], a);
  L.removeDevice(w, room.id, 2, 'spectrum');
  t = L.tracksOf(w, room.id)[2];
  m = L.devicesMessage(t.devices, slots);
  assert.equal(L.probeOf(slots, 'spectrum'), 0);
  assert.equal(L.probeOf(slots, 'tuner'), b, 'the other keeps its probe');
  L.devicesMessage([], slots);
});

test('Analog and Electric are instruments; their numbers follow the engine', () => {
  const { w, room } = song();
  L.setInstrument(w, room.id, 4, 'analog');
  let t = L.tracksOf(w, room.id)[4];
  assert.equal(t.instrumentKind, 'analog');
  assert.equal(L.topInstrument(t.devices).kind, 'analog');
  L.setTrack(w, room.id, 4, { analog: { ...t.analog, routing: 'split', filter: [{ type: 'hp24', cutoff: 1e6 }] } });
  t = L.tracksOf(w, room.id)[4];
  assert.equal(t.analog.routing, 'split');
  assert.equal(t.analog.filter[0].cutoff, 20000);
  assert.equal(t.analog.filter[1].type, 'hp12', 'filter 2 keeps its default');
  const f = L.analogFloats(t.analog);
  assert.equal(f.length, 49);
  assert.equal(f[14], L.ANALOG_FILTERS.indexOf('hp24'));
  assert.equal(f[26], 2);
  const targets = L.instrumentTargets(t);
  assert.equal(targets[0].kind, 'analog');
  L.setInstrument(w, room.id, 4, 'electric');
  t = L.tracksOf(w, room.id)[4];
  assert.equal(t.instrumentKind, 'electric');
  assert.equal(L.electricFloats(t.electric).length, 12);
  assert.equal(L.electricOf({ symmetry: -5 }).symmetry, -1);
  assert.equal(t.analog.routing, 'split', 'Analog kept while Electric plays');
});

test('the Sampler keeps its Simpler mode and slices; the engine gets them warped', () => {
  const s = L.samplerOf({ mode: 'slice', slices: [0, 0.5, 0.25, 0.75, 2, 'x'], warp: true, sampleBpm: 90, fadeIn: -3 });
  assert.equal(s.mode, 'slice');
  assert.deepEqual(s.slices, [0, 0.5, 0.75], 'in order, inside the sample');
  assert.equal(s.fadeIn, 0);
  assert.equal(s.trigger, true);
  const v = L.simplerFloats(s, 120);
  assert.equal(v.length, L.SIMPLER_FLOATS);
  assert.deepEqual(v.slice(0, 7), [2, 0, 0, 1, 0, 0.75, 3]);
  assert.deepEqual(v.slice(8, 11), [0, 0.5, 0.75]);
  assert.equal(L.simplerFloats({ ...s, warp: false }, 120)[5], 0, 'unwarped');
  assert.equal(L.samplerOf(null).mode, 'classic');
  assert.deepEqual(L.slicesFrom(L.beatSlices(4, 120, 1)), [0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875]);
});

test('a Hybrid Reverb with its own impulse response keeps it, and the song keeps its file', () => {
  const { w, room } = song();
  L.insertDevice(w, room.id, 2, 'hybrid', { settings: { space: 'user', ir: 'mIR', irName: 'Church' } });
  const t = L.tracksOf(w, room.id)[2];
  const d = L.findDevice(t.devices, 'hybrid');
  assert.equal(d.space, 'user');
  assert.equal(d.ir, 'mIR');
  assert.equal(L.deviceFloats(d)[1], 6, 'User is the engine space 6');
  assert.ok(L.instrumentMedia(w, room.id).includes('mIR'));
  assert.equal(L.hybridOf({ space: 'hall' }).ir, undefined);
});

test('shapes for the cards: the Shaper, the LFO, pitches as notes', () => {
  const pts = L.shaperPoints([{ x: 0, y: 0 }, { x: 0.5, y: 1 }, { x: 1, y: 0 }]);
  assert.equal(L.shaperAt(pts, 0.25), 0.5);
  assert.equal(L.shaperAt(pts, 0.5), 1);
  const lfo = L.lfoOf({ wave: 'square', amount: 1 });
  assert.equal(L.modLfoAt(lfo, 0.1), 1);
  assert.equal(L.modLfoAt(lfo, 0.6), 0);
  assert.deepEqual(L.pitchNote(440), { note: 69, name: 'A3', cents: 0 });
  assert.equal(L.pitchNote(0), null);
  const r = L.resonatorNotes(L.resonatorsOf({ note: 60, modeB: true }));
  assert.equal(r.length, 5);
  assert.equal(r[0].note, 48);
});
