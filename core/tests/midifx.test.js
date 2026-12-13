import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { readFileSync } from 'node:fs';
import { loadSong } from '../song-wasm.js';
import { useGrooveMaths } from '../groove.js';

// Clips play their grooves through Rust's arithmetic (core/groove.js), as in the page.
useGrooveMaths(await loadSong(readFileSync(new URL('../../app/web/ripple_song.wasm', import.meta.url))));

function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Arps' }, 1000);
  L.setTrack(w, room.id, 0, { instrument: L.synthOf(null) });
  return { w, room };
}

test('MIDI effects go on an instrument track in order, any number of each, and are saved', () => {
  const { w, room } = song();
  assert.equal(L.addMidiFx(w, room.id, 1, 'midiArp'), null, 'an audio track takes none');
  L.addMidiFx(w, room.id, 0, 'midiArp');
  L.addMidiFx(w, room.id, 0, 'midiChord');
  L.moveMidiFx(w, room.id, 0, 'midiArp', 1);
  let t = L.tracksOf(w, room.id)[0];
  assert.deepEqual(t.midiChain, ['midiChord', 'midiArp']);
  L.addMidiFx(w, room.id, 0, 'midiArp', 0); // a second arpeggiator, first
  assert.deepEqual(L.tracksOf(w, room.id)[0].devices.filter((d) => L.isMidiKind(d.kind)).map((d) => d.id), ['midiArp-2', 'midiChord', 'midiArp']);
  L.removeMidiFx(w, room.id, 0, 'midiArp-2');
  assert.equal(t.midiArp.on, true);
  assert.deepEqual(t.midiChord.shifts, [4, 7, 0, 0, 0, 0]);
  L.setTrack(w, room.id, 0, { midiArp: { rate: 0.5, style: 'updown', gate: 9 } });
  t = L.tracksOf(w, room.id)[0];
  assert.equal(t.midiArp.rate, 0.5);
  assert.equal(t.midiArp.gate, 1, 'held to its range');
  assert.equal(t.midiArp.on, true, 'a change keeps the rest');
  L.removeMidiFx(w, room.id, 0, 'midiChord');
  assert.deepEqual(L.tracksOf(w, room.id)[0].midiChain, ['midiArp']);
  // A track that never had them has none, switched off.
  const u = L.tracksOf(w, room.id)[3];
  assert.deepEqual(u.midiChain, []);
  assert.equal(u.midiVelocity.on, false);
});

test('MIDI effects as the engine numbers them, a following Scale taking the clip\'s key', () => {
  const { w, room } = song();
  L.addMidiFx(w, room.id, 0, 'midiScale');
  L.addMidiFx(w, room.id, 0, 'midiArp');
  L.setTrack(w, room.id, 0, { midiArp: { style: 'played', rate: 0.5, octaves: 3, hold: true } });
  const t = L.tracksOf(w, room.id)[0];
  let v = L.midiFxFloats(t);
  assert.equal(v.length, 48);
  assert.deepEqual(v.slice(0, 3), [2, 2, 0]);
  assert.deepEqual(v.slice(8, 14), [1, 4, 0.5, 0.5, 3, 1]);
  assert.deepEqual(v.slice(24, 27), [1, 0, L.scaleMask('major')]);
  assert.equal(v[16], 0, 'the chord isn\'t in the chain');
  v = L.midiFxFloats(t, { on: true, root: 9, mode: 'minor' });
  assert.deepEqual(v.slice(24, 27), [1, 9, L.scaleMask('minor')]);
  assert.equal(L.scaleMask('major'), 0b101010110101);
});

test('MIDI effect parameters are automatable after the older ones', () => {
  const a = L.AUTOMATABLE.find((x) => x.key === 'midiArpGate');
  assert.ok(a);
  assert.equal(a.param, 57);
  assert.equal(L.AUTOMATABLE.find((x) => x.key === 'multibandOutput').param, 55);
  assert.equal(L.AUTOMATABLE.find((x) => x.key === 'midiVelocityRandom').param, 63);
  const { w, room } = song();
  L.addMidiFx(w, room.id, 0, 'midiArp');
  L.setStaticValue(w, room.id, 0, 'midiArpGate', 0.25);
  assert.equal(L.staticValue(L.tracksOf(w, room.id)[0], 'midiArpGate'), 0.25);
});

test('swing moves the off-beats and leaves the beats', () => {
  assert.equal(L.swingBeat(0, 0.5, 0.66), 0);
  assert.ok(Math.abs(L.swingBeat(0.5, 0.5, 0.66) - 0.66) < 1e-9);
  assert.ok(Math.abs(L.swingBeat(1.5, 0.5, 0.66) - 1.66) < 1e-9);
  assert.ok(Math.abs(L.swingBeat(2, 0.5, 0.66) - 2) < 1e-9);
  assert.ok(Math.abs(L.swingBeat(0.25, 0.25, 0.58) - 0.29) < 1e-9);
  const notes = [0, 0.5, 1, 1.5].map((t) => ({ p: 60, t, d: 0.25, v: 100 }));
  const pool = { amount: 1, grooves: { 'swing8-66': { timing: 1, random: 0, velocity: 0 } } };
  const g = L.grooveNotes(notes, 'swing8-66', pool);
  assert.deepEqual(g.map((n) => +n.t.toFixed(3)), [0, 0.66, 1, 1.66]);
  // Half the amount, half the way; velocity lowers the off-beats only.
  const half = L.grooveNotes(notes, 'swing8-66', { amount: 0.5, grooves: { 'swing8-66': { timing: 1, random: 0, velocity: 1 } } });
  assert.deepEqual(half.map((n) => +n.t.toFixed(3)), [0, 0.58, 1, 1.58]);
  assert.equal(half[0].v, 100);
  assert.ok(half[1].v < 100);
  // Random is the same every time a note plays.
  const rnd = { amount: 1, grooves: { 'swing8-66': { timing: 0, random: 1, velocity: 0 } } };
  assert.deepEqual(L.grooveNotes(notes, 'swing8-66', rnd), L.grooveNotes(notes, 'swing8-66', rnd));
});

test('a clip\'s groove plays and commits into its notes', () => {
  const { w, room } = song();
  const c = L.addMidiClip(w, room.id, { lane: 0, at: 0, len: 2, notes: [0, 0.5, 1, 1.5].map((t) => ({ p: 60, t, d: 0.25, v: 100 })) });
  L.updateMidi(w, c.id, { groove: 'swing8-66' });
  assert.equal(L.midiClipsOf(w, room.id)[0].groove, 'swing8-66');
  const tempo = L.tempoOf(M.roomOf(w, room.id));
  const view = L.midiView(L.midiClipsOf(w, room.id)[0], tempo, M.roomOf(w, room.id).groove || {});
  assert.ok(Math.abs(view.notes[1].t - 0.66 * 0.5) < 1e-9, 'played late, in seconds at 120 bpm');
  assert.equal(L.midiClipsOf(w, room.id)[0].notes[1].t, 0.5, 'the clip keeps its notes');
  L.setGroovePool(w, room.id, { amount: 0 });
  assert.equal(L.groovePoolOf(M.roomOf(w, room.id)).amount, 0);
  L.setGroovePool(w, room.id, { amount: 1, groove: 'swing8-66', changes: { timing: 0.5 } });
  L.commitGroove(w, c.id);
  const done = L.midiClipsOf(w, room.id)[0];
  assert.equal(done.groove, undefined);
  assert.deepEqual(done.notes.map((n) => +n.t.toFixed(3)), [0, 0.58, 1, 1.58]);
  L.updateMidi(w, c.id, { groove: 'nope' });
  assert.equal(L.midiClipsOf(w, room.id)[0].groove, undefined, 'an unknown groove is dropped');
});

test('overdub merges notes; record quantisation moves starts', () => {
  const old = [{ p: 60, t: 0, d: 1, v: 100 }, { p: 64, t: 1, d: 1, v: 100 }];
  const merged = L.mergeNotes(old, [{ p: 67, t: 0.5, d: 0.5, v: 90 }, { p: 64, t: 1, d: 0.5, v: 50 }]);
  assert.deepEqual(merged.map((n) => [n.p, n.t, n.v]), [[60, 0, 100], [67, 0.5, 90], [64, 1, 50]]);
  assert.deepEqual(L.quantizeStarts([{ p: 60, t: 0.13, d: 1, v: 100 }], 0.25).map((n) => n.t), [0.25]);
  assert.deepEqual(L.quantizeStarts([{ p: 60, t: 0.13, d: 1, v: 100 }], 0).map((n) => n.t), [0.13]);
});
