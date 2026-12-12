// The splitter on the bottom panel's top edge: drag it to give the device panel (or the piano
// roll, the step sequencer and the clip envelopes, which share the place) more or less of the
// window, as Live's Detail View. Each keeps its own height, remembered between visits.
// Double-click goes back to the default; with the splitter focused, the arrow keys move it.
//
// lite.css reads the heights: --dev-panel-h and --roll-panel-h on the root, and clamps them so
// the timeline always keeps some room.

export const DEFAULTS = { devices: 190, roll: 354 };
export const MIN = 120; // px: a row of knobs and their names
export const KEEP = 140; // px the window above the panel always keeps
export const STORE = 'ripple-lite:panel-heights';
const VARS = { devices: '--dev-panel-h', roll: '--roll-panel-h' };
const STEP = 16; // px an arrow key moves it

// A height that fits a window `viewport` px tall under a top bar `bar` px tall.
export function clampHeight(h, viewport, bar = 52) {
  const max = Math.max(MIN, viewport - bar - KEEP);
  return Math.round(Math.min(max, Math.max(MIN, Number(h) || 0)));
}

// The saved heights ({ devices, roll }), each a number or missing; anything unreadable is left out.
export function readHeights(text) {
  let o = null;
  try { o = JSON.parse(text || 'null'); } catch { return {}; }
  const out = {};
  for (const k of Object.keys(DEFAULTS)) {
    const v = Number(o?.[k]);
    if (Number.isFinite(v) && v >= MIN && v <= 4000) out[k] = Math.round(v);
  }
  return out;
}

// Which panel the bottom place shows now: the piano roll's family or the devices.
const which = (doc) => (doc.body.classList.contains('roll-open') ? 'roll' : 'devices');

export function installSplitter(doc = document) {
  const win = doc.defaultView;
  const root = doc.documentElement;
  let heights = {};
  try { heights = readHeights(win.localStorage.getItem(STORE)); } catch { /* private mode */ }
  const apply = (k) => {
    if (heights[k]) root.style.setProperty(VARS[k], `${heights[k]}px`);
    else root.style.removeProperty(VARS[k]);
  };
  for (const k of Object.keys(DEFAULTS)) apply(k);
  const save = () => { try { win.localStorage.setItem(STORE, JSON.stringify(heights)); } catch { /* private mode */ } };
  const barH = () => doc.querySelector('header.bar')?.getBoundingClientRect().height || 52;
  // The panel's height as shown now (the CSS clamp included).
  const shownHeight = (k) => {
    const el = doc.getElementById(k === 'roll' ? (doc.getElementById('roll')?.hidden ? 'clipenv' : 'roll') : 'devices');
    return el?.getBoundingClientRect().height || heights[k] || DEFAULTS[k];
  };
  const set = (k, h) => { heights[k] = clampHeight(h, win.innerHeight, barH()); apply(k); };

  const bar = doc.createElement('div');
  bar.className = 'panel-split';
  bar.id = 'panel-split';
  bar.tabIndex = 0;
  bar.setAttribute('role', 'separator');
  bar.setAttribute('aria-orientation', 'horizontal');
  bar.setAttribute('aria-label', 'Panel height');
  bar.title = 'Drag to resize the panel. Double-click resets it.';
  doc.body.append(bar);

  bar.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const k = which(doc);
    const start = shownHeight(k), y0 = e.clientY;
    bar.setPointerCapture?.(e.pointerId);
    doc.body.classList.add('panel-resizing');
    const move = (ev) => set(k, start + (y0 - ev.clientY));
    const up = () => {
      bar.removeEventListener('pointermove', move);
      bar.removeEventListener('pointerup', up);
      bar.removeEventListener('pointercancel', up);
      doc.body.classList.remove('panel-resizing');
      save();
    };
    bar.addEventListener('pointermove', move);
    bar.addEventListener('pointerup', up);
    bar.addEventListener('pointercancel', up);
  });
  bar.addEventListener('dblclick', (e) => {
    e.preventDefault();
    const k = which(doc);
    delete heights[k];
    apply(k);
    save();
  });
  bar.addEventListener('keydown', (e) => {
    const d = { ArrowUp: STEP, ArrowDown: -STEP, PageUp: STEP * 4, PageDown: -STEP * 4 }[e.key];
    if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      e.stopPropagation();
      const k = which(doc);
      set(k, e.key === 'Home' ? 1e6 : MIN);
      save();
      return;
    }
    if (!d) return;
    e.preventDefault();
    e.stopPropagation();
    const k = which(doc);
    set(k, shownHeight(k) + d);
    save();
  });
  return { element: bar, heights: () => ({ ...heights }) };
}
