// Every action in Lite is a named command with keys, so the whole app can be driven from the
// keyboard and found in the command palette (Ctrl+K).

// A key press as a name like "Ctrl+Shift+Z", "Space", "ArrowLeft" or "M".
export function keyName(e) {
  let k = e.code === 'Space' ? 'Space' : e.key.length === 1 ? e.key.toUpperCase() : e.key;
  if (k === '+') k = '=';
  const mods = [];
  if (e.ctrlKey || e.metaKey) mods.push('Ctrl');
  if (e.altKey) mods.push('Alt');
  if (e.shiftKey && k.length > 1) mods.push('Shift'); // Shift is part of a typed character already
  if (e.shiftKey && k.length === 1 && /[A-Z]/.test(k)) mods.push('Shift');
  return [...mods, k].join('+');
}

export class Commands {
  constructor() {
    this.list = [];
    this.byKey = new Map();
    this.allByKey = new Map(); // key → every command on it; the last added that is available runs
  }

  // { id, name, keys: ['Ctrl+Z'], run(), when?() }
  add(c) {
    this.list.push(c);
    for (const k of c.keys || []) {
      this.byKey.set(k, c);
      if (!this.allByKey.has(k)) this.allByKey.set(k, []);
      this.allByKey.get(k).push(c);
    }
  }

  available(c) {
    return !c.when || c.when();
  }

  run(id) {
    const c = this.list.find((x) => x.id === id);
    if (c && this.available(c)) { c.run(); return true; }
    return false;
  }

  // Handles a keydown; true if a command ran (the caller then stops the browser's own action).
  key(e) {
    const c = (this.allByKey.get(keyName(e)) || []).findLast((x) => this.available(x));
    if (!c) return false;
    c.run();
    return true;
  }

  // Commands whose name contains every typed word, available ones first.
  search(text) {
    const words = text.toLowerCase().split(/\s+/).filter(Boolean);
    return this.list
      .filter((c) => words.every((w) => c.name.toLowerCase().includes(w) || c.id.includes(w)))
      .sort((a, b) => Number(this.available(b)) - Number(this.available(a)));
  }
}
