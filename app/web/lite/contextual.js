// Contextual Browsing (Live 13's): the browser opened from a place in the set (a device's
// title, a mixer's device slot) shows only what fits there, the same kind first, as one list
// that the arrow keys run through: ↑ ↓ pick, ← → jump to the previous or next kind, Enter loads
// it there (in the device's place, or into the empty slot), Esc ends. The rules are plain
// functions (node --test app/web/lite/contextual.test.mjs); browser.js draws the list.
//
// The hook for any part of the page: openContextual(target), with target
//   { lane,            the track (L.RETURN_LANE + i a return, L.MASTER_LANE the master)
//     id?,             the device to replace (null: an empty slot)
//     kind?,           its kind (a device key, or an instrument's key)
//     inst?,           true for the track's own instrument
//     index?,          an empty slot's place in the track's devices (where a new one goes)
//     side?,           an empty slot's: 'audio' (default), 'midi' or 'instrument'
//     name? }          what the browser's bar calls it
// The mixer's device slots call it on a slot's click (devices.js calls it on a title's click).

import * as L from '../../../core/lite.js';

export const CONTEXT_EVENT = 'ripple:contextual';

// Opens the browser on what fits `target` (above). True when it was sent.
export function openContextual(target) {
  if (!target || typeof globalThis.dispatchEvent !== 'function' || typeof CustomEvent !== 'function') return false;
  globalThis.dispatchEvent(new CustomEvent(CONTEXT_EVENT, { detail: target }));
  return true;
}

const INSTRUMENT_RACKS = ['instrumentRack', 'drumRack', 'drums'];

// Where a kind goes: 'instrument', 'midi' or 'audio'.
export function sideOf(kind) {
  if (!kind) return 'audio';
  if (INSTRUMENT_RACKS.includes(kind) || L.INSTRUMENT_KINDS.includes(kind) || L.INSTRUMENT_DEVICES.includes(kind)) return 'instrument';
  if (kind === 'midiRack' || L.isMidiKind(kind)) return 'midi';
  return 'audio';
}

// A browser row's kind (the device or instrument it loads) and side; null for what loads none.
export function rowKind(n) {
  if (!n) return null;
  if (n.kind === 'preset') return n.preset?.kind ?? null;
  if (n.kind === 'instrument') return n.inst;
  if (n.kind === 'device' || n.kind === 'midifx') return n.device;
  if (n.kind === 'plugin') return 'plugin';
  if (n.kind === 'sample') return 'sample';
  return null;
}
export function rowSide(n) {
  if (!n) return null;
  if (n.kind === 'plugin') return n.plugin?.instrument ? 'instrument' : 'audio';
  if (n.kind === 'sample') return 'sample';
  const k = rowKind(n);
  return k ? sideOf(k) : null;
}

// The context a target stands for: { side, kind, lane, ret, master }.
export function contextOf(t) {
  const side = t.inst ? 'instrument' : t.kind ? sideOf(t.kind) : t.side || 'audio';
  return { ...t, side, kind: t.kind || null, ret: L.isReturnLane(t.lane), master: t.lane === L.MASTER_LANE };
}

// How well row `n` fits context `c`: 0 its own kind (and its presets), 1 another of its side,
// 2 a plug-in of its side, 3 a sample (for a Sampler); -1 it doesn't fit.
export function fit(n, c) {
  const side = rowSide(n);
  if (!side) return -1;
  if (side === 'sample') return c.side === 'instrument' && c.kind === 'sampler' ? 3 : -1;
  if (side !== c.side) return -1;
  // A return or the master takes audio effects only.
  if ((c.ret || c.master) && side !== 'audio') return -1;
  const k = rowKind(n);
  if (k === 'plugin') return 2;
  return k === c.kind ? 0 : 1;
}

// The rows of context `c` from `nodes` (in the browser's order): [{ id, rank, group }], the
// best fits first, each kind's rows together, one row per item.
export function contextRows(nodes, c) {
  const out = [];
  const seen = new Set();
  for (const n of nodes) {
    if (!n || n.unsearchable || n.kind === 'note') continue;
    const key = n.markKey || n.id;
    if (seen.has(key)) continue;
    const rank = fit(n, c);
    if (rank < 0) continue;
    seen.add(key);
    out.push({ id: n.id, rank, group: `${rank}:${rowKind(n)}`, i: out.length });
  }
  out.sort((a, b) => a.rank - b.rank || a.i - b.i);
  return out.map(({ id, rank, group }) => ({ id, rank, group }));
}

// ← → in the list: the first row of the next group (dir 1), or of this one (dir -1; of the one
// before when already on its first row). Returns an index.
export function stepGroup(rows, i, dir) {
  if (!rows.length) return 0;
  i = Math.max(0, Math.min(rows.length - 1, i));
  const g = rows[i].group;
  if (dir > 0) {
    let j = i;
    while (j < rows.length && rows[j].group === g) j++;
    return j < rows.length ? j : i;
  }
  let j = i;
  while (j > 0 && rows[j - 1].group === g) j--;
  if (j < i) return j;
  if (j === 0) return 0;
  const prev = rows[j - 1].group;
  while (j > 0 && rows[j - 1].group === prev) j--;
  return j;
}

// ---- Round four: the chain's end, the track header, the mixer's slots ----

// The empty place at the end of `owner`'s chain (a track, a return, the master; on `lane`):
// a MIDI track without an instrument takes one there; otherwise audio effects, after the rest.
export function chainEndTarget(owner, lane) {
  if (!owner || owner.group) return null;
  const midi = !!owner.instrument && !owner.ret && !owner.master;
  if (midi && !L.topInstrument(owner.devices || [])) return { lane, id: null, inst: true, kind: null, name: 'Instrument' };
  return { lane, id: null, index: null, side: 'audio', name: 'End of the chain' };
}

// The arrangement's track header: a MIDI track browses for its instrument (in its place), an
// audio track (or a return) into its chain's end. A group track has no chain of its own: null.
export function trackTarget(t, lane = t?.lane) {
  if (!t || t.group) return null;
  if (t.instrument && !t.ret && !t.master) {
    const top = L.topInstrument(t.devices || []);
    const kind = top?.kind ?? t.instrumentKind ?? 'synth';
    return { lane, id: null, inst: true, kind, name: top ? L.deviceName(top) : L.INSTRUMENTS[kind]?.name || 'Instrument' };
  }
  return chainEndTarget(t, lane);
}

// Where a drop at height `y` lands among rows whose [top, bottom] are `rects` (in the chain's
// order): before the first row whose middle is below it, else at the end. An index into the
// chain (insertDevice keeps an audio effect after the instrument and MIDI effects).
export function dropIndex(rects, y) {
  const i = rects.findIndex((r) => y < (r.top + r.bottom) / 2);
  return i < 0 ? rects.length : i;
}

// Right-click on a track's header (`.head[data-lane]` inside `el`) browses for that track.
// `trackOf(lane)` gives the track. Returns a function that undoes the wiring.
export function wireTrackHeads(el, trackOf) {
  const on = (e) => {
    const row = e.target.closest?.('.head[data-lane]');
    if (!row || e.target.closest('.knob, button, input, select')) return;
    const t = trackTarget(trackOf(Number(row.dataset.lane)), Number(row.dataset.lane));
    if (!t) return;
    e.preventDefault();
    openContextual(t);
  };
  el.addEventListener('contextmenu', on);
  return () => el.removeEventListener('contextmenu', on);
}
