// Tension and the split racks' saved fields (core/tension.js). node --test core/tests/tension.test.js
import { test, assert } from './testing.js';
import * as T from '../tension.js';

test('tension settings are held to range and keep their choices', () => {
  const d = T.tensionOf(null);
  assert.equal(d.exciter, 'bow');
  assert.equal(d.body, 'guitar');
  const x = T.tensionOf({ exciter: 'plectrum', body: 'nope', position: 3, octave: 1.6, fine: -500, vibDepth: 'x', symTuning: 'fifths' });
  assert.equal(x.exciter, 'plectrum');
  assert.equal(x.body, 'guitar');
  assert.equal(x.position, 1);
  assert.equal(x.octave, 2);
  assert.equal(x.fine, -100);
  assert.equal(x.vibDepth, 0);
  assert.equal(x.symTuning, 'fifths');
  assert.deepEqual(T.tensionOf(x), x);
});

test('tension numbers are in the engine order, choices as indexes', () => {
  const f = T.tensionFloats(T.tensionOf({ exciter: 'hammer', body: 'cello', symTuning: 'fifths', gain: -3 }));
  assert.equal(f.length, T.TENSION_FLOATS);
  assert.equal(f.length, 31);
  assert.equal(f[0], 1);
  assert.equal(f[19], 3);
  assert.equal(f[27], 1);
  assert.equal(f[30], -3);
  assert.ok(f.every(Number.isFinite));
});

test('splits: crossovers in order a third of an octave apart, names per branch', () => {
  assert.equal(T.splitOf(null), null);
  assert.equal(T.splitOf({ kind: 'other' }), null);
  const s = T.splitOf({ kind: 'bands', bands: 9, crossovers: [5000, 100] });
  assert.equal(s.bands, 4);
  assert.equal(s.crossovers[0], 5000);
  assert.ok(s.crossovers[1] > 5000 * 1.25 && s.crossovers[2] > s.crossovers[1]);
  assert.equal(T.splitBranches(s), 4);
  assert.deepEqual(T.splitNames(T.splitOf({ kind: 'bands', bands: 3 })), ['Low < 250', '250–2.5k', 'High > 2.5k']);
  const ms = T.splitOf({ kind: 'midSide' });
  assert.equal(T.splitBranches(ms), 2);
  assert.deepEqual(T.splitNames(ms), ['Mid', 'Side']);
  assert.deepEqual(T.splitFloats(ms), [2, 3, 250, 2500, 8000, 0]);
  assert.deepEqual(T.splitFloats(s).slice(0, 2), [1, 4]);
  assert.deepEqual(T.splitFloats(null), [0, 0, 0, 0, 0, 0]);
});

test('linear-phase splits: a Multiband option, saved only when on, sent last', () => {
  const lin = T.splitOf({ kind: 'bands', bands: 3, linear: true });
  assert.equal(lin.linear, true);
  assert.equal(T.splitFloats(lin)[5], 1);
  assert.equal('linear' in T.splitOf({ kind: 'bands', bands: 3 }), false);
  assert.equal('linear' in T.splitOf({ kind: 'midSide', linear: true }), false);
  assert.equal(T.splitOf({ ...lin, linear: false }).linear, undefined);
  assert.equal(T.LINEAR_LATENCY, 2175);
});

test('tension presets are valid and named', () => {
  assert.ok(T.TENSION_PRESETS.length >= 8);
  for (const p of T.TENSION_PRESETS) {
    assert.ok(p.name);
    assert.deepEqual(T.tensionOf(p.settings), p.settings);
  }
  assert.ok(new Set(T.TENSION_PRESETS.map((p) => p.settings.exciter)).size === 3);
});

test('Tension is an instrument: on a track, its numbers the engine’s', async () => {
  const M = await import('../model.js');
  const L = await import('../lite.js');
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Strings' }, 1000);
  M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 4, at: 0, lane: 3 });
  L.setInstrument(w, room.id, 4, 'tension');
  let t = L.tracksOf(w, room.id)[4];
  assert.equal(t.instrumentKind, 'tension');
  assert.equal(L.topInstrument(t.devices).kind, 'tension');
  L.setTrack(w, room.id, 4, { tension: { ...t.tension, exciter: 'hammer', position: 7 } });
  t = L.tracksOf(w, room.id)[4];
  assert.equal(t.tension.exciter, 'hammer');
  assert.equal(t.tension.position, 1);
  assert.equal(L.instrumentTargets(t)[0].kind, 'tension');
  assert.equal(L.tensionFloats(t.tension)[0], 1);
  // The picture's harmonics: a pickup on a harmonic's node silences it.
  const h = T.tensionHarmonics(T.tensionOf({ pickup: (0.5 - 0.01) / 0.98 }), 8);
  assert.ok(h[1] < 1e-6 && h[0] > 0.1);
});

test('an Audio Effect Rack splits into bands or mid and side, chains named and numbers sent', async () => {
  const M = await import('../model.js');
  const L = await import('../lite.js');
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Split' }, 1000);
  M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 4, at: 0, lane: 0 });
  const made = L.insertDevice(w, room.id, 0, 'rack');
  const id = L.tracksOf(w, room.id)[0].devices.find((d) => d.kind === 'rack').id;
  assert.ok(made);
  L.setRackSplit(w, room.id, 0, id, { kind: 'bands', bands: 3 });
  let r = L.tracksOf(w, room.id)[0].devices.find((d) => d.id === id);
  assert.deepEqual(r.split, { kind: 'bands', bands: 3, crossovers: [250, 2500, 8000] });
  assert.deepEqual(r.chains.map((c) => c.name), ['Low < 250', '250–2.5k', 'High > 2.5k']);
  L.setRackSplit(w, room.id, 0, id, { crossovers: [120, 2500, 8000] });
  r = L.tracksOf(w, room.id)[0].devices.find((d) => d.id === id);
  assert.equal(r.chains[0].name, 'Low < 120');
  assert.equal(r.split.bands, 3);
  const floats = L.devicesMessage(L.tracksOf(w, room.id)[0].devices, new L.DeviceSlots()).units.find((u) => u.code === 64).floats;
  assert.deepEqual(floats.slice(L.MACROS + 32, L.MACROS + 37), [1, 3, 120, 2500, 8000]);
  L.setRackSplit(w, room.id, 0, id, { kind: 'midSide' });
  r = L.tracksOf(w, room.id)[0].devices.find((d) => d.id === id);
  assert.deepEqual(r.chains.map((c) => c.name), ['Mid', 'Side', 'High > 2.5k']);
  L.setRackSplit(w, room.id, 0, id, null);
  r = L.tracksOf(w, room.id)[0].devices.find((d) => d.id === id);
  assert.equal(r.split, undefined);
  assert.equal(r.chains.length, 3);
  // A song keeps it: saved and read back.
  L.setRackSplit(w, room.id, 0, id, { kind: 'bands', bands: 4, crossovers: [80, 400, 3000] });
  r = L.deviceOf(JSON.parse(JSON.stringify(L.tracksOf(w, room.id)[0].devices.find((d) => d.id === id))));
  assert.deepEqual(r.split, { kind: 'bands', bands: 4, crossovers: [80, 400, 3000] });
});
