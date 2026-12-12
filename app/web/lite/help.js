// The Help panel (F1, or Help in the top bar): the user manual (docs/manual/*.md, read as they
// are), the device reference made from the device registry (core/devices/about.js), and the
// keyboard shortcut sheet made from the commands, with a search across them. It sits at the
// right and leaves the song playable while it is open.
//
// F1 opens on what you are looking at: the device under the mouse or the one last clicked (its
// page in the reference), else the view in front (Session, mixer, piano roll). Each device
// card's title also tells what the device does when the mouse rests on it (and in the Info View).

import { eachDoc } from './docs.js';
import { keyLabel } from './keymap.js';
import { PAGES, SHORTCUTS, parseBlocks, inline, resolveLink, search, shortcutsMarkdown, fileOfPage } from './manual.js';
import { aboutOf, nameOf, desktopOnly, deviceMarkdown, referenceMarkdown, slug } from '../../../core/devices/about.js';
import { createLessons, LESSONS } from './lessons.js';

// The Lessons tab (lessons.js): short hands-on lessons on the templates.
export const LESSONS_PAGE = 'lessons';

const CSS = `
.help { position: fixed; top: calc(var(--bar-h) + 6px); right: 8px; bottom: 8px; width: min(560px, calc(100vw - 16px)); z-index: 12; display: grid; grid-template-rows: auto 1fr; background: var(--panel); border: 1px solid #333949; border-radius: 12px; box-shadow: 0 20px 60px rgba(0,0,0,0.6); overflow: hidden; user-select: text; }
.help[hidden] { display: none; }
.help-top { display: flex; gap: 8px; align-items: center; padding: 10px 12px; border-bottom: 1px solid var(--line); }
.help-top h2 { margin: 0; font-size: 15px; }
.help-top input { flex: 1; min-width: 0; }
.help-body { display: grid; grid-template-columns: 150px 1fr; min-height: 0; }
.help-nav { list-style: none; margin: 0; padding: 8px 6px; border-right: 1px solid var(--line); overflow-y: auto; }
.help-nav button { display: block; width: 100%; text-align: left; border: 0; background: none; color: var(--muted); padding: 5px 8px; border-radius: 6px; font-size: 12px; }
.help-nav button:hover { color: var(--text); background: var(--panel-2); }
.help-nav button.on { color: var(--text); background: var(--panel-2); box-shadow: inset 2px 0 0 var(--accent); }
.help-page:focus { outline: none; }
.help-page { overflow-y: auto; padding: 6px 18px 24px; font-size: 13px; line-height: 1.5; }
.help-page h1 { font-size: 18px; margin: 12px 0 8px; }
.help-page h2 { font-size: 15px; margin: 18px 0 6px; }
.help-page h3 { font-size: 13px; margin: 16px 0 4px; color: var(--accent); }
.help-page p { margin: 6px 0; color: #d4d7df; }
.help-page ul, .help-page ol { margin: 6px 0; padding-left: 20px; color: #d4d7df; }
.help-page li { margin: 2px 0; }
.help-page code { font: 12px ui-monospace, 'Cascadia Mono', Consolas, monospace; background: var(--panel-2); border: 1px solid var(--line); border-radius: 4px; padding: 0 4px; }
.help-page pre { background: var(--bg); border: 1px solid var(--line); border-radius: 6px; padding: 8px; overflow-x: auto; }
.help-page a { color: var(--accent); text-decoration: none; cursor: pointer; }
.help-page a:hover { text-decoration: underline; }
.help-page .help-tag { display: inline-block; font-size: 11px; color: #f5c542; border: 1px solid #5a4a18; border-radius: 4px; padding: 0 5px; margin-left: 6px; vertical-align: 2px; }
.help-page .help-hit { display: block; padding: 6px 8px; border-radius: 7px; margin: 2px 0; }
.help-page .help-hit:hover { background: var(--panel-2); text-decoration: none; }
.help-page .help-hit small { display: block; color: var(--muted); }
.help-page .help-flash { animation: help-flash 1.2s ease-out; }
@keyframes help-flash { from { background: #46d1e033; } to { background: transparent; } }
`;

const h = (doc, tag, cls, text) => {
  const el = doc.createElement(tag);
  if (cls) el.className = cls;
  if (text != null) el.textContent = text;
  return el;
};

// The command's group on the shortcut sheet, by its id.
export function shortcutGroup(c) {
  const id = c.id;
  if (c.ref || id.startsWith('roll-')) return 'Piano roll';
  if (/^(play|home|end|record|loop|loop-sel|metronome|countin|punch|arm|capture|automation-arm|reenable|midi-overdub)/.test(id)) return 'Transport and recording';
  if (/^(open|save|new$|add-audio|export|import|versions)/.test(id)) return 'Song and files';
  if (/^(session|record-session|launch-scene|insert-scene|stop-all|back-to|box)/.test(id)) return 'Session View';
  if (/^(tempo|time-sig|warp)/.test(id)) return 'Tempo and warping';
  if (/^take-/.test(id)) return 'Takes and comping';
  if (/^device-/.test(id)) return 'Devices';
  if (/^(zoom|fit|mixer|devices|browser|window-|palette|keys|info|help|master|computer-midi|midi-map|tempo-lane|automation$|draw-mode)/.test(id)) return 'Views and panels';
  return 'Editing';
}

// commands (commands.js), params(kind) → its automatable parameters (core/lite.js kindParams),
// context() → { device?: kind, page?, anchor? } (what F1 opens on when no device is under the
// mouse), toast(text), base: where docs/manual is (a URL).
export function createHelp({ commands, params = () => [], context = () => ({}), toast = () => {}, base = new URL('../../../docs/manual/', import.meta.url) }) {
  const doc = document;
  if (!doc.getElementById('help-css')) {
    const style = h(doc, 'style');
    style.id = 'help-css';
    style.textContent = CSS;
    doc.head.append(style);
  }
  const box = h(doc, 'aside', 'help');
  box.id = 'help';
  box.hidden = true;
  box.setAttribute('aria-label', 'Help (F1)');
  const title = h(doc, 'h2', null, 'Help');
  const input = h(doc, 'input', 'help-search');
  input.placeholder = 'Search the manual';
  input.spellcheck = false;
  input.autocomplete = 'off';
  const close = h(doc, 'button', 'ghost small help-close', '×');
  close.title = 'Close (Esc or F1)';
  const top = h(doc, 'div', 'help-top');
  top.append(title, input, close);
  const nav = h(doc, 'ul', 'help-nav');
  const page = h(doc, 'article', 'help-page');
  page.tabIndex = -1;
  const body = h(doc, 'div', 'help-body');
  body.append(nav, page);
  box.append(top, body);
  doc.body.append(box);

  // The Help button in the top bar, after Browser, Session and Mixer.
  const btn = h(doc, 'button', 'ghost small help-btn', 'Help');
  btn.id = 'help-btn';
  btn.title = 'Help: the manual, every device and the shortcuts (F1)';
  btn.onclick = () => (open ? hide() : show());
  const after = doc.getElementById('mixer-btn') || doc.getElementById('palette-btn');
  if (after) after.after(btn);

  const texts = new Map(); // file → its Markdown, once fetched
  let open = false;
  let current = null; // { page, anchor, device? }
  let seq = 0;
  const lessons = createLessons({ commands, before: () => hide() });

  async function textOf(id) {
    if (id === 'device-reference') return referenceMarkdown(params);
    if (id === SHORTCUTS) return shortcutsMarkdown(commands.list, keyLabel, shortcutGroup);
    const file = fileOfPage(id);
    if (!file) return null;
    if (!texts.has(file)) {
      const r = await fetch(new URL(file, base));
      if (!r.ok) throw new Error(`${file}: ${r.status}`);
      texts.set(file, await r.text());
    }
    return texts.get(file);
  }

  // ---- Drawing Markdown ----

  function runs(into, text, from) {
    for (const r of inline(text)) {
      if (r.text != null) into.append(r.text);
      else if (r.b != null) into.append(h(doc, 'strong', null, r.b));
      else if (r.code != null) into.append(h(doc, 'code', null, r.code));
      else {
        const a = h(doc, 'a', null, r.link);
        const to = resolveLink(r.href, from);
        a.href = to?.url || '#';
        if (to?.url) { a.target = '_blank'; a.rel = 'noopener'; } else {
          a.dataset.href = r.href;
          a.onclick = (e) => { e.preventDefault(); if (to) go(to.page, to.anchor); };
        }
        into.append(a);
      }
    }
  }
  function draw(md, from) {
    const frag = doc.createDocumentFragment();
    for (const b of parseBlocks(md)) {
      if (b.type === 'h') {
        const el = h(doc, `h${Math.min(b.level, 4)}`);
        el.id = `help-${b.id}`;
        runs(el, b.text, from);
        frag.append(el);
      } else if (b.type === 'p') {
        const el = h(doc, 'p');
        runs(el, b.text, from);
        frag.append(el);
      } else if (b.type === 'code') {
        const pre = h(doc, 'pre');
        pre.append(h(doc, 'code', null, b.text));
        frag.append(pre);
      } else {
        const list = h(doc, b.type);
        for (const t of b.items) { const li = h(doc, 'li'); runs(li, t, from); list.append(li); }
        frag.append(list);
      }
    }
    return frag;
  }

  // ---- Pages ----

  function fillNav() {
    const items = [[LESSONS_PAGE, 'Lessons'], ...PAGES.map(([id, , name]) => [id, name]), [SHORTCUTS, 'Shortcuts']];
    nav.replaceChildren(...items.map(([id, name]) => {
      const li = h(doc, 'li');
      const b = h(doc, 'button', current?.page === id && !current.device ? 'on' : '', name);
      b.dataset.page = id;
      b.onclick = () => go(id);
      li.append(b);
      return li;
    }));
  }

  // Shows a page of the manual (an id of PAGES, or SHORTCUTS), at a heading's anchor.
  async function go(id, anchor = '') {
    const my = ++seq;
    if (id === LESSONS_PAGE) {
      current = { page: id, anchor: '' };
      page.dataset.page = id;
      delete page.dataset.device;
      const frag = draw('# Lessons\n\nShort lessons you do in the app, each on a template song. Every step waits for you to do it. **Show me** does it for you.', id);
      const box = doc.createElement('div');
      await lessons.list(box);
      if (my !== seq) return;
      page.replaceChildren(frag, box);
      fillNav();
      page.scrollTop = 0;
      return;
    }
    let md;
    try { md = await textOf(id); } catch (e) { md = `# Not found\n\nThis page could not be read (${e.message}).`; }
    if (my !== seq) return;
    if (md == null) { id = 'contents'; md = await textOf(id); }
    current = { page: id, anchor };
    page.dataset.page = id;
    delete page.dataset.device;
    page.replaceChildren(draw(md, id));
    fillNav();
    reveal(anchor);
  }
  function reveal(anchor) {
    const el = anchor && page.querySelector(`#help-${CSS_ESCAPE(anchor)}`);
    if (el) { el.scrollIntoView({ block: 'start' }); el.classList.add('help-flash'); } else page.scrollTop = 0;
  }

  // Shows one device's page: what it does, its parameters and presets, made from its registry
  // entry.
  function device(kind) {
    ++seq;
    current = { page: 'device-reference', anchor: slug(nameOf(kind)), device: kind };
    page.dataset.page = 'device-reference';
    page.dataset.device = kind;
    const md = `${deviceMarkdown(kind, params).replace(/^### /, '# ')}\n\n[All devices](device-reference.md)`;
    page.replaceChildren(draw(md, 'device-reference'));
    if (desktopOnly(kind)) page.querySelector('h1')?.append(h(doc, 'span', 'help-tag', 'Desktop app'));
    fillNav();
    page.scrollTop = 0;
  }

  // Search results across the manual, the device reference, the shortcuts and the lessons.
  let searching = 0;
  async function find(q) {
    const my = ++searching;
    if (!q.trim()) { if (current) (current.device ? device(current.device) : go(current.page, current.anchor)); return; }
    const pages = [];
    for (const [id, , name] of [...PAGES, [SHORTCUTS, null, 'Shortcuts']]) {
      try { pages.push({ id, title: name, md: await textOf(id) }); } catch { /* a page that can't be read is left out */ }
    }
    try { pages.push(...await lessons.pages()); } catch { /* no lessons to search */ }
    if (my !== searching) return;
    const hits = search(pages, q);
    page.replaceChildren(h(doc, 'h1', null, hits.length ? `Results for “${q.trim()}”` : `Nothing found for “${q.trim()}”`));
    for (const r of hits) {
      const a = h(doc, 'a', 'help-hit');
      a.href = '#';
      a.append(h(doc, 'strong', null, r.heading), h(doc, 'small', null, `${r.title}${r.snippet ? `: ${r.snippet}` : ''}`));
      // A lesson's hit opens the Lessons tab, where it starts.
      a.onclick = (e) => { e.preventDefault(); input.value = ''; if (r.page.startsWith('lesson-')) go(LESSONS_PAGE); else go(r.page, r.anchor); };
      page.append(a);
    }
    delete page.dataset.device;
    page.dataset.page = 'search';
    page.scrollTop = 0;
  }
  input.oninput = () => find(input.value);

  // ---- Open and close ----

  function show(target = null) {
    const t = target || context() || {};
    box.hidden = false;
    open = true;
    // Keys reach it (Esc closes it) and still reach the song (Space plays).
    page.focus({ preventScroll: true });
    if (t.device && aboutOf(t.device)) device(t.device);
    else if (t.page) go(t.page, t.anchor || '');
    else if (current) (current.device ? device(current.device) : go(current.page, current.anchor));
    else go('getting-started');
  }
  function hide() {
    box.hidden = true;
    open = false;
    if (box.contains(doc.activeElement)) doc.activeElement.blur();
  }
  close.onclick = hide;
  box.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' || e.key === 'F1') { e.preventDefault(); e.stopPropagation(); hide(); return; }
    if (e.target === input) e.stopPropagation();
  });

  // ---- Hover help on device titles, and the device under the mouse ----

  let hovered = null; // the kind of the device card under the mouse
  eachDoc((d) => {
    d.addEventListener('pointerover', (e) => {
      const card = e.target.closest?.('.device[data-kind]');
      hovered = card?.dataset.kind || null;
      const t = e.target.closest?.('.dev-title');
      if (!t || !card || !card.contains(t) || t.dataset.help) return;
      const about = aboutOf(card.dataset.kind);
      if (!about) return;
      t.dataset.help = '1';
      const was = t.getAttribute('title');
      t.title = `${nameOf(card.dataset.kind)}: ${about}${was ? `\n\n${was}` : ''}\n\nF1 opens its page in the manual.`;
    }, true);
  });

  // F1: open on the device under the mouse, else on what the app says is in front; again: close.
  function toggle() {
    if (open) return hide();
    show(hovered && aboutOf(hovered) ? { device: hovered } : null);
  }

  // The palette finds the lessons: the list, and each one by name.
  commands.add({ id: 'lessons', name: 'Lessons: short hands-on lessons on the templates', run: () => show({ page: LESSONS_PAGE }) });
  for (const l of LESSONS) commands.add({ id: `lesson-${l.id}`, name: `Lesson: ${l.id.replace(/-/g, ' ').replace(/^./, (c) => c.toUpperCase())}`, run: () => lessons.start(l.id) });

  return {
    toggle, show, hide, go, device, lessons,
    get open() { return open; },
    get current() { return current; },
  };
}

// CSS.escape where there is one (ids made by slug() are safe already).
const CSS_ESCAPE = (s) => (globalThis.CSS?.escape ? globalThis.CSS.escape(s) : s);
