// The first run's rules (firstrun.js), the template songs (templates/), the empty states'
// rules (empty.js) and the desktop-only devices (desktop-only.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { firstRunWanted, quietStart, parseChangelog, unseen, TOUR, KEYS, deviceOptions } from './firstrun.js';
import { TEMPLATES, buildTemplate, templateOf } from './templates/index.js';
import { fill, chord } from './templates/notes.js';
import { emptyViews, WORDS } from './empty.js';
import { desktopReason, DESKTOP_ONLY } from './desktop-only.js';
import { unpack } from '../../../core/bundle.js';
import { mediaId } from './kit.js';
import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';

const store = (o = {}) => ({ getItem: (k) => (k in o ? o[k] : null), setItem: (k, v) => { o[k] = v; } });

test('the flow shows on a fresh computer, once, and never for checks or hand-overs', () => {
  assert.equal(firstRunWanted('', store()), true);
  assert.equal(firstRunWanted('', store({ [KEYS.done]: 'done' })), false);
  for (const q of ['?demo', '?from=flowstate', '?nofirstrun', '?demo&threads']) assert.equal(firstRunWanted(q, store()), false, q);
  assert.equal(firstRunWanted('?firstrun', store({ [KEYS.done]: 'done' })), true, '?firstrun shows it anyway');
  // A store that throws (private mode) still lets the page start.
  assert.equal(firstRunWanted('', { getItem() { throw new Error('no'); } }), true);
  assert.equal(quietStart('?demo'), true);
  assert.equal(quietStart(''), false);
});

test('the CHANGELOG reads as releases, newest first, and the repo file parses', () => {
  const text = '# Title\n\nIntro words.\n\n## M2 · Dec\n\n- one\n- two that\n  goes on\n\n## M1\n- first\n';
  assert.deepEqual(parseChangelog(text), [{ title: 'M2 · Dec', items: ['one', 'two that goes on'] }, { title: 'M1', items: ['first'] }]);
  assert.deepEqual(parseChangelog(''), []);
  const entries = parseChangelog(readFileSync(new URL('../../../CHANGELOG.md', import.meta.url), 'utf8'));
  assert.ok(entries.length >= 3 && entries.every((e) => e.items.length), 'every release lists its changes');
  assert.match(entries[0].title, /^M\d+ · /); // the newest milestone (help.test.mjs checks which)
  assert.deepEqual(unseen(entries, entries[0].title), []);
  assert.deepEqual(unseen(entries, entries[1].title).map((e) => e.title), [entries[0].title]);
  assert.equal(unseen(entries, null).length, entries.length);
  assert.equal(unseen(entries, 'gone').length, entries.length);
});

test('the tour has six steps with short words', () => {
  assert.equal(TOUR.length, 6);
  for (const s of TOUR) {
    assert.ok(s.at && s.title && s.text);
    assert.ok(s.text.length <= 110, `short: ${s.text}`);
  }
});

test('the template notes helpers repeat and cut', () => {
  assert.deepEqual(fill([[0, 36, 0.5], [3, 38, 2, 90]], 8, 4).map((n) => [n.t, n.p, n.d, n.v]), [[0, 36, 0.5, 100], [3, 38, 2, 90], [4, 36, 0.5, 100], [7, 38, 1, 90]]);
  assert.deepEqual(chord(2, [60, 64], 1, 70), [[2, 60, 1, 70], [2, 64, 1, 70]]);
});

test('each template builds a song that opens, plays the kit it carries and keeps its shape', () => {
  assert.deepEqual(TEMPLATES.map((t) => t.id), ['beat', 'song', 'live', 'empty']);
  assert.equal(buildTemplate('empty'), null, 'Empty is the app’s own new song');
  assert.equal(templateOf('nope'), null);
  for (const t of TEMPLATES.filter((x) => x.build)) {
    assert.ok(t.name && t.about.length <= 80 && t.title, t.id);
    const b = unpack(buildTemplate(t.id, 1700000000000));
    const world = M.mend({ format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
    const roomId = world.rooms[0].id;
    const room = M.roomOf(world, roomId);
    const tracks = L.tracksOf(world, roomId);
    const drums = tracks.find((x) => x.name === 'Drums');
    assert.ok(drums?.instrument && drums.instrumentKind === 'drums', `${t.id}: a drum track`);
    // Every pad sample the kit plays is in the file.
    for (const p of drums.drums.pads.filter((x) => x?.media)) assert.ok(b.files[p.media]?.data, `${t.id}: ${p.name}'s sound`);
    assert.ok(b.files[mediaId('kick')]);
    // No stray "Track 6": every track has a name of its own, and its fader at or under 0 dB.
    assert.equal(tracks.length, L.MIN_TRACKS, `${t.id}: no more tracks than a new song`);
    for (const x of tracks) {
      assert.doesNotMatch(x.name, /^Track \d+$/, `${t.id}: lane ${x.lane} is named`);
      assert.ok(x.gain > 0 && x.gain <= 1, `${t.id}: ${x.name}'s fader is at or under 0 dB`);
    }
    assert.equal(new Set(tracks.map((x) => x.name)).size, tracks.length, `${t.id}: names are unique`);
    assert.match(t.hint, /Space/, `${t.id}: the toast says what Space does`);
    // Every track that plays something plays an instrument; the rest are for audio or to come.
    const playing = new Set([...L.midiClipsOf(world, roomId).map((c) => c.lane), ...Object.keys(L.sessionOf(room).slots).map(Number)]);
    for (const x of tracks.filter((y) => playing.has(y.lane))) assert.ok(x.instrument, `${t.id}: ${x.name} plays an instrument`);
    const clips = L.midiClipsOf(world, roomId);
    const slots = Object.values(L.sessionOf(room).slots).flatMap((row) => Object.values(row));
    if (t.session) {
      assert.equal(clips.length, 0, 'a live set starts in the Session');
      assert.ok(slots.length >= 8);
      assert.deepEqual(L.sessionOf(room).scenes.slice(0, 4).map((s) => s.name), ['Intro', 'Groove', 'Break', 'Drop']);
      for (const s of slots) assert.ok(s.kind === 'midi' && s.notes.length && s.loop > 0);
    } else {
      assert.ok(clips.length >= 3);
      for (const c of clips) {
        assert.ok(c.notes.length, `${t.id}: ${c.name} has notes`);
        const beats = L.beatAt(L.tempoMap(L.tempoOf(room)), c.at + c.len) - L.beatAt(L.tempoMap(L.tempoOf(room)), c.at);
        assert.ok(c.notes.every((n) => n.t >= 0 && n.t + n.d <= beats + 1e-6), `${t.id}: ${c.name}'s notes fit it`);
      }
    }
  }
  const song = unpack(buildTemplate('song'));
  assert.deepEqual(song.room.markers.map((m) => m.name), ['Intro', 'Verse', 'Chorus']);
  assert.equal(L.tempoOf(song.room).bpm, 100);
  const beat = unpack(buildTemplate('beat'));
  assert.ok(L.loopOf(beat.room).on, 'the beat loops');
});

test('empty views and their words', () => {
  assert.deepEqual(emptyViews({ clips: 0, slots: 0, chainDevices: 0, rows: 0, query: 'zz' }), { arrangement: true, inSession: false, session: true, chain: true, browser: 'search' });
  assert.deepEqual(emptyViews({ clips: 3, slots: 1, chainDevices: 2, rows: 5 }), { arrangement: false, inSession: false, session: false, chain: false, browser: null });
  // A Live set: nothing on the time scale, but clips in the Session; the Arrangement says so.
  assert.deepEqual([emptyViews({ clips: 0, slots: 9 }).arrangement, emptyViews({ clips: 0, slots: 9 }).inSession], [true, true]);
  assert.equal(emptyViews({ clips: 0, slots: 0 }).inSession, false);
  assert.match(WORDS.inSession.title, /Session/);
  assert.equal(emptyViews({ rows: 0, collection: true }).browser, 'collection');
  assert.equal(emptyViews({ rows: 0 }).browser, 'list');
  assert.equal(emptyViews({}).chain, false, 'no chain shown: nothing to say');
  assert.equal(emptyViews({}).browser, null);
  assert.match(WORDS.browser.search(' kik ').title, /“kik”/);
  for (const w of [WORDS.arrangement, WORDS.inSession, WORDS.session, WORDS.chain]) for (const l of w.lines) assert.ok(l.length <= 70, l);
});

test('desktop-only devices: greyed in the browser with a reason, never on the desktop', () => {
  for (const k of ['externalFx', 'cvIn', 'cvClockIn', 'cvClockOut', 'externalInstrument', 'cvInstrument', 'cvTriggers']) {
    assert.match(desktopReason(k, false) || '', /desktop app/, k);
    assert.equal(desktopReason(k, true), null, k);
  }
  for (const k of ['reverb', 'cvLfo', 'synth', 'drumSampler', 'autoPan']) assert.equal(desktopReason(k, false), null, k);
  for (const k of Object.keys(DESKTOP_ONLY)) assert.ok(L.DEVICE_KINDS[k], `${k} is a device`);
  // Every instrument that says it plays only on the desktop gets a reason.
  for (const [k, i] of Object.entries(L.INSTRUMENTS)) if (i.desktop) assert.ok(desktopReason(k, false), k);
});

test('the desktop app\'s audio devices for the picker', () => {
  // The app's list, with labels and drivers (ripple-native audio_devices.rs listed_json).
  const list = [{ key: 'Focusrite USB ASIO', label: 'Focusrite USB ASIO (ASIO)', driver: 'asio' }, { key: 'WASAPI: Speakers', label: 'Speakers (Windows audio)', driver: 'wasapi' }];
  assert.deepEqual(deviceOptions({ devices: list.map((d) => d.key), deviceList: list }), list);
  // An older app: keys only; WASAPI's named by their prefix.
  assert.deepEqual(deviceOptions({ devices: ['ASIO4ALL v2', 'WASAPI: Speakers'] }), [
    { key: 'ASIO4ALL v2', label: 'ASIO4ALL v2', driver: 'asio' },
    { key: 'WASAPI: Speakers', label: 'Speakers (Windows audio)', driver: 'wasapi' },
  ]);
  assert.deepEqual(deviceOptions({}), []);
});
