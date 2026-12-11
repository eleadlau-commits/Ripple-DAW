// Step sequencer clips (core/steps.js). node --test core/tests/steps.test.js
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

const span = { from: 0, len: 4 };

test('a pattern renders ordinary notes: velocity, chance, velocity range, length, repeats, offset', () => {
  let s = L.newSeq('drum');
  assert.equal(s.lanes.length, 4);
  s = L.toggleStep(s, 0, 0, { v: 90 });
  s = L.setHit(s, 0, 4, { r: 3, c: 0.25, vr: -20 });
  s = L.setHit(s, 1, 8, { g: 2, o: 0.5 });
  const n = L.renderSeq(s, span);
  assert.deepEqual(n.filter((x) => x.p === 36 && x.t === 0), [{ p: 36, t: 0, d: 0.25, v: 90 }]);
  const rep = n.filter((x) => x.p === 36 && x.t >= 1 && x.t < 1.25);
  assert.equal(rep.length, 3);
  assert.ok(rep.every((x) => x.chance === 0.25 && x.velRange === -20 && Math.abs(x.d - 0.25 / 3) < 1e-5));
  assert.deepEqual(n.filter((x) => x.p === 38), [{ p: 38, t: 2.125, d: 0.5, v: 100 }]);
  // The clip keeps them as notes (lite.js noteOf) unchanged.
  for (const x of n) assert.deepEqual(L.noteOf(x), x);
});

test('lanes of their own length drift against each other (polymeter), with direction and swing', () => {
  let s = L.newSeq('drum', { steps: 3 });
  s = L.toggleStep(s, 0, 0);
  s = L.setSeqLane(s, 1, { steps: 4 });
  s = L.toggleStep(s, 1, 0);
  const n = L.renderSeq(s, span);
  assert.deepEqual(n.filter((x) => x.p === 36).map((x) => x.t), [0, 0.75, 1.5, 2.25, 3, 3.75]);
  assert.deepEqual(n.filter((x) => x.p === 38).map((x) => x.t), [0, 1, 2, 3]);
  assert.deepEqual([0, 1, 2, 3, 4, 5, 6].map((j) => L.stepIndex(j, 4, 'pingpong')), [0, 1, 2, 3, 2, 1, 0]);
  assert.deepEqual([0, 1, 4].map((j) => L.stepIndex(j, 4, 'rev')), [3, 2, 3]);
  let w = L.toggleStep(L.newSeq('drum', { steps: 2 }), 0, 1);
  w = L.setSeqLane(w, 0, { swing: 1 });
  assert.equal(L.renderSeq(w, { from: 0, len: 0.5 })[0].t, 0.375);
  // A lane of a slower rate.
  const slow = L.toggleStep(L.setSeqLane(L.newSeq('drum', { steps: 1 }), 0, { rate: 1 }), 0, 0);
  assert.equal(L.renderSeq(slow, span).length, 4);
});

test('applySeq swaps the pattern\'s notes and keeps every other note', () => {
  const hand = { p: 60, t: 0.3, d: 1, v: 80 };
  const a = L.toggleStep(L.newSeq('drum'), 0, 0);
  const notes = L.applySeq([hand], null, a, span);
  assert.equal(notes.length, 2);
  const b = L.toggleStep(L.toggleStep(a, 0, 0), 1, 2);
  const after = L.applySeq(notes, a, b, span);
  assert.deepEqual(after, [hand, { p: 38, t: 0.5, d: 0.25, v: 100 }]);
  // Off again: back to the hand-drawn note alone.
  assert.deepEqual(L.applySeq(after, b, null, span), [hand]);
  // A note's own expression stays when its step is drawn again.
  const bent = after.map((x) => (x.p === 38 ? { ...x, bend: [[0, 2]] } : x));
  const c = L.setHit(b, 1, 2, { v: 50 });
  assert.deepEqual(L.applySeq(bent, b, c, span).find((x) => x.p === 38).bend, [[0, 2]]);
});

test('steps deleted in the piano roll leave the pattern; converting notes keeps what plays', () => {
  let s = L.toggleStep(L.toggleStep(L.newSeq('drum'), 0, 0), 0, 8);
  const notes = L.applySeq([], null, s, span).filter((x) => x.t !== 2);
  s = L.reconcileSeq(s, notes, span);
  assert.deepEqual(s.lanes[0].hits.map((h) => h.s), [0]);
  // Notes to steps: on-grid notes become steps, the rest stay notes, nothing changes.
  const clip = [{ p: 36, t: 0, d: 0.25, v: 100 }, { p: 38, t: 1, d: 0.5, v: 70, chance: 0.5 }, { p: 36, t: 2, d: 0.25, v: 110 }, { p: 40, t: 2.1, d: 0.25, v: 100 }];
  const conv = L.seqFromNotes(clip, span);
  assert.equal(conv.mode, 'melodic');
  const drum = L.seqFromNotes([...clip, { p: 42, t: 0, d: 0.25, v: 60 }], span);
  assert.equal(drum.mode, 'drum');
  assert.deepEqual(drum.lanes.map((l) => l.p), [36, 38, 40, 42]);
  assert.equal(drum.lanes[2].hits.length, 0); // off the grid: stays a note
  for (const seq of [conv, drum]) {
    const all = seq === conv ? clip : [...clip, { p: 42, t: 0, d: 0.25, v: 60 }];
    const again = L.applySeq(all, seq, seq, span);
    assert.deepEqual(again, [...all].sort((a, b) => a.t - b.t || a.p - b.p));
  }
  // A clip longer than a lane can hold: steps that would repeat into notes it lacks are left out.
  const long = [{ p: 36, t: 0, d: 0.25, v: 100 }];
  const ls = L.seqFromNotes(long, { from: 0, len: 64 });
  assert.equal(L.renderSeq(ls, { from: 0, len: 64 }).length, 0);
});

test('mode changes, lanes, rotation; the song keeps the pattern and drops a bad one', () => {
  let s = L.toggleStep(L.toggleStep(L.newSeq('drum'), 0, 0), 2, 4);
  const mel = L.setSeqMode(s, 'melodic');
  assert.equal(mel.lanes.length, 1);
  assert.deepEqual(mel.lanes[0].hits.map((h) => [h.s, h.p]), [[0, 36], [4, 42]]);
  const back = L.setSeqMode(mel, 'drum');
  assert.deepEqual(back.lanes.map((l) => l.p), [36, 42]);
  s = L.addSeqLane(s);
  assert.equal(s.lanes.length, 5);
  assert.equal(s.lanes[4].p, 47);
  s = L.removeSeqLane(s, 4);
  s = L.rotateLane(s, 0, -1);
  assert.deepEqual(s.lanes[0].hits.map((h) => h.s), [15]);
  assert.equal(L.setSeqLane(s, 0, { steps: 8 }).lanes[0].hits.length, 0);
  assert.equal(L.paramValue('v', L.paramShare('v', 64)), 64);

  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Steps' }, 1000);
  L.setTrack(w, room.id, 0, { instrument: L.synthOf(null) });
  const c = L.addMidiClip(w, room.id, { lane: 0, at: 0, len: 2 });
  assert.ok(c);
  L.updateMidi(w, c.id, { seq: s, notes: L.applySeq([], null, s, span) });
  const got = L.midiClipsOf(w, room.id)[0];
  assert.deepEqual(got.seq, s);
  assert.equal(got.notes.length, 2);
  L.updateMidi(w, c.id, { seq: '' });
  assert.equal(L.midiClipsOf(w, room.id)[0].seq, undefined);
  assert.equal(L.midiClipsOf(w, room.id)[0].notes.length, 2);
  assert.equal(L.seqOf({ mode: 'drum', lanes: [] }), null);
  assert.equal(L.seqOf({ lanes: [{ steps: 999, rate: 0.3, hits: [{ s: 3, v: 500, g: 99, r: 40 }] }] }).lanes[0].steps, L.MAX_STEPS);
  const slot = L.slotOf({ kind: 'midi', notes: [], loop: 4, seq: s });
  assert.deepEqual(slot.seq, s);
});
