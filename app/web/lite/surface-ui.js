// The Control Surface panel (Ctrl+K: Control surface): the controller in use and its mode, and
// the song's Custom Layouts: an 8 × 8 of the controller's pads, each a note to play. Click a pad
// and type a note (C3, F#2, 60) or use ↑ ↓ (Shift: an octave), Delete empties it; New takes the
// pads as the controller plays them now (Note, Drum or another layout) to start from. Every
// edit is one undo step and is saved with the song (core/surface.js).

import * as L from '../../../core/lite.js';
import { MODES } from './surface.js';
import { REPEAT_RATES, push3Colours } from './surface-push.js';

// Push 3 with Push 2's palette SysEx (surface-push.js push3Colours): this computer's choice.
const P3_KEY = 'ripple-lite:push3-colours';
const pref = () => { try { return localStorage.getItem(P3_KEY) === '1'; } catch { return false; } };
push3Colours(pref());

const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
export const noteName = (p) => (p == null ? '' : `${NAMES[p % 12]}${Math.floor(p / 12) - 1}`);

// A note from what was typed: "C3", "f#2", "Db4", "60"; null for nothing or nonsense.
export function parseNote(text) {
  const t = String(text || '').trim();
  if (!t) return null;
  if (/^\d+$/.test(t)) { const n = Number(t); return n <= 127 ? n : null; }
  const m = /^([a-g])([#b]?)(-?\d)$/i.exec(t);
  if (!m) return null;
  const base = { c: 0, d: 2, e: 4, f: 5, g: 7, a: 9, b: 11 }[m[1].toLowerCase()];
  const p = base + (m[2] === '#' ? 1 : m[2] === 'b' ? -1 : 0) + 12 * (Number(m[3]) + 1);
  return p >= 0 && p <= 127 ? p : null;
}

const CSS = `
.surface-box { width: 460px; box-sizing: border-box; overflow-x: hidden; }
.surface-box .modes { display: flex; gap: 6px; flex-wrap: wrap; }
.surface-box .modes button.on { background: var(--accent); color: #000; }
.surface-box .layout-row { display: flex; gap: 6px; align-items: center; min-width: 0; }
.surface-box .layout-row button { flex: none; }
.surface-box .layout-row select, .surface-box .layout-row input { flex: 1; min-width: 0; background: var(--panel-2); color: var(--text); border: 1px solid var(--line); border-radius: 7px; padding: 6px 8px; font: inherit; }
.surface-pads { display: grid; grid-template-columns: repeat(8, minmax(0, 1fr)); gap: 4px; }
.surface-pads button { aspect-ratio: 1; padding: 0; min-width: 0; width: 100%; font-size: 11px; border-radius: 6px; background: #1b1f29; color: var(--text); border: 1px solid #2a3040; }
.surface-pads button.root { background: #234a5a; }
.surface-pads button.sel { outline: 2px solid var(--accent); }
.surface-pads button.empty { color: #555; }
.surface-box .push-display { width: 100%; height: auto; aspect-ratio: 6; border-radius: 6px; background: #000; display: block; image-rendering: auto; }
.surface-box .push-row { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
.surface-box .push-row select { background: var(--panel-2); color: var(--text); border: 1px solid var(--line); border-radius: 7px; padding: 4px 6px; font: inherit; }
.surface-box .push-row label { display: flex; gap: 4px; align-items: center; }
`;

// host: { song, change(label, fn), surfaces (surfaces/index.js), toast }.
export function createSurfacePanel({ song, change, surfaces, toast = () => {} }) {
  const st = { layout: null, pad: 0 };
  let root = null;

  const layouts = () => (song.room ? L.surfaceLayoutsOf(song.room) : []);
  const current = () => layouts().find((l) => l.id === st.layout) || layouts()[0] || null;

  function el(tag, cls, text) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  }

  function build() {
    const style = el('style');
    style.textContent = CSS;
    document.head.append(style);
    root = el('div', 'dialog surface-box');
    root.id = 'surface-box';
    root.hidden = true;
    root.setAttribute('role', 'dialog');
    root.setAttribute('aria-label', 'Control Surface');
    root.addEventListener('keydown', onKey);
    document.body.append(root);
  }

  async function setPad(i, note) {
    const l = current();
    if (!l) return;
    await change('Custom Layout pad', (w, r) => L.updateSurfaceLayout(w, r, l.id, { pad: i, note }));
    render();
  }

  // The pads as the controller plays them now (its mode's notes), top row first.
  function padsNow() {
    const g = surfaces.grid;
    const mode = g.state.mode === 'session' ? 'note' : g.state.mode;
    const was = g.state.mode;
    g.state.mode = mode;
    const pads = Array.from({ length: 64 }, (_, i) => g.pitchOf(i % 8, Math.floor(i / 8)));
    g.state.mode = was;
    return pads;
  }

  async function add(fromNow) {
    const n = layouts().length + 1;
    const made = await change('New Custom Layout', (w, r) => L.addSurfaceLayout(w, r, { name: `Custom ${n}`, pads: fromNow ? padsNow() : [] }));
    if (made) { st.layout = made.id; toast(`Custom Layout “${made.name}”: click a pad and type a note`); }
    else toast(`At most ${L.SURFACE_LAYOUTS_MAX} Custom Layouts`);
    render();
  }

  async function remove() {
    const l = current();
    if (!l) return;
    await change('Delete Custom Layout', (w, r) => L.removeSurfaceLayout(w, r, l.id));
    st.layout = null;
    render();
  }

  function onKey(e) {
    e.stopPropagation();
    if (e.key === 'Escape') { close(); return; }
    if (e.target.tagName === 'INPUT' || e.target.tagName === 'SELECT') return;
    const l = current();
    if (!l) return;
    const p = l.pads[st.pad];
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      const by = (e.key === 'ArrowUp' ? 1 : -1) * (e.shiftKey ? 12 : 1);
      setPad(st.pad, Math.max(0, Math.min(127, (p ?? 48) + by)));
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      setPad(st.pad, null);
    }
  }

  function render() {
    if (!root || root.hidden) return;
    root.replaceChildren();
    root.append(el('h2', null, 'Control Surface'));
    const g = surfaces.grid.state;
    const s = g.surface;
    root.append(el('p', 'hint surface-status', g.device ? `${s?.name || g.device} · ${g.mode[0].toUpperCase() + g.mode.slice(1)}${g.mode === 'note' ? (g.inKey ? ' (in key)' : ' (chromatic)') : ''}${s?.grid?.layout === 'push' ? ` · encoders: ${g.enc === 'mix' ? 'Mix' : 'Device'}` : ''}` : 'No grid controller: plug in a Push 2 or 3 (User mode) or a Launchpad, and press a pad.'));
    const modes = el('div', 'modes');
    for (const m of MODES) {
      const b = el('button', `small${g.mode === m ? ' on' : ' ghost'}`, m[0].toUpperCase() + m.slice(1));
      b.dataset.mode = m;
      b.onclick = () => { surfaces.setMode(m); render(); };
      modes.append(b);
    }
    root.append(modes);
    if (s?.grid?.layout === 'push' || !g.device) pushSection();

    root.append(el('h2', null, 'Custom Layouts'));
    const list = layouts();
    const row = el('div', 'layout-row');
    const sel = el('select', 'surface-layout');
    for (const l of list) { const o = el('option', null, l.name); o.value = l.id; sel.append(o); }
    const l = current();
    if (l) sel.value = l.id;
    sel.onchange = () => { st.layout = sel.value; surfaces.grid.state.custom = Math.max(0, list.findIndex((x) => x.id === sel.value)); render(); };
    sel.disabled = !list.length;
    const fromNow = el('button', 'small', 'New from pads');
    fromNow.title = 'A new layout with the notes the controller plays now (Note or Drum)';
    fromNow.onclick = () => add(true);
    const empty = el('button', 'small ghost', 'New');
    empty.onclick = () => add(false);
    const del = el('button', 'small ghost', 'Delete');
    del.disabled = !l;
    del.onclick = remove;
    row.append(sel, fromNow, empty, del);
    root.append(row);
    if (l) {
      const nameRow = el('div', 'layout-row');
      const name = el('input', 'surface-layout-name');
      name.value = l.name;
      name.onchange = () => change('Rename Custom Layout', (w, r) => L.updateSurfaceLayout(w, r, l.id, { name: name.value })).then(render);
      const note = el('input', 'surface-pad-note');
      note.placeholder = 'Note (C3, 60)';
      note.value = noteName(l.pads[st.pad]);
      note.onchange = () => {
        const p = parseNote(note.value);
        if (p == null && note.value.trim()) { toast(`“${note.value}” isn't a note`); return; }
        setPad(st.pad, p);
      };
      nameRow.append(name, note);
      root.append(nameRow);
      const pads = el('div', 'surface-pads');
      l.pads.forEach((p, i) => {
        const b = el('button', `${p == null ? 'empty' : p % 12 === 0 ? 'root' : ''}${i === st.pad ? ' sel' : ''}`, p == null ? '·' : noteName(p));
        b.dataset.pad = String(i);
        b.onclick = () => { st.pad = i; render(); root.querySelector(`[data-pad="${i}"]`)?.focus(); };
        pads.append(b);
      });
      root.append(pads);
      root.append(el('p', 'hint', 'Click a pad, then type a note or use ↑ ↓ (Shift: an octave); Delete empties it. On the controller: Custom (Launchpad: the top row\'s last button; Push: Layout) plays it.'));
    }
    const done = el('div', 'row');
    const close1 = el('button', 'on', 'Done');
    close1.onclick = close;
    done.append(close1);
    root.append(done);
  }

  // Push: its display (as the Push 2 shows it), the touch strip, Repeat and Push 3's colours.
  function pushSection() {
    const d = surfaces.depth?.state;
    const cv = surfaces.display?.canvas;
    if (cv) { cv.className = 'push-display'; cv.setAttribute('aria-label', 'Push 2 display'); root.append(cv); }
    if (!d) return;
    const row = el('div', 'push-row');
    const strip = el('button', 'small ghost push-strip', d.strip === 'mod' ? 'Strip: modulation' : 'Strip: pitch bend');
    strip.title = 'The touch strip bends pitch (springs back) or moves the mod wheel (stays). On Push: Shift + touch.';
    strip.onclick = () => { surfaces.depth.setStrip(d.strip === 'mod' ? 'bend' : 'mod'); render(); };
    const rep = el('button', `small push-repeat${d.repeat ? ' on' : ' ghost'}`, d.repeat ? 'Repeat on' : 'Repeat off');
    rep.title = 'Note repeat: held pads repeat at the rate (on Push: Repeat, and the scene buttons for the rate)';
    rep.onclick = () => { surfaces.depth.setRepeat(!d.repeat); render(); };
    const rate = el('select', 'push-rate');
    REPEAT_RATES.forEach((r, i) => { const o = el('option', null, r.name); o.value = String(i); rate.append(o); });
    rate.value = String(d.rate);
    rate.onchange = () => { surfaces.depth.setRate(Number(rate.value)); render(); };
    const p3 = el('label', 'push3-colours');
    const box = el('input');
    box.type = 'checkbox';
    box.checked = pref();
    box.onchange = () => {
      try { localStorage.setItem(P3_KEY, box.checked ? '1' : '0'); } catch { /* private mode */ }
      push3Colours(box.checked);
      if (surfaces.state.surface?.id === 'push-3') surfaces.setDevice(surfaces.state.device);
      toast(box.checked ? 'Push 3: full colours (turn off if pads show the wrong colours)' : 'Push 3: basic colours');
    };
    p3.title = "Lights Push 3's pads in any colour with Push 2's palette messages. Push 3's manual doesn't document them: turn this off if the colours look wrong.";
    p3.append(box, document.createTextNode('Push 3: full colours'));
    row.append(strip, rep, rate, p3);
    root.append(row);
  }

  function open() {
    if (!root) build();
    surfaces.display?.setPreview(true);
    root.hidden = false;
    render();
    root.querySelector('button')?.focus();
  }
  function close() { if (root) root.hidden = true; surfaces.display?.setPreview(false); }

  return {
    open,
    close,
    toggle: () => (root && !root.hidden ? close() : open()),
    render,
    get shown() { return !!root && !root.hidden; },
    state: st,
  };
}
