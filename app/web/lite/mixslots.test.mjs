// node --test app/web/lite/mixslots.test.mjs
// The mixer's device slots: which rows move, where a drag lands, and that a move is one undo
// step. Return envelope clips: a return's slots hold them and nothing else.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../../../core/lite.js';
import { Song } from './song.js';
import { setUp } from './songsetup.mjs';
import { slotEntries, slotMove, slotTarget } from './mixslots.js';

const engine = () => new Proxy({ native: false }, { get: (t, k) => (k in t ? t[k] : () => undefined) });

test('slot rows: the instrument and MIDI effects stay put, effects move among themselves', () => {
  const t = { devices: [{ id: 'arp', kind: 'midiArp' }, { id: 'analog', kind: 'analog' }, { id: 'eq', kind: 'eq' }, { id: 'comp', kind: 'comp', on: false }, { id: 'plugin-1', kind: 'plugin', slot: 0 }], plugins: [{ slot: 0, name: 'Shimmer' }] };
  const e = slotEntries(t);
  assert.deepEqual(e.map((x) => x.fixed), [true, true, false, false, false]);
  assert.equal(e[3].on, false);
  assert.equal(e[4].name, 'Shimmer');
  assert.equal(e[4].plugin, 0);
  assert.equal(slotMove(e, 'eq', 5), 4, 'to the end');
  assert.equal(slotMove(e, 'plugin-1', 2), 2, 'to the first effect place');
  assert.equal(slotMove(e, 'plugin-1', 0), 2, 'never before the instrument');
  assert.equal(slotMove(e, 'analog', 4), null, 'the instrument does not move');
  assert.equal(slotMove(e, 'eq', 2), null, 'where it is');
  assert.equal(slotMove(e, 'eq', 3), null, 'just after itself');
});

test('a slot opens Contextual Browsing on its device by name, the instrument as the instrument, an empty chain at 0', () => {
  const t = { devices: [{ id: 'analog', kind: 'analog' }, { id: 'eq', kind: 'eq' }] };
  const [inst, eq] = slotEntries(t);
  assert.deepEqual(slotTarget(t, 2, eq), { lane: 2, id: 'eq', kind: 'eq', inst: false, name: eq.name });
  assert.ok(eq.name && eq.name !== 'undefined');
  assert.deepEqual(slotTarget(t, 2, inst), { lane: 2, id: null, kind: 'analog', inst: true, name: inst.name });
  assert.deepEqual(slotTarget({ devices: [] }, 3, null), { lane: 3, id: null, index: 0, side: 'audio', name: 'Empty slot' });
});

test('a mixer slot drag reorders the chain in one undo step', async () => {
  const song = new Song(engine());
  song.newSong('Slots');
  setUp(song, (w, r) => L.insertDevice(w, r, 0, 'saturator'));
  const order = () => song.tracks()[0].devices.map((d) => d.id);
  const before = order();
  assert.ok(before.length >= 2);
  const e = slotEntries(song.tracks()[0]);
  const last = e.at(-1).id;
  const first = e.findIndex((x) => !x.fixed);
  const index = slotMove(e, last, first);
  assert.equal(index, first);
  await song.command('Move device', { cmd: 'placeDevice', lane: 0, id: last, index: index });
  const moved = [...before.slice(0, first), last, ...before.slice(first, -1)];
  assert.deepEqual(order(), moved);
  assert.equal(song.undos.at(-1).label, 'Move device');
  await song.undo();
  assert.deepEqual(order(), before);
  await song.redo();
  assert.deepEqual(order(), moved);
});

test('a return holds envelope clips only; they are saved, follow the return, and play its devices', async () => {
  const song = new Song(engine());
  song.newSong('Returns');
  const { world: w, roomId: r } = song;
  const setSlot = (lane, sc, slot) => song.command('Slot', { cmd: 'setSlot', lane, scene: sc, slot });
  const scene = L.sessionOf(song.room).scenes[0].id;
  const ret = L.RETURN_LANE;
  const reverb = L.returnsOf(song.room)[0].devices.find((d) => d.kind === 'reverb');
  assert.ok(reverb, 'return A has its reverb');
  const key = L.devKey(reverb.id, 'mix');
  assert.equal(await setSlot(ret, scene, { kind: 'midi', notes: [], loop: 4 }), null, 'no notes on a return');
  assert.equal(await setSlot(0, scene, { kind: 'env', loop: 4, envelopes: { [key]: [[0, 0]] } }), null, 'no envelope clip on a track');
  const made = await setSlot(ret + 1, scene, { kind: 'env', name: 'Dry B', loop: 4, envelopes: { [key]: [[0, 0], [4, 1]] } });
  assert.equal(made.kind, 'env');
  assert.equal((await setSlot(ret, scene, { kind: 'env', name: 'Dry', loop: 4, envelopes: { [key]: [[0, 0], [2, 1]] } })).name, 'Dry');
  assert.ok(L.fitsTrack(L.returnsOf(song.room)[0], made));
  assert.ok(!L.fitsTrack(song.tracks()[0], made));
  assert.equal(L.trackCount(w, r), L.tracksOf(w, r).length, 'return lanes add no tracks');
  // Saved and read back.
  const again = L.sessionOf(JSON.parse(JSON.stringify(song.room)));
  assert.deepEqual(again.slots[ret][scene].envelopes[key], [[0, 0], [2, 1]]);
  // The clip as the engine takes it: its loop, and its envelope on the reverb's dry/wet.
  const eng = { position: () => 0, unitParam: (lane, id, field) => (lane === ret && id === reverb.id && field === 'mix' ? 777 : null) };
  song.engine = new Proxy(eng, { get: (t, k) => (k in t ? t[k] : () => undefined) });
  const clip = await song.sessionClip(L.sessionSlot(song.room, ret, scene), { lane: ret });
  assert.equal(clip.audio, undefined);
  assert.equal(clip.midi, undefined);
  assert.equal(clip.len, Math.round(4 * (60 / song.tempo().bpm) * 48000));
  assert.equal(clip.env.params[0][0], 777);
  // Removing return A takes its clip; B's moves up to A's lane.
  await song.removeReturn(0);
  assert.equal(L.sessionSlot(song.room, ret, scene).name, 'Dry B');
  assert.equal(L.sessionSlot(song.room, ret + 1, scene), null);
});
