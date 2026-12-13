// Arrangement editing in Ableton's manner, on Lite's song fields (core/lite.js):
//
// - Insert Time, Delete Time and Duplicate Time over a time range across every track: clips (split
//   at the range's edges), automation, sections, what hangs on the time scale, tempo changes, time
//   signatures (whole bars) and the loop all move together, keeping their bars.
// - Crossfades: a clip's `xfade` crossfades it with the clip it meets (or overlaps) at its start
//   on its track, centred on that start, both sides equal-power; `crossfaded` works out what the
//   engine plays for each clip.
// - Clip envelopes: an audio clip's gain and pan (`envelopes`, at seconds of its recording); a MIDI
//   clip's device parameters (at beats of the clip), which take the place of the track's
//   automation while it plays (`playedAutomation`).
// - Consolidate, Crop and Reverse (the audio itself is rendered by the page; these place it).
//
// Times are seconds on the time scale unless said otherwise.

import { addTake, itemOf, itemsIn, makeItem, newId, roomOf, updateItem, updateRoom } from './model.js';
import * as L from './lite.js';

const EPS = 1e-6;
const ms = (t) => Math.round(t * 1000) / 1000;

// ---- Time ----

// The tempo after a time edit, in beats: kind 'insert' (dB beats of the tempo at Ba put in at
// Ba), 'delete' (Ba..Bb taken out) or 'duplicate' (Ba..Bb repeated after Bb). Tempo changes and
// ramps move with what follows; a ramp across an edge is kept exact where it can be. Time
// signatures move by whole bars when both edges are on bar lines.
export function editTempo(tempo, kind, Ba, Bb) {
  const map = L.tempoMap(tempo);
  if (!tempo.points?.length && !tempo.sigs?.length) return tempo;
  const dB = Bb - Ba;
  const pts = [{ b: 0, bpm: tempo.bpm, ramp: !!tempo.ramp }, ...(tempo.points || []).map((p) => ({ ...p, ramp: !!p.ramp }))];
  const segOf = (B) => pts.filter((p) => p.b <= B + EPS).pop() || pts[0];
  const bpmOf = (B) => L.bpmAt(map, L.timeAt(map, B));
  const rampOver = (B) => segOf(B).ramp && pts.some((p) => p.b > B + EPS) && segOf(B).b < B - EPS;
  let out;
  if (kind === 'insert') {
    const held = bpmOf(Ba);
    out = [
      ...pts.filter((p) => p.b < Ba - EPS),
      ...(rampOver(Ba) ? [{ b: Ba, bpm: held, ramp: false }, { b: Ba + dB, bpm: held, ramp: true }] : []),
      ...pts.filter((p) => p.b >= Ba - EPS).map((p) => ({ ...p, b: p.b + dB })),
    ];
  } else if (kind === 'delete') {
    out = [
      ...pts.filter((p) => p.b < Ba - EPS),
      { b: Ba, bpm: bpmOf(Bb), ramp: segOf(Bb).ramp && pts.some((p) => p.b > Bb + EPS) },
      ...pts.filter((p) => p.b >= Bb - EPS).map((p) => ({ ...p, b: p.b - dB })),
    ];
  } else {
    out = [
      ...pts.filter((p) => p.b < Bb - EPS),
      { b: Bb, bpm: bpmOf(Ba), ramp: segOf(Ba).ramp },
      ...pts.filter((p) => p.b > Ba + EPS && p.b < Bb - EPS).map((p) => ({ ...p, b: p.b + dB })),
      { b: Bb + dB, bpm: bpmOf(Bb), ramp: segOf(Bb).ramp && pts.some((p) => p.b > Bb + EPS) },
      ...pts.filter((p) => p.b >= Bb - EPS).map((p) => ({ ...p, b: p.b + dB })),
    ];
  }
  // At one beat the later entry wins; the first tempo is what lands on beat 0.
  const byBeat = new Map();
  for (const p of out) byBeat.set(Math.round(p.b * 16) / 16, p);
  const sorted = [...byBeat.entries()].sort((a, b) => a[0] - b[0]).map(([b, p]) => ({ ...p, b }));
  const first = sorted.filter((p) => p.b <= 0).pop() || pts[0];
  const rest = sorted.filter((p) => p.b > 0);
  // A change to the tempo it already has, not ramping either side, is no change.
  const points = rest.filter((p, i) => {
    const prev = i ? rest[i - 1] : first;
    return !(p.bpm === prev.bpm && !p.ramp && !prev.ramp);
  }).map((p) => (p.ramp ? { b: p.b, bpm: p.bpm, ramp: true } : { b: p.b, bpm: p.bpm }));
  const next = { ...tempo, bpm: first.bpm };
  delete next.points; delete next.ramp;
  if (points.length) { next.points = points; if (first.ramp) next.ramp = true; }
  const sigs = editSigs(tempo, map, kind, Ba, Bb);
  delete next.sigs;
  if (sigs.length) next.sigs = sigs;
  return L.tempoOf({ tempo: next });
}

function editSigs(tempo, map, kind, Ba, Bb) {
  const sigs = tempo.sigs || [];
  if (!sigs.length) return sigs;
  const A = L.barAt(map, Ba), B = L.barAt(map, Bb);
  const onBar = Math.abs(A.b0 - Ba) < EPS && Math.abs(B.b0 - Bb) < EPS;
  if (!onBar) return sigs;
  const n = B.bar - A.bar; // whole bars in the range
  // The meter of a bar (0-based) as saved ({ beats, unit? }), and a change to it at bar b.
  const meterAt = (bar) => { const x = L.barAt(map, L.barBeatOf(map, bar)); return x.unit !== 4 ? { beats: x.num, unit: x.unit } : { beats: x.num }; };
  const same = (x, y) => L.meterText(x) === L.meterText(y);
  // Bars here are 1-based, as saved; A.bar is 0-based.
  const a1 = A.bar + 1, b1 = B.bar + 1;
  if (kind === 'insert') return sigs.map((m) => (m.bar >= a1 ? { ...m, bar: m.bar + n } : m));
  if (kind === 'delete') {
    const out = sigs.filter((m) => m.bar < a1);
    if (!same(meterAt(B.bar), meterAt(A.bar - 1 >= 0 ? A.bar - 1 : 0)) && a1 >= 2) out.push({ bar: a1, ...meterAt(B.bar) });
    return out.concat(sigs.filter((m) => m.bar > b1).map((m) => ({ ...m, bar: m.bar - n })));
  }
  const out = sigs.filter((m) => m.bar <= b1 - 1 || m.bar < a1);
  if (b1 >= 2) out.push({ bar: b1, ...meterAt(A.bar) });
  out.push(...sigs.filter((m) => m.bar > a1 && m.bar < b1).map((m) => ({ ...m, bar: m.bar + n })));
  out.push({ bar: b1 + n, ...meterAt(B.bar) });
  out.push(...sigs.filter((m) => m.bar >= b1).map((m) => ({ ...m, bar: m.bar + n })));
  const byBar = new Map();
  for (const m of out) byBar.set(m.bar, m);
  return [...byBar.values()].sort((x, y) => x.bar - y.bar);
}

// An envelope's points after a time edit (`at` maps a time after the edit's point; `copy` a
// time inside a duplicated range to its copy). Values hold across inserted time; a deleted
// range leaves a step from the value where it began to the one where it ended.
export function editPoints(points, kind, a, b, at, copy) {
  if (!points?.length) return points;
  const v = (t) => L.valueAt(points, t);
  const move = (f) => (p) => [f(p[0]), ...p.slice(1)];
  let out;
  if (kind === 'insert') {
    const va = v(a);
    out = [...points.filter((p) => p[0] < a - EPS), [a, va], [at(a), va], ...points.filter((p) => p[0] >= a - EPS).map(move(at))];
  } else if (kind === 'delete') {
    out = [...points.filter((p) => p[0] < a - EPS), [a, v(a)], [a, v(b)], ...points.filter((p) => p[0] >= b - EPS).map(move(at))];
  } else {
    const va = v(a), vb = v(b);
    out = [
      ...points.filter((p) => p[0] < b - EPS), [b, vb], [b, va],
      ...points.filter((p) => p[0] > a + EPS && p[0] < b - EPS).map(move(copy)),
      [at(b), vb], ...points.filter((p) => p[0] >= b - EPS).map(move(at)),
    ];
  }
  out = out.map((p) => [ms(Math.max(0, p[0])), ...p.slice(1)]);
  // Exact repeats go; at most two points (a step) at one time.
  return out.filter((p, i) => {
    const q = out[i - 1], r = out[i + 1];
    if (q && q[0] === p[0] && q[1] === p[1]) return false;
    return !(q && r && q[0] === p[0] && r[0] === p[0]);
  });
}

// Splits every clip (audio and MIDI) that crosses time t.
function splitAt(world, roomId, t) {
  const room = roomOf(world, roomId);
  const audio = L.clipsOf(world, roomId);
  const midi = L.midiClipsOf(world, roomId);
  for (const c of [...audio, ...midi]) if (c.at < t - 0.001 && c.at + c.len > t + 0.001) L.splitClip(world, c.id, t);
  return room;
}

// Insert Time (kind 'insert': b - a of silence at a), Delete Time ('delete': a..b taken out) or
// Duplicate Time ('duplicate': a..b again right after b), across every track. Returns the
// clips made (duplicates), or [].
export function editTime(world, roomId, kind, a, b) {
  const room = roomOf(world, roomId);
  if (!room || !(b > a + 0.0005)) return [];
  a = Math.max(0, a);
  const tempo0 = L.tempoOf(room), m0 = L.tempoMap(tempo0);
  const Ba = L.beatAt(m0, a), Bb = L.beatAt(m0, b), dB = Bb - Ba;
  splitAt(world, roomId, a);
  if (kind !== 'insert') splitAt(world, roomId, b);
  const tempo1 = editTempo(tempo0, kind, Ba, Bb);
  updateRoom(world, roomId, { tempo: tempo1 });
  const m1 = L.tempoMap(L.tempoOf(roomOf(world, roomId)));
  const shift = (t, d) => Math.max(0, L.timeAt(m1, L.beatAt(m0, t) + d));
  // Where a time after the edit's point goes; where a time inside a duplicated range copies to.
  const from = kind === 'duplicate' ? b : kind === 'delete' ? b : a;
  const at = (t) => (t < from - EPS && kind !== 'delete' ? t : shift(t, kind === 'delete' ? -dB : dB));
  const copy = (t) => shift(t, dB);
  const inside = (c) => c.at >= a - 0.001 && c.at + c.len <= b + 0.001;
  // Clips: those inside a deleted range go (recordings to the bin); a duplicated range's are
  // copied after it; everything after moves.
  const audio = L.clipsOf(world, roomId);
  const midi = L.midiClipsOf(world, roomId);
  const made = [];
  const dup = kind === 'duplicate' ? [...audio, ...midi].filter(inside) : [];
  for (const c of audio) {
    if (kind === 'delete' && inside(c)) { L.removeClip(world, c.id); continue; }
    if (c.at >= from - 0.001) L.moveClip(world, c.id, { at: at(c.at) });
  }
  for (const c of midi) {
    if (kind === 'delete' && inside(c)) { L.removeClip(world, c.id); continue; }
    if (c.at >= from - 0.001) L.updateMidi(world, c.id, { at: at(c.at), len: Math.max(0.05, at(c.at + c.len) - at(c.at)) });
  }
  for (const c of dup) {
    const x = L.copyClip(world, c.id, { at: copy(c.at) });
    if (!x) continue;
    if (L.isMidi(world, x.id)) L.updateMidi(world, x.id, { at: copy(c.at), len: Math.max(0.05, copy(c.at + c.len) - copy(c.at)) });
    made.push(x);
  }
  // Automation, sections, what hangs on the time scale, the loop.
  const r = roomOf(world, roomId);
  if (Array.isArray(r.tracks) && r.tracks.some((t) => t?.automation)) {
    updateRoom(world, roomId, {
      tracks: r.tracks.map((t) => (t?.automation ? { ...t, automation: Object.fromEntries(Object.entries(t.automation).map(([k, ps]) => [k, Array.isArray(ps) ? editPoints(ps, kind, a, b, at, copy) : ps])) } : t)),
    });
  }
  if (Array.isArray(r.markers) && r.markers.length) {
    const markers = [];
    for (const m of r.markers) {
      const t = Number(m.t) || 0;
      if (kind === 'delete' && t >= a - EPS && t < b - EPS) continue;
      markers.push(t >= from - EPS || (kind === 'delete' && t >= b - EPS) ? { ...m, t: ms(at(t)) } : m);
      if (kind === 'duplicate' && t >= a - EPS && t < b - EPS) markers.push({ ...m, id: newId('k'), t: ms(copy(t)) });
    }
    updateRoom(world, roomId, { markers: markers.sort((x, y) => x.t - y.t) });
  }
  for (const item of itemsIn(world, roomId)) {
    if (item.anchor?.to !== 'ruler') continue;
    const t = Number(item.anchor.t) || 0;
    const nt = kind === 'delete' && t >= a && t < b ? a : t >= from - EPS ? at(t) : t;
    if (nt !== t) updateItem(world, item.id, { anchor: { ...item.anchor, t: ms(nt) } });
  }
  const l = L.loopOf(r);
  if (l.end > l.start) {
    const f = (t) => (kind === 'delete' ? (t < a ? t : t < b ? a : at(t)) : t >= from - EPS ? at(t) : t);
    updateRoom(world, roomId, { loop: { start: L.gridTime(m1, f(l.start)), end: L.gridTime(m1, f(l.end)), on: l.on } });
  }
  return made;
}

export const insertTime = (world, roomId, a, b) => editTime(world, roomId, 'insert', a, b);
export const deleteTime = (world, roomId, a, b) => editTime(world, roomId, 'delete', a, b);
export const duplicateTime = (world, roomId, a, b) => editTime(world, roomId, 'duplicate', a, b);

// ---- Crossfades ----

// The clip each audio clip crossfades into at its start: the one on its track that ends at its
// start or past it (and starts before it), the latest-ending if several. Map id → that clip.
// (Each lane's clips in order of their starts, with the clip that ends last so far: n log n, not
// n², so a 12,000-clip song's sync doesn't spend seconds here. Of clips ending together, the
// first in `clips` wins, as a pass over them all would pick.)
export function crossfadeNeighbours(clips) {
  const out = new Map();
  const lanes = new Map();
  clips.forEach((c, i) => {
    if (c.midi) return;
    let l = lanes.get(c.lane);
    if (!l) lanes.set(c.lane, (l = []));
    l.push([c, i]);
  });
  for (const list of lanes.values()) {
    if (list.length < 2) continue;
    list.sort((x, y) => x[0].at - y[0].at || x[1] - y[1]);
    let best = null, bestI = -1; // of the clips starting before the one at j
    let k = 0;
    for (const [c] of list) {
      // Every clip starting before c.at - 0.0005 joins the running best.
      while (k < list.length && list[k][0].at < c.at - 0.0005) {
        const [d, i] = list[k++];
        const e = d.at + d.len, be = best ? best.at + best.len : -Infinity;
        if (!best || e > be || (e === be && i < bestI)) { best = d; bestI = i; }
      }
      if (best && !(best.at + best.len < c.at - 0.0005)) out.set(c.id, best);
    }
  }
  return out;
}

// What the engine plays for each audio clip with its crossfades: id → { at, offset, len, fadeIn,
// fadeOut, powerIn, powerOut } (seconds) for clips a crossfade changes. A crossfade of length x
// on clip B (its `xfade`) where clip A meets it at P = B's start runs over P - x/2 .. P + x/2:
// B starts early by up to x/2 (as far as its recording has audio before its trim), A runs on
// past P by up to x/2 (as far as it has audio after) or stops there if it went further, and
// both fade with equal power over what they share.
export function crossfaded(clips) {
  const out = new Map();
  const get = (c) => out.get(c.id) || { at: c.at, offset: c.offset, len: c.len, fadeIn: c.fadeIn, fadeOut: c.fadeOut, powerIn: false, powerOut: false };
  const n = crossfadeNeighbours(clips);
  for (const b of clips) {
    if (b.midi || !(b.xfade > 0) || !n.has(b.id)) continue;
    const a = n.get(b.id);
    const P = b.at;
    const half = b.xfade / 2;
    const before = Math.min(half, b.offset); // B's audio before its trim
    const aEnd = a.at + a.len;
    const after = aEnd > P ? half : Math.min(half, a.length - (a.offset + a.len)); // A's audio past its end
    const s = P - before, e = P + Math.max(0, after);
    if (!(e > s + 0.0005)) continue;
    const gb = get(b);
    out.set(b.id, { ...gb, at: s, offset: b.offset - before, len: b.len + before, fadeIn: e - s, powerIn: true });
    const ga = get(a);
    const alen = e - a.at;
    out.set(a.id, { ...ga, len: alen, fadeOut: e - s, powerOut: true, fadeIn: Math.min(ga.fadeIn, alen - (e - s)) });
  }
  return out;
}

// The longest crossfade clip `c` can have with the clip it meets (half of the shorter clip on
// each side), or 0 when nothing meets it.
export function maxCrossfade(clips, c) {
  const a = crossfadeNeighbours(clips).get(c.id);
  if (!a) return 0;
  return Math.max(0, Math.min(c.len, a.len));
}

export function setCrossfade(world, itemId, seconds) {
  const x = Math.max(0, Math.round(seconds * 1000) / 1000);
  return updateItem(world, itemId, { xfade: x > 0 ? x : undefined });
}

// ---- Clip envelopes ----

// An envelope's points [[t, v, curve?]] played on a loop (Live's clip envelopes looping with
// their clip, or on their own when unlinked): what is in [0, len) comes round every `len`, over
// [from, to). Each time round starts with the loop's value at 0 straight after the last one's
// value at its end, so the jump is exact. Times in any unit (beats, seconds, frames).
export function loopPoints(points, len, from, to) {
  if (!points?.length || !(len > 0) || !(to > from)) return [];
  const inside = points.filter((p) => p[0] >= 0 && p[0] < len - EPS);
  const v0 = L.valueAt(points, 0), vEnd = L.valueAt(points, len - EPS);
  const out = [];
  for (let k = Math.floor(from / len); k * len < to; k++) {
    const s = k * len;
    if (out.length) out.push([s - EPS, vEnd]);
    if (!inside.length || inside[0][0] > EPS) out.push([s, v0]);
    for (const p of inside) out.push([s + p[0], ...p.slice(1)]);
  }
  // Cut to [from, to], with the values at the edges.
  const at = (t) => L.valueAt(out, t);
  const kept = out.filter((p) => p[0] > from + EPS && p[0] < to - EPS);
  const a = at(from), b = at(to);
  // A curve that started before `from` is dropped with its point: the cut edge is straight.
  return [[from, a], ...kept, [to, b]];
}

// A clip's envelope as it plays, in its own unit and from its own start, over [0, span): its
// points, or looped every `loop` when its envelopes are unlinked (null: as they are).
export const playedEnvelope = (points, loop, span) => (loop > 0 ? loopPoints(points, loop, 0, span) : points);

// An audio clip's envelope (key 'gain' or 'pan') as the engine takes it: [[frames from where
// the clip starts playing, value]], through its warp (its points are at seconds of the
// recording). `start`: the seconds the engine's clip starts before the clip (a crossfade's).
// `loopSeconds`: an unlinked envelope's length on the time scale (it loops from the clip's start).
export function clipEnvelopeFrames(c, key, rate, start = 0, loopSeconds = 0) {
  const pts = c.envelopes?.[key];
  if (!pts?.length) return null;
  if (loopSeconds > 0) {
    const local = pts.map((p) => [L.clipOffset(c, p[0]) - c.offset, p[1]]);
    return loopPoints(local, loopSeconds, 0, c.len).map((p) => [Math.max(0, Math.round((p[0] + start) * rate)), p[1]]);
  }
  return pts.map((p) => [Math.max(0, Math.round((L.clipOffset(c, p[0]) - c.offset + start) * rate)), p[1]]);
}

// An unlinked envelope's length in seconds on the time scale for a clip (its envLoop is in
// beats, at the tempo where the clip starts), or 0 when linked.
export function envLoopSeconds(c, tempo) {
  if (!(c.envLoop > 0)) return 0;
  const map = L.tempoMap(tempo);
  const b = L.beatAt(map, c.at);
  return L.timeAt(map, b + c.envLoop) - c.at;
}

// Sets (beats) or clears (0 or null: linked) a clip's unlinked envelope length.
export function setClipEnvLoop(world, itemId, beats) {
  const loop = L.envLoopOf(beats);
  if (L.isMidi(world, itemId)) return L.updateMidi(world, itemId, { envLoop: loop || 0 });
  return updateItem(world, itemId, { envLoop: loop || undefined });
}

// A session slot's clip envelopes as the engine plays them, for a slot made at `tempo` (its
// bpm as slotTiming takes it): [{ key, points: [[frame from the loop's start, value, curve?]] }],
// over one time round its loop; and the envelopes' own loop in frames (0: with the clip's).
// An audio slot's points are at seconds of its recording (through its warp, from its trim
// start), a MIDI slot's at beats.
export function slotEnvelopeFrames(slot, tempo, rate) {
  const env = slot.envelopes || {};
  const beat = 60 / tempo.bpm;
  const f = slot.kind === 'audio' && slot.warp?.on ? slot.warp.bpm / tempo.bpm : 1;
  const sec = (t) => (slot.kind === 'audio' ? (t - slot.offset) * f : t * beat);
  const loop = slot.envLoop > 0 ? slot.envLoop * beat * rate : 0;
  const list = Object.entries(env).filter(([, ps]) => ps?.length).map(([key, ps]) => ({
    key, points: ps.map((p) => [Math.max(0, Math.round(sec(p[0]) * rate)), p[1], p[2] || 0]),
  }));
  return { list, loop: Math.round(loop) };
}

// Live's "lock envelopes" off: automation moves with the clips that move. For clips moved
// from (lane, a..b) by dt seconds to lane + dl, the envelopes of every key on the old lane over
// a..b go with them (left as they were on the old lane, as Live does, only when copying). Returns
// [[lane, key, points]] to set. `tracks` are the song's tracks; `moves` [{ lane, at, len }].
export function movedAutomation(tracks, moves, dt, dl, copy = false) {
  const out = new Map(); // `${lane}|${key}` → points
  const get = (lane, key) => out.get(`${lane}|${key}`) ?? (tracks[lane]?.automation?.[key] || []);
  if (!dt && !dl) return [];
  // Ranges are taken first from what was there, so moves don't feed each other.
  const taken = moves.map((m) => ({ ...m, env: Object.fromEntries(Object.entries(tracks[m.lane]?.automation || {}).map(([k, ps]) => [k, ps])) }));
  for (const m of taken) {
    const a = m.at, b = m.at + m.len;
    for (const [key, ps] of Object.entries(m.env)) {
      if (!ps.length) continue;
      const inside = ps.filter((p) => p[0] > a + EPS && p[0] < b - EPS);
      const edge = [[a, L.valueAt(ps, a)], ...inside, [b, L.valueAt(ps, b)]];
      if (!copy) {
        // The old place keeps its line across the gap, as if the stretch had never been there.
        const from = get(m.lane, key);
        const before = from.filter((p) => p[0] < a - EPS), after = from.filter((p) => p[0] > b + EPS);
        const va = L.valueAt(from, a), vb = L.valueAt(from, b);
        out.set(`${m.lane}|${key}`, [...before, [a, va], [b, vb], ...after]);
      }
      const to = m.lane + dl;
      if (!tracks[to]) continue;
      const dest = get(to, key);
      const na = a + dt, nb = b + dt;
      const destBefore = dest.filter((p) => p[0] < na - EPS), destAfter = dest.filter((p) => p[0] > nb + EPS);
      const keep = (t) => (dest.length ? [[t, L.valueAt(dest, t)]] : []);
      out.set(`${to}|${key}`, [...destBefore, ...keep(na - 2 * EPS), ...edge.map((p) => [Math.max(0, p[0] + dt), ...p.slice(1)]), ...keep(nb + 2 * EPS), ...destAfter]);
    }
  }
  return [...out].map(([k, ps]) => { const i = k.indexOf('|'); return [Number(k.slice(0, i)), k.slice(i + 1), ps]; });
}

// Sets one envelope of a clip: points [[t, v]] at seconds of its recording (audio) or beats of
// the clip (MIDI); none removes it.
export function setClipEnvelope(world, itemId, key, points) {
  if (L.isMidi(world, itemId)) {
    const c = L.midiClipsOf(world, itemOf(world, itemId)?.room ?? midiRoom(world, itemId)).find((x) => x.id === itemId);
    const envelopes = { ...(c?.envelopes || {}) };
    if (points?.length) envelopes[key] = points; else delete envelopes[key];
    return L.updateMidi(world, itemId, { envelopes });
  }
  const item = itemOf(world, itemId);
  if (!item) return null;
  const envelopes = { ...L.clipEnvelopesOf(item.envelopes) };
  if (points?.length) envelopes[key] = L.clipEnvelopesOf({ [key]: points })[key] || [];
  else delete envelopes[key];
  return updateItem(world, itemId, { envelopes: Object.keys(envelopes).length ? envelopes : undefined });
}
const midiRoom = (world, id) => (world.rooms || []).find((r) => Array.isArray(r.midi) && r.midi.some((c) => c?.id === id))?.id;

// An envelope point's place and value from a clip's view: x seconds on the time scale → the
// recording's second (audio) or the clip's beat (MIDI).
export function envTime(c, t, tempo) {
  if (!c.midi) return L.clipSource(c, c.offset + (t - c.at));
  const map = L.tempoMap(tempo);
  return L.beatAt(map, t) - L.beatAt(map, c.at) + (c.beatOffset || 0);
}
// And back: an envelope point's time on the time scale.
export function envSeconds(c, x, tempo) {
  if (!c.midi) return c.at + L.clipOffset(c, x) - c.offset;
  const map = L.tempoMap(tempo);
  return L.timeAt(map, L.beatAt(map, c.at) + x - (c.beatOffset || 0));
}

// A track's automation for `key` as it plays: within each of its MIDI clips that has an
// envelope for it, the clip's envelope instead (Ableton's clip envelopes for device
// parameters), stepping back to the track's own at the clip's end.
export function playedAutomation(points, key, midiClips, tempo) {
  const clips = midiClips.filter((c) => c.envelopes?.[key]?.length).sort((x, y) => x.at - y.at);
  if (!clips.length) return points || [];
  let out = [...(points || [])];
  for (const c of clips) {
    const s = c.at, e = c.at + c.len;
    // Unlinked, the envelope loops every envLoop beats of the clip's content (from beat 0, so
    // a clip trimmed at its start is still on the loop's grid).
    const map = L.tempoMap(tempo);
    const b0 = c.beatOffset || 0, span = L.beatAt(map, e) - L.beatAt(map, s);
    const src = c.envLoop > 0 ? loopPoints(c.envelopes[key], c.envLoop, b0, b0 + span) : c.envelopes[key];
    const env = src.map((p) => [envSeconds(c, p[0], tempo), ...p.slice(1)]);
    const inside = env.filter((p) => p[0] > s + EPS && p[0] < e - EPS);
    const own = (t) => L.valueAt(env, t);
    const track = (t) => (out.length ? L.valueAt(out, t) : null);
    const before = out.filter((p) => p[0] < s - EPS), after = out.filter((p) => p[0] > e + EPS);
    const back = track(e);
    out = [...before, ...(track(s) != null ? [[s, track(s)]] : []), [s, own(s)], ...inside, [e, own(e)], ...(back != null ? [[e, back]] : []), ...after];
  }
  return out.map((p) => [ms(p[0]), ...p.slice(1)]);
}

// ---- Consolidate, crop, reverse ----

// MIDI clips on one track merged into one over a..b (Consolidate): their notes and controller
// lanes inside the range, at beats from a. The originals go. Returns the new clip.
export function consolidateMidi(world, roomId, ids, a, b, now = Date.now()) {
  const room = roomOf(world, roomId);
  const tempo = L.tempoOf(room), map = L.tempoMap(tempo);
  const clips = L.midiClipsOf(world, roomId).filter((c) => ids.includes(c.id));
  if (!clips.length) return null;
  const Ba = L.beatAt(map, a), Bb = L.beatAt(map, b);
  const notes = [];
  let cc = {};
  for (const c of clips) {
    const b0 = L.beatAt(map, c.at) - c.offset; // the clip's beat 0
    const lo = Math.max(c.offset, Ba - b0), hi = Math.min(c.offset + (L.beatAt(map, c.at + c.len) - L.beatAt(map, c.at)), Bb - b0);
    for (const nt of c.notes) {
      if (nt.t < lo - EPS || nt.t >= hi - EPS) continue;
      notes.push({ ...nt, t: b0 + nt.t - Ba, d: Math.min(nt.d, hi - nt.t) });
    }
    if (c.cc) cc = L.mergeLanes(cc, L.lanesIn(c.cc, lo, hi, b0 - Ba));
  }
  for (const c of clips) L.removeClip(world, c.id);
  const lane = clips[0].lane;
  const clip = L.addMidiClip(world, roomId, { lane, at: a, len: b - a, name: clips[0].name, notes }, now);
  if (clip && Object.keys(cc).length) L.updateMidi(world, clip.id, { cc });
  return clip;
}

// A new recording (already kept with the song) in place of audio clips on one track over a..b
// (Consolidate): the originals go to the bin. Returns the new clip's item.
export function placeConsolidated(world, roomId, ids, { lane, at, media, mime = 'audio/wav', seconds, name = 'Consolidated' }, now = Date.now()) {
  for (const id of ids) L.removeClip(world, id);
  return makeItem(world, roomId, { kind: 'memo', media, mime, seconds: ms(seconds), takeName: 'Take 1', text: name, at: L.gridTime(L.tempoMapOf(roomOf(world, roomId)), at), lane }, now);
}

// The audio clips whose sound falls in a..b on `lane`, and the MIDI clips.
export function clipsIn(clips, lane, a, b) {
  return clips.filter((c) => c.lane === lane && c.at < b - 0.0005 && c.at + c.len > a + 0.0005);
}

// Crop: a MIDI clip keeps only the notes and lanes it shows, from beat 0.
export function cropMidi(world, id) {
  const room = (world.rooms || []).find((r) => Array.isArray(r.midi) && r.midi.some((c) => c?.id === id));
  if (!room) return null;
  const map = L.tempoMap(L.tempoOf(room));
  const c = L.midiClipsOf(world, room.id).find((x) => x.id === id);
  const len = L.beatAt(map, c.at + c.len) - L.beatAt(map, c.at);
  const lo = c.offset, hi = c.offset + len;
  const notes = c.notes.filter((n) => n.t >= lo - EPS && n.t < hi - EPS).map((n) => ({ ...n, t: n.t - lo, d: Math.min(n.d, hi - n.t) }));
  const cc = c.cc ? L.lanesIn(c.cc, lo, hi, -lo) : undefined;
  const envelopes = c.envelopes ? Object.fromEntries(Object.entries(c.envelopes).map(([k, ps]) => [k, ps.filter((p) => p[0] >= lo && p[0] <= hi).map((p) => [p[0] - lo, ...p.slice(1)])]).filter(([, ps]) => ps.length)) : undefined;
  const r = roomOf(world, room.id);
  updateRoom(world, room.id, { midi: r.midi.map((x) => (x?.id === id ? { ...x, notes, offset: 0, cc, envelopes } : x)) });
  return L.midiClipsOf(world, room.id).find((x) => x.id === id);
}

// Crop: an audio clip plays a new recording of just what it showed (`media`, `seconds`; its
// trimmed part of the old one, rendered by the page), as a new take. Its envelopes and warp
// markers move with the audio.
export function cropAudio(world, id, { media, mime = 'audio/wav', seconds }) {
  const item = itemOf(world, id);
  const c = L.clipOf(item, item ? roomOf(world, item.room) : null);
  if (!c) return null;
  const s0 = L.clipSource(c, c.offset);
  const shiftEnv = (pts) => pts.filter((p) => p[0] >= s0 - EPS && p[0] <= s0 + seconds + EPS).map((p) => [ms(p[0] - s0), ...p.slice(1)]);
  addTake(world, item, { media, mime, seconds, name: 'Cropped' });
  const changes = { trim: { start: 0, end: seconds } };
  if (item.envelopes) changes.envelopes = Object.fromEntries(Object.entries(L.clipEnvelopesOf(item.envelopes)).map(([k, ps]) => [k, shiftEnv(ps)]));
  if (item.warp?.markers?.length) {
    const b0 = L.warpBeat(c.warp, s0);
    changes.warp = { ...item.warp, markers: item.warp.markers.filter((m) => m.s > s0 && m.s < s0 + seconds).map((m) => ({ s: ms(m.s - s0), b: m.b - b0 })) };
  }
  return updateItem(world, id, changes);
}

// Reverse: an audio clip plays its recording backwards (`media`: the whole take reversed, kept
// with the song by the page), as a new take; its trim, fades and envelopes mirror, so the same
// stretch of sound plays, backwards, in the same place. Warp markers are dropped (the tempo
// stays).
export function reverseAudio(world, id, { media, mime = 'audio/wav', seconds }) {
  const item = itemOf(world, id);
  const c = L.clipOf(item, item ? roomOf(world, item.room) : null);
  if (!c) return null;
  const raw = c.raw;
  const ts = num(item.trim?.start, 0), te = num(item.trim?.end, raw);
  const mirror = (pts) => pts.map((p) => [ms(raw - p[0]), ...p.slice(1)]).sort((x, y) => x[0] - y[0]);
  addTake(world, item, { media, mime, seconds, name: 'Reversed' });
  const changes = {
    trim: { start: ms(Math.max(0, raw - te)), end: ms(Math.max(0, raw - ts)) },
    fade: { in: num(item.fade?.out, 0), out: num(item.fade?.in, 0) },
    reversed: item.reversed ? undefined : true,
  };
  if (item.envelopes) changes.envelopes = Object.fromEntries(Object.entries(L.clipEnvelopesOf(item.envelopes)).map(([k, ps]) => [k, mirror(ps)]));
  if (item.warp?.markers?.length) changes.warp = { ...item.warp, markers: [] };
  return updateItem(world, id, changes);
}
const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);

// Reversed audio: the samples in the other order (a copy).
export function reversed(samples) {
  const out = new Float32Array(samples.length);
  for (let i = 0, n = samples.length; i < n; i++) out[i] = samples[n - 1 - i];
  return out;
}

// Cut Time: the range taken out as Delete Time does, with what was in it kept to paste back
// (Paste Time). Returns { len (seconds), beats, audio: [items], midi: [clips] } with times
// from the range's start.
export function cutTime(world, roomId, a, b) {
  const room = roomOf(world, roomId);
  if (!room || !(b > a + 0.0005)) return null;
  splitAt(world, roomId, a);
  splitAt(world, roomId, b);
  const map = L.tempoMapOf(roomOf(world, roomId));
  const inside = (c) => c.at >= a - 0.001 && c.at + c.len <= b + 0.001;
  const audio = L.clipsOf(world, roomId).filter(inside).map((c) => ({ ...JSON.parse(JSON.stringify(itemOf(world, c.id))), at: c.at - a }));
  const midi = L.midiClipsOf(world, roomId).filter(inside).map((c) => ({ ...JSON.parse(JSON.stringify(c)), at: c.at - a }));
  const snap = { len: b - a, beats: L.beatAt(map, b) - L.beatAt(map, a), audio, midi };
  editTime(world, roomId, 'delete', a, b);
  return snap;
}

// Paste Time: the cut range's beats put in at `at`, and its clips back in them. Returns the
// clips made.
export function pasteTime(world, roomId, at, snap, now = Date.now()) {
  const room = roomOf(world, roomId);
  if (!room || !snap) return [];
  const map = L.tempoMapOf(room);
  const end = L.timeAt(map, L.beatAt(map, at) + snap.beats);
  editTime(world, roomId, 'insert', at, end);
  const made = [];
  for (const it of snap.audio) {
    const copy = { ...JSON.parse(JSON.stringify(it)), id: newId('i', now), room: roomId, created: now, updated: now, at: L.gridTime(map, at + it.at) };
    world.items.push(copy);
    made.push(copy);
  }
  for (const c of snap.midi) {
    const x = L.addMidiClip(world, roomId, { lane: c.lane, at: at + c.at, len: c.len, name: c.name, notes: c.notes, offset: c.offset }, now);
    if (x && (c.cc || c.envelopes || c.scale)) L.updateMidi(world, x.id, { cc: c.cc, envelopes: c.envelopes, scale: c.scale });
    if (x) made.push(x);
  }
  return made;
}
