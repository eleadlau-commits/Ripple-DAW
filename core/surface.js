// Control surface Custom Layouts (Push / Launchpad Custom Layouts): a saved mapping of a grid
// controller's 64 pads to notes, kept with the song, so a finger drumming layout or a chord
// layout comes back with it. The controller (app/web/lite/surface.js) plays them in its Custom
// mode; the Control Surface panel (surface-ui.js) edits them, each edit one undo step.
//
//   room.surfaceLayouts?  [{ id, name, pads: [64 × (0..127 | null)] }]   pads row by row from
//                         the top left (index 8 × row + column), null a pad that plays nothing.
//                         Absent: none. At most SURFACE_LAYOUTS_MAX.
// node --test core/tests/surface.test.js

import { newId, roomOf, updateRoom } from './model.js';

export const SURFACE_PADS = 64;
export const SURFACE_LAYOUTS_MAX = 16;

const padOf = (v) => (v == null || v === '' || !Number.isFinite(Number(v)) ? null : Math.max(0, Math.min(127, Math.round(Number(v)))));

// One layout as saved, made valid (null if it isn't one).
export function surfaceLayoutOf(x) {
  if (!x || typeof x !== 'object') return null;
  const pads = Array.from({ length: SURFACE_PADS }, (_, i) => padOf(Array.isArray(x.pads) ? x.pads[i] : null));
  return { id: typeof x.id === 'string' && x.id ? x.id : 'sl', name: typeof x.name === 'string' && x.name.trim() ? x.name.slice(0, 40) : 'Custom', pads };
}

// The song's layouts.
export function surfaceLayoutsOf(room) {
  return (Array.isArray(room?.surfaceLayouts) ? room.surfaceLayouts : []).map(surfaceLayoutOf).filter(Boolean).slice(0, SURFACE_LAYOUTS_MAX);
}

// Pads from rows of notes, top row first (for presets and tests): rows[r][c].
export const padsFromRows = (rows) => Array.from({ length: SURFACE_PADS }, (_, i) => padOf(rows[Math.floor(i / 8)]?.[i % 8]));

// A new layout (`pads` 64 notes, else every pad empty). Returns it.
export function addSurfaceLayout(world, roomId, { name = 'Custom', pads = [] } = {}, now = Date.now()) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const list = surfaceLayoutsOf(room);
  if (list.length >= SURFACE_LAYOUTS_MAX) return null;
  const made = surfaceLayoutOf({ id: newId('sl', now), name, pads });
  updateRoom(world, roomId, { surfaceLayouts: [...list, made] });
  return made;
}

// Changes layout `id`: its name, all its pads, or one pad ({ pad: index, note }). Returns it.
export function updateSurfaceLayout(world, roomId, id, changes) {
  const room = roomOf(world, roomId);
  const list = surfaceLayoutsOf(room);
  const i = list.findIndex((l) => l.id === id);
  if (i < 0) return null;
  const l = { ...list[i], pads: [...list[i].pads] };
  if (changes.name != null) l.name = changes.name;
  if (Array.isArray(changes.pads)) l.pads = changes.pads;
  if (Number.isInteger(changes.pad) && changes.pad >= 0 && changes.pad < SURFACE_PADS) l.pads[changes.pad] = padOf(changes.note);
  list[i] = surfaceLayoutOf(l);
  updateRoom(world, roomId, { surfaceLayouts: list });
  return list[i];
}

// Takes layout `id` away.
export function removeSurfaceLayout(world, roomId, id) {
  const room = roomOf(world, roomId);
  const list = surfaceLayoutsOf(room);
  const kept = list.filter((l) => l.id !== id);
  if (kept.length === list.length) return false;
  updateRoom(world, roomId, kept.length ? { surfaceLayouts: kept } : { surfaceLayouts: undefined });
  return true;
}
