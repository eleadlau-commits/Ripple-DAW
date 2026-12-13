// The bounce family (Live 12.2 and 12.3's, from Live's manual, "Bounce to Audio"): a track, a
// group, some clips or a time selection committed to audio, as Live does it.
//
//   Bounce Track in Place     the track becomes an audio track playing its own sound (its clips,
//                             instrument and devices, before its fader) as clips trimmed to the
//                             layout its clips had, each named "<clip> (Bounce)"; its Session
//                             slots are bounced too. Its fader, pan, sends and routing stay. Its
//                             audio effects and plug-in effects are kept, switched off (the
//                             referee's call, M26 W2: Live drops them; kept, they can be switched
//                             on again); its instrument and MIDI effects go (an audio track has
//                             none). A frozen track is flattened so (Live renamed "Freeze and
//                             Flatten" and "Flatten" to this command in 12.2).
//   Bounce Group in Place     the same for a group: its bus (its tracks through their faders and
//                             its devices) as one audio track in its place; its tracks go.
//   Bounce to New Track       the selected clips (only those sound) or the time selection, of each
//                             track they are on, to a new audio track just below it (named
//                             "<track> (Bounce)", its colour, fader, pan, sends, routing and their
//                             automation), and the original track is kept, switched off. One new
//                             track per track. Ctrl+B.
//   Bounce Group to New Track the same for a group (its bus); the new track goes after its tracks.
//   Paste Bounced Audio       what was copied (clips, or the time selection they were copied
//                             with) rendered as it sounds now and pasted as audio at the playhead
//                             on the selected track: an audio track, an empty MIDI track (it
//                             becomes an audio track) or, with a take lane's range selected, a new
//                             take of that take lane. Ctrl+Alt+Shift+V.
//
// Every render is the freeze's (freeze.js renderSpan: the song through the export's engine with
// the track at unity, tapped after its fader; in the desktop app through its engine, with the
// plug-ins, in real time when it plays hardware), so a bounce sounds as the track did live
// (bounce.test.mjs and check-lite null-test it against the live render). The files go into the
// song's Bounce folder in the desktop app (Live's Samples/Processed/Bounce). Each command is one
// undo step. Nothing here adds a song field: the clips, tracks and takes are made with the
// existing commands of core/lite.js (re-pointed when ripple-song takes them over).
//
// The rules (what a bounce makes) are plain functions, tested in bounce.test.mjs; the commands
// below them render and then make one change.

import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { RATE } from './engine.js';
import { realtimePanel } from './hwrender.js';
import { renderSpan, renderFrozen, saveToFolder, ringsOut, freezeMode, MAX_TAIL } from './freeze.js';
export { ringsOut };

// Seconds rendered past the last clip of a bounce of clips, for its devices to ring out (as
// freeze's), and the level under which a render is silence (-100 dBFS).
export const TAIL = 4;
export const SILENCE = 1e-5;
// The folder of the song's that bounces go into in the desktop app.
export const BOUNCE_FOLDER = 'Bounce';

// ---- The rules ----

// A bounced clip's or track's name: Live's "<name> (Bounce)"; an unnamed one "(Bounce)".
export const bounceName = (name) => (String(name || '').trim() ? `${String(name).trim().slice(0, 60)} (Bounce)` : '(Bounce)');

// A file name for a bounce, safe for the song's Bounce folder.
export const bounceFile = (name) => `${(String(name || '').replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'Track')} (Bounce).wav`;

// The clips' layout: spans [{ at, len, name }] (seconds) merged where they overlap or meet,
// in time order, each named after its first clip.
export function mergeSpans(spans) {
  const sorted = spans.filter((s) => s && s.len > 0).map((s) => ({ at: s.at, end: s.at + s.len, name: s.name || '' })).sort((a, b) => a.at - b.at || a.end - b.end);
  const out = [];
  for (const s of sorted) {
    const last = out[out.length - 1];
    if (last && s.at <= last.end + 1e-6) last.end = Math.max(last.end, s.end);
    else out.push({ ...s });
  }
  return out;
}

// The tracks of group `lane` whose sends to returns go with them when it is bounced in place
// (as in Live: the bus is bounced, the tracks and their sends are deleted). Their names, for
// the toast that says so; [] for a track that isn't a group.
export function lostSends(tracks, lane) {
  if (!tracks[lane]?.group) return [];
  return L.groupMembers(tracks, lane).filter((l) => L.sendsUsed(tracks[l])).map((l) => tracks[l].name || `Track ${l + 1}`);
}

// The clips a bounce makes from a render of `left`/`right` that starts at `start` (seconds on
// the time scale): one per span of the clips' layout (`spans`, mergeSpans), trimmed to it as
// Live trims bounced clips, except that what still sounds after a span (a reverb's tail, a
// delay's echoes: above SILENCE) is kept on its clip, up to the next span, and what sounds
// before the first span starts it earlier: the bounce plays everything the render holds, so
// it sounds as the track did. Times are kept on the render's frames.
// [{ at, end, name }] (seconds on the time scale).
export function layoutSegments(spans, { start = 0, left, right = left, rate = RATE, floor = SILENCE } = {}) {
  const n = left?.length || 0;
  const merged = mergeSpans(spans);
  const frame = (t) => Math.max(0, Math.min(n, Math.round((t - start) * rate)));
  const loud = (i) => Math.abs(left[i]) > floor || Math.abs(right[i]) > floor;
  const out = [];
  for (let k = 0; k < merged.length; k++) {
    const s = merged[k];
    let a = frame(s.at), b = frame(s.end);
    if (b <= a) continue;
    if (k === 0) {
      let f = 0;
      while (f < a && !loud(f)) f++;
      a = f;
    }
    const until = k + 1 < merged.length ? frame(merged[k + 1].at) : n;
    let last = -1;
    for (let f = until - 1; f >= b; f--) if (loud(f)) { last = f; break; }
    if (last >= 0) b = Math.min(until, last + 1 + Math.round(0.01 * rate)); // and 10 ms of quiet
    out.push({ at: start + a / rate, end: start + b / rate, name: s.name });
  }
  return out;
}

// The warp a bounce's recording keeps (it was played `seconds` from `start` under `tempo`): the
// tempo, and under a tempo map where its beats fall, so it plays warped by beats and follows the
// tempo as Live's bounced clips do (core/lite.js frozenWarp, for a recording that starts at
// `start` instead of the song's start).
export function spanWarp(tempo, start, seconds) {
  const tm = L.tempoMap(tempo);
  if (tm.segs.length === 1) return { bpm: tm.segs[0].bpm };
  const end = start + Math.max(0, seconds);
  const whole = L.frozenWarp(tempo, end);
  const times = new Set([start, end, ...(whole.markers || []).map((m) => m.s).filter((s) => s > start && s < end)]);
  const b0 = L.beatAt(tm, start);
  const markers = [...times].sort((a, b) => a - b).map((s) => ({ s: s - start, b: L.beatAt(tm, s) - b0 }));
  return { bpm: L.bpmAt(tm, end), markers };
}

// Renders track `lane` from `start` to `end` (renderSpan); with `tail` (a bounce of clips, `end`
// past their last by TAIL), again with a longer tail while it still sounds at the end, so a
// long reverb or a delay's echoes are kept whole (a render through the interface in real time
// plays once).
async function renderTail(song, lane, start, end, world, tail, progress) {
  const realtime = freezeMode(song, lane) === 'realtime';
  const once = !tail || realtime;
  // In real time a panel shows how far it is, with Cancel (as a freeze's).
  if (realtime && typeof document !== 'undefined') {
    const t = song.tracks()[lane];
    const panel = realtimePanel({ title: `Bouncing ${t?.name || `Track ${lane + 1}`}`, onCancel: () => song.engine.cancelRender?.() });
    try {
      return await renderSpan(song, lane, start, end, world, (p) => { panel.progress(p); progress(p); });
    } finally {
      panel.close();
    }
  }
  for (let t = TAIL; ; t *= 2) {
    const r = await renderSpan(song, lane, start, tail ? end - TAIL + t : end, world, progress);
    if (once || t >= MAX_TAIL || ringsOut(r)) return r;
  }
}

// Renders summed, frame for frame (several tracks bounced onto one): { left, right }.
export function mixRenders(list) {
  const n = Math.max(0, ...list.map((r) => r.left.length));
  const left = new Float32Array(n), right = new Float32Array(n);
  for (const r of list) {
    for (let i = 0; i < r.left.length; i++) { left[i] += r.left[i]; right[i] += r.right[i]; }
  }
  return { left, right };
}

// A render placed `at` frames into a take of `frames` frames, silence around it (a pasted
// bounce on a take lane: every take of a take lane starts at its start and is as long).
export function placeInTake(r, at, frames) {
  const left = new Float32Array(frames), right = new Float32Array(frames);
  const from = Math.max(0, -at), to = Math.min(r.left.length, frames - at);
  for (let i = from; i < to; i++) { left[at + i] = r.left[i]; right[at + i] = r.right[i]; }
  return { left, right };
}

// What a bounced track keeps of its devices: its audio effects and plug-in effects, switched
// off (kept, as the referee asks; their sound is in the bounce), but not its instrument or MIDI
// effects (an audio track has none). { devices, plugins } for setTrack.
export function bypassedChain(t) {
  const devices = (t?.devices || [])
    .filter((d) => !L.isInstrumentKind(d.kind) && !L.isMidiKind(d.kind) && !L.isMidiFx(d.kind) && d.kind !== 'midiRack' && !(d.kind === 'plugin' && d.slot < 0))
    .map((d) => ({ ...d, on: false }));
  const plugins = (t?.plugins || []).filter((p) => p.slot >= 0 && devices.some((d) => d.kind === 'plugin' && d.slot === p.slot));
  return { devices, plugins };
}

// The mixer a new bounce track copies from its source (Live: "volume, panning and sends are
// not committed, but are replicated on the new track"; 12.4: the input routing too), with the
// automation of those, so it sounds where the source did.
export function mixerOf(t) {
  const automation = Object.fromEntries(Object.entries(t.automation || {}).filter(([k]) => k === 'gain' || k === 'pan' || /^send[A-Z]/.test(k)));
  return {
    name: bounceName(t.name), color: t.color, gain: t.gain, pan: t.pan, sends: [...(t.sends || [])], sendsPre: t.sendsPre,
    ...(t.input != null ? { input: t.input } : {}), ...(t.extOut ? { extOut: t.extOut } : {}), automation,
  };
}

// Why track `lane` can't be bounced (`how`: 'place' or 'new'), or null. A return or the master
// has no bounce (Live 12.4 took Bounce to New Track off their menus).
export function bounceRefusal(tracks, lane, how = 'new') {
  const t = tracks[lane];
  if (!t) return 'There is no track to bounce';
  const above = L.frozenGroupAbove(tracks, lane);
  if (above != null) return `${t.name} is inside ${tracks[above].name}, which is frozen: unfreeze it first`;
  if (how === 'new' && t.frozen) return `${t.name} is frozen: unfreeze it first, or bounce it in place`;
  return null;
}

// The sources of a Bounce to New Track: with a time selection (`range` { start, end, lanes }),
// each of its tracks over it; else the selected clips (`clips`: { id, lane, at, len, name }),
// grouped by track. A group is bounced whole (Bounce Group to New Track) from a time selection
// on it (Live: its main lane's); its tracks in the same selection go with it, not apart.
// [{ lane, start, end, ids|null, spans }], by lane.
export function newTrackSources(tracks, { range = null, clips = [] } = {}) {
  if (range && range.end > range.start) {
    const picked = [...new Set(range.lanes)].filter((l) => tracks[l]).sort((a, b) => a - b);
    // A group's tracks are bounced with it when the selection takes in the group too.
    return picked.filter((l) => !picked.some((g) => g !== l && L.groupMembers(tracks, g).includes(l)))
      .map((lane) => ({ lane, start: range.start, end: range.end, ids: null, spans: [{ at: range.start, len: range.end - range.start, name: tracks[lane].name }] }));
  }
  const by = new Map();
  for (const c of clips) {
    if (!tracks[c.lane]) continue;
    if (!by.has(c.lane)) by.set(c.lane, []);
    by.get(c.lane).push(c);
  }
  return [...by].sort((a, b) => a[0] - b[0]).map(([lane, cs]) => ({
    lane, start: Math.min(...cs.map((c) => c.at)), end: Math.max(...cs.map((c) => c.at + c.len)) + TAIL,
    ids: new Set(cs.map((c) => c.id)), spans: cs.map((c) => ({ at: c.at, len: c.len, name: c.name })),
  }));
}

// Where Paste Bounced Audio goes on track `t` (`hasClips`: it has clips in the Arrangement):
// 'audio', 'convert' (an empty MIDI track, made an audio track: Live's), or a refusal.
export function pasteTargetOf(t, { hasClips = false, inFrozen = false } = {}) {
  if (!t) return { why: 'There is no track to paste onto' };
  if (t.frozen || inFrozen) return { why: `${t.name} is frozen: unfreeze it first` };
  if (t.group) return { why: 'A group track holds no clips: paste the bounce onto an audio track' };
  if (t.instrument) return hasClips ? { why: 'Paste Bounced Audio goes onto an audio track, an empty MIDI track or a take lane' } : { to: 'convert' };
  return { to: 'audio' };
}

// The world a bounce of clips `ids` on `lanes` renders: a copy of `world` where those tracks
// play only those clips (Live bounces the clips selected, not what lies around them).
export function onlyClips(world, roomId, lanes, ids) {
  const w = JSON.parse(JSON.stringify(world));
  for (const i of M.itemsIn(w, roomId)) {
    if (i.kind === 'memo' && i.at != null && lanes.has(Math.max(0, Math.round(Number(i.lane) || 0))) && !ids.has(i.id)) i.at = null;
  }
  const room = M.roomOf(w, roomId);
  if (Array.isArray(room.midi)) room.midi = room.midi.filter((c) => !lanes.has(c?.lane) || ids.has(c.id));
  return w;
}

// Makes clips on `lane` of recording `kept` (rendered from `start`, warped as `warp`) for
// `segments` (layoutSegments, shifted by `shift` seconds): one item each, sharing the audio.
// Returns the items.
export function placeSegments(world, roomId, { lane, kept, start, segments, warp, shift = 0 }) {
  return segments.map((s) => {
    const item = M.makeItem(world, roomId, {
      kind: 'memo', media: kept.media, mime: kept.mime || 'audio/wav', seconds: kept.seconds, takeName: 'Take 1', text: bounceName(s.name), at: s.at + shift, lane,
    });
    M.updateItem(world, item.id, { trim: { start: Math.max(0, s.at - start), end: Math.min(kept.seconds, s.end - start) } });
    if (warp) L.setWarp(world, item.id, { on: true, mode: L.FROZEN_WARP_MODE, bpm: warp.bpm, markers: warp.markers });
    return M.itemOf(world, item.id);
  });
}

// ---- The commands ----

const clipsOn = (song, lanes) => song.clips().filter((c) => lanes.has(c.lane));

// Flatten inside a change (fn of song.change): ripple-song's flattenTrack (M30) through
// song.rust, so the copy has its clip at once; lite.js's without Rust (Node tests).
function flattenIn(song, w, r, lane, seconds) {
  if (song.store) return song.rust({ cmd: 'flattenTrack', lane, ...(seconds != null ? { seconds } : {}) });
  return L.flattenTrack(w, r, lane, seconds != null ? { seconds } : {});
}

// Bounce Track in Place (a group: Bounce Group in Place). Resolves with the clips made (or true
// for a track with Session clips only), or null when there was nothing to bounce.
export async function bounceInPlace(song, lane, progress = () => {}) {
  const tracks = song.tracks();
  const t = tracks[lane];
  const why = bounceRefusal(tracks, lane, 'place');
  if (why) throw new Error(why);
  const label = t.group ? 'Bounce group in place' : 'Bounce track in place';
  const lanes = new Set([lane, ...L.groupMembers(tracks, lane)]);
  const spans = clipsOn(song, lanes).map((c) => ({ at: c.at, len: c.len, name: c.name }));
  // A frozen track is flattened as it is (its recording is the bounce).
  if (t.frozen) {
    const f = t.frozen;
    return song.change(label, (w, r) => {
      const chain = bypassedChain(t);
      const made = flattenIn(song, w, r, lane, f.media ? f.len : null);
      if (!made) return null;
      L.setTrack(w, r, lane, chain);
      if (made === true) return true;
      M.updateItem(w, made.id, { text: bounceName(t.name) });
      return [M.itemOf(w, made.id)];
    });
  }
  // A group whose tracks have Session clips: its bus has no one recording for them.
  const block = L.groupFreezeBlock(song.world, song.roomId, lane);
  if (block) throw new Error(block.replace('freeze the group', 'bounce the group'));
  const made = await renderFrozen(song, lane, progress, { title: 'Bouncing', folder: BOUNCE_FOLDER, name: (x) => bounceFile(x.name) });
  if (!made) return null;
  const f = made.frozen;
  const segments = made.render ? layoutSegments(spans, { start: 0, left: made.render.left, right: made.render.right }) : [];
  return song.change(label, (w, r) => {
    const chain = bypassedChain(t);
    if (song.store) song.rust({ cmd: 'setFrozen', lane, frozen: f, members: made.members });
    else L.setFrozen(w, r, lane, f, made.members);
    const flat = flattenIn(song, w, r, lane, f.media ? made.render.seconds : null);
    if (!flat) return null;
    L.setTrack(w, r, lane, chain);
    if (flat === true) return true;
    // The one clip flatten made, cut to the layout: each segment a copy of it, trimmed.
    const src = M.itemOf(w, flat.id);
    const out = segments.map((s, k) => {
      let item = src;
      if (k > 0) {
        item = JSON.parse(JSON.stringify(src));
        item.id = M.newId('i');
        w.items.push(item);
      }
      M.updateItem(w, item.id, { at: s.at, text: bounceName(s.name), trim: { start: s.at - f.at, end: Math.min(made.render.seconds, s.end - f.at) } });
      return M.itemOf(w, item.id);
    });
    if (!segments.length) M.removeItem(w, src.id);
    return out;
  });
}

// Bounce to New Track (and Bounce Group to New Track) for `sources` (newTrackSources). Resolves
// with the new tracks' lanes, or [] when there was nothing to bounce.
export async function bounceToNewTrack(song, sources, progress = () => {}) {
  const tracks = song.tracks();
  if (!sources.length) return [];
  for (const s of sources) {
    const why = bounceRefusal(tracks, s.lane, 'new');
    if (why) throw new Error(why);
  }
  if (tracks.length + sources.length > L.MAX_TRACKS) throw new Error('There is no room for more tracks');
  const tempo = song.tempo();
  const done = [];
  for (let k = 0; k < sources.length; k++) {
    const s = sources[k];
    const t = tracks[s.lane];
    const lanes = new Set([s.lane, ...L.groupMembers(tracks, s.lane)]);
    const world = s.ids ? onlyClips(song.world, song.roomId, lanes, s.ids) : null;
    const r = await renderTail(song, s.lane, s.start, s.end, world, !!s.ids, (p) => progress((k + p) / sources.length));
    if (!r.left.length) continue;
    const segments = s.ids ? layoutSegments(s.spans, { start: s.start, left: r.left, right: r.right }) : [{ at: s.start, end: s.end, name: s.spans[0]?.name || t.name }];
    if (!segments.length) continue;
    const kept = await song.keepAudio(r.left, r.right);
    await saveToFolder(song, kept.media, BOUNCE_FOLDER, bounceFile(t.name));
    done.push({ s, t, kept, segments, warp: spanWarp(tempo, s.start, r.seconds) });
  }
  if (!done.length) return [];
  const label = done.some((d) => d.t.group) ? 'Bounce group to new track' : 'Bounce to new track';
  const made = await song.change(label, (w, r) => {
    const lanes = [];
    // From the last down, so the lanes above stay where they are.
    for (const d of [...done].sort((a, b) => b.s.lane - a.s.lane)) {
      const now = L.tracksOf(w, r);
      const members = L.groupMembers(now, d.s.lane);
      const last = members.length ? Math.max(...members) : d.s.lane;
      const at = song.rust({ cmd: 'insertTracks', lane: last, count: 1 });
      if (at == null) continue;
      L.setTrack(w, r, at, { ...mixerOf(d.t), output: d.t.output ?? null });
      placeSegments(w, r, { lane: at, kept: d.kept, start: d.s.start, segments: d.segments, warp: d.warp });
      song.rust({ cmd: 'setTrack', lane: d.s.lane, changes: { active: false } });
      // Lanes made earlier (further down) moved down by one.
      for (let i = 0; i < lanes.length; i++) if (lanes[i] >= at) lanes[i]++;
      lanes.push(at);
    }
    return lanes.sort((a, b) => a - b);
  });
  return made || [];
}

// Paste Bounced Audio: `copied` { ids, range? } (what Copy took: clip ids, and the time
// selection it was taken with), rendered as it sounds now, pasted at `at` (seconds) on track
// `lane`, or as a new take of take group `takeGroup` (a take lane's range selected). Resolves
// with the clips made (or the take), or null when nothing was there to bounce.
export async function pasteBounced(song, { copied, lane, at, takeGroup = null }, progress = () => {}) {
  const tracks = song.tracks();
  const clips = song.clips();
  const ids = new Set((copied?.ids || []).filter((id) => clips.some((c) => c.id === id)));
  const range = copied?.range && copied.range.end > copied.range.start ? copied.range : null;
  if (!ids.size && !range) throw new Error('Copy clips first: what was copied is gone');
  const picked = clips.filter((c) => ids.has(c.id));
  const srcLanes = range ? [...range.lanes].filter((l) => tracks[l]) : [...new Set(picked.map((c) => c.lane))];
  for (const l of srcLanes) {
    const why = bounceRefusal(tracks, l, 'new');
    if (why) throw new Error(why);
  }
  // A group's tracks are heard through the group when both are copied.
  const lanes = srcLanes.filter((l) => !srcLanes.some((g) => g !== l && L.groupMembers(tracks, g).includes(l)));
  const start = range ? range.start : Math.min(...picked.map((c) => c.at));
  const end = range ? range.end : Math.max(...picked.map((c) => c.at + c.len)) + TAIL;
  const g = takeGroup ? L.takeGroupOf(song.world, song.roomId, takeGroup) : null;
  if (takeGroup && !g) throw new Error('The take lane is gone');
  if (g && Math.abs((g.stretch || 1) - 1) > 1e-6) throw new Error('The take lane plays at another tempo than it was recorded at: paste the bounce onto an audio track');
  const target = g ? { to: 'take' } : pasteTargetOf(tracks[lane], { hasClips: clips.some((c) => c.lane === lane), inFrozen: L.frozenGroupAbove(tracks, lane) != null });
  if (target.why) throw new Error(target.why);
  const renders = [];
  for (let k = 0; k < lanes.length; k++) {
    const l = lanes[k];
    const own = new Set([l, ...L.groupMembers(tracks, l)]);
    const world = range ? null : onlyClips(song.world, song.roomId, own, ids);
    renders.push(await renderTail(song, l, start, end, world, !range, (p) => progress((k + p) / lanes.length)));
  }
  const r = mixRenders(renders);
  if (!r.left.length) return null;
  const spans = range ? [{ at: start, len: end - start, name: tracks[lanes[0]]?.name }] : picked.map((c) => ({ at: c.at, len: c.len, name: c.name }));
  const segments = range ? [{ at: start, end, name: spans[0].name }] : layoutSegments(spans, { start, left: r.left, right: r.right });
  if (!segments.length) return null;
  if (g) {
    // A take of the take lane: as long as its others, the bounce where it was pasted.
    const frames = Math.round(g.length * RATE);
    const off = Math.round((at - g.origin) * RATE) - Math.round((segments[0].at - start) * RATE);
    const placed = placeInTake(r, off, frames);
    const kept = await song.keepAudio(placed.left, placed.right);
    await saveToFolder(song, kept.media, BOUNCE_FOLDER, bounceFile(tracks[lanes[0]]?.name));
    return song.change('Paste bounced audio', (w) => {
      const take = { id: M.newId('t'), media: kept.media, mime: kept.mime, seconds: kept.seconds, name: bounceName(`Take ${g.takes.length + 1}`), created: Date.now() };
      // Every segment of the take lane holds the same takes (core/lite.js writeComp).
      for (const sg of g.segments) {
        const item = M.itemOf(w, sg.id);
        if (item) { item.takes.push({ ...take }); M.updateItem(w, item.id, {}); }
      }
      return take;
    });
  }
  const kept = await song.keepAudio(r.left, r.right);
  await saveToFolder(song, kept.media, BOUNCE_FOLDER, bounceFile(tracks[lanes[0]]?.name));
  const warp = spanWarp(song.tempo(), start, kept.seconds);
  const shift = at - segments[0].at;
  return song.change('Paste bounced audio', (w, roomId) => {
    if (target.to === 'convert') song.rust({ cmd: 'setTrackInstrument', lane, changes: { instrument: null } });
    return placeSegments(w, roomId, { lane, kept, start, segments, warp, shift });
  });
}
