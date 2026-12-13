// The patch view: a patch device's Pure Data patch drawn as boxes and wires, read from its text
// (pd-patchtext.js), and edited in the app. The card's Patch tab shows it small (patchPreview);
// a click opens the editor over the page (openEditor):
//
// - double-click a box to type in it (Enter keeps it, Esc leaves it as it was); a number box
//   opens its settings (width, range, label, receive and send names);
// - Object, Message, Number and Comment add a box; Delete (or the key) removes the selected
//   boxes or wire; drag a box to move it; drag from an outlet to an inlet to wire them;
// - Open goes into a subpatch, or into an abstraction the patch carries (patch.files: the song
//   carries them; Add… brings .pd files in from the computer, and in the desktop app the
//   Patches folder holds them beside the patch).
//
// Each change is one undo step on the song (the card's load: its parameters keep their
// positions by name), and writes the text Pd 0.56 writes after the same edit (ripple-pd's
// edit_tests hold it to Pd itself). Ctrl+Z and Ctrl+Shift+Z work in the editor as anywhere.

import * as T from './pd-patchtext.js';

const CHAR_W = 7, LINE_H = 16, PAD = 3, IO_W = 7, IO_H = 3, COMMENT_CHARS = 60;

const NS = 'http://www.w3.org/2000/svg';
const svgEl = (tag, attrs = {}, cls) => {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  if (cls) e.setAttribute('class', cls);
  return e;
};

// ---- Geometry: where each box and its inlets and outlets are (Pd's own sizes at font 12) ----

function wrap(text, cols) {
  const out = [];
  for (const para of text.split('\n')) {
    let lineText = '';
    for (const word of para.split(' ')) {
      if (lineText && lineText.length + 1 + word.length > cols) { out.push(lineText); lineText = word; } else lineText = lineText ? `${lineText} ${word}` : word;
    }
    out.push(lineText);
  }
  return out;
}

// [{ x, y, w, h, lines, ins, outs, kind, signal }] for a canvas's boxes.
export function layout(c) {
  return c.boxes.map((b, k) => {
    const [ins, outs] = T.boxIO(c, k);
    const text = T.shownText(b);
    const cols = b.width > 0 ? b.width : b.kind === 'text' ? COMMENT_CHARS : COMMENT_CHARS;
    const lines = b.kind === 'floatatom' || b.kind === 'symbolatom' || b.kind === 'listbox' ? [text] : wrap(text, cols);
    const chars = b.width > 0 ? b.width : Math.max(b.kind === 'text' ? 1 : 3, ...lines.map((l) => l.length));
    const w = Math.max(chars * CHAR_W + 2 * PAD, Math.max(ins, outs) * (IO_W + 4) - 4);
    const h = lines.length * LINE_H + 2 * PAD - 2;
    const name = b.kind === 'obj' ? b.atoms[0]?.v : '';
    return { x: b.x, y: b.y, w, h, lines, ins, outs, kind: b.kind, sub: !!b.canvas, signal: typeof name === 'string' && name.endsWith('~') };
  });
}

const ioX = (g, k, n) => g.x + (n > 1 ? ((g.w - IO_W) * k) / (n - 1) : 0);

// The canvas's size: its boxes' extent.
function extent(geo) {
  let x0 = 0, y0 = 0, x1 = 200, y1 = 100;
  for (const g of geo) { x0 = Math.min(x0, g.x); y0 = Math.min(y0, g.y); x1 = Math.max(x1, g.x + g.w); y1 = Math.max(y1, g.y + g.h); }
  return { x0: x0 - 10, y0: y0 - 10, x1: x1 + 20, y1: y1 + 20 };
}

// Draws a canvas into `svg`: its wires, then its boxes. `sel` the selected box numbers, `wire`
// the selected wire. Returns the geometry.
function draw(svg, c, { sel = new Set(), wire = null } = {}) {
  const geo = layout(c);
  svg.replaceChildren();
  const wires = svgEl('g', {}, 'pdv-wires');
  c.wires.forEach((w, n) => {
    const a = geo[w.a], b = geo[w.b];
    if (!a || !b) return;
    const x1 = ioX(a, w.o, a.outs) + IO_W / 2, y1 = a.y + a.h, x2 = ioX(b, w.i, b.ins) + IO_W / 2, y2 = b.y;
    const on = wire && wire.a === w.a && wire.o === w.o && wire.b === w.b && wire.i === w.i;
    const l = svgEl('line', { x1, y1, x2, y2 }, `pdv-wire${a.signal ? ' sig' : ''}${on ? ' on' : ''}`);
    l.dataset.wire = String(n);
    const hit = svgEl('line', { x1, y1, x2, y2 }, 'pdv-wirehit');
    hit.dataset.wire = String(n);
    wires.append(l, hit);
  });
  svg.append(wires);
  geo.forEach((g, k) => {
    const grp = svgEl('g', { transform: `translate(${g.x} ${g.y})` }, `pdv-box ${g.kind}${g.sub ? ' sub' : ''}${sel.has(k) ? ' on' : ''}`);
    grp.dataset.box = String(k);
    if (g.kind === 'msg') grp.append(svgEl('path', { d: `M0 0H${g.w + 4}L${g.w} 4V${g.h - 4}L${g.w + 4} ${g.h}H0Z` }, 'pdv-frame'));
    else if (g.kind === 'floatatom' || g.kind === 'symbolatom' || g.kind === 'listbox') grp.append(svgEl('path', { d: `M0 0H${g.w - 4}L${g.w} 4V${g.h}H0Z` }, 'pdv-frame'));
    else if (g.kind !== 'text') grp.append(svgEl('rect', { x: 0, y: 0, width: g.w, height: g.h }, 'pdv-frame'));
    else grp.append(svgEl('rect', { x: 0, y: 0, width: g.w, height: g.h }, 'pdv-frame comment'));
    g.lines.forEach((t, i) => {
      const tx = svgEl('text', { x: PAD, y: PAD + (i + 1) * LINE_H - 4 }, 'pdv-text');
      tx.textContent = t;
      grp.append(tx);
    });
    for (let i = 0; i < g.ins; i++) { const r = svgEl('rect', { x: ioX(g, i, g.ins) - g.x, y: 0, width: IO_W, height: IO_H }, 'pdv-in'); r.dataset.inlet = String(i); grp.append(r); }
    for (let i = 0; i < g.outs; i++) {
      const r = svgEl('rect', { x: ioX(g, i, g.outs) - g.x, y: g.h - IO_H, width: IO_W, height: IO_H }, 'pdv-out');
      r.dataset.outlet = String(i);
      // A larger target to grab an outlet by.
      const hit = svgEl('rect', { x: ioX(g, i, g.outs) - g.x - 2, y: g.h - IO_H - 3, width: IO_W + 4, height: IO_H + 6 }, 'pdv-outhit');
      hit.dataset.outlet = String(i);
      grp.append(r, hit);
    }
    svg.append(grp);
  });
  return geo;
}

// ---- Styles (kept with the view) ----

let styled = false;
function style() {
  if (styled || typeof document === 'undefined') return;
  styled = true;
  const s = document.createElement('style');
  s.textContent = `
.pdv-preview { display: block; height: clamp(92px, calc(var(--dev-h, 190px) - 104px), 560px); width: clamp(200px, min(calc((var(--dev-h, 190px) - 104px) * 2.8), calc(100vw - var(--browser-w, 0px) - 560px)), 1100px); background: rgba(0,0,0,0.22); border: 1px solid rgba(255,255,255,0.08); border-radius: 6px; cursor: zoom-in; }
.pdv-previewrow { display: flex; align-items: flex-start; gap: 8px; }
.pdv-svg text, .pdv-preview text { font: 12px/1 ui-monospace, "DejaVu Sans Mono", Menlo, monospace; fill: var(--text, #e8eaf0); white-space: pre; }
.pdv-text { pointer-events: none; }
.pdv-svg { user-select: none; }
.pdv-frame { fill: rgba(255,255,255,0.04); stroke: rgba(232,234,240,0.55); stroke-width: 1; }
.pdv-frame.comment { fill: transparent; stroke: none; }
.pdv-box.text text { fill: var(--muted, #8a90a0); }
.pdv-box.sub .pdv-frame { stroke: var(--accent, #46d1e0); }
.pdv-box.on .pdv-frame { stroke: var(--accent, #46d1e0); stroke-width: 2; }
.pdv-box.on.text .pdv-frame { stroke: var(--accent, #46d1e0); stroke-dasharray: 3 3; stroke-width: 1; }
.pdv-in, .pdv-out { fill: rgba(232,234,240,0.8); }
.pdv-outhit { fill: transparent; cursor: crosshair; }
.pdv-wire { stroke: rgba(232,234,240,0.6); stroke-width: 1; }
.pdv-wire.sig { stroke-width: 2; }
.pdv-wire.on { stroke: var(--accent, #46d1e0); }
.pdv-wirehit { stroke: transparent; stroke-width: 8; cursor: pointer; }
.pdv-drag { stroke: var(--accent, #46d1e0); stroke-width: 1.5; stroke-dasharray: 4 3; }
.pdv-overlay { position: fixed; inset: 0; z-index: 20; pointer-events: none; }
.pdv-panel { position: absolute; pointer-events: auto; width: min(1100px, calc(100vw - 24px)); height: min(720px, calc(100vh - 24px)); min-width: min(480px, calc(100vw - 24px)); min-height: min(280px, calc(100vh - 24px)); max-width: calc(100vw - 16px); max-height: calc(100vh - 16px); resize: both; background: var(--panel, #12141a); border: 1px solid #333949; border-radius: 12px; box-shadow: 0 20px 60px rgba(0,0,0,0.6); display: grid; grid-template-rows: auto auto 1fr auto; overflow: hidden; }
.pdv-head { display: flex; align-items: center; gap: 8px; padding: 10px 14px; border-bottom: 1px solid var(--line, #22262f); flex-wrap: wrap; cursor: grab; }
.pdv-panel.moving .pdv-head { cursor: grabbing; }
.pdv-head button { cursor: pointer; }
.pdv-head h2 { margin: 0 8px 0 0; font-size: 14px; font-weight: 600; }
.pdv-crumbs { display: flex; gap: 4px; align-items: center; font-size: 12px; color: var(--muted, #8a90a0); }
.pdv-crumbs button { background: none; border: none; color: var(--accent, #46d1e0); cursor: pointer; padding: 0 2px; font: inherit; }
.pdv-tools { display: flex; gap: 6px; padding: 8px 14px; border-bottom: 1px solid var(--line, #22262f); flex-wrap: wrap; align-items: center; }
.pdv-tools button, .pdv-head button.pdv-close { font-size: 12px; padding: 3px 10px; border-radius: 6px; background: rgba(255,255,255,0.06); border: 1px solid rgba(255,255,255,0.14); color: inherit; cursor: pointer; }
.pdv-tools button:disabled { opacity: 0.4; cursor: default; }
.pdv-tools .gap { flex: 1; }
.pdv-files { display: flex; gap: 4px; align-items: center; font-size: 12px; color: var(--muted, #8a90a0); }
.pdv-file { display: inline-flex; gap: 2px; align-items: center; background: rgba(255,255,255,0.06); border-radius: 5px; padding: 1px 2px 1px 6px; color: var(--text, #e8eaf0); }
.pdv-file button { padding: 0 5px; border: none; background: none; }
.pdv-scroll { overflow: auto; position: relative; background: #0d0f14; }
.pdv-svg { display: block; }
.pdv-edit { position: absolute; font: 12px/16px ui-monospace, "DejaVu Sans Mono", Menlo, monospace; background: #0b0c10; color: var(--text, #e8eaf0); border: 1px solid var(--accent, #46d1e0); border-radius: 2px; padding: 2px 3px; resize: none; outline: none; z-index: 2; }
.pdv-form { position: absolute; z-index: 2; background: var(--panel-2, #181b23); border: 1px solid #333949; border-radius: 8px; padding: 10px; display: grid; grid-template-columns: auto auto; gap: 6px 8px; font-size: 12px; box-shadow: 0 8px 24px rgba(0,0,0,0.5); }
.pdv-form input { width: 110px; background: #0b0c10; color: inherit; border: 1px solid var(--line, #22262f); border-radius: 4px; padding: 2px 4px; font: inherit; }
.pdv-form .row { grid-column: 1 / 3; display: flex; justify-content: flex-end; gap: 6px; }
.pdv-hint { padding: 6px 14px; font-size: 11px; color: var(--muted, #8a90a0); border-top: 1px solid var(--line, #22262f); }
.pdv-error { padding: 20px; color: #e8a33a; font-size: 13px; }
`;
  document.head.append(s);
}

// ---- The card's preview ----

// The patch drawn small, fitted to its box; clicking it opens the editor. `h` the card kit's
// element maker.
export function patchPreview({ h, patch, open }) {
  style();
  const row = h('div', 'pdv-previewrow');
  let parsed = null;
  try { parsed = T.parsePatch(patch?.text); } catch { /* shown as a note */ }
  if (!parsed) {
    row.append(h('small', 'pd-note', 'This patch can’t be read.'));
    return row;
  }
  const svg = svgEl('svg', {}, 'pdv-preview');
  const geo = draw(svg, parsed.root);
  const e = extent(geo);
  svg.setAttribute('viewBox', `${e.x0} ${e.y0} ${e.x1 - e.x0} ${e.y1 - e.y0}`);
  svg.setAttribute('preserveAspectRatio', 'xMidYMid meet');
  svg.addEventListener('click', (ev) => { ev.stopPropagation(); open(); });
  const files = Object.keys(patch.files || {});
  const side = h('div', 'pd-note');
  side.textContent = `${parsed.root.boxes.length} boxes${files.length ? ` · ${files.length} abstraction${files.length === 1 ? '' : 's'}` : ''}`;
  const btn = h('button', 'dev-on text pd-open', 'Edit patch');
  btn.title = 'Open the patch to edit its boxes and wires';
  btn.onclick = (ev) => { ev.stopPropagation(); open(); };
  const col = h('div', 'pdv-side');
  col.append(btn, side);
  row.append(svg, col);
  return row;
}

// ---- The editor ----

// .pd files chosen from the computer: [{ name, text }].
function chooseFiles(multiple = true) {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.pd';
    input.multiple = multiple;
    input.onchange = async () => resolve(await Promise.all([...(input.files || [])].map(async (f) => ({ name: f.name, text: await f.text() }))));
    input.click();
  });
}

let current = null; // the open editor (one at a time)
let placed = null; // where the editor was last moved to ({ x, y }), for the next one

// Where a floating panel `w` × `h` goes in a window `W` × `H`: at `at` ({ x, y }, its top left)
// if given, else centred; always inside the window, `margin` px from its edges where it fits.
export function placePanel(w, h, W, H, at = null, margin = 8) {
  const fit = (p, size, room) => {
    if (size + 2 * margin > room) return Math.round(Math.max(0, (room - size) / 2));
    return Math.round(Math.min(Math.max(p, margin), room - size - margin));
  };
  const x = at ? at.x : (W - w) / 2, y = at ? at.y : (H - h) / 2;
  return { x: fit(x, w, W), y: fit(y, h, H) };
}

// Opens the editor in a floating panel inside the window (moved by its head, sized by its corner;
// the page stays usable around it, and the editor has the keys while it has the focus). `getPatch()` the device's patch now ({ name, text, files }),
// or null once the device is gone; `save(patch, label)` sets it as one undo step; `song` for
// undo and for following changes; `title` the device's name.
export function openEditor({ song, title, getPatch, save }) {
  style();
  current?.close();
  const st = { file: null, path: [], sel: new Set(), wire: null, parsed: null, text: null, geo: [] };
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
  const overlay = el('div', 'pdv-overlay');
  const panel = el('div', 'pdv-panel');
  panel.tabIndex = -1;
  overlay.append(panel);
  const head = el('div', 'pdv-head');
  const h2 = el('h2');
  const crumbs = el('div', 'pdv-crumbs');
  const filesEl = el('div', 'pdv-files');
  const close = el('button', 'pdv-close', 'Close');
  close.title = 'Close the editor (Esc)';
  const spacer = el('span');
  spacer.style.flex = '1';
  head.append(h2, crumbs, spacer, filesEl, close);
  const tools = el('div', 'pdv-tools');
  const tool = (label, tip, fn) => { const b = el('button', null, label); b.title = tip; b.dataset.tool = label; b.onclick = (e) => { e.stopPropagation(); fn(); }; tools.append(b); return b; };
  const scroll = el('div', 'pdv-scroll');
  const svg = svgEl('svg', {}, 'pdv-svg');
  scroll.append(svg);
  const hint = el('div', 'pdv-hint', 'Double-click a box to type in it. Drag a box to move it, or from an outlet to an inlet to wire them. Delete removes what is selected.');
  panel.append(head, tools, scroll, hint);

  const textOf = (patch) => (st.file ? patch?.files?.[st.file] : patch?.text);
  const canvas = () => (st.parsed ? T.canvasAt(st.parsed, st.path) : null);

  // Applies an edit to the text shown: `fn(parsed)` gives the edited patch (or the same one for
  // no change). One undo step.
  async function apply(label, fn, after) {
    const patch = getPatch();
    if (!patch || !st.parsed) return;
    const next = fn(st.parsed);
    if (!next || next === st.parsed) return;
    const text = T.writePatch(next);
    const out = st.file ? { ...patch, files: { ...patch.files, [st.file]: text } } : { ...patch, text };
    after?.();
    await save(out, label);
    refresh();
  }

  function refresh() {
    const patch = getPatch();
    if (!patch) { closeIt(); return; }
    if (st.file && patch.files?.[st.file] == null) { st.file = null; st.path = []; }
    const text = textOf(patch);
    if (text !== st.text) {
      st.text = text;
      try { st.parsed = T.parsePatch(text); } catch { st.parsed = null; }
      if (st.parsed && !T.canvasAt(st.parsed, st.path)) st.path = [];
      const c = canvas();
      if (c) for (const k of [...st.sel]) if (k >= c.boxes.length) st.sel.delete(k);
    }
    render(patch);
  }

  function render(patch) {
    h2.textContent = `${title}: ${patch.name}`;
    // Where we are: the patch (or an abstraction), then each subpatch.
    crumbs.replaceChildren();
    const crumb = (label, fn) => { const b = el('button', null, label); b.onclick = (e) => { e.stopPropagation(); fn(); }; crumbs.append(b); };
    crumb(st.file || patch.name, () => go(st.file, []));
    let c = st.parsed?.root;
    st.path.forEach((k, i) => {
      crumbs.append(el('span', null, '›'));
      const b = c?.boxes[k];
      crumb(b ? T.boxText(b.atoms) : '?', () => go(st.file, st.path.slice(0, i + 1)));
      c = b?.canvas;
    });
    if (st.file) { crumbs.prepend(el('span', null, '›')); const b = el('button', null, patch.name); b.onclick = (e) => { e.stopPropagation(); go(null, []); }; crumbs.prepend(b); }
    // The abstractions it carries.
    filesEl.replaceChildren(el('span', null, 'Abstractions:'));
    for (const f of Object.keys(patch.files || {}).sort()) {
      const chip = el('span', 'pdv-file');
      const open = el('button', null, f);
      open.title = `Open ${f}`;
      open.onclick = (e) => { e.stopPropagation(); go(f, []); };
      const rm = el('button', null, '×');
      rm.title = `Remove ${f} from the patch`;
      rm.onclick = async (e) => {
        e.stopPropagation();
        const p = getPatch();
        const files = { ...p.files };
        delete files[f];
        if (st.file === f) { st.file = null; st.path = []; }
        await save({ ...p, files }, 'Remove abstraction');
        refresh();
      };
      chip.append(open, rm);
      filesEl.append(chip);
    }
    const add = el('button', 'pdv-addfile', 'Add…');
    add.title = 'Bring abstractions (.pd files) in from the computer: the song carries them with the patch';
    add.onclick = async (e) => {
      e.stopPropagation();
      const got = await chooseFiles(true);
      if (!got.length) return;
      const p = getPatch();
      const files = { ...p.files };
      for (const g of got) files[g.name.split(/[\\/]/).pop()] = g.text;
      await save({ ...p, files }, got.length > 1 ? 'Add abstractions' : 'Add abstraction');
      refresh();
    };
    filesEl.append(add);
    // The canvas.
    const cv = canvas();
    if (!cv) {
      svg.replaceChildren();
      hint.textContent = 'This patch can’t be read as a Pd patch.';
      return;
    }
    st.geo = draw(svg, cv, { sel: st.sel, wire: st.wire });
    const e = extent(st.geo);
    const w = Math.max(e.x1, scroll.clientWidth || 800), hgt = Math.max(e.y1, scroll.clientHeight || 600);
    svg.setAttribute('width', w);
    svg.setAttribute('height', hgt);
    svg.setAttribute('viewBox', `0 0 ${w} ${hgt}`);
    updateTools();
  }

  // The selection shown without drawing again (a double-click needs the same elements).
  function mark() {
    for (const g of svg.querySelectorAll('[data-box]')) g.classList.toggle('on', st.sel.has(Number(g.dataset.box)));
    const cv = canvas();
    for (const l of svg.querySelectorAll('.pdv-wire')) {
      const w = cv?.wires[Number(l.dataset.wire)];
      l.classList.toggle('on', !!(st.wire && w && w.a === st.wire.a && w.o === st.wire.o && w.b === st.wire.b && w.i === st.wire.i));
    }
    updateTools();
  }

  function go(file, path) {
    st.file = file;
    st.path = path;
    st.sel.clear();
    st.wire = null;
    st.text = null;
    refresh();
  }

  // ---- Tools ----
  let placeAt = { x: 30, y: 30 };
  const one = () => (st.sel.size === 1 ? [...st.sel][0] : null);
  // What Open goes into for the selected box: a subpatch, or an abstraction carried.
  function openTarget() {
    const k = one();
    const b = k != null ? canvas()?.boxes[k] : null;
    if (!b) return null;
    if (b.canvas) return { path: [...st.path, k] };
    const name = b.kind === 'obj' ? b.atoms[0]?.v : null;
    const f = typeof name === 'string' ? `${name}.pd` : null;
    return f && getPatch()?.files?.[f] != null ? { file: f } : null;
  }
  const addTool = (label, kind, tip) => tool(label, tip, () => {
    const { x, y } = placeAt;
    placeAt = { x: x + 20, y: y + 24 };
    if (kind === 'floatatom') { apply('Add number box', (p) => { const r = T.addBox(p, st.path, 'floatatom', x, y); st.sel = new Set([r.index]); return r.patch; }); return; }
    typeIn({ x, y, w: 120, h: LINE_H + 2 * PAD }, kind === 'text' ? 'comment' : '', (text) => {
      if (kind !== 'text' && !text.trim()) return;
      apply(kind === 'obj' ? 'Add object' : kind === 'msg' ? 'Add message' : 'Add comment', (p) => { const r = T.addBox(p, st.path, kind, x, y, text); st.sel = new Set([r.index]); return r.patch; });
    });
  });
  addTool('Object', 'obj', 'Add an object box (Ctrl+1)');
  addTool('Message', 'msg', 'Add a message box (Ctrl+2)');
  addTool('Number', 'floatatom', 'Add a number box (Ctrl+3)');
  addTool('Comment', 'text', 'Add a comment (Ctrl+5)');
  const openBtn = tool('Open', 'Go into the selected subpatch or abstraction', () => { const t = openTarget(); if (t) go(t.file ?? st.file, t.path ?? []); });
  const delBtn = tool('Delete', 'Remove the selected boxes or wire (Delete)', () => removeSelected());
  tools.append(el('span', 'gap'));
  function updateTools() {
    openBtn.disabled = !openTarget();
    delBtn.disabled = !st.sel.size && !st.wire;
  }
  function removeSelected() {
    if (st.wire) { const w = st.wire; st.wire = null; apply('Delete wire', (p) => T.disconnect(p, st.path, w)); return; }
    if (!st.sel.size) return;
    const ks = [...st.sel];
    st.sel.clear();
    apply(ks.length > 1 ? 'Delete boxes' : 'Delete box', (p) => T.deleteBoxes(p, st.path, ks));
  }

  // ---- Typing into a box ----
  let editing = null;
  function typeIn(g, text, done) {
    editing?.remove();
    const ta = el('textarea', 'pdv-edit');
    ta.value = text;
    ta.style.left = `${g.x}px`;
    ta.style.top = `${g.y}px`;
    ta.style.width = `${Math.max(g.w + 40, 140)}px`;
    ta.style.height = `${Math.max(g.h, LINE_H + 2 * PAD)}px`;
    ta.spellcheck = false;
    let finished = false;
    const finish = (keep) => {
      if (finished) return;
      finished = true;
      const v = ta.value;
      ta.remove();
      editing = null;
      panel.focus();
      if (keep) done(v);
    };
    ta.onkeydown = (e) => {
      e.stopPropagation();
      if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); finish(true); }
      if (e.key === 'Escape') { e.preventDefault(); finish(false); }
    };
    ta.onblur = () => finish(true);
    ta.onmousedown = (e) => e.stopPropagation();
    ta.oninput = () => { ta.style.height = 'auto'; ta.style.height = `${ta.scrollHeight}px`; };
    scroll.append(ta);
    editing = ta;
    ta.focus();
    ta.select();
  }

  // ---- A number box's settings ----
  function numberForm(k) {
    const g = st.geo[k], b = canvas().boxes[k];
    const s = T.numberBox(b);
    editing?.remove();
    const form = el('form', 'pdv-form');
    form.style.left = `${g.x}px`;
    form.style.top = `${g.y + g.h + 4}px`;
    const fields = [['width', 'Width'], ['min', 'Lower'], ['max', 'Upper'], ['label', 'Label'], ['receive', 'Receive'], ['send', 'Send']];
    const inputs = {};
    for (const [f, label] of fields) {
      const i = el('input');
      i.name = f;
      i.value = String(s[f]);
      inputs[f] = i;
      form.append(el('label', null, label), i);
    }
    const row = el('div', 'row');
    const cancel = el('button', null, 'Cancel');
    cancel.type = 'button';
    const ok = el('button', null, 'OK');
    ok.type = 'submit';
    row.append(cancel, ok);
    form.append(row);
    const shut = () => { form.remove(); editing = null; panel.focus(); };
    cancel.onclick = shut;
    form.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') shut(); };
    form.onmousedown = (e) => e.stopPropagation();
    form.onsubmit = (e) => {
      e.preventDefault();
      const v = Object.fromEntries(Object.entries(inputs).map(([f, i]) => [f, i.value]));
      shut();
      apply('Edit number box', (p) => T.setNumberBox(p, st.path, k, v));
    };
    scroll.append(form);
    editing = form;
    inputs.width.focus();
    inputs.width.select();
  }

  function editBox(k) {
    const b = canvas()?.boxes[k];
    if (!b) return;
    if (b.kind === 'floatatom') { numberForm(k); return; }
    if (b.kind !== 'obj' && b.kind !== 'msg' && b.kind !== 'text') return;
    typeIn(st.geo[k], T.boxText(b.atoms), (text) => {
      apply('Edit box', (p) => { const r = T.retext(p, st.path, k, text); st.sel = new Set([r.index]); return r.patch; });
    });
  }

  // ---- The mouse ----
  const at = (e) => { const r = svg.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
  let drag = null;
  svg.addEventListener('mousedown', (e) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    panel.focus();
    const p = at(e);
    const boxEl = e.target.closest?.('[data-box]');
    const k = boxEl ? Number(boxEl.dataset.box) : null;
    if (k != null && e.target.dataset.outlet != null) {
      // Wiring from an outlet.
      const g = st.geo[k], o = Number(e.target.dataset.outlet);
      const x1 = ioX(g, o, g.outs) + IO_W / 2, y1 = g.y + g.h;
      const line = svgEl('line', { x1, y1, x2: p.x, y2: p.y }, 'pdv-drag');
      svg.append(line);
      drag = { wire: { a: k, o }, line };
      return;
    }
    if (e.target.dataset.wire != null) {
      st.wire = canvas().wires[Number(e.target.dataset.wire)] || null;
      st.sel.clear();
      mark();
      return;
    }
    st.wire = null;
    if (k == null) {
      placeAt = { x: Math.round(p.x), y: Math.round(p.y) };
      st.sel.clear();
      mark();
      return;
    }
    if (e.shiftKey) { if (st.sel.has(k)) st.sel.delete(k); else st.sel.add(k); } else if (!st.sel.has(k)) st.sel = new Set([k]);
    mark();
    drag = { move: [...st.sel], from: p, dx: 0, dy: 0 };
  });
  const onMove = (e) => {
    if (!drag) return;
    const p = at(e);
    if (drag.line) { drag.line.setAttribute('x2', p.x); drag.line.setAttribute('y2', p.y); return; }
    drag.dx = Math.round(p.x - drag.from.x);
    drag.dy = Math.round(p.y - drag.from.y);
    for (const k of drag.move) {
      const g = st.geo[k];
      svg.querySelector(`[data-box="${k}"]`)?.setAttribute('transform', `translate(${g.x + drag.dx} ${g.y + drag.dy})`);
    }
  };
  const onUp = (e) => {
    if (!drag) return;
    const d = drag;
    drag = null;
    if (d.line) {
      d.line.remove();
      // The inlet under the pointer: the nearest of the box it is over.
      const p = at(e);
      const k = st.geo.findIndex((g) => p.x >= g.x - 4 && p.x <= g.x + g.w + 4 && p.y >= g.y - 6 && p.y <= g.y + g.h);
      if (k < 0 || k === d.wire.a) return;
      const g = st.geo[k];
      if (!g.ins) return;
      let best = 0, dist = Infinity;
      for (let i = 0; i < g.ins; i++) { const dd = Math.abs(ioX(g, i, g.ins) + IO_W / 2 - p.x); if (dd < dist) { dist = dd; best = i; } }
      apply('Connect', (q) => T.connect(q, st.path, { ...d.wire, b: k, i: best }));
      return;
    }
    if (d.dx || d.dy) apply(d.move.length > 1 ? 'Move boxes' : 'Move box', (q) => T.moveBoxes(q, st.path, d.move, d.dx, d.dy));
  };
  window.addEventListener('mousemove', onMove);
  window.addEventListener('mouseup', onUp);
  svg.addEventListener('dblclick', (e) => {
    e.stopPropagation();
    const boxEl = e.target.closest?.('[data-box]');
    if (boxEl) editBox(Number(boxEl.dataset.box));
  });

  // ---- Keys (kept from the page while the editor is open) ----
  const onKey = (e) => {
    if (!overlay.contains(document.activeElement)) return;
    if (editing && editing.contains(e.target)) return;
    const mod = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    let used = true;
    if (e.key === 'Escape') closeIt();
    else if (e.key === 'Delete' || e.key === 'Backspace') removeSelected();
    else if (mod && key === 'z') (e.shiftKey ? song?.redo() : song?.undo())?.then?.(() => refresh());
    else if (mod && key === 'y') song?.redo()?.then?.(() => refresh());
    else if (mod && ['1', '2', '3', '5'].includes(e.key)) tools.querySelector(`[data-tool="${{ 1: 'Object', 2: 'Message', 3: 'Number', 5: 'Comment' }[e.key]}"]`)?.click();
    else if (!mod && e.key === 'Enter' && one() != null) editBox(one());
    else used = false;
    if (used) { e.preventDefault(); e.stopPropagation(); }
  };
  document.addEventListener('keydown', onKey, true);
  // Moved by its head; kept inside the window as it moves, as the window changes and as it is sized.
  const place = (at) => {
    const p = placePanel(panel.offsetWidth, panel.offsetHeight, window.innerWidth, window.innerHeight, at);
    panel.style.left = `${p.x}px`;
    panel.style.top = `${p.y}px`;
    return p;
  };
  head.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || e.target.closest('button')) return;
    e.preventDefault();
    panel.focus();
    const x0 = e.clientX - panel.offsetLeft, y0 = e.clientY - panel.offsetTop;
    head.setPointerCapture?.(e.pointerId);
    panel.classList.add('moving');
    const move = (ev) => { placed = place({ x: ev.clientX - x0, y: ev.clientY - y0 }); };
    const up = () => {
      head.removeEventListener('pointermove', move);
      head.removeEventListener('pointerup', up);
      head.removeEventListener('pointercancel', up);
      panel.classList.remove('moving');
    };
    head.addEventListener('pointermove', move);
    head.addEventListener('pointerup', up);
    head.addEventListener('pointercancel', up);
  });
  panel.addEventListener('mousedown', () => { if (!panel.contains(document.activeElement)) panel.focus(); });
  const keepIn = () => place({ x: panel.offsetLeft, y: panel.offsetTop });
  window.addEventListener('resize', keepIn);
  const sized = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(keepIn) : null;
  close.onclick = (e) => { e.stopPropagation(); closeIt(); };
  const off = song?.onChange?.(() => { if (!editing) refresh(); });

  function closeIt() {
    document.removeEventListener('keydown', onKey, true);
    window.removeEventListener('mousemove', onMove);
    window.removeEventListener('mouseup', onUp);
    window.removeEventListener('resize', keepIn);
    sized?.disconnect();
    off?.();
    overlay.remove();
    if (current?.overlay === overlay) current = null;
  }

  document.body.append(overlay);
  current = { overlay, close: closeIt };
  refresh();
  place(placed);
  sized?.observe(panel);
  panel.focus();
  return current;
}
