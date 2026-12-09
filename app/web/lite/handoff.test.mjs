import test from 'node:test';
import assert from 'node:assert/strict';
import { trusted, songOf, listen, READY, SONG } from './handoff.js';

test('only Flowstate, this site and this machine are trusted', () => {
  assert.ok(trusted('https://eleadlau-commits.github.io', 'https://x.example'));
  assert.ok(trusted('https://x.example', 'https://x.example'));
  assert.ok(trusted('http://localhost:8000', 'https://x.example'));
  assert.ok(trusted('http://127.0.0.1:8765', 'https://x.example'));
  assert.ok(!trusted('https://evil.example', 'https://x.example'));
  assert.ok(!trusted('https://localhost.evil.example', 'https://x.example'));
  assert.ok(!trusted('null', 'https://x.example'));
});

test('a song message needs its text', () => {
  assert.deepEqual(songOf({ type: SONG, text: '{}', name: 'a.briktion' }), { text: '{}', name: 'a.briktion' });
  assert.equal(songOf({ type: SONG }), null);
  assert.equal(songOf({ type: 'other', text: '{}' }), null);
  assert.equal(songOf(null), null);
});

function fakeWindow(search, opener) {
  const handlers = [];
  return {
    location: { search, origin: 'https://lite.example' },
    opener,
    addEventListener: (_, h) => handlers.push(h),
    removeEventListener: (_, h) => handlers.splice(handlers.indexOf(h), 1),
    send: (e) => [...handlers].forEach((h) => h(e)),
    handlers,
  };
}

test('says ready to the opener and opens the song it sends, once', () => {
  const sent = [];
  const opener = { postMessage: (m) => sent.push(m) };
  const win = fakeWindow('?from=flowstate', opener);
  const opened = [];
  assert.ok(listen(win, (s) => opened.push(s)));
  assert.deepEqual(sent, [{ type: READY }]);
  win.send({ source: {}, origin: 'https://eleadlau-commits.github.io', data: { type: SONG, text: 'x' } });
  win.send({ source: opener, origin: 'https://evil.example', data: { type: SONG, text: 'x' } });
  assert.equal(opened.length, 0);
  win.send({ source: opener, origin: 'https://eleadlau-commits.github.io', data: { type: SONG, text: 'song', name: 'a' } });
  win.send({ source: opener, origin: 'https://eleadlau-commits.github.io', data: { type: SONG, text: 'again' } });
  assert.deepEqual(opened, [{ text: 'song', name: 'a' }]);
});

test('does nothing without ?from or an opener', () => {
  assert.ok(!listen(fakeWindow('', { postMessage() {} }), () => {}));
  assert.ok(!listen(fakeWindow('?from=flowstate', null), () => {}));
});
