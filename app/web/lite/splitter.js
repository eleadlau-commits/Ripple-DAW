// The splitter on the bottom panel's top edge: drag it to give the device panel (or the piano
// roll, the step sequencer and the clip envelopes, which share the place) more or less of the
// window, as Live's Detail View. Each keeps its own height, remembered between visits, and
// for each layout: the Session View (the grid alone) keeps its own ('devices:session').
// Double-click goes back to the default; with the splitter focused, the arrow keys move it.
//
// lite.css reads the heights: --dev-panel-h and --roll-panel-h on the root, and clamps them so
// the timeline always keeps some room.
//
// Until the user drags it, the device panel's height follows the selected track's tallest device
// (M26, panelfit.js): it grows to show the Drum Rack whole, and a device that appears in the chain
// shown is scrolled into view.
import { fitHeight, scrollToShow, added } from './panelfit.js';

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

// The layouts a height is kept for: the arrangement ('') and the Session View (':session').
export const LAYOUTS = ['', ':session'];
// The key a panel's height is kept under in a layout: 'devices', 'devices:session'...
export const heightKey = (panel, layout = '') => `${panel}${layout}`;

// The saved heights ({ devices, roll, 'devices:session', 'roll:session' }), each a number or
// missing; anything unreadable is left out.
export function readHeights(text) {
  let o = null;
  try { o = JSON.parse(text || 'null'); } catch { return {}; }
  const out = {};
  for (const k of Object.keys(DEFAULTS).flatMap((p) => LAYOUTS.map((l) => heightKey(p, l)))) {
    const v = Number(o?.[k]);
    if (Number.isFinite(v) && v >= MIN && v <= 4000) out[k] = Math.round(v);
  }
  return out;
}

// Which panel the bottom place shows now: the piano roll's family or the devices.
const which = (doc) => (doc.body.classList.contains('roll-open') ? 'roll' : 'devices');
// The layout shown now: the Session View alone, or the arrangement.
const layoutOf = (doc) => (doc.body.classList.contains('session-open') && doc.body.classList.contains('session-full') ? ':session' : '');

export function installSplitter(doc = document) {
  const win = doc.defaultView;
  const root = doc.documentElement;
  let heights = {};
  try { heights = readHeights(win.localStorage.getItem(STORE)); } catch { /* private mode */ }
  let fitted = null; // the devices' height fitted to the tallest device, while not dragged
  // A panel's height in the layout shown now: its own there, else the arrangement's.
  const apply = (k) => {
    const h = heights[heightKey(k, layoutOf(doc))] || heights[k] || (k === 'devices' ? fitted : null);
    if (h) root.style.setProperty(VARS[k], `${h}px`);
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
  const set = (k, h) => { heights[heightKey(k, layoutOf(doc))] = clampHeight(h, win.innerHeight, barH()); apply(k); };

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
    delete heights[heightKey(k, layoutOf(doc))];
    apply(k);
    save();
    if (k === 'devices') refit(true);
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
  // ---- Fitting the device panel to its devices ----
  const panel = doc.getElementById('devices');
  let sig = null, place = null, ids = [], queued = false, stale = true;
  const shown = () => !!panel && !doc.body.classList.contains('roll-open') && !doc.body.classList.contains('no-devices')
    && !doc.body.classList.contains('devices-detached') && !doc.body.classList.contains('panel-window');
  // The cards shown, by id (or kind for an instrument's card), and whose chain they are.
  const keys = () => [...panel.querySelectorAll('.device')].map((el) => el.dataset.device || el.classList[1] || '');
  const placeOf = () => panel.querySelector('.dev-track .name')?.textContent ?? panel.firstElementChild?.className ?? '';
  // The tallest top-level card's own height (not stretched to the panel), and the panel's chrome.
  function measure() {
    panel.classList.add('fit-measure');
    let tallest = 0;
    for (const c of panel.children) if (c.matches('.device, .frozen-chain, .frozen-banner')) tallest = Math.max(tallest, c.offsetHeight);
    panel.classList.remove('fit-measure');
    const cs = win.getComputedStyle(panel);
    const chrome = panel.offsetHeight - panel.clientHeight + (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0);
    return { tallest, chrome };
  }
  function refit(force = false) {
    if (heights[heightKey('devices', layoutOf(doc))] || heights.devices || !shown()) { stale = true; return; }
    if (!force && !stale) return;
    stale = false;
    const { tallest, chrome } = measure();
    const h = clampHeight(fitHeight(tallest, chrome, DEFAULTS.devices), win.innerHeight, barH());
    if (h === fitted) return;
    fitted = h;
    apply('devices');
  }
  // A card that appeared in the chain shown, scrolled into view (sideways, and down if needed).
  function reveal(el) {
    const v = panel.getBoundingClientRect(), r = el.getBoundingClientRect();
    const dx = scrollToShow(v.left + panel.clientLeft, v.left + panel.clientLeft + panel.clientWidth, r.left, r.right);
    const dy = scrollToShow(v.top + panel.clientTop, v.top + panel.clientTop + panel.clientHeight, r.top, r.bottom, 2);
    if (dx) panel.scrollLeft += dx;
    if (dy) panel.scrollTop += dy;
  }
  function check() {
    queued = false;
    if (!shown()) { stale = true; return; }
    const now = keys(), where = placeOf(), s = `${where}|${now.join(',')}`;
    if (s === sig) { if (stale) refit(); return; }
    const fresh = where === place && sig != null ? added(ids, now) : [];
    sig = s; place = where; ids = now;
    refit(true);
    const last = fresh.at(-1);
    if (last != null) {
      const el = [...panel.querySelectorAll('.device')].findLast((d) => (d.dataset.device || d.classList[1] || '') === last);
      if (el) reveal(el);
    }
  }
  const queue = () => { if (!queued) { queued = true; win.requestAnimationFrame(check); } };
  if (panel) {
    // Only cards coming and going count (not a knob's text changing).
    const cardIn = (n) => n.nodeType === 1 && (n.matches('.device, .dev-track') || !!n.querySelector('.device'));
    new win.MutationObserver((list) => {
      if (list.some((m) => [...m.addedNodes].some(cardIn) || [...m.removedNodes].some(cardIn))) queue();
    }).observe(panel, { childList: true, subtree: true });
    // A layout changed (the Session View opened or closed): its own heights.
    let layout = layoutOf(doc);
    new win.MutationObserver(() => {
      if (layoutOf(doc) !== layout) { layout = layoutOf(doc); for (const k of Object.keys(DEFAULTS)) apply(k); }
      queue();
    }).observe(doc.body, { attributes: true, attributeFilter: ['class'] });
    win.addEventListener('resize', () => { stale = true; queue(); });
    // A card clicked that the panel cuts off is brought into view, once it has its new size (a
    // tab that shows a wider view).
    panel.addEventListener('click', (e) => {
      const el = e.target.closest?.('.device');
      if (!el || e.target.closest('.add-device-menu')) return;
      win.requestAnimationFrame(() => { if (el.isConnected) reveal(el); });
    }, true);
    queue();
  }

  return { element: bar, heights: () => ({ ...heights }), fitted: () => fitted, refit: () => refit(true) };
}
