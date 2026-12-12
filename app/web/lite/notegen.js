// Note generators and transformations, after Live 12's MIDI tools: generators Euclidean rhythm,
// Seed, Stacks, Rhythm and Shape; transformations Strum, Flam, Arpeggiate, Connect, Recombine,
// Span, Time Warp, Velocity Shaper, Chop, Glissando, LFO and Ornament (as Live 12's manual
// describes each; the maths is our own). Pure functions on
// notes { p, t, d, v } (beats), tested in notegen.test.mjs. Generators add notes in a span and
// return { notes, ids } with the new ones selected; transformations work on the selection (or
// every note when nothing is selected), as notes.js does.

import { scope, MIN_LEN, inScale, snapToScale } from './notes.js';

import { NOTE_EXPR } from '../../../core/lite.js';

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

// ---- Live 12's other generators ----

// Rhythm: a repeating pattern on one pitch, `steps` steps of `grid` beats (repeated over the
// span). `density` (0..1) is the share of steps that play, picked by `pattern` (a seed: the same
// one always gives the same rhythm; step 0 always plays); `shift` turns it later by steps;
// `split` (1..4) cuts each hit into that many; every `accentEvery`-th hit is played at `accent`,
// the rest at `v`.
export function rhythm(notes, { from = 0, len = 4, grid = 0.25, steps = 16, density = 0.5, pattern = 1, shift = 0, split = 1, pitch = 36, v = 90, accent = 120, accentEvery = 4, gate = 0.9 } = {}) {
  const n = Math.max(1, Math.round(steps));
  const r = rng(pattern);
  // Each step's weight decides it: the downbeat first, then the off-beats by a seeded shuffle.
  const order = Array.from({ length: n - 1 }, (_, i) => i + 1).map((i) => [i, r() + (i % 4 === 0 ? 1 : i % 2 === 0 ? 0.5 : 0)]).sort((a, b) => b[1] - a[1]).map(([i]) => i);
  const hits = new Set([0, ...order.slice(0, Math.max(0, Math.round(clamp(density, 0, 1) * n) - 1))]);
  const sh = ((Math.round(shift) % n) + n) % n;
  const on = Array.from({ length: n }, (_, i) => hits.has((i - sh + n) % n));
  const parts = clamp(Math.round(split), 1, 4);
  const more = [];
  let k = 0;
  for (let i = 0; i * grid < len - EPS; i++) {
    if (!on[i % n]) continue;
    const vv = accentEvery > 0 && k % accentEvery === 0 ? accent : v;
    k++;
    for (let j = 0; j < parts; j++) {
      const t = from + i * grid + (j * grid) / parts;
      more.push({ p: clamp(pitch, 0, 127), t, d: Math.max(MIN_LEN, (grid / parts) * gate), v: vel(vv) });
    }
  }
  return added(notes, more);
}

// The shapes Shape follows, 0..1 over 0..1.
export const SHAPES = {
  rise: (x) => x,
  fall: (x) => 1 - x,
  arch: (x) => Math.sin(Math.PI * x),
  valley: (x) => 1 - Math.sin(Math.PI * x),
  wave: (x) => 0.5 - 0.5 * Math.cos(2 * Math.PI * x * 2),
  zigzag: (x) => 1 - Math.abs(((x * 4) % 2) - 1),
};

// Shape: a line of notes, one per `grid` step (or fewer: `density` 0..1 keeps that share, by a
// seed), whose pitches follow `shape` from `lo` to `hi` (in the scale when there is one), with
// `jitter` semitones of seeded wobble. `tie` joins steps that land on the same pitch.
export function shape(notes, { from = 0, len = 4, grid = 0.25, shape: name = 'arch', lo = 60, hi = 72, scale = null, density = 1, jitter = 0, tie = true, v = 100, seed: s = 1 } = {}) {
  const f = SHAPES[name] || SHAPES.arch;
  const r = rng(s);
  const count = Math.max(1, Math.floor(len / grid + EPS));
  const more = [];
  for (let i = 0; i < count; i++) {
    const keep = r() < clamp(density, 0, 1) + EPS;
    const wob = (r() * 2 - 1) * jitter;
    if (!keep) continue;
    const x = count > 1 ? i / (count - 1) : 0;
    let p = clamp(Math.round(lo + f(x) * (hi - lo) + wob), 0, 127);
    if (scale) p = snapToScale(p, scale);
    const t = from + i * grid;
    const last = more[more.length - 1];
    if (tie && last && last.p === p && Math.abs(last.t + last.d - t) < EPS) last.d += grid;
    else more.push({ p, t, d: grid, v: vel(v) });
  }
  return added(notes, more);
}

// ---- Live 12's other transformations ----

const selected = (notes, ids) => [...scope(notes, ids)].filter((i) => notes[i]).sort((a, b) => notes[a].t - notes[b].t || notes[a].p - notes[b].p);

// Connect: where the selection leaves a gap between one note's end and the next start, notes of
// `rate` beats fill it, stepping in pitch from the one to the next (through the scale when there
// is one), at the earlier note's velocity times `soft`. `density` (0..1) keeps that share of
// them, by a seed.
export function connect(notes, ids, { rate = 0.25, scale = null, density = 1, soft = 0.8, seed: s = 1 } = {}) {
  const sel = selected(notes, ids);
  const r = rng(s);
  const more = [];
  for (let k = 0; k + 1 < sel.length; k++) {
    const a = notes[sel[k]], b = notes[sel[k + 1]];
    const end = a.t + a.d;
    if (b.t - end < rate - EPS) continue;
    const count = Math.floor((b.t - end) / rate + EPS);
    for (let j = 0; j < count; j++) {
      if (r() >= clamp(density, 0, 1) + EPS) continue;
      let p = Math.round(a.p + ((b.p - a.p) * (j + 1)) / (count + 1));
      if (scale) p = snapToScale(p, scale);
      more.push({ p: clamp(p, 0, 127), t: end + j * rate, d: Math.max(MIN_LEN, rate), v: vel(a.v * soft) });
    }
  }
  return { notes: [...notes, ...more], ids: new Set([...scope(notes, ids), ...more.map((_, k) => notes.length + k)]) };
}

// Recombine: one quality of the selection (`what`: pitch, length or velocity), in time order,
// moved round between its notes: `mode` rotate (by `by` places), mirror (the last's to the
// first) or shuffle (by a seed). Where the notes are stays.
export function recombine(notes, ids, { what = 'pitch', mode = 'rotate', by = 1, seed: s = 1 } = {}) {
  const sel = selected(notes, ids);
  if (sel.length < 2) return notes;
  const key = what === 'length' ? 'd' : what === 'velocity' ? 'v' : 'p';
  let vals = sel.map((i) => notes[i][key]);
  if (mode === 'mirror') vals = vals.reverse();
  else if (mode === 'shuffle') {
    const r = rng(s);
    for (let i = vals.length - 1; i > 0; i--) { const j = Math.floor(r() * (i + 1)); [vals[i], vals[j]] = [vals[j], vals[i]]; }
  } else {
    const m = ((Math.round(by) % vals.length) + vals.length) % vals.length;
    vals = vals.map((_, i) => vals[(i - m + vals.length) % vals.length]);
  }
  const out = notes.slice();
  sel.forEach((i, k) => { out[i] = { ...notes[i], [key]: vals[k] }; });
  return out;
}

// Span: the selection's lengths. `mode` legato (each note to the next start, plus `offset`
// beats: below 0 leaves a gap, above it overlaps), tenuto (each to `amount` of the way to the
// next start) or staccato (each `amount` of its own length). The last notes keep theirs in
// legato and tenuto. `vary` (0..1) shortens each at random by up to that share, by a seed.
export function span(notes, ids, { mode = 'legato', offset = 0, amount = 0.5, vary = 0, seed: s = 1 } = {}) {
  const sel = selected(notes, ids);
  const starts = [...new Set(sel.map((i) => notes[i].t))].sort((a, b) => a - b);
  const r = rng(s);
  const out = notes.slice();
  for (const i of sel) {
    const n = notes[i];
    const next = starts.find((t) => t > n.t + EPS);
    let d = n.d;
    if (mode === 'staccato') d = n.d * clamp(amount, 0, 1);
    else if (next != null) d = mode === 'tenuto' ? (next - n.t) * clamp(amount, 0, 1) : next - n.t + offset;
    d *= 1 - clamp(vary, 0, 1) * r();
    out[i] = { ...n, d: Math.max(MIN_LEN, d) };
  }
  return out;
}

// Time Warp: the selection's span played faster then slower (`amount` above 0: ritardando,
// the notes bunch at the start) or the other way (below 0: accelerando), its two ends staying:
// position x (0..1) moves to x ** 2^amount. Lengths follow the warp, so a note keeps its end
// where it was warped to. `quantize` (beats, 0 off) puts the warped starts on a grid.
export function timeWarp(notes, ids, { amount = 0.5, quantize = 0 } = {}) {
  const sel = selected(notes, ids);
  if (sel.length < 2) return notes;
  const a = Math.min(...sel.map((i) => notes[i].t)), b = Math.max(...sel.map((i) => notes[i].t + notes[i].d));
  const len = b - a;
  if (!(len > EPS)) return notes;
  const k = 2 ** clamp(amount, -3, 3);
  const warp = (t) => a + len * clamp((t - a) / len, 0, 1) ** k;
  const out = notes.slice();
  for (const i of sel) {
    const n = notes[i];
    let t = warp(n.t);
    if (quantize > 0) t = Math.max(a, Math.round((t - a) / quantize) * quantize + a);
    const e = warp(n.t + n.d);
    out[i] = { ...n, t, d: Math.max(MIN_LEN, e - t) };
  }
  return out;
}

// Velocity Shaper: the selection's velocities follow `shape` (SHAPES' names, or ramp up and
// down) across its span from `lo` to `hi`, mixed with their own by `amount` (0..1).
export function velocityShaper(notes, ids, { shape: name = 'rise', lo = 40, hi = 127, amount = 1 } = {}) {
  const sel = selected(notes, ids);
  if (!sel.length) return notes;
  const f = SHAPES[name] || SHAPES.rise;
  const a = Math.min(...sel.map((i) => notes[i].t)), b = Math.max(...sel.map((i) => notes[i].t));
  const m = clamp(amount, 0, 1);
  const out = notes.slice();
  for (const i of sel) {
    const n = notes[i];
    const x = b > a + EPS ? (n.t - a) / (b - a) : 0;
    out[i] = { ...n, v: vel(n.v + m * (lo + f(x) * (hi - lo) - n.v)) };
  }
  return out;
}

// Chop: each selected note cut into `parts` equal pieces; `pattern` (a string of x and -, as
// long as you like, repeated) says which pieces stay, so "x-" keeps every other one; `gate`
// (0..1) shortens each piece. The pieces keep the note's other qualities.
export function chop(notes, ids, { parts = 4, pattern = 'x', gate = 1 } = {}) {
  const s = scope(notes, ids);
  const n = clamp(Math.round(parts), 1, 64);
  const pat = /^[x-]+$/.test(pattern) ? pattern : 'x';
  const out = [];
  const sel = new Set();
  notes.forEach((m, i) => {
    if (!s.has(i)) { out.push(m); return; }
    const piece = m.d / n;
    if (piece < MIN_LEN - EPS) { sel.add(out.length); out.push(m); return; }
    for (let j = 0; j < n; j++) {
      if (pat[j % pat.length] !== 'x') continue;
      sel.add(out.length);
      const { bend, slide, pressure, ...rest } = m; // its expression would start again on each piece
      out.push({ ...rest, t: m.t + j * piece, d: Math.max(MIN_LEN, piece * clamp(gate, 0.05, 1)) });
    }
  });
  return { notes: out, ids: sel };
}

// Glissando: each selected note glides into the next one's pitch with its own pitch bend (MPE,
// core/lite.js NOTE_EXPR), from `start` (0..1) of the way through it to its end, along a
// curve (`curve` 1 a line, above it slower at first). Within ±48 semitones; the last note and
// notes followed by a chord's same pitch keep theirs. A bend already on a note is replaced.
export function glissando(notes, ids, { start = 0.5, curve = 1, steps = 8 } = {}) {
  const sel = selected(notes, ids);
  const out = notes.slice();
  const range = NOTE_EXPR.bend.max;
  for (let k = 0; k < sel.length; k++) {
    const n = notes[sel[k]];
    // The next note to start after this one (the lowest, if a chord).
    const next = sel.slice(k + 1).map((i) => notes[i]).find((m) => m.t > n.t + EPS);
    if (!next) continue;
    const to = clamp(next.p - n.p, -range, range);
    if (!to) continue;
    const t0 = n.d * clamp(start, 0, 0.99);
    const pts = [[0, 0], [t0, 0]];
    for (let j = 1; j <= steps; j++) {
      const x = j / steps;
      pts.push([t0 + (n.d - t0) * x, Math.round(to * x ** Math.max(0.1, curve) * 1000) / 1000]);
    }
    out[sel[k]] = { ...n, bend: pts.filter((p, i) => i === 0 || p[0] > pts[i - 1][0] + EPS) };
  }
  return out;
}

// ---- LFO and Ornament (M22) ----

// The LFO's shapes, each 0..1 over one cycle (x 0..1).
export const LFO_WAVES = {
  sine: (x) => 0.5 - 0.5 * Math.cos(2 * Math.PI * x),
  triangle: (x) => 1 - Math.abs(2 * x - 1),
  sawUp: (x) => x,
  sawDown: (x) => 1 - x,
  square: (x) => (x < 0.5 ? 1 : 0),
};

// LFO: a wave across time moves one quality of each selected note, read at its start.
// `target` velocity (lo..hi), pitch (±`depth` semitones around the note's own, snapped to
// `scale` when given), length (the note's own times 2^(±depth/12·…): `lo`..`hi` as factors) or
// chance (lo..hi, 0..1). `rate` is cycles per beat, `phase` 0..1 where it starts (at the
// selection's first start), `amount` (0..1) how far each note moves from its own value.
export function lfo(notes, ids, { target = 'velocity', wave = 'sine', rate = 0.25, phase = 0, amount = 1, lo = 40, hi = 127, depth = 12, scale = null } = {}) {
  const sel = selected(notes, ids);
  if (!sel.length) return notes;
  const f = LFO_WAVES[wave] || LFO_WAVES.sine;
  const a = notes[sel[0]].t;
  const m = clamp(amount, 0, 1);
  const out = notes.slice();
  for (const i of sel) {
    const n = notes[i];
    const x = (((n.t - a) * rate + phase) % 1 + 1) % 1;
    const y = f(x);
    if (target === 'pitch') {
      let p = Math.round(n.p + m * depth * (2 * y - 1));
      if (scale) p = snapToScale(p, scale);
      out[i] = { ...n, p: clamp(p, 0, 127) };
    } else if (target === 'length') {
      const k = lo + y * (hi - lo);
      out[i] = { ...n, d: Math.max(MIN_LEN, n.d * (1 + m * (k - 1))) };
    } else if (target === 'chance') {
      const c = clamp(n.chance ?? 1, 0, 1);
      const want = clamp(lo + y * (hi - lo), 0, 1);
      const next = Math.round((c + m * (want - c)) * 100) / 100;
      const { chance, ...rest } = n;
      out[i] = next >= 1 ? rest : { ...rest, chance: next };
    } else {
      out[i] = { ...n, v: vel(n.v + m * (lo + y * (hi - lo) - n.v)) };
    }
  }
  return out;
}

// Ornament: decorations added before or on each selected note. `type` grace (one note `gap`
// beats before, `interval` semitones away, `soft` of its velocity: Flam's), mordent (the note,
// a neighbour `interval` away and the note again, each `gap` long, at its start; the note itself
// starts after them), trill (the note and its neighbour alternating every `gap` for its whole
// length) or turn (above, the note, below, the note, each `gap` at its start). The new notes
// and the originals stay selected.
export function ornament(notes, ids, { type = 'grace', gap = 1 / 32, interval = 1, soft = 0.8 } = {}) {
  if (type === 'grace') return flam(notes, ids, { gap, interval: -interval, soft });
  const s = scope(notes, ids);
  const out = [];
  const sel = new Set();
  const push = (m) => { sel.add(out.length); out.push(m); };
  notes.forEach((n, i) => {
    if (!s.has(i) || !n) { out.push(n); return; }
    const g = Math.max(MIN_LEN, gap);
    const up = clamp(n.p + interval, 0, 127), down = clamp(n.p - interval, 0, 127);
    const { bend, slide, pressure, ...rest } = n;
    const piece = (p, t, d, v = n.v) => push({ ...rest, p, t, d: Math.max(MIN_LEN, d), v: vel(v) });
    if (type === 'trill') {
      const count = Math.max(1, Math.floor(n.d / g + EPS));
      for (let k = 0; k < count; k++) piece(k % 2 ? up : n.p, n.t + k * g, k === count - 1 ? n.d - k * g : g, k ? n.v * soft : n.v);
      return;
    }
    const steps = type === 'turn' ? [up, n.p, down] : [n.p, up];
    if (n.d <= steps.length * g + EPS) { push(n); return; }
    steps.forEach((p, k) => piece(p, n.t + k * g, g, k ? n.v * soft : n.v));
    push({ ...n, t: n.t + steps.length * g, d: n.d - steps.length * g });
  });
  return { notes: out, ids: sel };
}
