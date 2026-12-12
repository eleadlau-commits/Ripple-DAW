// The manual (docs/manual) and the Help panel's rules (manual.js, help.js): every page is listed,
// every link reaches a page and a heading that exist, the device reference file is the text the
// panel makes, and the shortcut sheet comes from the commands.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import * as L from '../../../core/lite.js';
import { referenceMarkdown } from '../../../core/devices/about.js';
import { PAGES, parseBlocks, inline, linksOf, resolveLink, anchorsOf, search, shortcutsMarkdown, plain, slug } from './manual.js';
import { shortcutGroup } from './help.js';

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
  assert.equal(shortcutGroup({ id: 'session-full' }), 'Session View');
  assert.equal(shortcutGroup({ id: 'help' }), 'Views and panels');
  assert.equal(shortcutGroup({ id: 'save' }), 'Song and files');
  assert.equal(shortcutGroup({ id: 'export-midi-song' }), 'Song and files');
});
