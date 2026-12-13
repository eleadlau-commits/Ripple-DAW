// W1: a VST3 plug-in's sidechain input (its entry in devices[] keeps the tracks it hears, as a
// compressor's sidechain) and a multi-output instrument's extra outputs (a track's Audio From
// keeps the one it plays, `input.out`): read and written by lite.js, sent to the engine, and
// kept by ripple-song (app/web/ripple_song.wasm, when built).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { pack } from '../bundle.js';
import { loadSong } from '../song-wasm.js';

const TRACKS = [
  {
    lane: 0, name: 'Drums', instrument: {}, instrumentKind: 'synth',
    plugins: [{ slot: -1, path: 'C:/x/Kit.vst3', name: 'Kit', instrument: true }],
  },
  {
    lane: 1, name: 'Bass',
    plugins: [{ slot: 0, path: 'C:/x/Duck.vst3', name: 'Duck' }],
    devices: [{ id: 'plug0', kind: 'plugin', on: true, slot: 0, sidechain: { from: [0], pre: true } }, { id: 'eq', kind: 'eq', on: true }],
  },
  { lane: 2, name: 'Kick out', input: { from: 0, tap: 'mixer', out: 1 } },
  // An output only from a track: a return or the master has none.
  { lane: 3, name: 'Return in', input: { from: 'master', out: 1 } },
];

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Buses' }, 1000);
  M.updateRoom(w, room.id, { tracks: TRACKS });
  return { w, roomId: room.id };
}

test('a track keeps the plug-in output its Audio From plays, and sends it with its route', () => {
  const { w, roomId } = song();
  const t = L.tracksOf(w, roomId);
  assert.deepEqual(t[2].input, { from: 0, tap: 'mixer', out: 1 });
  assert.deepEqual(t[3].input, { from: 'master', tap: 'mixer' }, 'no output but from a track');
  assert.equal(L.routeOf(t[2]).out, 1);
  assert.equal(L.routeOf(t[0]).out, -1);
  assert.deepEqual(L.inputOf({ from: 0, out: L.PLUGIN_OUTS }), { from: 0, tap: 'mixer' }, 'past the outputs heard');
  // Picking another Audio From drops it (the mixer sends out: null with the new source).
  L.setTrack(w, roomId, 2, { input: { from: 1, out: null } });
  assert.deepEqual(L.tracksOf(w, roomId)[2].input, { from: 1, tap: 'mixer' });
  L.setTrack(w, roomId, 2, { input: { from: 0, out: 0 } });
  assert.equal(L.tracksOf(w, roomId)[2].input.out, 0);
  assert.equal(L.plugOutName('Kit', [{ label: '3-4' }, { label: '5' }], 1), 'Kit 5');
  assert.equal(L.plugOutName('Kit', [], 2), 'Kit 7-8', 'numbered while the plug-in hasn\'t said');
});

test('a plug-in keyed by another track takes one of its track\'s sidechains', () => {
  const { w, roomId } = song();
  const t = L.tracksOf(w, roomId)[1];
  const plug = t.devices.find((d) => d.kind === 'plugin');
  assert.deepEqual(plug.sidechain, { from: [0], pre: true });
  assert.deepEqual(L.sidechainsOf(t.devices).map((d) => d.id), ['plug0']);
  const r = L.routeOf(t);
  assert.deepEqual(r.keys[0], [0, -1, -1]);
  assert.equal(r.keyTaps[0], 1, 'before the fader');
  const m = L.devicesMessage(t.devices, new L.DeviceSlots());
  assert.deepEqual(m.plugKeys, [0, -1, -1, -1]);
  // Unkeyed: still sent (so the engine lets go of the key); no plug-ins: not sent.
  L.setDevice(w, roomId, 1, 'plug0', { sidechain: { from: [], pre: false } });
  const t2 = L.tracksOf(w, roomId)[1];
  assert.deepEqual(L.devicesMessage(t2.devices, new L.DeviceSlots()).plugKeys, [-1, -1, -1, -1]);
  assert.equal(L.devicesMessage(L.tracksOf(w, roomId)[2].devices, new L.DeviceSlots()).plugKeys, undefined);
  // A key from itself or a track that isn't there is let go of.
  L.setDevice(w, roomId, 1, 'plug0', { sidechain: { from: [1, 40], pre: false } });
  assert.deepEqual(L.tracksOf(w, roomId)[1].devices.find((d) => d.id === 'plug0').sidechain.from, []);
});

const WASM = new URL('../../app/web/ripple_song.wasm', import.meta.url);
const check = existsSync(WASM) ? test : (name) => test(`${name} (skipped: run scripts/build-web.sh)`, () => {});

check('ripple-song keeps both fields through an edit and a save', async () => {
  const lib = await loadSong(readFileSync(WASM));
  const { w, roomId } = song();
  const text = pack({ room: M.roomOf(w, roomId), items: [], links: [], comments: [] }, {});
  const s = lib.open(text, 2000);
  s.apply({ cmd: 'updateRoom', changes: { ruler: { angle: 10 } } });
  const out = JSON.parse(s.save(3000));
  s.close();
  const tracks = out.room.tracks;
  assert.deepEqual(tracks[2].input, { from: 0, tap: 'mixer', out: 1 });
  assert.deepEqual(tracks[1].devices[0].sidechain, { from: [0], pre: true });
});
