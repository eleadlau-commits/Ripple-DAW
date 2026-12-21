// The interface's inputs by name on the track header and in Audio From (gaps-found 7).
import test from 'node:test';
import assert from 'node:assert/strict';
import { interfaceInputs, inputKey, parseInputKey, interfaceInputName, inputPresent, recordSourceName, inputChoices } from './inputs.js';

const native = { native: true, status: { audio: { inputs: { device: 'Focusrite', channels: 2, list: [
  { channel: 0, stereo: false, name: 'Focusrite In 1' }, { channel: 1, stereo: false, name: 'Focusrite In 2' }, { channel: 0, stereo: true, name: 'Focusrite In 1+2' },
] } } } };

test('the desktop app names the inputs; the browser counts its own', () => {
  assert.deepEqual(inputChoices(interfaceInputs(native)), [['in:0', 'Focusrite In 1'], ['in:1', 'Focusrite In 2'], ['in:0:2', 'Focusrite In 1+2']]);
  assert.deepEqual(inputChoices(interfaceInputs({ status: {}, input: { channels: 1 } })), [['in:0', 'In 1']]);
  assert.deepEqual(inputChoices(interfaceInputs({ status: {} })).map(([, n]) => n), ['In 1', 'In 2', 'In 1+2']);
});

test('menu values go both ways', () => {
  for (const i of [{ channel: 0, stereo: false }, { channel: 2, stereo: true }]) assert.deepEqual(parseInputKey(inputKey(i)), i);
  assert.equal(parseInputKey('3'), null);
  assert.equal(parseInputKey(null), null);
});

test("a track's input by name, and one the interface hasn't got", () => {
  const ins = interfaceInputs(native);
  assert.equal(interfaceInputName({ from: null, tap: 'mixer' }, ins), 'Focusrite In 1');
  assert.equal(interfaceInputName({ from: null, channel: 0, stereo: true }, ins), 'Focusrite In 1+2');
  assert.equal(interfaceInputName({ from: null, channel: 4 }, ins), 'In 5 (not on the interface)');
  assert.equal(inputPresent({ from: null, channel: 1 }, ins), true);
  assert.equal(inputPresent({ from: null, channel: 1, stereo: true }, ins), false);
  const none = interfaceInputs({ native: true, status: { audio: { inputs: { channels: 0, list: [] } } } });
  assert.equal(interfaceInputName({ from: null }, none), 'No inputs open');
});

test('what a track records, for its header', () => {
  const tracks = [{ lane: 0, name: 'Bass' }, { lane: 1, name: 'Vox' }];
  assert.equal(recordSourceName({ input: { from: null, channel: 1 } }, tracks, native), 'Focusrite In 2');
  assert.equal(recordSourceName({ input: { from: 0 } }, tracks, native), '1 Bass');
  assert.equal(recordSourceName({ input: { from: 'master' } }, tracks, native), 'Resampling');
  assert.equal(recordSourceName({ input: { from: 'link' } }, tracks, native), 'Link Audio');
  assert.equal(recordSourceName({ input: { from: 1000 } }, tracks, native, [{ lane: 1000, key: 'A', name: 'Reverb' }]), 'A Reverb');
});
