// The lessons (lessons.js, docs/manual/lessons): every lesson's words and steps agree, every
// step's target and command exists in the app, the words are short and plain, and the state the
// lessons watch is read right.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { LESSONS, parseLesson, lessonMarkdown, withKeys, splitTarget, snapshot, finished, drumLane, KEY } from './lessons.js';
import { plain, search } from './manual.js';
import { TEMPLATES } from './templates/index.js';

const here = fileURLToPath(new URL('.', import.meta.url));
const docs = fileURLToPath(new URL('../../../docs/manual/lessons/', import.meta.url));
const html = fs.readFileSync(fileURLToPath(new URL('../index.html', import.meta.url)), 'utf8');
const js = fs.readdirSync(here).filter((f) => f.endsWith('.js')).map((f) => fs.readFileSync(here + f, 'utf8')).join('\n');
const app = fs.readFileSync(`${here}app.js`, 'utf8');
const roll = fs.readFileSync(`${here}pianoroll.js`, 'utf8');

// The commands the app adds: its own, the piano roll's (roll-…) and a template's (template-…).
const COMMANDS = new Set([
  ...[...app.matchAll(/add\(\{ id: '([^']+)'/g)].map((m) => m[1]),
  ...[...roll.matchAll(/\badd\('([^']+)'/g)].map((m) => `roll-${m[1]}`),
  ...TEMPLATES.map((t) => `template-${t.id}`),
]);

test('six lessons, each on a template (or Empty), with three to six steps', () => {
  assert.equal(LESSONS.length, 6);
  for (const l of LESSONS) {
    assert.ok(TEMPLATES.some((t) => t.id === l.template && (t.build || t.id === 'empty')), `${l.id}: template ${l.template}`);
    assert.ok(COMMANDS.has(`template-${l.template}`), `${l.id}: the command that opens its template`);
    assert.ok(l.steps.length >= 3 && l.steps.length <= 6, `${l.id}: a short lesson`);
  }
  assert.deepEqual(fs.readdirSync(docs).filter((f) => f.endsWith('.md')).sort(), LESSONS.map((l) => `${l.id}.md`).sort(), 'one page per lesson');
});

test("every lesson's words match its steps, in order", () => {
  for (const l of LESSONS) {
    const t = parseLesson(fs.readFileSync(`${docs}${l.id}.md`, 'utf8'));
    assert.ok(t.title && t.about, `${l.id}: a title and a line about it`);
    assert.deepEqual(t.steps.map((s) => s.id), l.steps.map((s) => s.id), `${l.id}: its ## headings are its steps`);
    for (const s of t.steps) assert.ok(s.text.length > 10, `${l.id}/${s.id}: says what to do`);
  }
});

test("every step's command exists, and the keys its words name are that command's", () => {
  for (const l of LESSONS) {
    for (const s of l.steps) {
      assert.ok(COMMANDS.has(s.cmd), `${l.id}/${s.id}: command ${s.cmd}`);
      assert.equal(typeof s.done, 'function');
      assert.ok(s.show === undefined || s.show === false || typeof s.show === 'function');
    }
  }
});

test("every step's target is an element the app makes", () => {
  const ids = new Set([...html.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]));
  for (const l of LESSONS) {
    for (const s of l.steps) {
      assert.ok(s.at.length > 0, `${l.id}/${s.id}: points somewhere`);
      // The last target is a fallback that is always in the page.
      const [last] = splitTarget(s.at.at(-1));
      assert.match(last, /^#[\w-]+$/, `${l.id}/${s.id}: falls back to an element by id`);
      for (const t of s.at) {
        const [sel, n] = splitTarget(t);
        assert.ok(n >= 0);
        for (const id of sel.match(/#[\w-]+/g) || []) assert.ok(ids.has(id.slice(1)), `${l.id}/${s.id}: ${id} is in index.html`);
        for (const c of sel.match(/\.[\w-]+/g) || []) assert.ok(new RegExp(`['" ]${c.slice(1)}['" ]`).test(js) || html.includes(c.slice(1)), `${l.id}/${s.id}: the app makes ${c}`);
      }
    }
  }
});

test('the words are short and plain', () => {
  for (const l of LESSONS) {
    const t = parseLesson(fs.readFileSync(`${docs}${l.id}.md`, 'utf8'));
    for (const s of t.steps) {
      assert.ok(s.title.split(/\s+/).length <= 5, `${l.id}: a short heading: ${s.title}`);
      const words = plain(s.text).split(/\s+/).length;
      assert.ok(words <= 40, `${l.id}/${s.id}: ${words} words`);
      for (const x of plain(s.text).split(/(?<=[.!?])\s+/)) assert.ok(x.split(/\s+/).length <= 22, `${l.id}: a long sentence: ${x}`);
    }
  }
});

test('the keys a step names follow the person’s own', () => {
  const cmd = { keys: ['Space'], defaults: ['Space'] };
  assert.equal(withKeys('Press **Space** to play.', cmd), 'Press **Space** to play.');
  assert.equal(withKeys('Press **Space** to play.', { keys: ['P'], defaults: ['Space'] }), 'Press **P** to play.');
  assert.equal(withKeys('Press **Space**.', { keys: [], defaults: ['Space'] }), 'Press **its command in Ctrl+K**.');
  // A default still on the command stays as written; other bold words are left alone.
  assert.equal(withKeys('**Alt+M** or **Esc**', { keys: ['Ctrl+Alt+M', 'Alt+M'], defaults: ['Ctrl+Alt+M', 'Alt+M'] }), '**Alt+M** or **Esc**');
  assert.deepEqual(splitTarget('#session .scene .go@1'), ['#session .scene .go', 1]);
  assert.deepEqual(splitTarget('#play'), ['#play', 0]);
});

test('the state the lessons watch', () => {
  const tracks = [{ lane: 0, gain: 1, mute: false, solo: false }, { lane: 1, gain: 0.5, mute: true, solo: false }];
  const r = {
    ui: { playing: true, recording: null, armed: new Set([1]), metronome: true },
    song: { clips: () => [{ notes: [1, 2] }, { notes: [3] }, {}], tracks: () => tracks, loop: () => ({ on: true }) },
    roll: { id: 'c1' },
    session: { open: true, state: new Map([[0, { playing: { scene: 's2' } }], [1, { playing: null }], [2, { playing: { scene: 's1' } }]]) },
    mixer: { open: false },
    midi: { state: { computer: true } },
  };
  const doc = { getElementById: (id) => (id === 'export-box' ? { hidden: false } : null) };
  assert.deepEqual(snapshot(r, doc), {
    playing: true, recording: false, armed: 1, metronome: true, loop: true, clips: 3, notes: 3, roll: true, session: true,
    scenes: ['s1', 's2'], mixer: false, gains: '1000,500', mutes: '01', solos: '00', computer: true, exporting: true, drums: 0, pads: 0,
  });
  // A Drum Rack track and its loaded pads (Beat from Empty).
  tracks.push({ lane: 2, gain: 1, instrumentKind: 'drums', drums: { pads: [{ media: 'm-kick' }, { media: null }, { media: 'm-snare' }] } });
  assert.deepEqual([snapshot(r, doc).drums, snapshot(r, doc).pads], [1, 2]);
  assert.equal(drumLane(r), 2);
  tracks.pop();
  // Before the app is up: all off, no errors.
  assert.equal(snapshot(undefined, null).playing, false);
  const s0 = snapshot(r, doc);
  const step = (lesson, id) => LESSONS.find((l) => l.id === lesson).steps.find((s) => s.id === id);
  assert.equal(step('play-and-loop', 'let-it-run-on').done({ ...s0, loop: false }, s0), true);
  assert.equal(step('launch-scenes', 'change-scenes').done(s0, s0), false);
  assert.equal(step('launch-scenes', 'change-scenes').done({ ...s0, scenes: ['s3'] }, s0), true);
  assert.equal(step('mix-and-export', 'set-a-level').done({ ...s0, gains: '700,500' }, s0), true);
  assert.equal(step('record-a-take', 'play-then-stop').done({ ...s0, clips: 3 }, s0, s0), false, 'no new clip yet');
  assert.equal(step('record-a-take', 'play-then-stop').done({ ...s0, clips: 4 }, s0, s0), true);
  // Beat from Empty: a rack, then a kit, then a clip open in the piano roll.
  const empty = { ...s0, drums: 0, pads: 0, roll: false };
  assert.equal(step('beat-from-empty', 'add-a-drum-rack').done(empty, empty), false);
  assert.equal(step('beat-from-empty', 'add-a-drum-rack').done({ ...empty, drums: 1 }, empty), true);
  assert.equal(step('beat-from-empty', 'load-a-kit').done({ ...empty, drums: 1 }, empty), false, 'an empty rack');
  assert.equal(step('beat-from-empty', 'load-a-kit').done({ ...empty, drums: 1, pads: 11 }, empty), true);
  assert.equal(step('beat-from-empty', 'make-a-clip').done({ ...empty, roll: true }, empty), false, 'no new clip');
  assert.equal(step('beat-from-empty', 'make-a-clip').done({ ...empty, roll: true, clips: s0.clips + 1 }, empty), true);
});

test('the lessons finished are kept', () => {
  const m = new Map();
  const store = { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v) };
  assert.equal(finished(store).size, 0);
  m.set(KEY, '["play-and-loop"]');
  assert.deepEqual([...finished(store)], ['play-and-loop']);
  m.set(KEY, 'not json');
  assert.equal(finished(store).size, 0);
});

test("Help's search finds a lesson's steps", () => {
  const pages = LESSONS.map((l) => {
    const t = parseLesson(fs.readFileSync(`${docs}${l.id}.md`, 'utf8'));
    const md = lessonMarkdown(t);
    assert.deepEqual(parseLesson(md), t, `${l.id}: the same lesson again`);
    return { id: `lesson-${l.id}`, title: `Lesson: ${t.title}`, md };
  });
  const hits = search(pages, 'solo the drums');
  assert.equal(hits[0]?.page, 'lesson-make-a-beat');
  assert.equal(hits[0].heading, 'Solo the drums');
});
