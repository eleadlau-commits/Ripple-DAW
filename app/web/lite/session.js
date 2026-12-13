// Session View: Ableton's clip-launch grid. Columns are the tracks in arrangement order, rows
// are scenes (core/lite.js sessionOf), with a scene launch column on the right. A launched clip
// loops on its track from its next quantisation line (the clip's own, or the global one in the
// transport bar; at once when the transport is stopped, which starts it); the engine does the
// playing (Command::Launch), this page only keeps the frames it asked for, so it can show what
// plays, what waits and how far round each loop is.
//
// As in Ableton, each clip has launch settings (Trigger, Gate, Toggle or Repeat; its
// quantisation; legato; velocity) and follow actions. Those run in the engine, on its own clock
// (session.rs): this page keeps each track's slots in the engine's table (engine.slot: the
// clip, its follow action, legato, its loop in beats), launches from the table
// (engine.launchSlot), holds Repeat (engine.repeat), and sends a scene's tempo with its launch
// (engine.timing at its frame). The engine decides each follow action as its clip takes over
// and lands it on its frame, so chains go on with the window hidden; its status says what each
// track plays and what waits, and this page follows it. Armed tracks record into empty slots
// (quantised, ending on a boundary, then looping), and Shift+F9 writes what the session plays
// into the arrangement.
//
// Session loop recording (M22): with a record length set (Length in the bar: bars), a slot
// recording ends after that many bars, or, with Takes on, goes on round them until it is
// stopped, and each pass is a take of the slot (core/lite.js slot `takes`). The slot plays the
// last full pass; its clip view shows the takes as lanes to comp from (slottakes-ui.js), to
// audition, to consolidate into a slot of their own, or to put in the arrangement as take lanes.
//
// Under a tempo map, a slot's loop is counted in beats from its launch: each time round starts
// on the map's grid, and plays the clip as made at the tempo where it launched.
//
// Keys while the grid has focus: arrows move the selection, Enter launches (the slot, or the
// scene in the scene column; Shift+Enter the selected row's scene; held for Gate and Repeat), 0
// stops the track, Delete clears the slot (an empty one stops the track), Ctrl+D duplicates the
// scene, Ctrl+I inserts one, F2 renames it, Ctrl+C / Ctrl+V copy and paste a slot. Tab goes back
// to the arrangement.

import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';
import { RATE } from './engine.js';
import { timingMessage } from './song.js';
import { exprInBeats } from './mpe.js';
import { slotPasses, playedPass, renderComp } from './takes.js';
import { createSlotTakes } from './slottakes-ui.js';
import { grooveList } from '../../../core/groove.js';

// ---- Pure timing, tested on its own (session.test.mjs) ----

// The first bar line at or after `frame` (frames), for tempo { bpm, beats, startOffset (s) }.
// Under a tempo map (points, ramps, time signatures) the bars are the map's.
export function nextBar(frame, tempo) {
  const map = L.tempoMap(tempo);
  if (map.steady) {
    const bar = (60 / tempo.bpm) * L.barQuarters(tempo) * RATE;
    const off = tempo.startOffset * RATE;
    const k = Math.ceil((frame - off) / bar - 1e-9);
    return Math.max(0, Math.round(off + k * bar));
  }
  const bar = L.barAt(map, L.beatAt(map, frame / RATE));
  const at = (b) => Math.max(0, Math.round(L.timeAt(map, b) * RATE));
  return frame <= at(bar.b0) ? at(bar.b0) : at(bar.b0 + bar.beats);
}

// A launch quantisation's grid in frames (null for none), for tempo { bpm, beats, startOffset };
// under a tempo map, at the tempo at `frame`.
export function gridFrames(quant, tempo, frame = 0) {
  const b = L.quantBeats(quant, L.barQuarters(tempo));
  if (b == null) return null;
  const map = L.tempoMap(tempo);
  return b * (60 / (map.steady ? tempo.bpm : L.bpmAt(map, frame / RATE))) * RATE;
}

// Where a slot recording that began on `start` ends when asked to at `now` under quantisation
// `quant`: the first line after `now` a whole number of lines (at least one) from its start,
// counted in the tempo map's beats; now for none.
export function recordEndAt(start, now, quant, tempo) {
  const q = L.quantBeats(quant, L.barQuarters(tempo));
  if (q == null) return Math.max(start + 1, Math.round(now));
  const map = L.tempoMap(tempo);
  const b0 = L.beatAt(map, start / RATE), b = L.beatAt(map, now / RATE);
  const k = Math.max(1, Math.ceil((b - b0) / q - 1e-9));
  return Math.round(L.timeAt(map, b0 + k * q) * RATE);
}

// A record length of `bars` bars from frame `start`, in frames (under a tempo map, its beats
// from there), or null for Free.
export function recordLength(start, bars, tempo) {
  if (!(bars > 0)) return null;
  const map = L.tempoMap(tempo);
  const b0 = L.beatAt(map, start / RATE);
  return Math.round(L.timeAt(map, b0 + bars * L.barQuarters(tempo)) * RATE) - start;
}

// How many rows (scenes) the engine's slot tables hold (session.rs SCENES).
export const SLOT_ROWS = 256;

// The engine's numbers for the follow actions (clock.rs FollowAction::from_index).
export const FOLLOW_CODES = ['none', 'stop', 'again', 'previous', 'next', 'first', 'last', 'any', 'other', 'jump'];

// A slot's settings as the engine's table takes them (engine.slot): its follow action (jumps as
// rows of `sceneIds`, the scenes top to bottom), legato and loop in beats.
export function slotInfo(slot, sceneIds) {
  const f = slot.follow || {};
  const row = (id) => { const i = id == null ? -1 : sceneIds.indexOf(id); return i < 0 ? null : i; };
  return {
    on: !!f.on, linked: !!f.linked, times: f.times || 1, time: f.time || 0,
    a: Math.max(0, FOLLOW_CODES.indexOf(f.a)), b: Math.max(0, FOLLOW_CODES.indexOf(f.b)),
    chanceA: f.chanceA ?? 0, chanceB: f.chanceB ?? 0, jumpA: row(f.jumpA), jumpB: row(f.jumpB),
    legato: !!slot.launch?.legato, beats: slot.loop || 0,
  };
}

// Repeat's lines for a quantisation, as the engine takes them (engine.repeat): [kind (0 none:
// a sixteenth, 1 bars, 2 beats), value].
export function repeatQuant(quant, beats = 4) {
  const b = L.quantBeats(quant, beats);
  if (b == null) return [0, 0];
  return quant.includes('/') ? [2, b] : [1, Number(quant)];
}

// A track's state (as emptyState keeps it) from the engine's view of it (mixwasm.js
// sessionView), its rows named by `sceneIds`. `was`: the state it had, whose clip and scene a
// clip launched with its own copy (no row) keeps. Returns the new state.
export function stateFromView(view, sceneIds, was = null) {
  const id = (row, keep) => (row == null ? keep ?? null : sceneIds[row] ?? keep ?? null);
  const p = view?.playing, n = view?.next;
  const same = was?.playing && p && was.playing.start === p.start;
  return {
    active: !!view?.active,
    playing: p ? {
      ...(same ? was.playing : {}),
      scene: id(p.scene, same ? was.playing.scene : null),
      at: p.base, start: p.start, len: p.loopLen, loopStart: p.loopStart,
    } : null,
    queued: n ? {
      ...(was?.queued && was.queued.at === n.at ? was.queued : {}),
      scene: n.stop ? null : id(n.scene, was?.queued?.scene),
      at: n.at, auto: n.auto, follow: n.follow,
    } : null,
  };
}

// The first line of a grid of `grid` frames at or after `frame`, counted from the song's start
// offset.
export function nextGrid(frame, grid, tempo) {
  const off = tempo.startOffset * RATE;
  const k = Math.ceil((frame - off) / grid - 1e-9);
  return Math.max(0, Math.round(off + k * grid));
}

// The first line of quantisation `quant` at or after `frame` (frames); null for none. Under a
// tempo map the lines are the map's: whole bars count bars (time signatures included), shorter
// values count beats from the song's start.
export function nextLine(frame, quant, tempo) {
  const grid = gridFrames(quant, tempo);
  if (grid == null) return null;
  const map = L.tempoMap(tempo);
  if (map.steady) return nextGrid(frame, grid, tempo);
  const at = (b) => Math.max(0, Math.round(L.timeAt(map, b) * RATE));
  const b = L.beatAt(map, frame / RATE) - 1e-9;
  if (!quant.includes('/')) {
    const n = Number(quant);
    let { bar } = L.barAt(map, b);
    if (at(L.barBeatOf(map, bar)) < frame) bar += 1;
    bar = Math.ceil(bar / n) * n;
    return at(L.barBeatOf(map, bar));
  }
  const q = L.quantBeats(quant, L.barQuarters(tempo));
  return at(Math.ceil(b / q) * q);
}

// Where a launch (or a stop) asked for at playhead `pos` happens: the next line of its
// quantisation (`quant`, a bar unless given; 'none': now) while the transport rolls, now when
// it is stopped. A line past the loop's end is never reached (the playhead wraps first), so it
// happens on the loop's last frame: as the loop comes round.
export function launchAt(pos, { playing, tempo, loop, quant = '1' }) {
  const at = playing ? nextLine(pos, quant, tempo) : null;
  if (at == null) return Math.max(0, Math.round(pos));
  if (loop && loop.end > loop.start && pos < loop.end && at >= loop.end) return Math.max(0, loop.end - 1);
  return at;
}

// A slot's quantisation: its own, or the global one.
export const quantOf = (slot, global) => (slot?.launch?.quant && slot.launch.quant !== 'global' ? slot.launch.quant : global);

// How long after a clip starts (on frame `start`) its follow action happens, in frames: its
// loop `len` times `times` (linked), or its own time in beats; under a tempo map, the map's
// beats from where it started.
export function followFrames(follow, len, tempo, start = 0) {
  if (follow.linked) return len * follow.times;
  const map = L.tempoMap(tempo);
  if (map.steady) return follow.time * (60 / tempo.bpm) * RATE;
  const b = L.beatAt(map, start / RATE);
  return L.timeAt(map, b + follow.time) * RATE - start;
}

// Which follow action happens (with r in 0..1, the dice): A or B by their chances; null for
// none. Returns { action, jump }.
export function pickFollow(follow, r = Math.random()) {
  const total = follow.chanceA + follow.chanceB;
  if (!follow.on || total <= 0) return null;
  const a = r * total < follow.chanceA;
  const action = a ? follow.a : follow.b;
  return action === 'none' ? null : { action, jump: a ? follow.jumpA : follow.jumpB };
}

// The scene a follow action launches on a track: `order` the scene ids top to bottom, `filled`
// those with a clip on the track, `current` the one playing. null stops the track; undefined
// does nothing. Next and Previous go round the ends; empty slots are skipped; Other with no
// other clip plays this one again; a jump to an empty slot stops.
export function followTarget(action, jump, order, filled, current, r = Math.random()) {
  const list = order.filter((id) => filled.has(id));
  const i = list.indexOf(current);
  const n = list.length;
  switch (action) {
    case 'stop': return null;
    case 'again': return current;
    case 'next': return n ? list[(i + 1) % n] : null;
    case 'previous': return n ? list[i < 0 ? n - 1 : (i - 1 + n) % n] : null;
    case 'first': return list[0] ?? null;
    case 'last': return list[n - 1] ?? null;
    case 'any': return n ? list[Math.min(n - 1, Math.floor(r * n))] : null;
    case 'other': {
      const others = list.filter((id) => id !== current);
      return others.length ? others[Math.min(others.length - 1, Math.floor(r * others.length))] : current;
    }
    case 'jump': return jump == null ? undefined : filled.has(jump) ? jump : null;
    default: return undefined;
  }
}

// Where a slot recording that began on `start` ends when asked to at `now`: the first line
// after `now` that is a whole number of `grid` frames (at least one) from its start; now with
// no grid.
export function recordEnd(start, now, grid) {
  if (!(grid > 0)) return Math.max(start + 1, Math.round(now));
  const k = Math.max(1, Math.ceil((now - start) / grid - 1e-9));
  return Math.round(start + k * grid);
}

// Frames `from` to `to` of track `track` out of recorded takes ([{ track, start, left, right }],
// as engine.takes gives them; a long recording may come in several), silence where none
// covers them.
export function cutTakes(takes, track, from, to) {
  const n = Math.max(0, Math.round(to - from));
  const left = new Float32Array(n), right = new Float32Array(n);
  for (const t of takes) {
    if (t.track !== track) continue;
    const lo = Math.max(from, t.start), hi = Math.min(to, t.start + t.left.length);
    if (hi <= lo) continue;
    left.set(t.left.subarray(lo - t.start, hi - t.start), lo - from);
    right.set(t.right.subarray(lo - t.start, hi - t.start), lo - from);
  }
  return { left, right };
}

// How far round its loop a playing clip is at `pos` (0..1), or null before it: from the time
// round the engine said it was in (loopStart, len), else counted from `at`.
export function phaseOfPlaying(p, pos) {
  if (p.loopStart != null && p.len > 0 && pos >= p.loopStart) {
    const into = pos - p.loopStart;
    return into < p.len ? into / p.len : (into % p.len) / p.len;
  }
  return phaseOf(p.at, p.len, pos);
}

// How far round its loop a clip launched on frame `at` is at `pos` (0..1), or null before it.
export function phaseOf(at, len, pos) {
  if (pos < at || !(len > 0)) return null;
  return ((pos - at) % len) / len;
}

// The first loop boundary after `pos` of a clip launched on `at` (a change to it takes over
// there, so the loop never jumps).
export function nextLoop(at, len, pos) {
  if (pos <= at || !(len > 0)) return at;
  return at + Math.ceil((pos - at) / len) * len;
}

// The tracks' session states: lane → { playing: { scene, at (its loop counts from here), start
// (the frame it started on), len, sig } | null, queued: { scene (null: a stop), at, len, sig,
// base? (legato: its loop counts from there), auto? (a follow action or a repeat: not shown as
// waiting), follow? } | null, active (left the arrangement) }.
export function emptyState() { return new Map(); }
const laneOf = (st, lane) => { if (!st.has(lane)) st.set(lane, { playing: null, queued: null, active: false }); return st.get(lane); };

// Asks for a clip (or a stop: scene null) on frame `at`; one request waits per track, as in
// the engine. `clip` is the engine's clip, kept to send again after a seek; `extra` adds base,
// auto and follow.
export function request(st, lane, scene, at, len = 0, sig = '', clip = null, extra = {}) {
  const s = laneOf(st, lane);
  s.queued = { scene, at, len, sig, clip, ...extra };
  return s;
}

// Where a loop of `len` frames launched on `at` is counted from with the playhead at `pos`:
// `at`, or moved back by whole loops to at or before `pos` (after a jump back before it), as
// the engine counts it (session.rs, loop_base).
export function loopStart(at, len, pos) {
  if (pos >= at || !(len > 0)) return at;
  return at - Math.ceil((at - pos) / len) * len;
}

// Per-track request numbers: launching takes a number for each track before it waits for its
// clips to be ready; only the latest number of a track may still send, so a slow clip clicked
// first never wins over a quicker one clicked after it.
export function tickets() {
  const last = new Map();
  return {
    take(lane) { const n = (last.get(lane) || 0) + 1; last.set(lane, n); return n; },
    peek: (lane) => last.get(lane) || 0, // the latest number, to see whether another comes
    current: (lane, n) => (last.get(lane) || 0) === n,
    cancelAll() { for (const l of last.keys()) last.set(l, last.get(l) + 1); },
  };
}

// The playhead reached `pos`: requests due take over (each told to `done(lane, was, now)`).
// Returns whether anything changed.
export function tick(st, pos, done = null) {
  let changed = false;
  for (const [lane, s] of st) {
    if (s.queued && pos >= s.queued.at) {
      const q = s.queued;
      const was = s.playing;
      s.queued = null;
      s.active = true;
      s.playing = q.scene == null ? null : { ...q, start: q.at, at: q.base ?? q.at };
      changed = true;
      done?.(lane, was, s.playing, q.at);
    }
  }
  return changed;
}

// The playhead jumped by `d` frames to `pos` (the loop coming round, or a jump seen only
// from the playhead), as the engine follows it (session.rs): loops stay on the song's bars,
// counted from the frame they were launched on; a waiting request keeps its distance from the
// playhead.
export function jump(st, d, pos) {
  for (const s of st.values()) {
    if (s.playing && pos != null) {
      const at = loopStart(s.playing.at, s.playing.len, pos);
      if (at !== s.playing.at) s.playing = { ...s.playing, at };
    }
    if (s.queued) s.queued = { ...s.queued, at: Math.max(0, s.queued.at + d) };
  }
}

// A seek to `pos` from `prev` with the transport in `opts` (as launchAt takes it): loops follow
// as on any jump, and each waiting request is quantised again, to its next line from `pos`
// (opts.quantOf(lane, request) gives its quantisation; a bar if not given). A follow action
// keeps the time it had left, as Ableton counts it in time played. Returns the requests to
// send the engine again: [{ lane, clip (null: a stop), at }].
export function seekTo(st, pos, opts, prev = pos) {
  jump(st, 0, pos);
  const out = [];
  for (const [lane, s] of st) {
    if (!s.queued) continue;
    const q = s.queued;
    const at = q.follow ? Math.round(pos + Math.max(0, q.at - prev)) : launchAt(pos, { ...opts, quant: opts.quantOf?.(lane, q) ?? '1' });
    s.queued = { ...q, at };
    out.push({ lane, clip: q.scene == null ? null : q.clip, at, ...(q.auto ? { auto: true } : {}), ...(q.row != null ? { row: q.row } : {}), ...(q.base != null ? { base: q.base } : {}) });
  }
  return out;
}

// The transport stopped: playing clips stop (the tracks stay out of the arrangement). Returns
// the lanes the engine must stop.
export function stopAll(st) {
  const out = [];
  for (const [lane, s] of st) {
    if (s.playing || (s.queued && s.active)) { out.push(lane); s.playing = null; s.queued = null; s.active = true; }
  }
  return out;
}

export const anyActive = (st) => [...st.values()].some((s) => s.active || s.playing || s.queued);

// Recording the session into the arrangement: what each track played, from which frame to
// which. play(lane, { scene, slot, base } | null, at) starts (or stops) a track's clip on `at`;
// done holds the finished pieces: { lane, scene, slot, at, base, end }.
export function arranger() {
  const open = new Map();
  const done = [];
  const close = (lane, end) => {
    const o = open.get(lane);
    if (!o) return;
    open.delete(lane);
    if (end > o.at) done.push({ lane, ...o, end });
  };
  return {
    open,
    done,
    play(lane, seg, at) { close(lane, at); if (seg) open.set(lane, { ...seg, at }); },
    stop: close,
    closeAll(end) { for (const l of [...open.keys()]) close(l, end); },
  };
}

// Labels for people.
export const QUANT_NAMES = { none: 'None', 8: '8 Bars', 4: '4 Bars', 2: '2 Bars', 1: '1 Bar', '1/2': '1/2', '1/2T': '1/2T', '1/4': '1/4', '1/4T': '1/4T', '1/8': '1/8', '1/8T': '1/8T', '1/16': '1/16', '1/16T': '1/16T', '1/32': '1/32' };
export const FOLLOW_NAMES = { none: 'No Action', stop: 'Stop', again: 'Play Again', previous: 'Previous', next: 'Next', first: 'First', last: 'Last', any: 'Any', other: 'Other', jump: 'Jump' };
const MODE_NAMES = { trigger: 'Trigger', gate: 'Gate', toggle: 'Toggle', repeat: 'Repeat' };

// ---- The grid ----

export function createSession({ root, song, engine, change, ui, toast, play, openRoll, openEnv = () => {}, quantEl = null, midiRec = null, mixer = null }) {
  // A ripple-song command (session.rs, docs/song.md) as one undo step.
  const command = (label, cmd) => song.command(label, cmd);
  const st = emptyState();
  const sel = { lane: 0, scene: 0, col: 'track' }; // col: 'track' or 'scene'
  let open = false;
  let focused = false;
  let room = null; // the room the state belongs to
  let clipboard = null;
  let last = null; // { pos, time } of the last frame, to see jumps
  const asked = tickets(); // per-track request numbers: the latest click wins
  const cells = new Map(); // `${lane}:${sceneId}` → { el, bar }
  const byLane = new Map(); // lane → its column's cells, so a frame touches each cell once
  let heads = new Map(); // lane → header element
  let stops = new Map(); // lane → stop button
  let sceneButtons = new Map(); // scene id → launch button
  const held = new Map(); // Gate and Repeat: what a held key or button launched, by who holds it
  const releaseAfter = new Set(); // lanes whose Gate was let go before their clip started
  const recs = new Map(); // lane → a slot recording: { scene, at, end (null until asked to stop), kind }
  let recTakes = []; // audio recorded for slots so far (engine.takes), until no slot records
  let engineRec = false; // the engine's record switch is on for slot recordings
  let arr = null; // recording the session into the arrangement: { segs: arranger() }
  let sceneTempo = null; // a launched scene's tempo, waiting for its frame in the engine: { changes, next, mark }
  const table = new Map(); // lane → the engine's slot table as sent: per row { id (scene), key }
  const sent = new Map(); // lane → launches sent to the engine (its status counts those it took)
  const views = new Map(); // lane → the engine's last view of the track (mixwasm.js sessionView)
  let slotGen = 0; // the latest table sync (an older one still waiting on a clip gives way)
  let seeded = false;
  let lastRefresh = 0; // when slots were last made again for the tempo where the playhead is
  let propsKey = ''; // what the properties panel shows, so it is only built again on change

  root.innerHTML = `
    <div class="ses-top">
      <span class="ses-title">Session</span>
      <button class="ses-stop-all" title="Stop all clips (at the next bar)">■ Stop all clips</button>
      <button class="ses-back" title="Back to Arrangement: every track plays the arrangement again">Back to Arrangement</button>
      <button class="ses-rec" title="Session Record: each armed track records into the selected scene's slot (or the next empty one below); again to stop, on a boundary">● Session Record</button>
      <select class="ses-len" title="Record length: Free ends a slot recording when you press it again; a number of bars ends it there (Ableton's Fixed Length), or with Takes on records round them, each pass a take"><option value="0">Free</option>${[1, 2, 4, 8, 16].map((b) => `<option value="${b}">${b} bar${b > 1 ? 's' : ''}</option>`).join('')}</select>
      <label class="ses-takes-l" title="Takes: with a record length, a slot recording goes round it until stopped, and each pass is a take you can comp from in the clip view"><input type="checkbox" class="ses-takes"> Takes</label>
      <button class="ses-arr-rec" title="Record the Session into the Arrangement (Shift+F9): what plays is written as clips at their places">● Arrangement</button>
      <span class="ses-hint">Drag a clip from the arrangement onto a slot · Enter launches · 0 stops · Tab: arrangement</span>
      <span class="spacer"></span>
      <button class="ghost small ses-mixer-btn" title="Show or hide the mixer under the clips (sends, pan, volume, activator, solo, arm)">Mixer</button>
      <button class="ghost small ses-add" title="Insert a scene below the selected one (Ctrl+I)">+ Scene</button>
    </div>
    <div class="ses-scroll"><div class="ses-grid"></div></div>
    <div class="ses-props"></div>`;
  const grid = root.querySelector('.ses-grid');
  const props = root.querySelector('.ses-props');
  const backBtn = root.querySelector('.ses-back');
  const recBtn = root.querySelector('.ses-rec');
  const arrBtn = root.querySelector('.ses-arr-rec');
  recBtn.onclick = () => sessionRecord();
  const mixBtn = root.querySelector('.ses-mixer-btn');
  mixBtn.hidden = !mixer;
  mixBtn.onclick = () => { mixer?.setShown(!mixer.shown); render(); };
  arrBtn.onclick = () => toggleArrangementRecord();
  // The record length and Takes switch: this computer's own, as Live's Fixed Length.
  const lenEl = root.querySelector('.ses-len');
  const takesEl = root.querySelector('.ses-takes');
  const pref = (k, d) => { try { return localStorage.getItem(`ripple-lite:${k}`) ?? d; } catch { return d; } };
  const keepPref = (k, v) => { try { localStorage.setItem(`ripple-lite:${k}`, v); } catch { /* private mode */ } };
  lenEl.value = String([0, 1, 2, 4, 8, 16].includes(Number(pref('session-rec-bars', '0'))) ? Number(pref('session-rec-bars', '0')) : 0);
  takesEl.checked = pref('session-rec-takes', '1') === '1';
  lenEl.onchange = () => { keepPref('session-rec-bars', lenEl.value); paint(); };
  takesEl.onchange = () => { keepPref('session-rec-takes', takesEl.checked ? '1' : '0'); paint(); };
  for (const el of [lenEl, takesEl]) el.addEventListener('keydown', (e) => e.stopPropagation());
  const recBars = () => Number(lenEl.value) || 0;
  // The properties panel's own keys stay in it.
  props.addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Escape' || (e.key === 'Enter' && e.target.tagName === 'INPUT')) e.target.blur(); });
  if (quantEl) {
    quantEl.innerHTML = L.LAUNCH_QUANTS.map((q) => `<option value="${q}">${QUANT_NAMES[q]}</option>`).join('');
    quantEl.onchange = () => command('Global quantisation', { cmd: 'setSessionQuant', quant: quantEl.value });
    quantEl.addEventListener('keydown', (e) => e.stopPropagation());
  }
  // A Gate or Repeat button let go anywhere.
  window.addEventListener('pointerup', (e) => release(`p${e.pointerId}`));
  window.addEventListener('pointercancel', (e) => release(`p${e.pointerId}`));
  root.querySelector('.ses-stop-all').onclick = () => stopAllClips();
  backBtn.onclick = () => backToArrangement();
  root.querySelector('.ses-add').onclick = () => insertScene();
  root.addEventListener('pointerdown', () => { focused = true; }, true);

  const session = () => L.sessionOf(song.room);
  const tempo = () => song.tempo();
  const pos = () => engine.position();
  // The return tracks are columns too, after the tracks (lane RETURN_LANE + r): their slots
  // hold envelope clips, which move the return's devices and mixer while they play.
  const returnCols = () => (song.room ? L.returnsOf(song.room) : []);
  const ownerOf = (lane) => (L.isReturnLane(lane) ? returnCols()[lane - L.RETURN_LANE] : ui.tracks[lane]);
  const columns = () => [...ui.tracks.filter((t) => !L.hiddenLanes(ui.tracks).has(t.lane)), ...returnCols()];
  const sceneId = (i) => session().scenes[i]?.id;
  const children = (lane) => ui.tracks.filter((t) => !t.group && L.groupsOf(ui.tracks, t.lane).includes(lane)).map((t) => t.lane);

  // ---- Launching ----

  // The engine's clip for a slot, and its signature (what it plays), or null. `vel` (0..1, the
  // launch's velocity) scales its level by the slot's velocity amount; opts.lane its track (its
  // envelopes move that track's devices).
  async function clipFor(slot, vel = 1, opts = {}) {
    let c = await song.sessionClip(slot, opts);
    if (!c) return null;
    const k = 1 - (slot.launch?.velocity || 0) * (1 - vel);
    if (k !== 1) c = c.midi ? { ...c, midi: { ...c.midi, notes: c.midi.notes.map(([t, d, p, v]) => [t, d, p, v * k]) } } : { ...c, audio: { ...c.audio, gain: c.audio.gain * k } };
    return { clip: c, sig: JSON.stringify(c), len: c.len };
  }
  const globalQuant = () => session().quant;
  const loopOpts = () => ({ playing: ui.playing, tempo: tempo(), loop: loopFrames() });

  // Launches (or stops) a set of lanes together: [{ lane, scene (id or null to stop), quant?
  // (else the slot's, or the global one), at? (a frame chosen already: a follow action or a
  // repeat), auto?, follow?, vel? }].
  async function launch(list) {
    const ses = session();
    if (audition && list.some((it) => it.lane === audition.lane)) audition = null;
    const made = (await Promise.all(list.map(async (it) => {
      const { lane, scene } = it;
      const n = asked.take(lane);
      const slot = scene != null ? ses.slots[lane]?.[scene] : null;
      if (!slot) return { ...it, scene: null, n };
      if (!L.fitsTrack(ownerOf(lane), slot)) return { ...it, scene: null, skip: true, n };
      const c = await clipFor(slot, it.vel ?? 1, { ...(it.made || {}), lane });
      return c ? { ...it, n, slot, ...c } : { ...it, scene: null, skip: true, n };
    }))).filter((m) => asked.current(m.lane, m.n)); // a later request for the track won
    if (!made.length) return;
    const playing = ui.playing;
    const p = pos();
    const opts = loopOpts();
    let first = null;
    for (const m of made) {
      if (m.skip) continue;
      const s = st.get(m.lane);
      const at = m.at ?? launchAt(p, { ...opts, quant: m.quant ?? quantOf(m.slot, ses.quant) });
      first ??= at;
      const extra = { auto: !!m.auto, follow: !!m.follow, ...(m.fsig ? { fsig: m.fsig } : {}) };
      if (m.scene == null) {
        // A stop: only for a track that is in the session or would be playing the arrangement.
        if (!playing && !s?.playing) { laneOf(st, m.lane).active = true; sendLaunch(m.lane, null, 0); continue; }
        sendLaunch(m.lane, null, at);
        request(st, m.lane, null, at, 0, '', null, extra);
      } else {
        // Legato: it carries on from where the playing clip's loop has got to.
        const base = m.slot.launch.legato && playing && s?.playing && s.playing.at < at ? s.playing.at : null;
        const row = rowOf(m.scene);
        if (engine.launchSlot && (m.vel ?? 1) === 1 && row >= 0 && row < SLOT_ROWS) {
          // From the engine's table (sent now if it isn't there as made), so its follow
          // action and Repeat run in the engine.
          putSlot(m.lane, row, m.scene, m, m.slot);
          sendLaunchSlot(m.lane, row, at, base);
          request(st, m.lane, m.scene, at, m.len, m.sig, m.clip, { ...extra, row, ...(base != null ? { base } : {}) });
        } else {
          const clip = base != null ? { ...m.clip, origin: base } : m.clip;
          sendLaunch(m.lane, clip, at);
          request(st, m.lane, m.scene, at, m.len, m.sig, clip, base != null ? { ...extra, base } : extra);
        }
      }
    }
    if (!playing && made.some((m) => m.scene != null && !m.skip)) await play();
    if (!playing) advance(Math.round(p));
    paint();
    return first;
  }

  // The playhead reached `p`: requests due take over (as shown; the engine's status then says
  // what really happened, and it is written down when recording into the arrangement).
  function advance(p) {
    return tick(st, p);
  }

  // ---- The engine's session clock ----

  const sceneIds = () => session().scenes.map((x) => x.id);
  const rowOf = (id) => sceneIds().indexOf(id);
  const countLaunch = (lane) => sent.set(lane, (sent.get(lane) || 0) + 1);
  // Every launch the page sends is counted, so a status from before the engine took it is
  // not mistaken for the answer.
  function sendLaunch(lane, clip, at) { countLaunch(lane); engine.launch(lane, clip, at); }
  function sendLaunchSlot(lane, row, at, origin = null) { countLaunch(lane); engine.launchSlot(lane, row, at, origin); }

  // Row `row` of a track's table in the engine holds slot `id` made as `c` (clipFor's), or
  // nothing; sent only when it changed.
  function putSlot(lane, row, id, c, slot) {
    if (!engine.slot || row >= SLOT_ROWS) return;
    if (!seeded) { seeded = true; engine.seedSession?.(Math.floor(Math.random() * 2 ** 52)); }
    if (!table.has(lane)) table.set(lane, []);
    const rows = table.get(lane);
    const info = c ? slotInfo(slot, sceneIds()) : null;
    const key = c ? `${c.sig}|${JSON.stringify(info)}` : '';
    if ((rows[row]?.key ?? '') === key && rows[row]?.id === (c ? id : rows[row]?.id)) return;
    rows[row] = c ? { id, key } : null;
    engine.slot(lane, row, c ? c.clip : null, info);
  }

  // Brings the engine's tables in line with the song's slots (each made at the tempo where the
  // playhead is). `skipBusy`: leaves the slots that play or wait alone (a refresh for the tempo
  // map: those keep the tempo they launched at).
  async function syncSlots({ skipBusy = false } = {}) {
    if (!engine.slot) return;
    const gen = ++slotGen;
    const ses = session();
    const ids = ses.scenes.map((x) => x.id);
    for (const t of [...ui.tracks, ...returnCols()]) {
      if (t.group) continue;
      const lane = t.lane;
      const rows = table.get(lane) || [];
      const s = st.get(lane);
      const playRow = rows.findIndex((r) => r && r.id === s?.playing?.scene);
      const n = Math.min(SLOT_ROWS, Math.max(rows.length, ids.length));
      for (let i = 0; i < n; i++) {
        const id = ids[i];
        const slot = id != null ? ses.slots[lane]?.[id] : null;
        if (skipBusy && s && id != null && (s.playing?.scene === id || s.queued?.scene === id)) continue;
        if (!slot || !L.fitsTrack(t, slot)) { if (rows[i]) putSlot(lane, i, id, null, null); continue; }
        const c = await clipFor(slot, 1, { lane });
        if (gen !== slotGen) return; // a later sync does the rest
        putSlot(lane, i, id, c, slot);
      }
      // Scenes moved: the playing clip's row is another now; it goes on from there at its
      // next loop, as one seamless take-over.
      const p = st.get(lane)?.playing;
      const now = ids.indexOf(p?.scene);
      if (ui.playing && p && playRow >= 0 && now >= 0 && now !== playRow && now < SLOT_ROWS && !st.get(lane).queued) {
        const at = p.loopStart != null && p.len > 0 ? p.loopStart + p.len : nextLoop(p.at, p.len, pos());
        sendLaunchSlot(lane, now, at, p.at);
        request(st, lane, p.scene, at, p.len, p.sig, p.clip, { auto: true, row: now, base: p.at });
      }
    }
  }

  // The engine's status: what each track plays and what waits, as the engine's clock has it.
  // It runs with the window hidden too (statuses keep coming): what plays is written into the
  // arrangement while recording there, a Gate let go early stops its clip, and a scene's tempo
  // that landed becomes the song's.
  function fromEngine(status) {
    const all = status.session;
    if (!all || song.roomId !== room) return;
    let scenes = null; // the scenes' ids, read once (normalising the session is not free)
    // The tracks', then the returns' (their envelope clips, on lane RETURN_LANE + r).
    const rets = status.returnSession || [];
    for (let i = 0; i < all.length + rets.length; i++) {
      const lane = i < all.length ? i : L.RETURN_LANE + i - all.length;
      const v = i < all.length ? all[i] : rets[i - all.length];
      if (!v && !st.has(lane)) continue;
      const n = sent.get(lane) || 0;
      if (v && v.launches > n) sent.set(lane, v.launches); // it took more (the page was reloaded)
      else if ((v?.launches ?? 0) < n) continue; // our launch is on its way
      const prev = views.get(lane);
      views.set(lane, v);
      const rows = table.get(lane) || [];
      const ids = (scenes ||= sceneIds()).map((id, i) => rows[i]?.id ?? id);
      const was = st.get(lane);
      const now = stateFromView(v, ids, was);
      const started = now.playing && (!prev?.playing || prev.playing.start !== now.playing.start || prev.playing.scene !== v.playing.scene);
      const stopped = !now.playing && prev?.playing;
      if (!now.active && !now.playing && !now.queued) st.delete(lane);
      else st.set(lane, now);
      if (started) {
        if (arr) arr.segs.play(lane, { scene: now.playing.scene, slot: session().slots[lane]?.[now.playing.scene], base: now.playing.at }, now.playing.start);
        if (releaseAfter.delete(lane)) stopLane(lane, now.playing.scene);
      } else if (stopped && arr) {
        arr.segs.play(lane, null, prev.next?.at ?? Math.round(status.position));
      }
    }
    if (sceneTempo && (status.retimed || 0) >= sceneTempo.mark) {
      const t = sceneTempo;
      sceneTempo = null;
      // The engine has it already: the song takes it (the clips keep their beats, as there).
      song.timingApplied(t.next);
      song.command('Scene tempo', { cmd: 'setTempo', changes: t.changes });
    }
  }
  engine.onStatus?.((status) => fromEngine(status));

  const lanesOf = (lane) => (ui.tracks[lane]?.group ? children(lane) : [lane]);
  const launchSlot = (lane, scene, vel = 1) => launch(lanesOf(lane).map((l) => ({ lane: l, scene, vel })));
  // A scene: every track follows it; empty slots stop their track, as in Ableton (a track
  // with nothing to stop, in the session or the arrangement, is left as it is). A scene with a
  // tempo or meter sets the song's as it starts.
  // While rolling, the tempo changes in the engine on the scene's launch frame (keeping the
  // beat there), together with its clips, made at the new tempo; the song takes it when the
  // engine says it landed. Stopped, it is the song's at once.
  // A scene's follow action, waiting for its time: { scene, due (frame) }.
  let sceneFollow = null;
  // `at`: the frame it lands on, chosen already (a scene's follow action).
  async function launchScene(scene, at = null) {
    const ses = session();
    {
      const sc0 = ses.scenes.find((x) => x.id === scene);
      const lands = at ?? (ui.playing ? launchAt(pos(), { ...loopOpts(), quant: ses.quant }) : pos());
      const map = L.tempoMap(sc0?.bpm != null ? L.tempoAfter(tempo(), { bpm: sc0.bpm }) : tempo());
      sceneFollow = sc0?.follow?.on ? { scene, due: Math.round(L.timeAt(map, L.beatAt(map, lands / RATE) + sc0.follow.time) * RATE) } : null;
    }
    const busy = new Set(ui.clips.map((c) => c.lane));
    const sc = ses.scenes.find((x) => x.id === scene);
    const lanes = [...ui.tracks, ...returnCols()].filter((t) => !t.group && (ses.slots[t.lane]?.[scene] || busy.has(t.lane) || st.get(t.lane)));
    const was = tempo();
    const changes = {};
    if (sc?.bpm != null && sc.bpm !== was.bpm) changes.bpm = sc.bpm;
    if (sc?.beats != null && (sc.beats !== was.beats || L.meterUnit(sc.unit) !== L.meterUnit(was.unit))) Object.assign(changes, { beats: sc.beats, unit: L.meterUnit(sc.unit) });
    const tempoToo = Object.keys(changes).length > 0;
    if (tempoToo && song.tempoLocked?.()) toast('The scene\'s tempo waits: the song is recording');
    else if (tempoToo && !ui.playing) await song.command('Scene tempo', { cmd: 'setTempo', changes });
    else if (tempoToo) {
      const next = L.tempoAfter(was, changes);
      const lands = at ?? launchAt(pos(), { ...loopOpts(), quant: ses.quant });
      const landed = Math.round(L.keepBeatAt(was, next, lands / RATE) * RATE);
      sceneTempo = { changes, next, mark: (engine.status.retimed || 0) + 1 };
      engine.timing(timingMessage(next), { keep: true, at: lands });
      // Launched on the same frame, made at the scene's tempo where it lands.
      await launch(lanes.map((t) => ({ lane: t.lane, scene, at: lands, made: { tempo: next, frame: landed } })));
      return;
    }
    await launch(lanes.map((t) => ({ lane: t.lane, scene, ...(at != null ? { at } : {}) })));
  }
  const stopTrack = (lane) => launch(lanesOf(lane).map((l) => ({ lane: l, scene: null })));
  // Stops a track at the quantisation of the slot it plays (Gate and Repeat let go).
  const stopLane = (lane, scene) => launch([{ lane, scene: null, quant: quantOf(session().slots[lane]?.[scene], globalQuant()) }]);

  // A slot pressed (`who`: the key or pointer holding it), by its launch mode: Trigger launches;
  // Gate plays while held; Toggle stops it if it plays; Repeat launches it again on each line
  // of its quantisation while held. Empty slots stop their track, or record on an armed one.
  function press(lane, scene, who) {
    const ses = session();
    const lanes = lanesOf(lane);
    const slots = lanes.map((l) => ses.slots[l]?.[scene]).filter(Boolean);
    if (!slots.length) {
      if (recs.has(lane)) return finishRecording(lane);
      if (canRecord(lane)) return recordSlots([{ lane, scene }]);
      return stopTrack(lane);
    }
    if (!ui.tracks[lane]?.group && recs.has(lane)) return finishRecording(lane);
    const mode = slots[0].launch.mode;
    const live = lanes.some((l) => { const s = st.get(l); return s?.playing?.scene === scene || (s?.queued?.scene === scene && !s.queued.auto); });
    if (mode === 'toggle' && live) return launch(lanes.map((l) => ({ lane: l, scene: null, quant: quantOf(ses.slots[l]?.[scene], ses.quant) })));
    if ((mode === 'gate' || mode === 'repeat') && who) held.set(who, { lanes, scene, mode });
    // Repeat runs in the engine: the held clip goes again on each line of its quantisation.
    if (mode === 'repeat' && who && engine.repeat) {
      const row = rowOf(scene);
      if (row >= 0 && row < SLOT_ROWS) for (const l of lanes) engine.repeat(l, row, repeatQuant(quantOf(ses.slots[l]?.[scene], ses.quant), L.barQuarters(tempo())));
    }
    return launchSlot(lane, scene);
  }

  // A held Gate or Repeat let go: its clips stop on their quantisation (one that has not started
  // yet stops on the line after it starts).
  function release(who) {
    const h = held.get(who);
    if (!h) return;
    held.delete(who);
    if (h.mode === 'repeat') for (const l of h.lanes) engine.repeat?.(l, null);
    for (const l of h.lanes) {
      const s = st.get(l);
      if (s?.queued?.scene === h.scene && !s.queued.auto) releaseAfter.add(l);
      else if (s?.playing?.scene === h.scene) stopLane(l, h.scene);
    }
  }

  function stopAllClips() {
    const lanes = [...st].filter(([, s]) => s.playing || s.queued).map(([l]) => l);
    if (lanes.length) launch(lanes.map((lane) => ({ lane, scene: null })));
  }

  // Repeat let go everywhere (the engine stops launching held clips).
  function releaseRepeats() {
    for (const h of held.values()) if (h.mode === 'repeat') for (const l of h.lanes) engine.repeat?.(l, null);
    held.clear();
  }

  function backToArrangement() {
    asked.cancelAll(); // clips still being prepared are not launched after it
    releaseRepeats();
    releaseAfter.clear();
    arr?.segs.closeAll(Math.round(pos()));
    engine.backToArrangement();
    st.clear();
    views.clear();
    paint();
  }

  // The transport stopped: so do the clips, and recording into the arrangement ends.
  function stopped() {
    asked.cancelAll();
    audition = null;
    releaseRepeats();
    releaseAfter.clear();
    sceneTempo = null; // the engine drops a tempo still waiting when it stops
    if (arr) finishArrangementRecord();
    for (const lane of stopAll(st)) sendLaunch(lane, null, 0);
    if (recs.size) landRecordings(true);
    paint();
  }

  const loopFrames = () => {
    const l = song.loop();
    return l.on ? { start: Math.round(l.start * RATE), end: Math.round(l.end * RATE) } : null;
  };

  // After a change to the song: a playing slot that changed takes the change over at its next
  // loop (its notes, a new tempo); one that was emptied stops at the next bar. A follow action
  // whose settings changed is decided again.
  // The engine's tables take every change (an edited slot that plays takes it over at its next
  // loop there, and decides its follow action again); a clip launched with its own copy (no
  // row: a landed recording, a velocity) is relaunched here.
  async function follow() {
    const ses = session();
    const tables = syncSlots();
    for (const [lane, s] of st) {
      const p = s.playing;
      if (!p) continue;
      const slot = ses.slots[lane]?.[p.scene];
      if (s.queued) continue;
      if (!slot || !L.fitsTrack(ownerOf(lane), slot)) { launch([{ lane, scene: null }]); continue; }
      if (engine.slot && views.get(lane)?.playing?.scene != null) continue;
      const n = asked.peek(lane); // a click while it waits wins over this
      const c = await clipFor(slot, 1, { lane });
      if (!c || c.sig === p.sig || !asked.current(lane, n)) continue;
      const now = st.get(lane);
      if (now?.queued || now?.playing?.scene !== p.scene || now.playing.sig !== p.sig) continue;
      const at = ui.playing ? nextLoop(now.playing.at, p.len, pos()) : now.playing.at;
      sendLaunch(lane, c.clip, at);
      request(st, lane, p.scene, at, c.len, c.sig, c.clip, { auto: true });
    }
    await tables;
  }

  // ---- Recording into slots ----

  const canRecord = (lane) => ui.armed.has(lane) && !ui.tracks[lane]?.group;

  // Armed tracks record into slots ([{ lane, scene }], empty ones) from the next line of the
  // global quantisation; the tracks leave the arrangement (or stop their clip) as it starts.
  async function recordSlots(list) {
    if (ui.recording) return toast('The arrangement is recording: stop it first (R)');
    list = list.filter((x) => canRecord(x.lane) && !recs.has(x.lane) && !session().slots[x.lane]?.[x.scene]);
    if (!list.length) return;
    const playing = ui.playing;
    const at = launchAt(pos(), { ...loopOpts(), quant: globalQuant() });
    // A record length: it ends there, or (Takes) goes round it, a take per pass.
    const len = recordLength(at, recBars(), tempo());
    const passes = len && takesEl.checked;
    for (const { lane, scene } of list) {
      asked.take(lane); // a clip still being prepared for the track doesn't start over it
      recs.set(lane, { scene, at, end: len && !passes ? at + len : null, kind: ui.tracks[lane].instrument ? 'midi' : 'audio', pass: passes ? len : null });
      sendLaunch(lane, null, at);
      request(st, lane, null, at);
    }
    if (!engineRec) {
      engineRec = true;
      recTakes = [];
      midiRec?.start();
      engine.record(true);
    }
    if (!playing) { await play(); advance(at); }
    paint();
  }

  // Asks a slot recording to end: on the first line of the global quantisation a whole number
  // of lines from its start (Ableton's way, so it loops in time). One not yet begun is
  // called off.
  function finishRecording(lane) {
    const r = recs.get(lane);
    if (!r || r.end != null) return;
    const p = pos();
    if (p < r.at) { cancelRecording(lane); return; }
    r.end = recordEndAt(r.at, p, globalQuant(), tempo());
    paint();
  }

  function cancelRecording(lane) {
    recs.delete(lane);
    if (!recs.size) endEngineRecording();
    paint();
  }

  function endEngineRecording() {
    if (!engineRec) return;
    engineRec = false;
    engine.record(false);
    midiRec?.stop();
    recTakes = [];
  }

  // Slot recordings whose end has passed become clips in their slots, and play from there on
  // in their loops (counted from where they began, so they stay in time).
  // `stopping`: the transport stopped, so every recording ends where it got to and none plays.
  // `edge`: where they end then (the playhead, unless given).
  async function landRecordings(stopping = false, edge = null) {
    const p = pos();
    if (stopping) {
      edge ??= Math.round(p);
      for (const [lane, r] of [...recs]) {
        if (r.landing) continue;
        if (edge <= r.at + 1) recs.delete(lane);
        else r.end = Math.min(r.end ?? Infinity, edge);
      }
    }
    const due = [...recs].filter(([, r]) => r.end != null && !r.landing && (stopping || p >= r.end + 0.05 * RATE));
    if (!due.length) { if (!recs.size) endEngineRecording(); return; }
    for (const [, r] of due) r.landing = true;
    const audio = due.some(([, r]) => r.kind === 'audio');
    const notes = new Map(due.filter(([, r]) => r.kind === 'midi').map(([lane, r]) => [lane, midiRec?.recorded(r.at / RATE, r.end / RATE) || []]));
    if (audio) {
      const { takes } = await engine.takes();
      recTakes.push(...takes);
    }
    const kept = recTakes;
    for (const [lane] of due) recs.delete(lane);
    if (!recs.size) endEngineRecording();
    const t = tempo();
    const map = L.tempoMap(t);
    // Under a tempo map, beats are the map's from where it began.
    const beatOf = (f) => L.beatAt(map, f / RATE);
    const count = Object.values(session().slots).reduce((n, row) => n + Object.keys(row).length, 0);
    const made = [];
    for (const [i, [lane, r]] of due.entries()) {
      const b0 = beatOf(r.at);
      // Loop recording: two passes or more are the slot's takes; one is a plain recording.
      const passes = r.pass ? slotPasses(r.at, r.end, r.pass) : [];
      if (passes.length > 1) {
        made.push({ lane, r, slot: await passesSlot(r, passes, r.kind === 'midi' ? notes.get(lane) : kept, lane, beatOf, `Recording ${count + i + 1}`) });
        continue;
      }
      if (passes.length === 1 && passes[0].full) r.end = passes[0].to;
      const loop = beatOf(r.end) - b0;
      if (r.kind === 'midi') {
        const played = notes.get(lane);
        made.push({ lane, r, slot: { kind: 'midi', name: 'Recorded', loop, notes: played.map((n) => ({ p: n.p, t: beatOf(r.at + n.t * RATE) - b0, d: beatOf(r.at + (n.t + n.d) * RATE) - beatOf(r.at + n.t * RATE), v: n.v, ...exprInBeats(n, (s) => beatOf(r.at + (n.t + s) * RATE) - beatOf(r.at + n.t * RATE)) })) } });
      } else {
        const { left, right } = cutTakes(kept, lane, r.at, r.end);
        const m = await song.keepAudio(left, right);
        made.push({ lane, r, slot: { kind: 'audio', media: m.media, name: `Recording ${count + i + 1}`, seconds: m.seconds, offset: 0, len: m.seconds, warp: { on: true, bpm: Math.round(L.bpmAt(map, r.at / RATE) * 1000) / 1000 }, loop } });
      }
    }
    const label = made.some((x) => x.slot.takes) ? 'Loop record into slot' : made.length > 1 ? 'Record into slots' : 'Record into slot';
    const ok = await command(label, made.map((x) => ({ cmd: 'setSlot', lane: x.lane, scene: x.r.scene, slot: x.slot })));
    const most = made.reduce((n, x) => Math.max(n, x.slot.takes?.length || 0), 0);
    if (ok && most) toast(`Recorded ${most} takes: the clip view shows them as lanes. Drag across a take to comp it`);
    if (!ok || stopping) return paint();
    // Each plays at once, in its loop counted from where it began (the engine catches up).
    for (const x of made) {
      const slot = session().slots[x.lane]?.[x.r.scene];
      const c = slot && await clipFor(slot, 1, { lane: x.lane });
      if (!c || recs.has(x.lane)) continue;
      asked.take(x.lane); // a launch still being prepared for the track loses to it
      // It starts where the recording ended (already passed: at once), its loop counted from
      // where the recording began.
      const clip = { ...c.clip, origin: x.r.at };
      sendLaunch(x.lane, clip, x.r.end);
      request(st, x.lane, x.r.scene, x.r.end, c.len, c.sig, clip, { base: x.r.at });
    }
    advance(Math.round(pos()));
    paint();
  }

  // A slot recording's passes as a slot with a take each, playing the last full pass.
  // `source`: the recorded audio (engine.takes) or the notes played (seconds from r.at).
  async function passesSlot(r, passes, source, lane, beatOf, name) {
    const loop = beatOf(r.at + r.pass) - beatOf(r.at);
    const k = playedPass(passes);
    if (r.kind === 'midi') {
      const takes = passes.map((ps, j) => {
        const b0 = beatOf(ps.from);
        const notes = (source || []).filter((n) => { const f = r.at + n.t * RATE; return f >= ps.from && f < ps.to; })
          .map((n) => ({ p: n.p, t: beatOf(r.at + n.t * RATE) - b0, d: beatOf(r.at + (n.t + n.d) * RATE) - beatOf(r.at + n.t * RATE), v: n.v, ...exprInBeats(n, (s) => beatOf(r.at + (n.t + s) * RATE) - beatOf(r.at + n.t * RATE)) }));
        return { id: `t${j + 1}`, name: `Take ${j + 1}`, notes };
      });
      return { kind: 'midi', name, loop, notes: takes[k].notes, takes, comp: [{ from: 0, to: loop, take: takes[k].id }] };
    }
    const takes = [];
    for (const [j, ps] of passes.entries()) {
      // What was played after the recording was stopped is not part of its last pass.
      const cut = cutTakes(source, lane, ps.from, Math.min(ps.to, r.end));
      const left = new Float32Array(r.pass), right = new Float32Array(r.pass);
      left.set(cut.left);
      right.set(cut.right);
      const m = await song.keepAudio(left, right);
      takes.push({ id: `t${j + 1}`, name: `Take ${j + 1}`, media: m.media, seconds: m.seconds });
    }
    const map = L.tempoMap(tempo());
    const t = takes[k];
    return {
      kind: 'audio', media: t.media, name, seconds: t.seconds, offset: 0, len: t.seconds, loop,
      warp: { on: true, bpm: Math.round(L.bpmAt(map, r.at / RATE) * 1000) / 1000 },
      takes, comp: [{ from: 0, to: t.seconds, take: t.id }],
    };
  }

  // Session Record: each armed track records into the selected scene's slot, or the next empty
  // one below; pressed while slots record, they end.
  function sessionRecord() {
    if (recs.size) { for (const lane of [...recs.keys()]) finishRecording(lane); return; }
    const ses = session();
    const lanes = [...ui.armed].filter(canRecord);
    if (!lanes.length) return toast('Arm a track first (A), then Session Record records into its slot');
    const list = [];
    for (const lane of lanes) {
      const i = ses.scenes.findIndex((sc, k) => k >= sel.scene && !ses.slots[lane]?.[sc.id]);
      if (i >= 0) list.push({ lane, scene: ses.scenes[i].id });
    }
    if (!list.length) return toast('No empty slot below the selected scene: insert one (Ctrl+I)');
    recordSlots(list);
  }

  // ---- Capture MIDI into a slot (Live's Capture in Session View) ----

  // Notes ([{ p, t, d, v }] in beats) captured on `lanes` become a clip `beats` long in each
  // lane's selected slot (or the next empty one below; a new scene when there is none), and
  // launch. Returns the slots made, [{ lane, scene }].
  async function captureInto(lanes, notes, beats) {
    const list = [];
    const made = await change('Capture MIDI', (w, r) => {
      for (const lane of lanes) {
        if (!L.tracksOf(w, r)[lane]?.instrument) continue;
        let ses = L.sessionOf(M.roomOf(w, r));
        let i = ses.scenes.findIndex((sc, k) => k >= sel.scene && !ses.slots[lane]?.[sc.id]);
        if (i < 0) {
          L.addScene(w, r, { index: ses.scenes.length });
          ses = L.sessionOf(M.roomOf(w, r));
          i = ses.scenes.length - 1;
        }
        const scene = ses.scenes[i].id;
        if (L.setSlot(w, r, lane, scene, { kind: 'midi', name: 'Captured', notes, loop: beats })) list.push({ lane, scene, row: i });
      }
      return list;
    });
    if (!made?.length) return [];
    select(made[0].lane, made[0].row);
    await syncSlots();
    launch(made.map(({ lane, scene }) => ({ lane, scene })));
    return made;
  }

  // ---- Session Record writing automation into clips (autorec.js clipTarget) ----

  // Where Session Record writes a moved control of `lane`: the clip playing there, as a clip
  // envelope at its place round the clip's loop (beats for MIDI, the recording's seconds for
  // audio). Null when the track plays no slot.
  function clipTarget(lane, key) {
    const p = st.get(lane)?.playing;
    if (!p || p.scene == null || recs.has(lane)) return null;
    const slot = session().slots[lane]?.[p.scene];
    if (!slot || L.plugOfKey(key)) return null;
    const scene = p.scene;
    const beat = 60 / tempo().bpm;
    const f = slot.kind === 'audio' && slot.warp?.on ? slot.warp.bpm / tempo().bpm : 1;
    return {
      lane, scene, key,
      base: slot.envelopes?.[key] || [],
      local: (t) => {
        const ph = phaseOfPlaying(p, t * RATE);
        if (ph == null) return null;
        const sec = (ph * p.len) / RATE;
        return slot.kind === 'audio' ? slot.offset + sec / f : sec / beat;
      },
      write: (points) => (w, r) => {
        const x = L.sessionSlot(M.roomOf(w, r), lane, scene);
        if (!x) return null;
        return L.updateSlot(w, r, lane, scene, { envelopes: { ...(x.envelopes || {}), [key]: points } });
      },
    };
  }

  // ---- Recording the session into the arrangement (Shift+F9) ----

  function toggleArrangementRecord() {
    if (arr) return finishArrangementRecord();
    arr = { segs: arranger() };
    const p = Math.round(pos());
    for (const [lane, s] of st) if (s.playing) arr.segs.play(lane, { scene: s.playing.scene, slot: session().slots[lane]?.[s.playing.scene], base: s.playing.at }, p);
    if (!ui.playing) play();
    toast('Recording the Session into the Arrangement: launch clips; Shift+F9 again to stop');
    paint();
  }

  async function finishArrangementRecord() {
    const a = arr;
    arr = null;
    a.segs.closeAll(Math.round(pos()));
    paint();
    const segs = a.segs.done.filter((x) => x.slot);
    if (!segs.length) return;
    const made = await change('Record Session into Arrangement', (w, r) => segs.flatMap((x) => L.slotToArrangement(w, r, x.slot, {
      lane: x.lane, at: x.at / RATE, base: x.base / RATE, end: x.end / RATE, mime: x.slot.media ? song.files[x.slot.media]?.mime : undefined,
    })));
    if (made?.length) toast(`Wrote ${made.length} clip${made.length === 1 ? '' : 's'} into the arrangement: Back to Arrangement plays them`);
  }

  // ---- Takes: comping a slot's loop recording (slottakes-ui.js draws the lanes) ----

  let audition = null; // { lane, scene, take }: a take playing in its slot in place of the comp
  let compChain = Promise.resolve(); // comps render one after another, in the order made

  // The range `from` to `to` (the takes' unit: seconds, or beats for MIDI) of slot (lane,
  // scene) plays take `take`: one undo step. An audio comp is rendered to a recording of its
  // own (crossfades where two takes meet) that the slot then plays, as any slot.
  function compSlot(lane, scene, take, from, to) {
    compChain = compChain.then(() => compNow(lane, scene, take, from, to)).catch(() => toast('The comp could not be made'));
    return compChain;
  }
  async function compNow(lane, scene, take, from, to) {
    const x = session().slots[lane]?.[scene];
    if (!x?.takes) return null;
    const comp = L.compSpans(x, take, from, to);
    if (!comp) return null;
    if (audition?.lane === lane) audition = null;
    if (x.kind === 'midi') return command('Comp', { cmd: 'setSlotComp', lane, scene, changes: { comp, notes: L.compNotesIn(x, take, from, to) } });
    const made = await compAudio(x, comp);
    if (!made) { toast('The takes\' recordings could not be read'); return null; }
    return command('Comp', { cmd: 'setSlotComp', lane, scene, changes: { comp, ...made } });
  }
  // The recording an audio comp plays: one take's own when it plays them all, else rendered.
  async function compAudio(x, comp) {
    const whole = comp.length === 1 && x.takes.find((t) => t.id === comp[0].take);
    if (whole) return { media: whole.media, seconds: whole.seconds };
    const bufs = new Map();
    for (const id of new Set(comp.map((c) => c.take))) {
      const a = await song.media(x.takes.find((t) => t.id === id).media);
      const b = a?.buffer;
      if (!b) return null;
      bufs.set(id, { left: b.getChannelData(0), right: b.getChannelData(Math.min(1, b.numberOfChannels - 1)) });
    }
    const { left, right } = renderComp(comp, bufs, Math.round(L.slotTakeLength(x) * RATE), RATE, L.COMP_FADE);
    const m = await song.keepAudio(left, right);
    return { media: m.media, seconds: m.seconds };
  }

  // Plays `x` (the slot, or one take of it) in slot (lane, scene) from the next line of the
  // global quantisation; a slot already playing there carries on from where its loop has got
  // to (the takes are as long as each other), so switching takes keeps the place.
  async function playInSlot(lane, scene, x) {
    const n = asked.take(lane);
    const c = await clipFor(x, 1, { lane });
    if (!c || !asked.current(lane, n)) return false;
    const playing = ui.playing;
    const p = pos();
    const s = st.get(lane);
    const at = launchAt(p, { ...loopOpts(), quant: globalQuant() });
    const base = playing && s?.playing?.scene === scene && s.playing.at < at ? s.playing.at : null;
    const clip = base != null ? { ...c.clip, origin: base } : c.clip;
    sendLaunch(lane, clip, at);
    request(st, lane, scene, at, c.len, c.sig, clip, base != null ? { base } : {});
    if (!playing) { await play(); advance(Math.round(p)); }
    paint();
    return true;
  }

  // Audition: take `take` plays in its slot (again: back to the comp).
  async function auditionTake(lane, scene, take) {
    const x = session().slots[lane]?.[scene];
    const t = x?.takes?.find((y) => y.id === take);
    if (!t) return;
    if (audition && audition.lane === lane && audition.scene === scene && audition.take === take) {
      audition = null;
      await playInSlot(lane, scene, x);
      return;
    }
    audition = { lane, scene, take };
    const one = x.kind === 'midi' ? { ...x, notes: t.notes } : { ...x, media: t.media, seconds: t.seconds, offset: 0, len: t.seconds };
    if (!await playInSlot(lane, scene, one)) audition = null;
    takesUi.refresh();
  }

  // Consolidate comp to a new slot: the comp as a clip of its own in the next empty slot below.
  async function consolidateComp(lane, scene) {
    const made = await command('Consolidate comp to a new slot', { cmd: 'consolidateComp', lane, scene });
    if (!made) return;
    select(lane, session().scenes.findIndex((x) => x.id === made.scene));
    toast('The comp is a clip of its own in the slot below');
  }

  // Comp to Arrangement: the slot's takes onto its track from the bar the playhead is in (audio:
  // take lanes, the main lane playing the comp; MIDI: a clip of the comp's notes).
  async function compToArrangement(lane, scene) {
    const map = L.tempoMap(tempo());
    const bar = L.barAt(map, L.beatAt(map, pos() / RATE));
    const at = Math.max(0, L.timeAt(map, bar.b0));
    const made = await change('Comp to Arrangement', (w, r) => L.compToArrangement(w, r, lane, scene, at));
    if (made?.length) toast(`The comp is in the arrangement at bar ${bar.bar + 1}${session().slots[lane]?.[scene]?.kind === 'audio' ? ', its takes in lanes under the track' : ''}`);
  }

  const takesUi = createSlotTakes({
    song,
    comp: compSlot,
    audition: auditionTake,
    auditioning: (lane, scene) => (audition?.lane === lane && audition.scene === scene ? audition.take : null),
    consolidate: consolidateComp,
    toArrangement: compToArrangement,
    // How far round its loop the slot is (0..1) while it plays, else null.
    phase: (lane, scene) => {
      const s = st.get(lane);
      if (!ui.playing || s?.playing?.scene !== scene) return null;
      return phaseOfPlaying(s.playing, pos());
    },
  });

  // ---- Editing ----

  function selectedSlot() {
    const id = sceneId(sel.scene);
    return sel.col === 'track' && id ? { lane: sel.lane, scene: id, slot: session().slots[sel.lane]?.[id] || null } : null;
  }

  async function insertScene() {
    const made = await command('Insert scene', { cmd: 'addScene', index: sel.scene + 1 });
    if (made) { sel.scene += 1; paint(); }
  }

  async function duplicateScene() {
    const id = sceneId(sel.scene);
    if (!id) return;
    const made = await command('Duplicate scene', { cmd: 'duplicateScene', id });
    if (made) { sel.scene += 1; paint(); toast('Duplicated the scene'); }
  }

  function deleteScene() {
    const id = sceneId(sel.scene);
    if (!id || session().scenes.length <= 1) return toast('A song keeps at least one scene');
    command('Delete scene', { cmd: 'deleteScene', id });
    sel.scene = Math.max(0, Math.min(sel.scene, session().scenes.length - 1));
  }

  function clear(lane, scene) {
    command('Clear slot', { cmd: 'clearSlot', lane, scene });
  }

  // A new empty MIDI clip of one bar in an empty slot of an instrument track; it opens in the
  // piano roll.
  async function newMidi(lane, scene) {
    if (!ui.tracks[lane]?.instrument) return toast('MIDI clips go on instrument tracks (Ctrl+Alt+I makes one)');
    await command('New MIDI clip', { cmd: 'newSlot', lane, scene, kind: 'midi' });
    editMidi(lane, scene);
  }

  // A new envelope clip of one bar in an empty slot of a return track; its envelopes open.
  async function newEnv(lane, scene) {
    if (!L.isReturnLane(lane)) return;
    const made = await command('New envelope clip', { cmd: 'newSlot', lane, scene, kind: 'env' });
    if (made) openEnv(`slot:${lane}:${scene}`);
  }

  function editMidi(lane, scene) {
    const id = `slot:${lane}:${scene}`;
    openRoll(id, {
      clip: () => {
        const x = song.room && L.sessionSlot(song.room, lane, scene);
        if (!x || x.kind !== 'midi') return null;
        return { id, lane, at: 0, offset: 0, len: x.loop * (60 / tempo().bpm), name: x.name, notes: x.notes, cc: x.cc, seq: x.seq };
      },
      commit: (label, notes, cc, extra = {}) => command(label, { cmd: 'updateSlot', lane, scene, changes: { notes, cc, ...extra } }),
      // Where its loop is, in beats, while it plays.
      beat: () => {
        const p = st.get(lane)?.playing;
        if (!p || p.scene !== scene) return null;
        const ph = phaseOf(p.at, p.len, pos());
        return ph == null ? null : ph * (p.len / RATE) / (60 / tempo().bpm);
      },
    });
  }

  // Copies an arrangement clip into a slot (a drag from the timeline).
  async function dropClip(clipId, lane, scene) {
    const made = await change('Copy clip to slot', (w, r) => L.clipToSlot(w, r, clipId, lane, scene));
    if (!made) {
      const t = ownerOf(lane);
      toast(t?.ret ? 'A return track holds envelope clips (double-click an empty slot)' : t?.group ? 'Group tracks hold no clips' : t?.instrument ? 'An instrument track takes MIDI clips' : 'An audio track takes audio clips');
      return false;
    }
    select(lane, session().scenes.findIndex((s) => s.id === scene));
    return true;
  }

  function renameScene(i = sel.scene) {
    const sc = session().scenes[i];
    const btn = sceneButtons.get(sc?.id);
    if (!btn) return;
    const label = btn.parentElement.querySelector('.scene-name');
    const input = document.createElement('input');
    input.value = sc.name;
    input.placeholder = String(i + 1);
    label.replaceChildren(input);
    input.focus();
    input.select();
    const done = (keep) => {
      input.onblur = null;
      if (keep && input.value.trim() !== sc.name) command('Rename scene', { cmd: 'renameScene', id: sc.id, name: input.value });
      else render();
    };
    input.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Enter') done(true); if (e.key === 'Escape') done(false); };
    input.onblur = () => done(true);
  }

  // ---- Drawing ----

  function select(lane, scene, col = 'track') {
    sel.lane = lane;
    sel.scene = Math.max(0, scene);
    sel.col = col;
    paintSelection();
    renderProps();
    const cell = col === 'scene' ? sceneButtons.get(sceneId(sel.scene))?.parentElement : cells.get(`${lane}:${sceneId(sel.scene)}`)?.el;
    cell?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  }

  function render() {
    if (!open) return;
    const ses = session();
    const cols = columns();
    cells.clear();
    byLane.clear();
    heads = new Map();
    stops = new Map();
    sceneButtons = new Map();
    grid.style.gridTemplateColumns = `repeat(${cols.length}, minmax(112px, 1fr)) 150px`;
    // The names, the scenes and the stop buttons in rows of 30 px; the mixer under them.
    grid.style.gridTemplateRows = `repeat(${ses.scenes.length + 2}, 30px) auto`;
    const frag = document.createDocumentFragment();
    const cell = (cls, html = '') => { const d = document.createElement('div'); d.className = cls; d.innerHTML = html; frag.append(d); return d; };
    // Track names.
    for (const t of cols) {
      const h = cell(`ses-head${t.group ? ' group' : ''}`, '<i class="sw"></i><span class="n"></span><b class="state"></b>');
      h.style.setProperty('--c', t.color);
      h.querySelector('.n').textContent = t.name;
      h.title = t.group ? `${t.name}: a group (its slots launch its tracks' clips)` : t.name;
      h.onpointerdown = () => select(t.lane, sel.scene);
      heads.set(t.lane, h);
    }
    cell('ses-head scenes', '<span class="n">Scenes</span>');
    // Slots, scene by scene.
    ses.scenes.forEach((sc, i) => {
      for (const t of cols) {
        const kids = t.group ? children(t.lane) : null;
        const slot = t.group ? null : ses.slots[t.lane]?.[sc.id];
        const filled = slot || (kids && kids.some((l) => ses.slots[l]?.[sc.id]));
        const el = cell(`slot${filled ? ' full' : ' empty'}${t.group ? ' group' : ''}${slot?.kind === 'midi' ? ' midi' : ''}${slot?.kind === 'env' ? ' env' : ''}${t.ret ? ' ret' : ''}`,
          `<button class="go" tabindex="-1" title="${filled ? `Launch (Enter)${slot && slot.launch.mode !== 'trigger' ? ` · ${MODE_NAMES[slot.launch.mode]}` : ''}` : 'Stop the track (0); on an armed track, record into the slot'}">${filled ? '▶' : '■'}</button><span class="clip-name"></span><i class="bar"></i>`);
        el.style.setProperty('--c', t.color);
        el.dataset.lane = t.lane;
        el.dataset.scene = sc.id;
        if (!t.group) el.dataset.map = `slot:${t.lane}:${sc.id}`; // MIDI mapping (midimap.js)
        el.querySelector('.clip-name').textContent = slot ? slot.name : filled ? '…' : '';
        if (slot) el.title = `${slot.name} · ${fmtBeats(slot.loop, tempo())}${slot.kind === 'midi' ? ` · ${slot.notes.length} notes · double-click to edit` : slot.kind === 'env' ? ` · ${Object.keys(slot.envelopes || {}).length} envelopes · double-click to edit` : ''}${slot.takes ? ` · ${slot.takes.length} takes (comp them in the clip view)` : ''}`;
        else if (t.ret) el.title = 'Double-click for an envelope clip: it moves this return\'s devices while it plays';
        if (slot?.takes) el.classList.add('has-takes');
        // Launches on press, as Ableton's do (Gate and Repeat hold until let go).
        el.querySelector('.go').onpointerdown = (e) => {
          if (e.button !== 0) return;
          e.stopPropagation();
          focused = true;
          select(t.lane, i);
          press(t.lane, sc.id, `p${e.pointerId}`);
        };
        el.onpointerdown = (e) => startSlotDrag(e, t.lane, i, sc.id, slot);
        el.ondblclick = (e) => {
          if (e.target.closest('.go')) return;
          if (slot?.kind === 'midi') editMidi(t.lane, sc.id);
          else if (slot?.kind === 'env') openEnv(`slot:${t.lane}:${sc.id}`);
          else if (!filled && t.ret) newEnv(t.lane, sc.id);
          else if (!filled && !t.group) newMidi(t.lane, sc.id);
        };
        const c = { el, bar: el.querySelector('.bar'), go: el.querySelector('.go'), name: el.querySelector('.clip-name'), lane: t.lane, scene: sc.id, filled: !!filled };
        cells.set(`${t.lane}:${sc.id}`, c);
        if (!byLane.has(t.lane)) byLane.set(t.lane, []);
        byLane.get(t.lane).push(c);
      }
      const s = cell('scene', '<span class="scene-name"></span><button class="go" tabindex="-1" title="Launch the scene (Enter): every track plays its slot; empty slots stop their track">▶</button>');
      s.querySelector('.scene-name').textContent = sc.name || String(i + 1);
      s.querySelector('.scene-name').ondblclick = () => renameScene(i);
      s.title = 'Double-click the name to rename · Ctrl+D duplicates';
      s.onpointerdown = (e) => { if (!e.target.closest('input')) select(sel.lane, i, 'scene'); };
      s.querySelector('.go').onclick = (e) => { e.stopPropagation(); launchScene(sc.id); };
      s.dataset.map = `scene:${sc.id}`;
      sceneButtons.set(sc.id, s.querySelector('.go'));
    });
    // Each track's stop button.
    for (const t of cols) {
      const b = document.createElement('button');
      b.className = 'ses-stop';
      b.title = `Stop ${t.name}'s clip (0)`;
      b.textContent = '■';
      b.onclick = () => stopTrack(t.lane);
      const d = cell('ses-foot');
      d.append(b);
      stops.set(t.lane, b);
    }
    const all = cell('ses-foot scenes');
    const b = document.createElement('button');
    b.className = 'ses-stop';
    b.textContent = '■ All';
    b.title = 'Stop all clips';
    b.onclick = stopAllClips;
    all.append(b);
    // The mixer section, under the columns (sticky at the bottom of the scroll).
    const mix = mixer?.cells(cols) || [];
    frag.append(...mix);
    mixBtn.classList.toggle('on', !!mixer?.shown);
    grid.replaceChildren(frag);
    sel.scene = Math.min(sel.scene, ses.scenes.length - 1);
    if (!cols.some((t) => t.lane === sel.lane)) sel.lane = cols[0]?.lane ?? 0;
    paintSelection();
    paintBox();
    paint(true);
    renderProps();
  }

  // The grid controller's session box ({ track, scene }: its top-left column and scene), or null.
  let box = null;
  function setBox(b) {
    box = b;
    paintBox();
  }
  function paintBox() {
    if (!open) return;
    const cols = columns().map((t) => t.lane);
    const scenes = session().scenes.map((s) => s.id);
    for (const c of cells.values()) {
      const ci = cols.indexOf(c.lane), si = scenes.indexOf(c.scene);
      const inside = !!box && ci >= box.track && ci < box.track + 8 && si >= box.scene && si < box.scene + 8;
      c.el.classList.toggle('in-box', inside);
      c.el.classList.toggle('box-top', inside && si === box.scene);
      c.el.classList.toggle('box-bottom', inside && si === box.scene + 7);
      c.el.classList.toggle('box-left', inside && ci === box.track);
      c.el.classList.toggle('box-right', inside && ci === box.track + 7);
    }
  }
  // What a grid controller shows: the columns and scenes, and each slot's state.
  function gridCells() {
    const ses = session();
    const cols = columns().map((t) => t.lane);
    const cell = (lane, id) => {
      const s = st.get(lane);
      if (recs.get(lane)?.scene === id) return { state: 'recording' };
      if (s?.playing?.scene === id) return { state: 'playing' };
      if (s?.queued?.scene === id && !s.queued.auto) return { state: 'queued' };
      const t = ownerOf(lane);
      const filled = t?.group ? children(lane).some((l) => ses.slots[l]?.[id]) : ses.slots[lane]?.[id];
      if (filled) return { state: 'full', color: t.color };
      return { state: canRecord(lane) ? 'armed' : 'empty' };
    };
    const scene = (id) => {
      const lanes = cols.filter((l) => st.get(l)?.playing?.scene === id);
      if (lanes.length) return 'playing';
      if (cols.some((l) => st.get(l)?.queued?.scene === id && !st.get(l).queued.auto)) return 'queued';
      return 'scene';
    };
    return { cols, scenes: ses.scenes.map((s) => s.id), cell, scene };
  }

  function paintSelection() {
    const id = sceneId(sel.scene);
    for (const c of cells.values()) c.el.classList.toggle('sel', sel.col === 'track' && c.lane === sel.lane && c.scene === id);
    for (const [sid, b] of sceneButtons) b.parentElement.classList.toggle('sel', sel.col === 'scene' && sid === id);
  }

  // What plays, waits and is stopped, each frame (only what changed is touched).
  const shown = new Map(); // element → its class state, to touch the DOM only on change
  const setClass = (el, cls, on) => { const k = `${cls}`; const m = shown.get(el) || {}; if (m[k] !== on) { m[k] = on; shown.set(el, m); el.classList.toggle(cls, on); } };
  function paint(force = false) {
    if (force) shown.clear();
    backBtn.classList.toggle('lit', anyActive(st));
    recBtn.classList.toggle('on', recs.size > 0);
    arrBtn.classList.toggle('on', !!arr);
    if (quantEl && document.activeElement !== quantEl && quantEl.value !== session().quant) quantEl.value = session().quant;
    if (!open) return;
    const p = pos();
    const playingScenes = new Set(), queuedScenes = new Set();
    for (const c of cells.values()) {
      const s = st.get(c.lane);
      const isPlaying = s?.playing?.scene === c.scene;
      // A follow action or a repeat waiting is not shown as waiting: the clip just plays on.
      const isQueued = s?.queued?.scene === c.scene && !s.queued.auto;
      setClass(c.el, 'playing', !!isPlaying);
      setClass(c.el, 'queued', !!isQueued);
      // Empty slots of armed tracks are record buttons; one recording glows red.
      if (!c.filled) {
        const armed = canRecord(c.lane);
        setClass(c.el, 'armed', armed);
        const r = recs.get(c.lane);
        const mine = r?.scene === c.scene;
        setClass(c.el, 'recording', !!mine && p >= r.at);
        setClass(c.el, 'rec-queued', !!mine && p < r.at);
        const txt = armed || mine ? '●' : '■';
        if (c.go.textContent !== txt) c.go.textContent = txt;
        if (mine && p >= r.at) {
          // How far into the bar it has got (its own loop isn't known until it ends), or
          // into its pass.
          const g = r.pass || (r.end != null && !r.pass ? r.end - r.at : 0) || gridFrames(globalQuant(), tempo(), r.at) || gridFrames('1', tempo(), r.at);
          const t = `scaleX(${(((p - r.at) % g) / g).toFixed(4)})`;
          if (c.bar.style.transform !== t) c.bar.style.transform = t;
        }
        const label = mine && r.pass && p >= r.at ? `Take ${Math.floor((p - r.at) / r.pass) + 1}` : '';
        if (c.name.textContent !== label) c.name.textContent = label;
      }
      if (isPlaying) {
        playingScenes.add(c.scene);
        const ph = ui.playing ? phaseOfPlaying(s.playing, p) : 0;
        const t = `scaleX(${(ph ?? 0).toFixed(4)})`;
        if (c.bar.style.transform !== t) c.bar.style.transform = t;
      }
      if (isQueued) queuedScenes.add(c.scene);
    }
    // Groups light with their tracks.
    for (const t of columns()) {
      if (!t.group) continue;
      for (const l of children(t.lane)) {
        const s = st.get(l);
        for (const c of byLane.get(t.lane) || []) {
          if (s?.playing?.scene === c.scene) setClass(c.el, 'playing', true);
          if (s?.queued?.scene === c.scene && !s.queued.auto) setClass(c.el, 'queued', true);
        }
      }
    }
    for (const [lane, h] of heads) {
      const lanes = ui.tracks[lane]?.group ? children(lane) : [lane];
      const ss = lanes.map((l) => st.get(l)).filter(Boolean);
      const inSession = ss.some((s) => s.active || s.playing);
      const stoppedNow = inSession && !ss.some((s) => s.playing);
      setClass(h, 'in-session', inSession);
      setClass(h, 'stopped', stoppedNow);
      const recording = lanes.some((l) => recs.has(l));
      setClass(h, 'recording', recording);
      const text = recording ? 'Recording' : stoppedNow ? 'Stopped' : ss.some((s) => s.playing) ? 'Session' : '';
      const b = h.querySelector('.state');
      if (b.textContent !== text) b.textContent = text;
      const stop = stops.get(lane);
      if (stop) {
        setClass(stop, 'queued', ss.some((s) => s.queued && s.queued.scene == null));
        setClass(stop, 'live', ss.some((s) => s.playing || s.queued));
      }
      for (const c of byLane.get(lane) || []) setClass(c.el, 'stopped', stoppedNow);
    }
    for (const [sid, b] of sceneButtons) {
      setClass(b, 'playing', playingScenes.has(sid));
      setClass(b, 'queued', queuedScenes.has(sid));
    }
  }

  // Each frame: requests due take over, jumps of the playhead are followed, held Repeat clips
  // go again, slot recordings that ended land, and it is drawn.
  // A scene's follow action comes due: the scene it picks is launched on that frame (asked a
  // little before, so it lands exactly), or every clip stops there.
  const FOLLOW_LEAD = 0.3 * RATE;
  function sceneFollowDue(p) {
    if (!sceneFollow) return;
    if (!ui.playing) { sceneFollow = null; return; }
    if (p < sceneFollow.due - FOLLOW_LEAD) return;
    const { scene, due } = sceneFollow;
    sceneFollow = null;
    const ses = session();
    const i = ses.scenes.findIndex((x) => x.id === scene);
    if (i < 0) return;
    const to = L.sceneFollowTarget(ses.scenes[i].follow, i, ses.scenes.length);
    if (to === -1) {
      const lanes = [...st].filter(([, x]) => x.playing || x.queued).map(([l]) => l);
      if (lanes.length) launch(lanes.map((lane) => ({ lane, scene: null, at: Math.max(due, p) })));
    } else if (to != null) launchScene(ses.scenes[to].id, Math.max(due, p));
  }

  function frame() {
    const p = pos();
    sceneFollowDue(p);
    const now = performance.now();
    if (ui.playing && last) {
      const expect = last.pos + ((now - last.time) / 1000) * RATE;
      if (Math.abs(p - expect) > 0.05 * RATE) { jump(st, p - expect, p); rejoin(Math.round(expect), p); }
    }
    last = ui.playing ? { pos: p, time: now } : null;
    if (song.roomId !== room) {
      room = song.roomId; st.clear(); recs.clear(); endEngineRecording(); arr = null; views.clear(); sceneTempo = null;
      // Another song: the engine's tables are emptied, then filled from it.
      for (const [lane, rows] of table) rows.forEach((r, i) => { if (r) engine.slot?.(lane, i, null); });
      table.clear();
      syncSlots();
    }
    advance(p);
    // Under a tempo map the slots waiting to be launched are made again, now and then, at the
    // tempo where the playhead is (the playing ones keep the tempo they launched at).
    if (ui.playing && now - lastRefresh > 1000 && !L.tempoMap(tempo()).steady) { lastRefresh = now; syncSlots({ skipBusy: true }); }
    if (recs.size) landRecordings();
    paint();
    if (open) { mixer?.frame(); takesUi.frame(); }
  }

  // Recording into the arrangement after a jump from `from` to `to`: each playing clip's piece
  // ends where the playhead left and a new one starts where it landed.
  function rejoin(from, to) {
    if (!arr) return;
    arr.segs.closeAll(from);
    for (const [lane, s] of st) if (s.playing) arr.segs.play(lane, { scene: s.playing.scene, slot: session().slots[lane]?.[s.playing.scene], base: loopStart(s.playing.at, s.playing.len, to) }, Math.round(to));
  }

  // The playhead was moved (a seek): waiting launches are quantised again from there and sent
  // again (the engine moved them with the playhead in the meantime; see session.rs). Slot
  // recordings stop: what they had is kept.
  function seeked() {
    const p = pos();
    const prev = last ? Math.round(last.pos + ((performance.now() - last.time) / 1000) * RATE) : p;
    const opts = { ...loopOpts(), quantOf: (lane, q) => quantOf(session().slots[lane]?.[q.scene], globalQuant()) };
    // The engine's own requests (follow actions, Repeat) keep their distance there by themselves.
    for (const r of seekTo(st, p, opts, prev)) {
      if (r.auto) continue;
      if (r.row != null && r.clip) sendLaunchSlot(r.lane, r.row, r.at, r.base ?? null);
      else sendLaunch(r.lane, r.clip, r.at);
    }
    if (ui.playing) rejoin(prev, p);
    if (recs.size) landRecordings(true, prev);
    last = ui.playing ? { pos: p, time: performance.now() } : null; // not a jump to follow again
    paint();
  }

  // ---- Pointer: drag a slot to another (Ctrl or Alt: a copy) ----

  function startSlotDrag(e, lane, i, scene, slot) {
    if (e.button !== 0 || e.target.closest('.go')) return;
    select(lane, i);
    if (!slot) return;
    const x0 = e.clientX, y0 = e.clientY;
    let over = null;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    el.onpointermove = (ev) => {
      if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < 4) return;
      root.classList.add('dragging');
      over = hover(ev.clientX, ev.clientY);
    };
    el.onpointerup = (ev) => {
      el.onpointermove = el.onpointerup = null;
      root.classList.remove('dragging');
      hover(null);
      if (!over || (over.lane === lane && over.scene === scene)) return;
      const copy = ev.ctrlKey || ev.metaKey || ev.altKey;
      const to = over;
      command(copy ? 'Copy slot' : 'Move slot', { cmd: 'copySlot', from: { lane, scene }, to, move: !copy }).then((made) => {
        if (!made) toast('That track takes the other kind of clip');
        else select(to.lane, session().scenes.findIndex((s) => s.id === to.scene));
      });
    };
  }

  // The slot under a point (highlighted), or null; hover(null) clears it.
  let hot = null;
  function hover(x, y) {
    const el = x == null || !open ? null : document.elementFromPoint(x, y)?.closest?.('.slot:not(.group)');
    if (hot && hot !== el) hot.classList.remove('drop');
    hot = el && root.contains(el) ? el : null;
    hot?.classList.add('drop');
    return hot ? { lane: Number(hot.dataset.lane), scene: hot.dataset.scene } : null;
  }

  // ---- Keys ----

  function key(e) {
    if (!open || !focused) return false;
    const k = e.key;
    const ctrl = e.ctrlKey || e.metaKey;
    const cols = columns();
    const ci = Math.max(0, cols.findIndex((t) => t.lane === sel.lane));
    const scenes = session().scenes;
    if (!ctrl && !e.altKey && k.startsWith('Arrow')) {
      if (k === 'ArrowUp') select(sel.lane, Math.max(0, sel.scene - 1), sel.col);
      else if (k === 'ArrowDown') select(sel.lane, Math.min(scenes.length - 1, sel.scene + 1), sel.col);
      else if (k === 'ArrowLeft') select(sel.col === 'scene' ? cols.at(-1)?.lane ?? 0 : cols[Math.max(0, ci - 1)].lane, sel.scene);
      else if (k === 'ArrowRight') {
        if (sel.col === 'scene') return true;
        if (ci >= cols.length - 1) select(sel.lane, sel.scene, 'scene');
        else select(cols[ci + 1].lane, sel.scene);
      }
      return true;
    }
    if (k === 'Enter' && !ctrl && !e.altKey) {
      if (e.repeat) return true; // held: Gate and Repeat go on until it is let go
      const id = sceneId(sel.scene);
      if (sel.col === 'scene' || e.shiftKey) launchScene(id);
      else press(sel.lane, id, 'key');
      return true;
    }
    if (k === '0' && !ctrl && !e.altKey) {
      if (sel.col === 'scene') stopAllClips();
      else stopTrack(sel.lane);
      return true;
    }
    if ((k === 'Delete' || k === 'Backspace') && !ctrl) {
      if (sel.col === 'scene') { deleteScene(); return true; }
      const s = selectedSlot();
      if (s?.slot) clear(s.lane, s.scene);
      else stopTrack(sel.lane);
      return true;
    }
    if (ctrl && !e.shiftKey && k.toLowerCase() === 'd') { duplicateScene(); return true; }
    if (ctrl && !e.shiftKey && k.toLowerCase() === 'i') { insertScene(); return true; }
    if (k === 'F2' || (ctrl && !e.shiftKey && k.toLowerCase() === 'r')) { renameScene(); return true; }
    if (ctrl && !e.shiftKey && k.toLowerCase() === 'c') {
      const s = selectedSlot();
      if (!s?.slot) return false;
      clipboard = { lane: s.lane, scene: s.scene };
      toast('Copied the clip');
      return true;
    }
    if (ctrl && !e.shiftKey && k.toLowerCase() === 'v' && clipboard) {
      const s = selectedSlot();
      if (!s) return false;
      command('Paste slot', { cmd: 'copySlot', from: clipboard, to: { lane: s.lane, scene: s.scene } }).then((made) => { if (!made) toast('That track takes the other kind of clip'); });
      return true;
    }
    return false;
  }

  // A key let go: Enter ends a Gate or Repeat it holds.
  function keyUp(e) {
    if (e.key !== 'Enter' || !held.has('key')) return false;
    release('key');
    return true;
  }

  // ---- The clip properties panel: the selected slot's launch, follow and loop settings, or
  // the selected scene's tempo and meter ----

  function renderProps() {
    if (!open) return;
    const ses = session();
    const t = tempo();
    const id = sceneId(sel.scene);
    const sc = ses.scenes[sel.scene];
    const slot = sel.col === 'track' && id ? ses.slots[sel.lane]?.[id] || null : null;
    const track = ownerOf(sel.lane);
    const key = JSON.stringify([sel.col, sel.lane, id, slot, sel.col === 'scene' ? sc : null, ses.scenes.map((x) => [x.id, x.name]), t, track?.name, track?.color, canRecord(sel.lane)]);
    if (key === propsKey) return;
    propsKey = key;
    takesUi.hide();
    const focusedKey = props.contains(document.activeElement) ? document.activeElement.dataset.k : null;
    const opt = (list, names, v) => list.map((x) => `<option value="${x}"${x === v ? ' selected' : ''}>${names[x] ?? x}</option>`).join('');
    const sceneOpts = (v) => `<option value="">Scene…</option>${ses.scenes.map((x, i) => `<option value="${x.id}"${x.id === v ? ' selected' : ''}>${esc(x.name || String(i + 1))}</option>`).join('')}`;
    const sf = L.sceneFollowOf(sc?.follow);
    if (sel.col === 'scene' && sc) {
      props.innerHTML = `<div class="pp-title"><b>Scene ${esc(sc.name || String(sel.scene + 1))}</b><span>Launching it sets the song's tempo and meter when they are set here (empty: unchanged)</span></div>
        <div class="pp-group"><span class="pp-label">Tempo</span><label class="pp-field"><input data-k="bpm" type="number" min="20" max="999" step="0.01" placeholder="${t.bpm}" value="${sc.bpm ?? ''}"> bpm</label>
        <span class="pp-label">Meter</span><label class="pp-field"><input data-k="beats" class="meter" title="The scene's time signature: 7/8, 3/4…" placeholder="${L.meterText(t)}" value="${sc.beats != null ? L.meterText(sc) : ''}"></label></div>
        <div class="pp-group${sf.on ? '' : ' off'}"><label class="pp-check pp-label" title="The scene's follow action: after its time, launch another scene by the chances of A and B"><input data-k="fon" type="checkbox"${sf.on ? ' checked' : ''}> Follow</label>
          <label class="pp-field" title="Bars.beats.sixteenths after the scene launches"><input data-k="ftime" class="bbs" value="${fmtBBS(sf.time, L.barQuarters(t))}"></label>
          <span class="pp-sub">A</span><select data-k="fa">${opt(L.SCENE_FOLLOWS, FOLLOW_NAMES, sf.a)}</select><label class="pp-field" title="Chance of A"><input data-k="fca" type="number" min="0" max="100" step="1" value="${sf.chanceA}">%</label>
          <span class="pp-sub">B</span><select data-k="fb">${opt(L.SCENE_FOLLOWS, FOLLOW_NAMES, sf.b)}</select><label class="pp-field" title="Chance of B"><input data-k="fcb" type="number" min="0" max="100" step="1" value="${sf.chanceB}">%</label></div>`;
      const set = (k) => (e) => { const v = e.target.value.trim(); command('Scene tempo', { cmd: 'setSceneTempo', id: sc.id, changes: { [k]: v === '' ? null : Number(v) } }); };
      props.querySelector('[data-k=bpm]').onchange = set('bpm');
      props.querySelector('[data-k=beats]').onchange = (e) => {
        const v = e.target.value.trim(), m = L.parseMeter(v);
        if (v === '') command('Scene tempo', { cmd: 'setSceneTempo', id: sc.id, changes: { beats: null } });
        else if (m) command('Scene tempo', { cmd: 'setSceneTempo', id: sc.id, changes: m });
        else { propsKey = ''; renderProps(); }
      };
      const follow = (changes) => command('Scene follow action', { cmd: 'setSceneFollow', id: sc.id, changes });
      const q = (k) => props.querySelector(`[data-k=${k}]`);
      q('fon').onchange = () => follow({ on: q('fon').checked });
      q('ftime').onchange = () => { const b = parseBBS(q('ftime').value, L.barQuarters(t)); if (b > 0) follow({ time: b }); else renderProps(); };
      q('fa').onchange = () => follow({ a: q('fa').value });
      q('fb').onchange = () => follow({ b: q('fb').value });
      q('fca').onchange = () => follow({ chanceA: Number(q('fca').value) });
      q('fcb').onchange = () => follow({ chanceB: Number(q('fcb').value) });
    } else if (!slot) {
      const rec = canRecord(sel.lane) ? 'Press ● to record into it (it starts and ends on the global quantisation, then loops)' : track?.group ? 'A group\'s slots launch its tracks\' clips' : track?.ret ? 'Double-click for an envelope clip: it moves this return\'s devices and mixer while it plays' : 'Drag a clip here from the arrangement, double-click for a MIDI clip (instrument tracks), or arm the track (A) to record into it';
      props.innerHTML = `<div class="pp-title"><b>${esc(track?.name || 'Track')} · empty slot</b><span>${rec}</span></div>`;
    } else {
      const l = slot.launch, f = slot.follow;
      const after = f.linked ? `<label class="pp-field" title="After this many times round its loop"><input data-k="times" type="number" min="1" max="999" step="1" value="${f.times}"> × loop</label>`
        : `<label class="pp-field" title="Bars.beats.sixteenths after it starts"><input data-k="time" class="bbs" value="${fmtBBS(f.time, L.barQuarters(t))}"></label>`;
      const action = (w) => `<select data-k="${w}">${opt(L.FOLLOW_ACTIONS, FOLLOW_NAMES, f[w])}</select>${f[w] === 'jump' ? `<select data-k="jump${w.toUpperCase()}">${sceneOpts(f[`jump${w.toUpperCase()}`])}</select>` : ''}<label class="pp-field" title="Chance"><input data-k="chance${w.toUpperCase()}" type="number" min="0" max="100" step="1" value="${f[`chance${w.toUpperCase()}`]}">%</label>`;
      props.innerHTML = `<div class="pp-title"><i class="sw" style="--c:${track?.color || '#888'}"></i><input data-k="name" class="pp-name" value="${esc(slot.name)}" spellcheck="false" aria-label="Clip name"><span>${slot.kind === 'midi' ? `MIDI · ${slot.notes.length} notes` : slot.kind === 'env' ? 'Envelope clip' : 'Audio'}</span></div>
        <div class="pp-group"><span class="pp-label">Launch</span>
          <select data-k="mode" title="Launch mode">${opt(L.LAUNCH_MODES, MODE_NAMES, l.mode)}</select>
          <select data-k="quant" title="Launch quantisation">${opt(['global', ...L.LAUNCH_QUANTS], { global: `Global (${QUANT_NAMES[ses.quant]})`, ...QUANT_NAMES }, l.quant)}</select>
          <label class="pp-check" title="Legato: carry on from where the clip it takes over has got to"><input data-k="legato" type="checkbox"${l.legato ? ' checked' : ''}> Legato</label>
          <label class="pp-field" title="Velocity: how much a launch's velocity changes its level"><span>Vel</span><input data-k="velocity" type="range" min="0" max="100" step="1" value="${Math.round(l.velocity * 100)}"></label></div>
        <div class="pp-group${f.on ? '' : ' off'}"><label class="pp-check pp-label" title="Follow action on or off"><input data-k="on" type="checkbox"${f.on ? ' checked' : ''}> Follow</label>
          <select data-k="linked" title="Linked: after the clip's own length; Unlinked: after a time of its own">${opt(['linked', 'unlinked'], { linked: 'Linked', unlinked: 'Unlinked' }, f.linked ? 'linked' : 'unlinked')}</select>${after}
          <span class="pp-sub">A</span>${action('a')}<span class="pp-sub">B</span>${action('b')}</div>
        <div class="pp-group"><span class="pp-label">Loop</span><label class="pp-field" title="Loop length: bars.beats.sixteenths"><input data-k="loop" class="bbs" value="${fmtBBS(slot.loop, L.barQuarters(t))}"></label>
          ${slot.kind === 'audio' ? `<label class="pp-field" title="Clip gain"><span>Gain</span><input data-k="gain" type="number" min="-70" max="12" step="0.5" value="${(20 * Math.log10(Math.max(1e-4, slot.gain))).toFixed(1)}"> dB</label>` : ''}
          ${slot.kind === 'midi' ? `<select data-k="groove" title="Groove: from the groove pool, applied as the clip plays (the notes stay where they are)">${((gs) => opt(['', ...gs.map((g) => g.id)], { '': 'No groove', ...Object.fromEntries(gs.map((g) => [g.id, g.name])) }, slot.groove || ''))(grooveList(song.room?.groove).grooves)}</select>` : ''}
          <button class="ghost small" data-k="env" title="Clip envelopes: ${slot.kind === 'midi' ? 'device parameters, volume, pan and sends' : 'volume, pan and device parameters'} that loop with the clip (Alt+E)">Envelopes${Object.keys(slot.envelopes || {}).length ? ` · ${Object.keys(slot.envelopes).length}${slot.envLoop ? ' unlinked' : ''}` : ''}</button></div>`;
      const lane = sel.lane, scene = id;
      const upd = (label, changes) => command(label, { cmd: 'updateSlot', lane, scene, changes });
      const on = (k, fn) => { const el = props.querySelector(`[data-k=${k}]`); if (el) el.onchange = () => fn(el); };
      on('name', (el) => upd('Rename clip', { name: el.value.trim() || slot.name }));
      on('mode', (el) => upd('Launch mode', { launch: { mode: el.value } }));
      on('quant', (el) => upd('Launch quantisation', { launch: { quant: el.value } }));
      on('legato', (el) => upd('Legato', { launch: { legato: el.checked } }));
      on('velocity', (el) => upd('Launch velocity', { launch: { velocity: Number(el.value) / 100 } }));
      on('on', (el) => upd('Follow action', { follow: { on: el.checked } }));
      on('linked', (el) => upd('Follow action', { follow: { linked: el.value === 'linked' } }));
      on('times', (el) => upd('Follow action', { follow: { times: Number(el.value) } }));
      on('time', (el) => { const b = parseBBS(el.value, L.barQuarters(t)); if (b != null) upd('Follow action', { follow: { time: b } }); else { propsKey = ''; renderProps(); } });
      for (const w of ['a', 'b']) {
        const W = w.toUpperCase();
        on(w, (el) => upd('Follow action', { follow: { [w]: el.value } }));
        on(`jump${W}`, (el) => upd('Follow action', { follow: { [`jump${W}`]: el.value || null } }));
        on(`chance${W}`, (el) => upd('Follow action', { follow: { [`chance${W}`]: Number(el.value) } }));
      }
      on('loop', (el) => { const b = parseBBS(el.value, L.barQuarters(t)); if (b != null && b > 0) upd('Loop length', { loop: b }); else { propsKey = ''; renderProps(); } });
      on('gain', (el) => upd('Clip gain', { gain: 10 ** (Number(el.value) / 20) }));
      on('groove', (el) => upd(el.value ? 'Groove' : 'No groove', { groove: el.value }));
      const envBtn = props.querySelector('[data-k=env]');
      if (envBtn) envBtn.onclick = () => openEnv(`slot:${lane}:${scene}`);
      // Loop recording's takes: lanes to comp from.
      if (slot.takes) takesUi.show(props, { lane, scene, slot, color: track?.color || '#888' });
    }
    if (focusedKey) props.querySelector(`[data-k="${focusedKey}"]`)?.focus();
  }

  function setOpen(on = !open) {
    open = on;
    focused = on;
    root.hidden = !on;
    document.body.classList.toggle('session-open', on);
    if (on) render();
  }

  return {
    get open() { return open; },
    get focused() { return focused; },
    blur() { focused = false; },
    focus() { focused = true; },
    setOpen,
    render: () => { render(); follow(); },
    frame,
    key,
    keyUp,
    sessionRecord,
    toggleArrangementRecord,
    captureInto,
    clipTarget,
    get recording() { return recs.size > 0; },
    get arrangementRecording() { return !!arr; },
    recordings: recs,
    press,
    release,
    stopped,
    seeked,
    hover,
    dropClip,
    launchScene: () => launchScene(sceneId(sel.scene)),
    // A slot or a scene by id (MIDI mapping): as clicking its ▶.
    launchSlotOf: (lane, scene) => (session().slots[lane]?.[scene] || ownerOf(lane)?.group ? launchSlot(lane, scene) : stopTrack(lane)),
    launchSceneOf: (scene) => launchScene(scene),
    // A controller's track buttons (surface.js): a track's clip stopped, a slot cleared or
    // selected without launching it, by lane and scene id.
    stopTrackOf: (lane) => stopTrack(lane),
    clearSlotOf: (lane, scene) => clear(lane, scene),
    selectSlotOf: (lane, scene) => { const i = session().scenes.findIndex((s) => s.id === scene); if (i >= 0) select(lane, i); },
    insertScene,
    setBox,
    gridCells,
    get box() { return box; },
    stopAllClips,
    backToArrangement,
    // Loop recording's takes (slottakes-ui.js), by slot.
    compSlot,
    auditionTake,
    consolidateComp,
    compToArrangement,
    get auditioning() { return audition; },
    get recLength() { return { bars: recBars(), takes: takesEl.checked }; },
    setRecLength(bars, takes = takesEl.checked) { lenEl.value = String(bars); takesEl.checked = !!takes; keepPref('session-rec-bars', lenEl.value); keepPref('session-rec-takes', takes ? '1' : '0'); paint(); },
    state: st,
    sel,
  };
}

const fmtBeats = (b, tempo) => {
  const q = L.barQuarters(tempo), bars = Math.floor(b / q + 1e-9), rest = b - bars * q;
  return `${bars ? `${bars} bar${bars === 1 ? '' : 's'}` : ''}${bars && rest ? ' ' : ''}${rest ? `${+rest.toFixed(2)} beat${rest === 1 ? '' : 's'}` : ''}` || '0 beats';
};

const esc = (x) => String(x).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

// Beats as Ableton writes a length: bars.beats.sixteenths, with `bpb` beats to a bar.
export function fmtBBS(b, bpb) {
  const s = Math.round(b * 4);
  const bars = Math.floor(s / (bpb * 4));
  const beats = Math.floor((s - bars * bpb * 4) / 4);
  return `${bars}.${beats}.${s % 4}`;
}

// Bars.beats.sixteenths (any of them can be left off: "2" is two bars) back to beats, or null.
export function parseBBS(text, bpb) {
  const m = String(text).trim().match(/^(\d+)(?:\.(\d+))?(?:\.(\d+))?$/);
  if (!m) return null;
  return Number(m[1]) * bpb + Number(m[2] || 0) + Number(m[3] || 0) / 4;
}
