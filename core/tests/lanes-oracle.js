// The lane, group and routing rules as core/lite.js had them in JavaScript before M29 (they
// live in Rust now: ripple-song's lite.rs, asked through core/lanes.js), kept only as the oracle
// the differential tests hold Rust to (core/tests/lanes.test.js).
import { RETURN_LANE, MAX_RETURNS, allKeysOf, sidechainHolders, syncSidechains } from '../lite.js';

const isReturnLane = (lane) => Number.isInteger(lane) && lane >= RETURN_LANE && lane < RETURN_LANE + MAX_RETURNS;

// Routes that can't be: a track sending into something that isn't a group, or round in a loop,
// goes to the master; a sidechain from itself or a track that isn't there listens to itself.
export function fixRoutes(tracks) {
  const holders = tracks.map(sidechainHolders);
  for (const t of tracks) {
    if (t.output != null && (t.output === t.lane || !tracks[t.output]?.group)) t.output = null;
    for (const h of holders[t.lane]) { const v = h.get(); const ok = v.filter((l) => l !== t.lane && tracks[l]); if (ok.length !== v.length) h.set(ok); }
    if (t.input && Number.isInteger(t.input.from) && (t.input.from === t.lane || (!isReturnLane(t.input.from) && !tracks[t.input.from]))) t.input = { ...t.input, from: null };
    for (const k of ['midiFrom', 'midiTo']) if (t[k] != null && (t[k] === t.lane || !tracks[t[k]])) t[k] = null;
  }
  for (const t of tracks) {
    const seen = new Set([t.lane]);
    for (let g = t.output; g != null; g = tracks[g].output) {
      if (seen.has(g)) { t.output = null; break; }
      seen.add(g);
    }
  }
  // A sidechain that would loop (it listens to a track that plays after it) is let go, and only
  // that one: with every sidechain off, each is put back in turn and kept if it makes no loop.
  if (routesLoop(tracks)) {
    const wanted = holders.map((hs) => hs.map((h) => h.get()));
    const wantedIn = tracks.map((t) => ({ input: t.input, midiFrom: t.midiFrom, midiTo: t.midiTo }));
    for (const t of tracks) {
      for (const h of holders[t.lane]) h.set([]);
      if (t.input) t.input = { ...t.input, from: null };
      t.midiFrom = t.midiTo = null;
    }
    tracks.forEach((t, i) => {
      holders[i].forEach((h, j) => {
        for (const l of wanted[i][j]) {
          h.set([...h.get(), l]);
          if (routesLoop(tracks)) h.set(h.get().slice(0, -1));
        }
      });
      if (wantedIn[i].input) {
        t.input = wantedIn[i].input;
        if (routesLoop(tracks)) t.input = { ...t.input, from: null };
      }
      for (const k of ['midiFrom', 'midiTo']) {
        t[k] = wantedIn[i][k] ?? null;
        if (routesLoop(tracks)) t[k] = null;
      }
    });
  }
  for (const t of tracks) syncSidechains(t);
  return tracks;
}

// Whether the tracks' routes make a loop the engine would refuse: a track has to play after its
// group's tracks, the tracks its sidechains listen to, the track its Audio From hears (a
// return or the master is heard a block late, so never loops), and the tracks it gets MIDI from.
export function routesLoop(tracks) {
  const { n, edges } = routeEdges(tracks);
  const indeg = new Array(n).fill(0);
  for (const list of edges) for (const to of list) indeg[to]++;
  const queue = indeg.flatMap((d, i) => (d === 0 ? [i] : []));
  for (let i = 0; i < queue.length; i++) for (const to of edges[queue[i]]) if (--indeg[to] === 0) queue.push(to);
  return queue.length < n;
}
// The routes as edges, from → to (from plays first): a track into its group, into its MIDI
// To; the tracks its sidechains listen to, its Audio From (not a return) and MIDI From into it.
function routeEdges(tracks) {
  const n = tracks.length;
  const after = (t) => [...allKeysOf(t), Number.isInteger(t.input?.from) && !isReturnLane(t.input.from) ? t.input.from : null, t.midiFrom].filter((k) => k != null);
  const edges = Array.from({ length: n }, () => []);
  for (const t of tracks) {
    if (t.output != null && t.output < n) edges[t.lane].push(t.output);
    if (t.midiTo != null && t.midiTo < n) edges[t.lane].push(t.midiTo);
    for (const k of after(t)) if (k < n) edges[k].push(t.lane);
  }
  return { n, edges };
}

// Which routes a track can take without a loop, for the route menus (as canRoute answers for
// each, but one walk of the routes per track instead of one per choice: a 500-track mixer's
// menus in milliseconds). fits(lane, kind, x): 'output' and 'midiTo' (lane → x) loop when x
// already reaches lane; 'input', 'midiFrom' and 'sidechain' (x → lane) when lane reaches x.
// Replacing a route the track has already never matters: a path to the track doesn't leave
// it, nor one from it come in. Kept per tracks list.
const reachKept = new WeakMap();
export function routeReach(tracks) {
  let r = reachKept.get(tracks);
  if (r) return r;
  const { n, edges } = routeEdges(tracks);
  const back = Array.from({ length: n }, () => []);
  edges.forEach((list, from) => { for (const to of list) back[to].push(from); });
  const walk = (adj, start) => {
    const seen = new Set([start]);
    const stack = [start];
    while (stack.length) for (const x of adj[stack.pop()] || []) if (!seen.has(x)) { seen.add(x); stack.push(x); }
    return seen;
  };
  const down = new Map(), up = new Map();
  const downOf = (l) => down.get(l) || down.set(l, walk(edges, l)).get(l);
  const upOf = (l) => up.get(l) || up.set(l, walk(back, l)).get(l);
  r = {
    fits(lane, kind, x) {
      if (x == null) return true;
      if (x === lane) return false;
      if (x >= n || lane >= n) return true;
      return kind === 'output' || kind === 'midiTo' ? !upOf(lane).has(x) : !downOf(lane).has(x);
    },
  };
  reachKept.set(tracks, r);
  return r;
}

// The group a track sends into, then that group's group, and so on.
export function groupsOf(tracks, lane) {
  const out = [];
  for (let g = tracks[lane]?.output; g != null && !out.includes(g); g = tracks[g]?.output) out.push(g);
  return out;
}

// Lanes folded out of sight: every track inside a folded group.
export function hiddenLanes(tracks) {
  return new Set(tracks.filter((t) => groupsOf(tracks, t.lane).some((g) => tracks[g].folded)).map((t) => t.lane));
}


// The frozen group a track is inside (the outermost, if several), or null.
export function frozenGroupAbove(tracks, lane) {
  let out = null;
  for (const g of groupsOf(tracks, lane)) if (tracks[g]?.frozen) out = g;
  return out;
}
export const groupMembers = (tracks, lane) => (tracks[lane]?.group ? withMembers(tracks, [lane]).filter((l) => l !== lane) : []);
export function groupAbove(tracks, lane) {
  const above = tracks[lane - 1];
  if (!above) return null;
  return above.group && !above.folded ? above.lane : above.output ?? null;
}
export function clipLane(tracks, lane) {
  if (!tracks[lane]?.group) return lane;
  const child = tracks.find((t) => t.output === lane && !t.group);
  if (child) return child.lane;
  return tracks.find((t) => t.lane > lane && !t.group)?.lane ?? null;
}
export function canRoute(tracks, lane, changes) {
  const next = tracks.map((t) => (t.lane === lane ? { ...t, ...changes, sidechain: { ...t.sidechain, ...changes.sidechain }, input: { ...t.input, ...changes.input } } : t));
  return !routesLoop(next);
}
export function withMembers(tracks, lanes) {
  const out = new Set(lanes.filter((l) => tracks[l]));
  let grew = true;
  while (grew) {
    grew = false;
    for (const t of tracks) if (t.output != null && out.has(t.output) && !out.has(t.lane)) { out.add(t.lane); grew = true; }
  }
  return [...out].sort((a, b) => a - b);
}
