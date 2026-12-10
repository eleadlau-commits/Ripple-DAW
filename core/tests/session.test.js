import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Loops' }, 1000);
  L.setTempo(w, room.id, { bpm: 120 });
  const a = M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 10, at: 4, lane: 0, text: 'Drums' });
  L.setTrack(w, room.id, 1, { instrument: L.synthOf(null) });
  const midi = L.addMidiClip(w, room.id, { lane: 1, at: 0, len: 2, offset: 1, name: 'Keys', notes: [{ p: 60, t: 0.5, d: 1 }, { p: 62, t: 1, d: 8 }, { p: 64, t: 9, d: 1 }] });
  return { w, room, a, midi };
}

test('a song without a session has 8 empty scenes', () => {
  const { room } = song();
  const s = L.sessionOf(room);
  assert.equal(s.scenes.length, 8);
  assert.deepEqual(s.slots, {});
  assert.equal(room.session, undefined, 'nothing stored until something changes');
});

test('scenes are added, renamed, duplicated with their slots, and deleted', () => {
  const { w, room, a } = song();
  const first = L.sessionOf(room).scenes[0].id;
  L.clipToSlot(w, room.id, a.id, 0, first);
  const added = L.addScene(w, room.id, { index: 1, name: 'Chorus' });
  assert.equal(L.sessionOf(room).scenes[1].id, added.id);
  L.renameScene(w, room.id, added.id, '  Drop ');
  assert.equal(L.sessionOf(room).scenes[1].name, 'Drop');
  const copy = L.duplicateScene(w, room.id, first);
  const s = L.sessionOf(room);
  assert.equal(s.scenes[1].id, copy.id, 'just below');
  assert.equal(s.slots[0][copy.id].media, 'm1', 'its slots came with it');
  L.deleteScene(w, room.id, copy.id);
  assert.equal(L.sessionOf(room).slots[0][copy.id], undefined);
  assert.equal(L.sessionOf(room).scenes.length, 9);
  for (const sc of L.sessionOf(room).scenes.slice(1)) L.deleteScene(w, room.id, sc.id);
  assert.equal(L.deleteScene(w, room.id, first), null, 'the last scene stays');
});

test('an arrangement recording copied into a slot references its media with its trim, gain and loop in beats', () => {
  const { w, room, a } = song();
  L.trimClip(w, a.id, { start: 1, end: 5 });
  M.updateItem(w, a.id, { gain: 0.5, fade: { in: 0.1, out: 0.2 } });
  const sc = L.sessionOf(room).scenes[2].id;
  const x = L.clipToSlot(w, room.id, a.id, 0, sc);
  assert.deepEqual(x, { kind: 'audio', media: 'm1', name: 'Drums', offset: 1, len: 4, seconds: 10, gain: 0.5, fadeIn: 0.1, fadeOut: 0.2, warp: { on: false, bpm: 120 }, loop: 8 });
  assert.deepEqual(L.sessionSlot(room, 0, sc), x);
  assert.ok(L.sessionMedia(room).has('m1'), 'kept with the song');
  // A warped clip keeps its trim in the recording's own seconds and loops its bars.
  L.setWarp(w, a.id, { on: true, bpm: 60 });
  const y = L.slotFromClip(w, a.id);
  assert.equal(y.offset, 1);
  assert.equal(y.len, 4);
  assert.equal(y.loop, 4, '4 s played at 60 bpm is 2 s at 120: 4 beats');
  const t = L.slotTiming(y, L.tempoOf(room));
  assert.equal(t.len, 2);
  assert.equal(t.loop, 2);
});

test('a MIDI clip copied into a slot keeps the notes inside it, in beats from its start', () => {
  const { w, room, midi } = song();
  const sc = L.sessionOf(room).scenes[0].id;
  const x = L.clipToSlot(w, room.id, midi.id, 1, sc);
  // 2 s at 120 bpm is 4 beats, from beat 1 of the notes.
  assert.equal(x.loop, 4);
  // The note starting before the clip and the one after it are left out; the long one is cut.
  assert.deepEqual(x.notes, [{ p: 62, t: 0, d: 4, v: 100 }]);
  const t = L.slotTiming(x, L.tempoOf(room));
  assert.deepEqual(t.notes, [{ p: 62, t: 0, d: 2, v: 100 }]);
});

test('notes go only on instrument tracks, audio only on others, nothing on groups', () => {
  const { w, room, a, midi } = song();
  const sc = L.sessionOf(room).scenes[0].id;
  assert.equal(L.clipToSlot(w, room.id, midi.id, 0, sc), null);
  assert.equal(L.clipToSlot(w, room.id, a.id, 1, sc), null);
  assert.equal(L.clipToSlot(w, room.id, 'nope', 0, sc), null);
  assert.equal(L.setSlot(w, room.id, 0, 'no-scene', { kind: 'midi', notes: [] }), null);
});

test('slots are set, moved, copied and cleared', () => {
  const { w, room, a } = song();
  const [s1, s2] = L.sessionOf(room).scenes.map((x) => x.id);
  L.clipToSlot(w, room.id, a.id, 0, s1);
  assert.ok(L.copySlot(w, room.id, { lane: 0, scene: s1 }, { lane: 2, scene: s2 }));
  assert.equal(L.sessionSlot(room, 0, s1).media, 'm1', 'a copy leaves it');
  assert.ok(L.moveSlot(w, room.id, { lane: 0, scene: s1 }, { lane: 0, scene: s2 }));
  assert.equal(L.sessionSlot(room, 0, s1), null, 'a move takes it');
  assert.equal(L.sessionSlot(room, 0, s2).media, 'm1');
  assert.equal(L.moveSlot(w, room.id, { lane: 0, scene: s2 }, { lane: 1, scene: s2 }), null, 'audio on an instrument track');
  L.clearSlot(w, room.id, 0, s2);
  L.clearSlot(w, room.id, 2, s2);
  assert.deepEqual(L.sessionOf(room).slots, {});
  const e = L.setSlot(w, room.id, 1, s1, L.emptyMidiSlot(room));
  assert.deepEqual(e, { kind: 'midi', name: 'MIDI', notes: [], loop: 4 }, 'one bar of 4/4');
  L.updateSlot(w, room.id, 1, s1, { notes: [{ p: 60, t: 1, d: 1 }] });
  assert.equal(L.sessionSlot(room, 1, s1).notes[0].v, 100);
});

test('slots move with their tracks when tracks are grouped and ungrouped, and count as used lanes', () => {
  const { w, room } = song();
  const s1 = L.sessionOf(room).scenes[0].id;
  L.setSlot(w, room.id, 11, s1, L.emptyMidiSlot(room));
  assert.equal(L.tracksOf(w, room.id).length, 12, 'lane 11 holds a slot');
  L.setSlot(w, room.id, 3, s1, { kind: 'audio', media: 'm9', seconds: 2, len: 2 });
  const g = L.groupTracks(w, room.id, [3]);
  assert.equal(g, 3);
  assert.equal(L.sessionSlot(room, 4, s1).media, 'm9');
  assert.equal(L.sessionSlot(room, 12, s1).kind, 'midi');
  L.ungroup(w, room.id, g);
  assert.equal(L.sessionSlot(room, 3, s1).media, 'm9');
  assert.equal(L.sessionSlot(room, 4, s1), null);
});

test('saved sessions are made valid: unknown scenes, bad slots and duplicate ids are dropped', () => {
  const room = { session: { scenes: [{ id: 'a', name: 'A' }, { id: 'a' }, { id: 'b' }, { nope: 1 }], slots: { 0: { a: { kind: 'midi', notes: [{ p: 200, t: -1 }], loop: 0 }, zz: { kind: 'midi' } }, x: { a: {} }, 2: { b: { kind: 'audio' } } } } };
  const s = L.sessionOf(room);
  assert.deepEqual(s.scenes, [{ id: 'a', name: 'A' }, { id: 'b', name: '' }]);
  assert.deepEqual(Object.keys(s.slots), ['0']);
  assert.deepEqual(s.slots[0].a, { kind: 'midi', name: 'MIDI', notes: [{ p: 127, t: 0, d: 1, v: 100 }], loop: 0.25 });
});
