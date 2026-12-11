// Keyboard shortcuts you choose, and finding commands by typing (the command palette).
// Pure rules, tested in keymap.test.mjs; the shortcut editor (keys-ui.js) and the palette use
// them. Live's shortcuts are fixed; every one of Ripple's can be moved, and the choice is kept
// on this computer (localStorage), and can be carried to another as a JSON file.

export const KEYS_STORE = 'ripple-lite:keys';
export const RECENT_STORE = 'ripple-lite:recent-commands';
export const KEYS_FORMAT = 'ripple-keys/1';
export const RECENT_MAX = 12;

const MODS = ['Ctrl', 'Alt', 'Shift'];
// Keys that are only modifiers: pressing one alone binds nothing.
export const MODIFIER_KEYS = new Set(['Control', 'Alt', 'Shift', 'Meta', 'AltGraph', 'CapsLock', 'OS']);

// A key name as keyName (commands.js) makes it, with its modifiers in one order
// ("shift+ctrl+z" → "Ctrl+Shift+Z"); null if it is not a key.
export function normKey(name) {
  if (typeof name !== 'string') return null;
  const parts = name.split('+');
  // "Ctrl++" was "Ctrl" and "+": keyName names that key "=".
  if (name.endsWith('++')) { parts.splice(-2, 2, '='); }
  const key = parts.pop();
  if (!key || key.length > 24) return null;
  const mods = new Set();
  for (const p of parts) {
    const m = MODS.find((x) => x.toLowerCase() === p.trim().toLowerCase()) || (/^(cmd|meta|control)$/i.test(p.trim()) ? 'Ctrl' : null);
    if (!m) return null;
    mods.add(m);
  }
  const k = key.length === 1 ? key.toUpperCase() : key === ' ' ? 'Space' : key;
  return [...MODS.filter((m) => mods.has(m)), k].join('+');
}

// How a key is shown: as typed, but arrows as arrows.
const ARROWS = { ArrowLeft: '←', ArrowRight: '→', ArrowUp: '↑', ArrowDown: '↓' };
export const keyLabel = (k) => k.split('+').map((p) => ARROWS[p] || p).join('+');

// The overrides kept: id → keys, for the commands whose keys differ from their defaults.
// `list`: [{ id, keys, defaults }].
export function overridesOf(list) {
  const out = {};
  for (const c of list) {
    if (!c.defaults) continue;
    if (!sameKeys(c.keys || [], c.defaults)) out[c.id] = [...(c.keys || [])];
  }
  return out;
}
export const sameKeys = (a, b) => a.length === b.length && a.every((k, i) => k === b[i]);

// Reads overrides (from storage or an imported file): only known commands, only key names,
// no key twice on one command. Unknown ids are dropped (an older or newer app's commands).
export function cleanOverrides(raw, ids) {
  const out = {};
  if (!raw || typeof raw !== 'object') return out;
  for (const [id, keys] of Object.entries(raw)) {
    if (ids && !ids.has(id)) continue;
    if (!Array.isArray(keys)) continue;
    out[id] = [...new Set(keys.map(normKey).filter(Boolean))].slice(0, 8);
  }
  return out;
}

export function loadOverrides(storage = globalThis.localStorage) {
  try { return cleanOverrides(JSON.parse(storage?.getItem(KEYS_STORE) || '{}')); } catch { return {}; }
}
export function saveOverrides(overrides, storage = globalThis.localStorage) {
  try {
    if (Object.keys(overrides).length) storage?.setItem(KEYS_STORE, JSON.stringify(overrides));
    else storage?.removeItem(KEYS_STORE);
  } catch { /* private mode: kept for this visit */ }
}

// The file Export writes and Import reads.
export function exportKeys(overrides) {
  return JSON.stringify({ format: KEYS_FORMAT, bindings: overrides }, null, 2);
}
// → { overrides, dropped } or throws an Error with a message for people.
export function importKeys(text, ids) {
  let j;
  try { j = JSON.parse(text); } catch { throw new Error('This file is not a shortcuts file (it is not JSON).'); }
  if (!j || j.format !== KEYS_FORMAT || typeof j.bindings !== 'object' || !j.bindings) throw new Error('This file is not a Ripple Workspace shortcuts file.');
  const overrides = cleanOverrides(j.bindings, ids);
  return { overrides, dropped: Object.keys(j.bindings).length - Object.keys(overrides).length };
}

// The other commands a key is on (in the same registry), for the editor's warning.
export function conflictsOf(list, id, key) {
  return list.filter((c) => c.id !== id && (c.keys || []).includes(key));
}

// ---- Finding commands by typing ----

// How well `query` matches `text`: its letters in order (not next to each other), counted
// higher for letters that start words, run on from the last, or come early; null if they
// aren't all there. A whole word typed scores as its letters at word starts plus runs.
const GAP_COST = 0.5;
export function fuzzyScore(query, text) {
  const q = query.toLowerCase().replace(/\s+/g, '');
  if (!q) return 0;
  const t = text.toLowerCase();
  // Best placement by dynamic programming over (query letter, text position): a greedy match
  // can take an early letter mid-word and miss the word start that scores more.
  const n = q.length, m = t.length;
  if (n > m) return null;
  const start = (j) => j === 0 || /[^a-z0-9]/.test(t[j - 1]) || (text[j] >= 'A' && text[j] <= 'Z' && text[j - 1] >= 'a' && text[j - 1] <= 'z');
  let prev = new Array(m).fill(-Infinity);
  for (let i = 0; i < n; i++) {
    const cur = new Array(m).fill(-Infinity);
    // The best of prev[0..j-2], less a little for every letter skipped since it: letters close
    // together beat word starts scattered along a long name.
    let bestBefore = -Infinity;
    for (let j = i; j < m; j++) {
      if (j >= 2) bestBefore = Math.max(bestBefore - GAP_COST, prev[j - 2]);
      if (t[j] !== q[i]) continue;
      const here = (start(j) ? 8 : 1) - j * 0.02;
      if (i === 0) { cur[j] = here + (j === 0 ? 4 : 0); continue; }
      const run = j > 0 && prev[j - 1] > -Infinity ? prev[j - 1] + here + 5 : -Infinity;
      const gap = bestBefore > -Infinity ? bestBefore + here - 1 : -Infinity;
      cur[j] = Math.max(run, gap);
    }
    prev = cur;
  }
  const best = Math.max(...prev);
  return best === -Infinity ? null : best;
}

// The commands a palette shows for `query`: every command whose name (or id, or key) matches,
// best first; available ones before those that can't run now; recent ones (ids, most recent
// first) lifted. With nothing typed: the recent ones first, then the rest as they are listed.
export function rankCommands(list, query, { recent = [], available = () => true } = {}) {
  const rank = new Map(recent.map((id, i) => [id, i]));
  const q = query.trim();
  if (!q) {
    const head = recent.map((id) => list.find((c) => c.id === id)).filter(Boolean);
    const rest = list.filter((c) => !rank.has(c.id));
    return [...head, ...rest].sort((a, b) => Number(available(b)) - Number(available(a)));
  }
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const scored = [];
  for (const c of list) {
    // Every typed word must match the name somewhere (in order within the word), the id, or
    // one of its keys ("ctrl+d" finds what Ctrl+D does).
    let score = 0;
    let ok = true;
    for (const w of words) {
      const byName = fuzzyScore(w, c.name);
      const byId = c.id.includes(w) ? 6 : null;
      const byKey = (c.keys || []).some((k) => k.toLowerCase() === w) ? 30 : (c.keys || []).some((k) => k.toLowerCase().startsWith(w) && w.includes('+')) ? 12 : null;
      const s = Math.max(byName ?? -Infinity, byId ?? -Infinity, byKey ?? -Infinity);
      if (s === -Infinity) { ok = false; break; }
      score += s;
    }
    if (!ok) continue;
    // A whole-phrase match in the name, and shorter names, read as closer.
    if (c.name.toLowerCase().includes(q.toLowerCase())) score += 10;
    score -= c.name.length * 0.01;
    if (rank.has(c.id)) score += 6 - rank.get(c.id) * 0.3;
    scored.push({ c, score, on: available(c) });
  }
  scored.sort((a, b) => Number(b.on) - Number(a.on) || b.score - a.score);
  return scored.map((x) => x.c);
}

// The recent list after running `id`: it first, no repeats, at most RECENT_MAX.
export function pushRecent(recent, id) {
  return [id, ...recent.filter((x) => x !== id)].slice(0, RECENT_MAX);
}
export function loadRecent(storage = globalThis.localStorage) {
  try { const r = JSON.parse(storage?.getItem(RECENT_STORE) || '[]'); return Array.isArray(r) ? r.filter((x) => typeof x === 'string').slice(0, RECENT_MAX) : []; } catch { return []; }
}
export function saveRecent(recent, storage = globalThis.localStorage) {
  try { storage?.setItem(RECENT_STORE, JSON.stringify(recent)); } catch { /* private mode */ }
}

// The letters of `text` a query matched, for highlighting: indices, or [] for none.
export function matchedAt(query, text) {
  const q = query.toLowerCase().replace(/\s+/g, '');
  const t = text.toLowerCase();
  const out = [];
  let j = 0;
  for (const ch of q) {
    // Prefer a word start ahead, else the next letter.
    let at = -1;
    for (let k = j; k < t.length; k++) if (t[k] === ch && (k === 0 || /[^a-z0-9]/.test(t[k - 1]))) { at = k; break; }
    if (at < 0) at = t.indexOf(ch, j);
    if (at < 0) return [];
    out.push(at);
    j = at + 1;
  }
  return out;
}
