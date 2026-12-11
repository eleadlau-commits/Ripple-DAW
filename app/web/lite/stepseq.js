// The step sequencer view of a MIDI clip (Live 13's Step Sequencer), in the piano roll's place
// (Steps in the roll's bar, or Alt+S). The pattern and its arithmetic are core/steps.js; every
// edit writes ordinary notes into the clip (applySeq), so the engine, export and the Session play
// it as any clip, and it is one undo step.
//
// Mouse: click a step to turn it on or off, drag across to paint; click a lane's name to show
// its steps in the parameter lane underneath, and drag the bars there to set Velocity, Chance,
// Length, Repeat (ratchets), Offset, Velocity range or (melodic) Pitch. Each lane has its own
// length, rate, direction and swing (lanes of different lengths drift: polymeter), and turns
// round with ◂ ▸. Drum mode has a lane per drum (pitch); melodic mode one lane with a pitch per
// step, held to the clip's scale when it is on. A clip of notes converts to steps (notes off the
// grid stay notes); To notes drops the pattern and keeps every note.

import * as L from '../../../core/lite.js';
import { snapToScale } from './notes.js';

const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const noteName = (p) => `${NAMES[p % 12]}${Math.floor(p / 12) - 1}`;
// General MIDI drum names (what a Drum Rack's first pads play).
const GM = { 35: 'Kick 2', 36: 'Kick', 37: 'Side Stick', 38: 'Snare', 39: 'Clap', 40: 'Snare 2', 41: 'Low Tom', 42: 'Closed Hat', 43: 'Tom', 44: 'Pedal Hat', 45: 'Tom 2', 46: 'Open Hat', 47: 'Mid Tom', 48: 'High Tom', 49: 'Crash', 50: 'High Tom 2', 51: 'Ride' };
const RATE_NAMES = new Map([[0.125, '1/32'], [1 / 6, '1/16T'], [0.25, '1/16'], [1 / 3, '1/8T'], [0.5, '1/8'], [1, '1/4']]);
const DIR_NAMES = { fwd: '→', rev: '←', pingpong: '↔' };
const STEP_COUNTS = [8, 16, 24, 32, 48, 64, 128];
const PITCHES = Array.from({ length: 128 }, (_, p) => [p, noteName(p)]);

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}
function select(cls, list, title) {
  const s = el('select', cls);
  for (const [v, label] of list) { const o = el('option', null, label); o.value = String(v); s.append(o); }
  if (title) s.title = title;
  s.addEventListener('keydown', (e) => e.stopPropagation());
  return s;
}

// A drum lane's name: the track's pad, else the General MIDI drum, else the note.
export function drumName(track, p) {
  const pad = track?.drums?.pads?.[p - 36]?.name;
  if (pad) return pad;
  const rack = (track?.devices || []).find((d) => d.kind === 'drumRack');
  const chain = rack?.chains?.find((c) => c.note === p);
  if (chain?.name) return chain.name;
  return GM[p] || noteName(p);
}

// Whether a track plays drums (a new pattern there starts in drum mode).
export const isDrumTrack = (track) => track?.instrumentKind === 'drums' || !!(track?.devices || []).some((d) => d.kind === 'drumRack');

// host: { clip() → the clip ({ lane, notes, seq?, scale? }) or null, span() → { from, len },
// commit(label, seq | null, notes), beat() → the playhead in the clip's beats or null, track() }.
export function createStepView({ root, host }) {
  const st = { draft: null, focus: 0, param: 'v', drag: null, now: [] };
  const bar = el('div', 'seq-bar');
  const grid = el('div', 'seq-grid');
  const params = el('div', 'seq-params');
  const empty = el('div', 'seq-empty');
  root.replaceChildren(bar, empty, grid, params);

  const modeSel = select('roll-select seq-mode', [['drum', 'Drum'], ['melodic', 'Melodic']], 'Drum: a lane per drum. Melodic: one lane with a pitch on each step');
  const stepsSel = select('roll-select seq-steps', STEP_COUNTS.map((n) => [n, `${n} steps`]), 'Every lane\'s length (each lane can have its own, in its row)');
  const rateSel = select('roll-select seq-rate', [...RATE_NAMES].map(([v, n]) => [v, n]), 'Every lane\'s rate: how long a step is');
  const paramSel = select('roll-select seq-param', [], 'What the bars under the grid set, for the lane picked');
  const btn = (text, title, onclick, cls = '') => { const b = el('button', `roll-btn ${cls}`, text); b.title = title; b.onclick = (e) => { e.stopPropagation(); onclick(); b.blur(); }; return b; };
  const addBtn = btn('+ Lane', 'Add a drum lane (the next note up)', () => edit('Add step lane', (s) => L.addSeqLane(s)), 'seq-add');
  const toNotes = btn('To notes', 'Keep the notes and drop the step pattern (the clip edits as notes from here)', () => { const c = host.clip(); if (c?.seq) host.commit('Steps to notes', null, c.notes); });
  bar.append(el('b', 'seq-title', 'Steps'), modeSel, stepsSel, rateSel, el('span', 'seq-sep'), el('span', 'roll-label', 'Edit'), paramSel, addBtn, el('span', 'spacer'), toNotes);

  // The pattern shown: the one being dragged, the clip's (less steps deleted as notes), or for a
  // clip with no notes a new one (saved with the first step).
  function pattern() {
    if (st.draft) return st.draft;
    const c = host.clip();
    if (!c) return null;
    if (c.seq) return L.reconcileSeq(c.seq, c.notes, host.span());
    if (c.notes.length) return null;
    const sc = L.scaleOf(c.scale);
    return isDrumTrack(host.track()) ? L.newSeq('drum') : L.newSeq('melodic', { p: 60 + (sc.on ? sc.root : 0) });
  }
  // The pattern the clip has (what applySeq takes out).
  const saved = () => { const c = host.clip(); return c?.seq ? L.reconcileSeq(c.seq, c.notes, host.span()) : null; };

  function save(label, seq) {
    const c = host.clip();
    if (!c) return;
    host.commit(label, seq, L.applySeq(c.notes, saved(), seq, host.span()));
  }
  function edit(label, f) {
    const s = pattern();
    if (!s) return;
    const next = f(s);
    if (next && next !== s) save(label, next);
    else render();
  }

  modeSel.onchange = () => { edit('Step mode', (s) => L.setSeqMode(s, modeSel.value)); st.focus = 0; modeSel.blur(); };
  stepsSel.onchange = () => { edit('Step count', (s) => L.setAllLanes(s, { steps: Number(stepsSel.value) })); stepsSel.blur(); };
  rateSel.onchange = () => { edit('Step rate', (s) => L.setAllLanes(s, { rate: Number(rateSel.value) })); rateSel.blur(); };
  paramSel.onchange = () => { st.param = paramSel.value; paramSel.blur(); render(); };

  function convert(mode) {
    const c = host.clip();
    if (!c) return;
    const seq = L.seqFromNotes(c.notes, host.span(), { rate: 0.25, mode });
    host.commit('Notes to steps', seq, L.applySeq(c.notes, seq, seq, host.span()));
  }

  // A new step's settings: melodic steps take the last pitch set, on the scale.
  let lastPitch = null;
  function newHit(s, lane) {
    if (s.mode !== 'melodic') return { v: 100 };
    const sc = L.scaleOf(host.clip()?.scale);
    const p = lastPitch ?? lane.p;
    return { v: 100, p: sc.on ? snapToScale(p, sc) : p };
  }

  // ---- Drawing ----

  function laneHead(s, lane, li) {
    const head = el('div', `seq-head${li === st.focus ? ' focus' : ''}`);
    const name = el('button', 'seq-name', s.mode === 'drum' ? drumName(host.track(), lane.p) : 'Melodic');
    name.title = 'Show this lane\'s steps in the parameter lane';
    name.onclick = () => { st.focus = li; render(); };
    const pitch = select('roll-select seq-pitch', PITCHES, s.mode === 'drum' ? 'The note this lane plays' : 'The lane\'s home pitch (pitch steps are around it)');
    pitch.value = String(lane.p);
    pitch.onchange = () => { const p = Number(pitch.value); edit('Step lane note', (x) => (x.mode === 'drum' && x.lanes.some((l, i) => i !== li && l.p === p) ? x : L.setSeqLane(x, li, { p }))); };
    const len = el('input', 'seq-len');
    len.type = 'number'; len.min = '1'; len.max = String(L.MAX_STEPS); len.value = String(lane.steps);
    len.title = 'This lane\'s length in steps: lanes of different lengths drift against each other';
    len.addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Enter') len.blur(); });
    len.onchange = () => edit('Lane length', (x) => L.setSeqLane(x, li, { steps: Number(len.value) }));
    const rate = select('roll-select seq-lrate', [...RATE_NAMES], 'This lane\'s rate');
    rate.value = String(lane.rate);
    rate.onchange = () => edit('Lane rate', (x) => L.setSeqLane(x, li, { rate: Number(rate.value) }));
    const dir = select('roll-select seq-dir', L.STEP_DIRS.map((d) => [d, DIR_NAMES[d]]), 'Direction: forward, backward, or back and forth');
    dir.value = lane.dir;
    dir.onchange = () => edit('Lane direction', (x) => L.setSeqLane(x, li, { dir: dir.value }));
    const swing = el('input', 'seq-swing');
    swing.type = 'number'; swing.min = '0'; swing.max = '100'; swing.step = '5'; swing.value = String(Math.round(lane.swing * 100));
    swing.title = 'Swing: every second step later, up to half a step (%)';
    swing.addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Enter') swing.blur(); });
    swing.onchange = () => edit('Lane swing', (x) => L.setSeqLane(x, li, { swing: Number(swing.value) / 100 }));
    const rotL = btn('◂', 'Turn the lane\'s steps one earlier', () => edit('Rotate lane', (x) => L.rotateLane(x, li, -1)), 'seq-rot');
    const rotR = btn('▸', 'Turn the lane\'s steps one later', () => edit('Rotate lane', (x) => L.rotateLane(x, li, 1)), 'seq-rot');
    const clear = btn('×', s.mode === 'drum' && s.lanes.length > 1 ? 'Remove this lane (empty: its steps go first)' : 'Clear this lane\'s steps', () => edit(lane.hits.length || s.lanes.length <= 1 ? 'Clear lane' : 'Remove lane', (x) => (lane.hits.length || x.lanes.length <= 1 ? L.clearLane(x, li) : L.removeSeqLane(x, li))), 'seq-del');
    head.append(name, pitch, len, rate, dir, swing, rotL, rotR, clear);
    return head;
  }

  function render() {
    const c = host.clip();
    const s = pattern();
    empty.hidden = !!s || !c;
    grid.hidden = params.hidden = !s;
    for (const x of [modeSel, stepsSel, rateSel, paramSel, addBtn]) x.disabled = !s;
    toNotes.disabled = !c?.seq;
    if (!s) {
      empty.replaceChildren(el('span', null, 'This clip is notes.'), btn('Convert to steps', 'Notes on the 1/16 grid become steps; the rest stay notes, so nothing changes', () => convert(null), 'on seq-convert'),
        btn('As drum lanes', 'Convert with a lane per pitch', () => convert('drum')), btn('As melodic', 'Convert to one lane with a pitch per step', () => convert('melodic')));
      return;
    }
    st.focus = Math.min(st.focus, s.lanes.length - 1);
    modeSel.value = s.mode;
    root.classList.toggle('melodic', s.mode === 'melodic');
    const lens = new Set(s.lanes.map((l) => l.steps)), rates = new Set(s.lanes.map((l) => l.rate));
    stepsSel.value = lens.size === 1 && STEP_COUNTS.includes(s.lanes[0].steps) ? String(s.lanes[0].steps) : '';
    rateSel.value = rates.size === 1 ? String(s.lanes[0].rate) : '';
    const keys = Object.keys(L.STEP_PARAMS).filter((k) => k !== 'p' || s.mode === 'melodic');
    if (!keys.includes(st.param)) st.param = s.mode === 'melodic' ? 'p' : 'v';
    if (paramSel.dataset.mode !== s.mode) {
      if (paramSel.dataset.mode) st.param = s.mode === 'melodic' ? 'p' : 'v'; // a new mode: its main parameter
      paramSel.dataset.mode = s.mode;
      paramSel.replaceChildren(...keys.map((k) => { const o = el('option', null, L.STEP_PARAMS[k].name); o.value = k; return o; }));
    }
    paramSel.value = st.param;
    addBtn.hidden = s.mode !== 'drum';
    addBtn.disabled = s.lanes.length >= L.MAX_LANES;

    const cols = Math.max(...s.lanes.map((l) => l.steps));
    root.style.setProperty('--seq-cols', String(cols));
    // Drum lanes top to bottom from the highest note, as the piano roll.
    const order = s.lanes.map((_, i) => i).sort((a, b) => s.lanes[b].p - s.lanes[a].p);
    grid.replaceChildren(...order.map((li) => {
      const lane = s.lanes[li];
      const row = el('div', `seq-row${li === st.focus ? ' focus' : ''}`);
      row.dataset.lane = li;
      const by = new Map(lane.hits.map((h) => [h.s, h]));
      const cells = el('div', 'seq-cells');
      for (let k = 0; k < cols; k++) {
        const h = by.get(k);
        const cell = el('div', `seq-step${h ? ' on' : ''}${k >= lane.steps ? ' out' : ''}${k % 4 === 0 ? ' beat' : ''}`);
        cell.dataset.lane = li;
        cell.dataset.step = k;
        if (h) {
          cell.style.setProperty('--vel', String(h.v / 127));
          if (s.mode === 'melodic') cell.textContent = noteName(h.p ?? lane.p);
          else if (h.r > 1) cell.textContent = '⋮'.repeat(Math.min(3, h.r - 1));
          if (h.c != null && h.c < 1) cell.classList.add('maybe');
        }
        cells.append(cell);
      }
      row.append(laneHead(s, lane, li), cells);
      return row;
    }));
    renderParams(s);
    st.now = [];
  }

  function renderParams(s) {
    const lane = s.lanes[st.focus];
    const cols = Math.max(...s.lanes.map((l) => l.steps));
    const head = el('div', 'seq-head seq-phead', `${L.STEP_PARAMS[st.param].name} · ${s.mode === 'drum' ? drumName(host.track(), lane.p) : 'melodic'}`);
    const bars = el('div', 'seq-cells seq-bars');
    bars.dataset.lane = st.focus;
    const by = new Map(lane.hits.map((h) => [h.s, h]));
    for (let k = 0; k < cols; k++) {
      const h = by.get(k);
      const b = el('div', `seq-pbar${h ? ' on' : ''}${k >= lane.steps ? ' out' : ''}`);
      b.dataset.step = k;
      if (h) {
        const v = L.hitParam(lane, h, st.param);
        const share = L.paramShare(st.param, v);
        const fill = el('div', 'seq-fill');
        // Offset, velocity range and pitch grow from the middle.
        if (L.STEP_PARAMS[st.param].min < 0) { fill.style.bottom = `${Math.min(share, 0.5) * 100}%`; fill.style.height = `${Math.abs(share - 0.5) * 100}%`; } else fill.style.height = `${share * 100}%`;
        b.append(fill);
        b.title = L.STEP_PARAMS[st.param].text(v);
        if (st.param === 'p') b.dataset.text = noteName(h.p ?? lane.p);
      }
      bars.append(b);
    }
    params.replaceChildren(head, bars);
  }

  // ---- Mouse ----

  function cellAt(x, y) {
    const t = document.elementFromPoint(x, y);
    return t?.closest?.('.seq-step') || null;
  }

  grid.addEventListener('pointerdown', (e) => {
    const cell = e.target.closest('.seq-step');
    if (!cell || e.button !== 0) return;
    const s = pattern();
    const li = Number(cell.dataset.lane), k = Number(cell.dataset.step);
    if (!s || k >= s.lanes[li].steps) return;
    e.preventDefault();
    const on = !s.lanes[li].hits.some((h) => h.s === k);
    st.focus = li;
    st.drag = { kind: 'paint', on, base: s };
    st.draft = L.setStep(s, li, k, on, newHit(s, s.lanes[li]));
    grid.setPointerCapture(e.pointerId);
    render();
  });
  grid.addEventListener('pointermove', (e) => {
    if (st.drag?.kind !== 'paint') return;
    const cell = cellAt(e.clientX, e.clientY);
    if (!cell) return;
    const li = Number(cell.dataset.lane), k = Number(cell.dataset.step);
    const lane = st.draft.lanes[li];
    if (!lane || k >= lane.steps) return;
    const next = L.setStep(st.draft, li, k, st.drag.on, newHit(st.draft, lane));
    if (next !== st.draft) { st.draft = next; render(); }
  });

  function paramAt(e) {
    const bars = params.querySelector('.seq-bars');
    const r = bars.getBoundingClientRect();
    const cols = bars.children.length;
    const k = Math.floor(((e.clientX - r.left) / r.width) * cols);
    return { k, share: 1 - (e.clientY - r.top) / r.height };
  }
  function setParam(e) {
    const { k, share } = paramAt(e);
    const lane = st.draft.lanes[st.focus];
    if (!lane || k < 0 || k >= lane.steps || !lane.hits.some((h) => h.s === k)) return;
    let v = L.paramValue(st.param, share);
    let changes = { [st.param]: v };
    if (st.param === 'p') {
      const sc = L.scaleOf(host.clip()?.scale);
      const p = Math.max(0, Math.min(127, lane.p + v));
      lastPitch = sc.on ? snapToScale(p, sc) : p;
      changes = { p: lastPitch };
    }
    st.draft = L.setHit(st.draft, st.focus, k, changes);
    render();
  }
  params.addEventListener('pointerdown', (e) => {
    if (!e.target.closest('.seq-bars') || e.button !== 0) return;
    const s = pattern();
    if (!s) return;
    e.preventDefault();
    st.drag = { kind: 'param', base: s };
    st.draft = s;
    params.setPointerCapture(e.pointerId);
    setParam(e);
  });
  params.addEventListener('pointermove', (e) => { if (st.drag?.kind === 'param') setParam(e); });

  function up() {
    if (!st.drag) return;
    const d = st.drag, s = st.draft;
    st.drag = null;
    st.draft = null;
    if (s && JSON.stringify(s) !== JSON.stringify(d.base)) save(d.kind === 'paint' ? 'Steps' : `Step ${L.STEP_PARAMS[st.param].name.toLowerCase()}`, s);
    else render();
  }
  for (const x of [grid, params]) { x.addEventListener('pointerup', up); x.addEventListener('pointercancel', up); }

  // ---- The playhead: the step each lane plays now ----

  function tick() {
    const s = pattern();
    for (const c of st.now) c.classList.remove('now');
    st.now = [];
    const b = host.beat();
    if (!s || b == null) return;
    const { from, len } = host.span();
    if (b < from || b >= from + len) return;
    s.lanes.forEach((lane, li) => {
      const j = Math.floor((b - from) / lane.rate + 1e-6);
      const k = L.stepIndex(j, lane.steps, lane.dir);
      const cell = grid.querySelector(`.seq-step[data-lane="${li}"][data-step="${k}"]`);
      if (cell) { cell.classList.add('now'); st.now.push(cell); }
    });
  }

  return {
    render,
    tick,
    convert,
    toNotes: () => toNotes.click(),
    // For the browser test: the pattern shown.
    pattern: () => JSON.parse(JSON.stringify(pattern())),
  };
}
