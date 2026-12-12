// node --test app/web/lite/instruments.test.mjs (build the wasm first: scripts/build-web.sh)
// Every instrument in the registry (core/devices/registry.js INSTRUMENTS), rendered in the
// browser engine at its defaults on a track as the song plays it: a four-note chord at velocity
// 100 peaks under full scale (M20 referee bug 1: Tension's peaked at 6.2), one note sounds near
// the synth's level, and every registered instrument has parameters automation can move, in its
// engine numbers' order (bug 2).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { render } from './render.js';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
const V = 100 / 127;
const peak = (o) => { let m = 0; for (const a of [o.left, o.right]) for (const x of a) m = Math.max(m, Math.abs(x)); return m; };

// A track playing `kind` at its defaults, as song.js renderJob sends it.
function play(kind, pitches) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Instruments' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
  L.setInstrument(w, room.id, 0, kind);
  const t = L.tracksOf(w, room.id)[0];
  assert.equal(t.instrumentKind, kind);
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }],
    clips: [], midi: [{ track: 0, start: 0, len: 96000, notes: pitches.map((p) => [0, 60000, p, V]) }],
    master: 1, start: 0, end: 96000, samples: [], instruments: [], pads: [], samplers: [],
  };
  for (const x of L.instrumentTargets(t)) if (!x.off) job.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings });
  return peak(render(wasm, job));
}

// Those that play a sample of the song are silent without one.
const SAMPLED = new Set(['sampler', 'drums', ...Object.values(L.INSTRUMENTS).filter((i) => i.media).map((i) => i.key)]);

test('every instrument\'s default chord peaks under full scale, one note near the synth\'s', () => {
  const synth = play('synth', [60]);
  for (const kind of L.INSTRUMENT_KINDS) {
    for (const chord of [[48, 55, 60, 64], [36, 43, 48, 52]]) {
      const p = play(kind, chord);
      assert.ok(Number.isFinite(p) && p < 1, `${kind} ${chord}: ${p.toFixed(3)}`);
    }
    if (SAMPLED.has(kind)) continue;
    const one = play(kind, [60]);
    // Within 12 dB of the synth's one note either way.
    assert.ok(one > synth / 4 && one < synth * 4, `${kind}: one C3 peaks at ${one.toFixed(3)} (synth ${synth.toFixed(3)})`);
  }
});

test('every registered instrument has parameters, laid out as its engine numbers', () => {
  for (const [key, inst] of Object.entries(L.INSTRUMENTS)) {
    if (!inst.floats) continue;
    const kind = L.DEVICE_KINDS[key];
    assert.ok(kind && kind.code != null, `${key} has a parameters' holder`);
    assert.ok(L.kindParams(key).length >= 8, `${key} has parameters`);
    const d = { id: key, kind: key, ...kind.settings({}) };
    assert.deepEqual(L.deviceFloats(d), inst.floats(inst.of({})), `${key}'s layout is its numbers`);
    // Each parameter is a number of its settings, inside its range.
    for (const p of L.kindParams(key)) {
      const i = L.layoutIndex(key, p.field);
      assert.ok(i >= 0, `${key} ${p.field} is in its layout`);
      const v = L.deviceFloats(d)[i];
      assert.ok(v >= p.min && v <= p.max, `${key} ${p.field} = ${v}`);
    }
  }
  // The four the referee found without any (M20 bug 2).
  for (const k of ['analog', 'electric', 'granulator', 'tension']) assert.ok(L.kindParams(k).length > 0, k);
});

test('a parameter automated on a registered instrument moves what it plays', () => {
  // Tension's volume automated to its minimum: silent.
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Auto' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
  L.setInstrument(w, room.id, 0, 'tension');
  const t0 = L.tracksOf(w, room.id)[0];
  const dev = L.topInstrument(t0.devices);
  const slots = new L.DeviceSlots();
  const msg = L.devicesMessage(t0.devices, slots);
  const param = L.unitParam(slots.slot(dev.id), 'tension', 'gain');
  assert.ok(param != null);
  const job = (automation) => {
    const j = {
      tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: msg }],
      clips: [], midi: [{ track: 0, start: 0, len: 48000, notes: [[0, 30000, 60, V]] }],
      master: 1, start: 0, end: 48000, samples: [], instruments: [], pads: [], samplers: [], automation,
    };
    for (const x of L.instrumentTargets(t0)) if (!x.off) j.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings });
    return peak(render(wasm, j));
  };
  const loud = job([]);
  const quiet = job([{ track: 0, param, points: [[0, -60], [48000, -60]] }]);
  assert.ok(loud > 0.05, `plays: ${loud}`);
  assert.ok(quiet < loud / 100, `automated to -60 dB: ${quiet} against ${loud}`);
});
