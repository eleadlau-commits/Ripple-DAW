// node --test app/web/lite/sync.test.mjs
// Sync settings and Link's news: Link Arrangement Sync puts the playhead where the session's
// arrangement is (bar 5 of a 4/4 song, or of one with a 7/8 bar on the way), before it starts.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createSync, syncSettings, locateTime } from './sync.js';

test('the saved settings keep Arrangement Sync, off unless set', () => {
  assert.deepEqual(syncSettings(''), { clockDelay: 0, quantum: 4, arrange: false });
  assert.deepEqual(syncSettings('{"quantum":8,"arrange":true}'), { clockDelay: 0, quantum: 8, arrange: true });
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
