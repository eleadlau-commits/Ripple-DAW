// The Session View's timing: where launches land, how far round a loop is, and the tracks'
// states as the playhead moves. node --test app/web/lite/session.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../../../core/lite.js';
import { nextBar, launchAt, phaseOf, nextLoop, emptyState, request, tick, jump, stopAll, anyActive, loopStart, seekTo, tickets } from './session.js';

const tempo = { bpm: 120, beats: 4, startOffset: 0 }; // a bar is 2 s: 96000 frames

test('launches land on the next bar while playing, now when stopped', () => {
  assert.equal(nextBar(0, tempo), 0);
  assert.equal(nextBar(1, tempo), 96000);
  assert.equal(nextBar(96000, tempo), 96000);
  assert.equal(nextBar(100000, { ...tempo, beats: 3 }), 144000);
  assert.equal(nextBar(10, { ...tempo, startOffset: 0.5 }), 24000, 'bars count from the song\'s start offset');
  assert.equal(launchAt(50000, { playing: true, tempo }), 96000);
  assert.equal(launchAt(50000.4, { playing: false, tempo }), 50000);
});

test('a bar past the loop\'s end lands on its last frame, as the loop comes round', () => {
  const loop = { start: 0, end: 150000 };
  assert.equal(launchAt(100000, { playing: true, tempo, loop }), 149999);
  assert.equal(launchAt(50000, { playing: true, tempo, loop }), 96000);
  assert.equal(launchAt(200000, { playing: true, tempo, loop }), 288000, 'past the loop it plays on');
});

test('progress round the loop and the next loop boundary', () => {
  assert.equal(phaseOf(1000, 400, 999), null);
  assert.equal(phaseOf(1000, 400, 1100), 0.25);
  assert.equal(phaseOf(1000, 400, 1500), 0.25);
  assert.equal(nextLoop(1000, 400, 1100), 1400);
  assert.equal(nextLoop(1000, 400, 500), 1000);
});

test('requests take over when the playhead reaches them; stops leave the track out of the arrangement', () => {
  const st = emptyState();
  assert.equal(anyActive(st), false);
  request(st, 2, 'a', 96000, 48000, 'x');
  assert.equal(tick(st, 95999), false);
  assert.equal(st.get(2).playing, null);
  assert.ok(st.get(2).queued);
  assert.equal(tick(st, 96000), true);
  assert.equal(st.get(2).playing.scene, 'a');
  assert.equal(st.get(2).active, true);
  // A newer request replaces the waiting one.
  request(st, 2, 'b', 192000);
  request(st, 2, null, 192000);
  jump(st, -96000, 100000);
  assert.equal(st.get(2).playing.at, 96000, 'the loop stays on the song across a jump');
  assert.equal(st.get(2).queued.at, 96000, 'the waiting request keeps its distance');
  tick(st, 96000);
  assert.equal(st.get(2).playing, null);
  assert.equal(anyActive(st), true, 'stopped, still in the session');
});

test('stopping the transport stops what plays', () => {
  const st = emptyState();
  request(st, 0, 'a', 0, 100);
  request(st, 1, 'a', 500, 100);
  tick(st, 10);
  assert.deepEqual(stopAll(st), [0]);
  assert.equal(st.get(0).playing, null);
  assert.ok(st.get(1).queued, 'a launch not yet made still waits');
});

test('loops stay on the song: a jump back before the launch counts the loop backwards', () => {
  assert.equal(loopStart(1000, 100, 1500), 1000);
  assert.equal(loopStart(1000, 100, 999), 900);
  assert.equal(loopStart(1000, 100, 900), 900);
  assert.equal(loopStart(1000, 300, 5), -200);
  const st = emptyState();
  request(st, 0, 'a', 96000, 48000);
  tick(st, 96000);
  jump(st, -90000, 10000);
  assert.equal(st.get(0).playing.at, 0, 'whole loops back from 96000, at or before 10000');
  assert.equal(phaseOf(st.get(0).playing.at, 48000, 10000), 10000 / 48000);
});

test('a seek quantises waiting launches again from the new position', () => {
  const tempo = { bpm: 120, beats: 4, startOffset: 0 }; // a bar is 96000 frames
  const st = emptyState();
  request(st, 0, 'a', 0, 96000, 'x', { id: 'clip' });
  tick(st, 0);
  request(st, 1, 'b', 50 * 96000, 96000, 'y', { id: 'b' });
  request(st, 2, null, 50 * 96000);
  const out = seekTo(st, 10.3 * 96000, { playing: true, tempo, loop: null });
  assert.deepEqual(out, [
    { lane: 1, clip: { id: 'b' }, at: 11 * 96000 },
    { lane: 2, clip: null, at: 11 * 96000 },
  ]);
  assert.equal(st.get(1).queued.at, 11 * 96000);
  assert.equal(st.get(0).playing.at, 0, 'the playing loop is not moved');
});

test('only the latest request for a track may send', async () => {
  const t = tickets();
  const sent = [];
  const launch = async (lane, name, wait) => {
    const n = t.take(lane);
    await new Promise((r) => setTimeout(r, wait));
    if (t.current(lane, n)) sent.push(name);
  };
  await Promise.all([launch(0, 'slow A', 30), launch(0, 'quick B', 1), launch(1, 'other track', 10)]);
  assert.deepEqual(sent, ['quick B', 'other track']);
  const n = t.take(3);
  t.cancelAll();
  assert.equal(t.current(3, n), false, 'cancelled (Back to Arrangement)');
  assert.equal(t.current(9, t.peek(9)), true);
});

test('launches wait for the next bar of the tempo map', () => {
  // 120 bpm for two bars (4 s), then 60 bpm in 3/4 from bar 3: bars start at 0, 2, 4, 7, 10 s.
  const tempo = L.tempoOf({ tempo: { bpm: 120, beats: 4, points: [{ b: 8, bpm: 60 }], sigs: [{ bar: 3, beats: 3 }] } });
  assert.equal(nextBar(1, tempo), 96000);
  assert.equal(nextBar(96000, tempo), 96000);
  assert.equal(nextBar(96001, tempo), 192000);
  assert.equal(nextBar(192001, tempo), 336000);
  assert.equal(nextBar(336001, tempo), 480000);
});
