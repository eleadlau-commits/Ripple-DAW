// The keyboard shortcut editor (Ctrl+,): every command, searchable by name or key; each key
// can be taken off, another added by pressing it, and a command put back on its defaults.
// A key another command is on is flagged before it is given: take it from them, or keep both
// (Ripple shares keys by context, as Delete deletes a clip, a device or a warp marker by what is
// picked). Kept on this computer; Export and Import carry them as a JSON file.

import { keyName } from './commands.js';
import { MODIFIER_KEYS, keyLabel, overridesOf, saveOverrides, exportKeys, importKeys, conflictsOf, rankCommands, sameKeys } from './keymap.js';

const h = (tag, cls, text) => {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text != null) el.textContent = text;
  return el;
};

// commands: the app's Commands. scopeOf(c): where its keys work ('' everywhere, or e.g.
// 'Piano roll'). toast(text). storage: where the choices are kept.
export function createKeysEditor({ commands, scopeOf = () => '', toast = () => {}, storage = globalThis.localStorage }) {
  const box = h('div', 'dialog keys-box');
  box.id = 'keys-box';
  box.hidden = true;
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-labelledby', 'keys-title');
  const title = h('h2', null, 'Keyboard shortcuts');
  title.id = 'keys-title';
  const hint = h('p', 'hint', 'Every command, on the keys you choose. Click + and press a key to add one; × takes one off. Kept on this computer.');
  const search = h('input', 'keys-search');
  search.id = 'keys-search';
  search.placeholder = 'Search by name or key (ctrl+d)';
  search.spellcheck = false;
  search.autocomplete = 'off';
  const byKeyBtn = h('button', 'ghost small keys-bykey', 'Find by key');
  byKeyBtn.title = 'Press a key to see what it does';
  const changedOnly = h('label', 'check keys-changed');
  const changedBox = h('input');
  changedBox.type = 'checkbox';
  changedOnly.append(changedBox, ' Changed only');
  const top = h('div', 'keys-top');
  top.append(search, byKeyBtn, changedOnly);
  const list = h('ul', 'keys-list');
  list.id = 'keys-list';
  const warn = h('div', 'keys-warn');
  warn.hidden = true;
  const file = h('input');
  file.type = 'file';
  file.accept = '.json,application/json';
  file.hidden = true;
  const row = h('div', 'row');
  const resetAll = h('button', 'ghost keys-reset-all', 'Reset all');
  const exp = h('button', 'ghost keys-export', 'Export…');
  const imp = h('button', 'ghost keys-import', 'Import…');
  const close = h('button', 'on keys-close', 'Done');
  row.append(resetAll, exp, imp, h('span', 'spacer'), close);
  box.append(title, hint, top, warn, list, row, file);
  document.body.append(box);

  // Waiting for a key: { id, finding } — finding: Find by key (shows, binds nothing).
  let capture = null;
  let pending = null; // a key that conflicts, waiting on the choice: { id, key, others }

  const save = () => saveOverrides(overridesOf(commands.list), storage);

  function give(id, key, take) {
    const c = commands.get(id);
    if (take) for (const o of conflictsOf(sameScope(c), id, key)) commands.setKeys(o.id, o.keys.filter((k) => k !== key));
    commands.setKeys(id, [...c.keys.filter((k) => k !== key), key]);
    save();
    pending = null;
    fill();
  }
  // The commands whose keys work where c's do (conflicts are only among them).
  const sameScope = (c) => commands.list.filter((x) => scopeOf(x) === scopeOf(c));

  function pressed(e) {
    if (!capture) return;
    e.preventDefault();
    e.stopPropagation();
    if (MODIFIER_KEYS.has(e.key)) return;
    const { id, finding } = capture;
    capture = null;
    if (e.key === 'Escape' && !finding) { fill(); return; }
    const key = keyName(e);
    if (finding) {
      search.value = key;
      fill();
      search.focus();
      return;
    }
    const c = commands.get(id);
    if (c.keys.includes(key)) { fill(); return; }
    const others = conflictsOf(sameScope(c), id, key);
    if (others.length) { pending = { id, key, others }; fill(); return; }
    give(id, key, false);
  }

  function chip(c, k) {
    const s = h('span', 'keys-chip');
    s.dataset.key = k;
    const kbd = h('kbd', null, keyLabel(k));
    const x = h('button', 'keys-x', '×');
    x.title = `Take ${k} off`;
    x.onclick = () => { commands.setKeys(c.id, c.keys.filter((y) => y !== k)); save(); fill(); };
    s.append(kbd, x);
    return s;
  }

  function fill() {
    const q = search.value;
    let items = q.trim() ? rankCommands(commands.list, q) : [...commands.list].sort((a, b) => a.name.localeCompare(b.name));
    if (changedBox.checked) items = items.filter((c) => !sameKeys(c.keys, c.defaults || []));
    // Shown once each (a command added twice under one id shows its first).
    const seen = new Set();
    items = items.filter((c) => !seen.has(c.id) && seen.add(c.id));
    list.replaceChildren(...items.map((c) => {
      const li = h('li');
      li.dataset.id = c.id;
      const name = h('span', 'keys-name', c.name);
      const scope = scopeOf(c);
      if (scope) name.append(h('em', 'keys-scope', ` ${scope}`));
      const keys = h('span', 'keys-keys');
      for (const k of c.keys) keys.append(chip(c, k));
      const add = h('button', 'keys-add', capture?.id === c.id ? 'Press a key…' : '+');
      add.title = 'Add a key: click, then press it (Esc: cancel)';
      if (capture?.id === c.id) add.classList.add('waiting');
      add.onclick = () => { capture = { id: c.id }; pending = null; fill(); list.querySelector(`li[data-id="${CSS.escape(c.id)}"] .keys-add`)?.focus(); };
      keys.append(add);
      const changed = !sameKeys(c.keys, c.defaults || []);
      const reset = h('button', 'ghost small keys-reset', 'Reset');
      reset.title = c.defaults?.length ? `Back to ${c.defaults.join(', ')}` : 'Back to no key';
      reset.hidden = !changed;
      reset.onclick = () => { commands.setKeys(c.id, c.defaults || []); save(); fill(); };
      li.classList.toggle('changed', changed);
      li.append(name, keys, reset);
      return li;
    }));
    // The conflict waiting on a choice.
    warn.hidden = !pending;
    if (pending) {
      const c = commands.get(pending.id);
      warn.replaceChildren(
        h('span', null, `${keyLabel(pending.key)} is already on: ${pending.others.map((o) => o.name).join('; ')}. `),
      );
      const take = h('button', 'on keys-take', `Give it to “${c.name.length > 40 ? `${c.name.slice(0, 40)}…` : c.name}” only`);
      take.onclick = () => give(pending.id, pending.key, true);
      const both = h('button', 'ghost keys-both', 'Keep both');
      both.title = 'Both keep it: the one that applies to what is picked runs (the last listed when both do)';
      both.onclick = () => give(pending.id, pending.key, false);
      const cancel = h('button', 'ghost keys-cancel', 'Cancel');
      cancel.onclick = () => { pending = null; fill(); };
      warn.append(take, both, cancel);
    }
    byKeyBtn.textContent = capture?.finding ? 'Press a key…' : 'Find by key';
  }

  search.oninput = () => { capture = null; fill(); };
  changedBox.onchange = () => fill();
  byKeyBtn.onclick = () => { capture = { finding: true }; pending = null; fill(); byKeyBtn.focus(); };
  resetAll.onclick = () => {
    if (!Object.keys(overridesOf(commands.list)).length) return toast('Every shortcut is on its default already');
    commands.applyOverrides({});
    save();
    fill();
    toast('Every shortcut back on its default');
  };
  exp.onclick = () => {
    const blob = new Blob([exportKeys(overridesOf(commands.list))], { type: 'application/json' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = 'ripple-shortcuts.json';
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  };
  imp.onclick = () => file.click();
  file.onchange = async () => {
    const f = file.files[0];
    file.value = '';
    if (f) importText(await f.text());
  };
  function importText(text) {
    try {
      const { overrides, dropped } = importKeys(text, new Set(commands.list.map((c) => c.id)));
      commands.applyOverrides(overrides);
      save();
      fill();
      toast(`Shortcuts imported: ${Object.keys(overrides).length} changed${dropped ? ` (${dropped} for commands this version doesn't have were left out)` : ''}`);
      return true;
    } catch (e) {
      toast(e.message);
      return false;
    }
  }
  close.onclick = () => setOpen(false);
  // Keys inside the editor stay in it (none reaches the app's commands while it is open).
  // A key being captured is taken before anything inside sees it.
  box.addEventListener('keydown', (e) => { if (capture) pressed(e); }, true);
  box.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Escape') { e.preventDefault(); if (pending) { pending = null; fill(); } else setOpen(false); }
  });

  function setOpen(on = box.hidden) {
    box.hidden = !on;
    capture = null;
    pending = null;
    if (on) { search.value = ''; fill(); search.focus(); }
    // Closed: the keys go back to the song (focus left inside would keep them here).
    else if (box.contains(document.activeElement)) document.activeElement.blur();
  }

  return { box, setOpen, get open() { return !box.hidden; }, importText, fill };
}
