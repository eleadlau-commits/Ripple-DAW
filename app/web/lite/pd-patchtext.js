// A Pure Data patch's text as the patch view edits it (pd-view.js): read into canvases, boxes
// and wires, changed as Pd's own editor changes it, and written back as Pd 0.56 writes its files.
//
// Pd's file format is documented and Pd vanilla is BSD-3; this follows its reader and writer
// (m_binbuf.c binbuf_text, binbuf_restore, binbuf_addbinbuf, binbuf_write; m_atom.c
// atom_string; g_text.c text_save, text_setto; g_editor.c canvas_stowconnections), written
// afresh. ripple-pd's tests hold it to Pd itself (src/edit_tests.rs and the fixture
// fixtures/pd-edits.json): an edit here writes the text Pd writes after the same edit.
//
// What Pd does that this keeps:
// - Writing a file, Pd writes every number as C's %g of a 32-bit float ("1.0" → "1"), escapes
//   what needs it, and writes the wires in its own order (by the box they leave, then its
//   outlet, then the order they were made). So the first edit makes the whole file Pd's.
// - Retyping a box moves it to the end of its canvas (Pd's editor stows its wires first): its
//   number becomes the last, and its wires are made again after all the others. An object is
//   made anew; [pd name] retyped as [pd other] keeps its canvas, renamed.
// - A new box goes at the end; a deleted box takes its wires, and the boxes after it move up.
// Wires into an inlet or out of an outlet the new object doesn't have stay in the text (Pd would
// drop them on its next save; it says so when it loads the patch).

// ---- Atoms: Pd's reading of words ----

// Pd reads a word as a number only if it is all [-]digits[.digits][e[+-]digits] (no escapes).
function isPdFloat(raw) {
  let st = 0;
  for (const c of raw) {
    const digit = c >= '0' && c <= '9', dot = c === '.', minus = c === '-', pm = minus || c === '+', ex = c === 'e' || c === 'E';
    if (st === 0) st = minus ? 1 : digit ? 2 : dot ? 3 : -1;
    else if (st === 1) st = digit ? 2 : dot ? 3 : -1;
    else if (st === 2) st = dot ? 4 : ex ? 6 : digit ? 2 : -1;
    else if (st === 3) st = digit ? 5 : -1;
    else if (st === 4) st = digit ? 5 : ex ? 6 : -1;
    else if (st === 5) st = ex ? 6 : digit ? 5 : -1;
    else if (st === 6) st = pm ? 7 : digit ? 8 : -1;
    else if (st === 7) st = digit ? 8 : -1;
    else if (st === 8) st = digit ? 8 : -1;
    if (st < 0) return false;
  }
  return st === 2 || st === 4 || st === 5 || st === 8;
}

// C's printf("%g") of a 32-bit float, as atom_string writes numbers.
export function fmtG(x) {
  const v = Math.fround(x);
  if (v === 0) return Object.is(v, -0) ? '-0' : '0';
  if (!Number.isFinite(v)) return v > 0 ? 'inf' : v < 0 ? '-inf' : 'nan';
  let [m, e] = v.toExponential(5).split('e');
  let exp = Number(e);
  if (exp < -4 || exp >= 6) {
    m = m.includes('.') ? m.replace(/0+$/, '').replace(/\.$/, '') : m;
    return `${m}e${exp < 0 ? '-' : '+'}${String(Math.abs(exp)).padStart(2, '0')}`;
  }
  let s = v.toFixed(Math.max(0, 5 - exp));
  if (s.includes('.')) s = s.replace(/0+$/, '').replace(/\.$/, '');
  return s;
}

// A file's messages, each as its atoms: { t: 'f', v } a number, { t: 's', v } a symbol (escapes
// taken off), { t: ',' } an unescaped comma. Semicolons end messages.
export function readAtoms(text) {
  const out = [];
  let atoms = [];
  let i = 0;
  const n = text.length;
  while (i < n) {
    const c = text[i];
    if (c === ' ' || c === '\n' || c === '\r' || c === '\t') { i++; continue; }
    if (c === ';') { out.push(atoms); atoms = []; i++; continue; }
    if (c === ',') { atoms.push({ t: ',' }); i++; continue; }
    let raw = '', v = '', esc = false;
    while (i < n) {
      const d = text[i];
      if (d === '\\' && i + 1 < n) { raw += d + text[i + 1]; v += text[i + 1]; esc = true; i += 2; continue; }
      if (d === ' ' || d === '\n' || d === '\r' || d === '\t' || d === ',' || d === ';') break;
      raw += d; v += d; i++;
    }
    atoms.push(!esc && isPdFloat(raw) ? { t: 'f', v: Math.fround(parseFloat(raw)) } : { t: 's', v });
  }
  if (atoms.length) out.push(atoms);
  return out;
}

// atom_string's escapes: `;` `,` `\` and space, and with `dollars` a `$` before a digit.
const esc = (s, dollars = true) => s.replace(dollars ? /[;,\\ ]|\$(?=\d)/g : /[;,\\ ]/g, (m) => `\\${m}`);

// A plain message's atoms as Pd writes them (numbers, symbols with their escapes, commas).
const plainWord = (a) => (a.t === 'f' ? fmtG(a.v) : a.t === ',' ? ',' : esc(a.v));

// A box's own words (its object, message or comment), as Pd keeps them (binbuf_restore): an
// escaped ";" or "," is the real thing; anything else as read.
const restoreAtom = (a) => (a.t === 's' && (a.v === ';' || a.v === ',') ? { t: a.v } : a);
// ... and as Pd writes them back (binbuf_addbinbuf, then binbuf_write): a symbol holding
// `;` `,` `$` or `\` is escaped twice over, its `$`-digit once.
function boxWord(a) {
  if (a.t === 'f') return fmtG(a.v);
  if (a.t === ';') return '\\;';
  if (a.t === ',') return '\\,';
  const s = /[;,$\\]/.test(a.v) ? esc(a.v, false) : a.v;
  return esc(s);
}

// Words joined as binbuf_write joins them: a space after each, none before a comma, and a
// semicolon (with a new line) at the end.
function line(words) {
  let s = '';
  for (const w of words) {
    if (w === ',' && s.endsWith(' ')) s = s.slice(0, -1);
    s += `${w} `;
  }
  return `${s.replace(/ $/, '')};\n`;
}

// ---- Boxes typed in the view: Pd's reading of typed text (binbuf_text, then the box's) ----

// What a typed box holds: its atoms as Pd keeps them. Typed `$1` is a dollar; `\` escapes.
export function typedAtoms(text) {
  return readAtomsTyped(String(text ?? '')).map((a) => (a === ';' ? { t: ';' } : a));
}
function readAtomsTyped(text) {
  // As readAtoms, but a semicolon is an atom of its own (a message box's "; receiver value").
  const out = [];
  let i = 0;
  const n = text.length;
  while (i < n) {
    const c = text[i];
    if (c === ' ' || c === '\n' || c === '\r' || c === '\t') { i++; continue; }
    if (c === ';') { out.push(';'); i++; continue; }
    if (c === ',') { out.push({ t: ',' }); i++; continue; }
    let raw = '', v = '', escd = false;
    while (i < n) {
      const d = text[i];
      if (d === '\\' && i + 1 < n) { raw += d + text[i + 1]; v += text[i + 1]; escd = true; i += 2; continue; }
      if (d === ' ' || d === '\n' || d === '\r' || d === '\t' || d === ',' || d === ';') break;
      raw += d; v += d; i++;
    }
    out.push(!escd && isPdFloat(raw) ? { t: 'f', v: Math.fround(parseFloat(raw)) } : { t: 's', v });
  }
  return out;
}

// A box's atoms as Pd shows them in the box (binbuf_gettext): numbers as %g, a comma or
// semicolon as itself, a semicolon then a new line in a message.
export function boxText(atoms) {
  let s = '';
  for (const a of atoms) {
    const w = a.t === 'f' ? fmtG(a.v) : a.t === 's' ? a.v.replace(/[;,\\ ]/g, (m) => `\\${m}`) : a.t;
    if ((a.t === ';' || a.t === ',') && s.endsWith(' ')) s = s.slice(0, -1);
    s += w + (a.t === ';' ? '\n' : ' ');
  }
  return s.replace(/[ \n]+$/, '');
}

// ---- The patch ----

// Message kinds that are boxes on their canvas (each takes the next number), as Pd counts them.
const BOX = new Set(['obj', 'msg', 'floatatom', 'symbolatom', 'listbox', 'text', 'scalar', 'array']);
const TEXTED = new Set(['obj', 'msg', 'text']);

const sym = (a) => (a && a.t === 's' ? a.v : null);
const num = (a, d = 0) => (a && a.t === 'f' ? a.v : d);

// A box: { kind ('obj', 'msg', 'text', 'floatatom', 'symbolatom', 'listbox', 'array',
// 'scalar'; a subpatch is an 'obj' with `canvas`), x, y, atoms (its words: for obj, msg and
// text as Pd keeps them; else the message's words after x and y), width (0: as wide as its
// text), canvas (a subpatch's), after (lines that belong to it: an array's data, a subpatch's
// `#X f`) }.
// A canvas: { head (its #N canvas words), boxes, wires [{ a, o, b, i }], pre (lines before its
// first box), tail (lines after its wires, such as #X coords) }.

function splitWidth(atoms) {
  const n = atoms.length;
  if (n >= 3 && atoms[n - 3].t === ',' && sym(atoms[n - 2]) === 'f' && atoms[n - 1].t === 'f') {
    return { atoms: atoms.slice(0, n - 3), width: atoms[n - 1].v };
  }
  return { atoms, width: 0 };
}

// Reads a patch's text: { prelude (lines before the top canvas), root (its canvas), rest
// (anything after it) }. Throws if it isn't a patch.
export function parsePatch(text) {
  const msgs = readAtoms(String(text || ''));
  const prelude = [];
  let i = 0;
  while (i < msgs.length && !(sym(msgs[i][0]) === '#N' && sym(msgs[i][1]) === 'canvas')) prelude.push(msgs[i++]);
  if (i >= msgs.length) throw new Error('not a Pd patch');
  const stack = [];
  let root = null, cur = null;
  const open = (head) => { const c = { head, boxes: [], wires: [], pre: [], tail: [] }; return c; };
  const rest = [];
  for (; i < msgs.length; i++) {
    const m = msgs[i];
    const a0 = sym(m[0]), a1 = sym(m[1]);
    if (root && !cur) { rest.push(m); continue; }
    if (a0 === '#N' && a1 === 'canvas') {
      const c = open(m);
      if (!root) root = cur = c;
      else { stack.push(cur); cur = c; }
      continue;
    }
    if (a0 === '#X' && a1 === 'restore' && stack.length) {
      const sub = cur;
      cur = stack.pop();
      const { atoms, width } = splitWidth(m.slice(4).map(restoreAtom));
      cur.boxes.push({ kind: 'obj', x: num(m[2]), y: num(m[3]), atoms, width, canvas: sub, after: [] });
      continue;
    }
    if (a0 === '#X' && a1 === 'connect') {
      cur.wires.push({ a: num(m[2]), o: num(m[3]), b: num(m[4]), i: num(m[5]) });
      continue;
    }
    if (a0 === '#X' && BOX.has(a1)) {
      if (cur.tail.length) { cur.tail.push(m); continue; } // not where Pd puts boxes: kept as is
      if (TEXTED.has(a1)) {
        const { atoms, width } = splitWidth(m.slice(4).map(restoreAtom));
        cur.boxes.push({ kind: a1, x: num(m[2]), y: num(m[3]), atoms, width, after: [] });
      } else if (a1 === 'array' || a1 === 'scalar') {
        cur.boxes.push({ kind: a1, x: 0, y: 0, atoms: m.slice(2), width: 0, after: [] });
      } else {
        cur.boxes.push({ kind: a1, x: num(m[2]), y: num(m[3]), atoms: m.slice(4), width: num(m[4]), after: [] });
      }
      continue;
    }
    // Anything else belongs with what came before it (an array's #A data, a subpatch's #X f),
    // or after the wires (#X coords).
    const last = cur.boxes[cur.boxes.length - 1];
    if (a0 === '#X' && a1 === 'f' && last?.canvas && !cur.wires.length && m[2]?.t === 'f') last.width = m[2].v;
    else if (cur.wires.length || (a0 === '#X' && a1 === 'coords')) cur.tail.push(m);
    else if (cur.boxes.length) cur.boxes[cur.boxes.length - 1].after.push(m);
    else cur.pre.push(m);
  }
  if (!root) throw new Error('not a Pd patch');
  while (stack.length) { // a subpatch never closed: kept as boxes of the canvas it is in
    const sub = cur;
    cur = stack.pop();
    cur.boxes.push({ kind: 'obj', x: 0, y: 0, atoms: [{ t: 's', v: 'pd' }], width: 0, canvas: sub, after: [] });
  }
  return { prelude, root, rest };
}

// The order Pd writes a canvas's wires in: by the box they leave, then its outlet, then as made.
export const wireOrder = (wires) => wires.map((w, k) => [w, k]).sort(([p, j], [q, k]) => p.a - q.a || p.o - q.o || j - k).map(([w]) => w);

function writeCanvas(c, out) {
  out.push(line(c.head.map(plainWord)));
  for (const m of c.pre) out.push(line(m.map(plainWord)));
  for (const b of c.boxes) {
    const x = String(Math.trunc(b.x)), y = String(Math.trunc(b.y));
    if (b.canvas) {
      writeCanvas(b.canvas, out);
      out.push(line(['#X', 'restore', x, y, ...b.atoms.map(boxWord)]));
      if (b.width) out.push(line(['#X', 'f', String(Math.trunc(b.width))]));
    } else if (TEXTED.has(b.kind)) {
      const words = ['#X', b.kind, x, y, ...b.atoms.map(boxWord)];
      if (b.width) words.push(',', 'f', String(Math.trunc(b.width)));
      out.push(line(words));
    } else if (b.kind === 'array' || b.kind === 'scalar') {
      out.push(line(['#X', b.kind, ...b.atoms.map(plainWord)]));
    } else {
      out.push(line(['#X', b.kind, x, y, ...b.atoms.map(plainWord)]));
    }
    for (const m of b.after) out.push(line(m.map(plainWord)));
  }
  for (const w of wireOrder(c.wires)) out.push(`#X connect ${w.a} ${w.o} ${w.b} ${w.i};\n`);
  for (const m of c.tail) out.push(line(m.map(plainWord)));
}

// The patch as Pd 0.56 writes it.
export function writePatch(p) {
  const out = [];
  for (const m of p.prelude) out.push(line(m.map(plainWord)));
  writeCanvas(p.root, out);
  for (const m of p.rest) out.push(line(m.map(plainWord)));
  return out.join('');
}

// ---- Edits, each as Pd's editor makes it (on a copy: the patch given is left alone) ----

const clone = (p) => structuredClone(p);

// The canvas at `path` (box numbers of subpatches, from the top).
export function canvasAt(p, path = []) {
  let c = p.root;
  for (const k of path) {
    c = c?.boxes[k]?.canvas;
    if (!c) return null;
  }
  return c;
}

// Moves box `k` to the end of its canvas with its wires made again after the others, as Pd's
// canvas_stowconnections and canvas_restoreconnections do when a box is retyped (a wire from
// the box to itself is lost, as in Pd).
function stow(c, k) {
  const n = c.boxes.length;
  const renum = (j) => (j === k ? n - 1 : j > k ? j - 1 : j);
  const ordered = wireOrder(c.wires);
  const kept = [], moved = [];
  for (const w of ordered) {
    const s1 = w.a === k, s2 = w.b === k;
    if (s1 && s2) continue;
    (s1 || s2 ? moved : kept).push(w);
  }
  // Each outlet's list keeps its order: the wires that stay first, those made again after.
  c.wires = [...kept, ...moved].map((w) => ({ ...w, a: renum(w.a), b: renum(w.b) }));
  const [box] = c.boxes.splice(k, 1);
  c.boxes.push(box);
  return n - 1;
}

const isPd = (atoms) => sym(atoms[0]) === 'pd';

// A new subpatch's canvas, as Pd makes it for a typed [pd name].
const newCanvas = (atoms) => ({
  head: [{ t: 's', v: '#N' }, { t: 's', v: 'canvas' }, ...[0, 50, 450, 300].map((v) => ({ t: 'f', v })),
    atoms[1] ? (atoms[1].t === 'f' ? { t: 'f', v: atoms[1].v } : { t: 's', v: atoms[1].v }) : { t: 's', v: '(subpatch)' }, { t: 'f', v: 0 }],
  boxes: [], wires: [], pre: [], tail: [],
});

// Box `k` retyped as `text`: { patch, index (the box's number now) }.
export function retext(p, path, k, text) {
  const q = clone(p);
  const c = canvasAt(q, path);
  const b = c?.boxes[k];
  if (!b || !TEXTED.has(b.kind)) return { patch: p, index: k };
  const atoms = typedAtoms(text);
  if (boxText(atoms) === boxText(b.atoms)) return { patch: p, index: k };
  // Pd's editor stows the box's wires first (moving it to the end of its canvas), whatever it is.
  const at = stow(c, k);
  const nb = c.boxes[at];
  if (b.kind === 'obj' && b.canvas && isPd(b.atoms) && isPd(atoms)) {
    nb.atoms = atoms; // a subpatch renamed: the same canvas
    const name = atoms[1];
    if (name) nb.canvas.head[6] = name.t === 'f' ? { t: 'f', v: name.v } : { t: 's', v: name.v };
    return { patch: q, index: at };
  }
  nb.atoms = atoms;
  if (b.kind === 'obj') {
    if (isPd(atoms)) nb.canvas = newCanvas(atoms);
    else delete nb.canvas;
  }
  // The wires made again that the new box can't take are lost, as in Pd.
  c.wires = c.wires.filter((w) => (w.a !== at && w.b !== at) || fits(c, w));
  return { patch: q, index: at };
}

// A new box at x, y: kind 'obj', 'msg' or 'text' with `text`, or 'floatatom' (a number box).
export function addBox(p, path, kind, x, y, text = '') {
  const q = clone(p);
  const c = canvasAt(q, path);
  if (!c) return { patch: p, index: -1 };
  const atoms = kind === 'floatatom'
    ? [5, 0, 0, 0].map((v) => ({ t: 'f', v })).concat(['-', '-', '-'].map((v) => ({ t: 's', v })), { t: 'f', v: 0 })
    : typedAtoms(kind === 'text' && !text.trim() ? 'comment' : text);
  const b = { kind, x: Math.round(x), y: Math.round(y), atoms, width: kind === 'floatatom' ? 5 : 0, after: [] };
  if (kind === 'obj' && isPd(atoms)) b.canvas = newCanvas(atoms);
  c.boxes.push(b);
  return { patch: q, index: c.boxes.length - 1 };
}

// Boxes `ks` deleted, with their wires; the boxes after each move up.
export function deleteBoxes(p, path, ks) {
  const q = clone(p);
  const c = canvasAt(q, path);
  if (!c) return p;
  const gone = new Set(ks.filter((k) => k >= 0 && k < c.boxes.length));
  if (!gone.size) return p;
  const map = [];
  let n = 0;
  c.boxes.forEach((_, j) => { map[j] = gone.has(j) ? -1 : n++; });
  c.boxes = c.boxes.filter((_, j) => !gone.has(j));
  c.wires = c.wires.filter((w) => map[w.a] >= 0 && map[w.b] >= 0).map((w) => ({ ...w, a: map[w.a], b: map[w.b] }));
  return q;
}

// Boxes `ks` moved by dx, dy.
export function moveBoxes(p, path, ks, dx, dy) {
  const q = clone(p);
  const c = canvasAt(q, path);
  if (!c || (!dx && !dy)) return p;
  for (const k of ks) {
    const b = c.boxes[k];
    if (b && b.kind !== 'array' && b.kind !== 'scalar') { b.x = Math.trunc(b.x) + Math.round(dx); b.y = Math.trunc(b.y) + Math.round(dy); }
  }
  return q;
}

// A wire from box a's outlet o to box b's inlet i (none if it is there already or loops back).
export function connect(p, path, w) {
  const c = canvasAt(p, path);
  if (!c || w.a === w.b || !c.boxes[w.a] || !c.boxes[w.b] || !fits(c, w)) return p;
  if (c.wires.some((x) => x.a === w.a && x.o === w.o && x.b === w.b && x.i === w.i)) return p;
  const q = clone(p);
  canvasAt(q, path).wires.push({ a: w.a, o: w.o, b: w.b, i: w.i });
  return q;
}

export function disconnect(p, path, w) {
  const q = clone(p);
  const c = canvasAt(q, path);
  const k = c ? c.wires.findIndex((x) => x.a === w.a && x.o === w.o && x.b === w.b && x.i === w.i) : -1;
  if (k < 0) return p;
  c.wires.splice(k, 1);
  return q;
}

// A number box's settings: { width, min, max, label, receive, send } (names '' for none).
export function numberBox(b) {
  const a = b.atoms;
  const name = (x) => { const s = x?.t === 's' ? x.v : x?.t === 'f' ? fmtG(x.v) : '-'; return s === '-' ? '' : s.startsWith('-') ? s.slice(1) : s; };
  return { width: b.width, min: num(a[1]), max: num(a[2]), label: name(a[4]), receive: name(a[5]), send: name(a[6]) };
}

// A number box's settings changed, as its properties dialog sets them (gatom_param).
export function setNumberBox(p, path, k, s) {
  const q = clone(p);
  const b = canvasAt(q, path)?.boxes[k];
  if (!b || b.kind !== 'floatatom') return p;
  let width = Math.trunc(Number(s.width) || 0);
  if (width < 0) width = 4;
  if (width > 1000) width = 1000;
  let lo = Math.fround(Number(s.min) || 0), hi = Math.fround(Number(s.max) || 0);
  if (lo >= hi) lo = hi = 0;
  const name = (v) => { const t = String(v ?? '').trim().replace(/\s+/g, '_'); return { t: 's', v: !t ? '-' : t.startsWith('-') ? `-${t}` : t }; };
  const was = b.atoms;
  b.width = width;
  b.atoms = [{ t: 'f', v: width }, { t: 'f', v: lo }, { t: 'f', v: hi }, was[3] || { t: 'f', v: 0 }, name(s.label), name(s.receive), name(s.send), was[7] || { t: 'f', v: 0 }];
  return q;
}

// ---- What the view draws ----

// A box's text as shown.
export function shownText(b) {
  if (b.kind === 'floatatom') return '0';
  if (b.kind === 'symbolatom') return 'symbol';
  if (b.kind === 'listbox') return '';
  if (b.kind === 'array' || b.kind === 'scalar') return sym(b.atoms[0]) || b.kind;
  return boxText(b.atoms);
}

// Inlets and outlets of Pd vanilla's common objects: [inlets, outlets], or a function of the
// object's words. Others count what their wires use.
const IO = {
  'adc~': (a) => [1, Math.max(1, a.length || 2)], 'dac~': (a) => [Math.max(1, a.length || 2), 0],
  'osc~': [2, 1], 'phasor~': [2, 1], 'cos~': [1, 1], 'noise~': [1, 1], 'sig~': [1, 1], 'line~': [2, 1], 'vline~': [3, 1],
  'lop~': [2, 1], 'hip~': [2, 1], 'bp~': [3, 1], 'vcf~': [3, 2], 'samphold~': [2, 1], 'wrap~': [1, 1], 'abs~': [1, 1],
  'clip~': [3, 1], 'env~': [1, 1], 'snapshot~': [1, 1], 'delwrite~': [1, 0], 'delread~': [2, 1], 'delread4~': [1, 1], 'vd~': [1, 1],
  'tabread~': [1, 1], 'tabread4~': [2, 1], 'tabwrite~': [1, 0], 'tabosc4~': [2, 1], 'rmstodb~': [1, 1], 'mtof~': [1, 1],
  '+~': [2, 1], '-~': [2, 1], '*~': [2, 1], '/~': [2, 1], 'max~': [2, 1], 'min~': [2, 1], 'pow~': [2, 1],
  'notein': [1, 3], 'noteout': [3, 0], 'ctlin': [1, 3], 'ctlout': [3, 0], 'bendin': [1, 2], 'bendout': [2, 0],
  'touchin': [1, 2], 'touchout': [2, 0], 'polytouchin': [1, 3], 'polytouchout': [3, 0], 'pgmin': [1, 2], 'pgmout': [2, 0],
  'mtof': [1, 1], 'ftom': [1, 1], 'dbtorms': [1, 1], 'rmstodb': [1, 1], 'loadbang': [1, 1], 'bang': [1, 1], 'b': [1, 1],
  'f': [2, 1], 'float': [2, 1], 'i': [2, 1], 'int': [2, 1], 's': (a) => [a.length ? 1 : 2, 0], 'send': (a) => [a.length ? 1 : 2, 0],
  'r': (a) => [a.length ? 0 : 1, 1], 'receive': (a) => [a.length ? 0 : 1, 1], 's~': [1, 0], 'r~': [1, 1], 'throw~': [1, 0], 'catch~': [1, 1],
  '+': [2, 1], '-': [2, 1], '*': [2, 1], '/': [2, 1], 'mod': [2, 1], 'div': [2, 1], 'pow': [2, 1], 'max': [2, 1], 'min': [2, 1],
  '==': [2, 1], '!=': [2, 1], '>': [2, 1], '<': [2, 1], '>=': [2, 1], '<=': [2, 1], '&&': [2, 1], '||': [2, 1],
  'abs': [1, 1], 'sqrt': [1, 1], 'exp': [1, 1], 'log': [2, 1], 'sin': [1, 1], 'cos': [1, 1], 'wrap': [1, 1], 'clip': [3, 1],
  'random': [2, 1], 'metro': [2, 1], 'delay': [2, 1], 'del': [2, 1], 'pipe': (a) => [Math.max(2, a.length + 1), Math.max(1, a.length)],
  'line': [3, 1], 'change': [1, 1], 'moses': [2, 2], 'spigot': [2, 1], 'stripnote': [2, 2], 'makenote': [3, 2], 'print': [1, 0],
  't': (a) => [1, Math.max(1, a.length)], 'trigger': (a) => [1, Math.max(1, a.length)],
  'pack': (a) => [Math.max(1, a.length || 2), 1], 'unpack': (a) => [1, Math.max(1, a.length || 2)],
  'sel': (a) => [a.length === 1 ? 2 : 1, (a.length || 1) + 1], 'select': (a) => [a.length === 1 ? 2 : 1, (a.length || 1) + 1],
  'route': (a) => [a.length === 1 ? 2 : 1, (a.length || 1) + 1], 'swap': [2, 2], 'value': [1, 1], 'v': [1, 1], 'until': [2, 1],
  'list': [2, 1], 'counter': [3, 1], 'timer': [2, 1], 'outlet': [1, 0], 'inlet': [0, 1], 'outlet~': [1, 0], 'inlet~': [1, 1],
};
// Each expr's inlets: one for each $f, $i, $s or $v number it uses (the highest); its outlets:
// one for each expression (split at commas).
function exprIO(atoms) {
  let most = 1, outs = 1;
  for (const a of atoms.slice(1)) {
    if (a.t === ',') outs++;
    const s = a.t === 's' ? a.v : '';
    for (const m of s.matchAll(/\$[fisv](\d+)/g)) most = Math.max(most, Number(m[1]));
  }
  return [most, outs];
}

// [inlets, outlets] a box has, when known (a comment has none; an object not in the table
// above: null).
export function knownIO(c, k) {
  const b = c.boxes[k];
  if (!b) return null;
  if (b.kind === 'text' || b.kind === 'array' || b.kind === 'scalar') return [0, 0];
  if (b.kind === 'msg') return [1, 1];
  if (b.kind === 'floatatom' || b.kind === 'symbolatom' || b.kind === 'listbox') {
    const recv = sym(b.atoms[5]), send = sym(b.atoms[6]);
    return [recv && recv !== '-' ? 0 : 1, send && send !== '-' ? 0 : 1];
  }
  if (b.canvas) {
    // A subpatch has an inlet for each [inlet] in it and an outlet for each [outlet].
    let ins = 0, outs = 0;
    for (const x of b.canvas.boxes) {
      const n = x.kind === 'obj' ? sym(x.atoms[0]) : null;
      if (n === 'inlet' || n === 'inlet~') ins++;
      if (n === 'outlet' || n === 'outlet~') outs++;
    }
    return [ins, outs];
  }
  const name = sym(b.atoms[0]);
  const known = name === 'expr' || name === 'expr~' || name === 'fexpr~' ? exprIO(b.atoms) : IO[name];
  return typeof known === 'function' ? known(b.atoms.slice(1)) : known || null;
}

// [inlets, outlets] of a box, at least what its wires use.
export function boxIO(c, k) {
  let [ins, outs] = knownIO(c, k) || [0, 0];
  for (const w of c.wires) {
    if (w.a === k) outs = Math.max(outs, w.o + 1);
    if (w.b === k) ins = Math.max(ins, w.i + 1);
  }
  return [ins, outs];
}

// Whether a wire can be made: its outlet and inlet are there (as far as is known).
function fits(c, w) {
  const a = knownIO(c, w.a), b = knownIO(c, w.b);
  return (!a || w.o < a[1]) && (!b || w.i < b[0]);
}

// The objects a patch names that it doesn't make itself: the abstractions it may use (names
// of `name.pd` files), in every canvas.
export function namesUsed(text) {
  let p;
  try { p = parsePatch(text); } catch { return []; }
  const out = new Set();
  const walk = (c) => {
    for (const b of c.boxes) {
      if (b.canvas) walk(b.canvas);
      else if (b.kind === 'obj') {
        const n = sym(b.atoms[0]);
        if (n && !IO[n] && /^[^/\\:*?"<>|]+$/.test(n)) out.add(n);
      }
    }
  };
  walk(p.root);
  return [...out];
}
