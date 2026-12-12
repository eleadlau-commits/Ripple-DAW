// Song-unique device keys (core/lite.js uidsFix): a device's id is unique within its track only,
// so what tells devices apart across the song (CV and MIDI Monitor board slots, External devices'
// meters and pings) keys by `uid`. An old song without uids loads with unique ones; a copy gets
// its own; a saved one is kept.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as M from '../model.js';
import * as L from '../lite.js';
import { boardSlot, claimSlot, reserveSlot, slotKey } from '../devices/cv-card.js';
import { keyOf, keyFloats } from '../devices/external-fx.js';

const uids = (devices) => L.flatDevices(devices).map((d) => d.uid);
// A song saved before uids: two instrument tracks, each with a MIDI Monitor and an External
// Audio Effect of the same ids, and a return and the master with devices.
function oldSong() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Old' }, 1000);
  const devices = [
    { id: 'midiMonitor', kind: 'midiMonitor', on: true },
    { id: 'synth', kind: 'synth', on: true },
    { id: 'externalFx', kind: 'externalFx', on: true, audioTo: '3/4', audioFrom: '3/4' },
  ];
  M.updateRoom(w, room.id, {
    tracks: [{ lane: 0, instrument: {}, devices }, { lane: 1, instrument: {}, devices: structuredClone(devices) }],
    returns: [{ devices: [{ id: 'externalFx', kind: 'externalFx', on: true }] }, { devices: [{ id: 'externalFx', kind: 'externalFx', on: true }] }],
    master: { devices: [{ id: 'externalFx', kind: 'externalFx', on: true }] },
  });
  return { w, roomId: room.id };
}

test('an old song without uids loads with unique keys, the same each time', () => {
  const { w, roomId } = oldSong();
  const [a, b] = L.tracksOf(w, roomId);
  assert.deepEqual(uids(a.devices), ['t0.midiMonitor', 't0.synth', 't0.externalFx']);
  assert.deepEqual(uids(b.devices), ['t1.midiMonitor', 't1.synth', 't1.externalFx']);
  assert.deepEqual(uids(L.tracksOf(w, roomId)[1].devices), uids(b.devices), 'the same keys again');
  const rets = L.returnsOf(M.roomOf(w, roomId));
  assert.deepEqual(rets.map((r) => uids(r.devices)), [['r0.externalFx'], ['r1.externalFx']]);
  assert.deepEqual(uids(L.masterOf(M.roomOf(w, roomId)).devices), ['m.externalFx']);
  // The devices' ids are as they were.
  assert.deepEqual(L.flatDevices(b.devices).map((d) => d.id), ['midiMonitor', 'synth', 'externalFx']);
});

test('two tracks\' MIDI Monitors read their own board slots, and External effects their own keys', () => {
  const { w, roomId } = oldSong();
  const [a, b] = L.tracksOf(w, roomId);
  const mon = (t) => t.devices.find((d) => d.kind === 'midiMonitor');
  const ext = (t) => t.devices.find((d) => d.kind === 'externalFx');
  const sa = L.deviceFloats(mon(a)).at(-1), sb = L.deviceFloats(mon(b)).at(-1);
  assert.ok(sa > 0 && sb > 0 && sa !== sb, `slots ${sa} and ${sb}`);
  assert.equal(boardSlot(mon(a)), sa, 'the card reads the slot the engine writes');
  const ka = L.deviceFloats(ext(a)).slice(-2), kb = L.deviceFloats(ext(b)).slice(-2);
  assert.notDeepEqual(ka, kb);
  assert.deepEqual(ka, keyFloats(keyOf('t0.externalFx')));
});

test('a uid is kept once its track is saved, and survives a move in the chain', () => {
  const { w, roomId } = oldSong();
  const t = L.tracksOf(w, roomId)[1];
  L.setDevice(w, roomId, 1, 'externalFx', { latency: 480 });
  const saved = M.roomOf(w, roomId).tracks.find((x) => x.lane === 1);
  assert.deepEqual(saved.devices.map((d) => d.uid), uids(t.devices), 'saved with the track');
  L.placeDevice(w, roomId, 1, 'externalFx', 1);
  const after = L.tracksOf(w, roomId)[1];
  assert.equal(after.devices.find((d) => d.id === 'externalFx').uid, 't1.externalFx');
});

test('a copy and a new device get uids of their own; a taken uid is given up by the later one', () => {
  const { w, roomId } = oldSong();
  L.setDevice(w, roomId, 0, 'externalFx', { latency: 100 }); // its uids saved
  const dup = L.duplicateDevice(w, roomId, 0, 'externalFx');
  const t = L.tracksOf(w, roomId)[0];
  const copy = L.findDevice(t.devices, dup.id);
  assert.equal(copy.latency, 100);
  assert.ok(copy.uid && copy.uid !== 't0.externalFx', copy.uid);
  // A device made from another's settings (a preset with a uid in it) isn't that device.
  const made = L.insertDevice(w, roomId, 1, 'midiMonitor', { settings: { on: true, uid: 't0.midiMonitor' } });
  const m = L.findDevice(L.tracksOf(w, roomId)[1].devices, made.id);
  assert.notEqual(m.uid, 't0.midiMonitor');
  // A saved track copied whole (its uids with it): the first keeps them, the copy is given new.
  const room = M.roomOf(w, roomId);
  const t0 = room.tracks.find((x) => x.lane === 0);
  M.updateRoom(w, roomId, { tracks: [...room.tracks.filter((x) => x.lane !== 3), { ...structuredClone(t0), lane: 3 }] });
  const all = L.tracksOf(w, roomId).flatMap((x) => uids(x.devices));
  assert.equal(new Set(all).size, all.length, 'every uid once');
  assert.deepEqual(uids(L.tracksOf(w, roomId)[0].devices), uids(t.devices), 'the first keeps its own');
});

test('racks: what they hold has uids too, and a copied rack\'s are new', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Racks' }, 1000);
  M.updateRoom(w, room.id, { tracks: [{ lane: 0 }] });
  L.insertDevice(w, room.id, 0, 'rack');
  const r = L.tracksOf(w, room.id)[0].devices.find((d) => d.kind === 'rack');
  L.insertDevice(w, room.id, 0, 'externalFx', { into: { rack: r.id, chain: 0 } });
  L.duplicateDevice(w, room.id, 0, r.id);
  const all = uids(L.tracksOf(w, room.id)[0].devices);
  assert.ok(all.length >= 4 && all.every(L.isUid), all.join(' '));
  assert.equal(new Set(all).size, all.length, 'every uid once');
});

test('board slots: by uid; a saved slot is held; a second claim of one slot is refused', () => {
  assert.equal(slotKey({ id: 'midiMonitor', uid: 't4.midiMonitor' }), 't4.midiMonitor');
  assert.equal(slotKey({ id: 'midiMonitor' }), 'midiMonitor');
  const a = boardSlot({ id: 'midiMonitor', uid: 'u-a' }), b = boardSlot({ id: 'midiMonitor', uid: 'u-b' });
  assert.notEqual(a, b);
  // CV Instrument's saved slot: held from its first sync, so no reading is handed it.
  const saved = boardSlot('cv-saved-probe', true);
  claimSlot('cv-saved-probe', 0);
  reserveSlot(saved + 1);
  const later = [];
  for (let i = 0; i < 8; i++) later.push(boardSlot(`probe-${i}`));
  assert.ok(!later.includes(saved + 1), 'a reserved slot is not given out');
  assert.equal(claimSlot('cv-first', saved + 1), true, 'its card claims the reserved slot');
  assert.equal(claimSlot('cv-copy', saved + 1), false, 'a copy with the same slot is refused');
  assert.equal(boardSlot('cv-first'), saved + 1, 'and the first keeps it');
  assert.notEqual(boardSlot('cv-copy', true), saved + 1, 'the copy takes one of its own');
});
