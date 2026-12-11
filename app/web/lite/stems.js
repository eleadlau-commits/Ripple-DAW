// Exporting stems, as Ableton's Export Audio/Video does: the master, every track on its own
// (with its groups and returns), the selected tracks, or one track; each as a file named by a
// pattern. Without the return and master effects, every stem comes from one render that taps
// each track after its fader (the engine's taps), so the stems of the tracks that reach the
// master and of the returns add up to the master before its chain. With them, each stem is
// its own render with that track soloed, through the returns and the master, as Live does.

import { render, normalize } from './render.js';
import { RETURN_LANE, RETURN_KEYS } from '../../../core/lite.js';

// Which tracks a "Rendered Track" choice exports: [{ lane, name, kind: 'track' | 'group' |
// 'return' }]. choice: 'master' (none: the master alone), 'all' (every track with clips or
// session slots, every group with tracks in it, every return something is sent to),
// 'selected' (the selected tracks, `selected` a set of lanes), or 'track:<lane>'.
export function stemList(tracks, returns, used, choice, selected = new Set()) {
  const ofTrack = (t) => ({ lane: t.lane, name: t.name, kind: t.group ? 'group' : 'track' });
  const ofReturn = (r, i) => ({ lane: RETURN_LANE + i, name: `${RETURN_KEYS[i]} ${r.name || 'Return'}`, kind: 'return' });
  if (choice === 'master') return [];
  if (choice?.startsWith('track:')) {
    const lane = Number(choice.slice(6));
    if (lane >= RETURN_LANE) { const i = lane - RETURN_LANE; return returns[i] ? [ofReturn(returns[i], i)] : []; }
    return tracks[lane] ? [ofTrack(tracks[lane])] : [];
  }
  if (choice === 'selected') return tracks.filter((t) => selected.has(t.lane)).map(ofTrack);
  const has = new Set(used);
  const hasTracks = (g) => tracks.some((t) => t.output === g.lane && (has.has(t.lane) || t.group));
  const list = tracks.filter((t) => (t.group ? hasTracks(t) : has.has(t.lane))).map(ofTrack);
  returns.forEach((r, i) => { if (tracks.some((t) => !t.mute && (t.sends?.[i] || 0) > 0)) list.push(ofReturn(r, i)); });
  return list;
}

// A file name from a pattern: {song}, {track}, {n} (the stem's number, from 1), {range}
// ('Song', 'Loop' or 'Selection'), {date} (YYYY-MM-DD); what Windows refuses is taken out.
export function stemName(pattern, { song = 'Untitled', track = 'Master', n = 1, range = 'Song', date = new Date() } = {}, ext = 'wav') {
  const d = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
  const v = { song, track, n: String(n).padStart(2, '0'), range, date: d };
  const name = (pattern || '{song} {track}').replace(/\{(song|track|n|range|date)\}/g, (_, k) => v[k]);
  const safe = name.replace(/[\\/:*?"<>|\x00-\x1f]+/g, ' ').replace(/\s+/g, ' ').trim().replace(/[. ]+$/, '');
  return `${safe || 'Untitled'}.${ext}`;
}

// The job with only `lane` soloed (a track, group or return): its stem with the returns and
// the master chain.
export function soloJob(job, lane) {
  return {
    ...job,
    tracks: job.tracks.map((t) => ({ ...t, solo: t.lane === lane })),
    returns: (job.returns || []).map((r, i) => ({ ...r, solo: RETURN_LANE + i === lane })),
  };
}

// The job with nothing soloed, for stems in one pass (each track as the mix has it).
export const unsoloed = (job) => ({ ...job, tracks: job.tracks.map((t) => ({ ...t, solo: false })), returns: (job.returns || []).map((r) => ({ ...r, solo: false })) });

// Renders stems of `lanes` from a render job (render.js): [{ lane, left, right }]. withFx:
// each soloed through the returns and the master (one render each); else all from one render
// tapped after the faders. With `master` the master's render comes back too (in one pass).
export function renderStems(wasm, job, lanes, { withFx = false, normalise = false, master = false } = {}, progress = () => {}) {
  let stems, mix = null;
  if (withFx) {
    stems = lanes.map((lane, i) => {
      const out = render(wasm, soloJob(job, lane), (p) => progress((i + p) / lanes.length));
      return { lane, left: out.left, right: out.right };
    });
    if (master) mix = render(wasm, job);
  } else {
    const out = render(wasm, { ...unsoloed(job), stems: lanes }, progress);
    stems = out.stems || [];
    if (master) mix = { left: out.left, right: out.right };
  }
  if (normalise) for (const s of stems) normalize(s.left, s.right);
  return master ? { stems, master: mix } : { stems };
}

// The messages for a desktop render of stem `lane` with the returns and the master: the song's
// (song.offlineMessages) with only that lane soloed. Without a lane: nothing soloed.
export function soloMessages(messages, lane = null) {
  const out = messages.filter((m) => m.type !== 'solo');
  if (lane != null) out.push({ type: 'solo', track: lane, on: true });
  return out;
}
