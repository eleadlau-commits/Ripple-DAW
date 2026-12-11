// The Info View, as Live's: a panel at the bottom left (Shift+?) telling what the thing under the
// mouse is and does. It reads the help every control already carries (its title, or data-info),
// and asks providers for places that draw their own contents (the timeline, automation lanes).

import { eachDoc } from './docs.js';

// The heading and text for a help string: "Volume: drag up or down" → ["Volume", "drag up or
// down"]; a sentence with no short name first stays whole, under `fallback`.
export function infoParts(help, fallback = '') {
  const s = String(help || '').trim();
  if (!s) return null;
  const m = /^([^:.!?]{1,40}):\s+(.+)$/s.exec(s);
  if (m) return [m[1].trim(), m[2].trim()];
  return [fallback || s.split(/\s+/).slice(0, 4).join(' '), s];
}

export function createInfo({ root, toast = () => {} }) {
  const head = document.createElement('h3');
  const body = document.createElement('p');
  root.append(head, body);
  const providers = []; // [element, (event) => text | null]
  let on = false;
  let last = null;

  function show(parts) {
    const [a, b] = parts || ['Info View', 'Move the mouse over a control to see what it does. Shift+? hides this.'];
    if (head.textContent !== a) head.textContent = a;
    if (body.textContent !== b) body.textContent = b;
  }

  function nameOf(el) {
    return el.getAttribute('aria-label') || (el.tagName === 'BUTTON' || el.classList.contains('br-cat') ? el.textContent.trim().slice(0, 30) : '') || '';
  }

  function at(e) {
    for (const [el, fn] of providers) {
      if (el.contains(e.target)) {
        const t = fn(e);
        if (t) return infoParts(t);
      }
    }
    const el = e.target.closest?.('[data-info], [title]');
    if (!el) return null;
    return infoParts(el.dataset.info || el.getAttribute('title'), nameOf(el));
  }

  eachDoc((doc) => doc.addEventListener('pointermove', (e) => {
    if (!on || e.target === last && !providers.some(([el]) => el.contains(e.target))) return;
    last = e.target;
    const p = at(e);
    if (p) show(p);
  }, { passive: true }));

  function setOpen(v = !on) {
    on = v;
    root.hidden = !on;
    document.body.classList.toggle('info-open', on);
    if (on) show(null);
    else toast('Info View off (Shift+?)');
  }

  return {
    setOpen,
    get open() { return on; },
    // Places that draw their own contents tell what is under the mouse: fn(event) → text.
    provide(el, fn) { providers.push([el, fn]); },
    get text() { return `${head.textContent}: ${body.textContent}`; },
  };
}
