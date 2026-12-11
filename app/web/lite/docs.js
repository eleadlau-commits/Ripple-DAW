// The page's documents: the main window's, and each panel window's (detach.js) while open. A
// module that listens on the document (a press anywhere, a key, a drag's end) listens on each
// with eachDoc, so a panel in its own window behaves as it does in the main one.

const docs = new Set(typeof document === 'undefined' ? [] : [document]);
const hooks = [];

// Calls fn(doc) for every document now and every one opened later.
export function eachDoc(fn) {
  hooks.push(fn);
  for (const d of docs) fn(d);
}
export function addDoc(d) {
  if (docs.has(d)) return;
  docs.add(d);
  for (const fn of hooks) fn(d);
}
export function dropDoc(d) { docs.delete(d); }
export const allDocs = () => [...docs].filter((d) => d.defaultView && !d.defaultView.closed);
// Every element matching a selector in every document.
export const queryAll = (sel) => allDocs().flatMap((d) => [...d.querySelectorAll(sel)]);
