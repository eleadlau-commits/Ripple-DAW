// Separating a part of a clip, as Live 12.4 does: only the audible part of a clip (what its
// start and end play), or only the part inside a time selection. Since M30 the page asks
// ripple-song (src/cmd/place.rs: the stemParts query, the separateStems command); the rules
// here (stemPart, stemFields, placeStem, silencePart...) are kept as the oracle of its
// differential test (core/tests/song-place.test.js). convert.js runs the separation.
//
// The separator gets just that part of the recording (with a second of context each side,
// demucs.js contextRange), so a stem's recording is the part alone, not the whole take. The
// stem's clip (L.stemItem's copy of the original) is then moved onto that shorter recording:
// its trim, warp markers and clip envelopes, which are all in the recording's own seconds,
// move back by where the part starts, so the stem plays exactly where and how the original
// played that part.

import * as L from '../../../core/lite.js';
import * as A from '../../../core/arrange.js';
import * as M from '../../../core/model.js';

export const RATE = 48000;
export const MIN_PART = 0.05; // seconds: less than this isn't worth separating

// When Merge to Single Track can be on (Live 12.4: two or three stems picked, not one or all
// four).
export const canMerge = (keys) => keys.length >= 2 && keys.length <= 3;

// What a separation makes, from the stems offered ([[key, label]], in track order) and the keys
// picked: one row per new track, [key, label], or with `merge` one row ['merged', 'Drums + Bass'].
export function stemRows(stems, keys, merge) {
  const picked = stems.filter(([k]) => keys.includes(k));
  if (merge && canMerge(keys)) return [['merged', picked.map(([, l]) => l).join(' + ')]];
  return picked;
}

// The part of an audio clip `c` (L.clipOf) to separate: its audible part, within `range`
// ({ start, end } on the time scale) when given. Returns { at, end } on the time scale and
// { from, to } in frames of the recording, or null when nothing of the clip is in the range.
export function stemPart(c, range = null) {
  let at = c.at, end = c.at + c.len;
  if (range) { at = Math.max(at, range.start); end = Math.min(end, range.end); }
  if (!(end - at >= MIN_PART)) return null;
  const from = Math.floor(sourceAt(c, at) * RATE), to = Math.ceil(sourceAt(c, end) * RATE);
  if (!(to > from)) return null;
  return { at, end, from, to };
}

// The recording's second the clip plays at time `t` of the time scale.
export const sourceAt = (c, t) => Math.min(c.raw, Math.max(0, L.clipSource(c, c.offset + (t - c.at))));

// The clips a time selection separates: the audio clips (of `clips`) on its tracks that play
// some of it.
export function clipsInRange(clips, range) {
  if (!range || !(range.end > range.start)) return [];
  return clips.filter((c) => !c.midi && !c.frozen && c.media && (!range.lanes || range.lanes.has(c.lane)) && stemPart(c, range));
}

// The changes that make a stem's clip (a copy of `item`, the original, whose recording is now
// the part's frames [from, to)) play the part as the original plays it. `c` is the original as
// a clip (L.clipOf), `part` from stemPart.
export function stemFields(item, c, part) {
  const s0 = part.from / RATE, len = (part.to - part.from) / RATE;
  const cutStart = part.at > c.at + 1e-9, cutEnd = part.end < c.at + c.len - 1e-9;
  const clampLen = (x) => Math.min(len, Math.max(0, x));
  const out = {
    at: cutStart ? part.at : item.at,
    trim: { start: clampLen(sourceAt(c, part.at) - s0), end: clampLen(sourceAt(c, part.end) - s0) },
  };
  if (cutStart || cutEnd || item.fade) out.fade = { in: cutStart ? 0 : (item.fade?.in || 0), out: cutEnd ? 0 : (item.fade?.out || 0) };
  if (cutStart && item.xfade != null) out.xfade = undefined; // it met the clip before; this doesn't
  const w = L.warpOf(item);
  if (w.markers?.length) out.warp = { ...item.warp, markers: shiftMarkers(w, s0, len) };
  if (item.envelopes && Object.keys(item.envelopes).length) {
    const env = {};
    for (const [key, pts] of Object.entries(L.clipEnvelopesOf(item.envelopes))) {
      const p = cropPoints(pts, s0, s0 + len);
      if (p.length) env[key] = p;
    }
    out.envelopes = env;
  }
  return out;
}

// Warp markers for the recording's [s0, s0 + len) as a recording of its own: the markers
// inside, moved back, with one at each end, so every second of it lands on the beat it did.
export function shiftMarkers(w, s0, len) {
  const b0 = L.warpBeat(w, s0);
  const out = [{ s: 0, b: 0 }];
  for (const m of w.markers || []) if (m.s > s0 + 1e-6 && m.s < s0 + len - 1e-6) out.push({ s: m.s - s0, b: m.b - b0 });
  out.push({ s: len, b: L.warpBeat(w, s0 + len) - b0 });
  return out;
}

// Envelope points ([[s, v, curve?]], in seconds of the recording) for [a, b) as a recording of
// its own: the points inside, moved back by a, with a point at each end holding the value there.
// A curved segment that is cut keeps its shape: the part of an exponential curve (curveShape)
// that is kept is the same curve with its bend scaled by the share of the segment kept.
export function cropPoints(pts, a, b) {
  if (!pts?.length) return [];
  const out = [];
  const seg = (t) => { let i = -1; while (i + 1 < pts.length && pts[i + 1][0] <= t) i++; return i; };
  const point = (t, v, c) => { const p = [t - a, v]; if (c && Math.abs(c) >= 0.001) p.push(Math.round(c * 1000) / 1000); return p; };
  // The curve of the piece [x, y] of the segment starting at point i.
  const bend = (i, x, y) => {
    const p = pts[i], q = pts[i + 1];
    if (!q || !p[2]) return 0;
    return p[2] * ((y - x) / (q[0] - p[0]));
  };
  const ia = seg(a);
  const inside = pts.map((p, i) => i).filter((i) => pts[i][0] > a && pts[i][0] < b);
  const firstEnd = inside.length ? pts[inside[0]][0] : b;
  out.push(point(a, L.valueAt(pts, a), ia >= 0 ? bend(ia, a, Math.min(firstEnd, pts[ia + 1]?.[0] ?? b)) : 0));
  for (const i of inside) {
    const next = Math.min(b, pts[i + 1]?.[0] ?? b);
    out.push(point(pts[i][0], pts[i][1], bend(i, pts[i][0], next)));
  }
  out.push(point(b, L.valueAt(pts, b), 0));
  return out;
}

// A stem's copy (`id`) moved onto its part's recording (`f` from stemFields), through the clip
// commands, so it is what any edit would make. Inside the separation's one undo step.
export function placeStem(w, id, f) {
  if (f.at != null) L.moveClip(w, id, { at: f.at });
  L.trimClip(w, id, f.trim);
  if (f.fade) L.fadeClip(w, id, { fadeIn: f.fade.in, fadeOut: f.fade.out });
  if ('xfade' in f) A.setCrossfade(w, id, 0);
  if (f.warp) L.setWarp(w, id, { markers: f.warp.markers });
  if (f.envelopes) {
    for (const key of Object.keys(M.itemOf(w, id)?.envelopes || {})) if (!f.envelopes[key]) A.setClipEnvelope(w, id, key, null);
    for (const [key, pts] of Object.entries(f.envelopes)) A.setClipEnvelope(w, id, key, pts);
  }
}

// After a time selection's separation the original stops playing its part: the part [at, end)
// is split off the clip `c` (L.clipOf, as it was) and its volume envelope set flat at zero; the
// rest plays on. Returns the silenced part's item.
export function silencePart(w, c, part) {
  if (part.end < c.at + c.len - 0.001) L.splitClip(w, c.id, part.end);
  const mid = part.at > c.at + 0.001 ? L.splitClip(w, c.id, part.at) : M.itemOf(w, c.id);
  if (!mid) return null;
  A.setClipEnvelope(w, mid.id, 'gain', [[part.from / RATE, 0], [part.to / RATE, 0]]);
  return mid;
}
