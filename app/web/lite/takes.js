// Loop recording: the engine records on across the loop's wraps, and each wrap begins a new
// recording (its position jumps back), moved earlier by the interface's latency. Here those
// recordings become passes: one take per pass, each the loop's length from its start, ready
// for take lanes (core/lite.js addTakeGroup). Plain numbers and arrays, so Node can test it.

const LATENCY_MOST = 48_000; // frames: a pass may start up to a second before the loop
const SHORTEST = 4_800; // frames: a pass with less sound than this (stopped just after a wrap) goes

// recs: [{ track, start (frames, latency compensated), left, right }] as the engine hands them
// out (in order per track); loop: { start, end } in frames. Returns { groups: [{ track, at
// (frames: the loop's start), takes: [{ left, right }] }], plain: [rec] }: tracks that recorded
// two passes or more become a group; everything else (and audio before the loop) stays plain.
export function splitPasses(recs, loop) {
  const S = Math.round(loop?.start ?? 0), E = Math.round(loop?.end ?? 0), len = E - S;
  const plain = [], groups = [];
  const byTrack = new Map();
  for (const r of recs) {
    if (!byTrack.has(r.track)) byTrack.set(r.track, []);
    byTrack.get(r.track).push(r);
  }
  for (const [track, list] of byTrack) {
    // Every recording after the first has to begin at a wrap: on the loop's start, or up to the
    // latency before it, and no longer than the loop.
    const passes = len > 0 && list.length > 1 && list.slice(1).every((r) => r.start <= S && r.start >= S - LATENCY_MOST && r.left.length <= len + LATENCY_MOST)
      && list[0].start + list[0].left.length <= E + 1 && list[0].start + list[0].left.length > S;
    if (!passes) { plain.push(...list); continue; }
    const takes = list.map(() => ({ left: new Float32Array(len), right: new Float32Array(len), sound: 0 }));
    const put = (p, at, r, from, to) => {
      // Frames from..to of recording r go to pass p from index `at`.
      const n = Math.min(to - from, len - at);
      if (n <= 0 || at < 0) return;
      takes[p].left.set(r.left.subarray(from, from + n), at);
      takes[p].right.set(r.right.subarray(from, from + n), at);
      takes[p].sound += n;
    };
    list.forEach((r, k) => {
      const n = r.left.length;
      const before = Math.max(0, Math.min(n, S - r.start)); // frames before the loop's start
      if (k === 0 && before > 0) {
        // Recording began before the loop: that part stays a clip of its own (unless it is only
        // the latency's worth from before the first pass).
        if (before >= SHORTEST) plain.push({ track, start: r.start, left: r.left.slice(0, before), right: r.right.slice(0, before) });
      } else if (before > 0) {
        // The latency's worth after a wrap was played before it: the end of the last pass.
        put(k - 1, len - before, r, 0, before);
      }
      put(k, Math.max(0, r.start - S), r, before, n);
    });
    const kept = takes.filter((t) => t.sound >= SHORTEST).map(({ left, right }) => ({ left, right }));
    if (kept.length > 1) groups.push({ track, at: S, takes: kept });
    else if (kept.length === 1) plain.push({ track, start: S, left: kept[0].left, right: kept[0].right });
  }
  return { groups, plain };
}
