import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import * as A from '../arrange.js';

const sec = (w, room, id) => L.sectionsOf(M.roomOf(w, room.id)).find((x) => x.id === id).t;
const close = (a, b, m) => assert.ok(Math.abs(a - b) < 1e-3, `${m}: ${a} vs ${b}`);

// 120 bpm (a bar is 2 s): an audio clip 1..5 s on track 0, one 6..8 s on track 1, a MIDI clip
// 4..6 s on track 2, volume automation, a section at 6, a lyric hung at 7, the loop 6..10.
function song() {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'Time' }, 1000);
  const a = M.makeItem(w, room.id, { kind: 'memo', media: 'ma', mime: 'audio/wav', seconds: 10, at: 1, lane: 0 }, 1100);
  L.trimClip(w, a.id, { start: 0, end: 4 });
  const b = M.makeItem(w, room.id, { kind: 'memo', media: 'mb', mime: 'audio/wav', seconds: 2, at: 6, lane: 1 }, 1200);
  const m = L.addMidiClip(w, room.id, { lane: 2, at: 4, len: 2, notes: [{ p: 60, t: 0, d: 1, v: 100 }, { p: 62, t: 2, d: 1, v: 100 }] }, 1300);
  L.setAutomation(w, room.id, 0, 'gain', [[0, 1], [4, 0.5], [8, 1]]);
  const section = L.addSection(w, room.id, 6, 'Bridge').id;
  const lyric = M.makeItem(w, room.id, { kind: 'lyrics', text: 'la', anchor: { to: 'ruler', t: 7 } }, 1400);
  L.setLoop(w, room.id, { start: 6, end: 10, on: true });
  return { w, room, a, b, m, lyric, section };
}

test('insert time moves everything after its point and splits what crosses it', () => {
  const { w, room, b, m, lyric, section } = song();
  A.insertTime(w, room.id, 2, 4); // two seconds (a bar) at 2 s
  const clips = L.clipsOf(w, room.id).sort((x, y) => x.lane - y.lane || x.at - y.at);
  // The clip over 2 s split: 1..2 stays, 2..5 moves to 4..7 (its audio from 1 s on).
  assert.equal(clips.filter((c) => c.lane === 0).length, 2);
  close(clips[0].at, 1, 'left part'); close(clips[0].len, 1, 'left part length');
  close(clips[1].at, 4, 'right part'); close(clips[1].offset, 1, 'right part trim');
  close(L.clipsOf(w, room.id).find((c) => c.id === b.id).at, 8, 'track 1 clip');
  close(L.midiClipsOf(w, room.id).find((c) => c.id === m.id).at, 6, 'MIDI clip');
  const auto = L.tracksOf(w, room.id)[0].automation.gain;
  close(L.valueAt(auto, 2), L.valueAt([[0, 1], [4, 0.5], [8, 1]], 2), 'held at the point');
  close(L.valueAt(auto, 4), 0.75, 'held over the insert');
  close(L.valueAt(auto, 6), 0.5, 'the 4 s point now at 6');
  close(sec(w, room, section), 8, 'section');
  close(M.itemOf(w, lyric.id).anchor.t, 9, 'lyric');
  const loop = L.loopOf(M.roomOf(w, room.id));
  close(loop.start, 8, 'loop start'); close(loop.end, 12, 'loop end');
});

test('delete time takes a range out and closes the gap', () => {
  const { w, room, b, m, section } = song();
  A.deleteTime(w, room.id, 4, 6);
  const lane0 = L.clipsOf(w, room.id).filter((c) => c.lane === 0).sort((x, y) => x.at - y.at);
  // 1..5 cut at 4: 1..4 stays, 4..5 went (to the bin).
  assert.equal(lane0.length, 1);
  close(lane0[0].len, 3, 'left part');
  assert.ok(M.itemsIn(w, room.id).some((i) => i.kind === 'memo' && i.at == null), 'the cut part is in the bin');
  close(L.clipsOf(w, room.id).find((c) => c.id === b.id).at, 4, 'track 1 clip moved back');
  assert.ok(!L.midiClipsOf(w, room.id).some((c) => c.id === m.id), 'the MIDI clip inside went');
  const auto = L.tracksOf(w, room.id)[0].automation.gain;
  close(L.valueAt(auto, 6), 1, 'the 8 s point at 6');
  close(sec(w, room, section), 4, 'section on the range end moves to its start');
  const loop = L.loopOf(M.roomOf(w, room.id));
  close(loop.start, 4, 'loop start'); close(loop.end, 8, 'loop end');
});

test('duplicate time repeats a range right after it', () => {
  const { w, room, b, m, section } = song();
  const made = A.duplicateTime(w, room.id, 4, 6);
  assert.ok(made.length >= 2, 'copies made');
  const midi = L.midiClipsOf(w, room.id).sort((x, y) => x.at - y.at);
  assert.equal(midi.length, 2);
  close(midi[1].at, 6, 'MIDI copy'); assert.equal(midi[1].notes.length, 2);
  close(L.clipsOf(w, room.id).find((c) => c.id === b.id).at, 8, 'track 1 clip after the range');
  const lane0 = L.clipsOf(w, room.id).filter((c) => c.lane === 0).sort((x, y) => x.at - y.at);
  // 1..4, 4..5 and its copy 6..7.
  assert.deepEqual(lane0.map((c) => Math.round(c.at)), [1, 4, 6]);
  const auto = L.tracksOf(w, room.id)[0].automation.gain;
  close(L.valueAt(auto, 6.0001), 0.5, 'the copy starts where the range did');
  close(L.valueAt(auto, 10), 1, 'the 8 s point at 10');
  close(sec(w, room, section), 8, 'section on the range end');
  assert.equal(L.sectionsOf(M.roomOf(w, room.id)).filter((x) => x.name === 'Bridge').length, 1, 'not copied: it is on the range end');
});

test('time edits move tempo changes and whole-bar time signatures, keeping the bars', () => {
  const { w, room } = song();
  L.addTempoPoint(w, room.id, 16, 90); // bar 5 at 90 bpm (8 s)
  L.setTimeSig(w, room.id, 6, 3);
  const map0 = L.tempoMapOf(M.roomOf(w, room.id));
  const before = L.timeAt(map0, 24);
  A.insertTime(w, room.id, 2, 4); // a bar at bar 2
  let t = L.tempoOf(M.roomOf(w, room.id));
  assert.deepEqual(t.points, [{ b: 20, bpm: 90 }]);
  assert.deepEqual(t.sigs, [{ bar: 7, beats: 3 }]);
  close(L.timeAt(L.tempoMapOf(M.roomOf(w, room.id)), 28), before + 2, 'later beats two seconds on');
  A.deleteTime(w, room.id, 2, 4);
  t = L.tempoOf(M.roomOf(w, room.id));
  assert.deepEqual(t.points, [{ b: 16, bpm: 90 }]);
  assert.deepEqual(t.sigs, [{ bar: 6, beats: 3 }]);
  // A ramp across an insert holds the tempo where it was, then ramps on.
  L.setTempoRamp(w, room.id, 0, true);
  const m1 = L.tempoMapOf(M.roomOf(w, room.id));
  const bpm4 = L.bpmAt(m1, 4), at12 = L.timeAt(m1, 12);
  A.insertTime(w, room.id, 4, 6);
  const m2 = L.tempoMapOf(M.roomOf(w, room.id));
  close(L.bpmAt(m2, 5), bpm4, 'held over the insert');
  // The inserted beats (the range's) at the tempo held there; then the ramp as before.
  const dB = L.beatAt(m1, 6) - L.beatAt(m1, 4);
  close(L.timeAt(m2, 12 + dB), at12 + (dB * 60) / bpm4, 'the ramp goes on as before');
});

test('crossfades: centred on where clips meet, equal power, as far as the audio reaches', () => {
  const clips = [
    { id: 'a', lane: 0, at: 0, offset: 0, len: 4, length: 10, fadeIn: 0, fadeOut: 0 },
    { id: 'b', lane: 0, at: 4, offset: 2, len: 2, length: 10, fadeIn: 0, fadeOut: 0, xfade: 1 },
    { id: 'c', lane: 1, at: 4, offset: 0, len: 2, length: 2, fadeIn: 0, fadeOut: 0, xfade: 1 },
  ];
  assert.equal(A.crossfadeNeighbours(clips).get('b').id, 'a');
  assert.ok(!A.crossfadeNeighbours(clips).has('c'), 'nothing meets it on its track');
  const x = A.crossfaded(clips);
  const b = x.get('b'), a = x.get('a');
  close(b.at, 3.5, 'b starts half a crossfade early'); close(b.offset, 1.5, 'from earlier audio');
  close(b.fadeIn, 1, 'fades in over the crossfade'); assert.ok(b.powerIn);
  close(a.len, 4.5, 'a runs on half a crossfade'); close(a.fadeOut, 1, 'and fades out'); assert.ok(a.powerOut);
  // b at the very start of its audio: it can't start early; the crossfade is the half after.
  const y = A.crossfaded([clips[0], { ...clips[1], offset: 0 }]);
  close(y.get('b').at, 4, 'no audio before'); close(y.get('b').fadeIn, 0.5, 'half');
  // An overlapping clip is cut to the crossfade.
  const z = A.crossfaded([{ ...clips[0], len: 6 }, clips[1]]);
  close(z.get('a').len, 4.5, 'cut at the crossfade end');
});

test('a MIDI clip\'s envelope takes the place of the track\'s automation while it plays', () => {
  const tempo = { bpm: 120, beats: 4, startOffset: 0 };
  const clip = { id: 'x', at: 2, len: 2, beatOffset: 0, midi: true, envelopes: { autoFilterCutoff: [[0, 200], [4, 2000]] } };
  const pts = A.playedAutomation([[0, 500], [10, 500]], 'autoFilterCutoff', [clip], tempo);
  close(L.valueAt(pts, 1), 500, 'before');
  assert.ok(Math.abs(L.valueAt(pts, 2.0001) - 200) < 0.2, 'the clip\'s at its start');
  close(L.valueAt(pts, 3), 1100, 'half way');
  close(L.valueAt(pts, 4.5), 500, 'back to the track after');
  assert.deepEqual(A.playedAutomation([[0, 1]], 'gain', [clip], tempo), [[0, 1]], 'other parameters as they were');
  // With no automation of its own, the clip's value stays after it.
  const only = A.playedAutomation([], 'autoFilterCutoff', [clip], tempo);
  close(L.valueAt(only, 3), 1100, 'its own');
});

test('consolidate merges MIDI clips into one; crop keeps what a clip shows', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'C' }, 1000);
  const x = L.addMidiClip(w, room.id, { lane: 0, at: 0, len: 2, notes: [{ p: 60, t: 0, d: 1, v: 90 }, { p: 61, t: 3, d: 1, v: 90 }] }, 1);
  const y = L.addMidiClip(w, room.id, { lane: 0, at: 4, len: 2, notes: [{ p: 64, t: 1, d: 1, v: 90 }] }, 2);
  const c = A.consolidateMidi(w, room.id, [x.id, y.id], 0, 6, 3);
  const all = L.midiClipsOf(w, room.id);
  assert.equal(all.length, 1);
  assert.equal(all[0].id, c.id);
  close(all[0].len, 6, 'spans the range');
  // The second clip starts at beat 8 (4 s): its note at its beat 1 lands on 9.
  assert.deepEqual(all[0].notes.map((n) => [n.p, n.t]), [[60, 0], [61, 3], [64, 9]]);
  const z = L.addMidiClip(w, room.id, { lane: 1, at: 0, len: 1, offset: 2, notes: [{ p: 1, t: 1, d: 1, v: 9 }, { p: 2, t: 2.5, d: 4, v: 9 }] }, 4);
  const cropped = A.cropMidi(w, z.id);
  assert.equal(cropped.offset, 0);
  assert.deepEqual(cropped.notes.map((n) => [n.p, n.t, n.d]), [[2, 0.5, 1.5]]);
});

test('reverse and crop an audio clip as new takes, envelopes following the audio', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'R' }, 1000);
  const i = M.makeItem(w, room.id, { kind: 'memo', media: 'm', mime: 'audio/wav', seconds: 10, at: 2, lane: 0 }, 1);
  L.trimClip(w, i.id, { start: 1, end: 4 });
  L.fadeClip(w, i.id, { fadeIn: 0.5, fadeOut: 0 });
  A.setClipEnvelope(w, i.id, 'gain', [[1, 0], [4, 1]]);
  A.reverseAudio(w, i.id, { media: 'mr', seconds: 10 });
  let c = L.clipsOf(w, room.id)[0];
  assert.equal(c.media, 'mr');
  close(c.offset, 6, 'trim mirrored'); close(c.len, 3, 'same length'); close(c.at, 2, 'same place');
  close(c.fadeOut, 0.5, 'fades swap');
  assert.deepEqual(c.envelopes.gain, [[6, 1], [9, 0]]);
  assert.equal(M.itemOf(w, i.id).takes.length, 2, 'the original take kept');
  A.cropAudio(w, i.id, { media: 'mc', seconds: 3 });
  c = L.clipsOf(w, room.id)[0];
  assert.equal(c.media, 'mc'); close(c.offset, 0, 'from its start'); close(c.len, 3, 'all of it');
  assert.deepEqual(c.envelopes.gain, [[0, 1], [3, 0]]);
  assert.deepEqual([...A.reversed(new Float32Array([1, 2, 3]))], [3, 2, 1]);
});

test('clip envelopes are kept on audio and MIDI clips and survive edits', () => {
  const w = M.emptyWorld();
  const room = M.makeRoom(w, { title: 'E' }, 1000);
  const m = L.addMidiClip(w, room.id, { lane: 0, at: 0, len: 2, notes: [] }, 1);
  A.setClipEnvelope(w, m.id, 'autoFilterCutoff', [[0, 100], [2, 900]]);
  L.updateMidi(w, m.id, { at: 1 });
  assert.deepEqual(L.midiClipsOf(w, room.id)[0].envelopes, { autoFilterCutoff: [[0, 100], [2, 900]] });
  A.setClipEnvelope(w, m.id, 'autoFilterCutoff', []);
  assert.equal(L.midiClipsOf(w, room.id)[0].envelopes, undefined);
  const i = M.makeItem(w, room.id, { kind: 'memo', media: 'x', mime: 'audio/wav', seconds: 4, at: 0, lane: 1 }, 2);
  A.setClipEnvelope(w, i.id, 'pan', [[0, -1], [2, 1], ['bad', 3]]);
  assert.deepEqual(L.clipsOf(w, room.id)[0].envelopes, { pan: [[0, -1], [2, 1]] });
  const c = L.clipsOf(w, room.id)[0];
  assert.deepEqual(A.clipEnvelopeFrames(c, 'pan', 48000), [[0, -1], [96000, 1]]);
  A.setCrossfade(w, i.id, 0.25);
  close(L.clipsOf(w, room.id)[0].xfade, 0.25, 'crossfade kept');
});

test('cut time keeps what it took out, and paste time puts it back', () => {
  const { w, room, b, m } = song();
  const snap = A.cutTime(w, room.id, 4, 6);
  close(snap.len, 2, 'two seconds'); close(snap.beats, 4, 'four beats');
  assert.equal(snap.midi.length, 1); assert.equal(snap.audio.length, 1);
  close(L.clipsOf(w, room.id).find((c) => c.id === b.id).at, 4, 'closed up');
  A.pasteTime(w, room.id, 4, snap);
  close(L.clipsOf(w, room.id).find((c) => c.id === b.id).at, 6, 'opened again');
  const midi = L.midiClipsOf(w, room.id);
  assert.equal(midi.length, 1); close(midi[0].at, 4, 'MIDI back'); assert.ok(midi[0].id !== m.id, 'a new clip');
  assert.equal(midi[0].notes.length, 2);
  const lane0 = L.clipsOf(w, room.id).filter((c) => c.lane === 0).sort((x, y) => x.at - y.at);
  assert.deepEqual(lane0.map((c) => [Math.round(c.at), Math.round(c.len)]), [[1, 3], [4, 1]]);
});

test('clip envelopes loop: unlinked lengths, slot frames, and envelopes moving with clips', () => {
  // A loop of 2 over 0..5: each time round starts again, with an exact jump.
  const pts = A.loopPoints([[0, 0], [1, 1]], 2, 0, 5);
  assert.equal(L.valueAt(pts, 0.5), 0.5);
  assert.equal(L.valueAt(pts, 2.5), 0.5);
  assert.equal(L.valueAt(pts, 4.5), 0.5);
  assert.equal(L.valueAt(pts, 1.5), 1);
  // A MIDI clip's unlinked envelope loops across it as track automation.
  const tempo = { bpm: 120, beats: 4, startOffset: 0 };
  const clip = { id: 'm', lane: 0, at: 0, len: 4, midi: true, beatOffset: 0, envLoop: 2, envelopes: { pan: [[0, -1], [1, 1]] } };
  const played = A.playedAutomation([], 'pan', [clip], tempo);
  assert.ok(Math.abs(L.valueAt(played, 0.25) - 0) < 1e-6, 'half a beat in');
  assert.ok(Math.abs(L.valueAt(played, 1.25) - 0) < 1e-6, 'again two beats on');
  // A slot's envelope in frames from its loop: MIDI beats, audio seconds of its recording.
  const midi = { kind: 'midi', loop: 4, envelopes: { pan: [[1, 0.5]] } };
  assert.deepEqual(A.slotEnvelopeFrames(midi, tempo, 48000), { list: [{ key: 'pan', points: [[24000, 0.5, 0]] }], loop: 0 });
  const audio = { kind: 'audio', offset: 1, warp: { on: false }, loop: 4, envLoop: 1, envelopes: { gain: [[1.5, 0.25]] } };
  assert.deepEqual(A.slotEnvelopeFrames(audio, tempo, 48000), { list: [{ key: 'gain', points: [[24000, 0.25, 0]] }], loop: 24000 });
  // Lock envelopes off: moving a clip takes its stretch of automation along.
  const tracks = [{ automation: { pan: [[0, 0], [1, 1], [2, 0]] } }, { automation: {} }];
  const moves = A.movedAutomation(tracks, [{ lane: 0, at: 0.5, len: 1 }], 2, 1);
  const to = moves.find(([lane]) => lane === 1)[2];
  assert.equal(L.valueAt(to, 3), 1, 'the peak went with the clip');
  const from = moves.find(([lane]) => lane === 0)[2];
  assert.equal(L.valueAt(from, 1), 0.5, 'the old place keeps a straight line across');
});
