// The piano roll: edits one MIDI clip's notes in the bottom panel (double-click a MIDI clip; Esc
// goes back to the devices). Laid out like Ableton's: a bar of tools on top, the keys and notes,
// and the velocity lane underneath.
//
// Mouse: drag empty space to select with a box (Shift adds), double-click it to add a note, or
// turn on Draw (B) to draw notes and drag their length. Drag a note to move it, its right edge to
// resize, Alt+drag up and down for velocity; Shift-click adds to the selection; in Draw mode a
// click on a note removes it. Drag a bar in the
// velocity lane to change that note, or the whole selection by the same amount.
//
// Under the velocity lane, a controller lane (Lane in the tool bar: pitch bend, the mod wheel,
// CC 7, 11, 64, pressure or any CC): click to add a point, drag one (Shift: only its value, Alt:
// off the grid), double-click one to delete it; in Draw mode drag across to draw steps on the
// grid. Lines join the points; the engine plays them as steps (core/lite.js controlSteps).
// Ctrl+D copies the lanes under the duplicated notes with them.
//
// Keys (also in the command palette): arrows move the selection (up and down a semitone, or a
// scale degree in scale mode; Shift an octave; left and right a grid step; Shift+left and right
// change the length), Alt+up and down velocity, Ctrl+U quantise (Ctrl+Shift+U its settings),
// Ctrl+D duplicate, Ctrl+L legato, Ctrl+E split at the grid, Ctrl+J join, Alt+R reverse, Alt+I
// invert, Alt+F fold, Alt+Shift+F fold to scale, Alt+K scale mode, Ctrl+A select all, Delete.
// Every edit is one undo step; the maths is in notes.js.
//
// Several clips at once (Live 11's multi-clip editing): with more than one MIDI clip selected
// in the arrangement, opening one opens them all, on the song's own beats from the first one's
// start to the last one's end. Each clip's notes are drawn in its track's colour, with the
// clips' spans marked along the ruler; a selection, a move, a transformation or a quantise
// works on notes of every clip at once, and each note stays in its own clip. A note drawn or
// made by a generator goes into the clip it lands in. The controller lane, the step view and
// the groove are one clip's at a time (open that clip alone).

import * as L from '../../../core/lite.js';
import { noteName } from '../../../core/lite.js';
import * as N from './notes.js';
import * as G from './notegen.js';
import { Commands, keyName } from './commands.js';
import { createStepView } from './stepseq.js';
import { drumRackOf, padRows, padLabel, kickPad } from './drumpads.js';
import { createRollOverflow } from './rollbar.js';

const KEYS_NARROW = 52; // the keys' width; a Drum Rack's pad names take more
const KEYS_PADS = 96;
const RULER = 18;
const ROW_KEYS = 11; // a row's height; a Drum Rack's pads grow to fill the roll, up to ROW_PADS
const ROW_PADS = 22;
const EDGE = 6;
const VEL_H = 64;
const CC_H = 76;
const LANE_KEY_STORE = 'ripple-lite:roll-lane';
const BLACK = new Set([1, 3, 6, 8, 10]);
const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const GRIDS = [4, 2, 1, 0.5, 0.25, 0.125, 0.0625, 1 / 3, 1 / 6, 1 / 12];
const Q_KEY = 'ripple-lite:quantize';

export { snapBeat, shift } from './notes.js';

// "1/16", "1/8T", "1 bar" for a grid in beats.
export function gridName(g) {
  if (g >= 4) return `${g / 4} bar`;
  const n = Math.round(4 / g);
  if ((n & (n - 1)) === 0) return `1/${n}`;
  return `1/${(n / 3) * 2}T`;
}

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

function options(select, list) {
  select.replaceChildren(...list.map(([value, label]) => { const o = el('option', null, label); o.value = String(value); return o; }));
}

export function createPianoRoll({ root, song, change, ui, onClose }) {
  // ---- The panel: tool bar, canvas, quantise settings ----
  const bar = el('div', 'roll-bar');
  const body = el('div', 'roll-body');
  const canvas = el('canvas', 'roll-canvas');
  const stepRoot = el('div', 'seq-view'); // the step sequencer view (stepseq.js), Alt+S
  stepRoot.hidden = true;
  body.append(canvas, stepRoot);
  const pop = el('div', 'roll-pop');
  pop.hidden = true;
  const gpop = el('div', 'roll-pop groove-pop'); // the groove pool's amounts
  gpop.hidden = true;
  root.replaceChildren(bar, body, pop, gpop);
  const g = canvas.getContext('2d');
  // The last drawing without its playhead, and where it put the clip (see tick()).
  const bg = document.createElement('canvas');
  const bgg = bg.getContext('2d');
  let shown = null;

  let q = { grid: 0, amount: 100, start: true, end: false }; // grid 0: the roll's grid
  try { q = { ...q, ...JSON.parse(localStorage.getItem(Q_KEY) || '{}') }; } catch { /* defaults */ }

  const st = { id: null, multi: null, notes: [], cc: {}, sel: new Set(), grid: 0.25, scroll: 40, drag: null, focus: false, lastLen: 0.25, draw: false, fold: null, hint: null, lane: null, ccSel: null, expr: null };
  try { st.lane = localStorage.getItem(LANE_KEY_STORE) || null; } catch { /* private mode */ }

  // open(id, src) edits something other than an arrangement clip (a Session View slot): src =
  // { clip() → { lane, at, offset, len, name, notes } | null, commit(label, notes), beat() →
  // where its playhead is, in beats, or null }.
  const clip = () => (st.src ? st.src.clip() : L.midiClipsOf(song.world, song.roomId).find((c) => c.id === st.id));
  const beat = () => 60 / song.tempo().bpm;
  // A clip's length in beats, and the beat of it at a time, through the tempo map (a Session
  // slot plays at one tempo).
  const tmap = () => L.tempoMapOf(song.room);
  const clipBeats = (c) => (st.src ? c.len / beat() : L.beatAt(tmap(), c.at + c.len) - L.beatAt(tmap(), c.at));
  const beatIn = (c, t) => c.offset + L.beatAt(tmap(), t) - L.beatAt(tmap(), c.at);
  const scale = () => L.scaleOf(clip()?.scale);
  // A Drum Rack's clip (drumpads.js): folded to its pads ('pads'), named, the lowest at the bottom.
  const rack = () => drumRackOf(song.tracks()[clip()?.lane ?? -1]);
  const padMode = () => st.fold === 'pads' && !!rack();
  const rows = () => (padMode() ? padRows(rack(), st.notes) : N.rowsOf(st.notes, st.fold === 'pads' ? null : st.fold, scale()));
  const rowName = (p) => (padMode() ? padLabel(rack(), p) : noteName(p));
  let KEYS_W = KEYS_NARROW;
  let ROW = ROW_KEYS;

  function size() {
    const r = body.getBoundingClientRect();
    const d = devicePixelRatio;
    canvas.width = Math.max(1, r.width * d);
    canvas.height = Math.max(1, r.height * d);
    canvas.style.width = `${r.width}px`;
    canvas.style.height = `${r.height}px`;
    return r;
  }

  // Geometry: the clip's span in beats, from its offset, fills the width; the rows (all of them,
  // or folded) fill the height above the velocity lane.
  function geo(list = rows()) {
    const c = clip();
    const pads = padMode();
    KEYS_W = pads ? KEYS_PADS : KEYS_NARROW;
    ROW = ROW_KEYS;
    const W = canvas.width / devicePixelRatio, H = canvas.height / devicePixelRatio;
    const span = st.multi ? multiSpan() : null;
    const beats = span ? span.to - span.from : c ? clipBeats(c) : 4;
    const from = span ? span.from : c ? c.offset : 0;
    const ppb = (W - KEYS_W - 8) / Math.max(1, beats);
    // The controller lane at the bottom (when one is picked), the velocity lane above it.
    const velBottom = laneOn() ? Math.max(RULER + ROW + VEL_H, H - CC_H) : H;
    const bottom = Math.max(RULER + ROW, velBottom - VEL_H);
    if (pads) ROW = Math.max(ROW_KEYS, Math.min(ROW_PADS, Math.floor((bottom - RULER) / Math.max(1, list.length))));
    const index = new Map(list.map((p, i) => [p, i]));
    const row = (y) => Math.max(0, Math.min(list.length - 1, Math.floor((y - RULER) / ROW) + st.scroll));
    return {
      W, H, from, beats, ppb, bottom, velBottom, rows: list, index, row,
      x: (t) => KEYS_W + (t - from) * ppb,
      t: (x) => from + (x - KEYS_W) / ppb,
      y: (p) => (index.has(p) ? RULER + (index.get(p) - st.scroll) * ROW : null),
      p: (y) => list[row(y)],
    };
  }

  // ---- Several clips (multi-clip editing) ----

  // The clips open together, in time order, each with where its beat 0 falls on the song's
  // beats (`origin`: a note at clip beat t shows at origin + t) and its span there.
  function multiClips() {
    if (!st.multi) return [];
    const tm = tmap();
    const all = L.midiClipsOf(song.world, song.roomId);
    return st.multi.map((id) => all.find((c) => c.id === id)).filter(Boolean).map((c) => {
      const start = L.beatAt(tm, c.at);
      return { c, origin: start - c.offset, start, end: L.beatAt(tm, c.at + c.len) };
    }).sort((a, b) => a.start - b.start);
  }
  function multiSpan() {
    const list = multiClips();
    if (!list.length) return { from: 0, to: 4 };
    return { from: Math.min(...list.map((x) => x.start)), to: Math.max(...list.map((x) => x.end)) };
  }
  // The notes of every open clip on the song's beats, each with its clip's id (`_c`).
  function multiNotes() {
    return multiClips().flatMap(({ c, origin }) => c.notes.map((n) => ({ ...n, t: origin + n.t, _c: c.id })));
  }
  // The clip a note belongs to: its own, or (a new note) the one it lands in, else the nearest.
  function ownerOf(n, list) {
    if (n._c && list.some((x) => x.c.id === n._c)) return n._c;
    const inside = list.find((x) => n.t >= x.start - 1e-9 && n.t < x.end - 1e-9);
    if (inside) return inside.c.id;
    let best = list[0];
    for (const x of list) if (Math.min(Math.abs(n.t - x.start), Math.abs(n.t - x.end)) < Math.min(Math.abs(n.t - best.start), Math.abs(n.t - best.end))) best = x;
    return best.c.id;
  }
  // The shown notes back into their clips: { id: notes in that clip's beats }.
  function splitNotes(notes) {
    const list = multiClips();
    const out = Object.fromEntries(list.map((x) => [x.c.id, []]));
    for (const n of notes) {
      const id = ownerOf(n, list);
      const x = list.find((y) => y.c.id === id);
      const { _c, ...rest } = n;
      out[id].push({ ...rest, t: Math.max(0, n.t - x.origin) });
    }
    return out;
  }
  // The controller lane shows for one clip only.
  const laneOn = () => !!st.lane && !st.multi;

  function clampScroll(k = geo()) {
    const visible = Math.floor((k.bottom - RULER) / ROW);
    st.scroll = Math.max(0, Math.min(Math.max(0, k.rows.length - visible), st.scroll));
  }

  // Scrolls the notes (or middle C) into view: centred when they fit, else the highest near the top.
  function home() {
    const k = geo();
    // An empty Drum Rack clip shows its lowest pads, the kick at the bottom.
    if (!st.notes.length && padMode()) { st.scroll = k.rows.length; clampScroll(k); return; }
    const ps = st.notes.length ? st.notes.map((n) => n.p) : [60, 72];
    const row = (p) => { const i = k.rows.findIndex((r) => r <= p); return i < 0 ? k.rows.length - 1 : i; };
    const top = row(Math.max(...ps)), low = row(Math.min(...ps));
    const visible = Math.floor((k.bottom - RULER) / ROW);
    st.scroll = low - top + 1 <= visible ? Math.round((top + low - visible + 1) / 2) : top - 2;
    clampScroll(k);
  }

  // ids: more clips to open with it (multi-clip editing; arrangement clips only).
  function open(id, src = null, ids = null) {
    st.id = id;
    st.src = src;
    const more = !src && ids ? [...new Set([id, ...ids])] : [];
    st.multi = more.length > 1 ? more : null;
    st.sel.clear();
    const c = clip();
    if (!c) return;
    st.notes = st.multi ? multiNotes() : c.notes.map((n) => ({ ...n }));
    st.cc = L.ccLanesOf(c.cc);
    st.ccSel = null;
    // A Drum Rack's clip opens folded to its pads (Live's); another clip unfolds from them.
    if (rack()) st.fold = 'pads';
    else if (st.fold === 'pads') st.fold = null;
    // A clip with a step pattern opens as steps (Live 13 keeps the clip's view).
    showSteps(!!c.seq && !st.multi);
    // A clip with lanes shows its first, if none is picked.
    if (!st.lane && Object.keys(st.cc).length) st.lane = Object.keys(st.cc)[0];
    st.focus = true;
    size();
    home();
    syncBar();
    draw();
  }

  function refresh() {
    if (!st.id) return;
    if (st.multi) {
      // Clips deleted meanwhile leave; one left is edited alone.
      const ids = multiClips().map((x) => x.c.id);
      if (ids.length < 2) st.multi = null;
      else st.multi = ids;
      if (!ids.includes(st.id) && ids.length) st.id = ids[0];
    }
    const c = clip();
    if (!c) { onClose(); return; }
    if (!st.drag) {
      // The song keeps notes sorted: find the selected ones again by what they are.
      const picked = [...st.sel].map((i) => st.notes[i]).filter(Boolean);
      st.notes = st.multi ? multiNotes() : c.notes.map((n) => ({ ...n }));
      st.cc = L.ccLanesOf(c.cc);
      const same = (a, b) => a.p === b.p && Math.abs(a.t - b.t) < 1e-9 && (!a._c || !b._c || a._c === b._c);
      st.sel = new Set(st.notes.map((n, i) => (picked.some((x) => same(n, x)) ? i : -1)).filter((i) => i >= 0));
    }
    syncBar();
    draw();
  }

  // extra: more of the clip's fields to change with the notes (its step pattern: seq).
  function commit(label, extra = {}) {
    if (st.multi) {
      // Each clip gets its own notes back, all in one undo step.
      const by = splitNotes(st.notes);
      // (Rust's updateMidi: the song's other MIDI clips are left as they are, fields this page
      // doesn't know included.)
      song.command(label, Object.entries(by).map(([id, notes]) => ({ cmd: 'updateMidi', id, changes: { notes } })));
      return;
    }
    const notes = st.notes.map((n) => ({ ...n }));
    const cc = L.ccLanesOf(st.cc);
    if (st.src) st.src.commit(label, notes, cc, extra);
    else song.command(label, { cmd: 'updateMidi', id: st.id, changes: { notes, cc, ...extra } });
  }

  // ---- The step sequencer view (stepseq.js) ----
  const steps = createStepView({
    root: stepRoot,
    host: {
      clip: () => clip(),
      span: () => span(),
      track: () => song.tracks()[clip()?.lane ?? -1],
      beat: () => { const c = clip(); return !c ? null : st.src ? st.src.beat?.() ?? null : beatIn(c, ui.playhead ?? 0); },
      commit: (label, seq, notes) => {
        st.notes = notes.map((n) => ({ ...n }));
        st.sel.clear();
        commit(label, { seq: seq || '' });
      },
    },
  });
  function showSteps(on) {
    st.steps = on;
    stepRoot.hidden = !on;
    canvas.style.display = on ? 'none' : '';
    root.classList.toggle('steps', on);
    if (on) steps.render();
  }

  // Applies a pure edit to the selection (all notes when nothing is selected) as one undo step.
  function edit(label, f) {
    if (!st.notes.length) return;
    const out = f(st.notes, st.sel);
    if (Array.isArray(out)) st.notes = out;
    else { st.notes = out.notes; st.sel = out.ids; }
    commit(label);
    draw();
  }

  // A generator: adds notes even to an empty clip.
  function generate(label, f) {
    if (!st.id) return;
    const out = f(st.notes);
    st.notes = out.notes;
    st.sel = out.ids;
    commit(label);
    draw();
  }
  // The span a generator fills: the clip's length in beats from its start (as shown).
  const span = () => { const k = geo(); return { from: k.from, len: k.beats }; };
  // The scale the generators keep to: the clip's when its scale is on.
  const genScale = () => (scale().on ? scale() : null);
  let seedCount = 0, rhythmCount = 0, shapeCount = 0, shuffleCount = 0;

  function setScale(changes) {
    const s = { ...scale(), ...changes };
    if (st.src) return; // a slot keeps no scale of its own yet
    song.command(s.on !== scale().on ? (s.on ? 'Scale on' : 'Scale off') : 'Scale', { cmd: 'updateMidi', id: st.id, changes: { scale: s } });
  }

  function setFold(f) {
    // On a Drum Rack's clip Fold shows its pads, or every key.
    if (f === 'notes' && rack()) f = 'pads';
    st.fold = st.fold === f ? null : f;
    if (st.fold === 'scale' && !scale().on) setScale({ on: true });
    home();
    syncBar();
    draw();
  }

  const qGrid = () => q.grid || st.grid;
  function quantise() {
    edit('Quantise', (n, s) => N.quantize(n, s, { grid: qGrid(), amount: q.amount / 100, start: q.start, end: q.end }));
  }

  function hit(x, y) {
    const k = geo();
    if (y >= k.bottom) return null;
    for (let i = st.notes.length - 1; i >= 0; i--) {
      const n = st.notes[i];
      const y0 = k.y(n.p);
      if (y0 == null) continue;
      const x0 = k.x(n.t), x1 = k.x(n.t + n.d);
      if (x >= x0 && x <= x1 && y >= y0 && y < y0 + ROW) return { i, edge: x1 - x <= EDGE && x1 - x0 > EDGE * 1.5 };
    }
    return null;
  }

  // The velocity bar under x (a selected one first), or null.
  function hitVel(x) {
    const k = geo();
    let best = null;
    st.notes.forEach((n, i) => {
      const x0 = k.x(n.t);
      if (x < x0 - 3 || x > x0 + 6) return;
      const score = (st.sel.has(i) ? 0 : 100) + Math.abs(x - x0);
      if (!best || score < best.score) best = { i, score };
    });
    return best?.i ?? null;
  }

  const velFromY = (y, k) => N.clampVel(1 + (126 * (k.velBottom - 6 - y)) / (VEL_H - 14));

  // ---- The controller lane ----

  const laneTop = (k) => k.velBottom + 16;
  const laneBottom = (k) => k.H - 6;
  // A lane value at y, and the y of a value.
  function ccFromY(y, k, info) {
    const f = Math.max(0, Math.min(1, (laneBottom(k) - y) / (laneBottom(k) - laneTop(k))));
    return Math.round(info.min + f * (info.max - info.min));
  }
  const ccY = (v, k, info) => laneBottom(k) - ((v - info.min) / (info.max - info.min)) * (laneBottom(k) - laneTop(k));
  const lanePts = () => st.cc[st.lane] || [];
  // The point under (x, y) in the lane, or null.
  function hitCc(x, y, k, info) {
    let best = null;
    lanePts().forEach(([t, v], i) => {
      const d = Math.hypot(k.x(t) - x, ccY(v, k, info) - y);
      if (d <= 6 && (!best || d < best.d)) best = { i, d };
    });
    return best?.i ?? null;
  }
  function setLane(points) {
    const p = L.lanePoints(points, st.lane);
    if (p.length) st.cc = { ...st.cc, [st.lane]: p };
    else { const { [st.lane]: _, ...rest } = st.cc; st.cc = rest; }
  }
  // A lane's text for a value: a bend in semitones, a pedal on or off, the rest as numbers.
  function ccText(info, v) {
    if (info.kind === 1) return `${v > 0 ? '+' : ''}${((v / 8192) * 2).toFixed(2)} st`;
    if (info.kind === 0 && info.number >= 64 && info.number <= 69) return `${v} (${v >= 64 ? 'on' : 'off'})`;
    return String(v);
  }

  function drawLane(k, color) {
    const info = L.laneInfo(st.lane);
    if (!info) return;
    const top = k.velBottom;
    g.fillStyle = '#0b0c10';
    g.fillRect(0, top, k.W, k.H - top);
    g.fillStyle = '#22262f';
    g.fillRect(0, top, k.W, 1);
    const y0 = laneTop(k), y1 = laneBottom(k);
    g.fillStyle = 'rgba(255,255,255,0.04)';
    g.fillRect(KEYS_W, Math.round(ccY(info.kind === 1 ? 0 : (info.min + info.max) / 2, k, info)), k.W - KEYS_W, 1);
    g.fillStyle = '#5b6070';
    g.font = '600 9px system-ui';
    g.textBaseline = 'middle';
    g.fillText(info.short.toUpperCase(), 6, top + 12);
    const pts = lanePts();
    if (!pts.length) {
      g.fillStyle = '#3a4050';
      g.fillText(st.draw ? 'Drag to draw' : 'Click to add a point', KEYS_W + 8, (y0 + y1) / 2);
      return;
    }
    g.save();
    g.beginPath();
    g.rect(KEYS_W, top + 1, k.W - KEYS_W, k.H - top);
    g.clip();
    // The line, flat before the first point and after the last; the area under it.
    const xs = pts.map(([t]) => k.x(t)), ys = pts.map(([, v]) => ccY(v, k, info));
    const base = ccY(info.kind === 1 ? 0 : info.min, k, info);
    g.beginPath();
    g.moveTo(KEYS_W, ys[0]);
    for (let i = 0; i < pts.length; i++) g.lineTo(xs[i], ys[i]);
    g.lineTo(k.W, ys[ys.length - 1]);
    g.lineTo(k.W, base);
    g.lineTo(KEYS_W, base);
    g.closePath();
    g.globalAlpha = 0.18;
    g.fillStyle = color;
    g.fill();
    g.globalAlpha = 1;
    g.beginPath();
    g.moveTo(KEYS_W, ys[0]);
    for (let i = 0; i < pts.length; i++) g.lineTo(xs[i], ys[i]);
    g.lineTo(k.W, ys[ys.length - 1]);
    g.strokeStyle = color;
    g.lineWidth = 1.5;
    g.stroke();
    // Points, unless they crowd (drawn steps).
    if (pts.length < (k.W - KEYS_W) / 4) {
      pts.forEach((_, i) => {
        const on = st.ccSel === i;
        g.fillStyle = on ? '#ffffff' : color;
        g.fillRect(xs[i] - (on ? 3 : 2), ys[i] - (on ? 3 : 2), on ? 6 : 4, on ? 6 : 4);
      });
    }
    g.restore();
  }

  // Draw mode: the drag paints the grid cells it crosses, each held at the value under it.
  function paint(d, k, x, y, info) {
    const cell = Math.floor((k.t(x) - k.from) / st.grid + 1e-9);
    const v = ccFromY(y, k, info);
    const prev = d.cell ?? cell;
    const lo = Math.min(prev, cell), hi = Math.max(prev, cell);
    for (let c = lo; c <= hi; c++) if (c >= 0 && c * st.grid < k.beats - 1e-9) d.cells.set(c, v);
    if (!d.cells.size) return;
    d.cell = cell;
    const cells = [...d.cells.keys()].sort((a, b) => a - b);
    const t0 = k.from + cells[0] * st.grid, t1 = k.from + (cells[cells.length - 1] + 1) * st.grid;
    // A step per run of equal cells: its start and its end.
    const steps = [];
    cells.forEach((c, i) => {
      const val = d.cells.get(c), end = [k.from + (c + 1) * st.grid, val];
      if (i && cells[i - 1] === c - 1 && d.cells.get(cells[i - 1]) === val) steps[steps.length - 1] = end;
      else steps.push([k.from + c * st.grid, val], end);
    });
    const before = d.base.filter(([t]) => t < t0 - 1e-9), after = d.base.filter(([t]) => t > t1 + 1e-9);
    // Where the drawing ends, the lane goes back to what it was there.
    const back = d.base.length && after.length === 0 && d.base[d.base.length - 1][0] > t0 ? [[t1, L.laneValueAt(d.base, t1)]] : [];
    setLane([...before, ...steps, ...back, ...after]);
    st.hint = { x, y, text: ccText(info, v) };
  }

  function draw() {
    if (st.steps) { syncStepsBtn(); steps.render(); return; }
    const c = clip();
    const k = geo();
    const d = devicePixelRatio;
    const sc = scale();
    g.setTransform(d, 0, 0, d, 0, 0);
    g.clearRect(0, 0, k.W, k.H);
    g.fillStyle = '#0d0f14';
    g.fillRect(0, 0, k.W, k.H);
    const color = ui.tracks[c?.lane]?.color || '#46d1e0';
    // Several clips: each note in its own clip's track colour.
    const spans = st.multi ? multiClips() : [];
    const laneOfClip = new Map(spans.map((x) => [x.c.id, x.c.lane]));
    const colorOf = (n) => (n._c ? ui.tracks[laneOfClip.get(n._c)]?.color || color : color);
    const folded = !!st.fold;
    g.save();
    g.beginPath();
    g.rect(0, RULER, k.W, k.bottom - RULER);
    g.clip();
    // Rows: in scale mode the scale's rows are lit and its root is marked.
    for (let i = st.scroll; i < k.rows.length; i++) {
      const p = k.rows[i];
      const y = RULER + (i - st.scroll) * ROW;
      if (y > k.bottom) break;
      const black = !padMode() && BLACK.has(p % 12);
      const inS = sc.on && N.inScale(p, sc);
      g.fillStyle = sc.on ? (inS ? '#151922' : '#0a0b0e') : black ? '#0b0c10' : '#12141a';
      g.fillRect(KEYS_W, y, k.W - KEYS_W, ROW);
      if (sc.on && p % 12 === sc.root) { g.fillStyle = 'rgba(70,209,224,0.07)'; g.fillRect(KEYS_W, y, k.W - KEYS_W, ROW); }
      if (p % 12 === 0 || folded) { g.fillStyle = folded ? '#1a1d25' : '#22262f'; g.fillRect(KEYS_W, y + ROW - 1, k.W - KEYS_W, 1); }
      // Keyboard
      g.fillStyle = black ? '#1d212b' : '#d8dbe3';
      g.fillRect(0, y, KEYS_W - 2, ROW - 1);
      if (inS) { g.fillStyle = p % 12 === sc.root ? '#46d1e0' : 'rgba(70,209,224,0.55)'; g.fillRect(KEYS_W - 5, y, 3, ROW - 1); }
      if (p % 12 === 0 || folded) {
        g.fillStyle = black ? '#9aa0b0' : '#5b6070';
        g.font = ROW >= 16 ? '11px system-ui' : '9px system-ui';
        g.textBaseline = 'middle';
        g.fillText(rowName(p), 4, y + ROW / 2, KEYS_W - 8);
      }
    }
    // Grid
    const tempo = song.tempo();
    // A bar in quarter notes (3.5 in 7/8), and the meter's beat (an eighth in 7/8).
    const bq = L.barQuarters(tempo), bu = 4 / L.meterUnit(tempo.unit);
    for (let t = Math.ceil(k.from / st.grid - 1e-9) * st.grid; t <= k.from + k.beats + 1e-9; t += st.grid) {
      const x = Math.round(k.x(t));
      const onBar = Math.abs(t / bq - Math.round(t / bq)) < 1e-6;
      const onBeat = Math.abs(t / bu - Math.round(t / bu)) < 1e-6;
      g.fillStyle = onBar ? 'rgba(255,255,255,0.16)' : onBeat ? 'rgba(255,255,255,0.08)' : 'rgba(255,255,255,0.03)';
      g.fillRect(x, RULER, 1, k.bottom - RULER);
    }
    // Several clips: what lies outside every clip is shaded, and each clip starts with a line.
    if (spans.length) {
      g.fillStyle = 'rgba(0,0,0,0.45)';
      let at = k.from;
      for (const x of spans) {
        if (x.start > at) g.fillRect(k.x(at), RULER, k.x(x.start) - k.x(at), k.bottom - RULER);
        at = Math.max(at, x.end);
      }
      for (const x of spans) {
        g.fillStyle = ui.tracks[x.c.lane]?.color || color;
        g.globalAlpha = 0.6;
        g.fillRect(Math.round(k.x(x.start)), RULER, 1, k.bottom - RULER);
        g.globalAlpha = 1;
        g.font = '600 9px system-ui';
        g.textBaseline = 'top';
        g.fillStyle = 'rgba(200,204,214,0.7)';
        g.fillText(x.c.name || 'Clip', k.x(x.start) + 4, RULER + 3, Math.max(0, k.x(x.end) - k.x(x.start) - 8));
      }
    }
    // Notes
    st.notes.forEach((n, i) => {
      const y = k.y(n.p);
      if (y == null || y + ROW < RULER || y > k.bottom) return;
      const x0 = k.x(n.t), x1 = Math.max(x0 + 3, k.x(n.t + n.d));
      const out = sc.on && !N.inScale(n.p, sc);
      g.globalAlpha = 0.45 + 0.55 * (n.v / 127);
      g.fillStyle = out ? '#ffb547' : colorOf(n);
      g.fillRect(x0 + 0.5, y + 0.5, x1 - x0 - 1, ROW - 1);
      g.globalAlpha = 1;
      // A chance below 100%: a bar along the bottom, as long as the chance; a velocity range: a
      // tick at the top end that goes up or down.
      if (n.chance != null && n.chance < 1) {
        g.fillStyle = 'rgba(0,0,0,0.55)';
        g.fillRect(x0 + 1, y + ROW - 3, x1 - x0 - 2, 2);
        g.fillStyle = '#ffffff';
        g.fillRect(x0 + 1, y + ROW - 3, Math.max(1, (x1 - x0 - 2) * n.chance), 2);
      }
      if (n.velRange) {
        g.fillStyle = 'rgba(255,255,255,0.85)';
        g.fillRect(x1 - 3, n.velRange > 0 ? y + 1 : y + ROW / 2, 2, ROW / 2 - 1);
      }
      // Its own expression (MPE): the bend as a line from the note's middle (a row a
      // semitone), slide and pressure as lines inside the note, low to high.
      for (const [key, col] of [['bend', '#ffffff'], ['slide', '#7cf2ff'], ['pressure', '#ffd36b']]) {
        const pts = n[key];
        if (!pts?.length) continue;
        const yOf = key === 'bend' ? (v) => y + ROW / 2 - v * ROW : (v) => y + ROW - 1 - v * (ROW - 2);
        g.strokeStyle = col;
        g.globalAlpha = st.expr && st.expr !== key ? 0.35 : 0.9;
        g.lineWidth = 1.25;
        g.beginPath();
        g.moveTo(k.x(n.t + pts[0][0]), yOf(pts[0][1]));
        for (const [t, v] of pts) g.lineTo(k.x(n.t + t), yOf(v));
        g.lineTo(x1, yOf(pts[pts.length - 1][1]));
        g.stroke();
        g.globalAlpha = 1;
      }
      if (st.sel.has(i)) { g.strokeStyle = '#ffffff'; g.lineWidth = 1.5; g.strokeRect(x0 + 0.75, y + 0.75, x1 - x0 - 1.5, ROW - 1.5); }
    });
    // The selection box.
    const m = st.drag?.kind === 'box' && st.drag.moved ? st.drag : null;
    if (m) {
      g.fillStyle = 'rgba(70,209,224,0.10)';
      g.strokeStyle = 'rgba(70,209,224,0.8)';
      g.lineWidth = 1;
      const x = Math.min(m.x0, m.x), y = Math.min(m.y0, m.y);
      g.fillRect(x, y, Math.abs(m.x - m.x0), Math.abs(m.y - m.y0));
      g.strokeRect(x + 0.5, y + 0.5, Math.abs(m.x - m.x0), Math.abs(m.y - m.y0));
    }
    g.restore();
    // Ruler
    g.fillStyle = '#0b0c10';
    g.fillRect(0, 0, k.W, RULER);
    for (let t = Math.ceil(k.from / bu - 1e-9) * bu; t <= k.from + k.beats; t += bu) {
      const x = Math.round(k.x(t));
      const bar = Math.abs(t / bq - Math.round(t / bq)) < 1e-6;
      g.fillStyle = bar ? '#8a90a0' : '#3a4050';
      g.fillRect(x, RULER - (bar ? 8 : 4), 1, 8);
      if (bar) { g.font = '600 10px system-ui'; g.textBaseline = 'middle'; g.fillText(String(Math.round(t / bq) + 1), x + 3, RULER / 2 - 1); }
    }
    // Several clips: each one's span and name along the ruler, in its track's colour.
    for (const x of spans) {
      const x0 = k.x(x.start), x1 = k.x(x.end);
      g.fillStyle = ui.tracks[x.c.lane]?.color || color;
      g.globalAlpha = 0.85;
      g.fillRect(x0, RULER - 3, Math.max(2, x1 - x0 - 1), 3);
      g.globalAlpha = 1;
    }
    // Velocity lane
    const top = k.bottom;
    g.fillStyle = '#0b0c10';
    g.fillRect(0, top, k.W, k.velBottom - top);
    g.fillStyle = '#22262f';
    g.fillRect(0, top, k.W, 1);
    g.fillStyle = 'rgba(255,255,255,0.04)';
    for (const v of [32, 64, 96]) g.fillRect(KEYS_W, Math.round(k.velBottom - 6 - ((v - 1) * (VEL_H - 14)) / 126), k.W - KEYS_W, 1);
    g.fillStyle = '#5b6070';
    g.font = '600 9px system-ui';
    g.textBaseline = 'middle';
    g.fillText('VELOCITY', 6, top + 12);
    const order = st.notes.map((_, i) => i).sort((a, b) => Number(st.sel.has(a)) - Number(st.sel.has(b)));
    for (const i of order) {
      const n = st.notes[i];
      const x = Math.round(k.x(n.t));
      if (x < KEYS_W - 2 || x > k.W) continue;
      const h = 1 + ((n.v - 1) * (VEL_H - 14)) / 126;
      const on = st.sel.has(i);
      g.fillStyle = on ? '#ffffff' : color;
      g.globalAlpha = on ? 0.95 : 0.7;
      g.fillRect(x, k.velBottom - 6 - h, 2, h);
      g.fillRect(x - 1, k.velBottom - 6 - h - 1, 5, 3);
      g.globalAlpha = 1;
    }
    if (laneOn()) drawLane(k, color);
    // A readout while dragging (velocity, or the note under a moved note).
    if (st.hint) {
      g.font = '600 10px ui-monospace, Consolas, monospace';
      const w = g.measureText(st.hint.text).width + 10;
      const x = Math.min(k.W - w - 4, st.hint.x + 12), y = Math.max(RULER + 2, st.hint.y - 22);
      g.fillStyle = 'rgba(29,33,43,0.95)';
      g.fillRect(x, y, w, 16);
      g.fillStyle = '#e8eaf0';
      g.fillText(st.hint.text, x + 5, y + 8);
    }
    // Everything but the playhead is kept, so while playing each frame only copies it back and
    // moves the playhead (tick).
    if (bg.width !== canvas.width || bg.height !== canvas.height) { bg.width = canvas.width; bg.height = canvas.height; }
    bgg.setTransform(1, 0, 0, 1, 0, 0);
    bgg.clearRect(0, 0, bg.width, bg.height);
    bgg.drawImage(canvas, 0, 0);
    // On several clips the view is the song's beats: the playhead's beat is the song's.
    shown = c ? { at: st.multi ? 0 : c.at, offset: st.multi ? 0 : c.offset, from: k.from, beats: k.beats, ppb: k.ppb, H: k.H } : null;
    drawPlayhead();
    syncVelocity();
  }

  // The playhead, when it is inside the clip, over what draw() made (`shown`).
  function drawPlayhead() {
    if (!shown) return;
    const t = st.src ? st.src.beat?.() ?? -1 : beatIn(shown, ui.playhead ?? 0);
    if (t >= shown.from && t <= shown.from + shown.beats) {
      g.setTransform(devicePixelRatio, 0, 0, devicePixelRatio, 0, 0);
      g.fillStyle = '#46d1e0';
      g.fillRect(Math.round(KEYS_W + (t - shown.from) * shown.ppb), 0, 1.5, shown.H);
    }
  }

  // Each frame while playing: the playhead moves over the kept drawing; everything else is
  // drawn again only when it changes (draw()).
  function tick() {
    if (st.steps) { steps.tick(); return; }
    if (!shown || bg.width !== canvas.width || bg.height !== canvas.height) { draw(); return; }
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, canvas.width, canvas.height);
    g.drawImage(bg, 0, 0);
    drawPlayhead();
  }

  const local = (e) => { const r = canvas.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };

  // A new note at (x, y): on the grid, on the scale in scale mode.
  function noteAt(x, y) {
    const k = geo();
    const sc = scale();
    let p = k.p(y);
    if (sc.on && !padMode()) p = N.snapToScale(p, sc); // a pad is a pad, in a scale or not
    return { p, t: Math.max(k.from, N.snapBeat(k.t(x) - st.grid / 2, st.grid)), d: st.lastLen, v: 100 };
  }

  // Moves the started notes by dt beats and `drow` rows: semitones, or rows of the fold.
  function moveBy(start, dt, drow, list) {
    if (!st.fold) return N.shift(start, st.sel, dt, -drow);
    const index = new Map(list.map((p, i) => [p, i]));
    const idx = [...st.sel].map((i) => index.get(start[i].p)).filter((i) => i != null);
    const r = idx.length ? Math.max(-Math.min(...idx), Math.min(list.length - 1 - Math.max(...idx), drow)) : 0;
    const moved = N.shift(start, st.sel, dt, 0);
    return moved.map((n, i) => (st.sel.has(i) && index.has(start[i].p) ? { ...n, p: list[index.get(start[i].p) + r] } : n));
  }

  // A point of the note's expression being drawn at (x, y): time from the note's start (never
  // back in time), the value from how far the pointer is above (or below) where it began: a
  // row a semitone for a bend, 60 px the whole range for slide and pressure.
  function exprPoint(d, k, x, y) {
    const n = d.start[d.i];
    const a = L.NOTE_EXPR[d.key];
    const t = Math.max(0, Math.min(n.d, k.t(x) - n.t));
    const v = d.key === 'bend' ? Math.round(((d.y0 - y) / ROW) * 100) / 100 : Math.max(a.min, Math.min(a.max, (d.y0 - y) / 60));
    const last = d.pts[d.pts.length - 1];
    if (last && t < last[0] + 1 / 256) { if (Math.abs(t - last[0]) < 1 / 256) last[1] = v; } else d.pts.push([t, v]);
    const clean = L.noteExpr({ [d.key]: d.pts })[d.key];
    st.notes = d.start.map((m, i) => (i === d.i ? { ...m, [d.key]: clean } : m));
    st.hint = { x, y, text: d.key === 'bend' ? `${v > 0 ? '+' : ''}${v.toFixed(2)} st` : `${a.name} ${Math.round(v * 100)}%` };
  }

  canvas.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || !clip()) return;
    st.focus = true;
    closePop();
    const { x, y } = local(e);
    if (x < KEYS_W || y < RULER) return;
    canvas.setPointerCapture(e.pointerId);
    const k = geo();
    const start = st.notes.map((n) => ({ ...n }));
    if (laneOn() && y >= k.velBottom) {
      const info = L.laneInfo(st.lane);
      const base = lanePts().map((p) => [...p]);
      const i = hitCc(x, y, k, info);
      if (i != null) {
        st.ccSel = i;
        st.drag = { kind: 'cc-move', x0: x, y0: y, base, i, moved: false };
      } else if (st.draw) {
        st.drag = { kind: 'cc-paint', x0: x, y0: y, base, cells: new Map(), moved: true };
        paint(st.drag, k, x, y, info);
      } else {
        // A new point on the grid (Alt: where clicked), then dragged like any.
        const t = e.altKey ? k.t(x) : N.snapBeat(k.t(x), st.grid);
        const pt = [Math.max(k.from, t), ccFromY(y, k, info)];
        const list = [...base, pt].sort((a, b) => a[0] - b[0]);
        setLane(list);
        st.ccSel = lanePts().findIndex((p) => p[0] === pt[0] && p[1] === pt[1]);
        st.drag = { kind: 'cc-move', x0: x, y0: y, base: lanePts().map((p) => [...p]), i: st.ccSel, moved: true, made: true };
      }
      draw();
      return;
    }
    if (y >= k.bottom) {
      // The velocity lane: one bar, or the selection relatively.
      const i = hitVel(x);
      if (i == null) return;
      if (!st.sel.has(i)) st.sel = new Set([i]);
      st.drag = { kind: 'vel-lane', x0: x, y0: y, start, i, moved: false, relative: st.sel.size > 1 };
      draw();
      return;
    }
    const h = hit(x, y);
    if (h && st.expr) {
      // Expression mode (MPE): drawing over a note writes its bend, slide or pressure afresh.
      st.sel = new Set([h.i]);
      st.drag = { kind: 'expr', x0: x, y0: y, i: h.i, key: st.expr, start, moved: true, pts: [] };
      exprPoint(st.drag, k, x, y);
      draw();
      return;
    }
    if (h) {
      if (e.shiftKey && !e.altKey) { if (st.sel.has(h.i)) st.sel.delete(h.i); else st.sel.add(h.i); draw(); return; }
      if (!st.sel.has(h.i)) st.sel = new Set([h.i]);
      st.drag = { kind: e.altKey ? 'velocity' : h.edge ? 'resize' : 'move', x0: x, y0: y, start, i: h.i, moved: false, rows: k.rows, erase: st.draw };
    } else if (st.draw) {
      // Draw a note, then drag to set its length.
      st.notes.push(noteAt(x, y));
      st.sel = new Set([st.notes.length - 1]);
      st.drag = { kind: 'resize', x0: x, y0: y, start: st.notes.map((m) => ({ ...m })), i: st.notes.length - 1, moved: true, made: true };
    } else {
      st.drag = { kind: 'box', x0: x, y0: y, x, y, base: e.shiftKey ? new Set(st.sel) : new Set(), moved: false };
      if (!e.shiftKey) st.sel = new Set();
    }
    draw();
  });

  canvas.addEventListener('pointermove', (e) => {
    const { x, y } = local(e);
    const d = st.drag;
    if (!d) {
      const k = geo();
      const h = x >= KEYS_W && y >= RULER ? hit(x, y) : null;
      if (laneOn() && y >= k.velBottom && x >= KEYS_W) { canvas.style.cursor = hitCc(x, y, k, L.laneInfo(st.lane)) != null ? 'move' : st.draw ? 'crosshair' : 'copy'; return; }
      const lane = y >= k.bottom && x >= KEYS_W;
      canvas.style.cursor = lane ? (hitVel(x) != null ? 'ns-resize' : 'default') : h ? (h.edge ? 'ew-resize' : 'grab') : st.draw ? 'crosshair' : 'default';
      return;
    }
    if (!d.moved && Math.hypot(x - d.x0, y - d.y0) < 3) return;
    d.moved = true;
    const k = geo(d.rows);
    const grid = e.altKey && d.kind !== 'velocity' ? 1 / 64 : st.grid;
    st.hint = null;
    if (d.kind === 'cc-move' || d.kind === 'cc-paint') {
      const info = L.laneInfo(st.lane);
      if (d.kind === 'cc-paint') paint(d, k, x, y, info);
      else {
        const [t0, v0] = d.base[d.i];
        const t = e.shiftKey ? t0 : Math.max(k.from, e.altKey ? t0 + (x - d.x0) / k.ppb : N.snapBeat(t0 + (x - d.x0) / k.ppb, st.grid));
        const v = ccFromY(ccY(v0, k, info) + (y - d.y0), k, info);
        // It stays between its neighbours, so a drag never reorders the lane.
        const lo = d.base[d.i - 1]?.[0] ?? -Infinity, hi = d.base[d.i + 1]?.[0] ?? Infinity;
        const list = d.base.map((p) => [...p]);
        list[d.i] = [Math.min(hi, Math.max(lo, t)), v];
        st.cc = { ...st.cc, [st.lane]: list };
        st.hint = { x, y, text: ccText(info, v) };
      }
      draw();
      return;
    }
    if (d.kind === 'expr') {
      exprPoint(d, k, x, y);
      draw();
      return;
    }
    if (d.kind === 'box') {
      d.x = x;
      d.y = y;
      const kk = geo();
      const t0 = kk.t(d.x0), t1 = kk.t(x);
      const r0 = kk.row(d.y0), r1 = kk.row(Math.min(y, kk.bottom - 1));
      const lo = Math.min(r0, r1), hi = Math.max(r0, r1);
      const pitches = new Set(kk.rows.slice(lo, hi + 1));
      const box = N.inBox(st.notes, t0, t1, 0, 127);
      st.sel = new Set([...d.base, ...[...box].filter((i) => pitches.has(st.notes[i].p))]);
    } else if (d.kind === 'move') {
      const dt = N.snapBeat((x - d.x0) / k.ppb, grid);
      const drow = Math.round((y - d.y0) / ROW);
      st.notes = moveBy(d.start, dt, drow, d.rows);
      st.hint = { x, y, text: rowName(st.notes[d.i].p) };
    } else if (d.kind === 'resize') {
      const base = d.start[d.i];
      const end = Math.max(base.t + grid, N.snapBeat(k.t(x), grid));
      const dd = end - (base.t + base.d);
      st.notes = d.start.map((n, i) => (st.sel.has(i) ? { ...n, d: Math.max(grid, n.d + dd) } : n));
      if (d.made) st.notes[d.i].d = Math.max(grid, end - base.t);
    } else if (d.kind === 'velocity' || (d.kind === 'vel-lane' && d.relative)) {
      const dv = Math.round(-(y - d.y0) / (d.kind === 'velocity' ? 2 : (VEL_H - 14) / 126));
      st.notes = N.addVelocity(d.start, st.sel, dv);
      st.hint = { x, y, text: `vel ${st.notes[d.i].v}` };
    } else {
      st.notes = N.setVelocity(d.start, new Set([d.i]), velFromY(y, k));
      st.hint = { x, y, text: `vel ${st.notes[d.i].v}` };
    }
    draw();
  });

  canvas.addEventListener('pointerup', () => {
    const d = st.drag;
    st.drag = null;
    st.hint = null;
    if (!d) return;
    if (d.kind === 'box') { draw(); return; }
    if (d.kind === 'expr') { commit(`Note ${L.NOTE_EXPR[d.key].name.toLowerCase()}`); return; }
    if (d.kind === 'cc-move' || d.kind === 'cc-paint') {
      setLane(lanePts());
      if (d.moved) commit(d.made ? 'Add controller point' : d.kind === 'cc-paint' ? 'Draw controller' : 'Move controller point');
      else draw();
      return;
    }
    if (d.made) st.lastLen = st.notes[d.i].d;
    if (d.kind === 'resize' && !d.made && d.moved) st.lastLen = st.notes[d.i].d;
    if (d.moved) commit(d.made ? 'Add note' : d.kind === 'move' ? 'Move notes' : d.kind === 'resize' ? 'Note length' : 'Velocity');
    else if (d.erase) {
      // Draw mode: a click on a note takes it away.
      st.notes.splice(d.i, 1);
      st.sel.clear();
      commit('Delete note');
    } else draw();
  });

  // A gesture cancelled by the browser or the system (a pen or touch taken over, capture lost
  // without a pointerup): nothing is committed, and the notes go back to what the song holds.
  const cancelDrag = () => {
    if (!st.drag) return;
    st.drag = null;
    st.hint = null;
    refresh();
  };
  canvas.addEventListener('pointercancel', cancelDrag);
  canvas.addEventListener('lostpointercapture', cancelDrag); // after a pointerup, nothing is left to cancel

  canvas.addEventListener('dblclick', (e) => {
    const { x, y } = local(e);
    const kk = geo();
    if (laneOn() && y >= kk.velBottom) {
      const i = hitCc(x, y, kk, L.laneInfo(st.lane));
      if (i == null) return;
      setLane(lanePts().filter((_, j) => j !== i));
      st.ccSel = null;
      commit('Delete controller point');
      return;
    }
    if (x < KEYS_W || y < RULER || y >= geo().bottom || st.draw) return; // Draw mode: clicks do it
    const h = hit(x, y);
    if (h) {
      st.notes.splice(h.i, 1);
      st.sel.clear();
      commit('Delete note');
      return;
    }
    st.notes.push(noteAt(x, y));
    st.sel = new Set([st.notes.length - 1]);
    commit('Add note');
  });

  canvas.addEventListener('wheel', (e) => {
    e.preventDefault();
    st.scroll += Math.sign(e.deltaY) * 3;
    clampScroll();
    draw();
  }, { passive: false });

  // ---- The tool bar ----

  const btn = (label, title, onclick, cls = '') => {
    const b = el('button', `roll-btn ${cls}`, label);
    b.title = title;
    b.onclick = () => { onclick(); st.focus = true; };
    return b;
  };
  const name = el('span', 'roll-name');
  const stepsBtn = btn('Steps', 'Step sequencer view of this clip (Alt+S): steps write ordinary notes', () => toggleSteps(), 'roll-steps');
  function syncStepsBtn() { stepsBtn.classList.toggle('on', !!st.steps); }
  function toggleSteps() { if (st.multi) return; showSteps(!st.steps); syncStepsBtn(); if (!st.steps) { size(); draw(); } }
  const drawBtn = btn('Draw', 'Draw notes with a click (B)', () => toggleDraw());
  const gridSel = el('select', 'roll-select');
  options(gridSel, GRIDS.map((x) => [x, gridName(x)]));
  gridSel.title = 'Grid (Ctrl+1 narrower, Ctrl+2 wider)';
  gridSel.onchange = () => { st.grid = Number(gridSel.value); gridSel.blur(); draw(); };
  const scaleBtn = btn('Scale', 'Scale mode: highlight the scale, snap new notes to it (Alt+K)', () => setScale({ on: !scale().on }));
  const rootSel = el('select', 'roll-select');
  options(rootSel, NAMES.map((n, i) => [i, n]));
  rootSel.title = 'Root';
  rootSel.onchange = () => { setScale({ root: Number(rootSel.value) }); rootSel.blur(); };
  const modeSel = el('select', 'roll-select');
  options(modeSel, Object.entries(L.SCALES).map(([id, s]) => [id, s.name]));
  modeSel.title = 'Scale';
  modeSel.onchange = () => { setScale({ mode: modeSel.value }); modeSel.blur(); };
  const foldBtn = btn('Fold', 'Show only rows with notes (Alt+F)', () => setFold('notes'));
  const foldScaleBtn = btn('Fold to scale', 'Show only the scale\'s rows (Alt+Shift+F)', () => setFold('scale'));
  const qBtn = btn('Quantise', 'Quantise the selection, or the whole clip (Ctrl+U)', () => quantise());
  const qMore = btn('▾', 'Quantise settings (Ctrl+Shift+U)', () => (pop.hidden ? openPop() : closePop()), 'roll-more');
  const legatoBtn = btn('Legato', 'Each note lasts until the next (Ctrl+L)', () => run('legato'));
  const revBtn = btn('Reverse', 'Reverse in time (Alt+R)', () => run('reverse'));
  const invBtn = btn('Invert', 'Turn upside down (Alt+I)', () => run('invert'));
  const laneSel = el('select', 'roll-select roll-lane');
  laneSel.title = 'The controller lane under the velocity lane: pitch bend, a CC or pressure';
  laneSel.onchange = () => { pickLane(laneSel.value || null); laneSel.blur(); };
  const clearLane = btn('Clear', 'Take every point of this lane away', () => { if (!lanePts().length) return; setLane([]); st.ccSel = null; commit('Clear controller lane'); });
  function pickLane(key) {
    st.lane = key;
    st.ccSel = null;
    try { if (key) localStorage.setItem(LANE_KEY_STORE, key); else localStorage.removeItem(LANE_KEY_STORE); } catch { /* private mode */ }
    size();
    clampScroll();
    syncBar();
    draw();
  }
  // The lanes in the list: the common ones, then every CC; those with points marked.
  function laneOptions() {
    const mark = (k) => (st.cc[k]?.length ? ' •' : '');
    const groups = [['', [['', 'No controller lane']]], ['Common', L.CC_LANES.map((l) => [l.key, `${l.name}${mark(l.key)}`])], ['Every CC', Array.from({ length: 128 }, (_, n) => [`cc${n}`, `${L.laneInfo(`cc${n}`).name}${mark(`cc${n}`)}`])]];
    const sig = JSON.stringify(groups);
    if (laneSel.dataset.sig === sig) return;
    laneSel.dataset.sig = sig;
    laneSel.replaceChildren(...groups.map(([label, list]) => {
      const parent = label ? el('optgroup') : document.createDocumentFragment();
      if (label) parent.label = label;
      for (const [v, text] of list) { const o = el('option', null, text); o.value = v; parent.append(o); }
      return parent;
    }));
  }
  const vel = el('input', 'roll-vel');
  vel.type = 'number';
  vel.min = '1';
  vel.max = '127';
  vel.title = 'The selection\'s velocity (Alt+V); Enter sets it';
  const velLabel = el('label', 'roll-label', 'Vel');
  velLabel.append(vel);
  // Chance (Live 12's probability) and velocity range, for the selection; Enter sets them.
  const numField = (min, max, title) => { const f = el('input', 'roll-vel'); f.type = 'number'; f.min = String(min); f.max = String(max); f.title = title; return f; };
  const chanceIn = numField(0, 100, 'The selection\'s chance: how often in a hundred it plays (Alt+C); Enter sets it');
  const chanceLabel = el('label', 'roll-label', 'Chance');
  chanceLabel.append(chanceIn);
  const rangeIn = numField(-127, 127, 'The selection\'s velocity range: how far each play\'s velocity can stray from its own, up or (below 0) down; Enter sets it');
  const rangeLabel = el('label', 'roll-label', 'Vel ±');
  rangeLabel.append(rangeIn);
  // Generators and transformations (Live 12's MIDI tools), as lists that run what is picked.
  const toolSel = (title, first, list) => {
    const x = el('select', 'roll-select');
    options(x, [['', first], ...list]);
    x.title = title;
    x.onchange = () => { const id = x.value; x.value = ''; x.blur(); if (id) run(id); };
    return x;
  };
  // Expression mode (MPE): picks what drawing over a note writes.
  const exprSel = el('select', 'roll-select');
  options(exprSel, [['', 'Notes'], ...Object.entries(L.NOTE_EXPR).map(([key, a]) => [key, `Draw ${a.name.toLowerCase()}`])]);
  exprSel.title = 'Per-note expression (MPE): draw a note\'s own bend, slide or pressure over it (Alt+X steps through)';
  exprSel.onchange = () => { setExpr(exprSel.value || null); exprSel.blur(); };
  function setExpr(key) { st.expr = key; exprSel.value = key || ''; draw(); }
  const genSel = toolSel('Generate notes into the clip', 'Generate…', [['gen-rhythm', 'Rhythm (again for another)'], ['gen-euclid', 'Euclidean rhythm'], ['gen-seed', 'Seed (random in the scale)'], ['gen-shape', 'Shape (again for the next shape)'], ['gen-stacks', 'Stacks (I–V–vi–IV)']]);
  const xformSel = toolSel('Transform the selection, or every note', 'Transform…', [
    ['strum', 'Strum up'], ['strum-down', 'Strum down'], ['flam', 'Flam'], ['arp-up', 'Arpeggiate up'], ['arp-updown', 'Arpeggiate up and down'],
    ['connect', 'Connect (fill the gaps)'], ['recombine-pitch', 'Recombine: rotate pitches'], ['recombine-shuffle', 'Recombine: shuffle pitches'], ['recombine-velocity', 'Recombine: mirror velocities'],
    ['span-legato', 'Span: legato'], ['span-tenuto', 'Span: tenuto'], ['span-staccato', 'Span: staccato'],
    ['warp-slow', 'Time Warp: slowing down'], ['warp-fast', 'Time Warp: speeding up'],
    ['velshape-rise', 'Velocity Shaper: crescendo'], ['velshape-fall', 'Velocity Shaper: diminuendo'], ['velshape-arch', 'Velocity Shaper: swell'],
    ['chop-2', 'Chop in 2'], ['chop-4', 'Chop in 4'], ['chop-gate', 'Chop in 4, every other'],
    ['glissando', 'Glissando (each note bends into the next)'],
    ['lfo-velocity', 'LFO: velocities in waves'], ['lfo-pitch', 'LFO: pitches in waves (in the scale)'], ['lfo-length', 'LFO: lengths in waves'], ['lfo-chance', 'LFO: chance in waves'],
    ['ornament-grace', 'Ornament: grace notes'], ['ornament-mordent', 'Ornament: mordent'], ['ornament-turn', 'Ornament: turn'], ['ornament-trill', 'Ornament: trill'],
  ]);
  const group = (...xs) => { const s = el('span', 'roll-group'); s.append(...xs); return s; };
  // Groove (Live's groove pool): one per clip, applied as it plays; Commit writes it into the notes.
  const grooveSel = el('select', 'roll-select roll-groove');
  options(grooveSel, [['', 'No groove'], ...L.GROOVES.map((x) => [x.id, x.name])]);
  grooveSel.title = 'Groove: swing applied to this clip as it plays (the notes stay where they are)';
  grooveSel.onchange = () => {
    const id = grooveSel.value;
    grooveSel.blur();
    if (st.src) return;
    change(id ? 'Groove' : 'No groove', (w) => L.updateMidi(w, st.id, { groove: id }));
  };
  const gMore = btn('▾', 'The groove pool: the global amount, and this groove\'s timing, random and velocity', () => (gpop.hidden ? openGroovePop() : closeGroovePop()), 'roll-more');
  const commitBtn = btn('Commit', 'Write the groove into the notes and take it off the clip', () => {
    if (st.src || !clip()?.groove) return;
    change('Commit groove', (w) => L.commitGroove(w, st.id));
  });
  const stepsGroup = group(stepsBtn);
  stepsGroup.classList.add('keep');
  const barGroups = {
    scale: group(scaleBtn, rootSel, modeSel, foldBtn, foldScaleBtn), quantise: group(qBtn, qMore), groove: group(grooveSel, gMore, commitBtn),
    edit: group(legatoBtn, revBtn, invBtn), tools: group(genSel, xformSel), expr: group(exprSel), lane: group(laneSel, clearLane),
    chance: chanceLabel, range: rangeLabel, hint: el('span', 'roll-hint', 'Esc closes'),
  };
  bar.append(name, stepsGroup, group(drawBtn, gridSel), barGroups.scale, barGroups.quantise, barGroups.groove, barGroups.edit, barGroups.tools, barGroups.expr, barGroups.lane, el('span', 'spacer'), velLabel, barGroups.chance, barGroups.range, barGroups.hint);
  // What doesn't fit gives way into a "⋯" menu at the bar's end (rollbar.js).
  const overflow = createRollOverflow({ bar, root, items: barGroups });

  // The groove pool's amounts: the global amount (0..130%) and the clip's groove's own.
  const slider = (max) => { const r = el('input', 'roll-amount'); r.type = 'range'; r.min = '0'; r.max = String(max); r.step = '1'; return r; };
  const gAmount = slider(130), gTiming = slider(100), gRandom = slider(100), gVel = slider(100);
  const gOut = [gAmount, gTiming, gRandom, gVel].map(() => el('output', 'roll-out'));
  const gRow = (label, x, out) => { const r = el('div', 'roll-pop-row'); r.append(el('span', 'roll-label', label), x, out); return r; };
  const gTitle = el('div', 'roll-pop-title', 'Groove pool');
  gpop.append(gTitle, gRow('Amount', gAmount, gOut[0]), gRow('Timing', gTiming, gOut[1]), gRow('Random', gRandom, gOut[2]), gRow('Velocity', gVel, gOut[3]));
  function syncGroovePop() {
    const pool = L.groovePoolOf(song.room), id = clip()?.groove;
    const p = id ? pool.grooves[id] : null;
    gTitle.textContent = id ? `Groove pool · ${L.GROOVES.find((x) => x.id === id).name}` : 'Groove pool (pick a groove for this clip)';
    gAmount.value = String(Math.round(pool.amount * 100));
    for (const [x, v] of [[gTiming, p?.timing], [gRandom, p?.random], [gVel, p?.velocity]]) { x.value = String(Math.round((v ?? 0) * 100)); x.disabled = !p; }
    [gAmount, gTiming, gRandom, gVel].forEach((x, i) => { gOut[i].textContent = `${x.value}%`; });
  }
  gAmount.onchange = () => change('Groove amount', (w, r) => L.setGroovePool(w, r, { amount: Number(gAmount.value) / 100 }));
  for (const [x, k] of [[gTiming, 'timing'], [gRandom, 'random'], [gVel, 'velocity']]) {
    x.onchange = () => { const id = clip()?.groove; if (id) change('Groove', (w, r) => L.setGroovePool(w, r, { groove: id, changes: { [k]: Number(x.value) / 100 } })); };
  }
  for (const x of [gAmount, gTiming, gRandom, gVel]) x.addEventListener('input', () => { gOut[[gAmount, gTiming, gRandom, gVel].indexOf(x)].textContent = `${x.value}%`; });
  function openGroovePop() {
    syncGroovePop();
    const r = gMore.getBoundingClientRect(), rr = root.getBoundingClientRect();
    gpop.style.left = `${Math.max(8, r.right - rr.left - 230)}px`;
    gpop.hidden = false;
  }
  function closeGroovePop() {
    if (gpop.hidden) return;
    gpop.hidden = true;
    st.focus = true;
  }
  gpop.addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Escape') { e.preventDefault(); closeGroovePop(); } });

  // Keys typed in the bar's fields (or the "⋯" menu's) stay there; Esc hands the keys back to the roll.
  for (const x of [bar, overflow.menu]) x.addEventListener('keydown', (e) => {
    if (!e.target.matches('select, input')) return;
    e.stopPropagation();
    if (e.key === 'Escape') { e.target.blur(); st.focus = true; }
  });
  root.addEventListener('pointerdown', () => { st.focus = true; });

  vel.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter') return;
    const v = Number(vel.value);
    if (Number.isFinite(v) && vel.value !== '' && st.sel.size) edit('Velocity', (n, s) => N.setVelocity(n, s, v));
    vel.blur();
    st.focus = true;
  });

  const fieldEnter = (f, label, set) => f.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter') return;
    const v = Number(f.value);
    if (Number.isFinite(v) && f.value !== '' && st.sel.size) edit(label, (n, s) => set(n, s, v));
    f.blur();
    st.focus = true;
  });
  fieldEnter(chanceIn, 'Chance', N.setChance);
  fieldEnter(rangeIn, 'Velocity range', N.setVelRange);
  const syncField = (f, r) => {
    if (document.activeElement === f) return;
    f.value = r && r.lo === r.hi ? String(r.lo) : '';
    f.placeholder = r ? `${r.lo}–${r.hi}` : '—';
    f.disabled = !st.sel.size;
  };

  function syncVelocity() {
    syncField(chanceIn, st.sel.size ? N.chanceOf(st.notes, st.sel) : null);
    syncField(rangeIn, st.sel.size ? N.velRangeOf(st.notes, st.sel) : null);
    if (document.activeElement === vel) return;
    const v = st.sel.size ? N.velocityOf(st.notes, st.sel) : null;
    vel.value = v && v.lo === v.hi ? String(v.lo) : '';
    vel.placeholder = v ? `${v.lo}–${v.hi}` : '—';
    vel.disabled = !st.sel.size;
  }

  function syncBar() {
    const c = clip();
    const sc = scale();
    name.textContent = st.multi ? `${st.multi.length} clips` : c?.name || '';
    name.title = st.multi ? multiClips().map((x) => x.c.name || 'Clip').join(', ') : '';
    stepsBtn.disabled = laneSel.disabled = !!st.multi;
    drawBtn.classList.toggle('on', st.draw);
    if (!GRIDS.includes(st.grid)) options(gridSel, [...GRIDS, st.grid].sort((a, b) => b - a).map((x) => [x, gridName(x)]));
    gridSel.value = String(st.grid);
    scaleBtn.classList.toggle('on', sc.on);
    rootSel.value = String(sc.root);
    modeSel.value = sc.mode;
    rootSel.disabled = modeSel.disabled = !sc.on;
    foldBtn.classList.toggle('on', st.fold === 'notes' || st.fold === 'pads');
    foldScaleBtn.classList.toggle('on', st.fold === 'scale');
    laneOptions();
    laneSel.value = st.lane || '';
    grooveSel.value = c?.groove || '';
    grooveSel.disabled = gMore.disabled = !!st.src || !!st.multi; // a Session slot has no groove (yet)
    commitBtn.disabled = !c?.groove || !!st.src || !!st.multi;
    if (!gpop.hidden) syncGroovePop();
    clearLane.disabled = !laneOn() || !lanePts().length;
  }

  function toggleDraw() { st.draw = !st.draw; syncBar(); draw(); }

  // ---- Quantise settings ----

  const qGridSel = el('select', 'roll-select');
  options(qGridSel, [[0, 'Roll grid'], ...[1, 0.5, 0.25, 0.125, 1 / 3, 1 / 6].map((x) => [x, gridName(x)])]);
  const amount = el('input', 'roll-amount');
  amount.type = 'range';
  amount.min = '0';
  amount.max = '100';
  amount.step = '5';
  const amountOut = el('output', 'roll-out');
  const check = (label) => { const l = el('label', 'roll-check'); const c = el('input'); c.type = 'checkbox'; l.append(c, label); return [l, c]; };
  const [startL, startC] = check('Start');
  const [endL, endC] = check('End');
  const apply = el('button', 'on', 'Quantise');
  const row = (label, ...xs) => { const r = el('div', 'roll-pop-row'); r.append(el('span', 'roll-label', label), ...xs); return r; };
  pop.append(el('div', 'roll-pop-title', 'Quantise'), row('Grid', qGridSel), row('Amount', amount, amountOut), row('Moves', startL, endL), apply);

  function readPop() {
    q = { grid: Number(qGridSel.value), amount: Number(amount.value), start: startC.checked, end: endC.checked };
    if (!q.start && !q.end) { q.start = true; startC.checked = true; }
    amountOut.textContent = `${q.amount}%`;
    try { localStorage.setItem(Q_KEY, JSON.stringify(q)); } catch { /* private mode */ }
  }
  for (const x of [qGridSel, amount, startC, endC]) x.addEventListener('input', readPop);
  function openPop() {
    qGridSel.value = String(q.grid);
    amount.value = String(q.amount);
    amountOut.textContent = `${q.amount}%`;
    startC.checked = q.start;
    endC.checked = q.end;
    const r = qMore.getBoundingClientRect(), rr = root.getBoundingClientRect();
    pop.style.left = `${Math.max(8, r.right - rr.left - 230)}px`;
    pop.hidden = false;
    qGridSel.focus();
  }
  function closePop() {
    if (pop.hidden) return;
    pop.hidden = true;
    st.focus = true;
    if (pop.contains(document.activeElement)) document.activeElement.blur();
  }
  apply.onclick = () => { readPop(); closePop(); quantise(); };
  pop.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Escape') { e.preventDefault(); closePop(); }
    if (e.key === 'Enter') { e.preventDefault(); readPop(); closePop(); quantise(); }
  });

  // ---- Commands ----

  const has = () => st.sel.size > 0;
  const cmds = new Commands();
  const add = (id, name, keys, run, when) => cmds.add({ id, name, keys, run, when });
  const arrow = (dir, octave) => {
    const sc = scale();
    if (!octave && sc.on) edit('Transpose', (n, s) => N.transposeInScale(n, s, dir, sc));
    else edit('Transpose', (n, s) => N.transpose(n, s, dir * (octave ? 12 : 1)));
  };
  add('up', 'Transpose up (a scale degree in scale mode)', ['ArrowUp'], () => arrow(1, false), has);
  add('down', 'Transpose down', ['ArrowDown'], () => arrow(-1, false), has);
  add('octave-up', 'Up an octave', ['Shift+ArrowUp'], () => arrow(1, true), has);
  add('octave-down', 'Down an octave', ['Shift+ArrowDown'], () => arrow(-1, true), has);
  add('right', 'Move later by the grid', ['ArrowRight'], () => edit('Move notes', (n, s) => N.shift(n, s, st.grid, 0)), has);
  add('left', 'Move earlier by the grid', ['ArrowLeft'], () => edit('Move notes', (n, s) => N.shift(n, s, -st.grid, 0)), has);
  add('longer', 'Longer by the grid', ['Shift+ArrowRight'], () => edit('Note length', (n, s) => N.stretchLength(n, s, st.grid, Math.min(st.grid, N.MIN_LEN * 4))), has);
  add('shorter', 'Shorter by the grid', ['Shift+ArrowLeft'], () => edit('Note length', (n, s) => N.stretchLength(n, s, -st.grid, Math.min(st.grid, N.MIN_LEN * 4))), has);
  add('vel-up', 'Velocity up', ['Alt+ArrowUp'], () => edit('Velocity', (n, s) => N.addVelocity(n, s, 8)), has);
  add('vel-down', 'Velocity down', ['Alt+ArrowDown'], () => edit('Velocity', (n, s) => N.addVelocity(n, s, -8)), has);
  add('vel-field', 'Type the selection\'s velocity', ['Alt+V'], () => { vel.focus(); vel.select(); }, has);
  add('quantize', 'Quantise the selection, or the whole clip', ['Ctrl+U'], quantise);
  add('quantize-settings', 'Quantise settings', ['Ctrl+Shift+U'], openPop);
  add('duplicate', 'Duplicate notes (and the controller lanes under them) after the selection', ['Ctrl+D'], () => {
    // The lanes under the notes' span go with them, by the same distance.
    const sel = [...st.sel].map((i) => st.notes[i]).filter(Boolean);
    if (sel.length && !st.multi) {
      const from = Math.min(...sel.map((n) => n.t));
      const span = Math.max(...sel.map((n) => n.t + n.d)) - from;
      const by = Math.max(st.grid, Math.ceil(span / st.grid - 1e-6) * st.grid);
      st.cc = L.mergeLanes(st.cc, L.lanesIn(st.cc, from, from + by, by));
    }
    edit('Duplicate notes', (n, s) => N.duplicate(n, s, st.grid));
  }, has);
  add('legato', 'Legato: each note lasts until the next', ['Ctrl+L'], () => edit('Legato', N.legato));
  add('reverse', 'Reverse notes in time', ['Alt+R'], () => edit('Reverse', N.reverse));
  add('invert', 'Invert notes (upside down)', ['Alt+I'], () => edit('Invert', N.invert));
  add('expr-mode', 'Expression mode: notes, then draw bend, slide, pressure', ['Alt+X'], () => {
    const keys = [null, ...Object.keys(L.NOTE_EXPR)];
    setExpr(keys[(keys.indexOf(st.expr) + 1) % keys.length]);
  });
  add('expr-clear', 'Clear the selection\'s expression (bend, slide and pressure)', [], () => edit('Clear expression', (n, s) => n.map((m, i) => {
    if (!s.has(i)) return m;
    const out = { ...m };
    for (const key of Object.keys(L.NOTE_EXPR)) delete out[key];
    return out;
  })), has);
  add('chance-field', 'Type the selection\'s chance', ['Alt+C'], () => { chanceIn.focus(); chanceIn.select(); }, has);
  add('gen-euclid', 'Generate a Euclidean rhythm (5 hits in 16 steps) on the lowest selected pitch, or the kick pad (C1)', [], () => {
    const sel = [...st.sel].map((i) => st.notes[i]).filter(Boolean);
    const pitch = sel.length ? Math.min(...sel.map((x) => x.p)) : kickPad(rack());
    generate('Euclidean rhythm', (n) => G.euclid(n, { ...span(), grid: Math.min(st.grid, 0.25), steps: 16, pulses: 5, pitch }));
  });
  add('gen-seed', 'Generate random notes in the scale (again for another set)', [], () => {
    seedCount += 1;
    const sc = genScale();
    const root = 60 + (sc ? sc.root : 0);
    generate('Seed', (n) => G.seed(n, { ...span(), grid: st.grid, count: Math.max(4, Math.round(span().len * 2)), lo: root, hi: root + 12, scale: sc, seed: ([...String(st.id)].reduce((h, ch) => Math.imul(h, 31) + ch.charCodeAt(0), 7) + seedCount) >>> 0 }));
  });
  add('gen-stacks', 'Generate chords on I–V–vi–IV in the scale', [], () => {
    const sc = genScale() || { root: 0, mode: 'major' };
    const each = Math.max(st.grid, span().len / 4);
    generate('Stacks', (n) => G.stacks(n, { from: span().from, degrees: [1, 5, 6, 4], each, voices: 3, base: 48 + sc.root, scale: sc }));
  });
  add('gen-rhythm', 'Generate a rhythm on the lowest selected pitch, or the kick pad (C1) (again for another)', [], () => {
    rhythmCount += 1;
    const sel = [...st.sel].map((i) => st.notes[i]).filter(Boolean);
    const pitch = sel.length ? Math.min(...sel.map((x) => x.p)) : kickPad(rack());
    generate('Rhythm', (n) => G.rhythm(n, { ...span(), grid: Math.min(st.grid, 0.25), steps: 16, density: 0.5, pattern: rhythmCount, pitch }));
  });
  add('gen-shape', 'Generate a line of notes along a shape, in the scale (again for the next shape)', [], () => {
    const names = Object.keys(G.SHAPES);
    const name = names[shapeCount++ % names.length];
    const sc = genScale();
    const root = 60 + (sc ? sc.root : 0);
    generate(`Shape (${name})`, (n) => G.shape(n, { ...span(), grid: Math.max(st.grid, 0.125), shape: name, lo: root - 5, hi: root + 12, scale: sc, seed: shapeCount }));
  });
  add('connect', 'Connect: fill the gaps between notes with steps toward the next', [], () => edit('Connect', (n, s) => G.connect(n, s, { rate: st.grid, scale: genScale() })));
  add('recombine-pitch', 'Recombine: rotate the pitches one note on', [], () => edit('Recombine', (n, s) => G.recombine(n, s, { what: 'pitch', mode: 'rotate', by: 1 })));
  add('recombine-shuffle', 'Recombine: shuffle the pitches (again for another order)', [], () => { shuffleCount += 1; edit('Recombine', (n, s) => G.recombine(n, s, { what: 'pitch', mode: 'shuffle', seed: shuffleCount })); });
  add('recombine-velocity', 'Recombine: mirror the velocities in time', [], () => edit('Recombine', (n, s) => G.recombine(n, s, { what: 'velocity', mode: 'mirror' })));
  add('span-legato', 'Span: each note to the next start', [], () => edit('Span', (n, s) => G.span(n, s, { mode: 'legato' })));
  add('span-tenuto', 'Span: each note three quarters of the way to the next', [], () => edit('Span', (n, s) => G.span(n, s, { mode: 'tenuto', amount: 0.75 })));
  add('span-staccato', 'Span: each note half as long', [], () => edit('Span', (n, s) => G.span(n, s, { mode: 'staccato', amount: 0.5 })));
  add('warp-slow', 'Time Warp: the notes bunch at the start and spread out (slowing down)', [], () => edit('Time Warp', (n, s) => G.timeWarp(n, s, { amount: 0.6 })));
  add('warp-fast', 'Time Warp: the notes spread at the start and bunch up (speeding up)', [], () => edit('Time Warp', (n, s) => G.timeWarp(n, s, { amount: -0.6 })));
  add('velshape-rise', 'Velocity Shaper: a crescendo across the notes', [], () => edit('Velocity Shaper', (n, s) => G.velocityShaper(n, s, { shape: 'rise', lo: 40, hi: 127 })));
  add('velshape-fall', 'Velocity Shaper: a diminuendo across the notes', [], () => edit('Velocity Shaper', (n, s) => G.velocityShaper(n, s, { shape: 'fall', lo: 40, hi: 127 })));
  add('velshape-arch', 'Velocity Shaper: a swell up and back across the notes', [], () => edit('Velocity Shaper', (n, s) => G.velocityShaper(n, s, { shape: 'arch', lo: 50, hi: 127 })));
  add('chop-2', 'Chop each note in two', [], () => edit('Chop', (n, s) => G.chop(n, s, { parts: 2 })));
  add('chop-4', 'Chop each note in four', [], () => edit('Chop', (n, s) => G.chop(n, s, { parts: 4 })));
  add('chop-gate', 'Chop each note in four, keeping every other piece', [], () => edit('Chop', (n, s) => G.chop(n, s, { parts: 4, pattern: 'x-' })));
  add('glissando', 'Glissando: each note bends into the next one\'s pitch (its own pitch bend)', [], () => edit('Glissando', (n, s) => G.glissando(n, s, { start: 0.5 })));
  // LFO and Ornament (M22): one cycle a bar, and decorations a grid step (at most 1/16) long.
  add('lfo-velocity', 'LFO: the velocities rise and fall in a wave, one cycle a bar', [], () => edit('LFO', (n, s) => G.lfo(n, s, { target: 'velocity', rate: 0.25, lo: 40, hi: 127 })));
  add('lfo-pitch', 'LFO: the pitches rise and fall an octave in a wave, in the scale', [], () => edit('LFO', (n, s) => G.lfo(n, s, { target: 'pitch', rate: 0.25, depth: 12, scale: genScale() })));
  add('lfo-length', 'LFO: the lengths grow and shrink in a wave', [], () => edit('LFO', (n, s) => G.lfo(n, s, { target: 'length', wave: 'triangle', rate: 0.25, lo: 0.25, hi: 1 })));
  add('lfo-chance', 'LFO: each note\'s chance rises and falls in a wave', [], () => edit('LFO', (n, s) => G.lfo(n, s, { target: 'chance', rate: 0.25, lo: 0.3, hi: 1 })));
  const orn = () => Math.min(st.grid, 1 / 16) / 2;
  add('ornament-grace', 'Ornament: a grace note a semitone below each note', [], () => edit('Ornament', (n, s) => G.ornament(n, s, { type: 'grace', gap: orn() })));
  add('ornament-mordent', 'Ornament: a mordent (the note, a step up, the note) at each start', [], () => edit('Ornament', (n, s) => G.ornament(n, s, { type: 'mordent', gap: orn(), interval: 2 })));
  add('ornament-turn', 'Ornament: a turn (above, the note, below) at each start', [], () => edit('Ornament', (n, s) => G.ornament(n, s, { type: 'turn', gap: orn(), interval: 2 })));
  add('ornament-trill', 'Ornament: a trill with the step above for each note\'s length', [], () => edit('Ornament', (n, s) => G.ornament(n, s, { type: 'trill', gap: orn(), interval: 2 })));
  add('strum', 'Strum chords upward', [], () => edit('Strum', (n, s) => G.strum(n, s, Math.min(st.grid, 1 / 32))));
  add('strum-down', 'Strum chords downward', [], () => edit('Strum', (n, s) => G.strum(n, s, -Math.min(st.grid, 1 / 32))));
  add('flam', 'Flam: a softer grace note before each note', [], () => edit('Flam', (n, s) => G.flam(n, s, { gap: 1 / 32 })));
  add('arp-up', 'Arpeggiate chords upward on the grid', [], () => edit('Arpeggiate', (n, s) => G.arpeggiate(n, s, { grid: st.grid, style: 'up' })));
  add('arp-updown', 'Arpeggiate chords up and down on the grid', [], () => edit('Arpeggiate', (n, s) => G.arpeggiate(n, s, { grid: st.grid, style: 'updown' })));
  add('split', 'Split notes at the grid', ['Ctrl+E'], () => edit('Split notes', (n, s) => N.split(n, s, st.grid)), has);
  add('join', 'Join notes of the same pitch', ['Ctrl+J'], () => edit('Join notes', N.join), has);
  add('select-all', 'Select all notes', ['Ctrl+A'], () => { st.sel = new Set(st.notes.map((_, i) => i)); draw(); });
  add('delete', 'Delete the selected notes', ['Delete', 'Backspace'], () => edit('Delete notes', (n, s) => ({ notes: n.filter((_, i) => !s.has(i)), ids: new Set() })), has);
  add('draw-mode', 'Draw mode on or off', ['B'], toggleDraw);
  add('fold', 'Fold: only rows with notes', ['Alt+F'], () => setFold('notes'));
  add('fold-scale', 'Fold to scale', ['Alt+Shift+F'], () => setFold('scale'));
  add('scale', 'Scale mode on or off', ['Alt+K'], () => setScale({ on: !scale().on }));
  add('grid-narrow', 'Narrower grid', ['Ctrl+1', 'Alt+1'], () => { st.grid = Math.max(1 / 16, st.grid / 2); syncBar(); draw(); });
  add('grid-wide', 'Wider grid', ['Ctrl+2', 'Alt+2'], () => { st.grid = Math.min(4, st.grid * 2); syncBar(); draw(); });
  add('close', 'Close the piano roll', ['Escape'], () => onClose());
  add('step-view', 'Step sequencer view on or off', ['Alt+S'], () => toggleSteps());
  add('notes-to-steps', 'Convert the clip\'s notes to steps (notes off the grid stay notes)', [], () => { if (!st.steps) toggleSteps(); if (!clip()?.seq) steps.convert(null); });
  add('steps-to-notes', 'Drop the step pattern and keep its notes', [], () => steps.toNotes(), () => !!clip()?.seq);

  function run(id) { if (st.id) cmds.run(id); }

  // Keys while the roll has focus; true if used.
  function key(e) {
    if (!st.id || !st.focus || !pop.hidden) return false;
    // The roll's own keys stay in the roll even when they do nothing (no selection), so an arrow
    // or Delete never reaches the clip behind it on the time scale.
    const c = cmds.byKey.get(keyName(e));
    if (!c) return false;
    // As steps, only the view's own keys (no notes are selected to move).
    if (st.steps && !['close', 'step-view'].includes(c.id)) return true;
    if (cmds.available(c)) c.run();
    return true;
  }

  return {
    open,
    refresh,
    draw,
    tick,
    key,
    run,
    commands: cmds.list,
    registry: cmds, // its keys, which the shortcut editor changes
    resize: () => { size(); clampScroll(); draw(); },
    get id() { return st.id; },
    // The clips open together (multi-clip editing), or null for one.
    get clips() { return st.multi ? [...st.multi] : null; },
    get selection() { return [...st.sel]; },
    notes: () => st.notes.map(({ _c, ...n }) => (_c ? { ...n, clip: _c } : n)), // what it shows (for the browser test); on several clips, each note's clip
    lanes: () => JSON.parse(JSON.stringify(st.cc)),
    pickLane,
    // The controller lane's box, in page coordinates (for the browser test), or null.
    laneBox() {
      if (!laneOn()) return null;
      const k = geo(), r = canvas.getBoundingClientRect();
      return { left: r.left + k.x(k.from), right: r.left + k.x(k.from + k.beats), top: r.top + laneTop(k), bottom: r.top + laneBottom(k), ppb: k.ppb };
    },
    // Where note `i` is drawn, in page coordinates (for the browser test), or null if out of view.
    noteAt(i) {
      const n = st.notes[i], k = geo(), r = canvas.getBoundingClientRect();
      const y = n && k.y(n.p);
      return y == null || y < RULER || y + ROW > k.bottom ? null : { x: r.left + (k.x(n.t) + k.x(n.t + n.d)) / 2, y: r.top + y + ROW / 2, ppb: k.ppb };
    },
    steps: () => (st.steps ? steps.pattern() : null), // the step pattern shown (for the browser test)
    // The fold ('pads' on a Drum Rack's clip) and the rows in view, top down, with their names
    // and page y (for the browser test).
    get fold() { return st.fold; },
    rowsShown() {
      const k = geo(), r = canvas.getBoundingClientRect(), out = [];
      for (let i = st.scroll; i < k.rows.length; i++) {
        const y = RULER + (i - st.scroll) * ROW;
        if (y + ROW > k.bottom) break;
        out.push({ p: k.rows[i], name: rowName(k.rows[i]), y: r.top + y + ROW / 2, x: r.left + KEYS_W });
      }
      return out;
    },
    close() { st.id = null; st.src = null; st.multi = null; st.focus = false; closePop(); },
    blur() { st.focus = false; },
  };
}
