// Note generators and transformations, after Live 12's MIDI tools: three generators (Euclidean
// rhythm, Seed, Stacks) and three transformations (Strum, Flam, Arpeggiate). Pure functions on
// notes { p, t, d, v } (beats), tested in notegen.test.mjs. Generators add notes in a span and
// return { notes, ids } with the new ones selected; transformations work on the selection (or
// every note when nothing is selected), as notes.js does.

import { scope, MIN_LEN, inScale, snapToScale } from './notes.js';

const EPS = 1e-9;
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const vel = (v) => clamp(Math.round(v), 1, 127);
const added = (notes, more) => ({ notes: [...notes, ...more], ids: new Set(more.map((_, i) => notes.length + i)) });

// ---- Generators ----

// Which of `steps` steps carry one of `pulses` hits, spread as evenly as they go (the pattern
// Bjorklund's algorithm gives, up to rotation: Toussaint, "The Euclidean algorithm generates
// traditional musical rhythms", 2005), turned `rotate` steps later.
export function euclidPattern(steps, pulses, rotate = 0) {
  const n = Math.max(1, Math.round(steps));
  const k = clamp(Math.round(pulses), 0, n);
  const r = ((Math.round(rotate) % n) + n) % n;
  const out = Array.from({ length: n }, (_, i) => (i * k) % n < k);
  return out.map((_, i) => out[(i - r + n) % n]);
}

// A Euclidean rhythm on one pitch from beat `from` for `len` beats, one step per `grid`.
export function euclid(notes, { from = 0, len = 4, grid = 0.25, steps = 16, pulses = 5, rotate = 0, pitch = 36, v = 100, gate = 1 } = {}) {
  const pat = euclidPattern(steps, pulses, rotate);
  const more = [];
  for (let i = 0; i * grid < len - EPS; i++) {
    if (pat[i % pat.length]) more.push({ p: clamp(pitch, 0, 127), t: from + i * grid, d: Math.max(MIN_LEN, grid * gate), v: vel(v) });
  }
  return added(notes, more);
}

// Mulberry32, a small seeded generator (Tommy Ettinger, public domain): the same seed always
// gives the same notes, so Seed can be run again to get them back.
export function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// Seed: `count` notes at random grid steps in the span, at random pitches in the scale between
// `lo` and `hi`, with velocities around `v` (± `spread`), lengths of one to `longest` steps.
export function seed(notes, { from = 0, len = 4, grid = 0.25, count = 8, lo = 60, hi = 72, scale = null, v = 100, spread = 20, longest = 2, seed: s = 1 } = {}) {
  const r = rng(s);
  const steps = Math.max(1, Math.floor(len / grid + EPS));
  const pitches = [];
  for (let p = Math.min(lo, hi); p <= Math.max(lo, hi); p++) if (!scale || inScale(p, scale)) pitches.push(p);
  if (!pitches.length) pitches.push(scale ? snapToScale(lo, scale) : lo);
  const more = [];
  for (let i = 0; i < count; i++) {
    const step = Math.floor(r() * steps);
    const d = Math.min((1 + Math.floor(r() * longest)) * grid, len - step * grid);
    more.push({ p: pitches[Math.floor(r() * pitches.length)], t: from + step * grid, d: Math.max(MIN_LEN, d), v: vel(v + (r() * 2 - 1) * spread) });
  }
  more.sort((a, b) => a.t - b.t || a.p - b.p);
  return added(notes, more);
}

// The pitch `deg` scale degrees (0-based, may pass the octave) above the scale's root at or
// above `base`.
function degreePitch(base, deg, scale) {
  const st = stepsFor(scale);
  const root = scale?.root || 0;
  const oct = Math.floor(deg / st.length);
  const i = ((deg % st.length) + st.length) % st.length;
  const lowest = base - ((((base - root) % 12) + 12) % 12);
  return lowest + oct * 12 + st[i];
}

const MAJOR = [0, 2, 4, 5, 7, 9, 11];
function stepsFor(scale) {
  // inScale knows the scales; pick out the steps it accepts from the root.
  if (!scale) return MAJOR;
  const out = [];
  for (let k = 0; k < 12; k++) if (inScale((scale.root || 0) + k, scale)) out.push(k);
  return out.length ? out : MAJOR;
}

// Stacks: a chord on each scale degree of `degrees` (1-based, as in I–V–vi–IV), `each` beats
// apiece from `from`, `voices` notes stacked in thirds of the scale, the root in the octave of
// `base`.
export function stacks(notes, { from = 0, degrees = [1, 5, 6, 4], each = 4, voices = 3, base = 48, scale = null, v = 90 } = {}) {
  const more = [];
  degrees.forEach((dg, k) => {
    for (let j = 0; j < Math.max(1, voices); j++) {
      const p = degreePitch(base, dg - 1 + 2 * j, scale);
      if (p >= 0 && p <= 127) more.push({ p, t: from + k * each, d: each, v: vel(v) });
    }
  });
  return added(notes, more);
}

// ---- Transformations ----

// The selection's notes grouped into chords: those starting together (within `tol` beats).
function chords(notes, ids, tol = 1 / 64) {
  const s = [...scope(notes, ids)].filter((i) => notes[i]).sort((a, b) => notes[a].t - notes[b].t || notes[a].p - notes[b].p);
  const out = [];
  for (const i of s) {
    const last = out[out.length - 1];
    if (last && notes[i].t - notes[last[0]].t <= tol + EPS) last.push(i);
    else out.push([i]);
  }
  return out;
}

// Strum: each chord's notes start one after another, `step` beats apart, low to high (or high
// to low when `step` is negative); each keeps its end, so the chord still stops together.
export function strum(notes, ids, step = 1 / 32) {
  const out = notes.slice();
  for (const ch of chords(notes, ids)) {
    if (ch.length < 2) continue;
    const order = step >= 0 ? ch : ch.slice().reverse();
    order.forEach((i, k) => {
      const n = notes[i];
      const shift = Math.min(k * Math.abs(step), n.d - MIN_LEN);
      out[i] = { ...n, t: n.t + shift, d: n.d - shift };
    });
  }
  return out;
}

// Flam (Live's Ornament): a quieter grace note `gap` beats before each selected note, at its
// pitch (or `interval` semitones away), `soft` (0..1) of its velocity.
export function flam(notes, ids, { gap = 1 / 32, interval = 0, soft = 0.6 } = {}) {
  const more = [];
  for (const i of scope(notes, ids)) {
    const n = notes[i];
    if (!n) continue;
    const t = n.t - gap;
    if (t < -EPS) continue;
    more.push({ p: clamp(n.p + interval, 0, 127), t: Math.max(0, t), d: Math.max(MIN_LEN, Math.min(gap, n.d)), v: vel(n.v * soft) });
  }
  return { notes: [...notes, ...more], ids: new Set([...scope(notes, ids), ...more.map((_, k) => notes.length + k)]) };
}

// Arpeggiate: each chord becomes its notes one at a time, `grid` beats each, over the chord's
// length; `style` is up, down, updown or converge (outside in).
export function arpeggiate(notes, ids, { grid = 0.25, style = 'up', gate = 1 } = {}) {
  const groups = chords(notes, ids);
  const drop = new Set(groups.filter((g) => g.length > 1).flat());
  const keep = notes.map((n, i) => (drop.has(i) ? null : n)).filter(Boolean);
  const more = [];
  for (const g of groups) {
    if (g.length < 2) continue;
    const ps = g.map((i) => notes[i]).sort((a, b) => a.p - b.p);
    let seq = ps;
    if (style === 'down') seq = ps.slice().reverse();
    else if (style === 'updown') seq = [...ps, ...ps.slice(1, -1).reverse()];
    else if (style === 'converge') seq = ps.map((_, k) => ps[k % 2 ? ps.length - 1 - (k >> 1) : k >> 1]);
    const t0 = ps[0].t;
    const len = Math.max(...ps.map((n) => n.t + n.d)) - t0;
    for (let k = 0; k * grid < len - EPS; k++) {
      const n = seq[k % seq.length];
      more.push({ ...n, t: t0 + k * grid, d: Math.max(MIN_LEN, Math.min(grid * gate, len - k * grid)) });
    }
  }
  return { notes: [...keep, ...more], ids: new Set(more.map((_, k) => keep.length + k)) };
}
