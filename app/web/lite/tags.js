// The browser's labels, as Live 12 has them: Collections (seven coloured ones, toggled with the
// keys 1 to 7 on the selected item, 0 clears) and tags of your own (words like "warm" or "kick",
// filtered by clicking a tag or searching "#warm"). Kept in the person's library (library.js
// store 'tags'), one record per item: { key (the item's id), colors: [1..7], tags: [words] }.
// Plain functions so Node tests them: node --test app/web/lite/tags.test.mjs

export const COLLECTIONS = [
  { n: 1, name: 'Favorites', color: '#ff5c6c' },
  { n: 2, name: 'Orange', color: '#ff9f43' },
  { n: 3, name: 'Yellow', color: '#f5e663' },
  { n: 4, name: 'Green', color: '#5ee3a1' },
  { n: 5, name: 'Blue', color: '#5aa9ff' },
  { n: 6, name: 'Purple', color: '#b77dff' },
  { n: 7, name: 'Gray', color: '#9aa0ad' },
];
export const MAX_TAGS = 16; // per item
const blank = (key) => ({ key, colors: [], tags: [] });

// A tag as kept: lower case, words joined by a dash, at most 32 characters; '' if nothing's left.
export function normTag(s) {
  return String(s ?? '').toLowerCase().replace(/^#+/, '').trim().replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-+|-+$/g, '').slice(0, 32);
}

// A record made valid (or a blank one for `key`).
export function markOf(rec, key = rec?.key) {
  const colors = [...new Set((Array.isArray(rec?.colors) ? rec.colors : []).map(Number).filter((n) => COLLECTIONS.some((c) => c.n === n)))].sort();
  const tags = [...new Set((Array.isArray(rec?.tags) ? rec.tags : []).map(normTag).filter(Boolean))].slice(0, MAX_TAGS).sort();
  return { ...blank(key), ...(rec?.name ? { name: String(rec.name) } : {}), colors, tags };
}

export const isBlank = (rec) => !rec || (!rec.colors.length && !rec.tags.length);

// Collection n on or off (0: every collection off).
export function toggleColor(rec, n) {
  const r = markOf(rec);
  if (n === 0) return { ...r, colors: [] };
  return markOf({ ...r, colors: r.colors.includes(n) ? r.colors.filter((c) => c !== n) : [...r.colors, n] });
}

export const addTag = (rec, tag) => markOf({ ...markOf(rec), tags: [...markOf(rec).tags, tag] });
export const removeTag = (rec, tag) => markOf({ ...markOf(rec), tags: markOf(rec).tags.filter((t) => t !== normTag(tag)) });

// Every tag in use, most used first (then by name): [{ tag, count }].
export function allTags(marks) {
  const n = new Map();
  for (const r of marks.values()) for (const t of r.tags) n.set(t, (n.get(t) || 0) + 1);
  return [...n].map(([tag, count]) => ({ tag, count })).sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag));
}

// A search split into its words and its #tags: { text, tags }.
export function parseQuery(q) {
  const tags = [], words = [];
  for (const w of String(q || '').trim().split(/\s+/).filter(Boolean)) {
    if (w.startsWith('#') && normTag(w)) tags.push(normTag(w));
    else words.push(w);
  }
  return { text: words.join(' '), tags };
}

// Whether an item's record has every one of `tags` and, if given, collection `color`.
export function matches(rec, { tags = [], color = null } = {}) {
  if (color != null && !rec?.colors.includes(color)) return false;
  return tags.every((t) => rec?.tags.includes(t));
}

// The ids (in `order`) whose records match.
export function filterIds(order, marks, filter) {
  return order.filter((id) => matches(marks.get(id), filter));
}
