// The piano roll's tool bar that fits (M26): when the roll is narrower than its tools, groups give
// way in a fixed order (the least used first) into a "⋯" menu at the bar's end, as the top bar's
// controls do (layout.js), and come back, the last to go first, when there is room. The controls
// move as they are, so they keep their state and their keys.
import { plan } from './layout.js';

// The groups, the first to give way first. The clip's name, Steps, Draw and the grid, and the
// selection's velocity always stay.
export const ROLL_GIVE_WAY = ['hint', 'expr', 'edit', 'tools', 'range', 'chance', 'lane', 'groove', 'scale', 'quantise'];

// What each reads as in the menu ('': it names itself; null: it just goes, as the key hint does).
export const ROLL_LABELS = {
  hint: null, expr: 'Expression', edit: 'Edit', tools: 'MIDI tools', range: '', chance: '',
  lane: 'Controller lane', groove: 'Groove', scale: 'Scale', quantise: 'Quantise',
};

// { bar, root, items: { id: element } } → { fit, hidden(), open, close, more, menu }.
export function createRollOverflow({ bar, root, items }) {
  const doc = bar.ownerDocument, win = doc.defaultView;
  const more = doc.createElement('button');
  more.className = 'roll-btn roll-overflow';
  more.textContent = '⋯';
  more.title = 'More tools';
  more.setAttribute('aria-haspopup', 'true');
  more.setAttribute('aria-expanded', 'false');
  more.hidden = true;
  bar.append(more);
  const menu = doc.createElement('div');
  menu.className = 'roll-more-menu';
  menu.hidden = true;
  root.append(menu);

  const px = (v) => parseFloat(v) || 0;
  const entries = new Map(); // id → { el, mark, w, row }
  for (const id of ROLL_GIVE_WAY) {
    const el = items[id];
    if (!el) continue;
    const mark = doc.createComment(id);
    el.before(mark);
    const row = doc.createElement('div');
    row.className = 'roll-more-row';
    row.dataset.item = id;
    if (ROLL_LABELS[id]) {
      const label = doc.createElement('span');
      label.textContent = ROLL_LABELS[id];
      row.append(label);
    }
    entries.set(id, { el, mark, w: 0, row });
  }
  let hidden = new Set();
  let queued = false;

  const outer = (el) => { const s = win.getComputedStyle(el); return el.offsetWidth + px(s.marginLeft) + px(s.marginRight); };
  // The bar's width with everything in it shown, without the "⋯".
  function need() {
    const cs = win.getComputedStyle(bar);
    const gap = px(cs.columnGap);
    let n = px(cs.paddingLeft) + px(cs.paddingRight), count = 0;
    for (const c of bar.children) {
      const spacer = c.classList.contains('spacer'); // no width of its own, but a gap each side
      if (c === more || c.hidden || (!spacer && c.offsetWidth === 0)) continue;
      if (!spacer) n += outer(c);
      count++;
    }
    return n + gap * Math.max(0, count - 1);
  }

  function fit() {
    queued = false;
    if (!bar.isConnected || bar.clientWidth === 0) return; // the roll is closed
    const gap = px(win.getComputedStyle(bar).columnGap);
    const list = [];
    for (const [id, it] of entries) {
      const out = hidden.has(id);
      if (!out) it.w = it.el.offsetWidth ? outer(it.el) : 0;
      list.push({ id, save: it.w > 0 ? it.w + gap : 0, hidden: out });
    }
    const next = plan(list, need(), bar.clientWidth, 30 + gap);
    if (next.size === hidden.size && [...next].every((x) => hidden.has(x))) return;
    hidden = next;
    for (const [id, it] of entries) {
      if (hidden.has(id)) { if (it.el.parentNode !== it.row) it.row.append(it.el); } else if (it.el.parentNode !== bar) it.mark.after(it.el);
    }
    // The menu keeps the bar's order.
    menu.replaceChildren(...[...entries].filter(([id]) => hidden.has(id) && ROLL_LABELS[id] !== null).map(([, it]) => it.row));
    more.hidden = !menu.children.length;
    if (more.hidden) close();
  }
  const queue = () => { if (!queued) { queued = true; win.requestAnimationFrame(fit); } };

  function open() {
    menu.hidden = false;
    more.classList.add('on');
    more.setAttribute('aria-expanded', 'true');
  }
  function close() {
    if (menu.hidden) return;
    menu.hidden = true;
    more.classList.remove('on');
    more.setAttribute('aria-expanded', 'false');
  }
  more.onclick = (e) => { e.stopPropagation(); if (menu.hidden) open(); else close(); };
  doc.addEventListener('pointerdown', (e) => { if (!menu.hidden && !menu.contains(e.target) && !more.contains(e.target)) close(); }, true);
  menu.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !e.target.matches('select, input')) { e.preventDefault(); e.stopPropagation(); close(); more.focus(); } });

  const watch = new win.ResizeObserver(queue);
  watch.observe(bar);
  for (const c of bar.children) watch.observe(c);
  for (const [, it] of entries) watch.observe(it.el);
  win.addEventListener('resize', queue);
  queue();
  return { fit, queue, hidden: () => [...hidden], open, close, more, menu };
}
