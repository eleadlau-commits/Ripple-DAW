// The browser's width (21 Dec fixes): drag its right edge to make it wider or narrower,
// double-click the edge to go back to the default; with the edge focused, ← → move it. Each
// layout keeps its own width (the arrangement, and the Session View alone), remembered between
// visits. lite.css reads it as --browser-open-w. (The bottom panel's height is splitter.js's.)

export const DEFAULT_W = 344;
export const MIN_W = 240;
export const KEEP_W = 560; // px the window beside the browser always keeps
export const STORE = 'ripple-lite:browser-width';
const STEP = 16;

// A width that fits a window `viewport` px wide.
export function clampWidth(w, viewport) {
  const max = Math.max(MIN_W, Math.min(900, viewport - KEEP_W));
  return Math.round(Math.min(max, Math.max(MIN_W, Number(w) || DEFAULT_W)));
}

// The saved widths by layout ({ '': 400, ':session': 300 }); anything unreadable is left out.
export function readWidths(text) {
  let o = null;
  try { o = JSON.parse(text || 'null'); } catch { return {}; }
  const out = {};
  for (const k of ['', ':session']) {
    const v = Number(o?.[k]);
    if (Number.isFinite(v) && v >= MIN_W && v <= 4000) out[k] = Math.round(v);
  }
  return out;
}

const layoutOf = (doc) => (doc.body.classList.contains('session-open') && doc.body.classList.contains('session-full') ? ':session' : '');

export function installPaneSizes(doc = document) {
  const win = doc.defaultView, root = doc.documentElement;
  let widths = {};
  try { widths = readWidths(win.localStorage.getItem(STORE)); } catch { /* private mode */ }
  const save = () => { try { win.localStorage.setItem(STORE, JSON.stringify(widths)); } catch { /* private mode */ } };
  const apply = () => {
    const w = widths[layoutOf(doc)] ?? widths[''];
    if (w) root.style.setProperty('--browser-open-w', `${clampWidth(w, win.innerWidth)}px`);
    else root.style.removeProperty('--browser-open-w');
    win.dispatchEvent(new Event('ripple:panes'));
  };
  const shownWidth = () => doc.getElementById('browser')?.getBoundingClientRect().width || DEFAULT_W;
  const set = (w) => { widths[layoutOf(doc)] = clampWidth(w, win.innerWidth); apply(); };

  const edge = doc.createElement('div');
  edge.className = 'browser-split';
  edge.id = 'browser-split';
  edge.tabIndex = 0;
  edge.setAttribute('role', 'separator');
  edge.setAttribute('aria-orientation', 'vertical');
  edge.setAttribute('aria-label', 'Browser width');
  edge.title = 'Drag to resize the browser. Double-click resets it.';
  doc.body.append(edge);

  edge.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const start = shownWidth(), x0 = e.clientX;
    edge.setPointerCapture?.(e.pointerId);
    doc.body.classList.add('pane-resizing');
    const move = (ev) => set(start + (ev.clientX - x0));
    const up = () => {
      edge.removeEventListener('pointermove', move);
      edge.removeEventListener('pointerup', up);
      edge.removeEventListener('pointercancel', up);
      doc.body.classList.remove('pane-resizing');
      save();
    };
    edge.addEventListener('pointermove', move);
    edge.addEventListener('pointerup', up);
    edge.addEventListener('pointercancel', up);
  });
  edge.addEventListener('dblclick', (e) => {
    e.preventDefault();
    delete widths[layoutOf(doc)];
    apply();
    save();
  });
  edge.addEventListener('keydown', (e) => {
    const d = { ArrowRight: STEP, ArrowLeft: -STEP }[e.key];
    if (!d) return;
    e.preventDefault();
    e.stopPropagation();
    set(shownWidth() + d);
    save();
  });
  let layout = layoutOf(doc);
  new win.MutationObserver(() => { if (layoutOf(doc) !== layout) { layout = layoutOf(doc); apply(); } }).observe(doc.body, { attributes: true, attributeFilter: ['class'] });
  win.addEventListener('resize', apply);
  apply();
  return { element: edge, widths: () => ({ ...widths }), set: (w) => { set(w); save(); } };
}
