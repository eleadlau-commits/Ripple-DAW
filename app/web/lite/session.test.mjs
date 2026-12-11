// The Session View's timing: where launches land, how far round a loop is, and the tracks'
// states as the playhead moves. node --test app/web/lite/session.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { nextBar, launchAt, phaseOf, nextLoop, emptyState, request, tick, jump, stopAll, anyActive, loopStart, seekTo, tickets, gridFrames, nextGrid, quantOf, followFrames, pickFollow, followTarget, recordEnd, cutTakes, arranger, fmtBBS, parseBBS } from './session.js';
import * as L from '../../../core/lite.js';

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

test('launch quantisation: bars, note values, triplets, none, and the clip\'s own over the global one', () => {
  assert.equal(gridFrames('1', tempo), 96000);
  assert.equal(gridFrames('2', tempo), 192000);
  assert.equal(gridFrames('1/4', tempo), 24000);
  assert.equal(gridFrames('1/8T', tempo), 8000);
  assert.equal(gridFrames('none', tempo), null);
  assert.equal(launchAt(50000, { playing: true, tempo, quant: '1/4' }), 72000);
  assert.equal(launchAt(50000, { playing: true, tempo, quant: '2' }), 192000);
  assert.equal(launchAt(50000, { playing: true, tempo, quant: '1/16' }), 54000);
  assert.equal(launchAt(50000.6, { playing: true, tempo, quant: 'none' }), 50001, 'none: now');
  assert.equal(launchAt(50000, { playing: true, tempo, quant: '1/8T' }), 56000, 'eighth triplets: 8000 frames');
  assert.equal(nextGrid(10, 24000, { ...tempo, startOffset: 0.25 }), 12000, 'from the start offset');
  assert.equal(quantOf({ launch: { quant: 'global' } }, '1/2'), '1/2');
  assert.equal(quantOf({ launch: { quant: '4' } }, '1/2'), '4');
  assert.equal(quantOf(null, '1'), '1');
});

test('follow actions: when, which (by chance), and where to', () => {
  const f = L.followOf({ on: true, linked: true, times: 2, a: 'next', b: 'stop', chanceA: 75, chanceB: 25 });
  assert.equal(followFrames(f, 48000, tempo), 96000, 'linked: twice round a 1 s loop');
  assert.equal(followFrames({ ...f, linked: false, time: 6 }, 48000, tempo), 144000, 'unlinked: 6 beats at 120 bpm');
  // Under a tempo map: 60 bpm from bar 2 (beat 4). A clip starting on bar 2 follows 4 beats
  // later at 60 bpm (4 s), not at the song's first tempo (2 s); one starting on beat 2 has
  // 2 beats at 120 then 2 at 60.
  const mapped = { ...tempo, points: [{ b: 4, bpm: 60 }] };
  assert.equal(followFrames({ ...f, linked: false, time: 4 }, 48000, mapped, 96000), 192000);
  assert.equal(followFrames({ ...f, linked: false, time: 4 }, 48000, mapped, 48000), 48000 + 96000);
  assert.equal(followFrames(f, 48000, mapped, 96000), 96000, 'linked: still its loops');
  assert.deepEqual(pickFollow(f, 0.74), { action: 'next', jump: null });
  assert.deepEqual(pickFollow(f, 0.76), { action: 'stop', jump: null });
  assert.equal(pickFollow({ ...f, on: false }, 0), null);
  assert.equal(pickFollow({ ...f, chanceA: 0, chanceB: 0 }, 0), null);
  assert.equal(pickFollow({ ...f, a: 'none', chanceB: 0 }, 0.1), null, 'no action');
  assert.deepEqual(pickFollow(L.followOf({ on: true, a: 'jump', jumpA: 's3' }), 0.5), { action: 'jump', jump: 's3' });
  const order = ['s1', 's2', 's3', 's4', 's5'];
  const filled = new Set(['s1', 's2', 's4']); // s3 and s5 are empty
  assert.equal(followTarget('next', null, order, filled, 's2'), 's4', 'empty slots are skipped');
  assert.equal(followTarget('next', null, order, filled, 's4'), 's1', 'round from the last');
  assert.equal(followTarget('previous', null, order, filled, 's1'), 's4', 'round from the first');
  assert.equal(followTarget('first', null, order, filled, 's4'), 's1');
  assert.equal(followTarget('last', null, order, filled, 's1'), 's4');
  assert.equal(followTarget('again', null, order, filled, 's2'), 's2');
  assert.equal(followTarget('stop', null, order, filled, 's2'), null);
  assert.equal(followTarget('any', null, order, filled, 's2', 0.99), 's4');
  assert.equal(followTarget('any', null, order, filled, 's2', 0), 's1');
  assert.equal(followTarget('other', null, order, filled, 's1', 0), 's2');
  assert.equal(followTarget('other', null, order, filled, 's1', 0.99), 's4');
  assert.equal(followTarget('other', null, order, new Set(['s1']), 's1', 0.5), 's1', 'no other: again');
  assert.equal(followTarget('jump', 's4', order, filled, 's1'), 's4');
  assert.equal(followTarget('jump', 's3', order, filled, 's1'), null, 'a jump to an empty slot stops');
  assert.equal(followTarget('jump', null, order, filled, 's1'), undefined);
  assert.equal(followTarget('none', null, order, filled, 's1'), undefined);
});

test('a follow action is sent for its frame and lands there; the next follows from that frame', () => {
  // Clip A (1 bar) launched on bar 1 with "Next after 2 times round": B is due on bar 3, sent
  // ahead of time and kept as an automatic request (not shown as waiting).
  const st = emptyState();
  const bar = 96000;
  const starts = [];
  request(st, 0, 'A', bar, bar, 'a');
  const f = L.followOf({ on: true, times: 2, a: 'next' });
  const order = ['A', 'B'];
  const done = (lane, was, now, at) => {
    starts.push([now?.scene, at]);
    const target = followTarget(pickFollow(f, 0).action, null, order, new Set(order), now.scene);
    request(st, lane, target, Math.round(now.start + followFrames(f, now.len, tempo)), bar, target, null, { auto: true, follow: true });
  };
  tick(st, bar, done);
  assert.equal(st.get(0).queued.at, 3 * bar);
  assert.equal(st.get(0).queued.auto, true);
  tick(st, 3 * bar - 1, done);
  assert.equal(st.get(0).playing.scene, 'A', 'not before its frame');
  tick(st, 3 * bar, done);
  tick(st, 5 * bar, done);
  assert.deepEqual(starts, [['A', bar], ['B', 3 * bar], ['A', 5 * bar]]);
});

test('legato: a request with a base plays from where that loop has got to', () => {
  const st = emptyState();
  request(st, 1, 'b', 96000, 48000, 'x', null, { base: 30000 });
  tick(st, 96000);
  const p = st.get(1).playing;
  assert.equal(p.at, 30000, 'the loop counts from the base');
  assert.equal(p.start, 96000, 'it started on its frame');
  assert.equal(phaseOf(p.at, p.len, 96000), 0.375);
});

test('a seek quantises waiting launches again by their own quantisation; a follow action keeps the time it had left', () => {
  const st = emptyState();
  request(st, 0, 'a', 96000, 0, '', { len: 1 });
  request(st, 1, 'b', 120000, 0, '', { len: 2 }, { follow: true, auto: true });
  const out = seekTo(st, 300000, { playing: true, tempo, quantOf: (lane) => (lane === 0 ? '1/4' : '1') }, 100000);
  assert.deepEqual(out.map((r) => [r.lane, r.at]), [[0, 312000], [1, 320000]]);
});

test('slot recordings end on a whole number of lines from their start, and are cut from the takes', () => {
  assert.equal(recordEnd(96000, 100000, 96000), 192000);
  assert.equal(recordEnd(96000, 192000, 96000), 192000);
  assert.equal(recordEnd(96000, 200000, 96000), 288000);
  assert.equal(recordEnd(96000, 96001, 96000), 192000, 'at least one');
  assert.equal(recordEnd(1000, 5000.4, null), 5000, 'no quantisation: now');
  const take = (track, start, n, v) => ({ track, start, left: new Float32Array(n).fill(v), right: new Float32Array(n).fill(-v) });
  const { left, right } = cutTakes([take(2, 90, 20, 1), take(2, 110, 5, 2), take(3, 100, 50, 9)], 2, 100, 120);
  assert.deepEqual([...left], [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 0, 0, 0, 0, 0], 'stitched, silence after');
  assert.equal(right[0], -1);
});

test('recording the session into the arrangement keeps each track\'s pieces', () => {
  const a = arranger();
  a.play(0, { scene: 's1', base: 100 }, 100);
  a.play(1, { scene: 's2', base: 50 }, 120);
  a.play(0, { scene: 's3', base: 300 }, 300);
  a.stop(1, 400);
  a.play(1, null, 410);
  a.closeAll(500);
  assert.deepEqual(a.done.map((d) => [d.lane, d.scene, d.at, d.base, d.end]), [[0, 's1', 100, 100, 300], [1, 's2', 120, 50, 400], [0, 's3', 300, 300, 500]]);
});

test('lengths read and written as bars.beats.sixteenths', () => {
  assert.equal(fmtBBS(4, 4), '1.0.0');
  assert.equal(fmtBBS(6.25, 4), '1.2.1');
  assert.equal(fmtBBS(0.5, 3), '0.0.2');
  assert.equal(parseBBS('1.2.1', 4), 6.25);
  assert.equal(parseBBS('2', 3), 6);
  assert.equal(parseBBS(' 0.3 ', 4), 3);
  assert.equal(parseBBS('x', 4), null);
});

test('launch quantisation follows the tempo map: bars with their meters, beats through ramps', () => {
  // 120 bpm for two bars (4 s), then 60 bpm in 3/4 from bar 3: bars start at 0, 2, 4, 7, 10 s.
  const tm = L.tempoOf({ tempo: { bpm: 120, beats: 4, points: [{ b: 8, bpm: 60 }], sigs: [{ bar: 3, beats: 3 }] } });
  assert.equal(launchAt(1, { playing: true, tempo: tm, quant: '1' }), 96000);
  assert.equal(launchAt(192001, { playing: true, tempo: tm, quant: '1' }), 336000, 'a 3/4 bar at 60 bpm');
  assert.equal(launchAt(100000, { playing: true, tempo: tm, quant: '2' }), 192000, 'every second bar');
  assert.equal(launchAt(192001, { playing: true, tempo: tm, quant: '1/4' }), 240000, 'a beat at 60 bpm');
  assert.equal(launchAt(1000, { playing: true, tempo: tm, quant: '1/4' }), 24000, 'a beat at 120 bpm');
  assert.equal(launchAt(1000, { playing: true, tempo: tm, quant: 'none' }), 1000);
});
