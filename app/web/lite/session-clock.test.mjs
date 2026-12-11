// The session view's side of the engine's clock: what the engine's tables take, its status
// read back into the page's state, and the session grids under a tempo map.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { recordEndAt, gridFrames, slotInfo, repeatQuant, stateFromView, phaseOfPlaying, FOLLOW_CODES } from './session.js';
import { sessionView } from './mixwasm.js';
import { timingMessage } from './song.js';

const tempo = { bpm: 120, beats: 4, startOffset: 0 };
// 120 for two bars, 60 from beat 8.
const mapped = { ...tempo, points: [{ b: 8, bpm: 60 }] };

test('slot recordings end on whole lines of the tempo map, and grids follow it', () => {
  assert.equal(recordEndAt(96000, 100000, '1', tempo), 192000);
  assert.equal(recordEndAt(96000, 96001, '1', tempo), 192000, 'at least one');
  assert.equal(recordEndAt(1000, 5000.4, 'none', tempo), 5000, 'no quantisation: now');
  // Begun on bar 2 (96000); bar 3 starts at 192000, bar 4 at 192000 + 192000.
  assert.equal(recordEndAt(96000, 200000, '1', mapped), 384000);
  assert.equal(recordEndAt(96000, 150000, '1', mapped), 192000);
  assert.equal(gridFrames('1', mapped, 0), 96000);
  assert.equal(gridFrames('1', mapped, 300000), 192000, 'at 60 bpm a bar lasts twice as long');
  assert.equal(gridFrames('1/4', tempo), 24000);
});

test('a slot goes to the engine with its follow action, legato and loop in beats', () => {
  const slot = { loop: 4, launch: { legato: true }, follow: { on: true, linked: false, times: 2, time: 6, a: 'jump', b: 'other', chanceA: 3, chanceB: 1, jumpA: 's3', jumpB: null } };
  assert.deepEqual(slotInfo(slot, ['s1', 's2', 's3']), {
    on: true, linked: false, times: 2, time: 6, a: FOLLOW_CODES.indexOf('jump'), b: FOLLOW_CODES.indexOf('other'),
    chanceA: 3, chanceB: 1, jumpA: 2, jumpB: null, legato: true, beats: 4,
  });
  assert.equal(FOLLOW_CODES.indexOf('next'), 4, 'as clock.rs numbers them');
  assert.deepEqual(repeatQuant('none'), [0, 0]);
  assert.deepEqual(repeatQuant('2'), [1, 2]);
  assert.deepEqual(repeatQuant('1/8T'), [2, 1 / 3]);
});

test('the engine status becomes the page state', () => {
  // flags: in the session, playing, waiting, auto, follow.
  const v = sessionView([1 | 2 | 4 | 16 | 32, 3, 1, 96000, 96000, 192000, 96000, 0, 288000]);
  assert.deepEqual(v.playing, { scene: 1, base: 96000, start: 96000, loopStart: 192000, loopLen: 96000 });
  assert.deepEqual(v.next, { scene: 0, stop: false, at: 288000, auto: true, follow: true });
  assert.equal(v.launches, 3);
  const s = stateFromView(v, ['a', 'b']);
  assert.equal(s.active, true);
  assert.equal(s.playing.scene, 'b');
  assert.equal(s.queued.scene, 'a');
  assert.equal(s.queued.auto, true);
  assert.equal(phaseOfPlaying(s.playing, 240000), 0.5, 'from the time round the engine is in');
  // A clip of its own (no row) keeps the scene the page launched it as.
  const own = sessionView([1 | 2, 1, -1, 0, 0, 0, 48000, -1, 0]);
  const was = { playing: { scene: 'x', start: 0, at: 0, len: 48000, clip: { len: 48000 } } };
  assert.equal(stateFromView(own, ['a'], was).playing.scene, 'x');
  assert.deepEqual(stateFromView(own, ['a'], was).playing.clip, { len: 48000 });
  // A stop waiting.
  const stop = stateFromView(sessionView([1 | 2 | 4 | 8, 2, 0, 0, 0, 0, 1, -1, 5000]), ['a']);
  assert.equal(stop.queued.scene, null);
});

test('the tempo goes to the engine all at once', () => {
  assert.deepEqual(timingMessage(tempo), { bpm: 120, beats: 4, unit: 4, offset: 0, points: [], meters: [] });
  const m = timingMessage({ ...mapped, sigs: [{ bar: 3, beats: 3 }] });
  assert.deepEqual(m.points, [[0, 120, 0], [8, 60, 0]]);
  // Meters as [bar, beats, unit]: quarter-note meters as before, 7/8 with its eighths.
  assert.deepEqual(m.meters, [[0, 4, 4], [2, 3, 4]]);
  const e = timingMessage({ ...mapped, unit: 8, beats: 7, sigs: [{ bar: 3, beats: 5, unit: 16 }] });
  assert.equal(e.unit, 8);
  assert.deepEqual(e.meters, [[0, 7, 8], [2, 5, 16]]);
});
