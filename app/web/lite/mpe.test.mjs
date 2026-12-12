// node --test app/web/lite/mpe.test.mjs
// MPE input (mpe.js): channels to notes' own expression, and recorded expression into notes.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createMpe, attachExpression, thin, exprInBeats, MEMBER_BEND } from './mpe.js';
import * as L from '../../../core/lite.js';

const run = (m, msgs, on = true, dev = 'X') => msgs.flatMap((b) => m.feed(dev, b, on));

test('member channels are their notes\' own; the master channel is the whole track', () => {
  const m = createMpe();
  const out = run(m, [[0x91, 60, 100], [0x92, 64, 100], [0xe1, 0, 96], [0xe0, 0, 96], [0xb2, 74, 127], [0xb0, 74, 127]]);
  assert.deepEqual(out.filter((a) => a.type === 'expr'), [
    { type: 'expr', key: 'bend', p: 60, value: 0.5 * MEMBER_BEND, channel: 1, id: 2 },
    { type: 'expr', key: 'slide', p: 64, value: 1, channel: 2, id: 3 },
  ]);
  assert.deepEqual(out.filter((a) => a.type === 'control').map((a) => [a.kind, a.number, a.channel]), [[1, 0, 0], [0, 74, 0]]);
});

test('a bend, slide or press before the note-on is heard on it; a note-off ends its expression', () => {
  const m = createMpe();
  const out = run(m, [[0xe3, 0, 32], [0xd3, 127], [0x93, 50, 100], [0x83, 50, 0], [0xd3, 0]]);
  assert.deepEqual(out.filter((a) => a.type === 'expr').map((a) => [a.key, a.p, a.value]), [['bend', 50, -0.5 * MEMBER_BEND], ['pressure', 50, 1]]);
});

test('the configuration message switches MPE on for that device only, and sets the zone; RPN 0 the range', () => {
  const m = createMpe();
  run(m, [[0xb0, 101, 0], [0xb0, 100, 6], [0xb0, 6, 3]], false, 'Linn');
  assert.ok(m.active('Linn') && !m.active('Keys'));
  assert.deepEqual(m.configured(), ['Linn']);
  // Channel 5 is past the 3 members: the whole track's.
  assert.equal(run(m, [[0x94, 60, 100], [0xe4, 0, 96]], false, 'Linn')[1].type, 'control');
  const out = run(m, [[0xb1, 101, 0], [0xb1, 100, 0], [0xb1, 6, 12], [0x91, 62, 100], [0xe1, 0, 96]], false, 'Linn');
  assert.deepEqual(out.filter((a) => a.type !== 'note'), [{ type: 'expr', key: 'bend', p: 62, value: 6, channel: 1, id: 2 }], 'RPN messages are not played');
  // The same messages from a device that didn't configure itself, with MPE off: as before.
  assert.equal(run(createMpe(), [[0x91, 62, 100], [0xe1, 0, 96]], false)[1].type, 'control');
});

test('poly aftertouch is a note\'s pressure, MPE or not', () => {
  assert.deepEqual(run(createMpe(), [[0xa5, 61, 127]], false), [{ type: 'expr', key: 'pressure', p: 61, value: 1, channel: 5, id: 0 }]);
});

test('recorded expression attaches to the note of its pitch it was played in, from its start', () => {
  const notes = [{ p: 60, t: 1, d: 1, v: 100 }, { p: 60, t: 3, d: 1, v: 100 }, { p: 64, t: 1, d: 2, v: 90 }];
  const ev = [{ key: 'bend', p: 60, value: 0, t: 1 }, { key: 'bend', p: 60, value: 1, t: 1.5 }, { key: 'bend', p: 60, value: -2, t: 3.25 }, { key: 'pressure', p: 64, value: 0.5, t: 2 }, { key: 'bend', p: 61, value: 3, t: 1.2 }];
  const out = attachExpression(notes, ev);
  assert.deepEqual(out[0].x, { bend: [[0, 0], [0.5, 1]] });
  assert.deepEqual(out[1].x, { bend: [[0.25, -2]] });
  assert.deepEqual(out[2].x, { pressure: [[1, 0.5]] });
  // Into beats (0.5 s a beat) as the song keeps them.
  assert.deepEqual(exprInBeats(out[0], (s) => s * 2), { bend: [[0, 0], [1, 1]] });
  assert.deepEqual(L.noteOf({ ...out[0], ...exprInBeats(out[0], (s) => s * 2) }).bend, [[0, 0], [1, 1]]);
});

test('a dense stream thins to what the song keeps: runs collapse, at most 512 points', () => {
  const flat = Array.from({ length: 100 }, (_, i) => [i / 100, 0.5]);
  assert.deepEqual(thin(flat), [[0, 0.5], [0.99, 0.5]]);
  const ramp = Array.from({ length: 5000 }, (_, i) => [i / 1000, i / 5000]);
  const t = thin(ramp);
  assert.ok(t.length <= 512 && t.length > 400);
  assert.deepEqual(t[0], ramp[0]);
  assert.deepEqual(t.at(-1), ramp.at(-1));
});

// ---- M22: a note is (channel, pitch) from input to voice (M21 referee bug 3) ----

test('two fingers on one pitch on channels 4 and 5 are two notes: each is bent and ended by its own channel', async () => {
  const { createMidiInput } = await import('./midi-input.js');
  const calls = [];
  const engine = {
    noteOn: (lane, p, v, id) => calls.push(['on', lane, p, id]),
    noteOff: (lane, p, id) => calls.push(['off', lane, p, id]),
    control: (lane, kind, p, value, id) => calls.push(['expr', lane, kind, p, value, id]),
  };
  const input = createMidiInput({ engine, targets: () => [3], now: () => 0 });
  input.setMpe(true);
  // The referee's repro: 93 43 64, 94 43 64 (p67 on ch 4 and ch 5), then 84 43 00.
  input.message([0x93, 67, 100], 'Linn');
  input.message([0x94, 67, 100], 'Linn');
  input.message([0xe3, 0, 96], 'Linn'); // ch 4 bends up
  input.message([0x84, 67, 0], 'Linn'); // ch 5 lifts
  input.message([0xe4, 0, 32], 'Linn'); // ch 5 bends: its note is gone, nothing moves
  input.message([0x83, 67, 0], 'Linn');
  assert.deepEqual(calls, [
    ['on', 3, 67, 4],
    ['on', 3, 67, 5],
    ['expr', 3, 3, 67, 0.5 * MEMBER_BEND, 4],
    ['off', 3, 67, 5],
    ['off', 3, 67, 4],
  ]);
  // Recorded: two notes, each with its own bend; the id stays out of the song's notes.
  const rec = createMidiInput({ engine, targets: () => [3], now: () => t });
  let t = 0;
  rec.setMpe(true);
  rec.startRecording();
  rec.message([0x93, 67, 100], 'Linn');
  t = 0.5; rec.message([0x94, 67, 100], 'Linn');
  t = 0.75; rec.message([0xe3, 0, 96], 'Linn');
  t = 1; rec.message([0x84, 67, 0], 'Linn');
  t = 2; rec.message([0x83, 67, 0], 'Linn');
  const notes = rec.stopRecording(0, 3);
  assert.deepEqual(notes.map((n) => [n.p, n.t, n.d, !!n.x, 'id' in n]), [[67, 0, 2, true, false], [67, 0.5, 0.5, false, false]]);
  assert.deepEqual(notes[0].x.bend, [[0.75, 0.5 * MEMBER_BEND]]);
});
