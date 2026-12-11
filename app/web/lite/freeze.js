// Freeze and flatten (Live's Freeze Track and Flatten): a track's own sound (its clips,
// instrument and devices, before its fader) rendered offline through the same engine that
// plays it, kept with the song as a 48 kHz 32-bit float WAV and played in place of what made
// it, so its instrument, devices and plug-ins cost nothing until Unfreeze. Flatten makes the
// recording the track's clip.
//
// The render is the export's (render.js / the desktop engine's render): the whole song with
// the track at unity, nothing soloed, tapped after the track's fader (core/lite.js
// freezeRenderTrack). In the browser it runs in the export worker; in the desktop app through
// the app's engine, with the plug-ins, and the file also goes into the song's Frozen folder.

import * as L from '../../../core/lite.js';
import { RATE } from './engine.js';
import { renderStems } from './stems.js';
import { fromBase64 } from '../../../core/bundle.js';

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

// The track's sound for a freeze, from the song's start: { left, right, seconds }.
export async function renderFreeze(song, lane, progress = () => {}) {
  const span = L.freezeSpan(song.clips(), lane);
  if (!span) return null;
  const [start, end] = span;
  const engine = song.engine;
  let out;
  if (engine.native) {
    const messages = await song.offlineMessages({ freezing: lane });
    const from = Math.round(start * RATE), frames = Math.round(end * RATE) - from;
    await engine.renderKeep(messages, from, frames, progress, [lane]);
    out = await engine.stem(0);
  } else {
    // A copy of the song that renders the track at unity (the live one plays on unchanged).
    const s = Object.assign(Object.create(Object.getPrototypeOf(song)), song, { freezing: lane });
    const job = await s.renderJob(start, end);
    out = await renderLane(engine.wasm, job, lane, progress);
  }
  return { left: out.left, right: out.right, seconds: out.left.length / RATE };
}

// A frozen recording's file name in the song's Frozen folder.
export const frozenName = (t) => `${(t.name || `Track ${t.lane + 1}`).replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'Track'} (frozen).wav`;

// Freezes track `lane`: renders it, keeps the recording with the song (and, in the desktop
// app, in the song's Frozen folder), and marks the track frozen, one undo step. Resolves with
// the track's `frozen` field, or null when there was nothing to freeze.
export async function freezeTrack(song, lane, progress = () => {}) {
  const t = song.tracks()[lane];
  if (!L.canFreeze(t)) return null;
  const r = await renderFreeze(song, lane, progress);
  if (!r || !r.left.length) return null;
  const kept = await song.keepAudio(r.left, r.right);
  if (song.engine.native) {
    try {
      const title = song.room?.title || 'Untitled';
      await fetch(`/export?song=${encodeURIComponent(title)}&folder=Frozen&name=${encodeURIComponent(frozenName(t))}`, { method: 'POST', body: fromBase64(song.files[kept.media].data) });
    } catch { /* the song keeps the recording either way */ }
  }
  const frozen = { media: kept.media, at: 0, len: kept.seconds };
  await song.change('Freeze track', (w, roomId) => L.setFrozen(w, roomId, lane, frozen));
  return frozen;
}

export async function unfreezeTrack(song, lane) {
  if (!song.tracks()[lane]?.frozen) return false;
  await song.change('Unfreeze track', (w, roomId) => L.setFrozen(w, roomId, lane, null));
  return true;
}

// Flatten: the frozen recording becomes the track's clip (freezing first if it isn't).
export async function flattenTrack(song, lane, progress = () => {}) {
  let t = song.tracks()[lane];
  if (!t || t.group) return null;
  if (!t.frozen && !(await freezeTrack(song, lane, progress))) return null;
  t = song.tracks()[lane];
  return song.change('Flatten track', (w, roomId) => L.flattenTrack(w, roomId, lane, { seconds: t.frozen.len }));
}
