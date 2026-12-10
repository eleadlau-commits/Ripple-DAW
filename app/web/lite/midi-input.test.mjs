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
