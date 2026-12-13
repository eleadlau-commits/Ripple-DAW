// The browser's rules, kept apart from its looks: the tree of entries, which rows show (open
// folders), how the arrow keys move through them, and search over thousands of entries as you
// type. node --test app/web/lite/browser-index.test.mjs

// A node: { id, name, kind, parent (id or null), children?: [ids] (a folder), ...data }.
// `kind` says what loading it does (browser.js); a node with `children` is a folder, and some
// folders load too (a device, with its presets inside).

// The tree: nodes by id, the roots in order.
export class Tree {
  constructor() {
    this.nodes = new Map();
    this.roots = [];
  }

  // Adds (or replaces) a node under `parent` (null: a root). Returns it.
  add(node) {
    const old = this.nodes.get(node.id);
    if (old?.children && !node.children) node.children = old.children;
    this.nodes.set(node.id, node);
    const list = node.parent == null ? this.roots : this.folder(node.parent).children;
    // A node already in the tree is in its parent's list: only a new one (or one that moved)
    // needs adding, so filling a folder of 20,000 files doesn't search the list each time.
    const moved = old && (old.parent ?? null) !== (node.parent ?? null);
    if (moved) {
      const was = old.parent == null ? this.roots : this.nodes.get(old.parent)?.children;
      const i = was ? was.indexOf(node.id) : -1;
      if (i >= 0) was.splice(i, 1);
    }
    if ((!old || moved) && !(moved && list.includes(node.id))) list.push(node.id);
    return node;
  }

  folder(id) {
    const f = this.nodes.get(id);
    if (!f) throw new Error(`no folder ${id}`);
    f.children ||= [];
    return f;
  }

  // Takes a folder's children away (and theirs): before it is filled again.
  clear(id) {
    const f = this.nodes.get(id);
    if (!f?.children) return;
    const stack = [...f.children];
    while (stack.length) {
      const c = this.nodes.get(stack.pop());
      if (!c) continue;
      if (c.children) stack.push(...c.children);
      this.nodes.delete(c.id);
    }
    f.children = [];
  }

  remove(id) {
    const n = this.nodes.get(id);
    if (!n) return;
    this.clear(id);
    this.nodes.delete(id);
    const list = n.parent == null ? this.roots : this.nodes.get(n.parent)?.children;
    if (list) list.splice(list.indexOf(id), 1);
  }

  get(id) { return this.nodes.get(id) || null; }

  // The folders from the root down to (not including) the node.
  path(id) {
    const out = [];
    for (let n = this.get(this.get(id)?.parent); n; n = this.get(n.parent)) out.unshift(n);
    return out;
  }

  // Every node below `id` (or every node), depth first, as rows { id, depth }.
  all(id = null) {
    const out = [];
    const walk = (ids, depth) => { for (const c of ids) { out.push({ id: c, depth }); const n = this.nodes.get(c); if (n?.children) walk(n.children, depth + 1); } };
    walk(id == null ? this.roots : this.get(id)?.children || [], 0);
    return out;
  }
}

export const isFolder = (n) => !!n && (Array.isArray(n.children) || !!n.lazy);

// The rows that show below `top` (a node id; null: the roots): each child, and inside each open
// folder its children, depth first. [{ id, depth }]
export function visibleRows(tree, top, open) {
  const out = [];
  const start = top == null ? tree.roots : tree.get(top)?.children || [];
  // Iterative, so a deep tree can't overflow the stack.
  const stack = [];
  for (let i = start.length - 1; i >= 0; i--) stack.push([start[i], 0]);
  while (stack.length) {
    const [id, depth] = stack.pop();
    const n = tree.get(id);
    if (!n) continue;
    out.push({ id, depth });
    if (n.children && open.has(id)) for (let i = n.children.length - 1; i >= 0; i--) stack.push([n.children[i], depth + 1]);
  }
  return out;
}

// What an arrow key does on the rows (as in Ableton's browser): up and down move; right opens a
// closed folder, or steps into an open one; left closes an open folder, or steps out to its
// parent. Returns { index, open?: id, close?: id } (the new selected row, and a folder to open
// or close); null for a key it doesn't take.
export function navigate(tree, rows, index, key, open) {
  const row = rows[index];
  const n = row && tree.get(row.id);
  if (key === 'ArrowDown') return { index: Math.min(rows.length - 1, index + 1) };
  if (key === 'ArrowUp') return { index: Math.max(0, index - 1) };
  if (key === 'Home') return { index: 0 };
  if (key === 'End') return { index: Math.max(0, rows.length - 1) };
  if (!n) return null;
  if (key === 'ArrowRight') {
    if (!isFolder(n)) return { index };
    if (!open.has(n.id)) return { index, open: n.id };
    const next = rows[index + 1];
    return { index: next && next.depth > row.depth ? index + 1 : index };
  }
  if (key === 'ArrowLeft') {
    if (isFolder(n) && open.has(n.id)) return { index, close: n.id };
    for (let i = index - 1; i >= 0; i--) if (rows[i].depth < row.depth) return { index: i };
    return { index };
  }
  return null;
}

// ---- Search ----

const fold = (s) => s.toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '');

// A search index over nodes: built once (the lowercased name and the folders it's in, per
// entry, in flat arrays), then each query is a scan of plain strings, which takes well under a
// millisecond for thousands of entries. Folders are searched too (a device, a plug-in folder).
export function buildIndex(tree, { skip = () => false } = {}) {
  const ids = [], names = [], hays = [];
  // Depth first, carrying each folder's folded path down, so every name is folded once.
  const stack = [];
  for (let i = tree.roots.length - 1; i >= 0; i--) stack.push([tree.roots[i], '']);
  while (stack.length) {
    const [id, path] = stack.pop();
    const n = tree.get(id);
    if (!n) continue;
    const name = fold(n.name);
    if (!n.unsearchable && !skip(n)) {
      ids.push(id);
      names.push(name);
      hays.push(`${name} ${fold(n.tags || '')} ${path}`);
    }
    if (n.children) {
      const inner = path ? `${path} ${name}` : name;
      for (let i = n.children.length - 1; i >= 0; i--) stack.push([n.children[i], inner]);
    }
  }
  return { ids, names, hays };
}

// How well an entry matches: lower is better; -1: it doesn't. Every word of the query has to
// be in its name or its folders; a name that starts with the query beats a word in the name
// starting with it, which beats the query anywhere in the name, which beats a folder's name.
export function score(name, hay, words, whole) {
  for (const w of words) if (!hay.includes(w)) return -1;
  if (name.startsWith(whole)) return 0;
  if (name.includes(` ${words[0]}`) || name.includes(`-${words[0]}`) || name.includes(`_${words[0]}`)) return 1;
  if (words.every((w) => name.includes(w))) return 2;
  return 3;
}

// The ids that match `query`, best first (then shorter names, then by name), at most `limit`.
// `bias(id)`, when given, is added to each hit's score: what fits the selection ranks higher.
export function search(index, query, limit = 2000, bias = null) {
  const whole = fold(query).trim().replace(/\s+/g, ' ');
  if (!whole) return [];
  const words = whole.split(' ');
  const hits = [];
  const { ids, names, hays } = index;
  for (let i = 0; i < ids.length; i++) {
    const s = score(names[i], hays[i], words, whole);
    if (s >= 0) hits.push([bias ? s + bias(ids[i]) : s, i]);
  }
  hits.sort((a, b) => a[0] - b[0] || names[a[1]].length - names[b[1]].length || (names[a[1]] < names[b[1]] ? -1 : names[a[1]] > names[b[1]] ? 1 : 0));
  return hits.slice(0, limit).map(([, i]) => ids[i]);
}

// ---- The virtual list ----

// The rows a list `height` px tall shows when scrolled to `scrollTop`, with `overscan` rows
// either side: [first, last) indexes into `count` rows of `rowH` px.
export function windowOf(count, rowH, scrollTop, height, overscan = 6) {
  const first = Math.max(0, Math.floor(scrollTop / rowH) - overscan);
  const last = Math.min(count, Math.ceil((scrollTop + height) / rowH) + overscan);
  return [first, Math.max(first, last)];
}

// The scrollTop that shows row `index` (unchanged if it shows already).
export function scrollTo(index, rowH, scrollTop, height) {
  const top = index * rowH;
  if (top < scrollTop) return top;
  if (top + rowH > scrollTop + height) return top + rowH - height;
  return scrollTop;
}
