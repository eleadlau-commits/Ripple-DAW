// A Session slot's take lanes, in the clip view (session.js's properties panel): the slot's loop
// recording's passes (core/lite.js slot `takes`) as lanes under a Comp lane that shows which
// take plays where. As in the arrangement's take lanes (app.js), a drag across a take puts that
// stretch of it in the comp (a swipe: one undo step); a click puts the take in the comp's
// stretch under the pointer; ▶ auditions a whole take in the slot (again: back to the comp).
// Consolidate puts the comp in a slot of its own; Comp to Arrangement puts the takes on the
// track's take lanes with the comp in its main lane. session.js does the work; this draws.

import * as L from '../../../core/lite.js';

const esc = (x) => String(x).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const NAME_W = 92; // px: the audition button and the take's name, before its lane

// Where the pointer is along a lane (0..1).
const along = (canvas, clientX) => {
  const r = canvas.getBoundingClientRect();
  return r.width > 0 ? Math.max(0, Math.min(1, (clientX - r.left) / r.width)) : 0;
};

// Snaps `t` (the takes' unit) to sixteenth notes: `beat` is one beat in that unit.
export const snapTo = (t, beat, length) => (beat > 0 ? Math.max(0, Math.min(length, Math.round(t / (beat / 4)) * (beat / 4))) : t);

// One beat in a slot's takes' unit: beats for MIDI, seconds of the recording for audio.
export function takeBeat(slot) {
  if (slot.kind === 'midi') return 1;
  if (slot.warp?.on) return 60 / slot.warp.bpm;
  return slot.loop > 0 ? L.slotTakeLength(slot) / slot.loop : 0;
}

export function createSlotTakes({ song, comp, audition, auditioning, consolidate, toArrangement, phase }) {
  let cur = null; // { lane, scene, slot, color, el, rows: [{ take, canvas, aud }], compCanvas, ph }
  const peaks = new Map(); // `${media}|${width}` → Float32Array of min/max pairs
  let resize = null;

  function hide() {
    resize?.disconnect();
    resize = null;
    cur?.el.remove();
    cur = null;
  }

  function show(parent, { lane, scene, slot, color }) {
    hide();
    const el = document.createElement('div');
    el.className = 'pp-takes';
    el.style.setProperty('--c', color);
    el.style.setProperty('--nw', `${NAME_W}px`);
    const many = slot.takes.length;
    el.innerHTML = `<div class="pt-head"><span class="pp-label">Takes</span><span class="pt-hint">${many} passes · drag across a take to comp that stretch · click a take for the comp's stretch under the pointer · ▶ auditions a whole take</span><span class="spacer"></span>
      <button class="ghost small" data-k="consolidate" title="Consolidate comp to a new slot: the comp as a clip of its own (no takes) in the next empty slot below">Consolidate comp</button>
      <button class="ghost small" data-k="comp-arr" title="Comp to Arrangement: the takes go onto the track from the bar the playhead is in, as take lanes with the comp in the main lane${slot.kind === 'midi' ? ' (MIDI: a clip of the comp\'s notes)' : ''}">Comp to Arrangement</button></div>
      <div class="pt-lanes"><div class="pt-row comp"><span></span><span class="pt-name">Comp</span><canvas></canvas></div>${slot.takes.map((t) => `<div class="pt-row" data-take="${esc(t.id)}"><button class="pt-aud" tabindex="-1" title="Audition ${esc(t.name)}: it plays in the slot (again: the comp)">▶</button><span class="pt-name">${esc(t.name)}</span><canvas></canvas></div>`).join('')}<i class="pt-sel" hidden></i><i class="pt-ph" hidden></i></div>`;
    parent.append(el);
    const rows = slot.takes.map((take) => {
      const row = el.querySelector(`.pt-row[data-take="${CSS.escape(take.id)}"]`);
      return { take, row, canvas: row.querySelector('canvas'), aud: row.querySelector('.pt-aud') };
    });
    cur = { lane, scene, slot, color, el, rows, compCanvas: el.querySelector('.pt-row.comp canvas'), ph: el.querySelector('.pt-ph'), sel: el.querySelector('.pt-sel'), lanes: el.querySelector('.pt-lanes') };
    el.querySelector('[data-k=consolidate]').onclick = () => consolidate(lane, scene);
    el.querySelector('[data-k=comp-arr]').onclick = () => toArrangement(lane, scene);
    for (const r of rows) {
      r.aud.onclick = (e) => { e.stopPropagation(); audition(lane, scene, r.take.id); };
      r.canvas.onpointerdown = (e) => startSwipe(e, r);
    }
    resize = typeof ResizeObserver === 'function' ? new ResizeObserver(() => draw()) : null;
    resize?.observe(cur.lanes);
    draw();
    refresh();
  }

  // A press on a take's lane: a drag comps the stretch it covers, a click the comp's stretch
  // under it (Alt: no snapping to sixteenths).
  function startSwipe(e, r) {
    if (e.button !== 0 || !cur) return;
    e.preventDefault();
    const c = cur, length = L.slotTakeLength(c.slot), beat = takeBeat(c.slot);
    const x0 = e.clientX;
    const t0 = along(r.canvas, x0) * length;
    const at = (ev) => (ev.altKey ? along(r.canvas, ev.clientX) * length : snapTo(along(r.canvas, ev.clientX) * length, beat, length));
    const a = e.altKey ? t0 : snapTo(t0, beat, length);
    let b = a, moved = false;
    r.canvas.setPointerCapture?.(e.pointerId);
    const lanesBox = c.lanes.getBoundingClientRect(), box = r.canvas.getBoundingClientRect();
    const showSel = () => {
      const lo = Math.min(a, b) / length, hi = Math.max(a, b) / length;
      Object.assign(c.sel.style, { left: `${box.left - lanesBox.left + lo * box.width}px`, width: `${Math.max(1, (hi - lo) * box.width)}px`, top: `${box.top - lanesBox.top}px`, height: `${box.height}px` });
      c.sel.hidden = false;
    };
    r.canvas.onpointermove = (ev) => {
      if (Math.abs(ev.clientX - x0) > 3) moved = true;
      if (!moved) return;
      b = at(ev);
      showSel();
    };
    r.canvas.onpointerup = r.canvas.onpointercancel = (ev) => {
      r.canvas.onpointermove = r.canvas.onpointerup = r.canvas.onpointercancel = null;
      c.sel.hidden = true;
      if (ev.type === 'pointercancel') return;
      if (moved) {
        b = at(ev);
        if (Math.abs(b - a) > 1e-9) comp(c.lane, c.scene, r.take.id, Math.min(a, b), Math.max(a, b));
        return;
      }
      const span = (c.slot.comp || []).find((s) => t0 >= s.from && t0 < s.to);
      if (span) comp(c.lane, c.scene, r.take.id, span.from, span.to);
    };
  }

  // The lanes drawn again: the comp's spans by take, each take's sound (its waveform, or its
  // notes), lit where the comp plays it.
  function draw() {
    if (!cur) return;
    const { slot, color } = cur;
    const length = L.slotTakeLength(slot);
    const dpr = globalThis.devicePixelRatio || 1;
    const fit = (cv) => {
      const w = Math.max(1, Math.round(cv.clientWidth * dpr)), h = Math.max(1, Math.round(cv.clientHeight * dpr));
      if (cv.width !== w || cv.height !== h) { cv.width = w; cv.height = h; }
      const g = cv.getContext('2d');
      g.clearRect(0, 0, w, h);
      return { g, w, h };
    };
    const index = new Map(slot.takes.map((t, i) => [t.id, i]));
    // The comp: a block per span, named by its take.
    {
      const { g, w, h } = fit(cur.compCanvas);
      for (const s of slot.comp) {
        const x0 = (s.from / length) * w, x1 = (s.to / length) * w;
        g.fillStyle = color;
        g.globalAlpha = 0.35 + 0.5 * ((index.get(s.take) % 2) ? 0.4 : 0.8);
        g.fillRect(x0 + 0.5 * dpr, 1, Math.max(1, x1 - x0 - dpr), h - 2);
        g.globalAlpha = 1;
        g.fillStyle = '#0d0f14';
        g.font = `600 ${10 * dpr}px system-ui, sans-serif`;
        g.textBaseline = 'middle';
        const name = slot.takes[index.get(s.take)]?.name || '';
        if (x1 - x0 > g.measureText(name).width + 6 * dpr) g.fillText(name, x0 + 4 * dpr, h / 2);
      }
    }
    // The beat lines, the lit spans and the sound of each take.
    const beat = takeBeat(slot);
    for (const r of cur.rows) {
      const { g, w, h } = fit(r.canvas);
      g.fillStyle = 'rgba(255,255,255,0.04)';
      g.fillRect(0, 0, w, h);
      for (const s of slot.comp) {
        if (s.take !== r.take.id) continue;
        g.fillStyle = color;
        g.globalAlpha = 0.3;
        g.fillRect((s.from / length) * w, 0, ((s.to - s.from) / length) * w, h);
        g.globalAlpha = 1;
      }
      if (beat > 0 && length / beat <= 256) {
        g.fillStyle = 'rgba(255,255,255,0.08)';
        for (let b = beat; b < length - 1e-9; b += beat) g.fillRect(Math.round((b / length) * w), 0, 1, h);
      }
      if (slot.kind === 'midi') drawNotes(g, w, h, r.take.notes, length);
      else drawWave(r, g, w, h, length);
    }
  }

  function drawNotes(g, w, h, notes, length) {
    if (!notes.length) return;
    const lo = Math.min(...notes.map((n) => n.p)), hi = Math.max(...notes.map((n) => n.p));
    const rows = Math.max(12, hi - lo + 1), nh = Math.max(1, (h - 4) / rows);
    g.fillStyle = 'rgba(230,236,245,0.85)';
    for (const n of notes) {
      const x = (n.t / length) * w, y = 2 + (hi - n.p) * nh;
      g.fillRect(x, y, Math.max(2, (n.d / length) * w - 1), Math.max(1.5, nh - 1));
    }
  }

  function drawWave(r, g, w, h, length) {
    const key = `${r.take.media}|${w}`;
    const p = peaks.get(key);
    if (!p) {
      if (peaks.has(key)) return; // on its way
      peaks.set(key, null);
      song.media(r.take.media).then((a) => {
        const b = a?.buffer;
        if (!b) return;
        const data = b.getChannelData(0), per = Math.max(1, Math.floor(Math.min(data.length, length * b.sampleRate) / w));
        const out = new Float32Array(w * 2);
        for (let x = 0; x < w; x++) {
          let mn = 0, mx = 0;
          for (let i = x * per, e = Math.min(data.length, i + per); i < e; i++) { const v = data[i]; if (v < mn) mn = v; else if (v > mx) mx = v; }
          out[2 * x] = mn;
          out[2 * x + 1] = mx;
        }
        if (peaks.size > 256) peaks.clear();
        peaks.set(key, out);
        draw();
      });
      return;
    }
    g.fillStyle = 'rgba(230,236,245,0.8)';
    const mid = h / 2;
    for (let x = 0; x < w; x++) {
      const top = mid - p[2 * x + 1] * mid, bot = mid - p[2 * x] * mid;
      g.fillRect(x, top, 1, Math.max(1, bot - top));
    }
  }

  // The audition buttons lit for the take that plays.
  function refresh() {
    if (!cur) return;
    const on = auditioning(cur.lane, cur.scene);
    for (const r of cur.rows) r.aud.classList.toggle('on', r.take.id === on);
  }

  // Each frame: the playhead round the slot's loop, and the audition lights.
  function frame() {
    if (!cur) return;
    const ph = phase(cur.lane, cur.scene);
    if (ph == null) { if (!cur.ph.hidden) cur.ph.hidden = true; }
    else {
      cur.ph.hidden = false;
      const v = ph.toFixed(4);
      if (cur.ph.style.getPropertyValue('--ph') !== v) cur.ph.style.setProperty('--ph', v);
    }
    refresh();
  }

  return {
    show,
    hide,
    refresh,
    frame,
    get shown() { return cur ? { lane: cur.lane, scene: cur.scene } : null; },
  };
}
