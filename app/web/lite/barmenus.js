// Ripple's own right-click menus on the ruler (21 Dec fixes), and no web-view menu anywhere.
//
// The page is an app, not a web page: right-clicking anywhere never shows the web view's own
// menu (Save image, Back, Inspect...). Only text fields keep it, for Cut, Copy and Paste.
// In its place, the ruler has Ripple's menus:
// - the loop bar (and the bar numbers): Start loop here, End loop here, the same at the
//   playhead, Loop the selection, Loop on or off, Punch-In and Punch-Out;
// - the sections (marker) strip: Add a section here or at the playhead, Rename, Delete, Loop
//   this section.
// The rules (which items, what each changes) are plain functions, tested in barmenus.test.mjs;
// app.js runs them through the song's commands (setLoop, addSection, renameSection).

// Whether a right-click on `el` keeps the web view's own menu: text fields only.
export function keepsNativeMenu(el) {
  if (!el || typeof el.closest !== 'function') return false;
  const f = el.closest('textarea, [contenteditable=""], [contenteditable="true"], input');
  if (!f) return false;
  if (f.tagName !== 'INPUT') return true;
  return ['text', 'search', 'url', 'email', 'number', 'password', 'tel', ''].includes((f.getAttribute('type') || '').toLowerCase());
}

// Stops the web view's menu everywhere but in text fields (the last listener, so menus of
// Ripple's own that open on the same right-click still do).
export function suppressNativeMenus(doc = document) {
  const on = (e) => { if (!keepsNativeMenu(e.target)) e.preventDefault(); };
  doc.addEventListener('contextmenu', on);
  return () => doc.removeEventListener('contextmenu', on);
}

// ---- The loop bar ----

// The loop's items for a right-click at time `at` (seconds, snapped), with the playhead at
// `playhead`, the loop `loop` ({ start, end, on, punchIn, punchOut }) and the selection's span
// `sel` ({ start, end } or null). Each: { id, label, disabled?, on? } or { sep: true }.
export function loopMenuItems({ at, playhead, loop, sel = null }) {
  const has = loop && loop.end > loop.start;
  const items = [
    { id: 'start-here', label: 'Start loop here' },
    { id: 'end-here', label: 'End loop here', disabled: !(at > 0) },
    { id: 'start-playhead', label: 'Start loop at the playhead' },
    { id: 'end-playhead', label: 'End loop at the playhead', disabled: !(playhead > 0) },
    { id: 'loop-selection', label: 'Loop the selection', disabled: !(sel && sel.end > sel.start) },
    { sep: true },
    { id: 'loop-toggle', label: loop?.on ? 'Loop off' : 'Loop on', on: !!loop?.on },
    { id: 'punch-in', label: 'Punch-In', on: !!loop?.punchIn, disabled: !has },
    { id: 'punch-out', label: 'Punch-Out', on: !!loop?.punchOut, disabled: !has },
  ];
  return items;
}

// The loop a loop item makes: the changes for setLoop ({ start?, end?, on? }), or null for none.
// `len` is the length a new loop gets when the other end would be on the wrong side (4 bars at
// that point, from the caller). Moving an end turns the loop on.
export function loopChange(id, { at, playhead, loop, sel = null, len = 8 }) {
  const has = loop && loop.end > loop.start;
  const start = (t) => {
    t = Math.max(0, t);
    const end = has && loop.end > t ? loop.end : t + len;
    return { start: t, end, on: true };
  };
  const end = (t) => {
    if (!(t > 0)) return null;
    const s = has && loop.start < t ? loop.start : Math.max(0, t - len);
    return { start: s, end: t, on: true };
  };
  switch (id) {
    case 'start-here': return start(at);
    case 'end-here': return end(at);
    case 'start-playhead': return start(playhead);
    case 'end-playhead': return end(playhead);
    case 'loop-selection': return sel && sel.end > sel.start ? { start: sel.start, end: sel.end, on: true } : null;
    case 'loop-toggle': return has ? { on: !loop.on } : null;
    case 'punch-in': return has ? { punchIn: !loop.punchIn } : null;
    case 'punch-out': return has ? { punchOut: !loop.punchOut } : null;
    default: return null;
  }
}

// Whether the loop brace is drawn and takes presses: when the loop is on, or off with a punch
// locator on (its ends are the punch points). Off and unused, the strip is the ruler's.
export const loopShown = (loop) => !!loop && loop.end > loop.start && (!!loop.on || !!loop.punchIn || !!loop.punchOut);

// ---- The sections (marker) strip ----

// The items for a right-click at `at` on the strip, `mark` the section whose mark or name is
// under the pointer (or null).
export function markerMenuItems({ mark = null, next = null }) {
  return [
    { id: 'add-here', label: 'Add section here' },
    { id: 'add-playhead', label: 'Add section at the playhead' },
    { sep: true },
    { id: 'rename', label: mark ? `Rename “${mark.name}”` : 'Rename section', disabled: !mark },
    { id: 'delete', label: mark ? `Delete “${mark.name}”` : 'Delete section', disabled: !mark },
    { id: 'loop-section', label: 'Loop this section', disabled: !mark || !(next == null || next > mark.t) },
  ];
}

// ---- The menu itself ----

let open = null;
const close = () => { open?.remove(); open = null; };
if (typeof window !== 'undefined') {
  window.addEventListener('pointerdown', (e) => { if (open && !open.contains(e.target)) close(); }, true);
  window.addEventListener('keydown', (e) => { if (open && e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); close(); } }, true);
  window.addEventListener('blur', close);
}

// Shows `items` (as above) at the pointer of event `e`; `run(id)` runs the one picked.
export function popMenu(e, items, run, cls = '') {
  close();
  const menu = document.createElement('div');
  menu.className = `br-menu ruler-menu${cls ? ` ${cls}` : ''}`;
  menu.setAttribute('role', 'menu');
  for (const it of items) {
    if (it.sep) { menu.append(Object.assign(document.createElement('div'), { className: 'br-sep' })); continue; }
    const b = document.createElement('button');
    b.className = `br-mi${it.on ? ' on' : ''}`;
    b.setAttribute('role', it.on != null ? 'menuitemcheckbox' : 'menuitem');
    if (it.on != null) b.setAttribute('aria-checked', String(!!it.on));
    b.dataset.id = it.id;
    b.textContent = `${it.on != null ? (it.on ? '✓ ' : '\u2003') : ''}${it.label}`;
    b.disabled = !!it.disabled;
    b.onclick = () => { close(); run(it.id); };
    menu.append(b);
  }
  menu.style.position = 'fixed';
  document.body.append(menu);
  const r = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(4, Math.min(e.clientX, innerWidth - r.width - 4))}px`;
  menu.style.top = `${Math.max(4, Math.min(e.clientY, innerHeight - r.height - 4))}px`;
  open = menu;
  return menu;
}
export const closeMenu = close;
