// Session loop recording's takes: a slot keeps each pass as a take, a comp says which take
// plays where, and the comp goes to a slot of its own or to the arrangement as take lanes.
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Takes' }, 1000);
  L.setTempo(w, room.id, { bpm: 120 });
  L.setTrack(w, room.id, 1, { instrument: L.synthOf(null) });
  const scene = L.sessionOf(room).scenes[0].id;
  return { w, room, scene };
}

const audioTakes = () => [1, 2, 3].map((k) => ({ id: `t${k}`, name: `Take ${k}`, media: `m${k}`, seconds: 2 }));
const audioSlot = (extra = {}) => ({ kind: 'audio', media: 'm3', name: 'Vox', seconds: 2, offset: 0, len: 2, warp: { on: true, bpm: 120 }, loop: 4, takes: audioTakes(), comp: [{ from: 0, to: 2, take: 't3' }], ...extra });

test('slots from before takes load unchanged (no takes or comp fields)', () => {
  const x = L.slotOf({ kind: 'audio', media: 'm1', name: 'Old', seconds: 2, len: 2, loop: 4 });
  assert.equal('takes' in x, false);
  assert.equal('comp' in x, false);
  const y = L.slotOf({ kind: 'midi', notes: [{ p: 60, t: 0, d: 1 }], loop: 4 });
  assert.equal('takes' in y, false);
  assert.equal(L.frozenSlotKey(L.slotOf(x)), L.frozenSlotKey(x), 'its freeze key is as it was');
});

test('takes and their comp are kept, made valid, and their recordings are kept with the song', () => {
  const { w, room, scene } = song();
  const x = L.setSlot(w, room.id, 0, scene, audioSlot());
  assert.equal(x.takes.length, 3);
  assert.deepEqual(x.comp, [{ from: 0, to: 2, take: 't3' }]);
  for (const m of ['m1', 'm2', 'm3']) assert.ok(L.sessionMedia(room).has(m), `${m} kept`);
  // A comp with gaps, unknown takes and spans past the end is mended.
  const y = L.slotOf(audioSlot({ comp: [{ from: 0.5, to: 1, take: 't1' }, { from: 1, to: 9, take: 'nope' }, { from: 1.2, to: 9, take: 't2' }] }));
  assert.deepEqual(y.comp, [{ from: 0, to: 1, take: 't1' }, { from: 1, to: 2, take: 't2' }]);
  // No comp: the last take plays.
  assert.deepEqual(L.slotOf(audioSlot({ comp: undefined })).comp, [{ from: 0, to: 2, take: 't3' }]);
  // A copy of the slot (Ctrl+D on its scene) keeps its takes.
  const copy = L.duplicateScene(w, room.id, scene);
  assert.equal(L.sessionSlot(room, 0, copy.id).takes.length, 3);
});

test('a swipe comps a range from a take; neighbours on the same take join up', () => {
  const x = L.slotOf(audioSlot());
  const c1 = L.compSpans(x, 't1', 0.5, 1);
  assert.deepEqual(c1, [{ from: 0, to: 0.5, take: 't3' }, { from: 0.5, to: 1, take: 't1' }, { from: 1, to: 2, take: 't3' }]);
  const c2 = L.compSpans({ ...x, comp: c1 }, 't1', 1, 0.8);
  assert.equal(c2, null, 'nothing changes: null');
  const c3 = L.compSpans({ ...x, comp: c1 }, 't3', 0.4, 1.2);
  assert.deepEqual(c3, [{ from: 0, to: 2, take: 't3' }], 'back to one take');
  assert.equal(L.compSpans(x, 't9', 0, 1), null, 'no such take');
  assert.equal(L.compSpans(x, 't1', 1, 1.001), null, 'too short');
  assert.equal(L.compTakeOf({ comp: c1 }, 0.7), 't1');
  assert.equal(L.compWhole({ comp: c1 }), null);
});

test('a MIDI comp takes each span\'s notes from its take; edits outside a swipe stay', () => {
  const { w, room, scene } = song();
  const takes = [
    { id: 'a', name: 'Take 1', notes: [{ p: 60, t: 0, d: 1 }, { p: 62, t: 2, d: 1 }] },
    { id: 'b', name: 'Take 2', notes: [{ p: 64, t: 0.5, d: 1 }, { p: 65, t: 2.5, d: 1 }] },
  ];
  const x = L.setSlot(w, room.id, 1, scene, { kind: 'midi', name: 'Keys', loop: 4, notes: takes[1].notes, takes, comp: [{ from: 0, to: 4, take: 'b' }] });
  assert.deepEqual(x.comp, [{ from: 0, to: 4, take: 'b' }]);
  const comp = L.compSpans(x, 'a', 2, 4);
  assert.deepEqual(L.compNotes(x, comp).map((n) => n.p), [64, 62]);
  // An edit to the comp's notes (a new note at beat 1) survives a swipe elsewhere.
  L.updateSlot(w, room.id, 1, scene, { notes: [...x.notes, { p: 70, t: 1, d: 0.5 }] });
  const edited = L.sessionSlot(room, 1, scene);
  const notes = L.compNotesIn(edited, 'a', 2, 4);
  L.setSlotComp(w, room.id, 1, scene, { comp, notes });
  assert.deepEqual(L.sessionSlot(room, 1, scene).notes.map((n) => n.p), [64, 70, 62]);
});

test('comping an audio slot sets the recording it plays', () => {
  const { w, room, scene } = song();
  L.setSlot(w, room.id, 0, scene, audioSlot({ gain: 0.5 }));
  const comp = L.compSpans(L.sessionSlot(room, 0, scene), 't1', 0.5, 1);
  const x = L.setSlotComp(w, room.id, 0, scene, { comp, media: 'mc', seconds: 2 });
  assert.equal(x.media, 'mc');
  assert.equal(x.len, 2);
  assert.equal(x.gain, 0.5, 'its other settings stay');
  assert.ok(L.sessionMedia(room).has('m1') && L.sessionMedia(room).has('mc'));
});

test('consolidate puts the comp in the next empty slot, with no takes', () => {
  const { w, room, scene } = song();
  L.setSlot(w, room.id, 0, scene, audioSlot());
  const ses = L.sessionOf(room);
  L.setSlot(w, room.id, 0, ses.scenes[1].id, { kind: 'audio', media: 'x', seconds: 1, loop: 2 });
  const made = L.consolidateComp(w, room.id, 0, scene);
  assert.equal(made.scene, ses.scenes[2].id, 'past the filled slot');
  assert.equal(made.slot.media, 'm3');
  assert.equal('takes' in made.slot, false);
  assert.equal(made.slot.name, 'Vox comp');
  // The last scene full: a new scene below.
  const lastScene = ses.scenes[ses.scenes.length - 1].id;
  L.setSlot(w, room.id, 0, lastScene, audioSlot());
  const n = L.sessionOf(room).scenes.length;
  const again = L.consolidateComp(w, room.id, 0, lastScene);
  assert.equal(L.sessionOf(room).scenes.length, n + 1);
  assert.equal(L.sessionOf(room).scenes[n].id, again.scene);
});

test('comp to arrangement: a take group whose main lane plays the comp', () => {
  const { w, room, scene } = song();
  L.setSlot(w, room.id, 0, scene, audioSlot({ comp: [{ from: 0, to: 0.5, take: 't3' }, { from: 0.5, to: 1, take: 't1' }, { from: 1, to: 2, take: 't3' }] }));
  const segs = L.compToArrangement(w, room.id, 0, scene, 4);
  assert.equal(segs.length, 3);
  const g = L.takeGroupsOf(w, room.id, 0)[0];
  assert.equal(g.takes.length, 3);
  assert.equal(g.origin, 4);
  assert.deepEqual(g.ranges.map((r) => [r.from, r.to, g.takes.findIndex((t) => t.id === r.take)]), [[4, 4.5, 2], [4.5, 5, 0], [5, 6, 2]]);
  assert.equal(L.tracksOf(w, room.id)[0].takeLanes, true, 'the take lanes show');
  // MIDI: one clip of the comp's notes, a loop long.
  L.setSlot(w, room.id, 1, scene, { kind: 'midi', name: 'Keys', loop: 4, notes: [{ p: 60, t: 0, d: 1 }], takes: [{ id: 'a', notes: [{ p: 60, t: 0, d: 1 }] }, { id: 'b', notes: [] }], comp: [{ from: 0, to: 4, take: 'a' }] });
  const [clip] = L.compToArrangement(w, room.id, 1, scene, 2);
  assert.equal(clip.lane, 1);
  assert.equal(clip.at, 2);
  assert.ok(Math.abs(clip.len - 2) < 1e-9, 'four beats at 120');
  assert.deepEqual(clip.notes.map((n) => [n.p, n.t]), [[60, 0]]);
});
