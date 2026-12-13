// One octave convention (M26 W3): MIDI 60 is C3, as Live names it, everywhere. The one noteName
// is core/notes.js's (core/lite.js re-exports it); every file that names notes imports that one,
// and none makes its own or counts octaves its own way.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as L from '../lite.js';
import { noteName, parseNote, octaveOf } from '../notes.js';

const ROOT = fileURLToPath(new URL('../../', import.meta.url));
const CORE = new Set(['core/notes.js', 'core/lite.js']);

test('notes are named as Live names them: 60 is C3', () => {
  assert.equal(noteName(60), 'C3');
  assert.equal(noteName(61), 'C#3');
  assert.equal(noteName(69), 'A3');
  assert.equal(noteName(36), 'C1');
  assert.equal(noteName(0), 'C-2');
  assert.equal(noteName(127), 'G8');
  assert.equal(noteName(59.6), 'C3', 'a fraction rounds to the nearest note');
  assert.equal(noteName(-1), 'B-3');
  assert.equal(noteName(null), '');
  assert.equal(noteName(NaN), '');
  assert.equal(octaveOf(60), 3);
  assert.equal(L.noteName, noteName, 'core/lite.js gives the same function');
  assert.equal(L.parseNote, parseNote);
  assert.equal(L.messageName({ type: 'note', number: 60, channel: -1 }), 'Note C3');
});

test('a typed note reads back as the name it shows', () => {
  for (let p = 0; p <= 127; p++) assert.equal(parseNote(noteName(p)), p, noteName(p));
  assert.equal(parseNote('c3'), 60);
  assert.equal(parseNote('Db3'), 61);
  assert.equal(parseNote('C-2'), 0);
  assert.equal(parseNote('60'), 60);
  assert.equal(parseNote('128'), null);
  assert.equal(parseNote('H2'), null);
  assert.equal(parseNote(''), null);
  assert.equal(parseNote('G9'), null, 'above 127');
});

// Every .js, .mjs and .cjs file of the page, core and scripts, as [relative path, text].
function sources() {
  const out = [];
  const walk = (dir) => {
    for (const e of fs.readdirSync(path.join(ROOT, dir), { withFileTypes: true })) {
      const rel = path.posix.join(dir, e.name);
      if (e.isDirectory()) { if (e.name !== 'node_modules' && !e.name.startsWith('.')) walk(rel); continue; }
      if (/\.(m|c)?js$/.test(e.name)) out.push([rel, fs.readFileSync(path.join(ROOT, rel), 'utf8')]);
    }
  };
  for (const d of ['app/web', 'core', 'scripts']) walk(d);
  return out;
}

// Where `spec`, imported by `file`, points, relative to the repo root.
const target = (file, spec) => path.posix.normalize(path.posix.join(path.posix.dirname(file), spec));

test('every noteName is the core one: imported from core/lite.js or core/notes.js, never made again', () => {
  let users = 0;
  for (const [file, text] of sources()) {
    if (file === 'core/notes.js' || file === 'core/tests/notes.test.js' || !/\bnoteName\b/.test(text)) continue;
    // No file makes its own.
    assert.ok(!/(?:const|let|var|function)\s+noteName\b|\bnoteName\s*[:=]\s*(?:\(|[a-z]\s*=>|function)/.test(text), `${file} makes its own noteName: import core/lite.js's`);
    // A bare noteName comes from a named import of the core one.
    const named = [...text.matchAll(/import\s*\{([^}]*)\}\s*from\s*['"]([^'"]+)['"]/g)].filter((m) => /\bnoteName\b/.test(m[1]));
    const exported = [...text.matchAll(/export\s*\{([^}]*)\}\s*from\s*['"]([^'"]+)['"]/g)].filter((m) => /\bnoteName\b/.test(m[1]));
    for (const m of [...named, ...exported]) assert.ok(CORE.has(target(file, m[2])), `${file} takes noteName from ${m[2]}, not core/lite.js`);
    const bare = text.replace(/\/\/.*$/gm, '').match(/(?<![.\w$])noteName\b/g) || [];
    const imported = named.length > 0 || (file === 'core/lite.js' && /import\s*\{[^}]*\bnoteName\b[^}]*\}\s*from\s*'\.\/notes\.js'/.test(text));
    if (bare.length > named.length + exported.length) assert.ok(imported, `${file} uses noteName without importing the core one`);
    // X.noteName: X is the core module.
    for (const m of text.matchAll(/(?<![.\w$])([A-Za-z_$][\w$]*)\.noteName\b/g)) {
      const ns = new RegExp(`import\\s*\\*\\s*as\\s+${m[1].replace('$', '\\$')}\\s+from\\s*['"]([^'"]+)['"]`).exec(text);
      if (m[1] === 'ripple' || m[1] === 'window') continue;
      assert.ok(ns && CORE.has(target(file, ns[1])), `${file}: ${m[1]}.noteName is not core/lite.js's`);
    }
    users++;
  }
  assert.ok(users >= 15, `the views and cards name notes through it (${users} files)`);
});

test('no file counts octaves the other way (60 as C4)', () => {
  for (const [file, text] of sources()) {
    if (file === 'core/tests/notes.test.js') continue;
    assert.ok(!/Math\.floor\([^()]*(?:\([^()]*\))?[^()]*\/\s*12\)\s*-\s*1\b/.test(text), `${file} names octaves with 60 as C4: use noteName`);
  }
});
