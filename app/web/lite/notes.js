// Note maths for the piano roll, kept pure and tested (notes.test.mjs). Notes are { p, t, d, v }:
// pitch 0..127, start and length in beats, velocity 1..127. `ids` is a Set of indexes into the
// notes; an empty set means every note, as in Ableton when nothing is selected. Functions that
// only change notes return the new array (same order, so the selection stays); those that add or
// remove notes return { notes, ids } with the new selection.

import { SCALES } from '../../../core/lite.js';

export const MIN_LEN = 1 / 64;
const EPS = 1e-9;
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

export const snapBeat = (t, grid) => Math.round(t / grid) * grid;

// Every index when nothing is selected.
export const scope = (notes, ids) => (ids && ids.size ? ids : new Set(notes.map((_, i) => i)));
const picked = (notes, ids) => [...scope(notes, ids)].filter((i) => notes[i]).map((i) => notes[i]);
const mapSel = (notes, ids, f) => {
  const s = scope(notes, ids);
  return notes.map((n, i) => (s.has(i) ? f(n, i) : n));
};

// ---- Quantise ----

// Pulls starts (and/or ends) toward the grid by `amount` (0..1). Moving the start keeps the length
// unless the end is quantised too; an end never lands on or before its start.
export function quantize(notes, ids, { grid, amount = 1, start = true, end = false }) {
  const a = clamp(amount, 0, 1);
  return mapSel(notes, ids, (n) => {
    const t = start ? Math.max(0, n.t + a * (snapBeat(n.t, grid) - n.t)) : n.t;
    if (!end) return { ...n, t };
    const oldEnd = n.t + n.d;
    let target = snapBeat(oldEnd, grid);
    if (target <= t + EPS) target = (start ? snapBeat(t, grid) : t) + grid;
    const e = oldEnd + a * (target - oldEnd);
    return { ...n, t, d: Math.max(MIN_LEN, e - t) };
  });
}

// ---- Moving and transposing ----

// Moves the selection by dt beats and dp semitones as one block: it stops at the keyboard's ends
// and at zero instead of squashing a chord.
export function shift(notes, ids, dt, dp) {
  const sel = picked(notes, ids);
  if (!sel.length) return notes;
  const lo = Math.min(...sel.map((n) => n.p)), hi = Math.max(...sel.map((n) => n.p));
  const first = Math.min(...sel.map((n) => n.t));
  const p = clamp(dp, -lo, 127 - hi);
  const t = Math.max(dt, -first);
  return mapSel(notes, ids, (n) => ({ ...n, t: n.t + t, p: n.p + p }));
}

export const transpose = (notes, ids, dp) => shift(notes, ids, 0, dp);

// Moves the selection up or down by scale degrees (dir ±1, `times` steps); notes outside the
// scale go to the nearest one in that direction. Stops at the keyboard's ends as a block.
export function transposeInScale(notes, ids, dir, scale, times = 1) {
  const s = scope(notes, ids);
  let out = notes;
  for (let k = 0; k < times; k++) {
    const next = out.map((n, i) => (s.has(i) ? stepScale(n.p, dir, scale) : n.p));
    if (next.some((p, i) => s.has(i) && p === out[i].p)) break; // one hit the end
    out = out.map((n, i) => (s.has(i) ? { ...n, p: next[i] } : n));
  }
  return out;
}

// Longer or shorter by `dd` beats, never below one grid step (`min`).
export const stretchLength = (notes, ids, dd, min = MIN_LEN) => mapSel(notes, ids, (n) => ({ ...n, d: Math.max(min, n.d + dd) }));

// ---- Velocity ----

export const clampVel = (v) => clamp(Math.round(v), 1, 127);

// Every selected note's velocity moved by dv (relative, as Ableton does for a multi-selection).
export const addVelocity = (notes, ids, dv) => mapSel(notes, ids, (n) => ({ ...n, v: clampVel(n.v + dv) }));
export const setVelocity = (notes, ids, v) => mapSel(notes, ids, (n) => ({ ...n, v: clampVel(v) }));

// The selection's velocity: { lo, hi } (equal when they all match), or null with no notes.
export function velocityOf(notes, ids) {
  const sel = picked(notes, ids);
  if (!sel.length) return null;
  return { lo: Math.min(...sel.map((n) => n.v)), hi: Math.max(...sel.map((n) => n.v)) };
}

// ---- Edits ----

// Copies of the selection placed right after it (its span rounded up to the grid).
export function duplicate(notes, ids, grid) {
  const sel = picked(notes, ids);
  if (!sel.length) return { notes, ids: new Set() };
  const from = Math.min(...sel.map((n) => n.t));
  const span = Math.max(...sel.map((n) => n.t + n.d)) - from;
  const by = Math.max(grid, Math.ceil(span / grid - EPS) * grid);
  const copies = sel.map((n) => ({ ...n, t: n.t + by }));
  return { notes: [...notes, ...copies], ids: new Set(copies.map((_, i) => notes.length + i)) };
}

// Each note lasts until the next start in the selection; the last ones keep their length.
export function legato(notes, ids) {
  const starts = [...new Set(picked(notes, ids).map((n) => n.t))].sort((a, b) => a - b);
  return mapSel(notes, ids, (n) => {
    const next = starts.find((t) => t > n.t + EPS);
    return next == null ? n : { ...n, d: next - n.t };
  });
}

// Mirrors the selection in time across its own span.
export function reverse(notes, ids) {
  const sel = picked(notes, ids);
  if (!sel.length) return notes;
  const a = Math.min(...sel.map((n) => n.t)), b = Math.max(...sel.map((n) => n.t + n.d));
  return mapSel(notes, ids, (n) => ({ ...n, t: Math.max(0, a + b - (n.t + n.d)) }));
}

// Turns the selection upside down between its lowest and highest notes.
export function invert(notes, ids) {
  const sel = picked(notes, ids);
  if (!sel.length) return notes;
  const lo = Math.min(...sel.map((n) => n.p)), hi = Math.max(...sel.map((n) => n.p));
  return mapSel(notes, ids, (n) => ({ ...n, p: lo + hi - n.p }));
}

// Cuts each selected note at every grid line inside it.
export function split(notes, ids, grid) {
  const s = scope(notes, ids);
  const out = [];
  const sel = new Set();
  notes.forEach((n, i) => {
    if (!s.has(i)) { out.push(n); return; }
    const end = n.t + n.d;
    let t = n.t;
    for (let g = Math.floor(n.t / grid + EPS) * grid + grid; g < end - EPS; g += grid) {
      if (g - t >= MIN_LEN - EPS) { sel.add(out.length); out.push({ ...n, t, d: g - t }); t = g; }
    }
    sel.add(out.length);
    out.push({ ...n, t, d: end - t });
  });
  return { notes: out, ids: sel };
}

// Joins the selected notes of each pitch into one, from the first start to the last end, with the
// first note's velocity.
export function join(notes, ids) {
  const s = scope(notes, ids);
  const byPitch = new Map();
  notes.forEach((n, i) => { if (s.has(i)) byPitch.set(n.p, [...(byPitch.get(n.p) || []), n]); });
  const out = notes.filter((_, i) => !s.has(i));
  const sel = new Set();
  for (const group of byPitch.values()) {
    group.sort((a, b) => a.t - b.t);
    const t = group[0].t;
    sel.add(out.length);
    out.push({ ...group[0], t, d: Math.max(...group.map((n) => n.t + n.d)) - t });
  }
  return { notes: out, ids: sel };
}

// ---- Scales ----

const stepsOf = (scale) => (SCALES[scale?.mode] || SCALES.major).steps;
const degree = (p, root) => (((p - root) % 12) + 12) % 12;

export const inScale = (p, scale) => stepsOf(scale).includes(degree(p, scale?.root || 0));

// The nearest pitch in the scale (a tie goes down), kept on the keyboard.
export function snapToScale(p, scale) {
  for (let d = 0; d < 12; d++) {
    if (p - d >= 0 && inScale(p - d, scale)) return p - d;
    if (p + d <= 127 && inScale(p + d, scale)) return p + d;
  }
  return p;
}

// The next pitch in the scale above (dir 1) or below (dir -1), or p at the keyboard's end.
export function stepScale(p, dir, scale) {
  for (let q = p + dir; q >= 0 && q <= 127; q += dir) if (inScale(q, scale)) return q;
  return p;
}

// The rows the roll shows, highest first: every pitch, only those with notes (fold), or only
// those in the scale (fold to scale).
export function rowsOf(notes, fold, scale) {
  const all = Array.from({ length: 128 }, (_, i) => 127 - i);
  if (fold === 'notes') {
    const used = new Set(notes.map((n) => n.p));
    const rows = all.filter((p) => used.has(p));
    return rows.length ? rows : all;
  }
  if (fold === 'scale') return all.filter((p) => inScale(p, scale));
  return all;
}

// Indexes of the notes overlapping a box (t0..t1 in beats, p0..p1 pitches, either order).
export function inBox(notes, t0, t1, p0, p1) {
  const [ta, tb] = t0 < t1 ? [t0, t1] : [t1, t0];
  const [pa, pb] = p0 < p1 ? [p0, p1] : [p1, p0];
  return new Set(notes.map((n, i) => (n.p >= pa && n.p <= pb && n.t < tb && n.t + n.d > ta ? i : -1)).filter((i) => i >= 0));
}

// ---- Chance and velocity range (core/lite.js noteOdds) ----

// Sets the selection's chance (0..100 %); 100 takes it off.
export const setChance = (notes, ids, pct) => mapSel(notes, ids, (n) => {
  const rest = { ...n };
  delete rest.chance;
  const c = clamp(Math.round(pct), 0, 100);
  return c >= 100 ? rest : { ...rest, chance: c / 100 };
});

// Sets the selection's velocity range (-127..127); 0 takes it off.
export const setVelRange = (notes, ids, r) => mapSel(notes, ids, (n) => {
  const rest = { ...n };
  delete rest.velRange;
  const v = clamp(Math.round(r), -127, 127);
  return v === 0 ? rest : { ...rest, velRange: v };
});

// The selection's lowest and highest chance in per cent, or null for none.
export function chanceOf(notes, ids) {
  const cs = picked(notes, ids).map((n) => Math.round((n.chance ?? 1) * 100));
  return cs.length ? { lo: Math.min(...cs), hi: Math.max(...cs) } : null;
}

// The selection's lowest and highest velocity range, or null for none.
export function velRangeOf(notes, ids) {
  const rs = picked(notes, ids).map((n) => n.velRange || 0);
  return rs.length ? { lo: Math.min(...rs), hi: Math.max(...rs) } : null;
}
