// The browser, as in Ableton: a sidebar on the left (Ctrl+Alt+B) with categories (instruments
// and their presets, audio effects, plug-ins, clips, samples) and Places (folders of your own),
// search over everything as you type (Ctrl+F), a preview of the selected sample, and loading by
// Enter, double-click or a drag onto a track, a Drum Rack pad, the Sampler, a Session slot or
// the device chain. Presets of devices and instruments are saved here too (presets.js).
// The list is virtual: only the rows in view exist, so a folder of thousands scrolls freely.
// Rules (tree, keys, search, the virtual window) are in browser-index.js, with their tests.
// Round three (Live 12 and 13): Show Similar on a sample, a preset or a clip (similar.js, the
// sounds analysed in the ML worker by soundscan.js), the tag filters (sound types, forms and
// characters: tags.js TAG_GROUPS), and Contextual Browsing (contextual.js: the browser opened
// from a device's title or a mixer slot, showing only what fits there).
// Round four (M23): Swap to similar (swap.js: ‹ › on the Sampler, the Drum Sampler and the
// Drum Rack's pads), every sound analysed in the background with its progress in the foot,
// Contextual Browsing from the chain's end and a track's header, and rows dropped on the
// mixer's device slots.

import { Tree, visibleRows, navigate, buildIndex, search, windowOf, scrollTo, isFolder } from './browser-index.js';
import { eachDoc } from './docs.js';
import { FACTORY_KIT, FACTORY_FX, INSTRUMENTS, KIND_NAMES, RACK_PRESETS, decodePreset, capture, presetCommand, presetInto, mediaOf, FACTORY_FX3, FACTORY_FX4, FACTORY_SPLIT_RACKS, FACTORY_DEVICES, FACTORY_DRUM_SYNTH_KIT, FACTORY_INSTRUMENTS, presetCharacter } from './presets.js';
import { SOUND_NAMES, soundWav, mediaId, BEAT_BPM } from './kit.js';
import { createPreview } from './preview.js';
import { library as openLibrary } from './library.js';
import { wavFloat32 } from './wav.js';
import { COLLECTIONS, markOf, toggleColor, addTag, removeTag, allTags, parseQuery, matches, isBlank, normTag, TAG_GROUPS, passesFilters, filterCounts, groupOf } from './tags.js';
import { embed, soundTags, createIndex, similarPresets, midiVector } from './similar.js';
import { createScanner, decodeBytes, fromBuffer } from './soundscan.js';
import { CONTEXT_EVENT, contextOf, contextRows, stepGroup, sideOf, dropIndex } from './contextual.js';
import { SWAP_EVENT, createSwaps, swapOrder } from './swap.js';
import { readZip, packOf } from './pack.js';
import { knob } from './knob.js';
import { selectionFit, fitPenalty } from './drumpads.js';
import { toBase64, fromBase64 } from '../../../core/bundle.js';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';

export const DRAG_TYPE = 'text/x-ripple-browser';
const ROW_H = 22;
const MAX_SCAN = 20000; // entries of Places indexed for search in the background
const AUDIO = /\.(wav|aiff?|flac|mp3|ogg|m4a)$/i;
const stem = (name) => name.replace(/\.[a-z0-9]{2,4}$/i, '');
const MIME = { wav: 'audio/wav', aif: 'audio/aiff', aiff: 'audio/aiff', flac: 'audio/flac', mp3: 'audio/mpeg', ogg: 'audio/ogg', m4a: 'audio/mp4' };
const mimeOf = (name) => MIME[(name.split('.').pop() || '').toLowerCase()] || 'audio/wav';

function h(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

export function createBrowser({ root, song, engine, change, ui, toast, actions, lib = openLibrary() }) {
  const tree = new Tree();
  const open = new Set();
  let top = 'instruments'; // the category (or place) shown
  let rows = []; // [{ id, depth }] the list shows
  let sel = 0; // the selected row
  let query = '';
  let index = null; // the search index, rebuilt when the tree has changed
  let shown = false;
  let renaming = null; // { id, input }
  const userPresets = new Map(); // key → record
  const userClips = new Map();
  const dropped = []; // files dropped on the browser (this session)
  const marks = new Map(); // an item's mark key → its collections and tags (tags.js)
  const folders = new Map(); // the User Library's folders: key → { key, name, parent }
  const packs = new Map(); // imported Packs: key → { key, name, files }
  let tagFilter = null; // the tag clicked in the tag bar: only items with it show
  let hot = null; // hot-swap: { lane, id, kind, inst, name } the device Enter loads into
  let similar = null; // Show Similar: { id } the row the list is like
  let ctx = null; // Contextual Browsing: contextual.js contextOf(target)
  const picked = new Set(); // the tag filters picked (tags.js TAG_GROUPS)
  let filtersShown = false;
  const markKey = (n) => n?.markKey || n?.id;
  const preview = createPreview({ engine, tempo: () => song.tempo(), position: () => actions.position(), playing: () => ui.playing });

  // ---- The panel ----

  root.innerHTML = `
    <div class="br-top"><div class="br-line"><input class="br-search" type="search" placeholder="Search (Ctrl+F; #tag)" spellcheck="false" autocomplete="off" aria-label="Search the browser"><button class="br-ftoggle" title="Tag filters: sound types, loops and one-shots, characters (Live 12's)">Filters</button></div><div class="br-hot" hidden></div><div class="br-mode" hidden></div><div class="br-filters" hidden></div><div class="br-tags"></div></div>
    <div class="br-body">
      <nav class="br-cats" aria-label="Categories"></nav>
      <div class="br-list" tabindex="0" role="tree" aria-label="Browser"><div class="br-spacer"></div></div>
    </div>
    <div class="br-foot">
      <button class="br-pv on" title="Preview: play samples as they are selected">Preview</button>
      <span class="knob br-vol" title="Preview volume: drag up or down"></span>
      <button class="br-sync on" title="Sync: loops preview at the song's tempo, starting on the beat">Sync</button>
      <span class="br-now"></span>
      <span class="br-scan" hidden title="Sounds analysed for Show Similar, Swap to similar and the tag filters (in the background, once each)"><i><b></b></i><small></small></span>
    </div>`;
  const $ = (s) => root.querySelector(s);
  const input = $('.br-search'), cats = $('.br-cats'), list = $('.br-list'), spacer = $('.br-spacer'), now = $('.br-now');
  const pvBtn = $('.br-pv'), syncBtn = $('.br-sync'), hotBar = $('.br-hot'), tagBar = $('.br-tags');
  const modeBar = $('.br-mode'), filterBox = $('.br-filters'), filterBtn = $('.br-ftoggle');
  const packInput = h('input');
  Object.assign(packInput, { type: 'file', accept: '.zip,application/zip', hidden: true });
  packInput.onchange = async () => { const f = packInput.files[0]; packInput.value = ''; if (f) importPack(new Uint8Array(await f.arrayBuffer()), f.name); };
  root.append(packInput);
  knob($('.br-vol'), {
    get: () => preview.state.volume * 100, set: (v) => preview.setVolume(v / 100), commit: () => {},
    min: 0, max: 100, step: 0.5, reset: 70, show: (v) => `${Math.round(v)}%`,
  });
  pvBtn.onclick = () => { preview.setOn(!preview.state.on); pvBtn.classList.toggle('on', preview.state.on); showNow(); };
  syncBtn.onclick = () => { preview.setSync(!preview.state.sync); syncBtn.classList.toggle('on', preview.state.sync); };
  window.addEventListener('ripple:preview', showNow);
  function showNow() { now.textContent = preview.state.playing ? `▶ ${preview.state.name}` : ''; }

  // ---- The tree ----

  const add = (n) => { index = null; simIndex = null; return tree.add(n); };
  const note = (parent, id, name) => add({ id, name, kind: 'note', parent, unsearchable: true });

  function build() {
    add({ id: 'instruments', name: 'Instruments', kind: 'cat', parent: null, children: [], unsearchable: true });
    // Every instrument (core/devices/registry.js INSTRUMENTS, in picker order) with its factory
    // presets; the Sampler and the Drum Rack after them, with the kits.
    for (const k of L.INSTRUMENT_KINDS) {
      const i = L.INSTRUMENTS[k];
      if (k === 'sampler' || k === 'drums') continue;
      add({ id: `inst-${k}`, name: i.name, kind: 'instrument', inst: k, parent: 'instruments', children: [], tags: i.tags || 'instrument' });
      // An instrument with many presets files them in folders of its own (presetFolders: [id,
      // name] in order; presetFolder(preset) -> id), as the Drum Synth does by sound type.
      for (const [id, name] of i.presetFolders || []) add({ id: `inst-${k}-${id}`, name, kind: 'folder', parent: `inst-${k}`, children: [], unsearchable: true });
      for (const p of FACTORY_INSTRUMENTS[k] || []) {
        const tags = typeof i.presetTags === 'function' ? i.presetTags(p) : i.presetTags || `${k} preset`;
        const folder = i.presetFolders && i.presetFolder?.(p);
        add({ id: `${i.presetId || `fp-${k}`}-${p.name}`, name: p.name, kind: 'preset', preset: p, parent: folder ? `inst-${k}-${folder}` : `inst-${k}`, tags });
      }
    }
    add({ id: 'inst-sampler', name: 'Sampler', kind: 'instrument', inst: 'sampler', parent: 'instruments', children: [], tags: 'instrument' });
    add({ id: 'inst-drums', name: 'Drum Rack', kind: 'instrument', inst: 'drums', parent: 'instruments', children: [], tags: 'instrument kit drums' });
    add({ id: 'fp-kit', name: FACTORY_KIT.name, kind: 'preset', preset: FACTORY_KIT, parent: 'inst-drums', tags: 'drum kit' });
    add({ id: 'fp-dskit', name: FACTORY_DRUM_SYNTH_KIT.name, kind: 'preset', preset: FACTORY_DRUM_SYNTH_KIT, parent: 'inst-drums', tags: 'drum kit synth 808' });
    add({ id: 'inst-instrumentRack', name: 'Instrument Rack', kind: 'instrument', inst: 'instrumentRack', parent: 'instruments', children: [], tags: 'instrument rack chains zones layers splits macros' });
    add({ id: 'inst-vst', name: 'VST3 Instruments', kind: 'folder', parent: 'instruments', children: [], unsearchable: true });

    add({ id: 'fx', name: 'Audio Effects', kind: 'cat', parent: null, children: [], unsearchable: true });
    // Every audio kind of the chain (core/lite.js DEVICE_KINDS), then the Audio Effect Rack.
    for (const k of [...L.AUDIO_KINDS, 'rack']) add({ id: `dev-${k}`, name: L.DEVICE_KINDS[k].name, kind: 'device', device: k, parent: 'fx', children: [], tags: k === 'rack' ? 'audio effect rack chains macros' : 'audio effect device' });
    for (const p of [...FACTORY_FX, ...FACTORY_DEVICES, ...FACTORY_FX3, ...FACTORY_FX4].filter((q) => !L.isMidiKind(q.kind))) add({ id: `fpx-${p.kind}-${p.name}`, name: p.name, kind: 'preset', preset: p, parent: `dev-${p.kind}`, tags: `${KIND_NAMES[p.kind]} effect preset` });
    // Multiband and Mid-Side Racks: Audio Effect Racks split into bands, or into mid and side.
    for (const p of FACTORY_SPLIT_RACKS) add({ id: `fpx-rack-${p.name}`, name: p.name, kind: 'preset', preset: p, parent: 'dev-rack', tags: 'audio effect rack multiband mid side split bands crossover preset' });
    add({ id: 'fx-vst', name: 'VST3 Effects', kind: 'folder', parent: 'fx', children: [], unsearchable: true });

    // MIDI effects go before an instrument track's instrument (core/lite.js MIDI_KINDS, the
    // registered modules' among them).
    add({ id: 'midifx', name: 'MIDI Effects', kind: 'cat', parent: null, children: [], unsearchable: true });
    for (const k of L.MIDI_KINDS) add({ id: `mfx-${k}`, name: L.DEVICE_KINDS[k].name, kind: 'midifx', device: k, parent: 'midifx', children: [], tags: 'midi effect device' });
    // A MIDI effect module's own presets (the MIDI Shaper's), under it.
    for (const p of FACTORY_DEVICES.filter((q) => L.isMidiKind(q.kind))) add({ id: `fpx-${p.kind}-${p.name}`, name: p.name, kind: 'preset', preset: p, parent: `mfx-${p.kind}`, tags: `${KIND_NAMES[p.kind] || L.DEVICE_KINDS[p.kind].name} midi effect preset` });
    add({ id: 'mfx-midiRack', name: 'MIDI Effect Rack', kind: 'midifx', device: 'midiRack', parent: 'midifx', children: [], tags: 'midi effect rack chains zones macros' });

    add({ id: 'plugins', name: 'Plug-ins', kind: 'cat', parent: null, children: [], unsearchable: true });
    add({ id: 'plug-inst', name: 'Instruments', kind: 'folder', parent: 'plugins', children: [], unsearchable: true });
    add({ id: 'plug-fx', name: 'Effects', kind: 'folder', parent: 'plugins', children: [], unsearchable: true });
    if (!engine.native) {
      for (const f of ['inst-vst', 'fx-vst', 'plug-inst', 'plug-fx']) note(f, `${f}-note`, 'VST3 plug-ins play in Ripple Workspace for Windows');
    }

    add({ id: 'clips', name: 'Clips', kind: 'cat', parent: null, children: [], unsearchable: true });
    add({ id: 'clips-song', name: 'This Song', kind: 'folder', parent: 'clips', children: [] });
    add({ id: 'clips-user', name: 'User Clips', kind: 'folder', parent: 'clips', children: [] });

    add({ id: 'samples', name: 'Samples', kind: 'cat', parent: null, children: [], unsearchable: true });
    add({ id: 'smp-drums', name: 'Drum Hits', kind: 'folder', parent: 'samples', children: [] });
    for (const [k, name] of Object.entries(SOUND_NAMES)) add({ id: `smp-${k}`, name, kind: 'sample', src: { factory: k }, parent: 'smp-drums', tags: 'drum one-shot' });
    add({ id: 'smp-loops', name: 'Loops', kind: 'folder', parent: 'samples', children: [] });
    add({ id: 'smp-beat', name: `Ripple Beat ${BEAT_BPM} bpm`, kind: 'sample', src: { factory: 'beat' }, parent: 'smp-loops', tags: 'loop drums' });

    // Packs (imported .zip folders of presets, samples and clips) and the User Library (your
    // presets and clips, in folders of your own).
    add({ id: 'packs', name: 'Packs', kind: 'cat', parent: null, children: [], unsearchable: true });
    add({ id: 'user', name: 'User Library', kind: 'cat', parent: null, children: [], unsearchable: true });

    // Places: the browser's own (Recordings, Dropped Files) here; folders are added by places().
    add({ id: 'place-rec', name: 'Recordings', kind: 'place', parent: null, children: [], fixed: true });
    add({ id: 'place-dropped', name: 'Dropped Files', kind: 'place', parent: null, children: [], fixed: true });
    note('place-dropped', 'dropped-note', 'Drop audio files on the browser to browse them');
  }

  // The user's presets under their device (or instrument).
  const RACK_FOLDERS = { drumRack: 'inst-drums', instrumentRack: 'inst-instrumentRack', midiRack: 'mfx-midiRack' };
  const presetFolder = (kind) => RACK_FOLDERS[kind] || (INSTRUMENTS.includes(kind) ? `inst-${kind}` : L.isMidiKind(kind) ? `mfx-${kind}` : `dev-${kind}`);
  function fillPresets() {
    for (const n of [...tree.nodes.values()]) if (n.user && n.kind === 'preset') tree.remove(n.id);
    for (const r of [...userPresets.values()].sort((a, b) => a.name.localeCompare(b.name))) {
      if (!tree.get(presetFolder(r.kind))) continue;
      add({ id: `up-${r.key}`, name: r.name, kind: 'preset', preset: r, user: true, parent: presetFolder(r.kind), tags: `${KIND_NAMES[r.kind]} preset user` });
    }
    index = null;
    fillUser();
  }

  // The User Library: your folders (nested as you made them), each with the presets and clips
  // you put there, then Presets and Clips for the rest. Rows here are second copies of the
  // presets' and clips' own rows (sharing their collections and tags).
  function fillUser() {
    if (!tree.get('user')) return;
    tree.clear('user');
    const placeOf = (rec) => (rec.folder && folders.has(rec.folder) ? `uf-${rec.folder}` : null);
    const addFolders = (parent, under) => {
      for (const f of [...folders.values()].filter((x) => (x.parent || null) === parent).sort((a, b) => a.name.localeCompare(b.name))) {
        add({ id: `uf-${f.key}`, name: f.name, kind: 'folder', folder: f, user: true, parent: under, children: [], unsearchable: true });
        addFolders(f.key, `uf-${f.key}`);
      }
    };
    addFolders(null, 'user');
    add({ id: 'ul-presets', name: 'Presets', kind: 'folder', parent: 'user', children: [], unsearchable: true });
    add({ id: 'ul-clips', name: 'Clips', kind: 'folder', parent: 'user', children: [], unsearchable: true });
    for (const r of [...userPresets.values()].sort((a, b) => a.name.localeCompare(b.name))) {
      add({ id: `ul-p-${r.key}`, markKey: `up-${r.key}`, name: r.name, hint: KIND_NAMES[r.kind], kind: 'preset', preset: r, user: true, parent: placeOf(r) || 'ul-presets', unsearchable: true });
    }
    for (const r of [...userClips.values()].sort((a, b) => a.name.localeCompare(b.name))) {
      add({ id: `ul-c-${r.key}`, markKey: `uc-${r.key}`, name: r.name, hint: r.kind === 'midi' ? 'MIDI clip' : 'Audio clip', kind: 'clip', clip: r, user: true, parent: placeOf(r) || 'ul-clips', unsearchable: true });
    }
    if (!tree.get('ul-presets').children.length) note('ul-presets', 'ul-presets-note', 'Save on a device keeps its settings here');
    if (!tree.get('ul-clips').children.length) note('ul-clips', 'ul-clips-note', 'Save a clip here from the palette (Ctrl+K)');
    index = null;
  }

  // A new folder in the User Library (under `parent`, a folder's key, or at its top).
  async function newFolder(name = 'New Folder', parent = null) {
    const rec = { key: M.newId('uf'), name: String(name).trim().slice(0, 80) || 'New Folder', parent };
    await lib.put('folders', rec);
    folders.set(rec.key, rec);
    fillUser();
    return rec;
  }

  // Puts a user preset or clip (by its row) into a folder of the User Library (null: out).
  async function moveToFolder(n, folderKey) {
    if (!n?.user || n.pack || !['preset', 'clip'].includes(n.kind)) return false;
    const store = n.kind === 'preset' ? 'presets' : 'clips';
    const rec = { ...(n.kind === 'preset' ? n.preset : n.clip), folder: folderKey || undefined };
    if (store === 'presets') {
      const raw = (await lib.all('presets').catch(() => [])).find((x) => x.key === rec.key) || rec;
      await lib.put('presets', { ...raw, folder: rec.folder });
      userPresets.set(rec.key, rec);
    } else {
      await lib.put('clips', rec);
      userClips.set(rec.key, rec);
    }
    fillPresets();
    fillUserClips();
    refresh();
    return true;
  }

  // ---- Packs ----

  // Imports a pack from a .zip's bytes: kept in the library, shown under Packs.
  async function importPack(bytes, fileName = 'Pack.zip') {
    let files, p;
    try {
      files = await readZip(bytes);
      p = packOf(files, fileName.replace(/\.zip$/i, ''));
    } catch (e) { toast(e.message); return null; }
    if (!p.items.length) { toast('Nothing in that .zip Ripple can use: a pack has Presets, Samples and Clips folders'); return null; }
    const rec = { key: M.newId('pk'), name: p.name, author: p.author, files: files.map((f) => ({ name: f.name, bytes: f.bytes })), imported: Date.now() };
    await lib.put('packs', rec).catch(() => {});
    packs.set(rec.key, rec);
    fillPacks();
    backgroundScan(300);
    setOpen(true);
    show(`pk-${rec.key}`);
    toast(`Imported ${p.name}: ${p.items.length} item${p.items.length === 1 ? '' : 's'}${p.skipped ? ` (${p.skipped} files skipped)` : ''}`);
    return rec;
  }

  async function removePack(key) {
    const pk = packs.get(key);
    if (!pk || !confirm(`Remove the pack “${pk.name}” from your library?`)) return;
    await lib.remove('packs', key).catch(() => {});
    packs.delete(key);
    fillPacks();
    refresh();
  }

  function fillPacks() {
    tree.clear('packs');
    for (const pk of [...packs.values()].sort((a, b) => a.name.localeCompare(b.name))) {
      const p = packOf(pk.files, pk.name);
      const top = `pk-${pk.key}`;
      add({ id: top, name: p.name, hint: p.author, kind: 'folder', packKey: pk.key, parent: 'packs', children: [], tags: `pack ${p.name}` });
      const folderOf = (path) => {
        let parent = top;
        path.forEach((seg, i) => {
          const id = `${top}/${path.slice(0, i + 1).join('/')}`;
          if (!tree.get(id)) add({ id, name: seg, kind: 'folder', parent, children: [], unsearchable: true });
          parent = id;
        });
        return parent;
      };
      for (const it of p.items) {
        const parent = folderOf(it.path);
        const id = `${parent}/${it.file || it.name}`;
        const tags = `pack ${p.name} ${it.path.join(' ')}`;
        if (it.type === 'preset') add({ id, name: it.name, hint: KIND_NAMES[it.preset.kind], kind: 'preset', preset: it.preset, pack: true, parent, tags: `${tags} ${KIND_NAMES[it.preset.kind]} preset` });
        else if (it.type === 'sample') add({ id, name: it.name, file: it.file, kind: 'sample', src: { bytes: it.bytes, name: it.file }, pack: true, parent, tags: `${tags} sample` });
        else if (it.clip.kind === 'midi') add({ id, name: it.name, kind: 'clip', clip: it.clip, user: true, pack: true, parent, tags: `${tags} midi clip` });
        else add({ id, name: it.name, kind: 'clip', clip: { ...it.clip, mime: mimeOf(it.file), data: toBase64(it.bytes) }, user: true, pack: true, parent, tags: `${tags} audio clip` });
      }
    }
    if (!packs.size) note('packs', 'packs-note', 'Import a pack (.zip): + Import Pack…, or drop it here');
    index = null;
  }

  // ---- Collections and tags (tags.js) ----

  async function saveMark(key, rec) {
    const m = markOf(rec, key);
    if (isBlank(m)) { marks.delete(key); await lib.remove('tags', key).catch(() => {}); } else { marks.set(key, m); await lib.put('tags', m).catch(() => {}); }
    refresh();
    return m;
  }
  const collect = (n, c) => (n ? saveMark(markKey(n), toggleColor(marks.get(markKey(n)), c)) : null);
  const tagItem = (n, tag) => (n && normTag(tag) ? saveMark(markKey(n), addTag(marks.get(markKey(n)), tag)) : null);
  const untagItem = (n, tag) => (n ? saveMark(markKey(n), removeTag(marks.get(markKey(n)), tag)) : null);
  // The rows a mark key stands for: its own row (the first one that has it).
  function idsMarked() {
    const out = [];
    const seen = new Set();
    for (const [id, n] of tree.nodes) {
      const k = markKey(n);
      if (!marks.has(k) || seen.has(k) || n.kind === 'note') continue;
      seen.add(k);
      out.push(id);
    }
    return out;
  }
  function renderTags() {
    const list = allTags(marks);
    tagBar.replaceChildren();
    tagBar.hidden = !list.length;
    for (const { tag, count } of list.slice(0, 24)) {
      const b = h('button', `br-tag${tagFilter === tag ? ' on' : ''}`, `#${tag}`);
      b.title = `${count} item${count === 1 ? '' : 's'} tagged ${tag}: click to show only them`;
      b.dataset.tag = tag;
      b.onclick = () => { tagFilter = tagFilter === tag ? null : tag; sel = 0; refresh(); };
      tagBar.append(b);
    }
  }

  // ---- Hot-swap ----

  // Hot-swap mode (a device's ⇄): the browser shows that device's presets, and Enter (or a
  // double-click) loads the selected one in its place, until Esc or ⇄ again.
  function hotSwap(target) {
    ctx = null;
    similar = null;
    if (hot && target && hot.lane === target.lane && hot.id === target.id && hot.kind === target.kind) { endHot(); return; }
    hot = target;
    if (!hot) { endHot(); return; }
    hotBar.hidden = false;
    hotBar.textContent = `Hot-Swap: ${hot.name} · Enter loads in its place · Esc ends`;
    setOpen(true);
    const folder = presetFolder(hot.kind);
    open.add(folder);
    if (tree.get(folder)) { show(folder); const kids = tree.get(folder).children.filter((c) => tree.get(c)?.kind === 'preset'); if (kids.length) show(kids[0]); }
    list.focus({ preventScroll: true });
    window.dispatchEvent(new CustomEvent('ripple:hotswap', { detail: hot }));
  }
  function endHot() {
    hot = null;
    const was = ctx;
    ctx = null;
    hotBar.hidden = true;
    if (was) refresh();
    window.dispatchEvent(new CustomEvent('ripple:hotswap', { detail: null }));
  }

  // Loads `n` in the hot-swapped device's place: a preset of the same kind sets its settings
  // (its automation stays); another kind, or a device, takes its place in the chain.
  async function swapIn(n) {
    const t = hot;
    if (!t || !loadable(n)) return false;
    if (t.inst) {
      if ((n.kind === 'preset' && INSTRUMENTS.includes(n.preset.kind)) || n.kind === 'instrument' || (n.kind === 'plugin' && n.plugin.instrument)) return load(n, { type: 'track', lane: t.lane });
      // A Sampler's context: a sample loads into it.
      if (ctx && n.kind === 'sample') return load(n, { type: 'sampler', lane: t.lane });
      toast('Hot-Swap: pick an instrument or one of its presets');
      return false;
    }
    // A plug-in goes into the track's plug-in slots (the device stays).
    if (ctx && n.kind === 'plugin') return loadPlugin(n.plugin, t.lane);
    const kind = n.kind === 'preset' ? n.preset.kind : n.kind === 'device' || (ctx && n.kind === 'midifx') ? n.device : null;
    if (!kind || INSTRUMENTS.includes(kind)) { toast('Hot-Swap: pick an audio effect or one of its presets'); return false; }
    const settings = n.kind === 'preset' ? structuredClone(n.preset.settings) : null;
    if (n.kind === 'preset') await presetSamples(n.preset);
    // An empty slot (a mixer's): the device goes there, and is then the one Enter replaces.
    if (!t.id) {
      const made = await song.command(`Add ${n.name}`, { cmd: 'insertDevice', lane: t.lane, kind, ...(t.index != null ? { index: t.index } : {}), ...(settings ? { settings } : {}) });
      if (!made?.id) { toast(`${n.name} can't go there`); return false; }
      hot = { ...t, id: made.id, kind, name: n.name };
      toast(`${n.name} added`);
      window.dispatchEvent(new CustomEvent('ripple:hotswap', { detail: hot }));
      renderMode();
      return true;
    }
    let id = t.id;
    // As the device is now: the same kind takes the settings; another goes in its place.
    const owner = song.roomId ? L.ownerOf(song.world, song.roomId, t.lane) : null;
    const d = owner && L.findDevice(owner.devices, t.id);
    const index = owner ? owner.devices.findIndex((x) => x.id === t.id) : -1;
    const set = (changes) => ({ cmd: 'setDevice', lane: t.lane, id: t.id, changes });
    const swap = !d ? null : d.kind === kind && kind !== 'rack' && settings ? set({ ...settings, on: d.on }) : index < 0 ? set(settings || {})
      : [{ cmd: 'removeDevice', lane: t.lane, id: t.id }, { cmd: 'insertDevice', lane: t.lane, kind, index, ...(settings ? { settings } : {}) }];
    let done = swap && await song.command(`Hot-Swap ${n.name}`, swap);
    if (Array.isArray(done)) { done = done[1]; id = done?.id ?? id; }
    if (!done) { toast('That device is gone: Hot-Swap ended'); endHot(); return false; }
    hot = { ...t, id, kind, name: n.name };
    if (!ctx) hotBar.textContent = `Hot-Swap: ${hot.name} · Enter loads in its place · Esc ends`;
    renderMode();
    toast(`${n.name} in place of ${t.name}`);
    window.dispatchEvent(new CustomEvent('ripple:hotswap', { detail: hot }));
    return true;
  }

  function fillUserClips() {
    tree.clear('clips-user');
    for (const r of [...userClips.values()].sort((a, b) => a.name.localeCompare(b.name))) {
      add({ id: `uc-${r.key}`, name: r.name, kind: 'clip', user: true, clip: r, parent: 'clips-user', tags: r.kind === 'midi' ? 'midi clip user' : 'audio clip user' });
    }
    if (!userClips.size) note('clips-user', 'uc-note', 'Save a clip here from the palette (Ctrl+K)');
    fillUser();
  }

  // This song's clips and recordings: refreshed while the browser shows.
  let songKey = '';
  function fillSong() {
    const clips = song.clips();
    const bin = song.bin();
    const key = `${clips.map((c) => `${c.id}:${c.name}`).join()}|${bin.map((i) => i.id).join()}`;
    if (key === songKey) return false;
    songKey = key;
    tree.clear('clips-song');
    for (const c of clips.slice().sort((a, b) => a.lane - b.lane || a.at - b.at)) {
      add({ id: `sc-${c.id}`, name: c.name, hint: `Track ${c.lane + 1}`, kind: 'clip', clip: { songClip: c.id, kind: c.midi ? 'midi' : 'audio' }, parent: 'clips-song', tags: c.midi ? 'midi clip' : 'audio clip' });
    }
    if (!clips.length) note('clips-song', 'sc-note', 'No clips yet');
    tree.clear('place-rec');
    for (const item of bin) {
      const take = M.activeTake(item);
      add({ id: `rec-${item.id}`, name: item.text || take?.name || 'Recording', kind: 'sample', src: { media: take?.media, item: item.id }, parent: 'place-rec', tags: 'recording' });
    }
    if (!bin.length) note('place-rec', 'rec-note', 'Recordings from Flowstate that aren\'t on the time scale');
    index = null;
    if (shown) scanSounds();
    return true;
  }

  // Plug-ins (desktop app): read once.
  let plugsRead = false;
  async function fillPlugins() {
    if (plugsRead || !engine.native) return;
    plugsRead = true;
    const found = (await engine.plugins().catch(() => [])).filter((p) => !p.error);
    for (const f of ['inst-vst', 'fx-vst', 'plug-inst', 'plug-fx']) tree.clear(f);
    for (const p of found) {
      const tags = `vst3 plug-in ${p.vendor || ''} ${p.categories || ''}`;
      add({ id: `pl-${p.path}-${p.cid}`, name: p.name, hint: p.vendor, kind: 'plugin', plugin: p, parent: p.instrument ? 'plug-inst' : 'plug-fx', tags });
      add({ id: `pl2-${p.path}-${p.cid}`, name: p.name, hint: p.vendor, kind: 'plugin', plugin: p, parent: p.instrument ? 'inst-vst' : 'fx-vst', unsearchable: true });
    }
    for (const f of ['inst-vst', 'fx-vst', 'plug-inst', 'plug-fx']) if (!tree.get(f).children.length) note(f, `${f}-none`, 'None installed');
    refresh();
  }

  // ---- Places: folders of your own ----

  const fsAccess = typeof window !== 'undefined' && typeof window.showDirectoryPicker === 'function';

  function addPlaceNode(id, name, src, hint = '') {
    // Places go after the browser's own (which stay last).
    const node = add({ id, name, hint, kind: 'place', lazy: true, src, parent: null });
    const fixed = tree.roots.filter((r) => tree.get(r)?.fixed);
    tree.roots = [...tree.roots.filter((r) => !fixed.includes(r)), ...fixed];
    return node;
  }

  async function loadPlaces() {
    if (engine.native) {
      const paths = await engine.places().catch(() => []);
      for (const p of paths) addPlaceNode(`pn-${p}`, p.split(/[\\/]/).filter(Boolean).pop() || p, { path: p }, p);
    } else {
      for (const r of await lib.all('places').catch(() => [])) addPlaceNode(`pf-${r.key}`, r.name, { dir: r.handle, key: r.key });
    }
    refresh();
    scan();
  }

  async function addFolder() {
    if (engine.native) {
      const { path } = await engine.addPlace();
      if (!path) return;
      const n = addPlaceNode(`pn-${path}`, path.split(/[\\/]/).filter(Boolean).pop() || path, { path }, path);
      show(n.id);
      scan();
      return;
    }
    if (!fsAccess) { toast('This browser can\'t open folders: drop files on the browser instead'); return; }
    let handle;
    try { handle = await window.showDirectoryPicker({ id: 'ripple-places', mode: 'read' }); } catch { return; }
    const key = M.newId('pl');
    await lib.put('places', { key, name: handle.name, handle }).catch(() => {});
    const n = addPlaceNode(`pf-${key}`, handle.name, { dir: handle, key });
    show(n.id);
    scan();
  }

  async function removePlace(n) {
    if (!confirm(`Remove “${n.name}” from Places? The folder and its files stay where they are.`)) return;
    if (n.src.path) await engine.removePlace(n.src.path);
    if (n.src.key) await lib.remove('places', n.src.key).catch(() => {});
    tree.remove(n.id);
    index = null;
    if (top === n.id) top = 'instruments';
    refresh();
  }

  // Lists a folder of a place into the tree (once). Resolves when it's there.
  async function fill(n, ask = false) {
    if (!n?.lazy) return;
    if (n.filling) return n.filling;
    n.filling = (async () => {
      const kids = [];
      try {
        if (n.src.path) {
          const sep = n.src.path.includes('\\') ? '\\' : '/';
          for (const e of await engine.listDir(n.src.path)) {
            const path = `${n.src.path.replace(/[\\/]$/, '')}${sep}${e.name}`;
            kids.push(e.dir ? { id: `pn-${path}`, name: e.name, kind: 'folder', lazy: true, src: { path } } : { id: `pn-${path}`, name: stem(e.name), file: e.name, kind: 'sample', src: { native: path } });
          }
        } else if (n.src.dir) {
          const d = n.src.dir;
          if (d.queryPermission && (await d.queryPermission({ mode: 'read' })) !== 'granted') {
            if (!ask || (await d.requestPermission({ mode: 'read' })) !== 'granted') { n.filling = null; return; }
          }
          const found = [];
          for await (const [name, hd] of d.entries()) {
            if (name.startsWith('.')) continue;
            if (hd.kind === 'directory') found.push({ id: `${n.id}/${name}`, name, kind: 'folder', lazy: true, src: { dir: hd } });
            else if (AUDIO.test(name)) found.push({ id: `${n.id}/${name}`, name: stem(name), file: name, kind: 'sample', src: { fs: hd } });
          }
          found.sort((a, b) => (a.kind === 'folder') !== (b.kind === 'folder') ? (a.kind === 'folder' ? -1 : 1) : a.name.localeCompare(b.name));
          kids.push(...found);
        }
      } catch (e) {
        n.error = e.message;
      }
      tree.clear(n.id);
      n.children = [];
      n.lazy = false;
      for (const k of kids) add({ ...k, parent: n.id });
      if (!kids.length) note(n.id, `${n.id}#empty`, n.error ? `Can't read it: ${n.error}` : 'No audio files');
      index = null;
    })();
    return n.filling;
  }

  // Lists every place's folders in the background (for search), a few at a time.
  let scanning = false;
  async function scan() {
    if (scanning) return;
    scanning = true;
    let seen = 0;
    const queue = tree.roots.map((id) => tree.get(id)).filter((n) => n?.kind === 'place' && !n.fixed);
    while (queue.length && seen < MAX_SCAN) {
      const n = queue.shift();
      await fill(n);
      for (const c of n.children || []) {
        seen++;
        const k = tree.get(c);
        if (k?.lazy) queue.push(k);
      }
      await new Promise((r) => setTimeout(r, 0));
    }
    scanning = false;
    if (query) runSearch();
    // Then every sound, analysed in the background (the library keeps each record, so a sound
    // is analysed once): Show Similar and Swap to similar find what is in your Places.
    backgroundScan();
  }
  // Waits for a quiet moment of the page, then queues every sound the browser has.
  function backgroundScan(wait = 2000) {
    const idle = globalThis.requestIdleCallback || ((fn) => setTimeout(fn, 200));
    clearTimeout(scanTimer);
    scanTimer = setTimeout(() => idle(() => { for (const n of items(null, isSound)) analyseNode(n); }, { timeout: 3000 }), wait);
  }

  // ---- What a row is ----

  // The bytes of a sample, with its file name and type.
  async function readSample(n) {
    const s = n.src;
    if (s.factory) return { bytes: soundWav(s.factory), name: `${n.name}.wav`, mime: 'audio/wav' };
    if (s.bytes) return { bytes: s.bytes, name: s.name, mime: mimeOf(s.name) };
    if (s.native) return { bytes: await engine.readFile(s.native), name: n.file, mime: mimeOf(n.file) };
    if (s.fs) { const f = await s.fs.getFile(); return { bytes: new Uint8Array(await f.arrayBuffer()), name: f.name, mime: f.type || mimeOf(f.name) }; }
    if (s.file) return { bytes: new Uint8Array(await s.file.arrayBuffer()), name: s.file.name, mime: s.file.type || mimeOf(s.file.name) };
    if (s.media) { const f = song.files[s.media]; return { bytes: fromBase64(f.data), name: n.name, mime: f.mime }; }
    throw new Error('Nothing to read');
  }
  const loadable = (n) => !!n && ['preset', 'instrument', 'device', 'plugin', 'sample', 'clip'].includes(n.kind);
  const previewable = (n) => n?.kind === 'sample' || (n?.kind === 'clip' && n.clip.kind === 'audio');

  function previewNode(n) {
    if (!preview.state.on) return;
    if (n?.kind === 'sample') { preview.play(n.id, n.name, async () => (await readSample(n)).bytes).catch(() => {}); return; }
    if (n?.kind === 'clip' && n.clip.kind === 'audio') {
      preview.play(n.id, n.name, async () => {
        if (n.user) return fromBase64(n.clip.data);
        const c = song.clips().find((x) => x.id === n.clip.songClip);
        return fromBase64(song.files[c.media].data);
      }).catch(() => {});
    }
  }

  // ---- Loading: where each kind goes ----

  // A sample as a media id in the song (copied in: the song keeps its own copy).
  async function sampleMedia(n) {
    const s = n.src;
    if (s.media) return { media: s.media, name: n.name };
    if (s.factory && s.factory !== 'beat') {
      const id = mediaId(s.factory);
      if (!song.files[id]) await song.addFileAs(id, soundWav(s.factory), 'audio/wav');
      return { media: id, name: n.name };
    }
    const r = await readSample(n);
    return song.addSampleFile(new File([r.bytes], r.name, { type: r.mime }));
  }

  // The factory sounds a preset plays, and a preset's own samples, into the song.
  async function presetSamples(p) {
    for (const [k] of Object.entries(SOUND_NAMES)) {
      const id = mediaId(k);
      if (mediaOf(p.kind, p.settings).includes(id) && !song.files[id]) await song.addFileAs(id, soundWav(k), 'audio/wav');
    }
    for (const [id, f] of Object.entries(p.samples || {})) if (!song.files[id]) song.files[id] = { mime: f.mime, data: f.data };
  }

  async function loadPreset(p, lane) {
    const t = ui.tracks[lane] || (L.isReturnLane(lane) ? song.returns()[lane - L.RETURN_LANE] : null);
    if (!t) return false;
    if (t.group) { toast('A group track plays no instrument or device of its own'); return false; }
    if (t.ret && (INSTRUMENTS.includes(p.kind) || RACK_PRESETS.includes(p.kind))) { toast('A return track plays no instrument'); return false; }
    await presetSamples(p);
    await song.command(`Load ${p.name}`, presetCommand(lane, p));
    toast(`${p.name} on ${t.name}`);
    return true;
  }

  // The lane a drop on the device chain (or Enter on a device) goes to: the return or track shown.
  const chainLane = () => (ui.ret != null && !ui.master ? L.RETURN_LANE + ui.ret : ui.lane);

  // Loads `n` to `target`: { type: 'track', lane, at } | { type: 'pad', lane, pad } |
  // { type: 'sampler', lane } | { type: 'slot', lane, scene } | { type: 'chain', lane }.
  async function load(n, target) {
    if (!loadable(n)) return false;
    // A sample or a clip dropped on the device chain goes to the selected track.
    if (target.type === 'chain' && (n.kind === 'sample' || n.kind === 'clip')) target = { type: 'track', lane: ui.lane };
    try {
      // Into a rack's chain (dropped on its devices): a device, a preset, a built-in instrument
      // or a MIDI effect, where that chain takes it.
      if (target.type === 'chain' && target.into && ['device', 'preset', 'instrument', 'midifx'].includes(n.kind)) {
        if (n.kind === 'preset') await presetSamples(n.preset);
        const kind = n.kind === 'instrument' ? n.inst : n.device;
        const cmd = n.kind === 'preset' ? presetInto(target.lane, n.preset, target.into) : { cmd: 'insertDevice', lane: target.lane, kind, into: target.into };
        const ok = cmd && await song.command(`Add ${n.name}`, cmd);
        if (ok === false || ok === null) toast(`${n.name} can't go in that chain`);
        return true;
      }
      if (n.kind === 'preset') return loadPreset(n.preset, target.lane);
      if (n.kind === 'instrument') {
        const t = ui.tracks[target.lane];
        if (!t || t.group) { toast('Pick a track for the instrument'); return false; }
        await song.command(KIND_NAMES[n.inst], [
          ...(t.plugins.some((x) => x.slot === -1) ? [{ cmd: 'setPlugin', lane: target.lane, slot: -1, plugin: null }] : []),
          { cmd: 'setInstrument', lane: target.lane, kind: n.inst },
        ]);
        return true;
      }
      if (n.kind === 'device') {
        const lane = target.lane;
        const t = L.isReturnLane(lane) ? song.returns()[lane - L.RETURN_LANE] : ui.tracks[lane];
        if (!t) return false;
        await song.command(`Add ${n.name}`, { cmd: 'addDevice', lane, kind: n.device });
        return true;
      }
      if (n.kind === 'midifx') {
        const lane = target.lane;
        const t = ui.tracks[lane];
        if (!t || L.isReturnLane(lane) || t.group) { toast('MIDI effects go on an instrument track'); return false; }
        await song.command(`Add ${n.name}`, [
          ...(t.instrument ? [] : [{ cmd: 'setTrackInstrument', lane, changes: { instrument: L.synthOf(null) } }]),
          n.device === 'midiRack' ? { cmd: 'insertDevice', lane, kind: 'midiRack' } : { cmd: 'addMidiFx', lane, key: n.device },
        ]);
        return true;
      }
      if (n.kind === 'plugin') return loadPlugin(n.plugin, target.lane);
      if (n.kind === 'sample') return loadSample(n, target);
      if (n.kind === 'clip') return loadClip(n, target);
    } catch (e) {
      toast(e.message);
    }
    return false;
  }

  async function loadPlugin(p, lane) {
    if (!engine.native) { toast('VST3 plug-ins play in Ripple Workspace for Windows'); return false; }
    const t = L.isReturnLane(lane) ? song.returns()[lane - L.RETURN_LANE] : ui.tracks[lane];
    if (!t || t.group) return false;
    const plug = { path: p.path, cid: p.cid, name: p.name, instrument: p.instrument };
    if (p.instrument) {
      if (t.ret) { toast('A return track plays no instrument'); return false; }
      await song.command('Add plug-in', [...(t.instrument ? [] : [{ cmd: 'setInstrument', lane, kind: 'synth' }]), { cmd: 'setPlugin', lane, slot: -1, plugin: plug }]);
      return true;
    }
    const slot = Array.from({ length: L.INSERTS }, (_, i) => i).find((i) => !t.plugins.some((x) => x.slot === i));
    if (slot == null) { toast(`${t.name}'s ${L.INSERTS} plug-in slots are full`); return false; }
    await song.command('Add plug-in', { cmd: 'setPlugin', lane, slot, plugin: plug });
    return true;
  }

  async function loadSample(n, target) {
    const t = ui.tracks[target.lane];
    if (target.type === 'pad') {
      const m = await sampleMedia(n);
      await song.command('Load pad', { cmd: 'setPad', lane: target.lane, pad: target.pad, changes: { media: m.media, name: m.name, start: 0, end: 1 } });
      return true;
    }
    if (target.type === 'sampler') {
      const m = await sampleMedia(n);
      await song.command('Load sample', [
        ...(t.instrumentKind !== 'sampler' || !t.instrument ? [{ cmd: 'setInstrument', lane: target.lane, kind: 'sampler' }] : []),
        { cmd: 'setTrackInstrument', lane: target.lane, changes: { sampler: { media: m.media, name: m.name, start: 0, end: 1, loopStart: 0, loopEnd: 1 } } },
      ]);
      return true;
    }
    if (target.type === 'slot') {
      if (t?.instrument || t?.group) { toast('An audio track takes audio clips'); return false; }
      const m = await sampleMedia(n);
      const a = await song.media(m.media);
      const seconds = a?.seconds || 0;
      // It loops its whole length (in beats of the song's tempo).
      const loop = seconds / (60 / song.tempo().bpm);
      await song.command('Add clip to slot', { cmd: 'setSlot', lane: target.lane, scene: target.scene, slot: { kind: 'audio', media: m.media, name: m.name, seconds, loop } });
      return true;
    }
    // A track (or the chain): an instrument track loads it into what it plays (a synth track
    // becomes a Sampler, as Ableton makes a Simpler); an audio track gets a clip.
    if (t?.instrument && !t.plugins.some((x) => x.slot === -1)) {
      if (t.instrumentKind === 'drums') return loadSample(n, { type: 'pad', lane: target.lane, pad: actions.selectedPad(target.lane) });
      return loadSample(n, { type: 'sampler', lane: target.lane });
    }
    const at = target.at ?? actions.position();
    if (n.src.item) {
      await song.command('Place recording', { cmd: 'moveClip', id: n.src.item, at, lane: target.lane });
      actions.selectOnly(n.src.item);
      return true;
    }
    const r = await readSample(n);
    const item = await song.importFile(new File([r.bytes], r.name, { type: r.mime }), target.lane, at);
    if (item?.id) actions.selectOnly(item.id);
    return !!item;
  }

  async function loadClip(n, target) {
    const c = n.clip;
    const tempo = song.tempo();
    const beat = 60 / tempo.bpm;
    const t = ui.tracks[target.lane];
    if (target.type === 'pad' || target.type === 'sampler') {
      if (c.kind !== 'audio') return false;
      if (n.user) return loadSample({ name: n.name, src: { file: new File([fromBase64(c.data)], `${n.name}.wav`, { type: c.mime }) } }, target);
      const k = song.clips().find((x) => x.id === c.songClip);
      if (!k) return false;
      return loadSample({ name: k.name, src: { media: k.media } }, target);
    }
    if (target.type === 'slot') {
      if (n.user && c.kind === 'midi') {
        const x = { kind: 'midi', name: c.name, notes: c.notes, loop: c.loop };
        if (!L.fitsTrack(t, x)) { toast('An instrument track takes MIDI clips'); return false; }
        await song.command('Add clip to slot', { cmd: 'setSlot', lane: target.lane, scene: target.scene, slot: x });
        return true;
      }
      if (n.user) return loadSample({ name: n.name, src: { file: new File([fromBase64(c.data)], `${n.name}.wav`, { type: c.mime }) } }, target);
      return actions.dropClip(c.songClip, target.lane, target.scene);
    }
    const lane = target.lane;
    const at = target.at ?? actions.position();
    if (c.kind === 'midi') {
      const made = await change('Add MIDI clip', (w, r) => {
        if (!L.tracksOf(w, r)[lane]?.instrument) song.rust({ cmd: 'setTrackInstrument', lane, changes: { instrument: L.synthOf(null) } });
        if (n.user) return L.addMidiClip(w, r, { lane, at, len: c.loop * beat, name: c.name, notes: c.notes });
        return L.copyClip(w, c.songClip, { at, lane });
      });
      if (made?.id) actions.selectOnly(made.id);
      return !!made;
    }
    if (n.user) return loadSample({ name: n.name, file: `${n.name}.wav`, src: { file: new File([fromBase64(c.data)], `${n.name}.wav`, { type: c.mime }) } }, { type: 'track', lane, at });
    const made = await song.command('Copy clip', { cmd: 'copyClip', id: c.songClip, at, lane });
    if (made?.id) actions.selectOnly(made.id);
    return !!made;
  }

  // Enter: the selected track at the playhead; in the Session View, the selected slot; a device
  // or a plug-in, the chain shown.
  function defaultTarget(n) {
    if (['device', 'plugin'].includes(n.kind) || (n.kind === 'preset' && !INSTRUMENTS.includes(n.preset.kind))) return { type: 'chain', lane: chainLane() };
    const slot = actions.sessionSlot();
    if (slot && (n.kind === 'sample' || n.kind === 'clip')) return { type: 'slot', ...slot };
    return { type: 'track', lane: ui.lane, at: actions.position() };
  }

  // ---- Saving presets and clips ----

  // Saves a track's device or instrument as a user preset and shows it, named, ready to rename.
  async function savePreset(kind, lane = chainLane(), deviceId = null) {
    const t = lane === L.MASTER_LANE ? L.masterOf(song.room) : L.isReturnLane(lane) ? song.returns()[lane - L.RETURN_LANE] : ui.tracks[lane];
    if (!t) return null;
    const n = [...userPresets.values()].filter((r) => r.kind === kind).length + 1;
    let p;
    try { p = capture(t, kind, `${KIND_NAMES[kind]} ${n}`, song.files, deviceId); } catch (e) { toast(e.message); return null; }
    const rec = { key: M.newId('p'), ...p, saved: Date.now() };
    await lib.put('presets', rec);
    userPresets.set(rec.key, rec);
    fillPresets();
    const id = `up-${rec.key}`;
    setOpen(true);
    show(id);
    startRename(id);
    return rec;
  }

  async function saveClip(clipId) {
    const x = L.slotFromClip(song.world, clipId);
    if (!x) { toast('Select a clip to save'); return null; }
    const rec = { key: M.newId('uc'), kind: x.kind, name: x.name, saved: Date.now() };
    if (x.kind === 'midi') Object.assign(rec, { notes: x.notes, loop: x.loop });
    else {
      // The part of the recording the clip plays, as the project format (48 kHz float WAV).
      const a = await song.media(x.media);
      if (!a) { toast('That clip\'s audio isn\'t loaded'); return null; }
      const from = Math.floor(x.offset * a.buffer.sampleRate), to = Math.min(a.buffer.length, Math.ceil((x.offset + x.len) * a.buffer.sampleRate));
      const l = a.buffer.getChannelData(0).slice(from, to);
      const r = a.buffer.numberOfChannels > 1 ? a.buffer.getChannelData(1).slice(from, to) : null;
      Object.assign(rec, { mime: 'audio/wav', data: toBase64(wavFloat32(l, r)), seconds: (to - from) / a.buffer.sampleRate });
    }
    await lib.put('clips', rec);
    userClips.set(rec.key, rec);
    fillUserClips();
    setOpen(true);
    show(`uc-${rec.key}`);
    toast(`Saved ${rec.name} to User Clips`);
    return rec;
  }


  // ---- Sounds analysed: Show Similar and the tag filters ----

  let simIndex = null; // { idx, ids: Map key → row id } over the sounds analysed (rebuilt when stale)
  let soonTimer = null;
  const refreshSoon = () => { if (!soonTimer) soonTimer = setTimeout(() => { soonTimer = null; refresh(); }, 150); };
  // The background analysis's progress, in the browser's foot: a bar and "Analysing 37 of 200".
  const scanBox = $('.br-scan'), scanBar = scanBox.querySelector('b'), scanText = scanBox.querySelector('small');
  let scanShown = 0;
  function showScan({ done, total }) {
    const busy = total > 0 && done < total;
    scanBox.hidden = !busy;
    if (!busy) return;
    // The text changes at most every 100 ms (a batch of small files goes quickly).
    const t = performance.now();
    if (t - scanShown < 100 && done > 1) return;
    scanShown = t;
    scanBar.style.width = `${Math.round((100 * done) / total)}%`;
    scanText.textContent = `Analysing ${done} of ${total}`;
    if (similar) renderMode();
  }
  const scanner = createScanner({
    lib,
    onProgress: showScan,
    onUpdate: () => {
      simIndex = null;
      if (!shown) return;
      if (similar || picked.size || filtersShown || query.includes('#')) refreshSoon();
      else paint(true);
    },
  });

  const isSound = (n) => n?.kind === 'sample' || (n?.kind === 'clip' && n.clip?.kind === 'audio');
  const isMidiClip = (n) => n?.kind === 'clip' && n.clip?.kind === 'midi';
  const similarable = (n) => isSound(n) || isMidiClip(n) || n?.kind === 'preset';
  // A sound's key in the scanner: its row's (a song's clip with what it plays, so a clip that
  // was trimmed or given other audio is analysed afresh).
  function featKey(n) {
    if (n.clip?.songClip) {
      const x = L.slotFromClip(song.world, n.clip.songClip);
      return x?.media ? `sc-${n.clip.songClip}@${x.media}:${x.offset.toFixed(3)}:${x.len.toFixed(3)}` : null;
    }
    return markKey(n);
  }
  // What stays where it is is kept in the library; dropped files and this song's in memory.
  const keeps = (n) => !(n.id.startsWith('drop-') || n.id.startsWith('rec-') || n.clip?.songClip);
  function readerOf(n) {
    return async () => {
      if (n.clip?.songClip) {
        const x = L.slotFromClip(song.world, n.clip.songClip);
        const a = x && (await song.media(x.media));
        if (!a) throw new Error('not loaded');
        return fromBuffer(a.buffer, x.offset, x.len);
      }
      if (n.src?.media) {
        const a = await song.media(n.src.media);
        if (!a) throw new Error('not loaded');
        return fromBuffer(a.buffer);
      }
      if (n.kind === 'clip') return decodeBytes(fromBase64(n.clip.data));
      // A factory sound is made (and analysed) in the worker: the page makes none of it.
      if (n.src?.factory) return { factory: n.src.factory };
      return decodeBytes((await readSample(n)).bytes);
    };
  }
  // Analyses a sound's row: `first`, ahead of the rest (resolves with its record).
  function analyseNode(n, first = false) {
    const key = featKey(n);
    if (!key) return Promise.resolve(null);
    if (first) return scanner.want(key, readerOf(n), { first: true, persist: keeps(n) });
    scanner.add(key, readerOf(n), keeps(n));
    return null;
  }
  // The loadable rows, one per item (a User Library copy is its item's row): every one, or
  // those under `under`.
  function items(under = null, test = loadable) {
    const out = [], seen = new Set();
    const list = under == null ? tree.nodes.values() : tree.all(under).map((r) => tree.get(r.id));
    for (const n of list) {
      if (!n || n.unsearchable || n.kind === 'note' || !test(n)) continue;
      const k = markKey(n);
      if (seen.has(k)) continue;
      seen.add(k);
      out.push(n);
    }
    return out;
  }
  // Every sound in the browser, analysed in the background (soon after the browser opens).
  let scanTimer = null;
  function scanSounds(now = false) {
    clearTimeout(scanTimer);
    scanTimer = setTimeout(() => { for (const n of items(null, isSound)) analyseNode(n); }, now ? 0 : 1500);
  }

  // The tags the browser gives a row: a preset's character (presets.js), a sound's type and form
  // (similar.js); and with the person's own, every tag it has.
  const presetTagsOf = new WeakMap();
  function autoTags(n) {
    if (!n) return [];
    if (n.kind === 'preset') {
      if (!presetTagsOf.has(n.preset)) presetTagsOf.set(n.preset, presetCharacter(n.preset));
      return presetTagsOf.get(n.preset);
    }
    if (isSound(n)) {
      const k = featKey(n);
      const r = k && scanner.get(k);
      return r ? soundTags(r) : [];
    }
    return [];
  }
  const tagsOf = (n) => [...(marks.get(markKey(n))?.tags || []), ...autoTags(n)];

  // Show Similar: the row, then the items most like it (a sound by its features, a preset by its
  // settings and character, a MIDI clip by its notes).
  async function showSimilar(id) {
    if (!tree.get(id) && id?.startsWith('sc-')) fillSong();
    const n = tree.get(id);
    if (!similarable(n)) { toast('Show Similar works on samples, presets and clips'); return []; }
    if (hot) endHot();
    similar = { id, name: n.name };
    if (query) { query = ''; input.value = ''; }
    sel = 0;
    setOpen(true);
    refresh();
    if (isSound(n)) {
      scanSounds(true);
      await analyseNode(n, true);
      if (similar?.id !== id) return rows.map((r) => r.id);
      refresh();
    }
    list.focus({ preventScroll: true });
    return rows.map((r) => r.id);
  }
  function endSimilar() { similar = null; sel = 0; refresh(); }
  function similarRows() {
    const n = tree.get(similar.id);
    if (!n) return [];
    let near = [];
    if (isSound(n)) {
      const key = featKey(n);
      if (!scanner.has(key)) return [{ id: n.id, depth: 0, hit: true }];
      if (!simIndex) {
        const entries = [], ids = new Map();
        for (const x of items(null, isSound)) {
          const k = featKey(x);
          const r = k && scanner.get(k);
          if (!r || r.silent || ids.has(k)) continue;
          ids.set(k, x.id);
          entries.push({ key: k, vec: embed(r) });
        }
        if (!ids.has(key)) { ids.set(key, n.id); entries.push({ key, vec: embed(scanner.get(key)) }); }
        simIndex = { idx: createIndex(entries), ids };
      }
      near = simIndex.idx.nearest(key, 60).map((r) => simIndex.ids.get(r.key));
    } else if (n.kind === 'preset') {
      const all = items(null, (x) => x.kind === 'preset').map((x) => ({ key: x.id, kind: x.preset.kind, settings: x.preset.settings, tags: tagsOf(x) }));
      const me = all.find((x) => x.key === n.id) || { key: n.id, kind: n.preset.kind, settings: n.preset.settings, tags: tagsOf(n) };
      near = similarPresets(me, all, 60).map((r) => r.key);
    } else {
      const notesOf = (x) => (x.clip.songClip ? L.slotFromClip(song.world, x.clip.songClip) : x.clip) || { notes: [], loop: 4 };
      const entries = items(null, isMidiClip).map((x) => { const c = notesOf(x); return { key: x.id, vec: midiVector(c.notes, c.loop) }; });
      if (!entries.some((e) => e.key === n.id)) { const c = notesOf(n); entries.push({ key: n.id, vec: midiVector(c.notes, c.loop) }); }
      near = createIndex(entries).nearest(n.id, 60).map((r) => r.key);
    }
    return [n.id, ...near].filter((x) => x && tree.get(x)).map((x) => ({ id: x, depth: 0, hit: true }));
  }

  // The tag filters: groups of tags (Type, Form, Character) under the search; each shows how
  // many of the items in view it would leave.
  function renderFilters(base) {
    filterBtn.classList.toggle('on', filtersShown || picked.size > 0);
    filterBtn.textContent = picked.size ? `Filters (${picked.size})` : 'Filters';
    filterBox.hidden = !filtersShown || !!ctx || !!similar;
    if (filterBox.hidden) return;
    // The items in view before the filters: a search's, a collection's, or the category's.
    const scope = (query || tagFilter || top.startsWith('col-') || picked.size ? base.map((r) => tree.get(r.id)) : items(top)).filter(Boolean);
    const counts = filterCounts(scope.map(tagsOf), picked);
    filterBox.replaceChildren();
    for (const g of TAG_GROUPS) {
      const line = h('div', 'br-fgroup');
      line.append(h('span', 'br-fname', g.name));
      for (const t of g.tags) {
        const n = counts.get(t) || 0;
        const b = h('button', `br-ftag${picked.has(t) ? ' on' : ''}${n || picked.has(t) ? '' : ' none'}`);
        b.append(document.createTextNode(t), h('small', null, n ? String(n) : ''));
        b.dataset.tag = t;
        b.title = `${t}: ${n} item${n === 1 ? '' : 's'} here (any picked tag of a group; every group)`;
        b.onclick = () => { if (picked.has(t)) picked.delete(t); else picked.add(t); sel = 0; scanSounds(true); refresh(); };
        line.append(b);
      }
      filterBox.append(line);
    }
    if (picked.size) {
      const c = h('button', 'br-ftag br-fclear', 'Clear');
      c.onclick = () => { picked.clear(); sel = 0; refresh(); };
      filterBox.append(c);
    }
  }
  filterBtn.onclick = () => { filtersShown = !filtersShown; if (filtersShown) scanSounds(true); refresh(); };

  // ---- Contextual Browsing (contextual.js) ----

  // Opens the browser on what fits `target` (a device's title, a mixer slot): Enter loads the
  // row there, in the device's place (as hot-swap does) or into the empty slot.
  function contextual(target) {
    if (!target) { endHot(); return []; }
    similar = null;
    ctx = contextOf(target);
    const name = target.name || (target.kind ? KIND_NAMES[target.kind] || target.kind : 'Empty slot');
    hot = { lane: target.lane, id: target.id ?? null, kind: target.kind ?? null, inst: !!target.inst, name, index: target.index ?? null };
    hotBar.hidden = true;
    if (query) { query = ''; input.value = ''; }
    setOpen(true);
    refresh();
    // The row of what is there (the device, or its first preset) is picked.
    const here = rows.findIndex((r) => r.rank === 0);
    select(Math.max(0, here), false);
    list.focus({ preventScroll: true });
    window.dispatchEvent(new CustomEvent('ripple:hotswap', { detail: hot }));
    return rows.map((r) => r.id);
  }
  window.addEventListener(CONTEXT_EVENT, (e) => contextual(e.detail));

  // The bar over the list in Show Similar and Contextual Browsing.
  function renderMode() {
    if (ctx) {
      const track = L.isReturnLane(hot?.lane) ? song.returns()[hot.lane - L.RETURN_LANE]?.name : hot?.lane === L.MASTER_LANE ? 'Master' : ui.tracks[hot?.lane]?.name;
      modeBar.textContent = `${hot?.id || hot?.inst ? `In place of ${hot.name}` : 'Into the empty slot'}${track ? ` on ${track}` : ''} · ↑↓ pick · ←→ kind · Enter loads · Esc ends`;
      modeBar.hidden = false;
    } else if (similar) {
      const n = tree.get(similar.id);
      const left = isSound(n) && scanner.backlog ? ` · analysing ${scanner.backlog} more` : '';
      modeBar.textContent = `≈ Similar to ${similar.name}${left} · Esc ends`;
      modeBar.hidden = false;
    } else modeBar.hidden = true;
  }

  // ---- Showing it ----

  function setOpen(on = !shown) {
    if (on === shown) return;
    shown = on;
    root.hidden = !on;
    document.body.classList.toggle('browser-open', on);
    window.dispatchEvent(new CustomEvent('ripple:browser', { detail: on }));
    if (on) {
      fillSong();
      fillPlugins();
      refresh();
      scanSounds();
    } else {
      similar = null;
      preview.stop();
      if (hot) endHot();
      closeMenu();
      if (root.contains(document.activeElement)) document.activeElement.blur();
    }
  }

  // Shows a node: its category, its folders open, selected and scrolled to.
  async function show(id) {
    const path = tree.path(id);
    if (!path.length) { top = id; await fill(tree.get(id), true); }
    else {
      top = path[0].id;
      for (const p of path.slice(1)) open.add(p.id);
    }
    if (query) { query = ''; input.value = ''; }
    refresh();
    const i = rows.findIndex((r) => r.id === id);
    if (i >= 0) select(i, false);
  }

  function renderCats() {
    cats.replaceChildren();
    let placesShown = false;
    for (const id of tree.roots) {
      const n = tree.get(id);
      if (n.kind === 'place' && !placesShown) {
        placesShown = true;
        cats.append(h('div', 'br-cat-head', 'Places'));
      }
      const b = h('button', `br-cat${top === id && !query ? ' on' : ''}`, n.name);
      b.dataset.cat = id;
      b.title = n.hint || n.name;
      b.onclick = async () => {
        top = id;
        if (query) { query = ''; input.value = ''; }
        sel = 0;
        if (n.lazy) await fill(n, true);
        refresh();
      };
      if (n.kind === 'place' && !n.fixed) b.oncontextmenu = (e) => { e.preventDefault(); removePlace(n); };
      cats.append(b);
    }
    if (!placesShown) cats.append(h('div', 'br-cat-head', 'Places'));
    // Collections: the coloured ones, each the items you put in it (keys 1 to 7 on a row).
    cats.append(h('div', 'br-cat-head', 'Collections'));
    for (const c of COLLECTIONS) {
      const n = [...marks.values()].filter((m) => m.colors.includes(c.n)).length;
      const b = h('button', `br-cat br-col${top === `col-${c.n}` && !query ? ' on' : ''}`);
      b.append(h('i', 'br-dot'), document.createTextNode(c.name), h('small', null, n ? String(n) : ''));
      b.style.setProperty('--dot', c.color);
      b.dataset.cat = `col-${c.n}`;
      b.title = `${c.name}: select a row and press ${c.n} to put it here (0 takes it out of every collection)`;
      b.onclick = () => { top = `col-${c.n}`; if (query) { query = ''; input.value = ''; } sel = 0; refresh(); };
      cats.append(b);
    }
    if (engine.native || fsAccess) {
      const a = h('button', 'br-cat br-add', '+ Add Folder…');
      a.title = 'Add a folder of samples to Places (right-click a place to remove it)';
      a.onclick = () => addFolder();
      cats.append(a);
    }
    const ip = h('button', 'br-cat br-add br-import', '+ Import Pack…');
    ip.title = 'Import a pack: a .zip of a folder with Presets, Samples and Clips';
    ip.onclick = () => packInput.click();
    cats.append(ip);
  }

  // Search: its words through the index, its #tags (and the tag bar's) through the marks.
  function runSearch() {
    const q = parseQuery(query);
    const tags = [...q.tags, ...(tagFilter ? [tagFilter] : [])];
    // The person's own tags (the browser's own are the Filters panel's).
    const ok = (id) => matches(marks.get(markKey(tree.get(id))), { tags });
    if (!q.text) { rows = idsMarked().filter(ok).map((id) => ({ id, depth: 0, hit: true })); return; }
    if (!index) index = buildIndex(tree);
    // What fits the selected track ranks first (kits and instruments for an empty Drum Rack).
    const fit = selectionFit(ui.tracks[ui.lane]);
    const bias = fit ? (id) => fitPenalty(tree.get(id), fit) : null;
    rows = search(index, q.text, 2000, bias).filter((id) => !tags.length || ok(id)).map((id) => ({ id, depth: 0, hit: true }));
  }

  // Rebuilds the rows (and the categories) and paints the window of them in view.
  function refresh() {
    if (!shown) return;
    if (ctx) rows = contextRows(tree.all().map((r) => tree.get(r.id)), ctx).map((r) => ({ ...r, depth: 0, hit: true }));
    else if (similar) rows = similarRows();
    else if (query || tagFilter) runSearch();
    else if (top.startsWith('col-')) rows = idsMarked().filter((id) => matches(marks.get(markKey(tree.get(id))), { color: Number(top.slice(4)) })).map((id) => ({ id, depth: 0, hit: true }));
    else if (picked.size) rows = items(top).map((n) => ({ id: n.id, depth: 0, hit: true }));
    else rows = visibleRows(tree, top, open);
    const before = rows;
    if (picked.size && !ctx && !similar) rows = rows.filter((r) => passesFilters(tagsOf(tree.get(r.id)), picked));
    renderTags();
    renderFilters(before);
    renderMode();
    sel = Math.max(0, Math.min(sel, rows.length - 1));
    renderCats();
    spacer.style.height = `${rows.length * ROW_H}px`;
    paint(true);
  }

  // The row elements: only those in view (and a few either side), reused as the list scrolls.
  const pool = [];
  let painted = '';
  function paint(force = false) {
    const [first, last] = windowOf(rows.length, ROW_H, list.scrollTop, list.clientHeight || 600);
    const key = `${first}:${last}:${sel}:${rows.length}`;
    if (!force && key === painted) return;
    painted = key;
    let k = 0;
    for (let i = first; i < last; i++, k++) {
      const r = rows[i];
      const n = tree.get(r.id);
      let el = pool[k];
      if (!el) {
        el = h('div', 'br-row');
        el.append(h('span', 'br-tw'), h('span', 'br-ic'), h('span', 'br-name'), h('span', 'br-hint'), h('span', 'br-marks'));
        el.addEventListener('contextmenu', rowMenu);
        el.setAttribute('role', 'treeitem');
        el.addEventListener('pointerdown', rowDown);
        el.addEventListener('dblclick', rowDouble);
        el.addEventListener('dragstart', rowDrag);
        pool[k] = el;
        list.append(el);
      }
      el.hidden = false;
      el.dataset.index = i;
      el.dataset.id = r.id;
      el.style.transform = `translateY(${i * ROW_H}px)`;
      el.style.paddingLeft = `${8 + r.depth * 14}px`;
      const folder = isFolder(n) && !r.hit;
      el.className = `br-row k-${n.kind}${i === sel ? ' sel' : ''}${n.user ? ' user' : ''}${loadable(n) ? '' : ' inert'}`;
      el.draggable = loadable(n);
      el.setAttribute('aria-selected', String(i === sel));
      if (folder) el.setAttribute('aria-expanded', String(open.has(r.id))); else el.removeAttribute('aria-expanded');
      const [tw, , name, hint] = el.children;
      tw.textContent = folder ? (open.has(r.id) ? '▾' : '▸') : '';
      if (renaming?.id !== r.id || name.firstChild !== renaming.input) name.textContent = n.name;
      hint.textContent = r.hit ? tree.path(r.id).map((p) => p.name).join(' › ') : n.hint || '';
      // The name takes the width first (lite.css); the whole of both shows on hover.
      el.title = hint.textContent ? `${n.name} · ${hint.textContent}` : n.name;
      const m = marks.get(markKey(n));
      const dots = el.children[4];
      dots.replaceChildren(...(m?.colors || []).map((c) => { const i = h('i', 'br-dot'); i.style.setProperty('--dot', COLLECTIONS[c - 1].color); return i; }));
      const auto = autoTags(n);
      dots.title = [...(m?.tags || []).map((t) => `#${t}`), ...auto].join(' ');
      if (m?.tags.length) dots.append(h('small', 'br-tagged', `#${m.tags[0]}${m.tags.length > 1 ? ` +${m.tags.length - 1}` : ''}`));
      // The sound's type (or a preset's), as the browser heard or read it.
      const kind = auto.find((t) => groupOf(t) === 'type');
      if (kind) dots.append(h('small', 'br-auto', kind));
      if (r.rank === 0 && ctx) el.classList.add('ctx-here');
    }
    for (; k < pool.length; k++) { pool[k].hidden = true; delete pool[k].dataset.id; }
  }
  list.addEventListener('scroll', () => requestAnimationFrame(() => paint()), { passive: true });
  new ResizeObserver(() => { if (shown) paint(true); }).observe(list);

  const selected = () => tree.get(rows[sel]?.id);

  function select(i, play = true) {
    if (!rows.length) return;
    sel = Math.max(0, Math.min(rows.length - 1, i));
    const st = scrollTo(sel, ROW_H, list.scrollTop, list.clientHeight || 600);
    if (st !== list.scrollTop) list.scrollTop = st;
    paint(true);
    if (play) { const n = selected(); if (previewable(n)) previewNode(n); }
  }

  async function toggleFolder(n, on = !open.has(n.id)) {
    if (on) {
      open.add(n.id);
      if (n.lazy) { refresh(); await fill(n, true); }
    } else open.delete(n.id);
    refresh();
  }

  function rowDown(e) {
    const i = Number(e.currentTarget.dataset.index);
    const n = tree.get(rows[i]?.id);
    if (!n || renaming?.id === n.id) return;
    list.focus({ preventScroll: true });
    if (e.target.classList.contains('br-tw') && isFolder(n)) { sel = i; toggleFolder(n); return; }
    select(i);
  }
  function rowDouble(e) {
    const n = tree.get(rows[Number(e.currentTarget.dataset.index)]?.id);
    if (!n) return;
    if (hot && loadable(n)) swapIn(n);
    else if (loadable(n)) load(n, defaultTarget(n));
    else if (isFolder(n)) toggleFolder(n);
  }
  function rowDrag(e) {
    const n = tree.get(e.currentTarget.dataset.id);
    if (!loadable(n)) { e.preventDefault(); return; }
    e.dataTransfer.setData(DRAG_TYPE, n.id);
    e.dataTransfer.effectAllowed = 'copy';
    dragging = n;
  }
  let dragging = null;
  eachDoc((doc) => doc.addEventListener('dragend', () => { dragging = null; }));

  // ---- Renaming and deleting your own ----

  function startRename(id) {
    const i = rows.findIndex((r) => r.id === id);
    const n = tree.get(id);
    if (i < 0 || !n?.user || n.pack) return;
    select(i, false);
    const el = pool.find((p) => p.dataset.id === id && !p.hidden);
    if (!el) return;
    const inp = h('input', 'br-rename');
    inp.value = n.name;
    renaming = { id, input: inp };
    el.children[2].replaceChildren(inp);
    inp.focus();
    inp.select();
    const done = async (keep) => {
      inp.onblur = null;
      renaming = null;
      const name = inp.value.trim().slice(0, 80);
      if (keep && name && name !== n.name && n.kind === 'folder' && n.folder) {
        const rec = { ...n.folder, name };
        await lib.put('folders', rec);
        folders.set(rec.key, rec);
        fillUser();
      } else if (keep && name && name !== n.name) {
        const store = n.kind === 'preset' ? 'presets' : 'clips';
        const rec = { ...(n.kind === 'preset' ? n.preset : n.clip), name };
        await lib.put(store, rec);
        (store === 'presets' ? userPresets : userClips).set(rec.key, rec);
        if (store === 'presets') fillPresets(); else fillUserClips();
      }
      refresh();
      list.focus({ preventScroll: true });
    };
    inp.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Enter') done(true); if (e.key === 'Escape') done(false); };
    inp.onpointerdown = (e) => e.stopPropagation();
    inp.onblur = () => done(true);
  }

  async function deleteSelected() {
    const n = selected();
    if (n?.kind === 'place' && !n.fixed) return removePlace(n);
    if (n?.packKey) return removePack(n.packKey);
    if (n?.folder) {
      if (!confirm(`Delete the folder “${n.name}”? What's in it goes back to Presets and Clips.`)) return;
      const gone = new Set([n.folder.key]);
      for (let grew = true; grew;) { grew = false; for (const f of folders.values()) if (f.parent && gone.has(f.parent) && !gone.has(f.key)) { gone.add(f.key); grew = true; } }
      for (const k of gone) { folders.delete(k); await lib.remove('folders', k).catch(() => {}); }
      fillUser();
      refresh();
      return;
    }
    if (!n?.user || n.pack) return;
    if (!confirm(`Delete “${n.name}” from your library?`)) return;
    if (n.kind === 'preset') { await lib.remove('presets', n.preset.key); userPresets.delete(n.preset.key); fillPresets(); }
    else { await lib.remove('clips', n.clip.key); userClips.delete(n.clip.key); fillUserClips(); }
    refresh();
  }

  // ---- A row's menu (right-click): collections, tags, folders ----

  let menu = null;
  function closeMenu() { menu?.remove(); menu = null; }
  eachDoc((doc) => doc.defaultView.addEventListener('pointerdown', (e) => { if (menu && !menu.contains(e.target)) closeMenu(); }, true));
  function rowMenu(e) {
    e.preventDefault();
    const i = Number(e.currentTarget.dataset.index);
    const n = tree.get(rows[i]?.id);
    if (!n || n.kind === 'note') return;
    select(i, false);
    closeMenu();
    menu = h('div', 'br-menu');
    const item = (text, fn, cls = '') => { const b = h('button', `br-mi ${cls}`, text); b.onclick = () => { closeMenu(); fn(); }; menu.append(b); return b; };
    const m = marks.get(markKey(n));
    const cols = h('div', 'br-mcols');
    for (const c of COLLECTIONS) {
      const b = h('button', `br-mcol${m?.colors.includes(c.n) ? ' on' : ''}`);
      b.style.setProperty('--dot', c.color);
      b.title = `${c.name} (${c.n})`;
      b.onclick = () => { closeMenu(); collect(n, c.n); };
      cols.append(b);
    }
    menu.append(cols);
    if (similarable(n)) item('Show Similar (S)', () => showSimilar(n.id));
    item('Add Tag… (T)', () => startTag(n.id));
    for (const t of m?.tags || []) item(`Remove #${t}`, () => untagItem(n, t), 'sub');
    if (n.id === 'user' || n.folder) item('New Folder', async () => { const f = await newFolder('New Folder', n.folder?.key || null); show(`uf-${f.key}`); startRename(`uf-${f.key}`); });
    if (n.user && !n.pack && ['preset', 'clip'].includes(n.kind)) {
      for (const f of [...folders.values()].sort((a, b) => a.name.localeCompare(b.name))) item(`Move to ${f.name}`, () => moveToFolder(n, f.key), 'sub');
      if ((n.kind === 'preset' ? n.preset : n.clip).folder) item('Move out of its folder', () => moveToFolder(n, null), 'sub');
      if (!folders.size) item('Move to a New Folder', async () => { const f = await newFolder(); await moveToFolder(n, f.key); }, 'sub');
    }
    if (n.packKey) item('Remove Pack', () => removePack(n.packKey));
    const r = e.currentTarget.getBoundingClientRect(), pr = root.getBoundingClientRect();
    menu.style.top = `${r.bottom - pr.top}px`;
    menu.style.left = `${Math.min(e.clientX - pr.left, pr.width - 180)}px`;
    root.append(menu);
  }

  // Tags the row `id`: a small field in its place (Enter adds, Esc leaves).
  function startTag(id) {
    const i = rows.findIndex((r) => r.id === id);
    const n = tree.get(id);
    if (i < 0 || !n) return;
    select(i, false);
    const el = pool.find((p) => p.dataset.id === id && !p.hidden);
    if (!el) return;
    const inp = h('input', 'br-rename');
    inp.placeholder = 'tag';
    renaming = { id, input: inp };
    el.children[2].replaceChildren(inp);
    inp.focus();
    const done = async (keep) => {
      inp.onblur = null;
      renaming = null;
      if (keep && normTag(inp.value)) await tagItem(n, inp.value);
      refresh();
      list.focus({ preventScroll: true });
    };
    inp.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Enter') done(true); if (e.key === 'Escape') done(false); };
    inp.onpointerdown = (e) => e.stopPropagation();
    inp.onblur = () => done(true);
  }

  // ---- Keys ----

  // The list's keys while it has the focus; true if it took the key.
  function key(e) {
    if (!shown || document.activeElement !== list) return false;
    if (e.ctrlKey || e.metaKey || e.altKey) {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'r') { const n = selected(); if (n?.user) startRename(n.id); return true; }
      return false;
    }
    const n = selected();
    if (e.key === 'Enter') { if (hot && loadable(n)) swapIn(n); else if (loadable(n)) load(n, defaultTarget(n)); else if (isFolder(n)) toggleFolder(n); return true; }
    if (e.key === 'Escape') { if (hot) { endHot(); return true; } if (similar) { endSimilar(); return true; } preview.stop(); showNow(); list.blur(); return true; }
    // Contextual Browsing: ← → jump to the previous or next kind.
    if (ctx && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) { select(stepGroup(rows, sel, e.key === 'ArrowRight' ? 1 : -1)); return true; }
    if (e.key.toLowerCase() === 's' && similarable(n)) { showSimilar(n.id); return true; }
    // Collections: 1 to 7 put the row in one (or take it out), 0 out of all; T tags it.
    if (/^[0-7]$/.test(e.key) && n && n.kind !== 'note' && n.kind !== 'cat') { collect(n, Number(e.key)); return true; }
    if (e.key.toLowerCase() === 't' && n && n.kind !== 'note') { startTag(n.id); return true; }
    if (e.key === 'Delete' || e.key === 'Backspace') { deleteSelected(); return true; }
    if (e.key === 'F2') { if (n?.user) startRename(n.id); return true; }
    const move = navigate(tree, rows, sel, e.key, open);
    if (!move) return false;
    if (move.open) { sel = move.index; toggleFolder(tree.get(move.open), true); return true; }
    if (move.close) { sel = move.index; toggleFolder(tree.get(move.close), false); return true; }
    if (move.index !== sel) select(move.index);
    return true;
  }

  input.addEventListener('input', () => { query = input.value; sel = 0; list.scrollTop = 0; refresh(); });
  input.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if ((e.ctrlKey || e.metaKey) && e.altKey && e.key.toLowerCase() === 'b') { e.preventDefault(); setOpen(false); return; }
    if (e.key === 'ArrowDown' && rows.length) { e.preventDefault(); list.focus({ preventScroll: true }); select(0); }
    else if (e.key === 'Enter') { e.preventDefault(); const n = selected(); if (loadable(n)) load(n, defaultTarget(n)); }
    else if (e.key === 'Escape') { e.preventDefault(); if (input.value) { input.value = ''; query = ''; refresh(); } else input.blur(); }
  });

  // ---- Drops: onto targets elsewhere, and files onto the browser ----

  // Files dropped on the browser: browsed in Dropped Files (the page keeps them this session).
  root.addEventListener('dragover', (e) => { if (e.dataTransfer.types.includes('Files')) { e.preventDefault(); e.dataTransfer.dropEffect = 'copy'; } });
  root.addEventListener('drop', async (e) => {
    const zips = [...e.dataTransfer.files].filter((f) => /\.zip$/i.test(f.name));
    if (zips.length) { e.preventDefault(); for (const z of zips) await importPack(new Uint8Array(await z.arrayBuffer()), z.name); return; }
    const files = [...e.dataTransfer.files].filter((f) => AUDIO.test(f.name) || /^audio\//.test(f.type));
    if (!files.length) return;
    e.preventDefault();
    const folder = 'place-dropped';
    if (!dropped.length) tree.clear(folder);
    for (const f of files) {
      dropped.push(f);
      add({ id: `drop-${dropped.length}-${f.name}`, name: stem(f.name), file: f.name, kind: 'sample', src: { file: f }, parent: folder });
    }
    show(tree.get(folder).children.at(-files.length));
  });

  // A drop of a browser row on `el`: where() says the target for the event (or null).
  function target(el, where) {
    el.addEventListener('dragover', (e) => {
      if (!e.dataTransfer.types.includes(DRAG_TYPE)) return;
      const t = where(e);
      if (!t) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = 'copy';
    });
    el.addEventListener('drop', (e) => {
      const id = e.dataTransfer.getData(DRAG_TYPE);
      if (!id) return;
      const t = where(e);
      if (!t) return;
      e.preventDefault();
      e.stopPropagation();
      load(tree.get(id), t);
    });
  }

  // ---- Round four: drops on the mixer's device slots ----

  // Loads `n` into the chain on `lane` (a track, a return, the master) at `index` (null: its
  // end): an audio effect or its preset there; an instrument, a MIDI effect, a sample or a clip
  // as a drop on the track does.
  async function loadInto(n, lane, index = null) {
    if (!loadable(n)) return false;
    const kind = n.kind === 'device' ? n.device : n.kind === 'preset' ? n.preset.kind : null;
    if (kind && sideOf(kind) === 'audio') {
      if (n.kind === 'preset') await presetSamples(n.preset);
      const settings = n.kind === 'preset' ? structuredClone(n.preset.settings) : undefined;
      const made = await song.command(`Add ${n.name}`, { cmd: 'insertDevice', lane, kind, ...(index != null ? { index } : {}), ...(settings ? { settings } : {}) });
      if (!made) { toast(`${n.name} can't go there`); return false; }
      return true;
    }
    const owner = L.isReturnLane(lane) || lane === L.MASTER_LANE ? null : ui.tracks[lane];
    if (lane === L.MASTER_LANE || owner?.group || (L.isReturnLane(lane) && n.kind !== 'plugin')) { toast(lane === L.MASTER_LANE || L.isReturnLane(lane) ? 'Only audio effects go there' : 'A group track plays no instrument or device of its own'); return false; }
    if (n.kind === 'plugin') return loadPlugin(n.plugin, lane);
    return load(n, { type: 'track', lane });
  }

  // A browser row dragged over a mixer strip's device slots (mixslots.js draws them): a line
  // shows where it goes, and the drop puts it there.
  function slotDrop(e) {
    const box = e.target.closest?.('.mix-slots[data-lane]');
    if (!box) return null;
    const rows = [...box.querySelectorAll('.mix-slot[data-device]')];
    const i = dropIndex(rows.map((r) => r.getBoundingClientRect()), e.clientY);
    return { box, rows, lane: Number(box.dataset.lane), index: rows.length ? i : null, at: i };
  }
  const clearSlotMarks = (doc) => doc.querySelectorAll('.mix-slot.drop-before, .mix-slot.drop-after, .mix-slots.drop-hot').forEach((el) => el.classList.remove('drop-before', 'drop-after', 'drop-hot'));
  eachDoc((doc) => {
    doc.addEventListener('dragover', (e) => {
      if (!e.dataTransfer?.types.includes(DRAG_TYPE)) return;
      const d = slotDrop(e);
      clearSlotMarks(doc);
      if (!d) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = 'copy';
      d.box.classList.add('drop-hot');
      if (d.rows.length) d.rows[Math.min(d.at, d.rows.length - 1)].classList.add(d.at < d.rows.length ? 'drop-before' : 'drop-after');
    });
    doc.addEventListener('dragleave', (e) => { if (!e.relatedTarget) clearSlotMarks(doc); });
    doc.addEventListener('dragend', () => clearSlotMarks(doc));
    doc.addEventListener('drop', (e) => {
      if (!e.dataTransfer?.types.includes(DRAG_TYPE)) return;
      const d = slotDrop(e);
      clearSlotMarks(doc);
      if (!d) return;
      e.preventDefault();
      e.stopPropagation();
      loadInto(tree.get(e.dataTransfer.getData(DRAG_TYPE)), d.lane, d.index);
    });
  });

  // ---- Round four: swap to similar (swap.js) ----

  const swaps = createSwaps();
  // The record of what a card plays (song media), analysed as any sound is (kept in memory).
  function mediaRecord(media) {
    return scanner.want(`media:${media}`, async () => {
      const a = await song.media(media);
      if (!a) throw new Error('not loaded');
      return fromBuffer(a.buffer);
    }, { first: true, persist: false });
  }
  // The browser's samples most like song media `media`, best first (row ids).
  async function similarSamples(media) {
    const rec = await mediaRecord(media);
    if (!rec || rec.silent) return [];
    const entries = [], ids = new Map();
    for (const x of items(null, (n) => n.kind === 'sample')) {
      const k = featKey(x);
      const r = k && scanner.get(k);
      if (!r || r.silent || ids.has(k)) continue;
      ids.set(k, x.id);
      entries.push({ key: k, vec: embed(r) });
    }
    if (!entries.length) return [];
    return swapOrder(createIndex(entries), embed(rec)).map((k) => ids.get(k));
  }
  // ‹ or › on a card: { key, media, name, dir, take(m) }.
  async function swapSimilar({ key, media, name, dir, take }) {
    if (!media) { toast('Load a sample first'); return null; }
    const at = swaps.at(key, media, name);
    const origin = swaps.origin(key);
    scanSounds(true);
    const order = await similarSamples(origin);
    const n = swaps.step(at, dir, order.length);
    if (n == null) {
      toast(order.length ? (dir < 0 ? 'This is the sample the swapping began from' : 'No more similar samples') : `Analysing the library${scanner.backlog ? ` (${scanner.backlog} to go)` : ''}: no similar samples yet`);
      return null;
    }
    let m;
    if (n < 0) m = { media: origin, name: swaps.originName(key) || 'Sample' };
    else {
      const row = tree.get(order[n]);
      try { m = await sampleMedia(row); } catch (err) { toast(err.message); return null; }
    }
    await take({ media: m.media, name: m.name });
    swaps.loaded(key, m.media, n);
    toast(n < 0 ? `${m.name}: the sample the swapping began from` : `Swapped to ${m.name} (${n + 1} of ${order.length} similar)`);
    return { media: m.media, name: m.name, step: n };
  }
  // One swap at a time for each card (a second click while one loads would step from the same
  // sample again): it is let go of once the card shows what it loaded.
  const swapBusy = new Set();
  window.addEventListener(SWAP_EVENT, async (e) => {
    const k = e.detail.key;
    if (swapBusy.has(k)) return;
    swapBusy.add(k);
    try { await swapSimilar(e.detail); } finally { requestAnimationFrame(() => requestAnimationFrame(() => swapBusy.delete(k))); }
  });

  // Asked by a Sampler or a pad (devices.js sampleDrop) for a dragged row's sample.
  window.addEventListener('ripple:browser-sample', (e) => {
    const n = tree.get(e.detail.id);
    // A rack's pad or Drum Sampler: it takes the sample itself.
    if (e.detail.take) {
      if (n?.kind === 'sample') sampleMedia(n).then((m) => e.detail.take({ media: m.media, name: m.name })).catch((err) => toast(err.message));
      return;
    }
    const { lane, pad } = e.detail;
    if (n?.kind === 'sample' || (n?.kind === 'clip' && n.clip.kind === 'audio')) load(n, pad == null ? { type: 'sampler', lane } : { type: 'pad', lane, pad });
    else if (n) load(n, { type: 'chain', lane });
  });

  // ---- Start ----

  build();
  fillUserClips();
  (async () => {
    for (const r of await lib.all('folders').catch(() => [])) folders.set(r.key, r);
    for (const r of await lib.all('tags').catch(() => [])) { const m = markOf(r); if (!isBlank(m)) marks.set(m.key, m); }
    for (const r of await lib.all('packs').catch(() => [])) packs.set(r.key, r);
    fillPacks();
    for (const r of await lib.all('presets').catch(() => [])) {
      try { const p = decodePreset(r); userPresets.set(r.key, { ...p, key: r.key, ...(r.folder ? { folder: r.folder } : {}) }); } catch { /* skipped: not one we can read */ }
    }
    for (const r of await lib.all('clips').catch(() => [])) userClips.set(r.key, r);
    fillPresets();
    fillUserClips();
    refresh();
    backgroundScan();
  })();
  loadPlaces();
  let songTimer = null;
  song.onChange(() => {
    if (!shown || songTimer) return;
    songTimer = setTimeout(() => { songTimer = null; if (fillSong()) refresh(); }, 250);
  });

  return {
    get open() { return shown; },
    setOpen,
    toggle: () => setOpen(!shown),
    focusSearch() { setOpen(true); input.focus(); input.select(); },
    key,
    target,
    load: (id, t) => load(tree.get(id), t),
    savePreset,
    saveClip,
    show,
    preview,
    tree,
    get rows() { return rows; },
    get selected() { return selected(); },
    get dragging() { return dragging; },
    search: (q) => { input.value = q; query = q; sel = 0; refresh(); return rows.map((r) => r.id); },
    // Collections, tags, folders, packs and hot-swap (for the palette and the checks).
    collect: (id, c) => collect(tree.get(id), c),
    tag: (id, t) => tagItem(tree.get(id), t),
    untag: (id, t) => untagItem(tree.get(id), t),
    filterTag: (t) => { tagFilter = t ? normTag(t) : null; sel = 0; refresh(); return rows.map((r) => r.id); },
    showCollection: (c) => { top = `col-${c}`; query = ''; input.value = ''; tagFilter = null; sel = 0; refresh(); return rows.map((r) => r.id); },
    marks,
    newFolder,
    moveToFolder: (id, key) => moveToFolder(tree.get(id), key),
    importPack,
    hotSwap,
    endHot,
    get hot() { return hot; },
    swapIn: (id) => swapIn(tree.get(id)),
    // Round three: Show Similar, the tag filters, Contextual Browsing.
    showSimilar,
    endSimilar,
    get similar() { return similar; },
    // Round four: swap to similar, drops on the mixer's slots, the background analysis.
    swapSimilar,
    similarSamples,
    loadInto: (id, lane, index) => loadInto(tree.get(id), lane, index),
    filter: (tags) => { picked.clear(); for (const t of tags || []) picked.add(normTag(t)); sel = 0; scanSounds(true); refresh(); return rows.map((r) => r.id); },
    showFilters: (on = !filtersShown) => { filtersShown = on; refresh(); },
    autoTags: (id) => autoTags(tree.get(id)),
    analyse: (id) => analyseNode(tree.get(id), true),
    scanner,
    contextual,
    openContextual: contextual,
    get context() { return ctx; },
    select: (id) => show(id),
  };
}
