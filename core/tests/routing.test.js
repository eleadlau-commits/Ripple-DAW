import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Routes' }, 1000);
  for (let lane = 0; lane < 4; lane++) M.makeItem(w, room.id, { kind: 'memo', media: `m${lane}`, seconds: 4, at: 0, lane });
  return { w, room };
}

test('Audio From, MIDI From and To and the crossfader side are kept, and default to nothing', () => {
  const { w, room } = song();
  const t0 = L.tracksOf(w, room.id)[1];
  assert.deepEqual(t0.input, { from: null, tap: 'mixer' });
  assert.equal(t0.midiFrom, null);
  assert.equal(t0.xfade, null);
  L.setTrack(w, room.id, 1, { input: { from: 0, tap: 'pre' }, midiFrom: 2, xfade: 'B' });
  L.setTrack(w, room.id, 3, { input: { from: 'master' }, midiTo: 2 });
  const t = L.tracksOf(w, room.id);
  assert.deepEqual(t[1].input, { from: 0, tap: 'pre' });
  assert.deepEqual([t[1].midiFrom, t[1].xfade, t[3].midiTo], [2, 'B', 2]);
  assert.deepEqual(L.audioFromLane(t[3].input), [L.MASTER_TRACK, 2]);
  assert.deepEqual(L.audioFromLane(t[1].input), [0, 0]);
  const r = L.routeOf(t[1]);
  assert.deepEqual([r.from, r.tap, r.midiFrom, r.midiTo, r.side], [0, 0, 2, -1, 2]);
  // A return as a source is kept; the crossfader lives on the master.
  L.setTrack(w, room.id, 2, { input: { from: L.RETURN_LANE + 1, tap: 'post' } });
  assert.equal(L.tracksOf(w, room.id)[2].input.from, L.RETURN_LANE + 1);
  L.setMaster(w, room.id, { crossfader: 2 });
  assert.equal(L.masterOf(M.roomOf(w, room.id)).crossfader, 1);
});

test('routes that would loop are refused, and a return never loops', () => {
  const { w, room } = song();
  L.setTrack(w, room.id, 1, { input: { from: 0 } });
  const t = L.tracksOf(w, room.id);
  assert.equal(L.canRoute(t, 0, { input: { from: 1 } }), false);
  assert.equal(L.canRoute(t, 0, { midiFrom: 1 }), false);
  assert.equal(L.canRoute(t, 0, { midiFrom: 2 }), true);
  L.setTrack(w, room.id, 0, { midiTo: 2 });
  assert.equal(L.canRoute(L.tracksOf(w, room.id), 2, { midiTo: 0 }), false);
  assert.equal(L.canRoute(L.tracksOf(w, room.id), 0, { input: { from: L.RETURN_LANE } }), true);
  assert.equal(L.canRoute(L.tracksOf(w, room.id), 0, { sidechain: { compAlso: [1] } }), false);
});

test('several sidechain sources: the first and up to two more', () => {
  const { w, room } = song();
  L.setTrack(w, room.id, 3, { sidechain: { comp: 0, compAlso: [1, 2, 0] } });
  const t = L.tracksOf(w, room.id)[3];
  assert.deepEqual(L.keysOf(t, 'comp'), [0, 1, 2]);
  // The track-level field lands on the first compressor, the engine's first sidechain.
  assert.deepEqual(L.findDevice(t.devices, 'comp').sidechain, { from: [0, 1, 2], pre: false });
  const r = L.routeOf(t);
  assert.deepEqual(r.keys, [[0, 1, 2], [-1, -1, -1], [-1, -1, -1], [-1, -1, -1]]);
  assert.deepEqual(r.keyTaps, [2, 2, 2, 2]);
  const m = L.devicesMessage(t.devices, new L.DeviceSlots());
  const comp = m.units.find((u) => u.code === 2);
  assert.equal(comp.floats.length, 8);
  assert.equal(comp.floats[7], 1, 'it hears sidechain 1');
});

test('every compressor and gate has sidechain sources of its own', () => {
  const { w, room } = song();
  const c2 = L.insertDevice(w, room.id, 3, 'comp').id;
  const g = L.insertDevice(w, room.id, 3, 'gate').id;
  let t = L.tracksOf(w, room.id)[3];
  assert.deepEqual(L.findDevice(t.devices, c2).sidechain, { from: [], pre: false }, 'a new one hears itself');
  L.setDevice(w, room.id, 3, c2, { sidechain: { from: [1, 2], pre: true } });
  L.setDevice(w, room.id, 3, g, { sidechain: { from: [0] } });
  t = L.tracksOf(w, room.id)[3];
  // The first compressor still hears itself; the second and the gate their tracks.
  assert.deepEqual(L.keysOf(t, 'comp'), []);
  assert.deepEqual(L.keysOf(t, 'gate'), [0], 'the first gate is what older readers see');
  const r = L.routeOf(t);
  assert.deepEqual(r.keys.slice(0, 3), [[1, 2, -1], [0, -1, -1], [-1, -1, -1]]);
  assert.deepEqual(r.keyTaps.slice(0, 2), [1, 2]);
  const m = L.devicesMessage(t.devices, new L.DeviceSlots());
  assert.deepEqual(m.units.filter((u) => u.code === 2 || u.code === 4).map((u) => u.floats[7]), [0, 1, 2]);
  // A device's sidechain that would loop can't be: 1 can't hear 3 once 3 hears 1.
  const c = L.insertDevice(w, room.id, 1, 'comp').id;
  assert.equal(L.canRoute(L.tracksOf(w, room.id), 1, { devices: L.mapDevices(L.tracksOf(w, room.id)[1].devices, (d) => (d.id === c ? { ...d, sidechain: { from: [3], pre: false } } : d)) }), false);
  // Sources follow their tracks when lanes shift, and go when their track does.
  L.groupTracks(w, room.id, [0]);
  t = L.tracksOf(w, room.id)[4];
  assert.deepEqual(L.findDevice(t.devices, c2).sidechain.from, [2, 3]);
  assert.deepEqual(L.findDevice(t.devices, g).sidechain.from, [1]);
  L.ungroup(w, room.id, 0);
  t = L.tracksOf(w, room.id)[3];
  assert.deepEqual(L.findDevice(t.devices, g).sidechain.from, [0]);
  // Saved inside the device; the track-level field is still written from the first gate.
  const saved = M.roomOf(w, room.id).tracks.find((x) => x.lane === 3);
  assert.deepEqual(saved.devices.find((d) => d.id === c2).sidechain, { from: [1, 2], pre: true });
  assert.equal(saved.sidechain.gate, 0);
});

test('routes follow their tracks when a group is made above them', () => {
  const { w, room } = song();
  L.insertDevice(w, room.id, 3, 'gate');
  L.setTrack(w, room.id, 3, { input: { from: 2, tap: 'post' }, midiFrom: 1, sidechain: { gateAlso: [2] } });
  L.groupTracks(w, room.id, [1]);
  const t = L.tracksOf(w, room.id)[4];
  assert.deepEqual([t.input.from, t.midiFrom, L.keysOf(t, 'gate')[0]], [3, 2, 3]);
});

test('punch-in and punch-out ride on the loop brace', () => {
  const { w, room } = song();
  L.setLoop(w, room.id, { start: 2, end: 4 });
  assert.deepEqual(L.punchFrames(L.loopOf(M.roomOf(w, room.id)), 48000), [-1, -1]);
  L.setLoop(w, room.id, { punchIn: true });
  L.setLoop(w, room.id, { punchOut: true });
  const lp = L.loopOf(M.roomOf(w, room.id));
  assert.deepEqual([lp.punchIn, lp.punchOut, lp.on], [true, true, false]);
  assert.deepEqual(L.punchFrames(lp, 48000), [96000, 192000]);
});

test('punched MIDI keeps only the notes between the locators', () => {
  const notes = [{ t: 1, d: 0.5 }, { t: 2.5, d: 1 }, { t: 3.9, d: 1 }, { t: 4, d: 1 }];
  assert.deepEqual(L.punchNotes(notes, [2, 4]), [{ t: 2.5, d: 1 }, { t: 3.9, d: 0.10000000000000009 }]);
  assert.equal(L.punchNotes(notes, [-Infinity, Infinity]).length, 4);
});

test('the Monitor switch is kept per track, Auto by default, and only stored when set', () => {
  const { w, room } = song();
  assert.equal(L.tracksOf(w, room.id)[1].monitor, 'auto');
  L.setTrack(w, room.id, 1, { monitor: 'in' });
  L.setTrack(w, room.id, 2, { monitor: 'off' });
  L.setTrack(w, room.id, 3, { monitor: 'loud' });
  const t = L.tracksOf(w, room.id);
  assert.deepEqual([t[0].monitor, t[1].monitor, t[2].monitor, t[3].monitor], ['auto', 'in', 'off', 'auto']);
  const stored = (lane) => M.roomOf(w, room.id).tracks.find((x) => x.lane === lane);
  assert.equal(stored(1).monitor, 'in');
  assert.equal(stored(3)?.monitor, undefined, 'Auto is not written');
  L.setTrack(w, room.id, 1, { monitor: 'auto' });
  assert.equal(stored(1)?.monitor, undefined);
  assert.deepEqual(L.MONITOR_MODES, ['in', 'auto', 'off']);
});
