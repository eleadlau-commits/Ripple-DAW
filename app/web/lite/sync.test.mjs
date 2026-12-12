// node --test app/web/lite/sync.test.mjs
// Sync settings and Link's news: Link Arrangement Sync puts the playhead where the session's
// arrangement is (bar 5 of a 4/4 song, or of one with a 7/8 bar on the way), before it starts.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createSync, syncSettings, locateTime, audioChoices, ARRANGE_NOTE, AUDIO_NAME } from './sync.js';
import * as L from '../../../core/lite.js';

test('the saved settings keep Arrangement Sync, off unless set', () => {
  const rest = { audioName: AUDIO_NAME, followChannel: 0 };
  assert.deepEqual(syncSettings(''), { clockDelay: 0, quantum: 4, arrange: false, ...rest });
  assert.deepEqual(syncSettings('{"quantum":8,"arrange":true}'), { clockDelay: 0, quantum: 8, arrange: true, ...rest });
  assert.equal(syncSettings('{"arrange":"yes"}').arrange, false);
});

test('a Link peer at bar 5 positions the song there, then starts it', () => {
  const tempo = { bpm: 120, beats: 4, startOffset: 0.5 };
  assert.equal(locateTime(tempo, 16), 8.5, 'bar 5 at 120, bar one half a second in');
  // A 7/8 bar 2 on the way: bar 5 is 4 + 3.5 + 4 + 4 = 15.5 beats in.
  assert.equal(locateTime({ ...tempo, sigs: [{ bar: 2, beats: 7, unit: 8 }, { bar: 3, beats: 4 }] }, 15.5), 8.25);
  const calls = [], sent = [];
  const stored = new Map();
  const ui = { playing: false };
  const song = { room: {}, tempo: () => tempo, followTempo: () => false, endFollow() {} };
  const engine = { status: {}, sync: (m) => sent.push(m), linkTempo() {} };
  const sync = createSync({
    engine, song, ui,
    playStop: () => { calls.push(['play']); ui.playing = !ui.playing; },
    seek: (t) => calls.push(['seek', t]),
    storage: { getItem: (k) => stored.get(k), setItem: (k, v) => stored.set(k, v) },
  });
  sync.setLink(true);
  // Arrangement Sync off: the place is not followed.
  sync.link({ type: 'link', locate: 16, playing: true });
  assert.deepEqual(calls, [['play']]);
  ui.playing = false;
  calls.length = 0;
  sync.setArrange(true);
  assert.equal(sent.at(-1).arrange, true, 'the desktop app is told');
  assert.equal(JSON.parse(stored.get('ripple.sync')).arrange, true, 'and it is kept');
  sync.link({ type: 'link', locate: 16, playing: true });
  assert.deepEqual(calls, [['seek', 8.5], ['play']], 'to bar 5 first, then playing');
  // A jump while playing.
  calls.length = 0;
  sync.link({ type: 'link', locate: 32 });
  assert.deepEqual(calls, [['seek', 16.5]]);
});

test('Arrangement Sync is labelled as working between copies of Ripple Workspace', () => {
  assert.match(ARRANGE_NOTE, /between copies of Ripple Workspace/);
  assert.match(ARRANGE_NOTE, /Live 13/);
});

test('Link Audio and the Tempo Follower: settings, messages and news', () => {
  assert.equal(syncSettings('{"audioName":"  Drums  "}').audioName, 'Drums');
  assert.equal(syncSettings('{"audioName":""}').audioName, AUDIO_NAME);
  assert.equal(syncSettings('{"followChannel":3}').followChannel, 3);
  assert.equal(syncSettings('{"followChannel":99}').followChannel, 7);
  assert.equal(syncSettings('{"followChannel":"2"}').followChannel, 0);
  assert.deepEqual(audioChoices([{ id: 'ab', name: 'Keys', inSession: true }, { id: 'cd', name: 'Far', inSession: false }]),
    [['', 'None'], ['ab', 'Keys'], ['cd', 'Far (other session)']]);
  const sent = [], follows = [], tempos = [];
  const stored = new Map();
  let ended = 0;
  const song = { room: {}, tempo: () => ({ bpm: 120 }), followTempo: (bpm, label) => { tempos.push([bpm, label]); return true; }, endFollow() { ended++; } };
  const engine = { status: { sync: { link: { audio: { channel: 4 } } } }, sync: (m) => sent.push(m), linkTempo() {}, tempoFollow: (c) => follows.push(c) };
  const sync = createSync({ engine, song, ui: { playing: false }, playStop() {}, seek() {}, storage: { getItem: (k) => stored.get(k), setItem: (k, v) => stored.set(k, v) } });
  sync.setAudioSend(true);
  sync.setAudioName('Guitar');
  sync.setAudioFrom('0011223344556677');
  assert.deepEqual(sent.at(-1).linkAudio, { send: true, name: 'Guitar', from: '0011223344556677' });
  assert.equal(JSON.parse(stored.get('ripple.sync')).audioName, 'Guitar', 'the name is kept');
  assert.equal(sync.audioChannel(), 4, 'the input Link Audio plays on');
  // The follower: its news moves the tempo only while it is on.
  sync.tempoFollow({ type: 'tempofollow', bpm: 123 });
  assert.deepEqual(tempos, []);
  sync.setFollowChannel(2);
  sync.setFollow(true);
  assert.deepEqual(follows, [2]);
  sync.tempoFollow({ type: 'tempofollow', bpm: 123 });
  assert.deepEqual(tempos, [[123, 'Tempo (Follower)']]);
  sync.setFollow(false);
  assert.deepEqual(follows, [2, null]);
  assert.equal(ended, 1, 'one step back to the tempo the song had');
});

test('a track can take Audio From Link Audio, which is no track route', () => {
  assert.deepEqual(L.inputOf({ from: 'link' }), { from: 'link', tap: 'mixer' });
  assert.deepEqual(L.audioFromLane({ from: 'link' }), [-1, 2]);
  assert.equal(L.inputOf({ from: 'elsewhere' }).from, null);
});
