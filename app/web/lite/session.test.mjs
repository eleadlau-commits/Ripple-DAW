// The Session View's timing: where launches land, how far round a loop is, and the tracks'
// states as the playhead moves. node --test app/web/lite/session.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { nextBar, launchAt, phaseOf, nextLoop, emptyState, request, tick, jump, stopAll, anyActive } from './session.js';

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
  jump(st, -96000);
  assert.equal(st.get(2).playing.at, 0, 'the loop keeps its place across a jump');
  tick(st, 192000);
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
