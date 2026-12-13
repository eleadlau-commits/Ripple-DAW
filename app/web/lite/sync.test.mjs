// node --test app/web/lite/sync.test.mjs
// Sync settings and Link's news: Link Arrangement Sync puts the playhead where the session's
// arrangement is (bar 5 of a 4/4 song, or of one with a 7/8 bar on the way), before it starts.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createSync, syncSettings, locateTime, audioChoices, ARRANGE_NOTE, FOLLOW_NOTE, AUDIO_NAME } from './sync.js';
import * as L from '../../../core/lite.js';

test('the saved settings keep Arrangement Sync, off unless set', () => {
  const rest = { startStop: true, followOnly: false, audioName: AUDIO_NAME, followChannel: 0 };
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

// A pretend song for Link's tempo: followTempo as song.js's (no undo steps; flattens the tempo).
function linkRig({ peers = 0, room = 'a' } = {}) {
  const sent = [], linked = [], calls = [], stored = new Map();
  const ui = { playing: false };
  const song = {
    room: { id: room }, t: { bpm: 120 }, held: false,
    tempo() { return this.t; },
    followTempo(bpm) { if (this.held) return false; this.t = { bpm: Math.round(bpm * 1000) / 1000 }; return true; },
    endFollow() {},
  };
  const engine = { status: { sync: { link: { peers } } }, sync: (m) => sent.push(m), linkTempo: (b) => linked.push(b) };
  const sync = createSync({
    engine, song, ui,
    playStop: () => { calls.push('play'); ui.playing = !ui.playing; },
    seek: () => {},
    storage: { getItem: (k) => stored.get(k), setItem: (k, v) => stored.set(k, v) },
  });
  return { sync, song, engine, sent, linked, calls, stored, ui };
}

test('Start Stop Sync and Follow Only: kept, and sent to the desktop app', () => {
  assert.equal(syncSettings('{"startStop":false}').startStop, false);
  assert.equal(syncSettings('{"startStop":0}').startStop, true, 'on unless set off');
  assert.equal(syncSettings('{"followOnly":true}').followOnly, true);
  assert.equal(syncSettings('{"followOnly":1}').followOnly, false);
  const { sync, sent, stored } = linkRig();
  sync.setStartStop(false);
  assert.equal(sent.at(-1).startStop, false, 'Tempo Only');
  sync.setArrange(true);
  assert.equal(sent.at(-1).startStop, true, 'Arrangement Sync shares starts and stops too');
  sync.setArrange(false);
  sync.setFollowOnly(true);
  assert.deepEqual([sent.at(-1).startStop, sent.at(-1).followOnly], [false, true]);
  assert.deepEqual(JSON.parse(stored.get('ripple.sync')), { ...JSON.parse(stored.get('ripple.sync')), startStop: false, followOnly: true, arrange: false });
  assert.equal(sync.following(), false, 'not while Link is off');
  sync.setLink(true);
  assert.equal(sync.following(), true);
  assert.match(FOLLOW_NOTE, /never changes/);
});

test('Follow Only: the session sets the tempo; the song\'s own is never sent', () => {
  const { sync, song, linked } = linkRig({ peers: 1 });
  sync.setLink(true);
  assert.deepEqual(linked, [120]);
  sync.setFollowOnly(true);
  sync.link({ type: 'link', bpm: 131.00007 });
  sync.frame();
  assert.equal(song.tempo().bpm, 131);
  // An edit to the tempo (the field, the tempo lane) goes back to the session's, unsent.
  song.t = { bpm: 90, points: [{ b: 4, bpm: 100 }] };
  sync.frame();
  assert.deepEqual(song.tempo(), { bpm: 131 });
  assert.deepEqual(linked, [120]);
  // Held while recording: tried again, still unsent.
  song.held = true;
  song.t = { bpm: 95 };
  sync.frame();
  sync.frame();
  assert.deepEqual(linked, [120]);
  song.held = false;
  sync.frame();
  assert.equal(song.tempo().bpm, 131);
  // Follow Only off: the song leads again.
  sync.setFollowOnly(false);
  song.t = { bpm: 100 };
  sync.frame();
  assert.deepEqual(linked, [120, 100]);
});

test('TEMPO-3: a song opened while others are in the session takes its tempo', () => {
  const { sync, song, linked, engine } = linkRig({ peers: 1 });
  sync.setLink(true);
  sync.link({ type: 'link', bpm: 128 });
  sync.frame();
  assert.equal(song.tempo().bpm, 128);
  // Another song, at 90: the session keeps 128, and the song follows it.
  song.room = { id: 'b' };
  song.t = { bpm: 90 };
  sync.frame();
  assert.equal(song.tempo().bpm, 128);
  assert.deepEqual(linked, [120]);
  // The user's tempo change after it still goes to the session.
  song.t = { bpm: 140 };
  sync.frame();
  assert.deepEqual(linked, [120, 140]);
  // Alone in the session (TEMPO-5's side): a song opened leads with its own tempo.
  engine.status.sync.link.peers = 0;
  song.room = { id: 'c' };
  song.t = { bpm: 77 };
  sync.frame();
  assert.deepEqual(linked, [120, 140, 77]);
});
