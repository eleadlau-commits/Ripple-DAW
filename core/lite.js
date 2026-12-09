// Ripple Lite's view of a song: tracks, clips and tempo, read from and written to the same song
// format Flowstate uses (model.js, format 2). Lite only adds fields, never renames one:
//
//   room.tracks  [{ lane, name?, color?, gain?, pan?, mute?, solo?, sends?, eq?, comp? }]
//                only lanes someone changed; sends [A, B] linear 0..1 (post-fader);
//                eq { on, cut, lowFreq, low, midFreq, mid, midQ, highFreq, high } (Hz, dB);
//                comp { on, threshold, ratio, attack, release, knee, makeup } (dB, ms)
//   room.returns [{ gain, pan, mute, reverb }, { gain, pan, mute, delay }]   A and B
//                reverb { size, damp, width, predelay (ms) }; delay { beats, feedback, pingPong, tone }
//   room.tempo   { bpm, beats, startOffset }                           seconds stay the stored unit
//   room.loop    { start, end, on }                                    seconds; the loop brace
//   room.master  { gain }                                              linear, 0 to 4
//   memo item    trim: { start, end } (seconds into the take), fade: { in, out } (seconds), gain
//
// A Flowstate recording on the time scale (a memo with `at` set) is a clip; its `lane` is its
// track. Recordings free on the canvas (`at` null) are Lite's bin. Flowstate ignores the fields it
// doesn't know, so a song saved by Lite still opens there unchanged.

import { activeTake, itemOf, itemsIn, newId, roomOf, updateItem, updateRoom } from './model.js';

export const RATE = 48000; // Ripple's one sample rate
export const MIN_TRACKS = 8;
export const MAX_TRACKS = 64;

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);

export const TRACK_COLORS = ['#46d1e0', '#6f8cff', '#b77dff', '#ff7ac6', '#ff6b6b', '#ffb547', '#f5e663', '#5ee3a1'];

export function tempoOf(room) {
  const t = room?.tempo || {};
  return {
    bpm: clamp(num(t.bpm, 120), 20, 999),
    beats: clamp(Math.round(num(t.beats, 4)), 1, 16),
    startOffset: Math.max(0, num(t.startOffset, 0)),
  };
}

export function setTempo(world, roomId, changes) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  updateRoom(world, roomId, { tempo: tempoOf({ tempo: { ...tempoOf(room), ...changes } }) });
  return tempoOf(room);
}

// ---- Effects ----

export const RETURNS = [{ key: 'A', name: 'Reverb' }, { key: 'B', name: 'Delay' }];

export function eqOf(e) {
  return {
    on: !!e?.on,
    cut: clamp(num(e?.cut, 0), 0, 1000),
    lowFreq: clamp(num(e?.lowFreq, 120), 20, 1000),
    low: clamp(num(e?.low, 0), -24, 24),
    midFreq: clamp(num(e?.midFreq, 1000), 50, 18000),
    mid: clamp(num(e?.mid, 0), -24, 24),
    midQ: clamp(num(e?.midQ, 0.9), 0.1, 18),
    highFreq: clamp(num(e?.highFreq, 8000), 1000, 20000),
    high: clamp(num(e?.high, 0), -24, 24),
  };
}

export function compOf(c) {
  return {
    on: !!c?.on,
    threshold: clamp(num(c?.threshold, -18), -60, 0),
    ratio: clamp(num(c?.ratio, 4), 1, 100),
    attack: clamp(num(c?.attack, 10), 0.1, 300),
    release: clamp(num(c?.release, 120), 5, 3000),
    knee: clamp(num(c?.knee, 6), 0, 24),
    makeup: clamp(num(c?.makeup, 0), -12, 36),
  };
}

export const reverbOf = (r) => ({
  size: clamp(num(r?.size, 0.7), 0, 1),
  damp: clamp(num(r?.damp, 0.4), 0, 1),
  width: clamp(num(r?.width, 1), 0, 1),
  predelay: clamp(num(r?.predelay, 20), 0, 200),
});

export const delayOf = (d) => ({
  beats: clamp(num(d?.beats, 0.75), 1 / 16, 4),
  feedback: clamp(num(d?.feedback, 0.35), 0, 0.95),
  pingPong: d?.pingPong !== false,
  tone: clamp(num(d?.tone, 6000), 200, 20000),
});

const sendsOf = (s) => RETURNS.map((_, i) => clamp(num(Array.isArray(s) ? s[i] : 0, 0), 0, 1));

function normTrack(saved, lane) {
  return {
    lane,
    name: typeof saved?.name === 'string' && saved.name.trim() ? saved.name.trim().slice(0, 60) : `Track ${lane + 1}`,
    color: saved?.color || TRACK_COLORS[lane % TRACK_COLORS.length],
    gain: clamp(num(saved?.gain, 1), 0, 4),
    pan: clamp(num(saved?.pan, 0), -1, 1),
    mute: !!saved?.mute,
    solo: !!saved?.solo,
    sends: sendsOf(saved?.sends),
    eq: eqOf(saved?.eq),
    comp: compOf(saved?.comp),
  };
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// Every track the song shows: at least MIN_TRACKS, and enough for every lane in use.
export function tracksOf(world, roomId) {
  const room = roomOf(world, roomId);
  if (!room) return [];
  const saved = new Map((Array.isArray(room.tracks) ? room.tracks : []).filter((t) => Number.isInteger(t?.lane)).map((t) => [t.lane, t]));
  const used = itemsIn(world, roomId).filter((i) => i.kind === 'memo' && i.at != null).map((i) => i.lane || 0);
  const count = clamp(Math.max(MIN_TRACKS, ...used.map((l) => l + 1), ...[...saved.keys()].map((l) => l + 1)), MIN_TRACKS, MAX_TRACKS);
  return Array.from({ length: count }, (_, lane) => normTrack(saved.get(lane), lane));
}

// Changes one track's settings; only what differs from the defaults is stored.
export function setTrack(world, roomId, lane, changes) {
  const room = roomOf(world, roomId);
  if (!room || !Number.isInteger(lane) || lane < 0 || lane >= MAX_TRACKS) return null;
  const list = Array.isArray(room.tracks) ? room.tracks.filter((t) => t?.lane !== lane) : [];
  const current = (Array.isArray(room.tracks) ? room.tracks : []).find((t) => t?.lane === lane) || {};
  const merged = { ...current, ...changes };
  // EQ and compressor changes are merged into the settings already there.
  const now = normTrack(current, lane);
  if (changes.eq) merged.eq = { ...now.eq, ...changes.eq };
  if (changes.comp) merged.comp = { ...now.comp, ...changes.comp };
  const next = normTrack(merged, lane);
  const base = normTrack(null, lane);
  const stored = { lane };
  for (const k of ['name', 'color', 'gain', 'pan', 'mute', 'solo', 'sends', 'eq', 'comp']) if (!same(next[k], base[k])) stored[k] = next[k];
  if (Object.keys(stored).length > 1) list.push(stored);
  list.sort((a, b) => a.lane - b.lane);
  updateRoom(world, roomId, { tracks: list });
  return next;
}

// A recording on the time scale as a clip, or null. Times in seconds.
export function clipOf(item) {
  if (item?.kind !== 'memo' || item.at == null) return null;
  const take = activeTake(item);
  if (!take?.media) return null;
  const length = Math.max(0, num(take.seconds, num(item.seconds, 0)));
  const start = clamp(num(item.trim?.start, 0), 0, length);
  const end = clamp(num(item.trim?.end, length), start, length);
  const len = end - start;
  return {
    id: item.id,
    lane: Math.max(0, Math.round(num(item.lane, 0))),
    at: Math.max(0, num(item.at, 0)),
    media: take.media,
    take: take.id,
    length,
    offset: start,
    len,
    gain: clamp(num(item.gain, 1), 0, 4),
    fadeIn: clamp(num(item.fade?.in, 0), 0, len),
    fadeOut: clamp(num(item.fade?.out, 0), 0, len),
    name: (item.text || take.name || 'Recording').slice(0, 80),
  };
}

export const clipsOf = (world, roomId) => itemsIn(world, roomId).filter((i) => !i.binned).map(clipOf).filter(Boolean);

// Recordings not on the time scale: Lite's bin, ready to drag onto a track.
export const binOf = (world, roomId) => itemsIn(world, roomId).filter((i) => i.kind === 'memo' && i.at == null && !i.binned && activeTake(i));

export function moveClip(world, itemId, { at, lane }) {
  const changes = {};
  if (at != null) changes.at = Math.max(0, Math.round(num(at, 0) * 1000) / 1000);
  if (lane != null) changes.lane = clamp(Math.round(num(lane, 0)), 0, MAX_TRACKS - 1);
  return updateItem(world, itemId, changes);
}

export function trimClip(world, itemId, { start, end }) {
  return updateItem(world, itemId, { trim: { start: Math.max(0, num(start, 0)), end: Math.max(0, num(end, 0)) } });
}

export function fadeClip(world, itemId, { fadeIn, fadeOut }) {
  return updateItem(world, itemId, { fade: { in: Math.max(0, num(fadeIn, 0)), out: Math.max(0, num(fadeOut, 0)) } });
}

const ms = (t) => Math.round(t * 1000) / 1000;

// The loop brace. Off with no length until someone sets it.
export function loopOf(room) {
  const l = room?.loop || {};
  const start = Math.max(0, num(l.start, 0));
  const end = Math.max(start, num(l.end, start));
  return { start, end, on: !!l.on && end > start };
}

export function setLoop(world, roomId, changes) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const next = { ...loopOf(room), ...changes };
  const start = ms(Math.max(0, num(next.start, 0)));
  const end = ms(Math.max(start, num(next.end, start)));
  updateRoom(world, roomId, { loop: { start, end, on: !!next.on && end > start } });
  return loopOf(roomOf(world, roomId));
}

export const masterOf = (room) => ({ gain: clamp(num(room?.master?.gain, 1), 0, 4) });

export function setMaster(world, roomId, { gain }) {
  if (!roomOf(world, roomId)) return null;
  updateRoom(world, roomId, { master: { gain: clamp(num(gain, 1), 0, 4) } });
  return masterOf(roomOf(world, roomId));
}

// The two return tracks: A with the reverb, B with the delay.
export function returnsOf(room) {
  const saved = Array.isArray(room?.returns) ? room.returns : [];
  return RETURNS.map((r, i) => {
    const x = saved[i] || {};
    const out = { ...r, gain: clamp(num(x.gain, 1), 0, 4), pan: clamp(num(x.pan, 0), -1, 1), mute: !!x.mute };
    if (i === 0) out.reverb = reverbOf(x.reverb);
    else out.delay = delayOf(x.delay);
    return out;
  });
}

// Changes one return's settings (reverb or delay changes are merged into what is there).
export function setReturn(world, roomId, index, changes) {
  const room = roomOf(world, roomId);
  if (!room || !RETURNS[index]) return null;
  const list = returnsOf(room).map(({ key, name, ...rest }) => rest);
  const cur = list[index];
  const next = { ...cur, ...changes };
  if (changes.reverb) next.reverb = reverbOf({ ...cur.reverb, ...changes.reverb });
  if (changes.delay) next.delay = delayOf({ ...cur.delay, ...changes.delay });
  list[index] = next;
  updateRoom(world, roomId, { returns: list });
  return returnsOf(roomOf(world, roomId))[index];
}

// Gain in decibels and back. Silence is -Infinity dB.
export const toDb = (g) => (g > 0 ? 20 * Math.log10(g) : -Infinity);
export const fromDb = (db) => (db <= -70 ? 0 : 10 ** (db / 20));

// A copy of a clip placed at `at` on `lane` (both optional). It shares the original's audio.
export function copyClip(world, itemId, { at, lane } = {}, now = Date.now()) {
  const src = itemOf(world, itemId);
  if (!src) return null;
  const copy = JSON.parse(JSON.stringify(src));
  copy.id = newId('i', now);
  copy.created = now;
  copy.updated = now;
  copy.x = num(src.x, 200) + 24;
  copy.y = num(src.y, 160) + 24;
  if (at != null) copy.at = ms(Math.max(0, num(at, 0)));
  if (lane != null) copy.lane = clamp(Math.round(num(lane, 0)), 0, MAX_TRACKS - 1);
  world.items.push(copy);
  return copy;
}

// Splits a clip at time `t` (seconds on the time scale). The left part keeps the item; the right
// part is a new item. Returns it, or null when `t` isn't inside the clip.
export function splitClip(world, itemId, t, now = Date.now()) {
  const c = clipOf(itemOf(world, itemId));
  if (!c || t <= c.at + 0.001 || t >= c.at + c.len - 0.001) return null;
  const cut = c.offset + (t - c.at);
  const right = copyClip(world, itemId, { at: t }, now);
  right.trim = { start: ms(cut), end: ms(c.offset + c.len) };
  right.fade = { in: 0, out: c.fadeOut };
  updateItem(world, itemId, { trim: { start: c.offset, end: ms(cut) }, fade: { in: c.fadeIn, out: 0 } }, now);
  return right;
}

// Drags one edge of a clip to time `t`. The left edge moves the clip's start and its trim
// together, so the audio stays where it was on the time scale.
export function resizeClip(world, itemId, edge, t) {
  const c = clipOf(itemOf(world, itemId));
  if (!c) return null;
  const MIN = 0.01;
  if (edge === 'start') {
    const at = clamp(t, c.at - c.offset, c.at + c.len - MIN);
    const start = c.offset + (at - c.at);
    return updateItem(world, itemId, { at: ms(Math.max(0, at)), trim: { start: ms(start), end: ms(c.offset + c.len) } });
  }
  const end = clamp(c.offset + (t - c.at), c.offset + MIN, c.length);
  return updateItem(world, itemId, { trim: { start: c.offset, end: ms(end) } });
}

// The song's end: the last clip's end, in seconds.
export const endOf = (clips) => clips.reduce((m, c) => Math.max(m, c.at + c.len), 0);

// Whether a track sounds, given every track's mute and solo.
export function audible(tracks, lane) {
  const anySolo = tracks.some((t) => t.solo);
  const t = tracks[lane];
  return !!t && !t.mute && (!anySolo || t.solo);
}
