// The manual's pages and the small Markdown it is written in: the rules the Help panel (help.js)
// draws with, kept apart from the page so they are tested in node (help.test.mjs). The text is
// docs/manual/*.md; the device reference and the shortcut sheet are made from the app itself.

// The manual's pages in reading order: [id, file, title]. `contents` is docs/manual/README.md.
export const PAGES = [
  ['contents', 'README.md', 'Contents'],
  ['getting-started', 'getting-started.md', 'Getting started'],
  ['arrangement', 'arrangement.md', 'The Arrangement'],
  ['session', 'session.md', 'The Session View'],
  ['recording', 'recording.md', 'Recording'],
  ['devices', 'devices.md', 'Devices'],
  ['mixer', 'mixer.md', 'The mixer'],
  ['controllers', 'controllers.md', 'Controllers'],
  ['desktop', 'desktop.md', 'The desktop app'],
  ['device-reference', 'device-reference.md', 'Device reference'],
  ['testing', 'testing.md', 'Testing on your hardware'],
];
// The panel's own page, made from the commands.
export const SHORTCUTS = 'shortcuts';
export const pageOfFile = (file) => PAGES.find((p) => p[1] === file)?.[0] || null;
export const fileOfPage = (id) => PAGES.find((p) => p[0] === id)?.[1] || null;

// A heading's anchor, as GitHub makes it (core/devices/about.js slug, the same rule).
export const slug = (text) => String(text).trim().toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, '').replace(/\s/g, '-');

// Markdown to blocks: { type: 'h', level, text, id } | { type: 'p', text } | { type: 'ul' | 'ol',
// items: [text] } | { type: 'code', text }. Only what the manual uses: #-headings, paragraphs,
// lists (- or 1.), fenced code; inline text stays as written (see inline()).
export function parseBlocks(md) {
  const out = [];
  const lines = String(md).replace(/\r\n?/g, '\n').split('\n');
  let para = null;
  let list = null;
  const end = () => { para = null; list = null; };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^```/.test(line)) {
      end();
      const body = [];
      for (i++; i < lines.length && !/^```/.test(lines[i]); i++) body.push(lines[i]);
      out.push({ type: 'code', text: body.join('\n') });
      continue;
    }
    const h = /^(#{1,6})\s+(.*)$/.exec(line);
    if (h) { end(); out.push({ type: 'h', level: h[1].length, text: h[2].trim(), id: slug(h[2]) }); continue; }
    if (!line.trim()) { end(); continue; }
    const li = /^\s*(-|\*|\d+\.)\s+(.*)$/.exec(line);
    if (li) {
      const type = /\d/.test(li[1]) ? 'ol' : 'ul';
      if (!list || list.type !== type) { para = null; list = { type, items: [] }; out.push(list); }
      list.items.push(li[2]);
      continue;
    }
    if (list && /^\s+\S/.test(line)) { list.items[list.items.length - 1] += ` ${line.trim()}`; continue; }
    if (para) { para.text += ` ${line.trim()}`; continue; }
    list = null;
    para = { type: 'p', text: line.trim() };
    out.push(para);
  }
  return out;
}

// Inline text to runs: { text } | { b: text } | { code: text } | { link: text, href }.
export function inline(text) {
  const out = [];
  const re = /\*\*([^*]+)\*\*|`([^`]+)`|\[([^\]]+)\]\(([^)\s]+)\)/g;
  let at = 0;
  for (let m; (m = re.exec(text));) {
    if (m.index > at) out.push({ text: text.slice(at, m.index) });
    if (m[1] != null) out.push({ b: m[1] });
    else if (m[2] != null) out.push({ code: m[2] });
    else out.push({ link: m[3], href: m[4] });
    at = m.index + m[0].length;
  }
  if (at < text.length) out.push({ text: text.slice(at) });
  return out;
}

// Every link in a page's Markdown: [href].
export function linksOf(md) {
  const out = [];
  for (const b of parseBlocks(md)) {
    for (const t of b.type === 'ul' || b.type === 'ol' ? b.items : b.type === 'code' ? [] : [b.text]) {
      for (const r of inline(t)) if (r.href) out.push(r.href);
    }
  }
  return out;
}

// Where a link goes from the page `from`: { page, anchor } inside the manual, { url } outside
// it, or null when it names no page of the manual.
export function resolveLink(href, from) {
  if (/^https?:\/\//.test(href)) return { url: href };
  const [file, anchor = ''] = href.split('#');
  const page = file ? pageOfFile(file.replace(/^\.\//, '')) : from;
  return page ? { page, anchor } : null;
}

// The headings' anchors of a page's Markdown.
export const anchorsOf = (md) => new Set(parseBlocks(md).filter((b) => b.type === 'h').map((b) => b.id));

// Search: the sections (a heading and the text under it, up to the next heading of its level or
// higher) of the given pages whose text holds every word typed, best first (words in the heading
// count more). pages: [{ id, title, md }] → [{ page, anchor, title, heading, snippet }].
export function search(pages, query, limit = 30) {
  const words = String(query).toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const hits = [];
  for (const p of pages) {
    let cur = { heading: p.title, anchor: '', text: '' };
    const sections = [cur];
    for (const b of parseBlocks(p.md)) {
      if (b.type === 'h') { cur = { heading: b.text, anchor: b.level === 1 ? '' : b.id, text: '' }; sections.push(cur); continue; }
      cur.text += ` ${b.type === 'ul' || b.type === 'ol' ? b.items.join(' ') : b.text}`;
    }
    for (const s of sections) {
      const head = s.heading.toLowerCase();
      const body = plain(s.text).toLowerCase();
      if (!words.every((w) => head.includes(w) || body.includes(w))) continue;
      const score = words.reduce((n, w) => n + (head.includes(w) ? 10 : 0) + (body.includes(w) ? 1 : 0), 0) - s.heading.length * 0.01;
      const at = Math.max(0, body.indexOf(words[0]) - 40);
      const snippet = plain(s.text).trim().slice(at, at + 120).trim();
      hits.push({ page: p.id, anchor: s.anchor, title: p.title, heading: s.heading, snippet, score });
    }
  }
  return hits.sort((a, b) => b.score - a.score).slice(0, limit);
}
// Inline Markdown as the words it shows.
export const plain = (text) => inline(text).map((r) => r.text ?? r.b ?? r.code ?? r.link).join('');

// The shortcut sheet, in Markdown, from the app's commands ([{ id, name, keys }]): a section per
// group, a line per command that has keys, its keys as they are now. `label(key)` shows a key
// (keymap.js keyLabel). Commands without keys are left out: the palette (Ctrl+K) finds them.
// The shortcut sheet's note for people who know Ableton Live: the keys are Live's where Live has
// them (its manual's Live Keyboard Shortcuts), and notes are named as Live names them.
export const LIVE_KEYS = '**Live keys:** where Live has a key for something, it is the same here: **Ctrl+T** audio track, **Ctrl+Shift+T** MIDI track, **Ctrl+Alt+T** return track, **Ctrl+N** new song, **Ctrl+Alt+U** take lanes. Notes are named as in Live: middle C (60) is C3.';

export function shortcutsMarkdown(list, label = (k) => k, groupOf = () => 'General') {
  const groups = new Map();
  for (const c of list) {
    if (!c.keys?.length) continue;
    const g = groupOf(c);
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g).push(c);
  }
  const out = ['# Keyboard shortcuts', '', 'Every command that has keys, on the keys it has now. Change them with **Ctrl+,** (Keyboard shortcuts). The command palette (**Ctrl+K**) finds every command, with keys or without.', '', LIVE_KEYS];
  for (const [g, cs] of groups) {
    out.push('', `## ${g}`, '');
    for (const c of cs) out.push(`- ${c.keys.map((k) => `\`${label(k)}\``).join(', ')}: ${c.name}`);
  }
  return out.join('\n');
}
