import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

const LAUNCH = { mode: 'trigger', quant: 'global', legato: false, velocity: 0 };
const FOLLOW = { on: false, linked: true, times: 1, time: 4, a: 'next', b: 'none', chanceA: 100, chanceB: 0, jumpA: null, jumpB: null };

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
  assert.deepEqual(x, { kind: 'audio', media: 'm1', name: 'Drums', offset: 1, len: 4, seconds: 10, gain: 0.5, fadeIn: 0.1, fadeOut: 0.2, warp: { on: false, bpm: 120 }, loop: 8, launch: LAUNCH, follow: FOLLOW });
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
  assert.deepEqual(e, { kind: 'midi', name: 'MIDI', notes: [], loop: 4, launch: LAUNCH, follow: FOLLOW }, 'one bar of 4/4');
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
  assert.deepEqual(s.slots[0].a, { kind: 'midi', name: 'MIDI', notes: [{ p: 127, t: 0, d: 1, v: 100 }], loop: 0.25, launch: LAUNCH, follow: FOLLOW });
});

test('launch quantisations are bars or note values in beats', () => {
  assert.equal(L.quantBeats('none', 4), null);
  assert.equal(L.quantBeats('global', 4), null, 'global is resolved first');
  assert.equal(L.quantBeats('8', 4), 32);
  assert.equal(L.quantBeats('1', 3), 3, 'a bar of 3/4');
  assert.equal(L.quantBeats('1/2', 4), 2);
  assert.equal(L.quantBeats('1/4', 4), 1);
  assert.equal(L.quantBeats('1/8T', 4), 1 / 3);
  assert.equal(L.quantBeats('1/32', 4), 0.125);
});

test('a slot keeps its launch and follow settings; bad ones fall back to Ableton\'s defaults', () => {
  const { w, room } = song();
  const sc = L.sessionOf(room).scenes;
  L.setSlot(w, room.id, 1, sc[0].id, { ...L.emptyMidiSlot(room), launch: { mode: 'gate', quant: '1/4', legato: 1, velocity: 2 }, follow: { on: true, linked: false, time: 6, a: 'jump', jumpA: sc[3].id, b: 'bogus', chanceA: 70, chanceB: 130 } });
  const x = L.sessionSlot(room, 1, sc[0].id);
  assert.deepEqual(x.launch, { mode: 'gate', quant: '1/4', legato: true, velocity: 1 });
  assert.deepEqual(x.follow, { on: true, linked: false, times: 1, time: 6, a: 'jump', b: 'none', chanceA: 70, chanceB: 100, jumpA: sc[3].id, jumpB: null });
  // Changes merge into what is there.
  L.updateSlot(w, room.id, 1, sc[0].id, { launch: { mode: 'toggle' }, follow: { b: 'stop' } });
  const y = L.sessionSlot(room, 1, sc[0].id);
  assert.equal(y.launch.mode, 'toggle');
  assert.equal(y.launch.quant, '1/4', 'the rest stays');
  assert.equal(y.follow.b, 'stop');
  assert.equal(y.follow.a, 'jump');
  // Copies and duplicated scenes carry them.
  const d = L.duplicateScene(w, room.id, sc[0].id);
  assert.deepEqual(L.sessionSlot(room, 1, d.id).follow, y.follow);
});

test('the global launch quantisation is a bar until set; scenes may set the tempo and meter', () => {
  const { w, room } = song();
  assert.equal(L.sessionOf(room).quant, '1');
  assert.equal(L.setSessionQuant(w, room.id, '1/16'), '1/16');
  assert.equal(L.sessionOf(room).quant, '1/16');
  assert.equal(L.setSessionQuant(w, room.id, '3 bars'), null);
  assert.equal(L.sessionOf(room).quant, '1/16');
  const id = L.sessionOf(room).scenes[1].id;
  L.setSceneTempo(w, room.id, id, { bpm: 92.555, beats: 3 });
  assert.deepEqual(L.sessionOf(room).scenes[1], { id, name: '', bpm: 92.56, beats: 3 });
  const copy = L.duplicateScene(w, room.id, id);
  assert.equal(L.sessionOf(room).scenes[2].bpm, 92.56, 'a duplicate keeps it');
  L.setSceneTempo(w, room.id, id, { bpm: null });
  assert.deepEqual(L.sessionOf(room).scenes[1], { id, name: '', beats: 3 });
  assert.ok(copy);
});

test('what a slot played is written into the arrangement at its positions', () => {
  const { w, room } = song(); // 120 bpm: a beat is 0.5 s
  // An audio slot: 1.5 s of a recording from 1 s in, looping every 2 beats (1 s, so 1 s plays).
  const audio = L.slotOf({ kind: 'audio', media: 'm5', name: 'Loop', seconds: 4, offset: 1, len: 1.5, loop: 2 });
  // Played from 10.25 s to 12.5 s, its loop counted from 10 s.
  const made = L.slotToArrangement(w, room.id, audio, { lane: 0, at: 10.25, base: 10, end: 12.5 });
  const clips = made.map((i) => L.clipOf(i, room)).map((c) => [c.at, +c.offset.toFixed(3), +c.len.toFixed(3), c.lane, c.media]);
  assert.deepEqual(clips, [[10.25, 1.25, 0.75, 0, 'm5'], [11, 1, 1, 0, 'm5'], [12, 1, 0.5, 0, 'm5']]);
  // A MIDI slot: one clip, its notes as they came round (in beats from the clip's start).
  const midi = L.slotOf({ kind: 'midi', notes: [{ p: 60, t: 0, d: 1 }, { p: 64, t: 1, d: 2 }], loop: 2 });
  const [m] = L.slotToArrangement(w, room.id, midi, { lane: 1, at: 20, end: 22.5 });
  assert.equal(m.at, 20);
  assert.equal(m.len, 2.5);
  assert.deepEqual(m.notes.map((n) => [n.p, n.t, n.d]), [[60, 0, 1], [64, 1, 1], [60, 2, 1], [64, 3, 1], [60, 4, 1]]);
});

test('a scene keeps a follow action with its chances, and picks its target by them', () => {
  const { w, room } = song();
  const ids = L.sessionOf(M.roomOf(w, room.id)).scenes.map((s) => s.id);
  assert.equal(L.sessionOf(M.roomOf(w, room.id)).scenes[0].follow, undefined);
  const f = L.setSceneFollow(w, room.id, ids[1], { on: true, time: 8, a: 'next', b: 'first', chanceA: 75, chanceB: 25 });
  assert.deepEqual(f, { on: true, time: 8, a: 'next', b: 'first', chanceA: 75, chanceB: 25 });
  assert.deepEqual(L.sessionOf(M.roomOf(w, room.id)).scenes[1].follow, f);
  // Off keeps the settings, as Live does.
  L.setSceneFollow(w, room.id, ids[1], { on: false });
  assert.deepEqual(L.sessionOf(M.roomOf(w, room.id)).scenes[1].follow, { ...f, on: false });
  assert.equal(L.setSceneFollow(w, room.id, 'nope', { on: true }), null);
  // Bad values are made valid.
  assert.deepEqual(L.sceneFollowOf({ on: 1, time: -3, a: 'jump', chanceA: 300 }), { on: true, time: 0.25, a: 'next', b: 'none', chanceA: 100, chanceB: 0 });
  // The dice: A below its share, B above.
  assert.equal(L.sceneFollowTarget(f, 1, 8, 0.5), 2);
  assert.equal(L.sceneFollowTarget(f, 1, 8, 0.9), 0);
  assert.equal(L.sceneFollowTarget(f, 7, 8, 0.1), 0, 'next wraps round');
  assert.equal(L.sceneFollowTarget({ ...f, a: 'previous' }, 0, 8, 0.1), 7);
  assert.equal(L.sceneFollowTarget({ ...f, a: 'stop' }, 3, 8, 0.1), -1);
  assert.equal(L.sceneFollowTarget({ ...f, a: 'last' }, 3, 8, 0.1), 7);
  assert.equal(L.sceneFollowTarget({ ...f, a: 'any' }, 3, 8, 0.1, 0.99), 7);
  for (let k = 0; k < 20; k++) assert.ok(L.sceneFollowTarget({ ...f, a: 'other' }, 3, 8, 0.1, k / 20) !== 3, 'other is never itself');
  assert.equal(L.sceneFollowTarget({ ...f, a: 'none' }, 3, 8, 0.1), null);
  assert.equal(L.sceneFollowTarget({ ...f, chanceA: 0, chanceB: 0 }, 3, 8, 0.1), null);
  assert.equal(L.sceneFollowTarget({ ...f, on: false }, 3, 8, 0.1), null);
});
