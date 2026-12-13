// Separate to Stems and Convert to MIDI (Live 12.3's Separate Stems to New Audio Tracks and
// Convert Harmony / Melody / Drums to New MIDI Track), from an audio clip's right-click menu or
// the command palette, on the selected audio clips.
//
// Separate to Stems: each clip's recording is split by Demucs (demucs.js) into vocals, drums,
// bass and other, in a worker (ml-worker.js), with progress and Cancel; four new audio tracks
// below the clip's track get a copy of the clip each, playing its stem (same place, trim, warp
// and fades), the stems kept the house way (48 kHz 32-bit float WAV with the song, and in the
// desktop app in the song's Stems folder too), and the original track is muted; one undo step.
// Fast is one pass, Best two (about twice as long).
//
// As Live 12.4: only the audible part of a clip is separated (what its start and end play), and
// Separate Stems for Time Selection separates only what a time selection covers (the original's
// part is then split off and silenced by a flat gain envelope, the rest of it plays on). The
// dialog picks which stems to make; with two or three picked, Merge to Single Track sums them
// into one clip on one new track. The rules are in stemrange.js.
//
// Convert to MIDI: the part of the recording the clip plays is transcribed in the worker
// (harmony: Basic Pitch; melody and drums: tomidi.js) and the notes land, in the song's beats
// through the clip's warp and the tempo map, in a new MIDI clip over the same span on a new
// MIDI track below: Keys for harmony, Lead for melody, the Ripple Kit on a Drum Rack for drums
// (kick C1, snare D1, hi-hat F#1); one undo step.
//
// The models are downloaded the first time (ml.js), after asking once with their size. In the
// desktop app the separation is the app's own (stems-native.js: the same Demucs, through ONNX
// Runtime on the machine's cores, the model downloaded and kept by the app).

import * as L from '../../../core/lite.js';
import { fromBase64 } from '../../../core/bundle.js';
import { FILES, NEEDS, missing, megabytes, modelBase, agreed, agree } from './ml.js';
import { FACTORY, FACTORY_KIT, presetCommand } from './presets.js';
import { SOUND_NAMES, soundWav, mediaId } from './kit.js';
import { nativeMissing, separateNative } from './stems-native.js';
import { contextRange, mergeStems } from './demucs.js';
import * as M from '../../../core/model.js';
import { stemPart, stemFields, placeStem, silencePart, clipsInRange, canMerge, stemRows as rowsOf, RATE } from './stemrange.js';

export const STEMS = [['vocals', 'Vocals'], ['drums', 'Drums'], ['bass', 'Bass'], ['other', 'Other']]; // track order, top down
const QUALITY_KEY = 'ripple:stems-quality';
const PICK_KEY = 'ripple:stems-pick'; // the stems last picked, as 'vocals,drums,...'

const KINDS = {
  harmony: { name: 'Harmony', preset: () => FACTORY.find((p) => p.name === 'Keys') },
  melody: { name: 'Melody', preset: () => FACTORY.find((p) => p.name === 'Lead') },
  drums: { name: 'Drums', preset: () => FACTORY_KIT },
};

// A note heard at `t` seconds of a clip's recording (for `d` seconds), in beats from the clip's
// start on the song's time scale, or null when the clip doesn't play that moment.
export function noteInClip(c, tm, n) {
  const o0 = L.clipOffset(c, n.t), o1 = L.clipOffset(c, n.t + n.d);
  if (o0 < c.offset - 1e-6 || o0 >= c.offset + c.len) return null;
  const b0 = L.beatAt(tm, c.at);
  const at = c.at + o0 - c.offset, end = c.at + Math.min(o1, c.offset + c.len) - c.offset;
  const t = L.beatAt(tm, at) - b0;
  const d = Math.max(1 / 64, L.beatAt(tm, end) - L.beatAt(tm, at));
  return { p: n.p, t: Math.round(t * 1e4) / 1e4, d: Math.round(d * 1e4) / 1e4, v: n.v };
}

export function createConvert({ song, change, ui, toast, selectLane, workerUrl = new URL('./ml-worker.js', import.meta.url) }) {
  let busy = null; // { worker, box }

  const base = () => modelBase(location.href, safeGet('ripple:model-base'));
  const audioClips = (ids = ui.sel) => ui.clips.filter((c) => ids.has(c.id) && !c.midi && !c.frozen && c.media);

  // ---- The dialog: asks (quality, download), then shows progress with Cancel ----

  function dialog(title) {
    const box = document.createElement('div');
    box.className = 'dialog ml-box';
    box.setAttribute('role', 'dialog');
    const h = document.createElement('h2');
    h.textContent = title;
    box.append(h);
    document.body.append(box);
    return box;
  }
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };

  // Resolves with { quality } or null (cancelled). `stems`: offers Fast / Best.
  async function ask(job, title, { stems = false, subject = 'the recording' } = {}) {
    const need = job === 'separate' && song.engine.native ? await nativeMissing() : await missing(job, base());
    const bytes = need.reduce((a, k) => a + FILES[k].size, 0);
    if (!stems && (!need.length || agreed(job))) return { quality: 'fast', keys: STEMS.map(([k]) => k), merge: false };
    return new Promise((resolve) => {
      const box = dialog(title);
      let quality = null;
      let picks = null, merge = null;
      if (stems) {
        const saved = (safeGet(PICK_KEY) || '').split(',').filter((k) => STEMS.some(([x]) => x === k));
        const fieldset = el('div', 'row ml-stems');
        picks = STEMS.map(([key, name]) => {
          const l = el('label', null, ` ${name}`);
          const box = el('input', 'ml-stem');
          box.type = 'checkbox';
          box.dataset.stem = key;
          box.checked = saved.length ? saved.includes(key) : true;
          l.prepend(box);
          fieldset.append(l);
          return box;
        });
        const ml = el('label', null, ' Merge to Single Track');
        merge = el('input', 'ml-merge');
        merge.type = 'checkbox';
        merge.title = 'Sums the picked stems into one clip on one new track (two or three stems)';
        ml.prepend(merge);
        const keysOf = () => picks.filter((b) => b.checked).map((b) => b.dataset.stem);
        const sync = () => {
          const keys = keysOf();
          merge.disabled = !canMerge(keys);
          if (merge.disabled) merge.checked = false;
          if (go) go.disabled = !keys.length;
        };
        for (const b of picks) b.onchange = sync;
        box.append(fieldset, ml);
        queueMicrotask(sync);
        picks.keysOf = keysOf;
      }
      if (stems) {
        const label = el('label', null, 'Quality');
        quality = el('select', 'ml-quality');
        for (const [v, n] of [['fast', 'Fast'], ['best', 'Best (two passes, about twice as long)']]) { const o = el('option', null, n); o.value = v; quality.append(o); }
        quality.value = safeGet(QUALITY_KEY) || 'fast';
        label.append(quality);
        box.append(label);
      }
      if (need.length) {
        const what = [...new Set(need.map((k) => FILES[k].what))].join(' and ');
        box.append(el('p', 'hint', `This downloads ${what} once (${megabytes(bytes)}), then keeps ${need.length > 1 ? 'them' : 'it'} on this computer.`));
      }
      if (job === 'separate') box.append(el('p', 'hint', `Demucs v4 by Meta (MIT licence) splits ${subject} into vocals, drums, bass and other; the stems picked go on new tracks.`));
      const row = el('div', 'row');
      let go = null;
      const no = el('button', 'ghost', 'Cancel');
      go = el('button', 'on ml-go', need.length ? `Download and ${stems ? 'separate' : 'convert'}` : 'Separate');
      row.append(no, go);
      box.append(row);
      const done = (v) => { box.remove(); document.removeEventListener('keydown', key, true); resolve(v); };
      const key = (e) => { if (e.key === 'Escape') { e.stopPropagation(); done(null); } else if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); go.click(); } };
      document.addEventListener('keydown', key, true);
      no.onclick = () => done(null);
      go.onclick = () => {
        if (need.length) agree(job);
        if (quality) safeSet(QUALITY_KEY, quality.value);
        const keys = picks ? picks.keysOf() : STEMS.map(([k]) => k);
        if (!keys.length) return;
        if (picks) safeSet(PICK_KEY, keys.join(','));
        done({ quality: quality?.value || 'fast', keys, merge: !!merge?.checked && canMerge(keys) });
      };
      go.focus();
    });
  }

  // Runs a job in the worker, with a progress box and Cancel. Resolves with its result, or
  // null when cancelled.
  function run(msg, title) {
    const box = dialog(title);
    const line = el('p', 'hint ml-line', 'Starting…');
    const bar = el('div', 'progress');
    const fill = el('i');
    bar.append(fill);
    const row = el('div', 'row');
    const cancel = el('button', 'ghost ml-cancel', 'Cancel');
    row.append(cancel);
    box.append(line, bar, row);
    const show = (m) => {
      line.textContent = m.phase === 'download' ? `Downloading the model… ${Math.round(m.share * 100)}%` : m.phase === 'load' ? 'Loading the model…' : `${title.replace(/…$/, '')}… ${Math.round(m.share * 100)}%`;
      fill.style.width = `${Math.round(m.share * 100)}%`;
    };
    // The desktop app separates itself (stems-native.js).
    if (msg.job === 'separate' && song.engine.native) {
      const job = separateNative(msg, show);
      busy = { box, native: job };
      const end = () => { box.remove(); busy = null; };
      cancel.onclick = () => job.cancel();
      return job.promise.then((r) => { end(); return r; }, (e) => { end(); throw e; });
    }
    const worker = new Worker(workerUrl, { type: 'module' });
    busy = { worker, box };
    return new Promise((resolve, reject) => {
      const end = () => { worker.terminate(); box.remove(); busy = null; };
      cancel.onclick = () => { end(); resolve(null); };
      worker.onmessage = (e) => {
        const m = e.data;
        if (m.type === 'progress') show(m);
        else if (m.type === 'done') { end(); resolve(m.result); } else if (m.type === 'error') { end(); reject(new Error(m.message)); }
      };
      worker.onerror = (e) => { end(); reject(new Error(e.message || 'the worker stopped')); };
      worker.postMessage({ ...msg, base: base(), mock: !!globalThis.__rippleMlMock });
    });
  }

  // A recording's audio, both channels, copied (they go to the worker): { left, right, rate }.
  async function audioOf(media) {
    const a = await song.media(media);
    if (!a?.buffer) throw new Error("this clip's audio can't be read");
    const b = a.buffer;
    return { left: b.getChannelData(0).slice(), right: (b.numberOfChannels > 1 ? b.getChannelData(1) : b.getChannelData(0)).slice() };
  }

  // ---- Separate to Stems ----

  // Separates the audible part of each clip in `list`, or with `range` ({ start, end } on the
  // time scale) only what of it the range covers.
  async function separateClips(list = audioClips(), { range = null } = {}) {
    if (busy) { toast('Wait for the separation or conversion that is running'); return false; }
    const parts = list.map((c) => ({ c, part: stemPart(c, range) })).filter((x) => x.part);
    if (!parts.length) { toast(range ? 'No audio clip plays in the time selection' : 'Select an audio clip to separate'); return false; }
    const lanes = [...new Set(parts.map((x) => x.c.lane))];
    const answer = await ask('separate', range ? 'Separate stems for time selection' : 'Separate to stems', { stems: true, subject: range ? 'the selected part' : 'the part of the clip that plays' });
    if (!answer) return false;
    const rows = rowsOf(STEMS, answer.keys, answer.merge);
    if (ui.tracks.length + rows.length * lanes.length > L.MAX_TRACKS) { toast(`No room for ${rows.length * lanes.length} more tracks`); return false; }
    // One separation per distinct part of a recording.
    const jobs = new Map(); // `${media}:${from}:${to}` → { media, from, to, name }
    for (const { c, part } of parts) {
      const k = `${c.media}:${part.from}:${part.to}`;
      if (!jobs.has(k)) jobs.set(k, { media: c.media, from: part.from, to: part.to, name: c.name });
    }
    const kept = new Map(); // key → { [row key]: { media, seconds } }
    try {
      const sources = new Map();
      for (const [i, [k, j]] of [...jobs].entries()) {
        if (!sources.has(j.media)) sources.set(j.media, await audioOf(j.media));
        const { left, right } = sources.get(j.media);
        const ctx = contextRange(left.length, j.from, j.to);
        const title = jobs.size > 1 ? `Separating ${i + 1} of ${jobs.size}…` : 'Separating…';
        const msg = { job: 'separate', left: left.slice(ctx.start, ctx.end), right: right.slice(ctx.start, ctx.end), keep: ctx.keep, quality: answer.quality };
        const out = await run(msg, title);
        if (!out) { toast('Separation cancelled'); return false; }
        const stems = {};
        for (const [key, label] of rows) {
          const audio = key === 'merged' ? mergeStems(out, answer.keys) : out[key];
          const s = await song.keepAudio(audio.left, audio.right);
          stems[key] = { media: s.media, seconds: audio.left.length / RATE };
          await saveToFolder(s.media, `${j.name} (${label}).wav`);
        }
        kept.set(k, stems);
      }
    } catch (err) {
      toast(`Separation failed: ${err.message}`);
      return false;
    }
    const label = range ? 'Separate stems for time selection' : parts.length > 1 ? 'Separate clips to stems' : 'Separate to stems';
    const made = await change(label, (w, roomId) => {
      const ids = [];
      // Bottom track first, so inserting below one track doesn't move the ones still to do.
      for (const lane of [...lanes].sort((a, b) => b - a)) {
        const at = song.rust({ cmd: 'insertTracks', lane, count: rows.length });
        if (at == null) continue;
        const name = L.tracksOf(w, roomId)[lane].name;
        song.rust(rows.map(([, l], k) => ({ cmd: 'setTrack', lane: at + k, changes: { name: `${name} ${l}`.slice(0, 40) } })));
        const here = parts.filter((x) => x.c.lane === lane);
        for (const { c, part } of here) {
          const item = M.itemOf(w, c.id);
          const fields = stemFields(item, c, part);
          rows.forEach(([key, l], k) => {
            const s = kept.get(`${c.media}:${part.from}:${part.to}`)[key];
            const stem = L.stemItem(w, c.id, { lane: at + k, media: s.media, seconds: s.seconds, text: `${c.name} (${l})` });
            if (!stem) return;
            placeStem(w, stem.id, fields);
            ids.push(stem.id);
          });
        }
        // The original stops playing what the stems now play: the whole track muted (Live mutes
        // the clip), or for a time selection only its part, split off and silenced.
        if (!range) song.rust({ cmd: 'setTrack', lane, changes: { mute: true } });
        else for (const { c, part } of here) silencePart(w, c, part);
      }
      return ids;
    });
    if (made?.length) {
      ui.sel = new Set(made);
      const tracks = rows.length * lanes.length;
      toast(`Separated to ${tracks} new track${tracks === 1 ? '' : 's'}; ${range ? 'the selected part of the original is silenced' : 'the original is muted'}`);
    }
    return !!made?.length;
  }

  // In the desktop app the stems also go into the song's Stems folder (as Freeze's Frozen).
  async function saveToFolder(media, name) {
    if (!song.engine.native) return;
    try {
      const title = song.room?.title || 'Untitled';
      await fetch(`/export?song=${encodeURIComponent(title)}&folder=Stems&name=${encodeURIComponent(name)}`, { method: 'POST', body: fromBase64(song.files[media].data) });
    } catch { /* the song keeps the stem either way */ }
  }

  // ---- Convert to MIDI ----

  async function convertClip(kind, c = audioClips()[0]) {
    if (busy) { toast('Wait for the separation or conversion that is running'); return false; }
    if (!c) { toast('Select an audio clip to convert'); return false; }
    if (ui.tracks.length + 1 > L.MAX_TRACKS) { toast('No room for another track'); return false; }
    const k = KINDS[kind];
    if (NEEDS[kind].length && !(await ask(kind, `Convert ${k.name.toLowerCase()} to MIDI`))) return false;
    let notes;
    try {
      const { left, right } = await audioOf(c.media);
      // Only what the clip plays (and a little before, for the first attack).
      const s0 = Math.max(0, L.clipSource(c, c.offset) - 0.05), s1 = L.clipSource(c, c.offset + c.len);
      const a = Math.floor(s0 * 48000), b = Math.min(left.length, Math.ceil(s1 * 48000));
      if (b - a < 4800) { toast('The clip is too short to convert'); return false; }
      const out = await run({ job: kind, left: left.slice(a, b), right: right.slice(a, b) }, `Converting ${k.name.toLowerCase()} to MIDI…`);
      if (!out) { toast('Conversion cancelled'); return false; }
      const tm = L.tempoMapOf(song.room);
      notes = out.notes.map((n) => noteInClip(c, tm, { ...n, t: n.t + a / 48000 })).filter(Boolean);
    } catch (err) {
      toast(`Conversion failed: ${err.message}`);
      return false;
    }
    const preset = k.preset();
    if (kind === 'drums') for (const key of Object.keys(SOUND_NAMES)) if (!song.files[mediaId(key)]) await song.addFileAs(mediaId(key), soundWav(key), 'audio/wav');
    const made = await change(`Convert ${k.name.toLowerCase()} to MIDI`, (w, roomId) => {
      const lane = song.rust({ cmd: 'insertTracks', lane: c.lane, count: 1 });
      if (lane == null) return null;
      song.rust({ cmd: 'setTrack', lane, changes: { name: `${c.name} ${k.name}`.slice(0, 40) } });
      song.rust(presetCommand(lane, preset));
      return L.addMidiClip(w, roomId, { lane, at: c.at, len: c.len, name: `${c.name} (${k.name})`.slice(0, 60), notes });
    });
    if (made) {
      ui.sel = new Set([made.id]);
      selectLane?.(made.lane);
      toast(notes.length ? `${notes.length} note${notes.length === 1 ? '' : 's'} on a new MIDI track` : 'No notes found; the new MIDI clip is empty');
    }
    return !!made;
  }

  // ---- The clip's right-click menu ----

  let menu = null;
  const closeMenu = () => { menu?.remove(); menu = null; };
  window.addEventListener('pointerdown', (e) => { if (menu && !menu.contains(e.target)) closeMenu(); }, true);
  window.addEventListener('keydown', (e) => { if (menu && e.key === 'Escape') closeMenu(); }, true);

  // Opens the menu for the audio clips selected (the clip right-clicked among them) at the
  // pointer.
  function openMenu(e) {
    closeMenu();
    const list = audioClips();
    if (!list.length) return false;
    menu = el('div', 'br-menu ml-menu');
    const item = (text, fn) => { const b = el('button', 'br-mi', text); b.onclick = () => { closeMenu(); fn(); }; menu.append(b); };
    item(list.length > 1 ? `Separate ${list.length} Clips to Stems…` : 'Separate to Stems…', () => separateClips(list));
    const inRange = rangeClips();
    if (inRange.length) { const r = { start: ui.range.start, end: ui.range.end }; item('Separate Stems for Time Selection…', () => separateClips(inRange, { range: r })); }
    item('Convert Harmony to New MIDI Track', () => convertClip('harmony', list[0]));
    item('Convert Melody to New MIDI Track', () => convertClip('melody', list[0]));
    item('Convert Drums to New MIDI Track', () => convertClip('drums', list[0]));
    menu.style.position = 'fixed';
    menu.style.left = `${Math.min(e.clientX, innerWidth - 240)}px`;
    menu.style.top = `${Math.min(e.clientY, innerHeight - 170)}px`;
    document.body.append(menu);
    return true;
  }

  const one = () => audioClips().length > 0 && !busy;
  // The audio clips the time selection covers (any, selected or not, on its tracks).
  const rangeClips = () => clipsInRange(ui.clips, ui.range);
  const commands = [
    { id: 'separate-stems', name: 'Separate to stems: vocals, drums, bass and other on new tracks (the audible part of the selected audio clips)', when: one, run: () => separateClips() },
    { id: 'separate-stems-selection', name: 'Separate stems for time selection: only what the time selection covers of its audio clips, on new tracks', when: () => !busy && rangeClips().length > 0, run: () => separateClips(rangeClips(), { range: { start: ui.range.start, end: ui.range.end } }) },
    { id: 'convert-harmony', name: 'Convert harmony to a new MIDI track (selected audio clip)', when: one, run: () => convertClip('harmony') },
    { id: 'convert-melody', name: 'Convert melody to a new MIDI track (selected audio clip)', when: one, run: () => convertClip('melody') },
    { id: 'convert-drums', name: 'Convert drums to a new MIDI track (selected audio clip)', when: one, run: () => convertClip('drums') },
  ];

  return { commands, openMenu, separateClips, convertClip, busy: () => !!busy };
}

function safeGet(k) { try { return localStorage.getItem(k); } catch { return null; } }
function safeSet(k, v) { try { localStorage.setItem(k, v); } catch { /* private mode */ } }
