import test from 'node:test';
import assert from 'node:assert/strict';
import { keyNote, notesFrom, createMidiInput } from './midi-input.js';

test('computer keys play from C', () => {
  assert.equal(keyNote('a', 60), 60);
  assert.equal(keyNote('W', 60), 61);
  assert.equal(keyNote('K', 48), 60);
  assert.equal(keyNote('Q', 60), null);
});

test('events become notes; held notes end at the stop; a repeat closes the last', () => {
  const notes = notesFrom([
    { p: 60, v: 100, t: 1 }, { p: 64, v: 90, t: 1.5 }, { p: 60, v: 0, t: 2 },
    { p: 67, v: 80, t: 2.5 }, { p: 67, v: 70, t: 3 },
  ], 1, 4);
  assert.deepEqual(notes, [
    { p: 60, t: 0, d: 1, v: 100 }, { p: 64, t: 0.5, d: 2.5, v: 90 },
    { p: 67, t: 1.5, d: 0.5, v: 80 }, { p: 67, t: 2, d: 1, v: 70 },
  ]);
});

test('live notes go to the target tracks and are recorded', () => {
  const sent = [];
  const engine = { noteOn: (l, p, v) => sent.push(['on', l, p, v]), noteOff: (l, p) => sent.push(['off', l, p]) };
  let t = 10;
  const m = createMidiInput({ engine, targets: () => [2, 3], now: () => t });
  m.setComputer(true);
  m.startRecording();
  assert.equal(m.key({ key: 'a' }, true), true);
  t = 10.5;
  m.key({ key: 'a' }, false);
  assert.deepEqual(sent.map((s) => s.slice(0, 3)), [['on', 2, 60], ['on', 3, 60], ['off', 2, 60], ['off', 3, 60]]);
  assert.equal(m.key({ key: 'a', ctrlKey: true }, true), false, 'shortcuts pass through');
  assert.deepEqual(m.stopRecording(10, 11), [{ p: 60, t: 0, d: 0.5, v: 100 }]);
  m.setComputer(false);
  assert.equal(m.key({ key: 'a' }, true), false);
});

test('desktop app: its own MIDI input plays; the page says where and records what it hears', async () => {
  const sent = [];
  const targetsSent = [];
  let native = true;
  const engine = {
    status: { midi: { devices: 2 } },
    nativeMidi: () => native,
    midiTargets: (t) => targetsSent.push(t),
    noteOn: (l, p) => sent.push(['on', l, p]),
    noteOff: (l, p) => sent.push(['off', l, p]),
  };
  let lanes = [1];
  const changes = [];
  const m = createMidiInput({ engine, targets: () => lanes, now: () => 0, onChange: (s) => changes.push(s.devices) });
  // Web MIDI is never asked for while the app has the keyboards.
  assert.equal(await m.connect(), null);
  assert.deepEqual(targetsSent, [[1]]);
  assert.deepEqual(changes, [2], 'its keyboards are shown');
  lanes = [1, 4];
  m.syncTargets();
  assert.deepEqual(targetsSent.at(-1), [1, 4]);
  // Notes it played are written down where they landed; nothing is sent back to the engine.
  m.startRecording();
  m.nativeNote(60, 100, 2.25);
  m.nativeNote(60, 0, 2.75);
  assert.deepEqual(m.stopRecording(2, 3), [{ p: 60, t: 0.25, d: 0.5, v: 100 }]);
  assert.deepEqual(sent, []);
  // Without the app's MIDI (the browser), nothing is sent to it.
  native = false;
  m.syncTargets();
  assert.equal(targetsSent.length, 2);
});

test('controllers go to the target tracks, the pedal comes up where it went down, and are recorded as lanes', () => {
  const sent = [];
  const engine = { control: (l, k, n, v) => sent.push([l, k, n, v]), noteOn: () => {}, noteOff: () => {} };
  let lanes = [2];
  let t = 4;
  const m = createMidiInput({ engine, targets: () => lanes, now: () => t });
  m.startRecording();
  m.message([0xb0, 64, 127]);
  lanes = [3];
  t = 4.5;
  m.message([0xb0, 64, 0]);
  m.message([0xe0, 0, 0]);
  m.message([0xd1, 64]);
  m.message([0xc0, 5]); // a program change: nothing
  assert.deepEqual(sent, [[2, 0, 64, 1], [3, 0, 64, 0], [2, 0, 64, 0], [3, 1, 0, -1], [3, 2, 0, 64 / 127]]);
  m.stopRecording(4, 5);
  assert.deepEqual(m.recordedLanes(4, 0.5), { cc64: [[0, 127], [1, 127], [1, 0]], bend: [[1, -8192]], press: [[1, 64]] });
});

test('mapping takes the notes and CCs it maps: they are not played', () => {
  const sent = [];
  const engine = { control: (...a) => sent.push(['cc', ...a]), noteOn: (...a) => sent.push(['on', ...a]), noteOff: (...a) => sent.push(['off', ...a]) };
  const offered = [];
  const m = createMidiInput({ engine, targets: () => [1], now: () => 0, onMessage: (x) => { offered.push(x); return x.number === 7 || x.number === 36; } });
  m.message([0xb2, 7, 127]);
  m.message([0xb2, 1, 0]);
  m.message([0x90, 36, 100]);
  m.message([0x90, 40, 100]);
  assert.deepEqual(offered.map((x) => [x.type, x.channel, x.number]), [['cc', 2, 7], ['cc', 2, 1], ['note', 0, 36], ['note', 0, 40]]);
  assert.deepEqual(sent.map((s) => s.slice(0, 3)), [['cc', 1, 0], ['on', 1, 40]]);
  // The desktop app: its controllers are offered too, and recorded unless mapped.
  m.startRecording();
  m.nativeControl({ channel: 0, kind: 0, number: 7, value: 1 });
  m.nativeControl({ channel: 0, kind: 0, number: 11, value: 1 });
  m.stopRecording(0, 1);
  assert.deepEqual(Object.keys(m.recordedLanes(0, 0.5)), ['cc11']);
});

test('bends read as -1..1 around the centre', async () => {
  const { bendValue, lanesFrom } = await import('./midi-input.js');
  assert.equal(bendValue(0, 64), 0);
  assert.equal(bendValue(0, 0), -1);
  assert.ok(Math.abs(bendValue(127, 127) - 1) < 2e-4);
  assert.deepEqual(lanesFrom([{ kind: 0, number: 1, value: 0.5, t: 0 }, { kind: 0, number: 1, value: 0.5, t: 1 }], 0, 1), { cc1: [[0, 64]] }, 'repeats are dropped');
});

test('capture takes the last stretch played, stopped or running, once', () => {
  let playing = false, t = 0, w = 0;
  const engine = { noteOn() {}, noteOff() {} };
  const m = createMidiInput({ engine, targets: () => [2], now: () => t, playing: () => playing, clock: () => w });
  assert.equal(m.capture(), null);
  m.noteOn(60, 100); w = 0.5; m.noteOff(60);
  playing = true;
  t = 4; w = 1; m.noteOn(62, 90); t = 4.5; w = 1.5; m.noteOff(62);
  const got = m.capture();
  assert.equal(got.playing, true);
  assert.deepEqual(got.events.map((e) => [e.p, e.v, e.t, e.lanes]), [[62, 90, 4, [2]], [62, 0, 4.5, [2]]]);
  // Taken, with what came before it.
  assert.equal(m.capture(), null);
  playing = false;
  w = 9; m.noteOn(60, 100); w = 9.5; m.noteOff(60);
  const stopped = m.capture();
  assert.equal(stopped.playing, false);
  assert.deepEqual(stopped.events.map((e) => [e.p, e.w]), [[60, 9], [60, 9.5]]);
  // What was recorded isn't captured again.
  m.startRecording(); m.noteOn(64, 100); m.noteOff(64); m.stopRecording(0, 10);
  assert.equal(m.capture(), null);
  assert.equal(m.recordedEvents().length, 2);
});

test('Capture MIDI\'s memory stays cheap once it is full', () => {
  // It keeps the last 4,096 note events: once full, trimming one at a time copied all of
  // them on every other note.
  const engine = { noteOn() {}, noteOff() {} };
  let w = 0;
  const m = createMidiInput({ engine, targets: () => [0], now: () => w, clock: () => w });
  const t0 = performance.now();
  for (let i = 0; i < 40_000; i++) {
    w += 0.01;
    m.message([0x90, 60 + (i % 12), 100]);
    m.message([0x80, 60 + (i % 12), 0]);
  }
  const ms = performance.now() - t0;
  assert.ok(ms < 150, `80,000 note events took ${ms.toFixed(0)} ms`);
  assert.ok(m.history.length <= 4096 && m.history.length >= 3072, `${m.history.length} kept`);
  assert.equal(m.history[m.history.length - 1].v, 0, 'the latest kept');
  // Ten minutes at most.
  w += 700;
  m.message([0x90, 60, 100]);
  assert.equal(m.history.length, 1);
});

test('a note\'s pressure is offered first (a grid controller\'s pad), else it presses the held note', () => {
  const sent = [];
  const engine = { noteOn: (l, p, v) => sent.push(['on', l, p]), noteOff() {}, control: (l, k, n, v) => sent.push(['control', l, k, n, v]) };
  const offered = [];
  let take = true;
  const m = createMidiInput({ engine, targets: () => [1], now: () => 0, onMessage: (x) => { offered.push(x); return x.type === 'pressure' && take; } });
  m.message([0x90, 60, 100], 'Keys');
  m.message([0xa0, 60, 64], 'Push');
  assert.deepEqual(offered.at(-1), { type: 'pressure', channel: 0, number: 60, value: 64 / 127, device: 'Push' });
  assert.ok(!sent.some((s) => s[0] === 'control'), 'taken: not played');
  take = false;
  m.message([0xa0, 60, 32], 'Keys');
  assert.deepEqual(sent.at(-1), ['control', 1, 5, 60, 32 / 127], 'not taken: the held note\'s pressure');
  m.expression('pressure', 60, 0.25);
  assert.deepEqual(sent.at(-1), ['control', 1, 5, 60, 0.25], 'and from the app (a pad\'s note)');
});
