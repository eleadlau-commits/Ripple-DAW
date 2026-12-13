// The manual (docs/manual) and the Help panel's rules (manual.js, help.js): every page is listed,
// every link reaches a page and a heading that exist, the device reference file is the text the
// panel makes, and the shortcut sheet comes from the commands. The manual's keys and palette
// names are the app's commands' (fixtures/commands.json), and What's new names every merged
// workstream of each milestone.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import * as L from '../../../core/lite.js';
import { referenceMarkdown } from '../../../core/devices/about.js';
import { PAGES, parseBlocks, inline, linksOf, resolveLink, anchorsOf, search, shortcutsMarkdown, plain, slug, LIVE_KEYS } from './manual.js';
import { shortcutGroup } from './help.js';
import { keyLabel } from './keymap.js';
import { parseChangelog } from './firstrun.js';

const dir = fileURLToPath(new URL('../../../docs/manual/', import.meta.url));
const read = (file) => fs.readFileSync(dir + file, 'utf8');

test('every page of docs/manual is in the panel, and every page the panel lists is there', () => {
  const files = fs.readdirSync(dir).filter((f) => f.endsWith('.md')).sort();
  assert.deepEqual(files, PAGES.map((p) => p[1]).sort());
  for (const [, file, title] of PAGES) {
    const first = parseBlocks(read(file))[0];
    assert.equal(first.type, 'h', `${file} starts with its title`);
    assert.equal(first.level, 1);
    if (file !== 'README.md') assert.equal(first.text, title, `${file}'s title is the panel's`);
  }
});

test('the device reference file is the text the panel shows (node scripts/manual.mjs)', () => {
  assert.equal(read('device-reference.md'), referenceMarkdown((k) => L.kindParams(k)), 'run node scripts/manual.mjs');
});

test('every manual link resolves to a page and a heading', () => {
  const anchors = new Map(PAGES.map(([id, file]) => [id, anchorsOf(read(file))]));
  let n = 0;
  for (const [id, file] of PAGES) {
    for (const href of linksOf(read(file))) {
      const to = resolveLink(href, id);
      assert.ok(to, `${file}: ${href} names a page of the manual`);
      if (to.url) continue;
      assert.ok(anchors.has(to.page), `${file}: ${href}`);
      if (to.anchor) assert.ok(anchors.get(to.page).has(to.anchor), `${file}: ${href} has its heading`);
      n++;
    }
  }
  assert.ok(n >= 20, `the pages link to each other (${n} links)`);
  // The contents page reaches every other page.
  const reached = new Set(linksOf(read('README.md')).map((h) => resolveLink(h, 'contents').page));
  for (const [id] of PAGES.slice(1)) assert.ok(reached.has(id), `the contents link to ${id}`);
});

test('the manual is written plainly: short sentences, no long paragraphs', () => {
  for (const [, file] of PAGES) {
    if (file === 'device-reference.md') continue;
    for (const b of parseBlocks(read(file))) {
      for (const t of b.type === 'p' ? [b.text] : b.type === 'ul' || b.type === 'ol' ? b.items : []) {
        for (const s of plain(t).split(/(?<=[.!?])\s+/)) assert.ok(s.split(/\s+/).length <= 45, `${file}: a long sentence: ${s}`);
      }
    }
  }
});

test('Markdown: headings, lists, paragraphs and inline runs', () => {
  const b = parseBlocks('# Title\n\nOne line\nand more.\n\n- a **b**\n- c\n\n1. one\n2. two\n\n```\ncode\n```\n## Sub head');
  assert.deepEqual(b.map((x) => x.type), ['h', 'p', 'ul', 'ol', 'code', 'h']);
  assert.equal(b[1].text, 'One line and more.');
  assert.equal(b[5].id, 'sub-head');
  assert.deepEqual(inline('Press **F1** or `Ctrl+K`, see [Mixer](mixer.md#routing).'), [
    { text: 'Press ' }, { b: 'F1' }, { text: ' or ' }, { code: 'Ctrl+K' }, { text: ', see ' }, { link: 'Mixer', href: 'mixer.md#routing' }, { text: '.' },
  ]);
  assert.deepEqual(resolveLink('#routing', 'mixer'), { page: 'mixer', anchor: 'routing' });
  assert.deepEqual(resolveLink('https://example.com/x', 'mixer'), { url: 'https://example.com/x' });
  assert.equal(resolveLink('nowhere.md', 'mixer'), null);
  assert.equal(slug('MIDI clips and the piano roll'), 'midi-clips-and-the-piano-roll');
  assert.equal(slug('Push 2 and Push 3'), 'push-2-and-push-3');
});

test('search finds sections by every word, headings first', () => {
  const pages = PAGES.map(([id, file, title]) => ({ id, title, md: read(file) }));
  const hits = search(pages, 'return tracks');
  assert.ok(hits.length > 0);
  assert.equal(hits[0].heading, 'Return tracks');
  assert.equal(hits[0].page, 'mixer');
  assert.equal(search(pages, 'zzqqxx').length, 0);
  assert.equal(search(pages, ' ').length, 0);
});

test('the shortcut sheet lists the commands that have keys, grouped, with their keys now', () => {
  const list = [
    { id: 'play', name: 'Play or stop', keys: ['Space'] },
    { id: 'split', name: 'Split at the playhead', keys: ['Ctrl+E'] },
    { id: 'roll-q', name: 'Piano roll: Quantise', keys: ['Ctrl+U'], ref: {} },
    { id: 'flatten', name: 'Flatten', keys: [] },
    { id: 'tempo-up', name: 'Tempo up', keys: ['ArrowUp', 'Shift+ArrowUp'] },
  ];
  const md = shortcutsMarkdown(list, (k) => k.replace('ArrowUp', '↑'), shortcutGroup);
  assert.match(md, /## Transport and recording\n\n- `Space`: Play or stop/);
  assert.match(md, /## Editing\n\n- `Ctrl\+E`: Split at the playhead/);
  assert.match(md, /## Piano roll\n\n- `Ctrl\+U`: Piano roll: Quantise/);
  assert.match(md, /- `↑`, `Shift\+↑`: Tempo up/);
  assert.ok(!md.includes('Flatten'));
  assert.ok(md.includes(LIVE_KEYS), 'the sheet has the Live keys note');
  assert.equal(shortcutGroup({ id: 'session-full' }), 'Session View');
  assert.equal(shortcutGroup({ id: 'help' }), 'Views and panels');
  assert.equal(shortcutGroup({ id: 'save' }), 'Song and files');
  assert.equal(shortcutGroup({ id: 'export-midi-song' }), 'Song and files');
});

// ---- Docs that stay current (M25): the manual against the app's commands, and the CHANGELOG ----

// The app's commands: id, name and default keys, as check-lite-help.cjs reads them from the
// running app (it writes this file anew when they change).
const COMMANDS = JSON.parse(fs.readFileSync(new URL('./fixtures/commands.json', import.meta.url), 'utf8'));
const prose = PAGES.filter(([id]) => id !== 'device-reference');

// Bold text that is a key: modifiers and a letter, digit, F-key, sign, arrow or named key.
const KEY = /^(?:(?:Ctrl|Alt|Shift)\+)*(?:[A-Z0-9]|F\d{1,2}|[=\-,?./←→↑↓]|Space|Tab|Home|End|Enter|Esc|Delete|Backspace)$/;
// The manual writes Esc; the commands say Escape.
const asKeyLabel = (b) => b.replace(/(^|\+)Esc$/, '$1Escape');

// Keys a view takes for itself while it has the focus, not commands: page, section, file, and
// for each key the code that takes it (so a key named here must still be handled there).
const VIEW_KEYS = [
  { page: 'session.md', sections: ['The grid', 'Scenes'], file: 'session.js', keys: {
    Enter: /k === 'Enter'/, 0: /k === '0'/, Delete: /k === 'Delete'/,
    'Ctrl+I': /ctrl && !e\.shiftKey && k\.toLowerCase\(\) === 'i'/, 'Ctrl+D': /ctrl && !e\.shiftKey && k\.toLowerCase\(\) === 'd'/, F2: /k === 'F2'/,
  } },
  { page: 'devices.md', sections: ['The browser'], file: 'browser.js', keys: {
    '↑': /navigate\(tree, rows, sel, e\.key/, '↓': /navigate\(tree, rows, sel, e\.key/, Enter: /if \(e\.key === 'Enter'\) \{ if \(hot/,
    1: /\^\[0-7\]\$/, 7: /\^\[0-7\]\$/, T: /e\.key\.toLowerCase\(\) === 't'/,
  } },
  { page: 'devices.md', sections: ['The patch view'], file: 'pd-view.js', keys: {
    'Ctrl+1': /mod && \['1', '2', '3', '5'\]/, 'Ctrl+2': /mod && \['1', '2', '3', '5'\]/, 'Ctrl+3': /mod && \['1', '2', '3', '5'\]/, 'Ctrl+5': /mod && \['1', '2', '3', '5'\]/,
    Delete: /e\.key === 'Delete'/,
  } },
];

// Every bold run of a page with the heading it sits under: [{ text, section }].
function boldRuns(md) {
  const out = [];
  let section = '';
  for (const b of parseBlocks(md)) {
    if (b.type === 'h') { section = b.text; continue; }
    for (const t of b.type === 'ul' || b.type === 'ol' ? b.items : b.type === 'p' ? [b.text] : []) {
      for (const r of inline(t)) if (r.b != null) out.push({ text: r.b, section });
    }
  }
  return out;
}

test('every key the manual names in bold is a command\'s default key, or one a view takes', () => {
  const byKey = new Map();
  for (const c of COMMANDS) for (const k of c.keys) byKey.set(keyLabel(k), [...(byKey.get(keyLabel(k)) || []), c.id]);
  const src = new Map();
  let n = 0;
  for (const [, file] of prose) {
    for (const { text, section } of boldRuns(read(file))) {
      if (!KEY.test(text)) continue;
      n++;
      const view = VIEW_KEYS.find((v) => v.page === file && v.sections.includes(section) && text in v.keys);
      if (view) {
        if (!src.has(view.file)) src.set(view.file, fs.readFileSync(new URL(`./${view.file}`, import.meta.url), 'utf8'));
        assert.match(src.get(view.file), view.keys[text], `${file} (${section}): ${view.file} no longer takes ${text}`);
        continue;
      }
      assert.ok(byKey.has(asKeyLabel(text)), `${file} (${section}): **${text}** is on no command (change the manual with the keys)`);
    }
  }
  assert.ok(n >= 100, `the manual names keys (${n})`);
  // The check sees what it should: a key on no command is caught.
  assert.ok(!byKey.has('Ctrl+Alt+Shift+F12'));
  assert.ok(KEY.test('Ctrl+Shift+Delete') && KEY.test('?') && KEY.test('←') && !KEY.test('Mix') && !KEY.test('+'));
});

// Live's keys, from its manual's Live Keyboard Shortcuts (Windows): the command each is on here,
// as the shortcut sheet's note says.
const LIVE = { 'Ctrl+T': 'insert-track', 'Ctrl+Shift+T': 'insert-midi-track', 'Ctrl+Alt+T': 'add-return', 'Ctrl+N': 'new', 'Ctrl+Alt+U': 'take-lanes' };

test('Live\'s keys do what they do in Live, and the sheet\'s note names only those', () => {
  for (const [key, id] of Object.entries(LIVE)) {
    const on = COMMANDS.filter((c) => c.keys.includes(key)).map((c) => c.id);
    assert.deepEqual(on, [id], `${key} is ${id}, as in Live`);
    assert.equal(COMMANDS.find((c) => c.id === id).keys[0], key, `${id} shows Live's key first`);
  }
  const named = inline(LIVE_KEYS).filter((r) => r.b != null && KEY.test(r.b)).map((r) => r.b);
  assert.deepEqual(named.sort(), Object.keys(LIVE).sort());
  // The old keys stay where they are free.
  assert.deepEqual(COMMANDS.find((c) => c.id === 'new').keys, ['Ctrl+N', 'Alt+N']);
  assert.deepEqual(COMMANDS.find((c) => c.id === 'insert-midi-track').keys, ['Ctrl+Shift+T', 'Ctrl+Alt+Shift+T']);
});

test('every command the manual sends you to the palette for exists', () => {
  // A bold name followed by "(palette)" or "(in the palette)", or "run **Name**": a command whose
  // name starts with it (its id is what the palette runs).
  const names = COMMANDS.map((c) => [c.id, c.name.toLowerCase()]);
  let n = 0;
  for (const [, file] of prose) {
    const text = read(file);
    const named = [
      ...[...text.matchAll(/\*\*([^*]+)\*\*\s*\((?:in the )?palette\)/g)].map((m) => m[1]),
      ...[...text.matchAll(/\b[Rr]un \*\*([^*]+)\*\*/g)].map((m) => m[1]),
    ];
    for (const name of named) {
      n++;
      const want = name.toLowerCase().replace(/[’']/g, '’');
      const ids = names.filter(([, nm]) => nm.replace(/'/g, '’').startsWith(want)).map(([id]) => id);
      assert.ok(ids.length, `${file}: **${name}** names no command in the palette`);
    }
  }
  assert.ok(n >= 10, `the manual names palette commands (${n})`);
  // The ids the commands fixture holds are unique and every one has a name.
  assert.equal(new Set(COMMANDS.map((c) => c.id)).size, COMMANDS.length);
  for (const c of COMMANDS) assert.ok(c.name, c.id);
});

// What each milestone's workstreams merged, so What's new names each: milestone, then
// [workstream, a pattern one of its CHANGELOG lines matches]. Add a line as each one merges.
const MERGED = {
  M24: [
    ['W1 Fixes first', /Stop Clip|share a meter/],
    ['W2 Hardware in freeze and export', /outboard gear in real time/],
    ['W3 Push depth', /touch strip/],
    ['W4 First run', /first-run flow/],
    ['W5 Help in the app', /Help in the app/],
    ['W6 Robustness sweeps', /Damaged songs|brings your unsaved song back/],
    ['W7 Patch editing in the app', /patch view/],
    ['W8 Crash isolation', /sandboxes by default/],
  ],
  M25: [
    ['W1 Plug-in windows in the sandbox', /sandboxed plug-in's own window/],
    ['W2 A layout that fits', /⋯ menu/],
    ['W3 The device panel', /searchable popover/],
    ['W4 First use', /first Space launches a scene/],
    ['W5 Lessons', /Lessons in Help/],
    ['W6 Docs that stay current', /manual is up to date/],
    ['W7 Sandbox cost', /play as a run/],
    ['W8 Live 13\'s small gaps', /Drum Synth gets Rimshot/],
  ],
  M26: [
    ['W1 Sound from the first song', /play in the startup song/],
    ['W2 Drum programming', /folded to its pads/],
    ['W3 One octave convention and Live\'s keys', /middle C is C3/],
    ['W4 A device panel that fits', /Patch editor floats inside the window/],
    ['W5 Sandboxes under load', /late sandbox no longer holds up the song/],
    ['W6 A hardware-test kit', /Report a problem saves a zip/],
    ['W7 The Live user\'s first song as a check', /Drum Synth's default level/],
    ['W8 Docs and lessons', /lesson, Beat from Empty/],
  ],
  M28: [
    ['W5 The mixer as Live 13', /Unsolo on the master/],
    ['legacy-b Effects rounds two to four on any rate', /Nineteen effects \(Echo to Tuner\)/],
    ['legacy-a Legacy kinds in files of their own', /MIDI effects, racks and modulators each live in a file of their own/],
    ['manifests', /written once, in the engine/],
    ['plugbuses (referee W1) Plug-in sidechains and outputs', /sidechain input can be keyed by any track/],
    ['W6 Automation from the keyboard', /Automation from the keyboard/],
    ['W6 Export Tempo and Time Signatures', /Export Tempo and Time Signatures/],
    ['W3 Stem separation as in Live 12.4', /Separate Stems for Time Selection/],
    ['W2 The bounce family', /Bounce Track in Place/],
    ['songswitch The song in Rust', /song is now held in Rust/],
  ],
  M29: [
    ['fixes29 W1 Track Delay', /Track Delay, as in Live/],
    ['fixes29 M28 referee bugs', /Configure Mixer's ticked sections can be read/],
    ['legacymf The legacy kinds\' manifests', /built-in instruments' parameters are written once/],
    ['songtracks Tracks, groups and routing in Rust', /Tracks, groups and routing now run in Rust/],
    ['songdevices Device chains as song commands', /devices, racks, macros, Drum Rack pads and plug-in slots are now edits of the song in Rust/],
    ['songclips Clip edits in Rust', /Clip edits run in Rust/],
    ['songtime Time, Session View and automation in Rust', /Session View and track automation now edit the song in Rust/],
    ['groove Groove Pool depth', /Extract a groove from any MIDI or audio clip/],
    ['linksync Link to the test plan, Follow Only', /Link Follow Only/],
  ],
  M30: [
    ['songinst A track\'s own instrument in Rust', /A track's own instrument in Rust/],
    ['songreturns Returns, the master, freeze and flatten', /Returns and the master in Rust/],
    ['songreturns + songimport Bounce in Place', /Bounce in Place keeps the track's effects/],
    ['songrec Recording and capture', /Recording and capture in Rust/],
    ['songimport Stems, bounces, imports', /Import MIDI, Convert to MIDI/],
  ],
};

test('What\'s new names every workstream merged in each milestone', () => {
  const entries = parseChangelog(fs.readFileSync(new URL('../../../CHANGELOG.md', import.meta.url), 'utf8'));
  const byMilestone = new Map(entries.map((e) => [e.title.split(' ')[0], e]));
  for (const [m, list] of Object.entries(MERGED)) {
    const e = byMilestone.get(m);
    assert.ok(e, `CHANGELOG.md has a ## ${m} entry`);
    for (const [ws, re] of list) assert.ok(e.items.some((i) => re.test(i)), `CHANGELOG.md ${m} names ${ws}`);
  }
  // The newest entry is the newest milestone listed here, and every line is short and plain.
  const newest = Object.keys(MERGED).sort((a, b) => Number(b.slice(1)) - Number(a.slice(1)))[0];
  assert.equal(entries[0].title.split(' ')[0], newest);
  for (const e of entries) for (const i of e.items) assert.ok(i.split(/\s+/).length <= 30, `${e.title}: a long line: ${i}`);
});
