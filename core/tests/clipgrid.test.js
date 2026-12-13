// Clips stay on the bar line: Ctrl+D (a copy right after itself, at the start plus the span),
// over and over, ends exactly on the bar, at any tempo.
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

function song(tempo) {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Grid' }, 1000);
  L.setTempo(w, room.id, tempo);
  return { w, room, map: L.tempoMapOf(M.roomOf(w, room.id)) };
}

// As the page's duplicate(): each clip copied to its start plus the selection's span.
function duplicate(w, roomId, ids) {
  const all = [...L.midiClipsOf(w, roomId), ...L.clipsOf(w, roomId)];
  const cs = all.filter((c) => ids.includes(c.id));
  const from = Math.min(...cs.map((c) => c.at));
  const span = Math.max(...cs.map((c) => c.at + c.len)) - from;
  return cs.map((c) => L.copyClip(w, c.id, { at: c.at + span }).id);
}

for (const tempo of [{ bpm: 124 }, { bpm: 97.3, startOffset: 0.37 }, { bpm: 133.7, beats: 7, unit: 8 }]) {
  test(`Ctrl+D 31 times at ${tempo.bpm} bpm ends exactly on the bar line`, () => {
    const { w, room, map } = song(tempo);
    const bar = (n) => L.timeAt(map, L.barBeatOf(map, n)); // n = 0 is bar one
    const one = L.addMidiClip(w, room.id, { lane: 0, at: bar(0) });
    let last = [one.id];
    for (let k = 1; k <= 31; k++) {
      last = duplicate(w, room.id, last);
      const c = L.midiClipsOf(w, room.id).find((x) => x.id === last[0]);
      assert.equal(c.at, bar(k), `copy ${k} starts on its bar`);
    }
    const clips = L.midiClipsOf(w, room.id);
    assert.equal(clips.length, 32);
    const end = Math.max(...clips.map((c) => c.at + c.len));
    assert.ok(Math.abs(end - bar(32)) < 1e-9, `ends ${(end - bar(32)) * 1e3} ms off the bar line`);
  });

  test(`Ctrl+A Ctrl+D doubling MIDI and audio at ${tempo.bpm} bpm stays on the bar`, () => {
    const { w, room, map } = song(tempo);
    const bar = (n) => L.timeAt(map, L.barBeatOf(map, n));
    const midi = L.addMidiClip(w, room.id, { lane: 0, at: bar(0) });
    const rec = M.makeItem(w, room.id, { kind: 'memo', media: 'm1', seconds: 30, lane: 1, text: 'Loop' });
    L.moveClip(w, rec.id, { at: bar(0), lane: 1 });
    L.resizeClip(w, rec.id, 'end', bar(1));
    let ids = [midi.id, rec.id];
    for (let n = 0; n < 5; n++) ids = [...ids, ...duplicate(w, room.id, ids)];
    const all = [...L.midiClipsOf(w, room.id), ...L.clipsOf(w, room.id)];
    assert.equal(all.length, 64);
    const end = Math.max(...all.map((c) => c.at + c.len));
    assert.ok(Math.abs(end - bar(32)) < 1e-9, `ends ${(end - bar(32)) * 1e3} ms off the bar line`);
    for (const c of all) {
      const b = L.beatAt(map, c.at);
      assert.equal(c.at, L.timeAt(map, Math.round(b * 2) / 2), `clip on the grid: ${c.at}`);
    }
  });
}

test('a loop of whole bars is exactly that long', () => {
  const { w, room, map } = song({ bpm: 124 });
  const l = L.setLoop(w, room.id, { start: L.timeAt(map, 4), end: L.timeAt(map, 4) + 4 * L.barLength(map, 0), on: true });
  assert.equal(l.start, L.timeAt(map, 4));
  assert.equal(l.end, L.timeAt(map, 20));
});

test('a clip off the grid stays where it was put', () => {
  const { w, room } = song({ bpm: 124 });
  const c = L.addMidiClip(w, room.id, { lane: 0, at: 1.2345678, len: 0.5 });
  assert.ok(Math.abs(c.at - 1.2345678) < 1e-6 && Math.abs(c.len - 0.5) < 1e-6);
});
