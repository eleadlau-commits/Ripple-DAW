// Ripple Lite's view of a song: tracks, clips and tempo, read from and written to the same song
// format Flowstate uses (model.js, format 2). Lite only adds fields, never renames one:
//
//   room.tracks  [{ lane, name?, color?, gain?, pan?, mute?, solo? }]   only lanes someone changed
//   room.tempo   { bpm, beats, startOffset }                           seconds stay the stored unit
//   memo item    trim: { start, end } (seconds into the take), fade: { in, out } (seconds), gain
//
// A Flowstate recording on the time scale (a memo with `at` set) is a clip; its `lane` is its
// track. Recordings free on the canvas (`at` null) are Lite's bin. Flowstate ignores the fields it
// doesn't know, so a song saved by Lite still opens there unchanged.

import { activeTake, itemsIn, roomOf, updateItem, updateRoom } from './model.js';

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

function normTrack(saved, lane) {
  return {
    lane,
    name: typeof saved?.name === 'string' && saved.name.trim() ? saved.name.trim().slice(0, 60) : `Track ${lane + 1}`,
    color: saved?.color || TRACK_COLORS[lane % TRACK_COLORS.length],
    gain: clamp(num(saved?.gain, 1), 0, 4),
    pan: clamp(num(saved?.pan, 0), -1, 1),
    mute: !!saved?.mute,
    solo: !!saved?.solo,
  };
}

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
  const next = normTrack({ ...current, ...changes }, lane);
  const base = normTrack(null, lane);
  const stored = { lane };
  for (const k of ['name', 'color', 'gain', 'pan', 'mute', 'solo']) if (next[k] !== base[k]) stored[k] = next[k];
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

// The song's end: the last clip's end, in seconds.
export const endOf = (clips) => clips.reduce((m, c) => Math.max(m, c.at + c.len), 0);

// Whether a track sounds, given every track's mute and solo.
export function audible(tracks, lane) {
  const anySolo = tracks.some((t) => t.solo);
  const t = tracks[lane];
  return !!t && !t.mute && (!anySolo || t.solo);
}
