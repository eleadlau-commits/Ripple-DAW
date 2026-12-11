// Capture Automation (Live 13): Capture MIDI for parameter moves. While the song plays and
// nothing writes automation, every move of an automatable control (a knob, a fader, a macro, a
// device's or a plug-in's parameter, by hand or from a controller) is kept for the last few bars;
// Capture (Ctrl+Alt+A, or the bar's button) writes them as the tracks' automation, or, for a
// track playing a Session clip, as that clip's envelopes, in one undo step.
//
// Moves come in from autorec.js's sources (the same move(lane, key, value) calls), each with
// where it was: the timeline's second, or the Session clip's own time round its loop. Passes
// are split where the time went back (the loop came round), and written in the order they were
// played, as Live's touch writing writes them: the moved stretch replaced, the old line before
// and after it. Plain logic; the page wires it in (app.js).

import * as L from '../../../core/lite.js';

export const CAPTURE_BARS = [2, 4, 8, 16, 32];
const LOOP_BACK = 0.05; // the time went back this far (seconds or beats): a new pass
const MAX_MOVES = 50_000; // the buffer's hard cap (a controller sends ~100 moves a second)

// A key's moves ([{ t, v, w }] in the order they came) as passes: runs whose time only goes
// forward. Returns [{ t0, t1, pts: [[t, v], ...] }].
export function passesOf(moves) {
  const out = [];
  let cur = null;
  for (const m of moves) {
    if (!cur || m.t < cur.t1 - LOOP_BACK) { cur = { t0: m.t, t1: m.t, pts: [] }; out.push(cur); }
    const last = cur.pts[cur.pts.length - 1];
    if (last && Math.abs(last[0] - m.t) < 1e-4) last[1] = m.v;
    else cur.pts.push([Math.max(m.t, last ? last[0] : m.t), m.v]);
    cur.t1 = Math.max(cur.t1, m.t);
  }
  return out;
}

// An envelope with the passes written over it, one after another. `before`: the control's value
// before the first move (where an empty envelope starts).
export function writePasses(base, passes, key, before) {
  let pts = base.map((p) => [...p]);
  for (const p of passes) pts = L.writeAutomation(pts, p.pts, key, p.t0, p.t1, before);
  return pts;
}

// The buffer. now(): the timeline's second; wall(): a steady clock in ms; live(): the song plays
// and nothing writes automation (Live keeps moves only then); window(): the seconds the last
// `bars` bars last at the tempo now; target(lane, key): the Session clip the track plays, as
// autorec's clipTarget ({ local(t), lane, scene, key }), or null; before(lane, key): the
// control's value as saved.
export function createAutoCapture({ now, wall, live, window, target = () => null, before = () => null }) {
  let moves = [];
  let bars = 8;
  function prune() {
    const from = wall() - window(bars) * 1000;
    let i = 0;
    while (i < moves.length && moves[i].w < from) i++;
    if (i) moves = moves.slice(i);
    if (moves.length > MAX_MOVES) moves = moves.slice(moves.length - MAX_MOVES);
  }
  return {
    get bars() { return bars; },
    set bars(n) { bars = CAPTURE_BARS.includes(Number(n)) ? Number(n) : 8; },
    get size() { prune(); return moves.length; },
    clear() { moves = []; },
    // A live move of a control (autorec.js's move, before the control takes the value).
    record(lane, key, v) {
      if (!Number.isFinite(v) || !live()) return;
      const clip = target(lane, key);
      const t = clip ? clip.local(now()) : now();
      if (t == null) return;
      const id = `${lane}|${key}|${clip ? `${clip.lane}:${clip.scene}` : ''}`;
      moves.push({ id, lane, key, v, t, w: wall(), clip, before: before(lane, key) });
      if (moves.length > MAX_MOVES * 1.25) prune();
    },
    // What was moved in the last bars, by control and place: [{ lane, key, clip, before,
    // passes }]. The buffer empties (a second Capture captures nothing new).
    take() {
      prune();
      const by = new Map();
      for (const m of moves) {
        if (!by.has(m.id)) by.set(m.id, { lane: m.lane, key: m.key, clip: m.clip, before: m.before, moves: [] });
        by.get(m.id).moves.push(m);
      }
      moves = [];
      return [...by.values()].map((g) => ({ lane: g.lane, key: g.key, clip: g.clip, before: g.before, passes: passesOf(g.moves) }));
    },
  };
}
