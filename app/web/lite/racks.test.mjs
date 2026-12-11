// node --test app/web/lite/racks.test.mjs (build the wasm first: scripts/build-web.sh)
// Songs from before racks render the same once their instrument is a device: the old job (the
// track's instrument fields, the 16 pads on its lane) against the new one (core/lite.js
// instrumentTargets: the instrument on its lane, or a Drum Rack's pads as chains on chain lanes).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { render } from './render.js';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));

function trackOf(saved) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Old' }, 1000);
  M.updateRoom(w, room.id, { tracks: [saved] });
  return L.tracksOf(w, room.id)[0];
}

const notes = [[0, 9000, 36, 0.9], [4000, 9000, 38, 0.7], [12000, 6000, 37, 0.5], [16000, 8000, 48, 1]];
const midi = [{ track: 0, start: 0, len: 48000, notes }];
const base = (t, extra) => ({ tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, ...extra(t) }], clips: [], midi, master: 1, start: 0, end: 30000 });
const hit = (f) => { const v = new Float32Array(12000).map((_, i) => Math.sin(i * f) * 0.4 * (1 - i / 12000)); return { left: v, right: v }; };

// The new job, as song.js renderJob builds it.
function newJob(t, samples, sampleOf) {
  const job = base(t, () => ({ devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }));
  job.samples = samples;
  job.instruments = [];
  job.pads = [];
  job.samplers = [];
  for (const x of L.instrumentTargets(t)) {
    if (x.off) continue;
    job.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings });
    if (x.kind === 'drums') x.pads.forEach((p, i) => p.media && job.pads.push({ track: x.lane, pad: i, sample: sampleOf(p.media), settings: p }));
  }
  return job;
}

const diff = (a, b) => a.reduce((m, x, i) => Math.max(m, Math.abs(x - b[i])), 0);
const peak = (a) => a.reduce((m, x) => Math.max(m, Math.abs(x)), 0);

test('an old synth track renders the same as its synth device', () => {
  const t = trackOf({ lane: 0, instrument: { cutoff: 1500, gain: -6, osc1: 'square' } });
  const old = base(t, (x) => ({ instrument: x.instrument, instrumentKind: 'synth' }));
  old.samples = [];
  const a = render(wasm, old), b = render(wasm, newJob(t, [], () => null));
  assert.ok(peak(a.left) > 0.01, 'it plays');
  assert.ok(diff(a.left, b.left) < 1e-6 && diff(a.right, b.right) < 1e-6, `the same: ${diff(a.left, b.left)}`);
});

test('an old Drum Rack renders the same as its pads as chains', () => {
  const pads = Array.from({ length: 16 }, () => null);
  pads[0] = { media: 'kick', name: 'Kick', gain: -2 };
  pads[1] = { media: 'hat', name: 'Hat', choke: 1, pan: 0.3 };
  pads[2] = { media: 'open', name: 'Open', choke: 1, tune: 2, oneShot: false };
  const t = trackOf({ lane: 0, instrument: {}, instrumentKind: 'drums', drums: { pads } });
  assert.equal(L.topInstrument(t.devices).kind, 'drumRack');
  const samples = [hit(0.01), hit(0.2), hit(0.05)];
  const index = { kick: 0, hat: 1, open: 2 };
  // The old job: the 16 pads on the track's own lane.
  const old = base(t, (x) => ({ instrument: x.instrument, instrumentKind: 'drums' }));
  old.samples = samples;
  old.pads = L.drumsOf({ pads }).pads.map((p, i) => (p.media ? { track: 0, pad: i, sample: index[p.media], settings: p } : null)).filter(Boolean);
  const a = render(wasm, old), b = render(wasm, newJob(t, samples, (m) => index[m]));
  assert.ok(peak(a.left) > 0.05, 'it plays');
  assert.ok(diff(a.left, b.left) < 1e-5 && diff(a.right, b.right) < 1e-5, `the same: ${diff(a.left, b.left)}`);
});

test('an Instrument Rack splits the keyboard across two synths', () => {
  const t0 = trackOf({ lane: 0, instrument: {} });
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Split' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
  L.setInstrument(w, room.id, 0, 'instrumentRack');
  let r = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
  L.addRackChain(w, room.id, 0, r.id);
  r = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
  L.insertDevice(w, room.id, 0, 'synth', { into: { rack: r.id, chain: 1 } });
  L.setRackChain(w, room.id, 0, r.id, 0, { key: { lo: 0, hi: 59 }, pan: -1 });
  L.setRackChain(w, room.id, 0, r.id, 1, { key: { lo: 60, hi: 127 }, pan: 1 });
  const t = L.tracksOf(w, room.id)[0];
  void t0;
  const play = (pitch) => {
    const job = newJob(t, [], () => null);
    job.midi = [{ track: 0, start: 0, len: 48000, notes: [[0, 20000, pitch, 1]] }];
    return render(wasm, job);
  };
  const low = play(48), high = play(72);
  assert.ok(peak(low.left) > 0.01 && peak(low.right) < 1e-6, 'C2 plays the left chain only');
  assert.ok(peak(high.right) > 0.01 && peak(high.left) < 1e-6, 'C4 plays the right chain only');
});

test('a VST3 instrument plays an Instrument Rack chain in place of its built-in one, saved with the chain', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Plug chain' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 2, instrument: {} }] });
  const tr = () => L.tracksOf(w, room.id).find((x) => x?.lane === 2);
  L.setInstrument(w, room.id, 2, 'instrumentRack');
  let r = L.topInstrument(tr().devices);
  L.addRackChain(w, room.id, 2, r.id);
  r = L.topInstrument(tr().devices);
  L.insertDevice(w, room.id, 2, 'synth', { into: { rack: r.id, chain: 1 } });
  const plug = { path: 'C:\\VST3\\Organ.vst3', cid: 'ab'.repeat(16), name: 'Organ' };
  assert.ok(L.setChainPlugin(w, room.id, 2, r.id, 1, plug));
  let t = tr();
  r = L.topInstrument(t.devices);
  assert.equal(r.chains[1].plugin.name, 'Organ');
  assert.equal(r.chains[1].plugin.slot, -1);
  assert.ok(!L.chainInstrument(r.chains[1]), 'its built-in instrument goes');
  assert.deepEqual(L.chainPlugins(t).map((c) => [c.lane, c.slot, c.chain]), [[L.chainLane(2, 1), -1, 1]]);
  assert.deepEqual(L.instrumentTargets(t).find((x) => x.lane === L.chainLane(2, 1)), { lane: L.chainLane(2, 1), off: true });
  // Its settings are kept, and it survives a save and load.
  L.setChainPluginState(w, room.id, 2, r.id, 1, 'AAEC');
  const w2 = M.emptyWorld();
  const room2 = M.makeRoom(w2, { title: 'Again' }, 1000);
  M.updateRoom(w2, room2.id, { tracks: JSON.parse(JSON.stringify(w.rooms.find((x) => x.id === room.id).tracks)) });
  const again = L.tracksOf(w2, room2.id).find((x) => x?.lane === 2);
  assert.equal(L.topInstrument(again.devices).chains[1].plugin.state, 'AAEC');
  // A MIDI Effect Rack's chains take none; taking it out leaves the chain empty.
  assert.equal(L.setChainPlugin(w, room.id, 2, r.id, 5, plug), null);
  L.setChainPlugin(w, room.id, 2, r.id, 1, null);
  t = tr();
  assert.deepEqual(L.chainPlugins(t), []);
  assert.equal(L.topInstrument(t.devices).chains[1].plugin, undefined);
});

test('Round Robin plays three chains in turn in the browser engine', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Round Robin' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
  L.setInstrument(w, room.id, 0, 'instrumentRack');
  let r = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
  for (const c of [1, 2]) {
    L.addRackChain(w, room.id, 0, r.id);
    r = L.topInstrument(L.tracksOf(w, room.id)[0].devices);
    L.insertDevice(w, room.id, 0, 'synth', { into: { rack: r.id, chain: c } });
  }
  [-1, 1, 0].forEach((pan, c) => L.setRackChain(w, room.id, 0, r.id, c, { pan }));
  L.setDevice(w, room.id, 0, r.id, { roundRobin: true });
  const t = L.tracksOf(w, room.id)[0];
  const job = newJob(t, [], () => null);
  job.end = 48000;
  job.midi = [{ track: 0, start: 0, len: 48000, notes: [0, 1, 2, 3].map((k) => [k * 12000, 4000, 60, 1]) }];
  const out = render(wasm, job);
  const side = (k) => {
    const a = k * 12000 + 500, b = a + 3000;
    const l = peak(out.left.slice(a, b)), rr = peak(out.right.slice(a, b));
    return l > 0.01 && rr > 0.01 ? 'both' : l > 0.01 ? 'left' : rr > 0.01 ? 'right' : 'none';
  };
  assert.deepEqual([0, 1, 2, 3].map(side), ['left', 'right', 'both', 'left'], 'chains 1, 2, 3, 1');
});
