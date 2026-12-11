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
    this.listeners = new Set(); // told when keys are changed (the editor, button titles)
  }

  // { id, name, keys: ['Ctrl+Z'], run(), when?() }. `keys` are what the command is on now;
  // `defaults` keeps what it came with (the shortcut editor resets to them).
  // With `ref: { commands, id }` the command lives in another registry (the piano roll's,
  // whose keys work while it has focus): its keys are that one's, and are changed there.
  add(c) {
    if (c.ref) {
      const r = c.ref.commands.list.find((x) => x.id === c.ref.id);
      c.keys = r?.keys || [];
      c.defaults = r?.defaults || [];
      this.list.push(c);
      return;
    }
    c.keys = [...(c.keys || [])];
    c.defaults ||= [...c.keys];
    this.list.push(c);
    this.index(c);
  }

  index(c) {
    for (const k of c.keys) {
      this.byKey.set(k, c);
      if (!this.allByKey.has(k)) this.allByKey.set(k, []);
      this.allByKey.get(k).push(c);
    }
  }

  // The maps again, in the order the commands were added (which decides who runs on a shared
  // key: the last added that is available).
  rebuild() {
    this.byKey = new Map();
    this.allByKey = new Map();
    for (const c of this.list) if (!c.ref) this.index(c);
  }

  get(id) { return this.list.find((x) => x.id === id) || null; }

  // Puts a command on these keys (and on no others).
  setKeys(id, keys) {
    const c = this.get(id);
    if (!c) return false;
    if (c.ref) {
      c.ref.commands.setKeys(c.ref.id, keys);
      c.keys = c.ref.commands.get(c.ref.id)?.keys || [];
    } else {
      c.keys = [...new Set(keys)];
      this.rebuild();
    }
    for (const fn of this.listeners) fn(c);
    return true;
  }

  // Applies saved choices (id → keys); every other command back on its defaults.
  applyOverrides(overrides) {
    for (const c of this.list) {
      const keys = overrides[c.id] || c.defaults;
      const own = c.ref ? c.ref.commands.get(c.ref.id) : c;
      if (own) own.keys = [...keys];
      if (c.ref) c.keys = own?.keys || [];
    }
    const refs = new Set(this.list.filter((c) => c.ref).map((c) => c.ref.commands));
    for (const r of refs) r.rebuild();
    this.rebuild();
    for (const fn of this.listeners) fn(null);
  }

  onKeys(fn) { this.listeners.add(fn); return () => this.listeners.delete(fn); }

  available(c) {
    return !c.when || c.when();
  }

  run(id) {
    const c = this.get(id);
    if (c && this.available(c)) { this.ran?.(c); c.run(); return true; }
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
