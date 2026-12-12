// The Granulator (core/granular.js) and the Clipper, Transient Shaper and Tape device modules
// (core/devices/clipper.js, transient-shaper.js, tape.js).
// node --test core/tests/granular.test.js
import { test, assert } from './testing.js';
import * as G from '../granular.js';
import * as C from '../devices/clipper.js';
import * as T from '../devices/transient-shaper.js';
import * as P from '../devices/tape.js';
import * as L from '../lite.js';
import * as M from '../model.js';

test('settings makers fill defaults and hold every value to its range', () => {
  const g = G.granulatorOf({ mode: 'bogus', position: 3, size: 1, density: 1e6, pitch: -99, root: 200.4, amp: { attack: -5 }, freeze: 1 });
  assert.equal(g.mode, 'classic');
  assert.equal(g.position, 1);
  assert.equal(g.size, 5);
  assert.equal(g.density, 200);
  assert.equal(g.pitch, -48);
  assert.equal(g.root, 127);
  assert.equal(g.amp.attack, 0);
  assert.equal(g.amp.release, 400);
  assert.equal(g.freeze, true);
  assert.equal(g.media, null);
  const c = C.clipperOf({ curve: 'analog', oversample: 3, ceiling: 5 });
  assert.deepEqual([c.on, c.curve, c.oversample, c.ceiling], [true, 'analog', 2, 0]);
  const t = T.transientOf({ attack: 5, length: 1 });
  assert.deepEqual([t.attack, t.length, t.lookahead], [1, 20, false]);
  const p = P.tapeOf({ on: false, slam: -40 });
  assert.deepEqual([p.on, p.slam, p.bump], [false, -12, 0.5]);
});

test('the engine numbers come in from_floats order and length', () => {
  const g = G.granulatorOf({ mode: 'cloud', freeze: true, root: 48 });
  const f = G.granulatorFloats(g);
  assert.equal(f.length, G.GRANULATOR_FLOATS);
  assert.equal(f[0], 1);
  assert.equal(f[9], 1);
  assert.equal(f[11], 48);
  assert.equal(f[18], -6);
  assert.ok(f.every(Number.isFinite));
  // The effects through the registry's layout (core/lite.js deviceFloats).
  const c = L.deviceFloats({ kind: 'clipper', ...C.clipperOf({ curve: 'hard', oversample: 4 }) });
  assert.equal(c.length, C.CLIPPER_FLOATS);
  assert.deepEqual(c.slice(0, 2), [1, 0]);
  assert.equal(c[6], 4);
  const t = L.deviceFloats({ kind: 'transientShaper', ...T.transientOf({ lookahead: true }) });
  // Its settings, then the sidechain it hears (none: 0; M22).
  assert.equal(t.length, T.TRANSIENT_FLOATS + 1);
  assert.equal(t[5], 1);
  assert.equal(t[8], 0);
  assert.equal(L.deviceFloats({ kind: 'transientShaper', ...T.transientOf({}) }, { key: 2 })[8], 2);
  assert.equal(L.deviceFloats({ kind: 'clipper', ...C.clipperOf({ delta: true }) })[8], 1);
  assert.equal(L.deviceFloats({ kind: 'tape', ...P.tapeOf({}) }).length, P.TAPE_FLOATS);
  assert.equal(L.DEVICE_KINDS.clipper.code, 91);
  assert.equal(L.DEVICE_KINDS.transientShaper.code, 92);
  assert.equal(L.DEVICE_KINDS.tape.code, 93);
});

test('the pictures follow the engine curves', () => {
  // Clouds' windows: a box, a triangle, a raised cosine.
  assert.equal(G.grainWindow(0, 0.1), 1);
  assert.ok(Math.abs(G.grainWindow(0.49, 0.5) - 0.5) < 0.01);
  assert.ok(Math.abs(G.grainWindow(1, 0.25) - 0.1464) < 1e-3);
  // The clipper's curves hold ±1 and pass small signals.
  for (const curve of C.CLIP_CURVES) {
    for (const u of [-5, -1, 0, 1, 5]) assert.ok(Math.abs(C.clipCurve(curve, 0.5, u)) <= 1 + 1e-9, `${curve} ${u}`);
  }
  assert.equal(C.clipCurve('soft', 0.5, 0.3), 0.3);
  assert.equal(C.clipCurve('analog', 0.5, 0), 0);
  // Tape's Spiral peaks where its input is clipped.
  assert.ok(Math.abs(P.tapeCurve(0, 5) - 1 / 1.2533141373155) < 1e-9);
  assert.ok(T.transientShape({ attack: 1, sustain: 0, speed: 20, length: 300 }, 0.001) > T.transientShape({ attack: 0, sustain: 0, speed: 20, length: 300 }, 0.001));
});

test('every Granulator preset is a full, valid setting', () => {
  assert.ok(G.GRANULATOR_PRESETS.length >= 5);
  for (const [name] of G.GRANULATOR_PRESETS) assert.ok(G.granulatorPreset(name), name);
  const pad = G.granulatorPreset('Frozen Pad');
  assert.equal(pad.freeze, true);
  assert.equal(pad.amp.attack, 900);
  assert.equal(pad.amp.sustain, 1, 'amp keeps the defaults it does not change');
  assert.equal(G.granulatorPreset('nope'), null);
});

test('a Granulator track saves its settings and its sample; a rack chain\'s too', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Grains' }, 1000);
  M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 4, at: 0, lane: 3 });
  L.setInstrument(w, room.id, 4, 'granulator');
  let t = L.tracksOf(w, room.id)[4];
  assert.equal(t.instrumentKind, 'granulator');
  assert.equal(L.topInstrument(t.devices).kind, 'granulator');
  L.setTrack(w, room.id, 4, { granulator: { ...t.granulator, media: 'g1', name: 'Choir', size: 5000, amp: { attack: 50 } } });
  t = L.tracksOf(w, room.id)[4];
  assert.equal(t.granulator.media, 'g1');
  assert.equal(t.granulator.size, 1000);
  assert.equal(t.granulator.amp.attack, 50);
  assert.equal(t.granulator.amp.release, 400, 'the envelope keeps what it did not change');
  assert.equal(L.topInstrument(t.devices).media, 'g1', 'the device holds the sample');
  assert.ok(L.instrumentMedia(w, room.id).includes('g1'), 'the song keeps its file');
  const [x] = L.instrumentTargets(t);
  assert.equal(x.kind, 'granulator');
  assert.equal(x.settings.media, 'g1');
  // In an Instrument Rack's chain.
  L.setInstrument(w, room.id, 4, 'instrumentRack');
  t = L.tracksOf(w, room.id)[4];
  const rack = L.topInstrument(t.devices);
  const inner = rack.chains[0].devices[0];
  assert.equal(inner.kind, 'granulator');
  L.setInstrumentDevice(w, room.id, 4, inner.id, { granulator: { media: 'g2', freeze: true } });
  t = L.tracksOf(w, room.id)[4];
  assert.ok(L.instrumentMedia(w, room.id).includes('g2'));
  assert.equal(L.instrumentTargets(t)[1].settings.freeze, true);
});
