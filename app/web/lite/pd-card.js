// The patch devices' cards (Patch Effect, Patch MIDI Effect, Patch Instrument: core/devices/
// pd-*.js) and the song's Patches folder.
//
// The card names the patch and shows a knob for each of its parameters (named, ranged and
// united by the patch: core/devices/pd-patch.js), each automatable and mappable as any device's.
// Load… takes a .pd file from the computer, Library picks one of the bundled patches
// (app/web/patches). In the desktop app, Edit in Pd writes the patch into the song's Patches
// folder and opens it there in Pd (whatever opens .pd files); when the window comes back to the
// front the patch is read back, and Reload reads it on demand: a changed patch is one undo step,
// its parameters keeping their positions by name. The browser plays patches too, through Pd
// built as a module of its own (pd-bridge.js), loaded when a song first needs it; while it loads,
// or if it can't, a note on the card says so (the sound then passes through).
//
// Four views, one at a time: Knobs; Patch (the patch drawn as boxes and wires; a click opens
// it to edit in the app: pd-view.js); Parameters (each [r param-NAME] receiver with its range,
// default, unit and value now); Console (what Pd said when the patch loaded, what it prints as it
// plays, and a warning if it makes Pd allocate memory on the audio thread: message-rate objects
// such as [list], [pipe] or [text] do, which can glitch the sound under load).
//
// The Patches folder mirrors the song's patches (writePatches, on Save and Edit): one file per
// patch, a name taken by two different patches made unique (patchFiles). The song carries every
// patch's text, so it needs no outside file; the folder is where Pd edits them.

import * as L from '../../../core/lite.js';
import { DEVICE_MODULES, INSTRUMENTS } from '../../../core/devices/registry.js';
import * as P from '../../../core/devices/pd-patch.js';
import { libraryFor } from '../../../core/devices/pd-library.js';
import { projectFolder } from './autosave.js';
import { songPatches } from './pd-web.js';
import { namesUsed } from './pd-patchtext.js';
import { patchPreview as patchView, openEditor } from './pd-view.js';
import { crashCard } from './pd-crash.js';

export { songPatches };
export const PATCH_FOLDER = 'Patches';
const utf8 = (s) => new TextEncoder().encode(s);
// A message at the bottom of the window (app.js listens).
const toast = (text) => window.dispatchEvent(new CustomEvent('ripple:toast', { detail: text }));
const text8 = (b) => new TextDecoder().decode(b);

// The file each patch is kept in: its own name, unless a different patch has it already (then
// "Name 2.pd", ...). The same patch on two devices shares its file. Returns a Map entry → name.
export function patchFiles(list) {
  const byName = new Map(); // name → text
  const out = new Map();
  for (const e of list) {
    const { text } = e.settings.patch;
    const name = P.patchName(e.settings.patch.name);
    let n = name, k = 1;
    while (byName.has(n) && byName.get(n) !== text) n = `${name.replace(/\.pd$/i, '')} ${++k}.pd`;
    byName.set(n, text);
    out.set(e, n);
  }
  return out;
}

// Writes the song's patches into `folder` (autosave.js projectFolder or memoryFolder): each
// file whose text differs, and the abstractions each carries beside it. Returns the changes
// that make the song's names match the files' ([{ entry, name }]: a patch renamed because its
// name was taken).
export async function writePatches(folder, list) {
  const files = patchFiles(list);
  const renamed = [];
  const there = new Set(await folder.list()); // read only what is there (no failed requests)
  const put = async (name, text) => {
    const was = there.has(name) ? await folder.read(name) : null;
    if (!was || text8(was) !== text) await folder.write(name, utf8(text));
    there.add(name);
  };
  for (const [e, name] of files) {
    await put(name, e.settings.patch.text);
    for (const [f, text] of Object.entries(e.settings.patch.files || {})) if (!files.has(f)) await put(f, text);
    if (name !== e.settings.patch.name) renamed.push({ entry: e, name });
  }
  return renamed;
}

// A patch's settings with its text (and the abstractions it carries) replaced: each parameter
// keeps its position by name; a new one starts at its default. `files` undefined keeps them.
export function reloaded(s, text, files = s.patch.files) {
  const before = P.pdParams(s.patch.text), after = P.pdParams(text);
  const next = { ...s, patch: { name: s.patch.name, text } };
  const f = P.filesOf(files);
  if (f) next.patch.files = f;
  P.PARAM_FIELDS.forEach((f, i) => {
    const p = after[i];
    if (!p) { next[f] = 0; return; }
    const j = before.findIndex((q) => q.name === p.name);
    next[f] = j >= 0 ? P.paramShare(p, P.paramValue(before[j], s[P.PARAM_FIELDS[j]])) : P.paramShare(p, p.default);
  });
  return next;
}

// The abstractions a patch uses that `folder` holds (and those they use): { 'name.pd': text }.
async function abstractionsIn(folder, there, text, own) {
  const out = {};
  const todo = [...namesUsed(text)];
  while (todo.length) {
    const file = `${todo.shift()}.pd`;
    if (file === own || out[file] != null || !there.has(file) || P.patchName(file) !== file) continue;
    const bytes = await folder.read(file);
    if (!bytes) continue;
    out[file] = text8(bytes);
    todo.push(...namesUsed(out[file]));
  }
  return out;
}

// Of `files`, those `text` uses, and those they use.
export function usedFiles(text, files) {
  const out = {};
  const todo = [...namesUsed(text)];
  while (todo.length) {
    const f = `${todo.shift()}.pd`;
    if (out[f] != null || files?.[f] == null) continue;
    out[f] = files[f];
    todo.push(...namesUsed(files[f]));
  }
  return out;
}

const sameFiles = (a, b) => JSON.stringify(P.filesOf(a) || {}) === JSON.stringify(P.filesOf(b) || {});

// The patches whose file in `folder` was changed, or an abstraction they use: [{ entry,
// settings }] (the settings to set). Each patch carries the abstractions it uses from there.
export async function readPatches(folder, list) {
  const out = [];
  const there = new Set(await folder.list());
  for (const [e, name] of patchFiles(list)) {
    const bytes = there.has(name) ? await folder.read(name) : null;
    if (!bytes) continue;
    const text = text8(bytes);
    if (!text.trim()) continue;
    const found = await abstractionsIn(folder, there, text, name);
    // An abstraction it carries that isn't in the folder stays with it, while it is used.
    const files = usedFiles(text, { ...e.settings.patch.files, ...found });
    if (text !== e.settings.patch.text || !sameFiles(files, e.settings.patch.files)) {
      out.push({ entry: e, settings: reloaded({ ...e.settings, patch: { ...e.settings.patch, name } }, text, files) });
    }
  }
  return out;
}

// One patch entry's settings set, as the song command that does it (ripple-song setDevice).
export const patchCommand = (e, settings) => ({ cmd: 'setDevice', lane: e.lane, id: e.id, changes: settings });
// The same in a JS world (pd-card.test.mjs's songs, which have no Rust song).
export function setPatch(world, roomId, e, settings) {
  return L.setDevice(world, roomId, e.lane, e.id, settings);
}

// ---- The desktop app: the song's Patches folder ----

// Mirrors the song's patches into its Patches folder (desktop only; called on Save and Edit).
export async function syncPatchFolder(song) {
  if (!song.engine?.native || !song.roomId) return;
  const list = songPatches(song.world, song.roomId);
  if (!list.length) return;
  const renamed = await writePatches(projectFolder(song.room?.title, PATCH_FOLDER), list);
  if (renamed.length) {
    await song.command('Name patches', renamed.map(({ entry, name }) => patchCommand(entry, { ...entry.settings, patch: { ...entry.settings.patch, name } })));
  }
}

// Reads back the patches edited in Pd: one undo step for all that changed. Returns how many.
export async function reloadPatchFolder(song) {
  if (!song.engine?.native || !song.roomId) return 0;
  const list = songPatches(song.world, song.roomId);
  if (!list.length) return 0;
  const changed = await readPatches(projectFolder(song.room?.title, PATCH_FOLDER), list);
  if (changed.length) {
    await song.command(changed.length > 1 ? 'Reload patches' : 'Reload patch', changed.map(({ entry, settings }) => patchCommand(entry, settings)));
  }
  return changed.length;
}

let editing = false;
// Once something was opened in Pd: whenever the window comes back to the front, read the
// patches back.
function watchEdits(song) {
  if (editing || typeof window === 'undefined') return;
  editing = true;
  window.addEventListener('focus', () => { reloadPatchFolder(song).catch((e) => console.warn('patches:', e)); });
}

// Opens a patch in Pd from the song's Patches folder (written there first).
async function editInPd(song, entryOf, toast) {
  await syncPatchFolder(song);
  const want = entryOf();
  const e = songPatches(song.world, song.roomId).find((x) => x.lane === want.lane && x.id === want.id);
  if (!e) return;
  const name = P.patchName(e.settings.patch.name);
  watchEdits(song); // before Pd opens: the window may lose and regain the front at once
  const a = await song.engine.ask({ type: 'pdopen', song: song.room?.title || 'Untitled', name });
  if (a?.error) toast(`Couldn't open ${name} in Pd: ${a.error}`);
  else toast(`${name} is open in Pd: save it there, then come back here`);
}

// .pd files chosen from the computer (one patch, with the abstractions it uses if chosen
// along with it): { name, text, files }, or null.
function choosePatch() {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.pd';
    input.multiple = true;
    input.onchange = async () => {
      const got = await Promise.all([...(input.files || [])].map(async (f) => ({ name: P.patchName(f.name), text: await f.text() })));
      resolve(pickPatch(got));
    };
    input.click();
  });
}

// Of several .pd files, the patch (the first that no other one uses) with the others it uses
// as its abstractions: { name, text, files }, or null.
export function pickPatch(list) {
  if (!list.length) return null;
  const usedBy = (f) => list.some((g) => g !== f && namesUsed(g.text).includes(f.name.replace(/\.pd$/i, '')));
  const main = list.find((f) => !usedBy(f)) || list[0];
  const files = usedFiles(main.text, Object.fromEntries(list.filter((f) => f !== main).map((f) => [f.name, f.text])));
  return { name: main.name, text: main.text, files };
}

// ---- The card ----

const fmt = (p, share) => {
  const v = P.paramValue(p, share);
  const a = Math.abs(v);
  const t = a >= 1000 ? Math.round(v).toString() : a >= 100 ? v.toFixed(0) : a >= 10 ? v.toFixed(1) : v.toFixed(2);
  return p.unit ? `${t} ${p.unit}` : t;
};

// ---- Consoles: what each patch said, by its number (ripple_pd::console) ----

// hash (16 hex digits) → { errors, text (kept to its last CONSOLE_KEEP characters),
// allocating (ticks that made Pd allocate), dropped }
export const consoles = new Map();
const CONSOLE_KEEP = 20000;
export const hashHex = (text) => P.pdHash(text).toString(16).padStart(16, '0');

// Adds an engine's console reports to `consoles` (pure: the tests feed it).
export function takeReports(list) {
  for (const r of list || []) {
    const c = consoles.get(r.hash) || { errors: '', text: '', allocating: 0, dropped: 0 };
    c.errors = r.errors || '';
    c.text = (c.text + (r.text || '')).slice(-CONSOLE_KEEP);
    c.allocating = Math.max(c.allocating, r.allocating || 0);
    c.dropped = r.dropped || 0;
    consoles.set(r.hash, c);
  }
}

// The cards showing a patch's console or warning, each with its update(); the engine is asked
// once a second while any is on screen.
const watchers = new Set();
let polling = null;
function watch(engine, w) {
  watchers.add(w);
  if (polling || !engine?.pdConsole) return;
  const tick = async () => {
    for (const x of [...watchers]) if (!x.el.isConnected) watchers.delete(x);
    if (!watchers.size) { polling = null; return; }
    try { takeReports(await engine.pdConsole()); } catch { /* the next tick asks again */ }
    for (const x of watchers) x.update();
    polling = setTimeout(tick, 1000);
  };
  polling = setTimeout(tick, 0);
}

// Which view each patch device's card shows ('knobs', 'params', 'console'), by device.
const views = new Map();

// The note for the browser while Pd loads or when it couldn't: null when it plays.
function pdNote(engine, kind) {
  const state = engine?.pdStatus?.() || 'none';
  if (state === 'ready' || engine?.native) return null;
  const away = kind === 'pdInstrument' ? 'the instrument is silent' : kind === 'pdMidi' ? 'the notes pass through' : 'the sound passes through';
  if (state === 'missing') return `Pure Data couldn’t load here (${engine.pdError || 'not built'}): ${away}.`;
  return `Loading Pure Data… until it plays, ${away}.`;
}

// The card's body for settings `x`: the patch's name and buttons, a note while Pd isn't playing
// here, and the view chosen: knobs, the parameters' table or the console. `knob(label, field,
// opts)` makes a knob bound to the settings; `load(s)` sets new settings as one undo step;
// `entryOf()` finds this patch in the song.
function patchBody(kit, x, { knob, load, entryOf, kind }) {
  const { h, group, buttons, engine, song } = kit;
  const native = !!engine?.native;
  const params = P.pdParams(x.patch?.text);
  const hash = typeof x.patch?.text === 'string' ? hashHex(P.patchSource(x.patch)) : null;
  const head = h('div', 'pd-patch');
  const name = h('span', 'pd-name', x.patch?.name || 'Patch');
  name.title = `${params.length} parameter${params.length === 1 ? '' : 's'} ([r param-NAME] in the patch)`;
  const warn = h('span', 'pd-warn', '⚠');
  warn.hidden = true;
  head.append(name, warn);
  const button = (text, title, fn, cls = '') => {
    const b = h('button', `dev-on text pd-${cls || text.toLowerCase()}`, text);
    b.title = title;
    b.onclick = (e) => { e.stopPropagation(); fn(); };
    return b;
  };
  // The bundled library's patches of this kind.
  const lib = libraryFor(kind);
  const pick = h('select', 'pd-library');
  pick.title = 'Load a patch from Ripple’s library (CC0): it is kept with the song';
  pick.append(new Option('Library…', ''), ...lib.map((p) => new Option(p.name, p.file)));
  pick.onclick = (e) => e.stopPropagation();
  pick.onchange = async () => {
    const p = lib.find((q) => q.file === pick.value);
    pick.value = '';
    if (!p) return;
    await load(P.withPatch(p.file, p.text), `Load ${p.name}`);
    if (native) syncPatchFolder(song).catch(() => {});
  };
  const bar = buttons(...[
    lib.length ? pick : null,
    button('Load…', 'Load a Pure Data patch (.pd) from the computer, with any abstractions it uses (choose them too): the song keeps them', async () => {
      const got = await choosePatch();
      if (!got) return;
      await load(P.withPatch(got.name, got.text, got.files), 'Load patch');
      if (native) syncPatchFolder(song).catch(() => {});
    }, 'load'),
    native ? button('Edit in Pd', 'Open the patch in Pure Data from the song’s Patches folder. Save it there: it is read back when you come back here', () => editInPd(song, entryOf, toast), 'edit') : null,
    native ? button('Reload', 'Read the patch back from the song’s Patches folder', async () => {
      const n = await reloadPatchFolder(song);
      toast(n ? 'Patch reloaded' : 'The patch in the Patches folder is the same');
    }, 'reload') : null,
  ].filter(Boolean));
  const top = h('div', 'pd-top');
  top.append(head, bar);
  const els = [top];
  const crashed = crashCard(kit, hash, x.patch?.name || 'The patch');
  if (crashed) els.push(crashed);
  const noteText = pdNote(engine, kind);
  if (noteText) {
    const note = h('small', 'pd-note', noteText);
    els.push(note);
    // Shown again when Pd has loaded (or failed).
    if (typeof window !== 'undefined') {
      const done = () => { const t = pdNote(engine, kind); if (t) note.textContent = t; else note.remove(); };
      window.addEventListener('ripple:pd', done, { once: true });
    }
  }
  // The three views.
  const e0 = entryOf();
  const key = `${kind}:${e0.lane}:${e0.id}`;
  const view = views.get(key) || 'knobs';
  const tabs = h('div', 'pd-tabs');
  const body = h('div', 'pd-view');
  const show = (v) => {
    views.set(key, v);
    for (const t of tabs.children) t.classList.toggle('on', t.dataset.view === v);
    body.replaceChildren(...render(v));
    update();
  };
  for (const [v, label] of [['knobs', 'Knobs'], ['patch', 'Patch'], ['params', 'Parameters'], ['console', 'Console']]) {
    const t = h('button', `pd-tab${v === view ? ' on' : ''}`, label);
    t.dataset.view = v;
    t.onclick = (e) => { e.stopPropagation(); show(v); };
    tabs.append(t);
  }
  let consoleEls = null;
  // The patch as it is in the song now (the card may be older), and its settings.
  const live = () => {
    const want = entryOf();
    return song ? songPatches(song.world, song.roomId).find((e) => e.lane === want.lane && e.id === want.id)?.settings : x;
  };
  const edit = () => openEditor({
    song,
    title: { pdEffect: 'Patch Effect', pdMidi: 'Patch MIDI Effect', pdInstrument: 'Patch Instrument' }[kind] || 'Patch',
    getPatch: () => live()?.patch || null,
    save: async (patch, label) => {
      const now = live();
      if (!now) return;
      const base = { patch: now.patch };
      for (const f of P.PARAM_FIELDS) base[f] = now[f];
      await load(reloaded(base, patch.text, patch.files || {}), label);
      if (native) syncPatchFolder(song).catch(() => {});
    },
  });
  function render(v) {
    consoleEls = null;
    if (v === 'patch') return [patchView({ h, patch: x.patch, open: edit })];
    if (v === 'params') {
      if (!params.length) return [h('small', 'pd-note', 'This patch has no parameters: add [r param-NAME] receivers to it.')];
      const table = h('table', 'pd-params');
      const headRow = h('tr');
      for (const c of ['Parameter', 'Receiver', 'Range', 'Default', 'Now']) headRow.append(h('th', null, c));
      table.append(headRow);
      params.forEach((p, i) => {
        const row = h('tr');
        const unit = p.unit ? ` ${p.unit}` : '';
        row.append(h('td', null, p.name), h('td', 'pd-recv', `[r param-${p.name}]`), h('td', null, `${p.min} – ${p.max}${unit}`),
          h('td', null, `${p.default}${unit}`), h('td', 'pd-now', fmt(p, x[P.PARAM_FIELDS[i]])));
        table.append(row);
      });
      return [table];
    }
    if (v === 'console') {
      const pre = h('pre', 'pd-console');
      const alloc = h('small', 'pd-alloc');
      const clear = button('Clear', 'Clear what the console shows (what the patch prints next still comes in)', () => {
        const c = consoles.get(hash);
        if (c) c.text = '';
        update();
      }, 'clear');
      consoleEls = { pre, alloc };
      return [alloc, pre, clear];
    }
    const knobs = params.map((p, i) => knob(p.name, P.PARAM_FIELDS[i], {
      min: 0, max: 1, step: 0.002, reset: P.paramShare(p, p.default), show: (v) => fmt(p, v),
    }));
    return [knobs.length ? group('Parameters', ...knobs) : h('small', 'pd-note', 'This patch has no parameters: add [r param-NAME] receivers to it.')];
  }
  // Shows what the console knows of this patch: its text, and the warning.
  function update() {
    const c = hash ? consoles.get(hash) : null;
    const allocating = c?.allocating || 0;
    warn.hidden = !allocating;
    warn.title = allocating ? `This patch made Pd allocate memory on the audio thread in ${allocating} tick${allocating === 1 ? '' : 's'}: see its Console` : '';
    if (consoleEls) {
      const said = [c?.errors ? `Loading:\n${c.errors.trim()}` : '', c?.text || ''].filter(Boolean).join('\n');
      consoleEls.pre.textContent = said || (c ? 'Nothing printed yet. [print] in the patch writes here.' : 'The patch isn’t playing yet.');
      consoleEls.pre.scrollTop = consoleEls.pre.scrollHeight;
      consoleEls.alloc.textContent = allocating
        ? `⚠ Allocates on the audio thread (${allocating} tick${allocating === 1 ? '' : 's'} so far): message-rate objects such as [list], [pipe] or [text] reserve memory as they run, which can glitch under load. Prefer fixed-size tables and signal objects.`
        : 'No allocation on the audio thread.';
      consoleEls.alloc.classList.toggle('bad', !!allocating);
      if (c?.dropped) consoleEls.alloc.textContent += ` (${c.dropped} bytes of text were too many to keep.)`;
    }
  }
  body.append(...render(view));
  update();
  els.push(tabs, body);
  if (hash) watch(engine, { el: top, update });
  return els;
}

// An effect's or MIDI effect's card: (x, live, commit, t) => element, as every module's.
function effectCard(kit, kind) {
  const { h, device, fxKit, song } = kit;
  const title = DEVICE_MODULES[kind].kind.name;
  return (x, live, commit, t) => {
    const d = device(title, `pdpatch ${kind}`, x.on, () => commit(`${title} on/off`, 'on', !x.on));
    const { num } = fxKit(x, live, commit, title, () => {});
    const els = patchBody(kit, x, {
      kind,
      knob: (label, field, o) => num(label, field, o),
      load: (s, label) => song.command(label, { cmd: 'setDevice', lane: t.lane, id: x.id, changes: s }),
      entryOf: () => ({ lane: t.lane, id: x.id, settings: x }),
    });
    const body = h('div', 'plug-body');
    body.append(...els);
    d.append(body);
    return d;
  };
}

// The instrument's card: (t) => element, t the track or a rack chain's proxy of it.
function instrumentCard(kit) {
  const { h, device, kitFor, head, change, setInst } = kit;
  return (t) => {
    const d = device('Patch Instrument', 'pdpatch pdInstrument');
    head(d, t, 'pdInstrument');
    const { x, num } = kitFor(t, 'pdInstrument', (s) => INSTRUMENTS.pdInstrument.of(s), 'Patch Instrument');
    const els = patchBody(kit, x, {
      kind: 'pdInstrument',
      knob: (label, field, o) => num(label, field, o),
      load: (s, label) => change(label, (w, r) => setInst(w, r, t, { pdInstrument: s })),
      entryOf: () => ({ lane: t.lane, id: t.__dev?.id ?? L.topInstrument(t.devices || [])?.id, settings: x }),
    });
    const body = h('div', 'plug-body');
    body.append(...els);
    d.append(body);
    return d;
  };
}

// The modules get their cards here (the app imports this file once): core/devices stays free of
// the page's code.
if (DEVICE_MODULES.pdEffect) DEVICE_MODULES.pdEffect.card = (kit) => effectCard(kit, 'pdEffect');
if (DEVICE_MODULES.pdMidi) DEVICE_MODULES.pdMidi.card = (kit) => effectCard(kit, 'pdMidi');
if (INSTRUMENTS.pdInstrument) INSTRUMENTS.pdInstrument.card = (kit) => instrumentCard(kit);
