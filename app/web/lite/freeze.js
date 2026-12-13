// Freeze and flatten (Live's Freeze Track and Flatten): a track's own sound (its clips,
// instrument and devices, before its fader) rendered offline through the same engine that
// plays it, kept with the song as a 48 kHz 32-bit float WAV and played in place of what made
// it, so its instrument, devices and plug-ins cost nothing until Unfreeze. Flatten makes the
// recording the track's clip. The recording plays warped by beats (the engine's Complex warp,
// as any Complex clip, starting afresh on the recording's exact hits: core/lite.js
// freezeHits), so it follows the tempo as Live's frozen clips do with every attack on its
// frame; each Session slot is rendered too and plays in its place; and the song refuses edits
// on a frozen track (song.change), the page offering Unfreeze.
//
// A group freezes its bus: its tracks' sound through its own devices, rendered at unity after
// its fader; while it is frozen its tracks are skipped whole by the engine (restingLanes) and
// can't be edited. A track of it that sends to returns is frozen with it (its own sound, as a
// track's freeze, frozen.sends) and plays that recording into its sends only, so the returns
// hear what they did live (M21 referee bug 1; Live freezes track by track, and a frozen track
// still feeds its sends); its sends stay editable, any other track's are locked. Flatten makes
// the group an audio track playing the recording and deletes its tracks (Live's Bounce Group
// in Place).
//
// The render is the export's (render.js / the desktop engine's render): the whole song with
// the track at unity, nothing soloed, tapped after the track's fader (core/lite.js
// freezeRenderTrack). In the browser it runs in the export worker; in the desktop app through
// the app's engine, with the plug-ins, and the file also goes into the song's Frozen folder.
//
// A track that plays hardware (an External device, CV In: L.playsHardware) is rendered in real
// time through the audio interface in the desktop app, with a progress panel and Cancel
// (hwrender.js); the browser refuses to freeze it (L.HARDWARE_REFUSAL), since it would freeze to
// silence or play the outboard effect dry.

import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { RATE } from './engine.js';
import { renderStems } from './stems.js';
import { fromBase64 } from '../../../core/bundle.js';
import { renderMode, realtimePanel } from './hwrender.js';

// Renders lane `lane` of `job` (song.renderJob with the track frozen-for-render) in a worker
// where there are workers (else here): { left, right }.
export function renderLane(wasm, job, lane, progress = () => {}) {
  if (typeof Worker !== 'function') {
    const out = renderStems(wasm, job, [lane], {}, progress);
    return Promise.resolve(out.stems[0]);
  }
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL('./export-worker.js', import.meta.url), { type: 'module' });
    worker.onmessage = (e) => {
      const m = e.data;
      if (m.type === 'progress') progress(m.p);
      else if (m.type === 'error') { worker.terminate(); reject(new Error(m.message)); }
      else if (m.type === 'done') { worker.terminate(); resolve(m.stems[0]); }
    };
    worker.postMessage({ wasm, job, raw: { lanes: [lane] } }, job.samples.flatMap((x) => [x.left.buffer, x.right.buffer]));
  });
}

// The lanes a freeze of `lane` renders the clips of: the track's, or a group's tracks'.
const freezeLanes = (song, lane) => new Set([lane, ...L.groupMembers(song.tracks(), lane)]);

// How a freeze of `lane` renders: 'offline', 'realtime' (it plays hardware, in the desktop app)
// or 'refuse' (the same in the browser).
export const freezeMode = (song, lane) => renderMode(L.rendersHardware(song.room, song.tracks(), [lane]), !!song.engine.native);

// The track's sound for a freeze, from the song's start: { left, right, seconds }.
// A tail still sounding at the render's end (a long reverb, a delay's echoes) is rendered again,
// twice as long, up to MAX_TAIL seconds past the last clip, so it is kept whole (not a render in
// real time through the interface: that one plays once).
export async function renderFreeze(song, lane, progress = () => {}) {
  const once = freezeMode(song, lane) === 'realtime';
  for (let tail = 4; ; tail *= 2) {
    const span = L.freezeSpan(song.clips(), freezeLanes(song, lane), tail);
    if (!span) return null;
    const r = await renderSpan(song, lane, span[0], span[1], null, progress);
    if (once || tail >= MAX_TAIL || ringsOut(r)) return r;
  }
}

// Seconds past the last clip a freeze or bounce renders at most, for a tail to ring out.
export const MAX_TAIL = 32;

// Whether a render has rung out: its last `frames` (100 ms) are silence (under -100 dBFS).
export function ringsOut(r, frames = Math.round(RATE / 10), floor = 1e-5) {
  for (let i = Math.max(0, r.left.length - frames); i < r.left.length; i++) if (Math.abs(r.left[i]) > floor || Math.abs(r.right[i]) > floor) return false;
  return true;
}

// Track `lane` rendered at unity from `start` to `end` seconds of `world` (the song's own
// when null): { left, right, seconds }. Through the interface in real time when it plays hardware.
// Shared with bounce.js (Live's bounce commands), which renders spans of tracks and groups.
export async function renderSpan(song, lane, start, end, world, progress) {
  const engine = song.engine;
  const mode = freezeMode(song, lane);
  if (mode === 'refuse') throw new Error(L.HARDWARE_REFUSAL);
  let out;
  if (engine.native) {
    const messages = await song.offlineMessages({ freezing: lane, world });
    const from = Math.round(start * RATE), frames = Math.round(end * RATE) - from;
    await engine.renderKeep(messages, from, frames, progress, [lane], { realtime: mode === 'realtime' });
    out = await engine.stem(0);
  } else {
    // A copy of the song that renders the track at unity (the live one plays on unchanged).
    const s = Object.assign(Object.create(Object.getPrototypeOf(song)), song, { freezing: lane, ...(world ? { world } : {}) });
    const job = await s.renderJob(start, end);
    out = await renderLane(engine.wasm, job, lane, progress);
  }
  return { left: out.left, right: out.right, seconds: out.left.length / RATE };
}

// A copy of the song where track `lane` plays Session slot `slot` from the start, looping, at
// the song's first tempo, and nothing else plays: { world, loop (s), bpm }.
export function slotWorld(song, lane, slot) {
  const world = JSON.parse(JSON.stringify(song.world));
  const roomId = song.roomId;
  const room = M.roomOf(world, roomId);
  // One steady tempo: the slot loops in beats, and the render is stretched by tempo as it plays.
  const tempo = L.tempoOf(room);
  M.updateRoom(world, roomId, { tempo: { ...room.tempo, bpm: tempo.bpm, points: [] }, midi: [], loop: { start: 0, end: 0, on: false } });
  for (const i of M.itemsIn(world, roomId)) if (i.kind === 'memo' && i.at != null) M.updateItem(world, i.id, { at: null });
  // The track's arrangement automation stays with the arrangement.
  L.setTrack(world, roomId, lane, { automation: {} });
  const loop = L.slotTiming(slot, L.tempoOf(M.roomOf(world, roomId))).loop;
  // Two times round: the second is what the slot sounds like looping (the first's tail in it).
  L.slotToArrangement(world, roomId, slot, { lane, at: 0, end: 2 * loop });
  return { world, loop, bpm: L.tempoOf(M.roomOf(world, roomId)).bpm };
}

// Track `lane`'s Session slots rendered, each one loop as it sounds looping, through the
// track's instrument and devices: { [sceneId]: { left, right, seconds, bpm, key } }.
export async function renderSlots(song, lane, progress = () => {}) {
  const row = L.sessionOf(song.room).slots[lane] || {};
  const t = song.tracks()[lane];
  const out = {};
  const ids = Object.keys(row).filter((id) => L.fitsTrack(t, row[id]));
  for (let k = 0; k < ids.length; k++) {
    const slot = row[ids[k]];
    const { world, loop, bpm } = slotWorld(song, lane, slot);
    if (!(loop > 0)) continue;
    const r = await renderSpan(song, lane, 0, 2 * loop, world, (p) => progress((k + p) / ids.length));
    const from = Math.round(loop * RATE), to = Math.min(r.left.length, 2 * from);
    if (to <= from) continue;
    out[ids[k]] = { left: r.left.slice(from, to), right: r.right.slice(from, to), seconds: (to - from) / RATE, bpm, key: L.frozenSlotKey(slot) };
  }
  return out;
}

// A frozen recording's file name in the song's Frozen folder.
export const frozenName = (t) => `${(t.name || `Track ${t.lane + 1}`).replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'Track'} (frozen).wav`;

// Freezes track `lane`: renders its arrangement (warped by beats as it plays, so it follows
// the tempo) and its Session slots, keeps the recordings with the song (and, in the desktop
// app, in the song's Frozen folder), and marks the track frozen, one undo step. A track with
// only Session clips freezes too. Resolves with the track's `frozen` field, or null when there
// was nothing to freeze.
export async function freezeTrack(song, lane, progress = () => {}) {
  const made = await renderFrozen(song, lane, progress);
  if (!made) return null;
  await song.change('Freeze track', (w, roomId) => L.setFrozen(w, roomId, lane, made.frozen, made.members));
  return song.tracks()[lane].frozen;
}

// The render a freeze of track `lane` keeps, without changing the song (bounce.js's Bounce
// Track in Place makes it a clip in the same undo step): { frozen (the track's `frozen`
// field), members (a group's tracks frozen with it for their sends), render ({ left, right,
// seconds }: the arrangement's, or null) }, or null when there is nothing to freeze. Hardware
// plays in real time, with a panel (`title`) that shows how far it is and Cancel. In the desktop
// app the recordings go into the song's `folder`, named by `name(track)`.
export async function renderFrozen(song, lane, progress = () => {}, { title = 'Freezing', folder = 'Frozen', name = frozenName } = {}) {
  const t = song.tracks()[lane];
  const why = L.freezeRefusal(t, song.tracks(), { desktop: !!song.engine.native });
  if (why === L.HARDWARE_REFUSAL) throw new Error(why);
  if (why || L.groupFreezeBlock(song.world, song.roomId, lane)) return null;
  if (freezeMode(song, lane) === 'realtime' && typeof document !== 'undefined') {
    const panel = realtimePanel({ title: `${title} ${t.name || `Track ${lane + 1}`}`, onCancel: () => song.engine.cancelRender?.() });
    try {
      // The panel goes once the interface has played it, before the track shows frozen.
      return await freezeRendered(song, lane, t, (p) => { panel.progress(p); progress(p); }, folder, name, () => panel.close());
    } finally {
      panel.close();
    }
  }
  return freezeRendered(song, lane, t, progress, folder, name);
}

async function freezeRendered(song, lane, t, progress, folder = 'Frozen', fileName = frozenName, rendered = () => {}) {
  const tempo = song.tempo();
  const hasSlots = Object.keys(L.sessionOf(song.room).slots[lane] || {}).length > 0;
  const r = await renderFreeze(song, lane, hasSlots ? (p) => progress(p / 2) : progress);
  const slots = hasSlots ? await renderSlots(song, lane, (p) => progress(0.5 + p / 2)) : {};
  const frozen = {};
  const save = (media, name) => saveToFolder(song, media, folder, name);
  // A group's tracks that send to returns: each one's own sound, for its sends.
  const senders = t.group ? L.groupMembers(song.tracks(), lane).filter((l) => L.sendsUsed(song.tracks()[l])) : [];
  const members = {};
  for (const l of senders) {
    const m = await renderFreeze(song, l);
    if (m?.left.length) members[l] = await keepRecording(song, l, m, tempo, (media) => save(media, fileName(song.tracks()[l])));
  }
  if (r?.left.length) Object.assign(frozen, await keepRecording(song, lane, r, tempo, (media) => save(media, fileName(t))));
  const scenes = L.sessionOf(song.room).scenes;
  for (const [id, x] of Object.entries(slots)) {
    const kept = await song.keepAudio(x.left, x.right);
    const n = scenes.findIndex((sc) => sc.id === id) + 1;
    await save(kept.media, fileName(t).replace(/ \((frozen|Bounce)\)\.wav$/, ` scene ${n} ($1).wav`));
    (frozen.slots ||= {})[id] = { media: kept.media, len: x.seconds, bpm: x.bpm, key: x.key };
  }
  rendered();
  if (!frozen.media && !frozen.slots) return null;
  return { frozen, members, render: r?.left.length ? r : null };
}

// In the desktop app, a recording kept with the song (`media`) also goes into a folder of the
// song's (Frozen, Bounce) as `name`. The song keeps it either way.
export async function saveToFolder(song, media, folder, name) {
  if (!song.engine.native) return;
  try {
    const title = song.room?.title || 'Untitled';
    await fetch(`/export?song=${encodeURIComponent(title)}&folder=${encodeURIComponent(folder)}&name=${encodeURIComponent(name)}`, { method: 'POST', body: fromBase64(song.files[media].data) });
  } catch { /* the song keeps the recording either way */ }
}

// A freeze's render `r` of track `lane` kept with the song (and saved, `save(media)`), with its
// attacks, exactly: the frozen lanes' notes and clips (as they played), and what a detector
// hears in the render besides (what MIDI effects and recordings add). The track's `frozen`
// fields for it.
async function keepRecording(song, lane, r, tempo, save) {
  const kept = await song.keepAudio(r.left, r.right);
  await save(kept.media);
  const lanes = freezeLanes(song, lane);
  const found = await Promise.resolve(song.engine.transients?.(kept.media, r.left, r.right)).catch(() => null);
  const hits = L.freezeHits({ midi: song.midiClips(), audio: song.audioClips(), lanes, found: Array.from(found || [], (f) => f / RATE), seconds: kept.seconds });
  return { media: kept.media, at: 0, len: kept.seconds, warp: L.frozenWarp(tempo, r.seconds), ...(hits.length ? { hits } : {}) };
}

// A track frozen with its group (for its sends) unfreezes, and flattens, with the group only.
const withGroup = (song, lane) => L.frozenGroupAbove(song.tracks(), lane) != null;

export async function unfreezeTrack(song, lane) {
  if (!song.tracks()[lane]?.frozen || withGroup(song, lane)) return false;
  await song.change('Unfreeze track', (w, roomId) => L.setFrozen(w, roomId, lane, null));
  return true;
}

// Flatten: the frozen recording becomes the track's clip (freezing first if it isn't).
export async function flattenTrack(song, lane, progress = () => {}) {
  let t = song.tracks()[lane];
  if (!t || withGroup(song, lane) || (t.group && !t.frozen && L.groupFreezeBlock(song.world, song.roomId, lane))) return null;
  if (!t.frozen && !(await freezeTrack(song, lane, progress))) return null;
  t = song.tracks()[lane];
  return song.change('Flatten track', (w, roomId) => L.flattenTrack(w, roomId, lane, t.frozen.media ? { seconds: t.frozen.len } : {}));
}
