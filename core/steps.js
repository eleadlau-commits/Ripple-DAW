// Step sequencer clips (Live 13's Step Sequencer): a MIDI clip may carry a step pattern, which
// writes ordinary notes into the clip, so the engine, export, Session and every note edit work
// on it unchanged. The pattern is kept only for editing it as steps again:
//
//   room.midi[] and MIDI slots  seq?: { mode: 'drum' | 'melodic', lanes: [{ p (0..127: a drum
//                lane's note, a melodic lane's home pitch), steps (1..MAX_STEPS, the lane's own
//                length: lanes of different lengths drift against each other), rate (beats a
//                step, STEP_RATES), dir ('fwd' | 'rev' | 'pingpong'), swing (0..1: odd steps
//                later by up to half a step), hits: [{ s (step), v (1..127), c? (chance 0..1),
//                vr? (velocity range -127..127), g? (length in steps, 0.05..8), r? (repeats in
//                the step, 1..8), o? (offset in steps, -0.5..0.5), p? (melodic: the step's
//                pitch) }] }] } (1..MAX_LANES lanes; melodic one). Missing per-step fields are
//                their defaults (c 1, vr 0, g 1, r 1, o 0, p the lane's).
//
// The pattern owns the notes it renders, found again by pitch, start and length: an edit takes
// the old pattern's notes out and puts the new one's in, and every other note of the clip stays
// (notes drawn by hand, notes moved off the grid). Nothing is ever lost converting either way.
// node --test core/tests/steps.test.js

export const MAX_STEPS = 128;
export const MAX_LANES = 16;
export const MAX_REPEATS = 8;
export const MAX_GATE = 8;
export const STEP_RATES = [0.125, 1 / 6, 0.25, 1 / 3, 0.5, 1]; // 1/32, 1/16T, 1/16, 1/8T, 1/8, 1/4
export const STEP_DIRS = ['fwd', 'rev', 'pingpong'];
export const SEQ_MODES = ['drum', 'melodic'];
export const DRUM_LANES = [36, 38, 42, 46]; // kick, snare, closed and open hat (a Drum Rack's pads)
const MIN_D = 1 / 64; // the shortest note a clip keeps (lite.js noteOf)
const EXPR = ['bend', 'slide', 'pressure']; // a note's own expression survives a re-render
const EPS = 1e-5;

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);
const fine = (x) => Math.round(x * 1e6) / 1e6;

function hitOf(x, steps) {
  const s = Math.round(num(x?.s, -1));
  if (s < 0 || s >= steps) return null;
  const h = { s, v: clamp(Math.round(num(x?.v, 100)), 1, 127) };
  const c = clamp(Math.round(num(x?.c, 1) * 100) / 100, 0, 1);
  if (c < 1) h.c = c;
  const vr = clamp(Math.round(num(x?.vr, 0)), -127, 127);
  if (vr) h.vr = vr;
  const g = clamp(fine(num(x?.g, 1)), 0.05, MAX_GATE);
  if (g !== 1) h.g = g;
  const r = clamp(Math.round(num(x?.r, 1)), 1, MAX_REPEATS);
  if (r > 1) h.r = r;
  const o = clamp(Math.round(num(x?.o, 0) * 100) / 100, -0.5, 0.5);
  if (o) h.o = o;
  if (x?.p != null && Number.isFinite(Number(x.p))) h.p = clamp(Math.round(Number(x.p)), 0, 127);
  return h;
}

export function rateOf(r) {
  const x = num(r, 0.25);
  return STEP_RATES.reduce((a, b) => (Math.abs(b - x) < Math.abs(a - x) ? b : a));
}

export function seqLaneOf(x, mode = 'drum') {
  const steps = clamp(Math.round(num(x?.steps, 16)), 1, MAX_STEPS);
  const p = clamp(Math.round(num(x?.p, mode === 'drum' ? 36 : 60)), 0, 127);
  const seen = new Set();
  const hits = (Array.isArray(x?.hits) ? x.hits : []).map((h) => hitOf(h, steps)).filter((h) => h && !seen.has(h.s) && seen.add(h.s));
  hits.sort((a, b) => a.s - b.s);
  if (mode === 'drum') for (const h of hits) delete h.p;
  return {
    p, steps, rate: rateOf(x?.rate),
    dir: STEP_DIRS.includes(x?.dir) ? x.dir : 'fwd',
    swing: clamp(Math.round(num(x?.swing, 0) * 100) / 100, 0, 1),
    hits,
  };
}

// A clip's step pattern as saved, made valid; null when it has none.
export function seqOf(x) {
  if (!x || typeof x !== 'object' || !Array.isArray(x.lanes)) return null;
  const mode = SEQ_MODES.includes(x.mode) ? x.mode : 'drum';
  let lanes = x.lanes.slice(0, mode === 'melodic' ? 1 : MAX_LANES).map((l) => seqLaneOf(l, mode));
  if (mode === 'drum') { const seen = new Set(); lanes = lanes.filter((l) => !seen.has(l.p) && seen.add(l.p)); }
  if (!lanes.length) return null;
  return { mode, lanes };
}

// A new pattern: drum lanes on a Drum Rack's first pads, or one melodic lane at `p`.
export function newSeq(mode = 'drum', { steps = 16, rate = 0.25, p = 60 } = {}) {
  const lanes = mode === 'melodic' ? [{ p, steps, rate, hits: [] }] : DRUM_LANES.map((x) => ({ p: x, steps, rate, hits: [] }));
  return seqOf({ mode, lanes });
}

// Which of a lane's steps plays at the lane's j-th step from the clip's start.
export function stepIndex(j, n, dir = 'fwd') {
  if (dir === 'rev') return n - 1 - (j % n);
  if (dir === 'pingpong' && n > 1) {
    const period = 2 * n - 2;
    const m = j % period;
    return m < n ? m : period - m;
  }
  return j % n;
}

// The notes a pattern writes over `span` ({ from, len } beats of the clip), each tagged with
// its lane and step (`lane`, `s`) when `tagged`.
export function renderSeq(seq, { from = 0, len = 4 } = {}, tagged = false) {
  const out = [];
  if (!seq) return out;
  const end = from + len;
  seq.lanes.forEach((lane, li) => {
    if (!lane.hits.length) return;
    const by = new Map(lane.hits.map((h) => [h.s, h]));
    const count = Math.floor(len / lane.rate + EPS);
    for (let j = 0; j < count; j++) {
      const h = by.get(stepIndex(j, lane.steps, lane.dir));
      if (!h) continue;
      const r = h.r || 1, g = h.g ?? 1;
      const swing = j % 2 ? (lane.swing * lane.rate) / 2 : 0;
      const t0 = from + (j + (h.o || 0)) * lane.rate + swing;
      const d = fine(Math.max(MIN_D, r > 1 ? (Math.min(g, 1) * lane.rate) / r : g * lane.rate));
      for (let i = 0; i < r; i++) {
        const t = fine(Math.max(from, t0 + (i * lane.rate) / r));
        if (t >= end - EPS) break;
        const n = { p: h.p ?? lane.p, t, d, v: h.v };
        if (h.c != null && h.c < 1) n.chance = h.c;
        if (h.vr) n.velRange = h.vr;
        if (tagged) { n.lane = li; n.s = h.s; }
        out.push(n);
      }
    }
  });
  return out.sort((a, b) => a.t - b.t || a.p - b.p);
}

const same = (a, b) => a.p === b.p && Math.abs(a.t - b.t) < EPS && Math.abs(a.d - b.d) < EPS;

// Takes the notes `owned` out of `notes`, each once. Returns [kept, taken].
function takeOut(notes, owned) {
  const kept = [], taken = [];
  const left = [...owned];
  for (const n of notes) {
    const i = left.findIndex((m) => same(m, n));
    if (i >= 0) { left.splice(i, 1); taken.push(n); } else kept.push(n);
  }
  return [kept, taken];
}

// A clip's notes after its pattern changes from `before` to `after` (either may be null): the
// old pattern's notes go, the new one's come, every other note stays. A note drawn again in the
// same place keeps its own expression.
export function applySeq(notes, before, after, span) {
  const [kept, taken] = takeOut(notes, renderSeq(before, span));
  const made = renderSeq(after, span).map((n) => {
    const old = taken.find((m) => same(m, n));
    if (!old) return n;
    const x = { ...n };
    for (const k of EXPR) if (old[k]) x[k] = old[k];
    return x;
  });
  return [...kept, ...made].sort((a, b) => a.t - b.t || a.p - b.p);
}

// The pattern as the clip has it now: steps whose notes were all deleted in the piano roll go.
export function reconcileSeq(seq, notes, span) {
  if (!seq) return null;
  const tagged = renderSeq(seq, span, true);
  const [, taken] = takeOut(notes, tagged);
  const live = new Set(), rendered = new Set();
  const left = [...taken];
  for (const n of tagged) {
    rendered.add(`${n.lane}:${n.s}`);
    const i = left.findIndex((m) => same(m, n));
    if (i >= 0) { left.splice(i, 1); live.add(`${n.lane}:${n.s}`); }
  }
  let changed = false;
  const lanes = seq.lanes.map((l, li) => {
    const hits = l.hits.filter((h) => !rendered.has(`${li}:${h.s}`) || live.has(`${li}:${h.s}`));
    if (hits.length !== l.hits.length) changed = true;
    return { ...l, hits };
  });
  return changed ? { ...seq, lanes } : seq;
}

// A clip's notes as a pattern (Live 13's convert to Step Sequencer): notes on the grid of
// `rate` become steps, a lane per pitch (drum) or one lane with a pitch per step (melodic;
// the default when no two notes start together). A step is taken only if the pattern then
// writes exactly the notes the clip has, so converting never changes what plays; the rest stay
// notes. Returns the pattern.
export function seqFromNotes(notes, span, { rate = 0.25, mode = null } = {}) {
  const { from = 0, len = 4 } = span;
  rate = rateOf(rate);
  const inside = notes.filter((n) => n.t >= from - EPS && n.t < from + len - EPS);
  const starts = inside.map((n) => n.t).sort((a, b) => a - b);
  mode ||= starts.some((t, i) => i && t - starts[i - 1] < EPS) || !inside.length ? 'drum' : 'melodic';
  const steps = clamp(Math.floor(len / rate + EPS), 1, MAX_STEPS);
  const hitFor = (n) => {
    const k = (n.t - from) / rate;
    const s = Math.round(k);
    if (Math.abs(k - s) > EPS / rate || s >= steps) return null;
    const h = { s, v: n.v, g: fine(n.d / rate) };
    if (n.chance != null) h.c = n.chance;
    if (n.velRange) h.vr = n.velRange;
    return h;
  };
  let lanes;
  if (mode === 'melodic') {
    const hits = [];
    for (const n of inside) { const h = hitFor(n); if (h && !hits.some((x) => x.s === h.s)) hits.push({ ...h, p: n.p }); }
    const ps = hits.map((h) => h.p).sort((a, b) => a - b);
    lanes = [{ p: ps.length ? ps[Math.floor(ps.length / 2)] : 60, steps, rate, hits }];
  } else {
    const pitches = [...new Set(inside.map((n) => n.p))].sort((a, b) => a - b).slice(0, MAX_LANES);
    lanes = pitches.map((p) => {
      const hits = [];
      for (const n of inside) { if (n.p !== p) continue; const h = hitFor(n); if (h && !hits.some((x) => x.s === h.s)) hits.push(h); }
      return { p, steps, rate, hits };
    });
    if (!lanes.length) return newSeq('drum', { rate });
  }
  let seq = seqOf({ mode, lanes });
  // Keep only steps that write notes the clip already has.
  const tagged = renderSeq(seq, span, true);
  const pool = [...notes];
  const bad = new Set();
  for (const n of tagged) {
    const i = pool.findIndex((m) => same(m, n));
    if (i >= 0) pool.splice(i, 1); else bad.add(`${n.lane}:${n.s}`);
  }
  if (bad.size) seq = { ...seq, lanes: seq.lanes.map((l, li) => ({ ...l, hits: l.hits.filter((h) => !bad.has(`${li}:${h.s}`)) })) };
  return seq;
}

// ---- Edits (each returns a new pattern) ----

const withLane = (seq, li, f) => seqOf({ ...seq, lanes: seq.lanes.map((l, i) => (i === li ? f(l) : l)) });

// A step on or off; `hit` gives a new step's settings.
export function toggleStep(seq, li, s, hit = {}) {
  return withLane(seq, li, (l) => (l.hits.some((h) => h.s === s) ? { ...l, hits: l.hits.filter((h) => h.s !== s) } : { ...l, hits: [...l.hits, { v: 100, ...hit, s }] }));
}

// Sets a step on (`on` true, with `hit`) or off, whatever it was.
export function setStep(seq, li, s, on, hit = {}) {
  const has = seq.lanes[li]?.hits.some((h) => h.s === s);
  return has === on ? seq : toggleStep(seq, li, s, hit);
}

// Changes a step's settings ({ v, c, vr, g, r, o, p }); a step that is off is turned on.
export function setHit(seq, li, s, changes) {
  return withLane(seq, li, (l) => {
    const old = l.hits.find((h) => h.s === s) || { s, v: 100 };
    return { ...l, hits: [...l.hits.filter((h) => h.s !== s), { ...old, ...changes, s }] };
  });
}

// Changes a lane's settings ({ p, steps, rate, dir, swing }); steps past a shorter length go.
export const setSeqLane = (seq, li, changes) => withLane(seq, li, (l) => ({ ...l, ...changes }));

// Every lane's length or rate at once (the bar's Steps and Rate).
export const setAllLanes = (seq, changes) => seqOf({ ...seq, lanes: seq.lanes.map((l) => ({ ...l, ...changes })) });

// Turns a lane's steps round by `by` (positive: later), within its length.
export function rotateLane(seq, li, by) {
  return withLane(seq, li, (l) => ({ ...l, hits: l.hits.map((h) => ({ ...h, s: (((h.s + by) % l.steps) + l.steps) % l.steps })) }));
}

export const clearLane = (seq, li) => withLane(seq, li, (l) => ({ ...l, hits: [] }));

// A drum lane for the next pitch nobody plays (from `p` up).
export function addSeqLane(seq, p = null) {
  if (seq.mode !== 'drum' || seq.lanes.length >= MAX_LANES) return seq;
  const used = new Set(seq.lanes.map((l) => l.p));
  let q = p ?? Math.max(35, ...seq.lanes.map((l) => l.p)) + 1;
  while (used.has(q) && q < 127) q++;
  if (used.has(q)) return seq;
  const like = seq.lanes[seq.lanes.length - 1] || { steps: 16, rate: 0.25 };
  return seqOf({ ...seq, lanes: [...seq.lanes, { p: q, steps: like.steps, rate: like.rate, hits: [] }] });
}

export function removeSeqLane(seq, li) {
  if (seq.lanes.length <= 1) return seq;
  return seqOf({ ...seq, lanes: seq.lanes.filter((_, i) => i !== li) });
}

// Drum to melodic: one lane, each step the highest pitch that played on it. Melodic to drum: a
// lane per pitch played.
export function setSeqMode(seq, mode) {
  if (seq.mode === mode || !SEQ_MODES.includes(mode)) return seq;
  const first = seq.lanes[0];
  if (mode === 'melodic') {
    const hits = new Map();
    for (const l of seq.lanes) for (const h of l.hits) if (h.s < first.steps && (!hits.has(h.s) || hits.get(h.s).p < l.p)) hits.set(h.s, { ...h, p: l.p });
    const p = seq.lanes.length ? seq.lanes[Math.floor((seq.lanes.length - 1) / 2)].p + 24 : 60;
    return seqOf({ mode, lanes: [{ ...first, p: [...hits.values()].length ? [...hits.values()][0].p : p, hits: [...hits.values()] }] });
  }
  const ps = [...new Set(first.hits.map((h) => h.p ?? first.p))].sort((a, b) => a - b).slice(0, MAX_LANES);
  if (!ps.length) return newSeq('drum', { steps: first.steps, rate: first.rate });
  return seqOf({ mode, lanes: ps.map((p) => ({ ...first, p, hits: first.hits.filter((h) => (h.p ?? first.p) === p).map(({ p: _, ...h }) => h) })) });
}

// What a step parameter shows and takes: the param lane under the grid.
export const STEP_PARAMS = {
  v: { name: 'Velocity', min: 1, max: 127, def: 100, step: 1, text: (x) => String(Math.round(x)) },
  c: { name: 'Chance', min: 0, max: 1, def: 1, step: 0.01, text: (x) => `${Math.round(x * 100)}%` },
  g: { name: 'Length', min: 0.05, max: 4, def: 1, step: 0.05, text: (x) => `${Math.round(x * 100)}%` },
  r: { name: 'Repeat', min: 1, max: MAX_REPEATS, def: 1, step: 1, text: (x) => `×${Math.round(x)}` },
  o: { name: 'Offset', min: -0.5, max: 0.5, def: 0, step: 0.01, text: (x) => `${x > 0 ? '+' : ''}${Math.round(x * 100)}%` },
  vr: { name: 'Vel range', min: -127, max: 127, def: 0, step: 1, text: (x) => `${x > 0 ? '+' : ''}${Math.round(x)}` },
  p: { name: 'Pitch', min: -12, max: 12, def: 0, step: 1, text: (x) => `${x > 0 ? '+' : ''}${Math.round(x)}` }, // melodic: semitones from the lane's pitch
};

// A step parameter's value on a 0..1 bar, and back (snapped to its step).
export function paramShare(key, v) {
  const a = STEP_PARAMS[key];
  return (v - a.min) / (a.max - a.min);
}
export function paramValue(key, share) {
  const a = STEP_PARAMS[key];
  const v = a.min + clamp(share, 0, 1) * (a.max - a.min);
  return clamp(Math.round(v / a.step) * a.step, a.min, a.max);
}
// A step's value of a parameter (its default when it doesn't say).
export function hitParam(lane, h, key) {
  if (key === 'p') return (h?.p ?? lane.p) - lane.p;
  return h?.[key] ?? STEP_PARAMS[key].def;
}
