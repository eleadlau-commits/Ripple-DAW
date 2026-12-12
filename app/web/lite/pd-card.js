// The patch devices' cards (Patch Effect, Patch MIDI Effect, Patch Instrument: core/devices/
// pd-*.js) and the song's Patches folder.
//
// The card names the patch and shows a knob for each of its parameters (named, ranged and
// united by the patch: core/devices/pd-patch.js), each automatable and mappable as any device's.
// Load… takes a .pd file from the computer. In the desktop app, Edit in Pd writes the patch into
// the song's Patches folder and opens it there in Pd (whatever opens .pd files); when the window
// comes back to the front the patch is read back, and Reload reads it on demand: a changed
// patch is one undo step, its parameters keeping their positions by name. The browser has no
// Pd: a note on the card says the sound passes through (an instrument is silent).
//
// The Patches folder mirrors the song's patches (writePatches, on Save and Edit): one file per
// patch, a name taken by two different patches made unique (patchFiles). The song carries every
// patch's text, so it needs no outside file; the folder is where Pd edits them.

import * as L from '../../../core/lite.js';
import { DEVICE_MODULES, INSTRUMENTS } from '../../../core/devices/registry.js';
import * as P from '../../../core/devices/pd-patch.js';
import { roomOf } from '../../../core/model.js';
import { projectFolder } from './autosave.js';

export const PATCH_FOLDER = 'Patches';
const PATCH_KINDS = ['pdEffect', 'pdMidi', 'pdInstrument'];
const utf8 = (s) => new TextEncoder().encode(s);
// A message at the bottom of the window (app.js listens).
const toast = (text) => window.dispatchEvent(new CustomEvent('ripple:toast', { detail: text }));
const text8 = (b) => new TextDecoder().decode(b);

// Every patch in the song: [{ lane, id (the device's), kind, settings }], tracks, returns and
// the master alike, racks' chains included (a track's own instrument is its chain's first
// device, kept as one with the track's settings).
export function songPatches(world, roomId) {
  const room = roomOf(world, roomId);
  if (!room) return [];
  const owners = [
    ...L.tracksOf(world, roomId),
    ...L.returnsOf(room).map((r, i) => ({ ...r, lane: L.RETURN_LANE + i })),
    { ...L.masterTrack(room), lane: L.MASTER_LANE },
  ];
  const out = [];
  for (const t of owners) {
    for (const d of L.flatDevices(t.devices || [])) if (PATCH_KINDS.includes(d.kind)) out.push({ lane: t.lane, id: d.id, kind: d.kind, settings: d });
  }
  return out;
}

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
// file whose text differs. Returns the changes that make the song's names match the files'
// ([{ entry, name }]: a patch renamed because its name was taken).
export async function writePatches(folder, list) {
  const files = patchFiles(list);
  const renamed = [];
  const there = new Set(await folder.list()); // read only what is there (no failed requests)
  for (const [e, name] of files) {
    const was = there.has(name) ? await folder.read(name) : null;
    if (!was || text8(was) !== e.settings.patch.text) await folder.write(name, utf8(e.settings.patch.text));
    if (name !== e.settings.patch.name) renamed.push({ entry: e, name });
  }
  return renamed;
}

// A patch's settings with its text replaced (edited in Pd): each parameter keeps its position
// by name; a new one starts at its default.
export function reloaded(s, text) {
  const before = P.pdParams(s.patch.text), after = P.pdParams(text);
  const next = { ...s, patch: { ...s.patch, text } };
  P.PARAM_FIELDS.forEach((f, i) => {
    const p = after[i];
    if (!p) { next[f] = 0; return; }
    const j = before.findIndex((q) => q.name === p.name);
    next[f] = j >= 0 ? P.paramShare(p, P.paramValue(before[j], s[P.PARAM_FIELDS[j]])) : P.paramShare(p, p.default);
  });
  return next;
}

// The patches whose file in `folder` was changed: [{ entry, settings }] (the settings to set).
export async function readPatches(folder, list) {
  const out = [];
  const there = new Set(await folder.list());
  for (const [e, name] of patchFiles(list)) {
    const bytes = there.has(name) ? await folder.read(name) : null;
    if (!bytes) continue;
    const text = text8(bytes);
    if (text !== e.settings.patch.text && text.trim()) out.push({ entry: e, settings: reloaded({ ...e.settings, patch: { ...e.settings.patch, name } }, text) });
  }
  return out;
}

// Sets one patch entry's settings in the world.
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
    await song.change('Name patches', (w, r) => {
      for (const { entry, name } of renamed) setPatch(w, r, entry, { ...entry.settings, patch: { ...entry.settings.patch, name } });
    });
  }
}

// Reads back the patches edited in Pd: one undo step for all that changed. Returns how many.
export async function reloadPatchFolder(song) {
  if (!song.engine?.native || !song.roomId) return 0;
  const list = songPatches(song.world, song.roomId);
  if (!list.length) return 0;
  const changed = await readPatches(projectFolder(song.room?.title, PATCH_FOLDER), list);
  if (changed.length) {
    await song.change(changed.length > 1 ? 'Reload patches' : 'Reload patch', (w, r) => {
      for (const { entry, settings } of changed) setPatch(w, r, entry, settings);
    });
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

// A .pd file chosen from the computer: { name, text }, or null.
function choosePatch() {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.pd';
    input.onchange = async () => {
      const f = input.files?.[0];
      resolve(f ? { name: f.name, text: await f.text() } : null);
    };
    input.click();
  });
}

// ---- The card ----

const fmt = (p, share) => {
  const v = P.paramValue(p, share);
  const a = Math.abs(v);
  const t = a >= 1000 ? Math.round(v).toString() : a >= 100 ? v.toFixed(0) : a >= 10 ? v.toFixed(1) : v.toFixed(2);
  return p.unit ? `${t} ${p.unit}` : t;
};

// The card's body for settings `x`: the patch's name and buttons, a note in the browser, and a
// knob per parameter. `knob(label, field, opts)` makes a knob bound to the settings; `load(s)`
// sets new settings as one undo step; `entryOf()` finds this patch in the song.
function patchBody(kit, x, { knob, load, entryOf, kind }) {
  const { h, group, buttons, engine, song } = kit;
  const native = !!engine?.native;
  const params = P.pdParams(x.patch?.text);
  const head = h('div', 'pd-patch');
  const name = h('span', 'pd-name', x.patch?.name || 'Patch');
  name.title = `${params.length} parameter${params.length === 1 ? '' : 's'} ([r param-NAME] in the patch)`;
  head.append(name);
  const button = (text, title, fn, cls = '') => {
    const b = h('button', `dev-on text pd-${cls || text.toLowerCase()}`, text);
    b.title = title;
    b.onclick = (e) => { e.stopPropagation(); fn(); };
    return b;
  };
  const bar = buttons(
    button('Load…', 'Load a Pure Data patch (.pd) from the computer: it is kept with the song', async () => {
      const got = await choosePatch();
      if (!got) return;
      await load(P.withPatch(got.name, got.text), 'Load patch');
      if (native) syncPatchFolder(song).catch(() => {});
    }, 'load'),
    native ? button('Edit in Pd', 'Open the patch in Pure Data from the song’s Patches folder. Save it there: it is read back when you come back here', () => editInPd(song, entryOf, toast), 'edit') : null,
    native ? button('Reload', 'Read the patch back from the song’s Patches folder', async () => {
      const n = await reloadPatchFolder(song);
      toast(n ? 'Patch reloaded' : 'The patch in the Patches folder is the same');
    }, 'reload') : null,
  );
  const top = h('div', 'pd-top');
  top.append(head, bar);
  const els = [top];
  if (!native) {
    const note = h('small', 'pd-note', kind === 'pdInstrument'
      ? 'Patches play in the desktop app (Pure Data inside). Here the instrument is silent.'
      : kind === 'pdMidi'
        ? 'Patches play in the desktop app (Pure Data inside). Here the notes pass through.'
        : 'Patches play in the desktop app (Pure Data inside). Here the sound passes through.');
    els.push(note);
  }
  const knobs = params.map((p, i) => knob(p.name, P.PARAM_FIELDS[i], {
    min: 0, max: 1, step: 0.002, reset: P.paramShare(p, p.default), show: (v) => fmt(p, v),
  }));
  els.push(knobs.length ? group('Parameters', ...knobs) : h('small', 'pd-note', 'This patch has no parameters: add [r param-NAME] receivers to it.'));
  return els;
}

// An effect's or MIDI effect's card: (x, live, commit, t) => element, as every module's.
function effectCard(kit, kind) {
  const { h, device, fxKit, change } = kit;
  const title = DEVICE_MODULES[kind].kind.name;
  return (x, live, commit, t) => {
    const d = device(title, `pdpatch ${kind}`, x.on, () => commit(`${title} on/off`, 'on', !x.on));
    const { num } = fxKit(x, live, commit, title, () => {});
    const els = patchBody(kit, x, {
      kind,
      knob: (label, field, o) => num(label, field, o),
      load: (s, label) => change(label, (w, r) => L.setDevice(w, r, t.lane, x.id, s)),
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
