// node --test app/web/lite/external.test.mjs (build the wasm first: scripts/build-web.sh)
// The External Audio Effect and External Instrument (core/devices/external-fx.js,
// external-instrument.js): their settings, the interface's channel choices, the keys the
// desktop app's meters are found by (the engine's ripple_engine::external::key_of), their
// engine numbers (as many as the engine reads), the ping's report, and in the browser engine:
// the effect passes the sound through at its level (late by its latency), the instrument is
// silent.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { render } from './render.js';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import {
  channelOf, channelChoices, channelFloats, channelName, keyOf, keyFloats, externalFxOf, externalFxFloats,
  pingReport, latencyShow, meterOf, MAX_LATENCY,
} from '../../../core/devices/external-fx.js';
import { externalInstrumentOf, externalInstrumentFloats, EXTERNAL_INSTRUMENT_LAYOUT } from '../../../core/devices/external-instrument.js';

const wasm = readFileSync(new URL('../ripple_wasm.wasm', import.meta.url));

test('channel choices: pairs then each one, held to what they can be', () => {
  assert.deepEqual(channelChoices(4), ['1/2', '3/4', '1', '2', '3', '4']);
  assert.deepEqual(channelChoices(3), ['1/2', '1', '2', '3']);
  assert.deepEqual(channelOf('3/4'), { ch: 2, stereo: true });
  assert.deepEqual(channelOf('5'), { ch: 4, stereo: false });
  for (const bad of ['2/3', '3/5', '0', '33', 'x', 3, null]) assert.equal(channelOf(bad), null, String(bad));
  assert.deepEqual(channelFloats('3/4'), [2, 1]);
  assert.deepEqual(channelFloats(null), [-1, 1]);
  assert.equal(channelName('3'), '3 (mono)');
});

test('keys are the engine\'s (FNV-1a of the UTF-8 bytes), as two 16-bit numbers', () => {
  // The same three ripple_engine::external::tests::keys_round_trip_through_floats checks.
  assert.equal(keyOf('Moog'), 1633964939);
  assert.equal(keyOf('externalFx-1'), 2274726398);
  assert.equal(keyOf('Prophet Rev2 – MIDI'), 1308929598);
  const [hi, lo] = keyFloats(keyOf('Moog'));
  assert.equal(hi * 65536 + lo, 1633964939);
});

test('settings hold their ranges, and the numbers are as many as the engine reads', () => {
  const s = externalFxOf({ audioTo: '3/4', audioFrom: '7', gainOut: 99, gainIn: -99, mix: 3, latency: 1e9, latencyUnit: 'x' });
  assert.equal(s.gainOut, 24);
  assert.equal(s.gainIn, -70);
  assert.equal(s.mix, 1);
  assert.equal(s.latency, MAX_LATENCY);
  assert.equal(s.latencyUnit, 'ms');
  const v = externalFxFloats(s, 'externalFx-1');
  assert.equal(v.length, 12); // ExternalFxSettings: FLOATS
  assert.deepEqual(v.slice(0, 5), [1, 2, 1, 6, 0]);
  assert.deepEqual(v.slice(10), keyFloats(keyOf('externalFx-1')));
  // The kind's numbers from a saved device are the same.
  const d = { id: 'externalFx-1', kind: 'externalFx', ...L.DEVICE_KINDS.externalFx.settings({ audioTo: '3/4', audioFrom: '7', latency: 500 }) };
  assert.deepEqual(L.deviceFloats(d), externalFxFloats(externalFxOf(d), d.id));
  const i = externalInstrumentOf({ midiTo: 'Moog', channel: 40, audioFrom: '1/2', gain: -6, latency: 321 });
  assert.equal(i.channel, 16);
  const f = externalInstrumentFloats(i, 'externalInstrument-2');
  assert.equal(f.length, 9); // ExternalInstrumentSettings: FLOATS
  assert.equal(f.length, EXTERNAL_INSTRUMENT_LAYOUT.length);
  assert.deepEqual(f.slice(0, 7), [...keyFloats(keyOf('Moog')), 15, 0, 1, -6, 321]);
  assert.deepEqual(externalInstrumentFloats(externalInstrumentOf({})).slice(0, 2), [0, 0], 'no port');
});

test('a ping\'s report, and the meter found in the desktop status', () => {
  assert.equal(pingReport(-1).ok, false);
  const r = pingReport(854);
  assert.ok(r.ok && r.frames === 854 && /17\.79 ms/.test(r.text), r.text);
  assert.equal(latencyShow(480, 'samples'), '480 smp');
  assert.equal(latencyShow(480, 'ms'), '10.00 ms');
  const status = { external: { meters: [{ key: 5, out: 0.5, in: 0.25, ping: 3, result: 854 }] } };
  assert.equal(meterOf(status, 5).result, 854);
  assert.equal(meterOf(status, 6), null);
  assert.equal(meterOf(null, 5), null);
});

const peak = (o, from = 0) => { let m = 0; for (const a of [o.left, o.right]) for (let i = from; i < a.length; i++) m = Math.max(m, Math.abs(a[i])); return m; };
const first = (o) => o.left.findIndex((x) => Math.abs(x) > 0.05);

// A track playing the synth, with `fx` (devices after the instrument), rendered in the browser
// engine; and the instrument kind `kind` instead when given.
function play(fx, kind = 'synth') {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'External' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0, instrument: {} }] });
  L.setInstrument(w, room.id, 0, kind);
  for (const f of fx) L.insertDevice(w, room.id, 0, f.kind);
  let t = L.tracksOf(w, room.id)[0];
  for (const f of fx) {
    const d = t.devices.find((x) => x.kind === f.kind);
    L.setDevice(w, room.id, 0, d.id, { ...d, ...f });
  }
  t = L.tracksOf(w, room.id)[0];
  const job = {
    tracks: [{ lane: 0, gain: 1, pan: 0, mute: false, solo: false, devicesMsg: L.devicesMessage(t.devices, new L.DeviceSlots()) }],
    clips: [], midi: [{ track: 0, start: 0, len: 48000, notes: [[0, 24000, 60, 100 / 127]] }],
    master: 1, start: 0, end: 48000, samples: [], instruments: [], pads: [], samplers: [],
  };
  for (const x of L.instrumentTargets(t)) if (!x.off) job.instruments.push({ track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings });
  return render(wasm, job);
}

test('in the browser the effect passes the sound through at its level, its latency compensated', () => {
  const dry = play([]);
  const through = play([{ kind: 'externalFx', audioTo: '3/4', audioFrom: '3/4' }]);
  const pd = peak(dry), pt = peak(through);
  assert.ok(pd > 0.05, `the synth plays (${pd})`);
  assert.ok(Math.abs(20 * Math.log10(pt / pd)) < 0.1, `within 0.1 dB of dry (${pd} → ${pt})`);
  assert.equal(first(through), first(dry), 'on time at latency 0');
  // With a latency it is held back that much, and delay compensation (the render's) puts it
  // back on time.
  const late = play([{ kind: 'externalFx', audioTo: '3/4', audioFrom: '3/4', latency: 480 }]);
  assert.equal(first(late), first(dry), 'compensated');
  assert.ok(Math.abs(20 * Math.log10(peak(late) / pd)) < 0.1);
});

test('in the browser the External Instrument is silent', () => {
  const o = play([], 'externalInstrument');
  assert.equal(peak(o), 0);
});

test('two External Audio Effects on two tracks keep their own keys, meters and latencies', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Two' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0 }, { lane: 1 }] });
  for (const lane of [0, 1]) L.insertDevice(w, room.id, lane, 'externalFx', { settings: { audioTo: '3/4', audioFrom: '3/4' } });
  const fx = (lane) => L.tracksOf(w, room.id)[lane].devices.find((d) => d.kind === 'externalFx');
  assert.equal(fx(0).id, fx(1).id, 'the same id on each track');
  assert.notEqual(fx(0).uid, fx(1).uid, 'song-unique uids');
  // The ping's answer for the second is saved on the second only.
  L.setDevice(w, room.id, 1, fx(1).id, { latency: 854 });
  const [a, b] = [L.deviceFloats(fx(0)), L.deviceFloats(fx(1))];
  const key = (v) => v[10] * 65536 + v[11];
  assert.notEqual(key(a), key(b), 'the engine finds each one\'s own meter');
  assert.equal(key(a), keyOf(fx(0).uid));
  assert.deepEqual([a[9], b[9]], [0, 854], 'each keeps its own latency');
  const status = { external: { meters: [{ key: key(a), out: 0.1, in: 0.1, ping: 0, result: 0 }, { key: key(b), out: 0.5, in: 0.25, ping: 1, result: 854 }] } };
  assert.equal(meterOf(status, key(a)).out, 0.1);
  assert.equal(meterOf(status, key(b)).result, 854);
});
