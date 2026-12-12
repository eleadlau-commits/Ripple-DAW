// A layout that fits (M25): the top bar keeps one line at any width from 1280 px. When it has no
// room, controls give way in a fixed order (the least used first) into the "⋯" menu at its end,
// and come back, the last to go first, when the window grows. The logo gives way first, to its
// mark. The Bin beside the timeline shows only when it holds something, a song came from
// Flowstate, or the palette's "Show the Bin" asked for it.

// The bar's controls, the first to give way first. Anything not named here always stays.
export const GIVE_WAY = [
  'logo', 'capture-auto', 'reenable', 'overdub', 'auto-mode-box', 'punch-out', 'punch-in',
  'link-btn', 'midi-status', 'midimap-btn', 'audio', 'rec-quant-box', 'countin', 'auto-arm',
  'capture', 'cpu', 'quant-box', 'add',
];

// What each reads as in the menu.
export const LABELS = {
  'capture-auto': 'Capture automation', reenable: 'Re-enable automation', overdub: 'MIDI overdub',
  'auto-mode-box': 'Automation mode', 'punch-out': 'Punch-out', 'punch-in': 'Punch-in',
  'link-btn': 'Ableton Link', 'midi-status': 'Computer keyboard', 'midimap-btn': 'MIDI map',
  audio: 'Audio', 'rec-quant-box': 'Record quantise', countin: 'Count-in', 'auto-arm': 'Automation arm',
  capture: 'Capture MIDI', cpu: 'CPU', 'quant-box': 'Launch quantise', add: 'Add audio',
};

// Which give way: items in GIVE_WAY order, each { id, save, hidden, menu } (save: the width it
// frees, 0 when it isn't shown at all; menu: false for the logo, which shrinks in place); need:
// the bar's width as it stands without the "⋯" button; room: the width it has; reserve: what
// the "⋯" button takes once anything is in its menu. Gives way in order until it fits, then
// brings back, the last to go first, what fits again with a pixel or two to spare (so a
// rounding never makes it flap). What is hidden is always a prefix.
export const SPARE = 2;
export function plan(items, need, room, reserve = 0) {
  const hidden = new Set(items.filter((i) => i.hidden).map((i) => i.id));
  const inMenu = () => items.some((i) => i.menu !== false && hidden.has(i.id));
  const fits = (n) => n <= room - (inMenu() ? reserve : 0);
  let n = need;
  for (const it of items) {
    if (fits(n)) break;
    if (hidden.has(it.id) || !(it.save > 0)) continue;
    hidden.add(it.id);
    n -= it.save;
  }
  for (let k = items.length - 1; k >= 0; k--) {
    const it = items[k];
    if (!hidden.has(it.id)) continue;
    hidden.delete(it.id);
    if (!fits(n + it.save + SPARE)) { hidden.add(it.id); break; }
    n += it.save;
  }
  return hidden;
}

// Whether the Bin shows. choice: 'show', 'hide' or null (by itself).
export function binShown({ items = 0, handoff = false, choice = null } = {}) {
  if (choice === 'show') return true;
  if (choice === 'hide') return false;
  return items > 0 || handoff;
}

// The logo's mark, when room is short (lite.css .bar.tight .logo: 34 px, no margin).
const TIGHT_LOGO = 34;
const BIN_KEY = 'ripple-lite:bin';
const px = (v) => parseFloat(v) || 0;

// { doc, store }: the page's document and where the Bin's choice is kept.
export function createLayout({ doc = document, store = globalThis.localStorage } = {}) {
  const bar = doc.querySelector('header.bar');
  const more = doc.getElementById('more-btn');
  const menu = doc.getElementById('more-menu');
  const win = doc.defaultView;
  const items = new Map(); // id → { el, mark (where it goes back), w (its last width in the bar), row }
  let hidden = new Set();
  let queued = false;
  let applied = 0; // how many times the bar changed (the checks watch it settle)

  const watch = new win.ResizeObserver(() => queue());

  function itemOf(id) {
    let it = items.get(id);
    if (it) return it;
    const el = id === 'logo' ? bar.querySelector('.logo') : doc.getElementById(id);
    if (!el || !bar.contains(el)) return null;
    it = { el, mark: null, w: 0, row: null };
    if (id !== 'logo') {
      it.mark = doc.createComment(id);
      el.before(it.mark);
    }
    items.set(id, it);
    watch.observe(el);
    return it;
  }

  const shownIn = (el) => el.offsetParent !== null || win.getComputedStyle(el).display !== 'none';
  const gapOf = (el) => px(win.getComputedStyle(el).columnGap);
  const outer = (el) => { const s = win.getComputedStyle(el); return el.offsetWidth + px(s.marginLeft) + px(s.marginRight); };

  // The bar's width with nothing shrunk past its minimum, without the "⋯" button.
  function need() {
    const cs = win.getComputedStyle(bar);
    const gap = gapOf(bar);
    let n = px(cs.paddingLeft) + px(cs.paddingRight);
    let count = 0;
    for (const c of bar.children) {
      if (c.classList.contains('spacer') || c === more || c.hidden) continue;
      const s = win.getComputedStyle(c);
      if (s.display === 'none') continue;
      const shrinks = px(s.flexShrink) > 0 && px(s.minWidth) > 0;
      n += shrinks ? Math.min(c.offsetWidth, px(s.minWidth)) : c.offsetWidth;
      n += px(s.marginLeft) + px(s.marginRight);
      count++;
    }
    return n + gap * Math.max(0, count - 1);
  }

  function fit() {
    queued = false;
    const list = [];
    for (const id of GIVE_WAY) {
      const it = itemOf(id);
      if (!it) continue;
      const out = hidden.has(id);
      if (!out && bar.contains(it.el) && shownIn(it.el) && !it.el.hidden) it.w = outer(it.el);
      const visible = !it.el.hidden && it.w > 0;
      const save = !visible ? 0 : id === 'logo' ? Math.max(0, it.w - TIGHT_LOGO) : it.w + gapOf(it.mark.parentNode);
      list.push({ id, save, hidden: out, menu: id !== 'logo' });
    }
    const next = plan(list, need(), bar.clientWidth, (more.offsetWidth || 30) + gapOf(bar));
    if (same(next, hidden)) return;
    hidden = next;
    applied++;
    apply();
  }

  const same = (a, b) => a.size === b.size && [...a].every((x) => b.has(x));

  function apply() {
    for (const id of GIVE_WAY) {
      const it = items.get(id);
      if (!it) continue;
      const out = hidden.has(id);
      if (id === 'logo') { bar.classList.toggle('tight', out); continue; }
      if (out && !it.row) {
        it.row = doc.createElement('div');
        it.row.className = 'more-row';
        it.row.dataset.item = id;
        const label = doc.createElement('span');
        label.textContent = LABELS[id] || id;
        label.onclick = () => (it.el.matches('button') ? it.el : it.el.querySelector('select'))?.click();
        it.row.append(label);
      }
      if (out && it.el.parentNode !== it.row) it.row.append(it.el);
      if (!out && it.el.parentNode !== it.mark.parentNode) it.mark.after(it.el);
    }
    // The menu keeps the bar's order, left to right.
    const out = GIVE_WAY.filter((id) => hidden.has(id) && items.get(id)?.row).map((id) => items.get(id));
    out.sort((a, b) => (a.mark.compareDocumentPosition(b.mark) & 4 ? -1 : 1)); // 4: b follows a
    menu.replaceChildren(...out.map((it) => it.row));
    rows();
    more.hidden = !menu.children.length;
    if (more.hidden) close();
  }

  // A row whose control is itself hidden (Link in the browser) stays out of sight too.
  function rows() {
    for (const r of menu.children) r.hidden = !!r.lastChild?.hidden;
  }

  function queue() {
    if (queued) return;
    queued = true;
    win.requestAnimationFrame(fit);
  }

  // ---- The menu ----

  function open() {
    rows();
    const b = more.getBoundingClientRect();
    menu.style.top = `${Math.round(b.bottom + 6)}px`;
    menu.style.right = `${Math.max(6, Math.round(win.innerWidth - b.right))}px`;
    menu.hidden = false;
    more.setAttribute('aria-expanded', 'true');
    more.classList.add('on');
  }
  function close() {
    menu.hidden = true;
    more.setAttribute('aria-expanded', 'false');
    more.classList.remove('on');
  }
  more.onclick = (e) => { e.stopPropagation(); if (menu.hidden) open(); else close(); };
  doc.addEventListener('pointerdown', (e) => {
    if (!menu.hidden && !menu.contains(e.target) && !more.contains(e.target)) close();
  }, true);
  doc.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !menu.hidden) { e.stopPropagation(); e.preventDefault(); close(); more.focus(); }
  }, true);

  win.addEventListener('resize', queue);
  watch.observe(bar);
  for (const c of bar.children) watch.observe(c);
  fit();

  // ---- The Bin ----

  const main = doc.querySelector('main');
  let binItems = 0;
  let handoff = false;
  const choice = () => { try { return store?.getItem(BIN_KEY) || null; } catch { return null; } };
  function showBin() {
    const on = binShown({ items: binItems, handoff, choice: choice() });
    main.classList.toggle('no-bin', !on);
    return on;
  }

  showBin();

  return {
    fit,
    queue,
    open,
    close,
    hidden: () => [...hidden],
    // The width the bar needs as it stands, and the width it has.
    measure: () => ({ need: need(), room: bar.clientWidth, applied, widths: Object.fromEntries([...items].map(([id, it]) => [id, it.w])) }),
    get menuOpen() { return !menu.hidden; },
    // The song's Bin holds this many recordings.
    bin(n) { binItems = n; return showBin(); },
    // A song came from Flowstate: its recordings have a place to land.
    handoff() { handoff = true; return showBin(); },
    binShown: () => !main.classList.contains('no-bin'),
    // The palette's toggle: the opposite of what shows now, kept on this computer.
    toggleBin() {
      const on = !this.binShown();
      try { store?.setItem(BIN_KEY, on ? 'show' : 'hide'); } catch { /* private mode */ }
      return showBin();
    },
  };
}
