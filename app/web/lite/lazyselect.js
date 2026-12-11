// A select of many choices (a route menu in a 500-track song lists 500 tracks; a mixer has a
// few such menus a strip) holds only its chosen option until it is about to open: pressed,
// focused or keyed. A song's menus then cost nothing until one is used.

export const LAZY_FROM = 48;
const FILL = Symbol('fill');

// Puts [value, text] choices into `sel` (option values are their indices), `chosen(v)` true for
// the one shown; with many, only that one until the select is used.
export function fillChoices(sel, choices, chosen) {
  const at = choices.findIndex(([v]) => chosen(v));
  const all = () => {
    if (sel.dataset.lazy !== '1') return;
    delete sel.dataset.lazy;
    sel.replaceChildren(...choices.map(([, text], i) => { const o = new Option(text, String(i)); o.selected = i === at; return o; }));
  };
  if (choices.length < LAZY_FROM) {
    sel.dataset.lazy = '1';
    all();
    return sel;
  }
  sel.dataset.lazy = '1';
  const [, text] = choices[Math.max(0, at)] || [null, ''];
  const o = new Option(text, String(Math.max(0, at)));
  o.selected = true;
  sel.replaceChildren(o);
  // Before the list opens (the press), and for the keyboard (focus, a key). A select filled
  // again keeps its listeners, which fill it with its latest choices.
  if (!sel[FILL]) for (const ev of ['pointerdown', 'mousedown', 'focus', 'keydown']) sel.addEventListener(ev, () => sel[FILL](), { capture: true });
  sel[FILL] = all;
  return sel;
}
