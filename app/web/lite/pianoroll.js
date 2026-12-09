// The piano roll: edits one MIDI clip's notes in the bottom panel (double-click a MIDI clip; Esc
// goes back to the devices). Click empty space to draw a note and drag to set its length; drag a
// note to move it, its right edge to resize it; double-click or Delete removes. Arrow keys move
// the selection (a semitone or a grid step; Shift: an octave or a beat), Ctrl+A selects all,
// Ctrl+D duplicates, Alt+drag up or down sets velocity. Every edit is one undo step.

import * as L from '../../../core/lite.js';

const KEYS_W = 52;
const RULER = 18;
const ROW = 11;
const EDGE = 6;
const BLACK = new Set([1, 3, 6, 8, 10]);
const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];

export const noteName = (p) => `${NAMES[p % 12]}${Math.floor(p / 12) - 1}`;

// Pure helpers, tested on their own.
export const snapBeat = (t, grid) => Math.round(t / grid) * grid;

// Notes moved by dt beats and dp semitones, kept on the keyboard and after zero.
export function shift(notes, ids, dt, dp) {
  return notes.map((n, i) => (ids.has(i) ? { ...n, t: Math.max(0, n.t + dt), p: Math.max(0, Math.min(127, n.p + dp)) } : n));
}

export function createPianoRoll({ root, song, change, ui, onClose }) {
  const canvas = document.createElement('canvas');
  canvas.className = 'roll-canvas';
  root.replaceChildren(canvas);
  const g = canvas.getContext('2d');
  const st = { id: null, notes: [], sel: new Set(), grid: 0.25, top: 84, drag: null, focus: false, lastLen: 0.25 };

  const clip = () => L.midiClipsOf(song.world, song.roomId).find((c) => c.id === st.id);
  const beat = () => 60 / song.tempo().bpm;

  function size() {
    const r = root.getBoundingClientRect();
    const d = devicePixelRatio;
    canvas.width = Math.max(1, r.width * d);
    canvas.height = Math.max(1, r.height * d);
    canvas.style.width = `${r.width}px`;
    canvas.style.height = `${r.height}px`;
    return r;
  }

  // Geometry: the clip's span in beats, from its offset, fills the width.
  function geo() {
    const c = clip();
    const W = canvas.width / devicePixelRatio, H = canvas.height / devicePixelRatio;
    const beats = c ? c.len / beat() : 4;
    const from = c ? c.offset : 0;
    const ppb = (W - KEYS_W - 8) / Math.max(1, beats);
    return {
      W, H, from, beats, ppb,
      x: (t) => KEYS_W + (t - from) * ppb,
      t: (x) => from + (x - KEYS_W) / ppb,
      y: (p) => RULER + (st.top - p) * ROW,
      p: (y) => Math.floor(st.top - (y - RULER) / ROW) + 1,
    };
  }

  function open(id) {
    st.id = id;
    st.sel.clear();
    const c = clip();
    if (!c) return;
    st.notes = c.notes.map((n) => ({ ...n }));
    // Show the notes, or middle C, a little below the top.
    const hi = st.notes.length ? Math.max(...st.notes.map((n) => n.p)) : 72;
    st.top = Math.min(127, hi + 4);
    st.focus = true;
    size();
    draw();
  }

  function refresh() {
    const c = clip();
    if (!st.id) return;
    if (!c) { onClose(); return; }
    if (!st.drag) {
      // The song keeps notes sorted: find the selected ones again by what they are.
      const picked = [...st.sel].map((i) => st.notes[i]).filter(Boolean);
      st.notes = c.notes.map((n) => ({ ...n }));
      const same = (a, b) => a.p === b.p && Math.abs(a.t - b.t) < 1e-9;
      st.sel = new Set(st.notes.map((n, i) => (picked.some((q) => same(n, q)) ? i : -1)).filter((i) => i >= 0));
    }
    draw();
  }

  function commit(label) {
    const notes = st.notes.map((n) => ({ ...n }));
    change(label, (w) => L.updateMidi(w, st.id, { notes }));
  }

  function hit(x, y) {
    const k = geo();
    for (let i = st.notes.length - 1; i >= 0; i--) {
      const n = st.notes[i];
      const x0 = k.x(n.t), x1 = k.x(n.t + n.d), y0 = k.y(n.p);
      if (x >= x0 && x <= x1 && y >= y0 && y < y0 + ROW) return { i, edge: x1 - x <= EDGE && x1 - x0 > EDGE * 1.5 };
    }
    return null;
  }

  function draw() {
    const c = clip();
    const k = geo();
    const d = devicePixelRatio;
    g.setTransform(d, 0, 0, d, 0, 0);
    g.clearRect(0, 0, k.W, k.H);
    g.fillStyle = '#0d0f14';
    g.fillRect(0, 0, k.W, k.H);
    const color = ui.tracks[c?.lane]?.color || '#46d1e0';
    // Rows
    for (let p = st.top; k.y(p) < k.H; p--) {
      if (p < 0) break;
      const y = k.y(p);
      g.fillStyle = BLACK.has(p % 12) ? '#0b0c10' : '#12141a';
      g.fillRect(KEYS_W, y, k.W - KEYS_W, ROW);
      if (p % 12 === 0) { g.fillStyle = '#22262f'; g.fillRect(KEYS_W, y + ROW - 1, k.W - KEYS_W, 1); }
      // Keyboard
      g.fillStyle = BLACK.has(p % 12) ? '#1d212b' : '#d8dbe3';
      g.fillRect(0, y, KEYS_W - 2, ROW - 1);
      if (p % 12 === 0) { g.fillStyle = '#5b6070'; g.font = '9px system-ui'; g.textBaseline = 'middle'; g.fillText(noteName(p), 4, y + ROW / 2); }
    }
    // Grid
    const tempo = song.tempo();
    for (let t = Math.ceil(k.from / st.grid) * st.grid; t <= k.from + k.beats + 1e-9; t += st.grid) {
      const x = Math.round(k.x(t));
      const onBar = Math.abs(t / tempo.beats - Math.round(t / tempo.beats)) < 1e-6;
      const onBeat = Math.abs(t - Math.round(t)) < 1e-6;
      g.fillStyle = onBar ? 'rgba(255,255,255,0.16)' : onBeat ? 'rgba(255,255,255,0.08)' : 'rgba(255,255,255,0.03)';
      g.fillRect(x, RULER, 1, k.H - RULER);
      if (onBar) { g.fillStyle = '#8a90a0'; g.font = '600 10px system-ui'; g.textBaseline = 'middle'; g.fillText(String(Math.round(t / tempo.beats) + 1), x + 3, RULER / 2); }
    }
    g.fillStyle = '#0b0c10';
    g.fillRect(KEYS_W, 0, k.W - KEYS_W, RULER);
    for (let t = Math.ceil(k.from); t <= k.from + k.beats; t += 1) {
      const x = Math.round(k.x(t));
      g.fillStyle = t % tempo.beats === 0 ? '#8a90a0' : '#3a4050';
      g.fillRect(x, RULER - (t % tempo.beats === 0 ? 8 : 4), 1, 8);
      if (t % tempo.beats === 0) { g.font = '600 10px system-ui'; g.textBaseline = 'middle'; g.fillText(String(t / tempo.beats + 1), x + 3, RULER / 2 - 1); }
    }
    // Notes
    st.notes.forEach((n, i) => {
      const x0 = k.x(n.t), x1 = Math.max(x0 + 3, k.x(n.t + n.d)), y = k.y(n.p);
      if (y + ROW < RULER || y > k.H) return;
      g.globalAlpha = 0.45 + 0.55 * (n.v / 127);
      g.fillStyle = color;
      g.fillRect(x0 + 0.5, y + 0.5, x1 - x0 - 1, ROW - 1);
      g.globalAlpha = 1;
      if (st.sel.has(i)) { g.strokeStyle = '#ffffff'; g.lineWidth = 1.5; g.strokeRect(x0 + 0.75, y + 0.75, x1 - x0 - 1.5, ROW - 1.5); }
    });
    // The playhead, when it is inside the clip.
    if (c) {
      const pos = (ui.playhead ?? 0);
      const t = c.offset + (pos - c.at) / beat();
      if (t >= k.from && t <= k.from + k.beats) { g.fillStyle = '#46d1e0'; g.fillRect(Math.round(k.x(t)), 0, 1.5, k.H); }
    }
    g.fillStyle = '#8a90a0';
    g.font = '600 11px system-ui';
    g.textBaseline = 'middle';
    g.textAlign = 'right';
    g.fillText(c ? `${c.name} · grid 1/${Math.round(4 / st.grid)} · Esc closes` : '', k.W - 8, RULER / 2);
    g.textAlign = 'start';
  }

  const local = (e) => { const r = canvas.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };

  canvas.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || !clip()) return;
    st.focus = true;
    const { x, y } = local(e);
    if (x < KEYS_W || y < RULER) return;
    canvas.setPointerCapture(e.pointerId);
    const k = geo();
    const h = hit(x, y);
    if (h) {
      if (e.shiftKey) { if (st.sel.has(h.i)) st.sel.delete(h.i); else st.sel.add(h.i); draw(); return; }
      if (!st.sel.has(h.i)) st.sel = new Set([h.i]);
      const start = st.notes.map((n) => ({ ...n }));
      st.drag = { kind: e.altKey ? 'velocity' : h.edge ? 'resize' : 'move', x0: x, y0: y, start, i: h.i, moved: false };
    } else {
      // Draw a note, then drag to set its length.
      const t = Math.max(k.from, snapBeat(k.t(x) - st.grid / 2, st.grid));
      const n = { p: Math.max(0, Math.min(127, k.p(y))), t, d: st.lastLen, v: 100 };
      st.notes.push(n);
      st.sel = new Set([st.notes.length - 1]);
      st.drag = { kind: 'resize', x0: x, y0: y, start: st.notes.map((m) => ({ ...m })), i: st.notes.length - 1, moved: true, made: true };
    }
    draw();
  });

  canvas.addEventListener('pointermove', (e) => {
    const { x, y } = local(e);
    const d = st.drag;
    if (!d) {
      const h = x >= KEYS_W && y >= RULER ? hit(x, y) : null;
      canvas.style.cursor = h ? (h.edge ? 'ew-resize' : 'grab') : 'crosshair';
      return;
    }
    if (!d.moved && Math.hypot(x - d.x0, y - d.y0) < 3) return;
    d.moved = true;
    const k = geo();
    const grid = e.altKey && d.kind !== 'velocity' ? 1 / 64 : st.grid;
    if (d.kind === 'move') {
      const dt = snapBeat((x - d.x0) / k.ppb, grid);
      const dp = Math.round(-(y - d.y0) / ROW);
      st.notes = shift(d.start, st.sel, dt, dp);
    } else if (d.kind === 'resize') {
      const base = d.start[d.i];
      const end = Math.max(base.t + grid, snapBeat(k.t(x), grid));
      const dd = end - (base.t + base.d);
      st.notes = d.start.map((n, i) => (st.sel.has(i) ? { ...n, d: Math.max(grid, n.d + dd) } : n));
      if (d.made) st.notes[d.i].d = Math.max(grid, end - base.t);
    } else {
      const dv = Math.round(-(y - d.y0) / 2);
      st.notes = d.start.map((n, i) => (st.sel.has(i) ? { ...n, v: Math.max(1, Math.min(127, n.v + dv)) } : n));
    }
    draw();
  });

  canvas.addEventListener('pointerup', () => {
    const d = st.drag;
    st.drag = null;
    if (!d) return;
    if (d.made) st.lastLen = st.notes[d.i].d;
    if (d.kind === 'resize' && !d.made && d.moved) st.lastLen = st.notes[d.i].d;
    if (d.moved) commit(d.made ? 'Add note' : d.kind === 'move' ? 'Move notes' : d.kind === 'resize' ? 'Note length' : 'Velocity');
  });

  canvas.addEventListener('dblclick', (e) => {
    const { x, y } = local(e);
    const h = hit(x, y);
    if (!h) return;
    st.notes.splice(h.i, 1);
    st.sel.clear();
    commit('Delete note');
  });

  canvas.addEventListener('wheel', (e) => {
    e.preventDefault();
    st.top = Math.max(10, Math.min(127, st.top + Math.sign(e.deltaY) * -3));
    draw();
  }, { passive: false });

  // Keys while the roll has focus; true if used.
  function key(e) {
    if (!st.id || !st.focus) return false;
    const k = e.key;
    if (k === 'Escape') { onClose(); return true; }
    if ((k === 'Delete' || k === 'Backspace') && st.sel.size) {
      st.notes = st.notes.filter((_, i) => !st.sel.has(i));
      st.sel.clear();
      commit('Delete notes');
      return true;
    }
    if ((e.ctrlKey || e.metaKey) && k.toLowerCase() === 'a') { st.sel = new Set(st.notes.map((_, i) => i)); draw(); return true; }
    if ((e.ctrlKey || e.metaKey) && k.toLowerCase() === 'd' && st.sel.size) {
      const picked = st.notes.filter((_, i) => st.sel.has(i));
      const span = Math.max(...picked.map((n) => n.t + n.d)) - Math.min(...picked.map((n) => n.t));
      const copies = picked.map((n) => ({ ...n, t: n.t + span }));
      st.sel = new Set(copies.map((_, i) => st.notes.length + i));
      st.notes = [...st.notes, ...copies];
      commit('Duplicate notes');
      return true;
    }
    const arrows = { ArrowUp: [0, 1], ArrowDown: [0, -1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] };
    if (arrows[k] && st.sel.size && !e.ctrlKey && !e.metaKey) {
      const [dx, dy] = arrows[k];
      st.notes = shift(st.notes, st.sel, dx * (e.shiftKey ? 1 : st.grid), dy * (e.shiftKey ? 12 : 1));
      commit('Move notes');
      return true;
    }
    if ((e.ctrlKey || e.altKey) && (k === '1' || k === '2')) {
      st.grid = Math.max(1 / 16, Math.min(4, st.grid * (k === '1' ? 0.5 : 2)));
      draw();
      return true;
    }
    return false;
  }

  return {
    open,
    refresh,
    draw,
    key,
    resize: () => { size(); draw(); },
    get id() { return st.id; },
    close() { st.id = null; st.focus = false; },
    blur() { st.focus = false; },
  };
}
