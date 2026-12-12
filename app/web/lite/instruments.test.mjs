// node --test app/web/lite/instruments.test.mjs (build the wasm first: scripts/build-web.sh)
// Every instrument in the registry (core/devices/registry.js INSTRUMENTS), rendered in the
// browser engine at its defaults on a track as the song plays it: a four-note chord at velocity
// 100 peaks under full scale (M20 referee bug 1: Tension's peaked at 6.2), one note sounds near
// the synth's level, and every registered instrument has parameters automation can move, in its
// engine numbers' order (bug 2).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import { render } from './render.js';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));
// Pure Data for the Patch Instrument (built by build-web.sh where wasi-libc is installed).
const pdUrl = new URL('../ripple_pd.wasm', import.meta.url);
const pdWasm = existsSync(pdUrl) ? readFileSync(pdUrl) : null;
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
  const texts = job.instruments.map((x) => x.settings?.patch?.text).filter(Boolean);
  if (texts.length && pdWasm) job.pd = { wasm: pdWasm, texts };
  return peak(render(wasm, job));
}

// Those that play a sample of the song are silent without one.
// Those that play only in the desktop app are silent here; a Pd patch plays when Pd is built.
const SAMPLED = new Set(['sampler', 'drums', ...Object.values(L.INSTRUMENTS).filter((i) => i.media || i.desktop || (i.key === 'pdInstrument' && !pdWasm)).map((i) => i.key)]);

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
    // A desktop-only instrument that plays hardware (the External Instrument) has few.
    assert.ok(L.kindParams(key).length >= (key === 'externalInstrument' ? 1 : 8), `${key} has parameters`);
    const d = { id: key, kind: key, ...kind.settings({}) };
    // (The External Instrument's holder also gives the key of its device's id: its second argument.)
    assert.deepEqual(L.deviceFloats(d), inst.floats(inst.of({}), d.id), `${key}'s layout is its numbers`);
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

test('Looplet plays its sample with each head where it is set', () => {
  // A sample whose first half is a 220 Hz tone and second half silence: a head looping the
  // second half is silent, one on the first half sounds; tape at speed 2 is an octave up.
  const n = 48000;
  const left = new Float32Array(n).map((_, i) => (i < n / 2 ? 0.5 * Math.sin((2 * Math.PI * 220 * i) / 48000) : 0));
  const play1 = (head) => {
    const w = M.emptyWorld();
    const room = M.makeRoom(w, { title: 'Looplet' }, 1000);
    M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
    L.setInstrument(w, room.id, 0, 'looplet');
    L.setTrack(w, room.id, 0, { looplet: { media: 'm1', name: 'Tone', attack: 0, heads: [{ on: true, ...head }, { on: false }, { on: false }, { on: false }] } });
    const t = L.tracksOf(w, room.id)[0];
    const job = {
      tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }],
      clips: [], midi: [{ track: 0, start: 0, len: 24000, notes: [[0, 24000, 60, 1]] }],
      master: 1, start: 0, end: 24000, samples: [{ left, right: left }], instruments: [], pads: [], samplers: [],
    };
    for (const x of L.instrumentTargets(t)) if (!x.off) job.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings, sample: 0 });
    return render(wasm, job).left.slice(4800);
  };
  const rms = (a) => Math.sqrt(a.reduce((s, x) => s + x * x, 0) / a.length);
  assert.ok(rms(play1({ start: 0, length: 0.5 })) > 0.1, 'the tone half sounds');
  assert.ok(rms(play1({ start: 0.5, length: 0.5 })) < 1e-4, 'the silent half is silent');
  // Zero crossings count the pitch: tape at speed 2 is twice as many as at speed 1.
  const crossings = (a) => a.reduce((c, x, i) => c + (i && (a[i - 1] < 0) !== (x < 0) ? 1 : 0), 0);
  const one = crossings(play1({ start: 0, length: 0.5 }));
  const two = crossings(play1({ start: 0, length: 0.5, speed: 2 }));
  assert.ok(Math.abs(two / one - 2) < 0.1, `${one} -> ${two}`);
  // Grains at speed 2 keep the pitch.
  const grain = crossings(play1({ start: 0, length: 0.5, speed: 2, mode: 'grain' }));
  assert.ok(Math.abs(grain / one - 1) < 0.1, `${one} -> ${grain}`);
  // M25: ping-pong over the tone half and the silent half, from the tone's end: it comes
  // back into the tone (a plain loop over the same place would run on into the silence and
  // wrap). A slow turn dips the level at each end.
  assert.ok(rms(play1({ start: 0.25, length: 0.5, pingpong: true })) > 0.05, 'ping-pong sounds');
});

test('Looplet\'s tape stop holds a let-go note while the tape slows (M25)', () => {
  const n = 48000;
  const left = new Float32Array(n).map((_, i) => 0.5 * Math.sin((2 * Math.PI * 220 * i) / 48000));
  const play = (stop) => {
    const w = M.emptyWorld();
    const room = M.makeRoom(w, { title: 'Looplet' }, 1000);
    M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
    L.setInstrument(w, room.id, 0, 'looplet');
    L.setTrack(w, room.id, 0, { looplet: { media: 'm1', name: 'Tone', attack: 0, release: 5, stop, heads: [{ on: true }, { on: false }, { on: false }, { on: false }] } });
    const t = L.tracksOf(w, room.id)[0];
    const job = {
      tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }],
      clips: [], midi: [{ track: 0, start: 0, len: 48000, notes: [[0, 12000, 60, 1]] }],
      master: 1, start: 0, end: 48000, samples: [{ left, right: left }], instruments: [], pads: [], samplers: [],
    };
    for (const x of L.instrumentTargets(t)) if (!x.off) job.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings, sample: 0 });
    return render(wasm, job).left;
  };
  const rms = (a) => Math.sqrt(a.reduce((s, x) => s + x * x, 0) / a.length);
  // 100 ms after the note ends: gone without a tape stop, still turning (lower) with one.
  const plain = rms(play(0).slice(16800, 19200));
  const stopped = rms(play(1000).slice(16800, 19200));
  assert.ok(plain < 1e-3, `${plain}`);
  assert.ok(stopped > 0.05, `${stopped}`);
});
