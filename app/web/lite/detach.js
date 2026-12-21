// Panels in windows of their own: the mixer, the device chain and the browser can each open in
// a second window (to put on another screen) and come back when it closes. The panel itself
// moves: the same elements, run by the same code on the same song, so nothing is copied or
// kept in step and every control works there as here. The window is an empty one the page
// opens (about:blank, the page's own origin): the browser's popup, or in the desktop app a
// second WebView2 window (ripple-desktop allows the page's about:blank windows).
// Where each window was is kept on this computer, so it opens there again.

import { addDoc, dropDoc } from './docs.js';
import { suppressNativeMenus } from './barmenus.js';

export const PLACE_STORE = 'ripple-lite:panel-windows';

// The features window.open gets for a panel: its size, and where it was last (if known).
export function windowFeatures(place, fallback) {
  const p = { ...fallback, ...(place || {}) };
  const n = (v, lo) => Math.max(lo, Math.round(Number(v) || 0));
  const parts = [`popup=yes`, `width=${n(p.width, 320)}`, `height=${n(p.height, 200)}`];
  if (Number.isFinite(p.left) && Number.isFinite(p.top)) parts.push(`left=${Math.round(p.left)}`, `top=${Math.round(p.top)}`);
  return parts.join(',');
}
export function loadPlaces(storage = globalThis.localStorage) {
  try { const v = JSON.parse(storage?.getItem(PLACE_STORE) || '{}'); return v && typeof v === 'object' ? v : {}; } catch { return {}; }
}
export function savePlace(name, win, storage = globalThis.localStorage) {
  try {
    const all = loadPlaces(storage);
    all[name] = { left: win.screenX, top: win.screenY, width: win.innerWidth, height: win.innerHeight };
    storage?.setItem(PLACE_STORE, JSON.stringify(all));
  } catch { /* kept for this visit only */ }
}
// The main body's classes a panel window takes too (how things look: automation mode, the
// draw mode, MIDI map mode), not the main layout's own.
const LAYOUT = /^(no-devices|browser-open|mixer-open|roll-open|session-open|session-full|master-shown|moving-track|.*-detached|panel-window|.*-window)$/;
export const mirroredClasses = (list) => [...list].filter((c) => !LAYOUT.test(c));

// panels: name → { el() the panel's element, title, size { width, height }, shown() before it
// moves (make sure it shows), back() after it came back }. onKey(e): the app's key handler,
// for keys pressed in a panel's window. onFrame(): the app's frame, run from a panel's window
// while the main one is hidden (minimised, behind), so its meters keep moving.
export function createDetach({ panels, onKey, onKeyUp, onFrame, toast = () => {}, storage = globalThis.localStorage }) {
  const open = new Map(); // name → { win, mark, el, obs }

  function styles(doc) {
    // The page's stylesheets as text (an empty window loads nothing of its own; the desktop
    // app's second window can't fetch the page's files).
    let css = '';
    for (const sheet of document.styleSheets) {
      try { for (const r of sheet.cssRules) css += `${r.cssText}\n`; } catch { /* another origin's: none here */ }
    }
    const style = doc.createElement('style');
    style.textContent = css;
    doc.head.append(style);
  }

  function detach(name) {
    const p = panels[name];
    if (!p) return null;
    const had = open.get(name);
    if (had && !had.win.closed) { had.win.focus(); return had.win; }
    const win = window.open('', `ripple-panel-${name}`, windowFeatures(loadPlaces(storage)[name], p.size));
    if (!win) { toast('The window was blocked: allow pop-ups for Ripple Workspace to open panels in their own windows'); return null; }
    const doc = win.document;
    doc.title = `${p.title} · Ripple Workspace`;
    doc.documentElement.lang = 'en';
    const meta = doc.createElement('meta');
    meta.setAttribute('charset', 'utf-8');
    doc.head.append(meta);
    styles(doc);
    doc.body.className = `panel-window ${name}-window ${mirroredClasses(document.body.classList).join(' ')}`;
    // The main body's look follows it (automation mode, MIDI map mode…).
    const obs = new MutationObserver(() => { doc.body.className = `panel-window ${name}-window ${mirroredClasses(document.body.classList).join(' ')}`; });
    obs.observe(document.body, { attributes: true, attributeFilter: ['class'] });
    p.shown?.();
    const el = p.el();
    const mark = document.createComment(`${name} is in its own window`);
    el.replaceWith(mark);
    doc.body.append(el); // adopted: the same element, its listeners and all
    document.body.classList.add(`${name}-detached`);
    const st = { win, mark, el, obs, doc };
    open.set(name, st);
    addDoc(doc);
    doc.addEventListener('keydown', (e) => onKey?.(e));
    doc.addEventListener('keyup', (e) => onKeyUp?.(e));
    suppressNativeMenus(doc); // no web-view menu (Save image...) in a panel's window either
    // Its window closed (or reloaded): the panel comes home.
    win.addEventListener('pagehide', () => attach(name));
    win.addEventListener('resize', () => p.resized?.());
    // The frame from here while the main window can't draw.
    const tick = () => {
      if (win.closed || open.get(name) !== st) return;
      if (document.hidden) onFrame?.();
      win.requestAnimationFrame(tick);
    };
    win.requestAnimationFrame(tick);
    win.focus();
    p.resized?.();
    return win;
  }

  // Puts a panel back where it was in the main window (its window closes).
  function attach(name) {
    const st = open.get(name);
    if (!st) return false;
    open.delete(name);
    st.obs.disconnect();
    if (!st.win.closed) savePlace(name, st.win, storage);
    dropDoc(st.doc);
    if (st.mark.isConnected) st.mark.replaceWith(st.el);
    else document.body.append(st.el);
    document.body.classList.remove(`${name}-detached`);
    if (!st.win.closed) st.win.close();
    panels[name].back?.();
    return true;
  }

  // Polls for windows closed without a pagehide (some hosts skip it for a popup closed by its
  // frame): checked twice a second while any is open.
  setInterval(() => { for (const [name, st] of open) if (st.win.closed) attach(name); }, 500);
  // The page going away takes its panel windows with it.
  window.addEventListener('pagehide', () => { for (const st of open.values()) if (!st.win.closed) st.win.close(); });

  return {
    detach,
    attach,
    toggle: (name) => (open.has(name) ? attach(name) : detach(name)),
    isOpen: (name) => open.has(name),
    window: (name) => open.get(name)?.win || null,
    focus: (name) => { const w = open.get(name)?.win; if (w && !w.closed) { w.focus(); return true; } return false; },
  };
}
