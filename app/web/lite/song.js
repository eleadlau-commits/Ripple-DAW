// The open song: the shared format (core/), the audio it uses, undo, and keeping the engine in
// step with it. The song itself is held in Rust (ripple-song, as ripple_song.wasm: opening,
// saving, commands and exact undo); `world` is the page's copy of it (songstore.js, docs/song.md
// phase 2). Every change goes through change() (an edit in JS, handed to Rust) or command() (a
// Rust command), one undo step each, and then re-syncs the engine by comparing what it holds
// with what the song says.

import * as M from '../../../core/model.js';
import * as L from '../../../core/lite.js';
import { fromBase64, toBase64, fileName } from '../../../core/bundle.js';
import { RATE, relaneLane } from './engine.js';
import { MessageRecorder } from './native.js';
import { wavFloat32, same } from './wav.js';
import { splitPasses } from './takes.js';
import { parseWav } from './wavetables.js';
import { changedRegion, splice } from './warp.js';
import * as A from '../../../core/arrange.js';
import { araLanes, araTracks } from './ara.js';
import { pdJobOf } from './pd-web.js';
import { runsInApp } from './sandbox-mode.js';
import { songLib } from '../../../core/song-lib.js';
import { SongStore } from './songstore.js';
import { deviceSchema, deviceHook } from '../../../core/song-devices.js';
import * as G from '../../../core/groove.js';

// The device commands ask the page's device registry what each kind holds (core/song-devices.js).
songLib.useDevices(deviceSchema(), deviceHook);
G.useGrooveMaths(songLib); // the groove pool's arithmetic (core/groove.js)
const NO_POOL = Object.freeze({});
// The groove pool as saved (room.groove): what Rust applies grooves from.
const poolOf = (room) => room?.groove || NO_POOL;

// A new track as the engine plays it (Song.goneLanes), made once.
let plainTrack = null;

// Reads what a page draws and the engine is sent of a song (throws where it can't).
function readable(world, roomId) {
  const room = M.roomOf(world, roomId);
  const tempo = L.tempoOf(room);
  L.tracksOf(world, roomId);
  L.returnsOf(room);
  L.clipsOf(world, roomId);
  L.midiViewsOf(world, roomId, tempo, poolOf(room));
  L.sessionOf(room);
  M.mediaOf(world, roomId);
}

// How often a throttled live change redraws the page (Song.live).
const LIVE_EMIT_MS = 50;

const UNDO_LIMIT = 200;
// The fields ripple-song's setReturn and setMaster take (cmd/returns.rs RETURN_KEYS,
// MASTER_KEYS); a return's or the master's devices go through the device commands.
const RETURN_KEYS = new Set(['name', 'color', 'gain', 'pan', 'mute', 'solo', 'sends', 'sendsPre', 'xfade', 'extOut', 'trackDelay', 'automation']);
const MASTER_KEYS = new Set(['gain', 'crossfader', 'automation']);
// The undo step an edit made outside any step becomes when it moved entries of a list
// (keepQuiet): a plug-in's settings read back, a render setting.
export const QUIET_STEP = 'Settings read back';

// How long the page may spend redrawing in one turn before a burst's redraws wait (Song.emit).
const EMIT_BUDGET_MS = 50;

// A sync of everything (Song.sync with no scope).
const SYNC_ALL = Object.freeze({ room: true, ids: new Set() });

// A MIDI clip's controller steps (core/lite.js controlSteps, seconds) as the engine takes them.
const controlFrames = (steps) => (steps || []).map(([t, kind, number, value]) => [Math.round(t * RATE), kind, number, value]);

// A waveform overview: peak level per slice, at most 4096 slices per take.
export function peaksOf(buffer, perSecond = 200, most = 4096) {
  const n = Math.max(1, Math.min(most, Math.ceil(buffer.duration * perSecond)));
  const chans = Array.from({ length: buffer.numberOfChannels }, (_, c) => buffer.getChannelData(c));
  const len = chans[0].length;
  const out = new Float32Array(n);
  let top = 0;
  for (let i = 0; i < n; i++) {
    const a = Math.floor((i * len) / n), b = Math.max(a + 1, Math.floor(((i + 1) * len) / n));
    let p = 0;
    for (const ch of chans) for (let j = a; j < b && j < len; j++) { const v = Math.abs(ch[j]); if (v > p) p = v; }
    out[i] = p;
    if (p > top) top = p;
  }
  if (top > 0) for (let i = 0; i < n; i++) out[i] = Math.min(1, out[i] / top);
  return out;
}

// Whether a clip plays a render of its recording (warped, and not one to one, or transposed).
export function needsRender(c) {
  if (!c.warp?.on || !c.map) return false;
  if (transposeOf(c.warp)) return true;
  const m = c.map;
  if (m.length !== 2) return true;
  return Math.abs((m[1][1] - m[0][1]) / (m[1][0] - m[0][0]) - 1) > 1e-6 || Math.abs(m[0][1] - m[0][0]) > 1e-6;
}

// A warped clip's transposition in semitones, in the modes that have one (Beats, Complex,
// Complex Pro, Texture; Tones and Re-Pitch play at their own pitch).
export function transposeOf(w) {
  const mode = L.warpMode(w);
  return mode === 'beats' || mode === 'complex' || mode === 'complexpro' || mode === 'texture' ? w.transpose || 0 : 0;
}

// How a warped clip sounds as the engine takes it (stretch.rs Sound): `envelope` 0..1 (Beats'
// envelope; Texture's grain size), `transpose` (semitones) and `formants` 0..1 (Complex Pro's
// formants; Texture's flux).
export function warpSound(w) {
  const texture = L.warpMode(w) === 'texture';
  return {
    envelope: (texture ? w.grain ?? 40 : w.envelope ?? 100) / 100,
    transpose: transposeOf(w),
    formants: (texture ? w.flux ?? 0 : w.formants ?? 100) / 100,
  };
}

// The cuts a Beats clip slices at (frames): the hits, and its warp markers; with no hits at
// all, every sixteenth of the recording's own tempo (up to `frames`). Other modes: the hits
// (Complex starts its phases afresh there).
export function warpMarks(c, hits, frames) {
  const marks = [...(hits || [])];
  if (L.warpMode(c.warp) !== 'beats') return marks;
  for (const m of c.warp.markers || []) marks.push(Math.round(m.s * RATE));
  if (!marks.length) for (let f = 0, step = (15 / c.warp.bpm) * RATE; f < frames; f += step) marks.push(Math.round(f));
  return [...new Set(marks)].sort((x, y) => x - y);
}

// The song's tempo as the engine takes it all at once (engine.js timing).
export function timingMessage(tempo) {
  const tm = tempoMapMessage(tempo);
  return { bpm: tempo.bpm, beats: tempo.beats, unit: L.meterUnit(tempo.unit), offset: tm.offset, points: tm.points, meters: tm.meters };
}

// What the engine plays for each audio clip: its place, trim and fades with its crossfades
// (core/arrange.js crossfaded), equal-power where it crossfades, and its clip envelopes in
// frames from where the engine's clip starts. [{ c, start, offset, len, gain, fadeIn, fadeOut,
// powerIn?, powerOut?, gainEnv?, panEnv? }], times in frames.
export function engineClips(clips, tempo = null) {
  const xf = A.crossfaded(clips);
  return clips.filter((c) => !c.midi).map((c) => {
    const e = xf.get(c.id) || c;
    const f = (x) => Math.round(x * RATE);
    const out = { c, start: f(e.at), offset: f(e.offset), len: f(e.len), gain: c.gain, fadeIn: f(e.fadeIn), fadeOut: f(e.fadeOut) };
    Object.defineProperty(out, 'seconds', { value: [e.at, e.len] }); // where it plays (s), not sent
    if (e.powerIn) out.powerIn = true;
    if (e.powerOut) out.powerOut = true;
    const loop = tempo && c.envLoop ? A.envLoopSeconds(c, tempo) : 0; // unlinked: loops on its own
    const g = A.clipEnvelopeFrames(c, 'gain', RATE, c.at - e.at, loop), p = A.clipEnvelopeFrames(c, 'pan', RATE, c.at - e.at, loop);
    if (g) out.gainEnv = g;
    if (p) out.panEnv = p;
    return out;
  });
}

// How the engine plays a warped clip (engine.js addClip's warp), or null for one that isn't:
// every mode is warped in the engine as it plays, from the recording, placed by beats (so a
// tempo change is heard at once, with nothing rendered again): the song beat of the
// recording's first frame, where the clip plays in beats, its warp markers as (beat, frame of
// the recording), and (Beats, Complex) its hits `marks` (frames) with its envelope,
// transposition and formants. `offline` (an export): Beats, Complex and Complex Pro play the
// page's render from the warp worker instead (mode 4). `e`: its engineClips entry.
const MODE_CODES = { beats: 0, tones: 1, complex: 2, repitch: 3, complexpro: 6, texture: 7 };
export function warpOf(c, e, tempo, { marks = null, offline = false } = {}) {
  if (!c.warp?.on || !c.map) return null;
  const mode = L.warpMode(c.warp);
  const spectral = mode !== 'tones' && mode !== 'repitch';
  if (spectral && offline) return { mode: 4 };
  const w = c.warp;
  const tm = L.tempoMap(tempo);
  const end = L.warpBeat(w, c.raw);
  const beats = [...new Set([0, ...(w.markers || []).map((m) => m.b), end])].filter(Number.isFinite).sort((a, b) => a - b);
  // Rounded, so the same clip under another tempo (its beats kept) asks for nothing new.
  const r = (x) => Math.round(x * 1e5) / 1e5;
  const [at, len] = e.seconds || [e.start / RATE, e.len / RATE];
  const out = {
    mode: MODE_CODES[mode] ?? 1,
    beat0: r(c.beat0),
    from: r(L.beatAt(tm, at)),
    to: r(L.beatAt(tm, at + len)),
    points: beats.map((b) => [r(b), Math.round(L.warpSecond(w, b) * RATE * 100) / 100]),
  };
  if (spectral) {
    out.marks = marks ? Array.from(marks) : [];
    Object.assign(out, warpSound(w));
  }
  return out;
}

// Whether two warps (warpOf) play the same in the engine: the same markers, mode, hits and
// sound, and places within a thousandth of a beat (what rounding seconds can move a clip by).
export function sameWarp(a, b) {
  if (!a || !b || a.mode !== b.mode || JSON.stringify(a.points) !== JSON.stringify(b.points)) return false;
  if (['envelope', 'transpose', 'formants'].some((k) => a[k] !== b[k])) return false;
  const [ma, mb] = [a.marks || [], b.marks || []];
  if (ma.length !== mb.length || ma.some((x, i) => x !== mb[i])) return false;
  return ['beat0', 'from', 'to'].every((k) => Math.abs((a[k] ?? 0) - (b[k] ?? 0)) < 1e-3);
}

// The tempo map as the engine takes it (engine.js tempoMap): nothing for one steady tempo.
export function tempoMapMessage(tempo) {
  const map = L.tempoMap(tempo);
  const offset = Math.round(tempo.startOffset * RATE);
  if (map.steady) return { points: [], meters: [], offset };
  const points = [[0, tempo.bpm, tempo.ramp ? 1 : 0], ...(tempo.points || []).map((p) => [p.b, p.bpm, p.ramp ? 1 : 0])];
  return { points, meters: map.sigs.map((m) => [m.bar, m.num, m.unit]), offset };
}

// A frozen track's recording as a clip the engine plays (song.playedAudioClips): warped by
// beats under the song's tempo now (core/lite.js frozenClipOf), so it follows tempo changes.
export const frozenClip = (lane, f, room = null) => L.frozenClipOf(lane, f, room);

// Recordings at least this long (seconds) get auto-warp markers when they come in.
export const AUTO_WARP_SECONDS = 30;

// A track's own automation targets (fader, pan, sends), worked out once.
let TRACK_TARGETS = null;

// What the engine holds of each lane's envelopes (song.autoPlaced): `${lane}:${param}` → its
// points (JSON), a Map that also counts its keys by lane, so a sync asks in O(1) whether a lane
// has any (a 500-track song's tracks mostly have none).
export class PlacedByLane extends Map {
  #lanes = new Map();
  static laneOf(key) { return Number(String(key).slice(0, String(key).indexOf(':'))); }
  set(key, v) {
    if (!super.has(key)) { const l = PlacedByLane.laneOf(key); this.#lanes.set(l, (this.#lanes.get(l) || 0) + 1); }
    return super.set(key, v);
  }
  delete(key) {
    if (!super.delete(key)) return false;
    const l = PlacedByLane.laneOf(key), n = this.#lanes.get(l) - 1;
    if (n > 0) this.#lanes.set(l, n);
    else this.#lanes.delete(l);
    return true;
  }
  clear() { this.#lanes.clear(); super.clear(); }
  // Whether any of `lane`'s envelopes are in the engine.
  hasLane(lane) { return this.#lanes.has(lane); }
}

export class Song {
  constructor(engine) {
    this.engine = engine;
    this.world = M.emptyWorld();
    this.roomId = null;
    this.files = {};
    this.audio = new Map(); // media id (or a warped render's key) → Promise<{ sample, peaks, seconds } | null>
    this.rendered = new Map(); // clip id → its last warped render { media, mode, env, pts, left, right }
    this.ready = new Map(); // a warped render's key → its audio, once made
    this.inflight = new Map(); // clip id → the key of its render being made (one at a time)
    this.rendering = new Set(); // clip ids whose render for the song as it is isn't ready yet
    this.hits = new Map(); // media id → Promise<Uint32Array> its hits, frames
    this.hitSeconds = new Map(); // media id → its hits in seconds once known (null while looked for)
    this.numbers = new Map(); // item id → the engine's clip number
    this.nextNumber = 1;
    this.placed = new Map(); // item id → { lane, key, at } as the engine holds it
    this.midiPlaced = new Map(); // MIDI clip id → { lane, key, at }
    this.pluginPlaced = new Map(); // `${lane}:${slot}` → `${path}|${cid}` as the engine holds it
    this.pluginErrors = new Map(); // `${lane}:${slot}` → why it couldn't load
    this.pluginEditors = new Set(); // `${lane}:${slot}` whose plug-in has its own window
    this.pluginBuses = new Map(); // W1: `${lane}:${slot}` → its sidechain input and extra outputs
    this.pluginCrashed = new Set(); // `${lane}:${slot}` whose sandbox crashed (bypassed until restarted)
    this.pdCrashed = new Set(); // isolated patches (hex numbers) whose process crashed (bypassed until restarted)
    this.pluginAra = new Map(); // `${lane}:${slot}` → the ARA factory its plug-in joined (ara.js)
    this.autoPlaced = new PlacedByLane(); // `${lane}:${param}` → its points as the engine holds them (JSON)
    this.plugAutoPlaced = new Map(); // `${lane}|plug:${slot}:${id}` → the same, for plug-ins
    this.routePlaced = new Map(); // lane → its output and sidechain as the engine holds them (JSON)
    // Whether a lane's envelope is kept from the engine for now (overridden by hand, or being
    // written over: autorec.js sets it).
    this.autoMuted = () => false;
    this.store = null; // the song in Rust and the page's copy (songstore.js)
    this.undos = []; // { label, relane? } for each of Rust's undo steps, in step with them
    this.redos = [];
    this.listeners = new Set();
    this.dirty = false;
  }

  // Takes a world's first room (made in JS: tests' random songs) as the song, as if opened.
  adopt(w) {
    const room = w.rooms[0];
    const text = JSON.stringify({ format: 'ripple/2', room, items: M.itemsIn(w, room.id), links: M.linksIn(w, room.id), comments: M.commentsIn(w, room.id), files: {} });
    this.useStore(new SongStore(songLib.open(text, Date.now())));
  }

  onChange(fn) { this.listeners.add(fn); return () => this.listeners.delete(fn); }
  // The page is redrawn from what the song is now (app.js), at once. In a burst of changes in
  // one turn of the page (a script, a controller's macro: thousands of edits, each its own
  // step), once the redraws have taken EMIT_BUDGET_MS of that turn the rest wait for one
  // redraw when it ends, so the burst costs what its edits cost, not a redraw each.
  emit() {
    if (this.emitHeld) { this.emitLate = true; return; }
    const t = performance.now();
    for (const fn of this.listeners) fn(this);
    if (!this.emitTurn) {
      this.emitTurn = true;
      this.emitSpent = 0;
      setTimeout(() => {
        this.emitTurn = false;
        this.emitHeld = false;
        if (this.emitLate) { this.emitLate = false; this.emit(); }
      }, 0);
    }
    this.emitSpent += performance.now() - t;
    if (this.emitSpent > EMIT_BUDGET_MS) this.emitHeld = true;
  }

  get room() { return M.roomOf(this.world, this.roomId); }
  // Every clip on the time scale, audio and MIDI (a MIDI clip has midi: true and its notes).
  clips() { return [...this.audioClips(), ...this.midiClips()]; }
  audioClips() { return this.roomId ? L.clipsOf(this.world, this.roomId) : []; }
  // Grooves from the pool move the notes as the clips play.
  midiClips() { return this.roomId ? L.midiViewsOf(this.world, this.roomId, this.tempo(), poolOf(this.room)) : []; }
  // A track with its MIDI effects as the engine's numbers (a following Scale takes its clips' key).
  // With devCtx, what its devices' numbers need: the clip scale a following Scale takes, and
  // which of their parameters are automated (an automated delay time leaves the tempo).
  withMidiFx(t) {
    const devCtx = this.devCtxOf(t);
    return { ...t, devCtx, ...(t.instrument ? { midifx: L.midiFxFloats(t, devCtx.clipScale) } : {}) };
  }
  // What a track's devices' numbers need (withMidiFx's devCtx). `scales`: every lane's clip
  // scale (core/lite.js clipScalesOf), when the caller worked them out once for every track.
  devCtxOf(t, scales = null) {
    const automated = new Map();
    for (const k of Object.keys(t.automation || {})) {
      const d = L.devOfKey(k);
      if (d) automated.set(d.id, (automated.get(d.id) || new Set()).add(d.field));
    }
    const clipScale = !t.instrument ? null : scales ? scales.get(t.lane) ?? null : L.clipScaleOf(this.world, this.roomId, t.lane);
    return { clipScale, automated };
  }
  tracks() { return this.roomId ? L.tracksOf(this.world, this.roomId) : []; }
  // The tracks as the engine plays them: a frozen one bypassed (its recording plays in place
  // of its clips, instrument and devices), and while a freeze renders (`freezing`, set on the
  // offline copy that renders it), that track at unity and nothing soloed. `active`: false for
  // the lanes the engine skips whole (core/lite.js restingLanes: deactivated tracks and groups'
  // tracks, a frozen group's tracks; not those of a group being frozen).
  engineTracks() {
    const tracks = this.tracks();
    const resting = L.restingLanes(tracks, this.freezing);
    return tracks.map((t) => {
      const active = !resting.has(t.lane);
      if (this.freezing == null) return L.engineActive(L.frozenTrack(t), active);
      // (Its Track Delay stays out of the recording: the frozen track plays it through its delay.)
      const r = t.lane === this.freezing ? { ...L.freezeRenderTrack(t), trackDelay: 0 } : L.frozenTrack(t);
      const automation = t.lane === this.freezing ? Object.fromEntries(Object.entries(r.automation).filter(([k]) => k !== 'gain' && k !== 'pan')) : r.automation;
      return { ...r, solo: false, automation, active };
    });
  }
  // Plain tracks (as a new track is) for the lanes past the song's tracks that the last sync
  // still sent a track to; from now on the engine holds as many as the song has.
  // `count`: the song's tracks, when the caller has them (normalising them all again costs a
  // 500-track song a millisecond).
  goneLanes(count = this.tracks().length) {
    const was = this.lanesSynced ?? 0;
    this.lanesSynced = count;
    if (was <= count) return [];
    plainTrack ||= (() => { const w = M.emptyWorld(); const r = M.makeRoom(w, { title: '' }); return L.engineActive(L.frozenTrack(L.tracksOf(w, r.id)[0]), true); })();
    return Array.from({ length: was - count }, (_, i) => ({ ...plainTrack, lane: count + i }));
  }
  // The lanes frozen now, with their recordings.
  // (Read from the saved tracks, without normalising them all: a sync asks for it twice.)
  frozenLanes() { return this.roomId ? L.frozenLanesOf(this.world, this.roomId) : new Map(); }
  // The audio clips the engine plays: a frozen track's (or group's) recording in place of its
  // own clips (and a frozen group's tracks').
  playedAudioClips() {
    const frozen = this.frozenLanes();
    const clips = this.audioClips();
    if (!frozen.size) return clips;
    const room = this.room;
    const away = this.roomId ? L.frozenAway(this.world, this.roomId) : new Set();
    return [...clips.filter((c) => !away.has(c.lane)), ...[...frozen].filter(([, f]) => f.media).map(([lane, f]) => frozenClip(lane, f, room))];
  }
  // The MIDI clips the engine plays (none of a frozen track's, or a frozen group's tracks').
  playedMidiClips() {
    const frozen = this.frozenLanes();
    const clips = this.midiClips();
    if (!frozen.size) return clips;
    const away = L.frozenAway(this.world, this.roomId);
    return clips.filter((c) => !away.has(c.lane));
  }
  // What a track's automation moves in the engine: { key, param } for its fader, pan and sends,
  // and for each device parameter that has an envelope (its own, or a MIDI clip's), by the
  // device's slot (engine.unitParam). The engine must have the devices first (engine.fx).
  autoTargets(t, clips = []) {
    const out = (TRACK_TARGETS ||= L.AUTOMATABLE.filter((a) => !a.device).map((a) => ({ key: a.key, param: a.param })).map(Object.freeze)).slice();
    const keys = new Set([...Object.keys(t.automation || {}), ...clips.flatMap((c) => Object.keys(c.envelopes || {}))]);
    for (const k of keys) {
      const d = L.devOfKey(k);
      const param = d && this.engine.unitParam?.(t.lane, d.id, d.field);
      if (param != null) out.push({ key: k, param });
    }
    return out;
  }
  // What a return's or the master's automation moves: as a track's, but the master has no pan
  // or sends.
  ownerTargets(o) {
    return this.autoTargets(o).filter(({ key }) => !o.master || L.isMasterKey(key));
  }
  // Takes off the device envelopes placed on `lane` that aren't among `targets` any more (their
  // device, or its slot, is gone).
  dropStaleUnits(lane, targets) {
    if (!this.placedOn(lane)) return; // nothing of its in the engine
    const live = new Set(targets.map((x) => `${lane}:${x.param}`));
    for (const key of [...this.autoPlaced.keys()]) {
      const [l, param] = key.split(':').map(Number);
      if (l !== lane || param < L.UNIT_PARAMS_AT || live.has(key)) continue;
      this.autoPlaced.delete(key);
      this.engine.automation(lane, param, []);
    }
  }
  // Whether any of `lane`'s envelopes are in the engine (true when autoPlaced, set from
  // outside, is a plain Map that can't say).
  placedOn(lane) { return this.autoPlaced.hasLane ? this.autoPlaced.hasLane(lane) : true; }
  returns() { return this.room ? L.returnsOf(this.room) : []; }
  // The tracks, then the return tracks (lanes RETURN_LANE + r): everything with a device chain.
  owners() { return [...this.tracks(), ...this.returns()]; }
  // Loop recordings' takes (take lanes), see core/lite.js takeGroupsOf.
  takeGroups() { return this.roomId ? L.takeGroupsOf(this.world, this.roomId) : []; }
  bin() { return this.roomId ? L.binOf(this.world, this.roomId) : []; }
  tempo() { return L.tempoOf(this.room); }
  loop() { return L.loopOf(this.room); }

  newSong(title = 'Untitled song') {
    this.useStore(new SongStore(songLib.create(title, Date.now())));
    this.files = {};
    this.reset();
  }

  // The song from now on: `store`'s (its copy is `world`).
  useStore(store) {
    this.replaced = (this.replaced || 0) + 1; // what's focused in the old song isn't in this one
    this.store?.close();
    this.store = store;
    this.world = store.world;
    this.roomId = store.room.id;
  }

  // Opens a .ripple file (or an older .briktion) (Flowstate's room file). Throws an Error with a message for people.
  // The song open before stays open when a file is refused. A file whose song can't be read
  // (damaged past what mending fixes) is refused with a message; `cause` says what went wrong.
  // Read by Rust (bundle.js unpack, tidy.js, model.js mend and lite.js's MIDI clips, as they
  // do, keeping every field none of them knows), then checked here by what the page reads.
  async open(text) {
    let store;
    try {
      store = new SongStore(songLib.open(String(text), Date.now()));
    } catch (e) {
      throw new Error(e.message); // "This isn't a Ripple room file."
    }
    try {
      readable(store.world, store.room.id);
    } catch (cause) {
      store.close();
      throw new Error('This song file is damaged, so it can\'t be opened.', { cause });
    }
    this.useStore(store);
    this.files = store.files;
    this.reset();
    await this.sync();
  }

  reset() {
    this.audio = new Map();
    this.laneSynced = new Map(); // another song: every track is sent again
    this.rendered = new Map();
    this.ready = new Map();
    this.inflight = new Map();
    this.rendering = new Set();
    this.hits = new Map();
    this.hitSeconds = new Map();
    this.numbers = new Map();
    this.placed = new Map();
    this.fadedLanes = null;
    this.midiPlaced = new Map();
    for (const key of this.pluginPlaced.keys()) {
      const [lane, slot] = key.split(':').map(Number);
      this.engine.setPlugin?.(lane, slot);
    }
    this.pluginPlaced = new Map();
    this.pluginErrors = new Map();
    this.pluginEditors = new Set();
    this.pluginCrashed = new Set();
    // W1: each loaded plug-in's sidechain input and extra outputs, as the desktop app says
    // (`${lane}:${slot}` → { key: name|null, outs: [{ name, label, first, channels }] }).
    this.pluginBuses = new Map();
    // ARA: the plug-ins' documents go with them; the next song's archives are read afresh.
    this.pluginAra = new Map();
    this.araKey = null;
    this.araLoaded = null;
    this.engine.araClear?.();
    for (const key of this.autoPlaced.keys()) {
      const [lane, param] = key.split(':').map(Number);
      this.engine.automation(lane, param, []);
    }
    this.autoPlaced = new PlacedByLane();
    this.engine.clearDevices?.();
    for (const key of this.plugAutoPlaced?.keys() || []) {
      const [lane, k] = key.split('|');
      const { slot, id } = L.plugOfKey(k);
      this.engine.pluginAutomation?.(Number(lane), slot, id, []);
    }
    this.plugAutoPlaced = new Map();
    for (const lane of this.routePlaced?.keys() || []) this.engine.route(lane, null, null);
    this.routePlaced = new Map();
    for (const lane of this.monitorPlaced?.keys() || []) this.engine.monitor?.(lane, 'auto');
    this.monitorPlaced = new Map();
    for (const lane of this.extPlaced?.keys() || []) this.engine.extOut?.(lane, 0);
    this.extPlaced = new Map();
    this.undos = [];
    this.redos = [];
    this.dirty = false;
    this.lanesSynced = 0;
    this.engine.clear();
    this.engine.backToArrangement?.();
    this.emit();
  }

  // The decoded audio for a media id, handed to the engine once.
  media(id) {
    if (!this.audio.has(id)) {
      this.audio.set(id, (async () => {
        const f = this.files[id];
        if (!f?.data) return null;
        try {
          const buffer = await this.engine.decode(fromBase64(f.data));
          const sample = await this.engine.addSample(buffer);
          return { sample, peaks: peaksOf(buffer), seconds: buffer.duration, buffer };
        } catch {
          return null; // a file the browser can't decode stays in the song, silent here
        }
      })());
    }
    return this.audio.get(id);
  }

  // A track's instruments to the engine: its own (or, playing a rack, a silent one) and its
  // rack's chains', each on its lane; chain lanes it no longer plays let go of theirs.
  async syncInstruments(t) {
    const targets = L.instrumentTargets(t);
    if (!targets.length) this.engine.instrument(t.lane, null);
    const lanes = new Set();
    for (const x of targets) {
      lanes.add(x.lane);
      if (x.off) { this.engine.instrument(x.lane, null); continue; }
      this.engine.instrument(x.lane, x.synth, x.kind);
      await this.syncTarget(x);
    }
    this.chainLanes ||= new Map();
    for (const l of this.chainLanes.get(t.lane) || []) if (!lanes.has(l)) this.engine.instrument(l, null);
    this.chainLanes.set(t.lane, [...lanes].filter((l) => l !== t.lane));
  }
  // One instrument's settings and samples (the Sampler's and pads' samples are the song's files,
  // handed over like clips').
  async syncTarget(x) {
    if (x.kind === 'sampler') {
      const s = x.settings;
      const a = s.media ? await this.media(s.media) : null;
      this.engine.sampler(x.lane, a?.sample ?? null, s);
      for (let i = 0; i < L.ZONES; i++) {
        const z = s.zones[i];
        const za = z ? await this.media(z.media) : null;
        this.engine.zone(x.lane, i, za?.sample ?? null, z ?? null);
      }
    } else if (x.kind === 'drums') {
      for (let i = 0; i < x.pads.length; i++) {
        const p = x.pads[i];
        const a = p.media ? await this.media(p.media) : null;
        this.engine.pad(x.lane, i, a?.sample ?? null, p);
      }
    } else if (x.kind === 'wavetable') {
      const ids = [];
      for (const o of x.settings.osc) ids.push(o.table === 'user' && o.media ? (await this.wavetableMedia(o.media))?.sample ?? null : null);
      this.engine.wavetable(x.lane, x.settings, ids);
    } else if (x.kind === 'drift' || x.kind === 'fm') {
      this.engine.synth2(x.lane, x.kind, x.settings);
    } else if (L.isSynth3(x.kind)) {
      // A registered instrument (core/devices/registry.js): its sample if it plays one (the
      // song's 48 kHz float WAV, handed over like a clip's), then its settings.
      if (L.INSTRUMENTS[x.kind].media) {
        const a = x.settings.media ? await this.media(x.settings.media) : null;
        this.engine.instrumentSample?.(x.lane, x.kind, a?.sample ?? null);
      }
      this.engine.synth3?.(x.lane, x.kind, x.settings);
    }
    // The Sampler's Simpler mode, its slices warped to the song's tempo.
    if (x.kind === 'sampler') this.engine.synth3?.(x.lane, 'simpler', x.settings, this.tempo().bpm);
  }
  // Hybrid Reverbs with an impulse response of their own (space 'user'): the response (a WAV
  // of the song) to the device's engine slot, after its owner's devices are in the engine.
  async syncIrs(lane, devices) {
    if (!this.engine.deviceIrs) return;
    const slots = this.engine.slotsOf?.(lane);
    const irs = new Map();
    for (const d of L.flatDevices(devices || [])) {
      if (d.kind !== 'hybrid' || d.space !== 'user' || !d.ir) continue;
      const slot = slots?.slot(d.id);
      const a = slot == null ? null : await this.media(d.ir);
      if (a) irs.set(slot, a.sample);
    }
    this.engine.deviceIrs(lane, irs);
  }
  // An impulse response file for a Hybrid Reverb, kept in the song as the standard setup's WAV
  // (48 kHz, 32-bit float: the browser decodes it at the song's rate). { media, name }.
  async addIrFile(file) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    let b;
    try { b = await this.engine.decode(bytes); } catch { throw new Error(`${file.name} isn't audio this browser can read.`); }
    const left = b.getChannelData(0), right = b.numberOfChannels > 1 ? b.getChannelData(1) : null;
    const id = M.newId('m');
    this.files[id] = { mime: 'audio/wav', data: toBase64(wavFloat32(left, right && !same(left, right) ? right : null)) };
    if (!(await this.media(id))) { delete this.files[id]; this.audio.delete(id); throw new Error(`${file.name} isn't audio this browser can read.`); }
    return { media: id, name: file.name.replace(/\.[a-z0-9]+$/i, '').slice(0, 80) };
  }
  // A wavetable WAV of the song for the Wavetable synth: its cycles as written (not resampled,
  // so each stays 2048 samples), handed to the engine. { sample, data } or null.
  wavetableMedia(id) {
    const key = `wt:${id}`;
    if (!this.audio.has(key)) {
      this.audio.set(key, (async () => {
        const f = this.files[id];
        if (!f?.data) return null;
        const bytes = fromBase64(f.data);
        let data = parseWav(bytes)?.channels[0] || null;
        if (!data) {
          // Not a WAV: what the browser decodes (at the song's rate).
          try { data = (await this.engine.decode(bytes.slice())).getChannelData(0); } catch { return null; }
        }
        const sample = await this.engine.addSample({ numberOfChannels: 1, getChannelData: () => data });
        return { sample, data };
      })());
    }
    return this.audio.get(key);
  }

  // The audio a clip plays: its recording, or, when warped, the recording rendered through
  // the clip's time map (its warp markers and the song's tempo map) in its warp mode, made once
  // per map and kept while a clip plays it. Waveforms stay those of the recording.
  played(c) {
    if (!c.map) return this.stretched(c);
    if (!needsRender(c)) return this.media(c.media);
    const mode = L.warpMode(c.warp), env = warpSound(c.warp).envelope * 100;
    const pts = c.map.map(([o, s]) => [Math.round(o * RATE * 100) / 100, Math.round(s * RATE * 100) / 100]);
    const key = this.renderKey(c);
    if (!this.audio.has(key)) {
      const p = this.renderWarp(c, pts, mode, env).catch(() => null);
      this.audio.set(key, p);
      p.then((a) => { if (this.audio.get(key) === p) this.ready.set(key, a); });
    }
    return this.audio.get(key);
  }

  // A warped clip's render for the song as it is, without waiting: its audio if it is made,
  // else null, starting it (in the warp workers, side by side with other clips') unless one of
  // this clip's is being made already; when that one is done the sync runs again (and starts
  // the newest, if the song moved on meanwhile). So a tempo drag makes one render a clip at a
  // time, never a queue of stale ones, and the page never waits for any.
  renderSoon(c) {
    const key = this.renderKey(c);
    if (this.ready.has(key)) return this.ready.get(key);
    if (!this.inflight.has(c.id)) {
      this.inflight.set(c.id, key);
      const done = () => {
        if (this.inflight.get(c.id) === key) this.inflight.delete(c.id);
        this.syncSoon();
      };
      this.played(c).then((a) => { this.ready.set(key, a); done(); }, done);
    }
    return null;
  }

  // One sync soon for many reasons (renders finishing together).
  syncSoon() {
    if (this.syncQueued) return;
    this.syncQueued = true;
    setTimeout(() => { this.syncQueued = false; this.sync(); }, 0);
  }

  renderKey(c) {
    const pts = c.map.map(([o, s]) => [Math.round(o * RATE * 100) / 100, Math.round(s * RATE * 100) / 100]);
    const ws = warpSound(c.warp);
    return `${c.media}|${L.warpMode(c.warp)}|${ws.envelope}|${ws.transpose}|${ws.formants}|${JSON.stringify(pts)}`;
  }

  // Renders a warped clip. When only its markers moved since its last render, only the part
  // that changed is made again and laid into the last one.
  async renderWarp(c, pts, mode, env) {
    const a = await this.media(c.media);
    if (!a?.buffer) return null;
    const b = a.buffer;
    const left = b.getChannelData(0), right = b.numberOfChannels > 1 ? b.getChannelData(1) : left;
    const total = Math.max(1, Math.round(pts[pts.length - 1][0]));
    const marks = mode === 'beats' || mode === 'complex' || mode === 'complexpro' ? warpMarks(c, await this.transients(c.media), left.length) : [];
    const { transpose, formants } = warpSound(c.warp);
    const prev = this.rendered.get(c.id);
    const same = prev && prev.media === c.media && prev.mode === mode && prev.env === env && prev.transpose === transpose && prev.formants === formants && prev.left.length === total;
    const region = same ? changedRegion(prev.pts, pts) : null;
    const opts = { points: pts, marks, mode, envelope: env / 100, transpose, formants };
    let out;
    if (region && region.to > region.from) {
      const part = await this.engine.warpRender(c.media, left, right, { ...opts, ...region });
      out = { left: splice(prev.left, part.left, region.from), right: splice(prev.right, part.right, region.from) };
      this.lastRegion = region;
    } else if (region) {
      out = { left: prev.left, right: prev.right };
    } else {
      out = await this.engine.warpRender(c.media, left, right, { ...opts, from: 0, to: total });
      this.lastRegion = { from: 0, to: total };
    }
    this.rendered.set(c.id, { media: c.media, mode, env, transpose, formants, pts, left: out.left, right: out.right });
    const buffer = await this.engine.bufferOf(out.left, out.right);
    return { sample: await this.engine.addSample(buffer), peaks: a.peaks, seconds: buffer.duration, buffer, warped: true };
  }

  // The hits in a recording (frames), found once per recording off the page's thread.
  // A frozen recording's are known exactly (core/lite.js freezeHits): its notes' and clips'
  // starts, so it plays warped with its attacks on the frame.
  transients(media) {
    if (!this.hits.has(media)) {
      const f = [...this.frozenLanes().values()].find((x) => x.media === media && x.hits);
      if (f) {
        const frames = Uint32Array.from(f.hits, (x) => Math.round(x * RATE));
        this.hits.set(media, Promise.resolve(frames));
        return this.hits.get(media);
      }
      this.hits.set(media, (async () => {
        const a = await this.media(media);
        if (!a?.buffer) return new Uint32Array(0);
        const b = a.buffer;
        return this.engine.transients(media, b.getChannelData(0), b.numberOfChannels > 1 ? b.getChannelData(1) : b.getChannelData(0));
      })().catch(() => new Uint32Array(0)));
    }
    return this.hits.get(media);
  }
  // The hits in a recording if they are known (seconds), else null (and they are looked for).
  hitsNow(media) {
    if (!this.hitSeconds.has(media)) {
      this.hitSeconds.set(media, null);
      this.transients(media).then((f) => { this.hitSeconds.set(media, Array.from(f, (x) => x / RATE)); this.emitSoon(); });
    }
    return this.hitSeconds.get(media);
  }
  emitSoon() { clearTimeout(this.soon); this.soon = setTimeout(() => this.emit(), 30); }

  // A session slot's audio, stretched by one factor.
  stretched(c) {
    if (!c.stretch || Math.abs(c.stretch - 1) < 1e-4) return this.media(c.media);
    const key = `${c.media}@${c.stretch.toFixed(4)}`;
    if (!this.audio.has(key)) {
      this.audio.set(key, (async () => {
        const a = await this.media(c.media);
        if (!a?.buffer) return null;
        const b = a.buffer;
        const right = b.numberOfChannels > 1 ? b.getChannelData(1) : b.getChannelData(0);
        const out = await this.engine.stretch(b.getChannelData(0), right, c.stretch);
        const buffer = await this.engine.bufferOf(out.left, out.right);
        return { sample: await this.engine.addSample(buffer), peaks: a.peaks, seconds: buffer.duration, buffer };
      })().catch(() => null));
    }
    return this.audio.get(key);
  }

  // Lets go of warped renders no clip plays any more.
  // Lets go of warped renders no clip plays any more. Never waits: one still being made is
  // left for a later sync.
  async dropRenders(used) {
    const making = new Set(this.inflight.values());
    for (const key of [...this.audio.keys()]) {
      if (!String(key).includes('|') || used.has(key) || making.has(key) || !this.ready.has(key)) continue;
      const a = this.ready.get(key);
      this.audio.delete(key);
      this.ready.delete(key);
      if (a?.sample != null) this.engine.freeSample?.(a.sample);
    }
  }

  // What the engine plays for a session slot (engine.js launch), at the song's tempo, or null
  // when its audio can't be read.
  // Under a tempo map it takes the tempo at `frame` (where it launches; the playhead unless
  // given). `tempo`: another tempo than the song's (a scene's, about to start).
  // `lane`: its track, whose devices its envelopes move.
  async sessionClip(slot, { frame = null, tempo = this.tempo(), lane = null } = {}) {
    // A frozen track plays its slots' frozen recordings (freeze.js) in their place.
    const frozenSlot = lane != null && slot?.kind && L.frozenSlotOf(this.frozenLanes().get(lane), slot);
    if (frozenSlot) return this.sessionClip(frozenSlot, { frame, tempo });
    const bpm = L.bpmAt(L.tempoMap(tempo), (frame ?? this.engine.position?.() ?? 0) / RATE);
    const t = L.slotTiming(slot, { ...tempo, bpm: Math.round(bpm * 1000) / 1000 });
    const len = Math.max(1, Math.round(t.loop * RATE));
    const env = this.slotEnvelopes(slot, { ...tempo, bpm: Math.round(bpm * 1000) / 1000 }, lane);
    // A return's envelope clip: its loop and its envelopes, nothing to play.
    if (slot.kind === 'env') return { len, ...env };
    if (slot.kind === 'midi') {
      // A groove from the pool moves the slot's notes as an arrangement clip's (on its loop).
      const grooved = slot.groove ? L.slotTiming({ ...slot, notes: G.playedNotes(slot.notes, slot.groove, poolOf(this.room), 0) }, { ...tempo, bpm: Math.round(bpm * 1000) / 1000 }) : t;
      const notes = grooved.notes.map((n) => L.noteFrames(n, RATE));
      return { len, midi: { len, notes, controls: controlFrames(t.controls) }, ...env };
    }
    const a = await this.played({ media: slot.media, stretch: t.stretch });
    if (!a) return null;
    return {
      len,
      audio: {
        sample: a.sample, offset: Math.round(t.offset * RATE), len: Math.round(t.len * RATE), gain: slot.gain,
        fadeIn: Math.round(t.fadeIn * RATE), fadeOut: Math.round(t.fadeOut * RATE),
      },
      ...env,
    };
  }

  // A slot's clip envelopes as the engine's slot takes them: { env: { loop (frames, 0: with the
  // clip's loop), params: [[param, points]] (track parameters by engine number, as automation's;
  // an audio slot's clip volume and pan as 'clipGain' and 'clipPan'; the devices of the track on
  // `lane` by their engine slots, dev:<id>:<field>, an older key on the first of its kind) } },
  // or nothing.
  slotEnvelopes(slot, tempo, lane = null) {
    if (!slot.envelopes) return {};
    const { list, loop } = A.slotEnvelopeFrames(slot, tempo, RATE);
    const track = lane == null ? null : L.isReturnLane(lane) ? this.returns()[lane - L.RETURN_LANE] : this.tracks()[lane];
    const params = [];
    for (const { key, points } of list) {
      if (slot.kind === 'audio' && (key === 'gain' || key === 'pan')) { params.push([key === 'gain' ? 'clipGain' : 'clipPan', points]); continue; }
      const k = track ? L.resolveKey(track, key) : key;
      const d = L.devOfKey(k);
      if (d) {
        const param = track && this.engine.unitParam?.(lane, d.id, d.field);
        if (param != null) params.push([param, points]);
        continue;
      }
      const a = L.AUTOMATABLE.find((x) => x.key === k && !x.device);
      if (a) params.push([a.param, points]);
    }
    return params.length ? { env: { loop, params } } : {};
  }

  // The tempo of a clip's recording, in bpm, or null when it has no clear beat.
  async detectTempo(c) {
    const a = await this.media(c.media);
    if (!a?.buffer) return null;
    const b = a.buffer;
    return this.engine.detectTempo(b.getChannelData(0), b.numberOfChannels > 1 ? b.getChannelData(1) : b.getChannelData(0));
  }

  number(itemId) {
    if (!this.numbers.has(itemId)) this.numbers.set(itemId, this.nextNumber++);
    return this.numbers.get(itemId);
  }

  // Brings the engine in line with the song. Calls queue up, so two never interleave.
  // `scope`: what changed (songstore.js takeTouched: { room, ids }), when a step says; none:
  // everything is compared. Syncs waiting their turn share one: each takes what has changed
  // by the time it runs, so a burst of edits costs one sync, not one each.
  sync(scope = null) {
    // The tempo goes at once, not after the clips (which may wait on stretched audio): a
    // keep-beat change has to move the playhead from where it is now, before anything seeks.
    if (this.world && this.roomId && this.room) this.sendTiming(this.tempo());
    const s = this.syncScope;
    this.syncScope = !scope || s === SYNC_ALL ? SYNC_ALL : s ? { room: s.room || scope.room, ids: new Set([...s.ids, ...scope.ids]) } : scope;
    this.syncsWaiting = (this.syncsWaiting || 0) + 1;
    const done = () => { this.syncsWaiting--; };
    this.syncing = (this.syncing || Promise.resolve()).then(() => {
      const scope = this.syncScope;
      this.syncScope = null;
      if (scope === SYNC_ALL) this.store?.takeTouched(); // compared whole
      return scope && this.syncNow(scope);
    }).finally(done);
    return this.syncing;
  }

  // Brings the engine in line with the song now (`scope`: see sync).
  async syncNow(scope = SYNC_ALL) {
    // Only items changed (a clip added, moved, trimmed...): only their tracks' clips are
    // compared, and nothing else of the song (a 12,000-clip song's edit costs what its
    // tracks' clips do, not the whole song). Not while anything plays clips in place of
    // others (a frozen track, an ARA plug-in), nor for an offline copy.
    if (scope !== SYNC_ALL && !scope.room && !this.offline && this.freezing == null && !this.frozenLanes().size) {
      if (!this.engine.ara || !this.pluginAra.size || !araLanes(this.tracks(), this.pluginAra).size) return this.syncClips(scope.ids);
    }
    this.fadedLanes = null; // (syncClips finds them again)
    // Tracks whose clips an ARA plug-in plays (ara.js): their clips go to it, not the engine.
    const araNow = this.engine.ara ? araLanes(this.tracks(), this.pluginAra) : new Map();
    const clips = araNow.size ? this.playedAudioClips().filter((c) => !araNow.has(c.lane)) : this.playedAudioClips();
    const tempo = this.tempo();
    const seen = new Set();
    const renders = new Set();
    const rendering = new Set();
    await this.placeClips(engineClips(clips, tempo), tempo, seen, renders, rendering);
    const changed = rendering.size !== this.rendering.size || [...rendering].some((id) => !this.rendering.has(id));
    this.rendering = rendering;
    if (changed) this.emit();
    for (const [id, was] of this.placed) {
      if (!seen.has(id)) {
        this.engine.removeClip(was.lane, this.number(id));
        this.placed.delete(id);
        this.rendered.delete(id);
      }
    }
    if (!this.offline) await this.dropRenders(renders);
    await this.syncRest(araNow);
  }

  // The audio clips of the tracks of the items `ids` (as they are now, and as the engine holds
  // them) brought in line, alone (syncNow with only items changed).
  async syncClips(ids) {
    const room = this.room;
    const laneOf = (it) => Math.max(0, Math.round(Number.isFinite(Number(it.lane)) ? Number(it.lane) : 0)); // lite.js clipOf's
    const items = this.world.items;
    // The tracks with a crossfade: found once after a whole sync, then kept up from the items
    // that change (a track whose crossfade went stays listed: compared whole, which is only
    // slower).
    const fades = (it) => it.xfade && Number(it.xfade) > 0;
    let faded = this.fadedLanes;
    if (!faded) {
      faded = this.fadedLanes = new Set();
      for (const it of items) if (fades(it)) faded.add(laneOf(it));
    }
    // The items that changed, looked for from the end (where new clips go) until all are found.
    const lanes = new Set(), edited = [];
    let left = ids.size;
    for (let i = items.length - 1; i >= 0 && left > 0; i--) {
      const it = items[i];
      if (!ids.has(it.id)) continue;
      left--;
      edited.push(it);
      if (it.kind === 'memo' && it.at != null) lanes.add(laneOf(it));
      if (fades(it)) faded.add(laneOf(it));
    }
    edited.reverse();
    for (const id of ids) { const p = this.placed.get(id); if (p) lanes.add(p.lane); }
    if (!lanes.size) return;
    // A track with a crossfade has all its clips compared (a clip's neighbour changes how it
    // plays); otherwise only the clips that changed.
    const whole = new Set([...lanes].filter((l) => faded.has(l)));
    const clips = [];
    const add = (it) => {
      if (it.binned || it.kind !== 'memo' || it.at == null) return;
      const c = L.clipOf(it, room);
      if (c) clips.push(c);
    };
    if (whole.size) { for (const it of this.world.items) if (ids.has(it.id) || whole.has(laneOf(it))) add(it); } else edited.forEach(add);
    const tempo = this.tempo();
    const seen = new Set();
    const redo = (id) => ids.has(id) || whole.has(this.placed.get(id)?.lane);
    const rendering = new Set([...this.rendering].filter((id) => !redo(id)));
    await this.placeClips(engineClips(clips, tempo), tempo, seen, new Set(), rendering);
    const changed = rendering.size !== this.rendering.size || [...rendering].some((id) => !this.rendering.has(id));
    this.rendering = rendering;
    if (changed) this.emit();
    const gone = (id, was) => {
      this.engine.removeClip(was.lane, this.number(id));
      this.placed.delete(id);
      this.rendered.delete(id);
    };
    for (const id of ids) { const was = this.placed.get(id); if (was && !seen.has(id)) gone(id, was); }
    if (whole.size) for (const [id, was] of this.placed) if (!seen.has(id) && whole.has(was.lane)) gone(id, was);
  }

  // Each audio clip (engineClips entries) as the engine should play it: sent where it isn't
  // already. `seen`, `renders`, `rendering` gather the clips placed, the renders in use and
  // the clips whose render isn't ready.
  async placeClips(entries, tempo, seen, renders, rendering) {
    for (const e of entries) {
      const c = e.c;
      seen.add(c.id);
      // Beats and Complex play with the recording's hits: found once per recording, off the
      // page's thread.
      const spectral = c.warp?.on && c.map && ['beats', 'complex', 'complexpro'].includes(L.warpMode(c.warp));
      // A groove (Live's, on a warped clip) moves its transients: the engine warps it as it
      // plays, exported too, with the groove's points (core/groove.js playedPoints).
      const grooved = !!(c.groove && c.warp?.on && c.map);
      const live1 = grooved || !this.offline;
      const marks = spectral && live1 ? warpMarks(c, await this.transients(c.media), Math.round((c.raw || 0) * RATE)) : null;
      const warp = warpOf(c, e, tempo, { marks, offline: this.offline && !grooved });
      if (grooved && warp?.points) warp.points = G.playedPoints(warp.points, await this.transients(c.media), c.beat0, c.groove, poolOf(this.room));
      const live = warp && warp.mode !== 4;
      const was = this.placed.get(c.id);
      let a;
      if (live) {
        a = await this.media(c.media); // the recording: the engine warps it as it plays
      } else if (warp && needsRender(c) && !this.offline) {
        const key = this.renderKey(c);
        a = this.renderSoon(c);
        if (!a) {
          // Not made yet: what the engine plays carries on (it keeps its beat), marked.
          rendering.add(c.id);
          if (was?.render) renders.add(was.render);
          continue;
        }
        renders.add(key);
      } else {
        a = await this.played(c);
        if (a?.warped) renders.add(this.renderKey(c));
      }
      if (!a) continue;
      const render = a.warped ? this.renderKey(c) : null;
      const key = [c.lane, e.offset, e.len, c.gain, e.fadeIn, e.fadeOut, c.media, c.stretch, a.sample, e.powerIn, e.powerOut, JSON.stringify(e.gainEnv), JSON.stringify(e.panEnv), JSON.stringify(warp && { ...warp, marks: warp.marks?.length })].join('|');
      const n = this.number(c.id);
      const { c: _, ...clip } = e;
      if (live) {
        // Placed by beats in the engine: only sent again when it changes there (not for a
        // tempo change, which moves nothing in beats; sending it again would start its windows
        // afresh).
        const liveKey = [c.lane, c.gain, e.fadeIn, e.fadeOut, c.media, a.sample, e.powerIn, e.powerOut, JSON.stringify(e.gainEnv), JSON.stringify(e.panEnv)].join('|');
        const send = !was || was.liveKey !== liveKey || !sameWarp(was.warp, warp);
        if (send) {
          if (was) this.engine.removeClip(was.lane, n);
          this.engine.addClip(c.lane, n, a.sample, { ...clip, offset: 0, len: Math.max(clip.len, 1), warp });
        }
        this.placed.set(c.id, { lane: c.lane, key, at: e.start, render: null, liveKey, warp: send ? warp : was.warp });
        continue;
      } else if (was && was.key === key) {
        if (was.at !== e.start) this.engine.moveClip(c.lane, n, e.start);
      } else if (was && was.render && render && was.lane === c.lane) {
        // A new render: playing, it swaps in for the old one on the next bar line (the engine
        // crossfades them there); stopped, at once.
        this.engine.addClip(c.lane, n, a.sample, { ...clip, warp: { mode: 5 } });
      } else {
        if (was) this.engine.removeClip(was.lane, n);
        this.engine.addClip(c.lane, n, a.sample, warp ? { ...clip, warp: { mode: 4 } } : clip);
      }
      this.placed.set(c.id, { lane: c.lane, key, at: e.start, render });
    }
  }

  // Everything but the audio clips (syncNow's).
  async syncRest(araNow) {
    // MIDI clips: notes as frames from the clip's start.
    const seenMidi = new Set();
    for (const c of this.playedMidiClips()) {
      seenMidi.add(c.id);
      const notes = c.notes.map((n) => L.noteFrames(n, RATE));
      const controls = controlFrames(c.controls);
      const key = JSON.stringify([c.lane, c.len, notes, controls]);
      const was = this.midiPlaced.get(c.id);
      const n = this.number(c.id);
      if (was && was.key === key) {
        if (was.at !== c.at) this.engine.moveMidi(c.lane, n, Math.round(c.at * RATE));
      } else {
        if (was) this.engine.removeMidi(was.lane, n);
        this.engine.addMidi(c.lane, n, Math.round(c.at * RATE), Math.round(c.len * RATE), notes, controls);
      }
      this.midiPlaced.set(c.id, { lane: c.lane, key, at: c.at });
    }
    for (const [id, was] of this.midiPlaced) {
      if (!seenMidi.has(id)) {
        this.engine.removeMidi(was.lane, this.number(id));
        this.midiPlaced.delete(id);
      }
    }
    // Routes: those that changed are first cleared, then all set, so a change that swaps two
    // groups never looks like a loop to the engine half way through.
    // Lanes whose tracks were deleted since the last sync go back to a new track's settings (a
    // deleted last track that was soloed, monitoring or routed would otherwise stay so in the
    // engine: M24 W6, found by props.test.mjs).
    const playing = this.engineTracks();
    const tracks = [...playing, ...this.goneLanes(playing.length)];
    const midi = this.playedMidiClips(), tempoNow = this.tempo();
    const routeKeys = new Map(); // each track's, worked out once this sync
    const routeKey = (t) => { let k = routeKeys.get(t); if (k == null) routeKeys.set(t, (k = JSON.stringify([t.output, L.routeOf(t)]))); return k; };
    const changedRoutes = tracks.filter((t) => this.routePlaced.get(t.lane) !== routeKey(t));
    for (const t of changedRoutes) this.engine.route(t.lane, null, null);
    for (const t of changedRoutes) { this.engine.route(t.lane, t.output, L.routeOf(t)); this.routePlaced.set(t.lane, routeKey(t)); }
    // Ext. Out (the desktop app): where tracks and returns play instead of the master.
    if (this.engine.extOut) {
      this.extPlaced ||= new Map();
      for (const t of [...tracks, ...this.returns()]) {
        const k = t.extOut || 0;
        if ((this.extPlaced.get(t.lane) || 0) !== k) { this.engine.extOut(t.lane, k); this.extPlaced.set(t.lane, k); }
      }
    }
    // Live's Monitor switch (In, Auto, Off): sent when it changes.
    this.monitorPlaced ||= new Map();
    for (const t of tracks) {
      if (this.monitorPlaced.get(t.lane) !== t.monitor) { this.engine.monitor?.(t.lane, t.monitor); this.monitorPlaced.set(t.lane, t.monitor); }
    }
    // MIDI clips by lane, once (not a pass over them all per track).
    const midiOf = new Map();
    for (const c of midi) midiOf.set(c.lane, [...(midiOf.get(c.lane) || []), c]);
    this.laneSynced ||= new Map();
    let clipScales = null; // every lane's clip scale, worked out once (when a lane needs it)
    for (const t of tracks) {
      this.engine.track(t.lane, t);
      // A plain track (no automation, plug-ins, racks, samples or clip envelopes) that is as it
      // was at the last sync (the same kept settings, routes and clip scale) has nothing new for
      // the engine: a 500-track song syncs only what changed.
      const laneClips = midiOf.get(t.lane) || [];
      const kept = L.keptOf(t);
      const plain = kept && !this.offline && this.freezing == null && !Object.keys(t.automation).length && !t.plugins.length
        && (!t.instrument || (t.instrumentKind || 'synth') === 'synth') && L.flatDevices(t.devices).length === t.devices.length
        && !t.devices.some((d) => d.kind === 'hybrid' || L.isRackKind?.(d.kind)) && !laneClips.some((c) => c.envelopes && Object.keys(c.envelopes).length);
      const sig = plain ? `${routeKey(t)}|${JSON.stringify(laneClips.map((c) => (c.scale?.on ? c.scale : 0)))}` : null;
      const was = this.laneSynced.get(t.lane);
      if (plain && was?.kept === kept && was.sig === sig && was.gen === this.engine.generation) continue;
      this.laneSynced.delete(t.lane);
      // Only what engine.fx reads: a 500-track renumbering sync copies no track whole here.
      this.engine.fx(t.lane, { sends: t.sends, sendsPre: t.sendsPre, devices: t.devices, devCtx: this.devCtxOf(t, clipScales ||= L.clipScalesOf(this.world, this.roomId)) });
      await this.syncIrs(t.lane, t.devices);
      // What plays its notes: its instrument, or its Instrument or Drum Rack's chains'
      // instruments on their chain lanes (core/lite.js instrumentTargets).
      await this.syncInstruments(t);
      const laneMidi = laneClips;
      // Clip envelopes saved under a device's old key move the device that key names now.
      const envMidi = laneMidi.map((c) => (c.envelopes ? { ...c, envelopes: Object.fromEntries(Object.entries(c.envelopes).map(([k, v]) => [L.resolveKey(t, k), v])) } : c));
      const envelopes = envMidi.some((c) => c.envelopes && Object.keys(c.envelopes).length);
      // No envelope to play and none in the engine (most of a big song's tracks, and every
      // lane a renumbering sync goes over): nothing to send or take off.
      const targets = envelopes || Object.keys(t.automation).length || this.placedOn(t.lane) ? this.autoTargets(t, envMidi) : [];
      for (const { key: k, param } of targets) {
        // Nothing to play and nothing placed before: nothing to send (most of a big song's).
        if (!t.automation[k] && !envelopes && !this.autoPlaced.has(`${t.lane}:${param}`)) continue;
        // An envelope overridden by hand, or being written over, isn't played (autorec.js); MIDI
        // clips' envelopes take the track's place while they play.
        const points = this.autoMuted(t.lane, k) ? [] : A.playedAutomation(t.automation[k], k, envMidi, tempoNow);
        const key = `${t.lane}:${param}`, sig = JSON.stringify(points);
        if ((this.autoPlaced.get(key) ?? '[]') === sig) continue;
        if (points.length) this.autoPlaced.set(key, sig);
        else this.autoPlaced.delete(key);
        this.engine.automation(t.lane, param, points.map(([s, v, c]) => [Math.round(s * RATE), v, c || 0]));
      }
      // Devices' envelopes placed before whose device (or slot) is gone: taken off.
      this.dropStaleUnits(t.lane, targets);
      // Plug-in parameters (the desktop app plays plug-ins; the browser keeps them in the song).
      if (this.engine.pluginAutomation) {
        const keys = new Set([...Object.keys(t.automation).filter((k) => L.plugOfKey(k)), ...laneMidi.flatMap((c) => Object.keys(c.envelopes || {})).filter((k) => L.plugOfKey(k)), ...[...this.plugAutoPlaced.keys()].filter((k) => k.startsWith(`${t.lane}|`)).map((k) => k.split('|')[1])]);
        for (const k of keys) {
          const points = this.autoMuted(t.lane, k) ? [] : A.playedAutomation(t.automation[k], k, laneMidi, tempoNow);
          const placed = `${t.lane}|${k}`, sig = JSON.stringify(points);
          if ((this.plugAutoPlaced.get(placed) ?? '[]') === sig) continue;
          if (points.length) this.plugAutoPlaced.set(placed, sig);
          else this.plugAutoPlaced.delete(placed);
          const { slot, id } = L.plugOfKey(k);
          this.engine.pluginAutomation(t.lane, slot, id, points.map(([s, v, c]) => [Math.round(s * RATE), v, c || 0]));
        }
      }
      // Heard by an engine: kept as synced.
      if (plain && this.engine.ready?.()) this.laneSynced.set(t.lane, { kept, sig, gen: this.engine.generation });
    }
    if (this.engine.native) {
      await this.syncPlugins();
      await this.syncAra(araNow);
    }
    const returns = L.returnsOf(this.room).map((r) => this.withMidiFx(r));
    this.engine.returns(returns);
    const master = L.masterOf(this.room);
    this.engine.master(master.gain);
    this.engine.masterFx(master, this.withMidiFx(master).devCtx);
    for (const r of returns) await this.syncIrs(r.lane, r.devices);
    await this.syncIrs(L.MASTER_TRACK, L.masterDevices(master));
    // Return tracks' and the master's automation, as tracks' (no clips over them): their
    // devices by slot, so after their chains are in the engine.
    for (const o of [...returns, master]) {
      const targets = this.ownerTargets(o);
      for (const { key: k, param } of targets) {
        const points = this.autoMuted(o.lane, k) ? [] : (o.automation[k] || []);
        const key = `${o.lane}:${param}`, sig = JSON.stringify(points);
        if ((this.autoPlaced.get(key) ?? '[]') === sig) continue;
        if (points.length) this.autoPlaced.set(key, sig);
        else this.autoPlaced.delete(key);
        this.engine.automation(o.lane, param, points.map(([s, v, c]) => [Math.round(s * RATE), v, c || 0]));
      }
      this.dropStaleUnits(o.lane, targets);
    }
    this.engine.crossfader?.(master.crossfader);
    this.sendTiming(this.tempo());
    const loop = L.loopOf(this.room);
    if (loop.on) this.engine.loop(Math.round(loop.start * RATE), Math.round(loop.end * RATE));
    else this.engine.loop(0, 0);
    this.engine.punch?.(...L.punchFrames(loop, RATE));
  }

  // The song's tempo to the engine, when it changed. A change that moves the beats (the bpm,
  // the map) keeps the playhead on its beat, as keepBeats keeps the clips: the engine moves it
  // in the same step, and the page's playhead goes with it at once.
  sendTiming(tempo) {
    const m = timingMessage(tempo);
    if (!this.engine.timing) {
      this.engine.tempo(m.bpm, m.beats, m.offset, m.unit);
      this.engine.tempoMap?.(m.points, m.meters, m.offset);
      return;
    }
    const key = JSON.stringify(m);
    if (key === this.timingKey) return;
    // Another song: nothing to keep.
    const was = this.timingRoom === this.roomId ? this.timingTempo : null;
    this.timingKey = key;
    this.timingTempo = tempo;
    this.timingRoom = this.roomId;
    const keep = !!was && L.movesBeats(was, tempo);
    const predict = keep ? Math.round(L.keepBeatAt(was, tempo, (this.engine.position?.() ?? 0) / RATE) * RATE) : null;
    this.engine.timing(m, { keep, predict });
  }

  // The engine has this tempo already (a scene's, applied on its frame): no need to send it.
  timingApplied(tempo) {
    this.timingKey = JSON.stringify(timingMessage(tempo));
    this.timingTempo = tempo;
    this.timingRoom = this.roomId;
  }

  // ARA (desktop app): the clips of the tracks an ARA plug-in plays, to the engine when they
  // change. `before`: the ARA tracks the clips were placed for this time; if loading plug-ins
  // changed them, the clips are placed again.
  async syncAra(before) {
    if (!this.engine.ara) return;
    const tracks = this.tracks();
    const lanes = araLanes(tracks, this.pluginAra);
    const clips = lanes.size ? this.playedAudioClips().filter((c) => lanes.has(c.lane)) : [];
    const samples = new Map(), names = new Map();
    for (const c of clips) {
      if (samples.has(c.media)) continue;
      const a = await this.media(c.media);
      if (a) samples.set(c.media, a.sample);
      names.set(c.media, c.name);
    }
    const t = this.tempo();
    const m = { tracks: araTracks(tracks, clips, lanes, samples, names), bpm: t.bpm, beats: t.beats, unit: L.meterUnit(t.unit) };
    const key = JSON.stringify(m);
    if (key !== this.araKey) {
      this.araKey = key;
      this.engine.ara(m);
    }
    const lanesKey = (x) => [...x.keys()].sort((a, b) => a - b).join(',');
    if (!this.offline && lanesKey(lanes) !== lanesKey(before)) this.sync();
  }

  // ARA: the song's archives (room.ara) to the engine, once per song, before its plug-ins
  // load; each is restored when its plug-in's clips are there. `araFolder()`: the song's ARA
  // folder (autosave.js projectFolder), set by the app.
  async loadAra() {
    if (!this.engine.araLoad || this.offline || !this.roomId || this.araLoaded === this.roomId) return;
    this.araLoaded = this.roomId;
    const refs = L.araArchivesOf(this.room);
    const folder = refs.length ? this.araFolder?.() : null;
    if (!folder) return;
    for (const a of refs) {
      const bytes = await folder.read(a.file).catch(() => null);
      if (bytes?.length) this.engine.araLoad(a.factory, a.archive, toBase64(bytes));
      else this.onAraMissing?.(a);
    }
  }

  // ARA: each document's edits into the song's ARA folder, referenced from the song (before
  // saving). An archive the engine has none for now (its plug-in isn't installed here) stays.
  async keepAraArchives() {
    if (!this.engine.araArchives || !this.roomId) return;
    const folder = this.araFolder?.();
    if (!folder) return;
    const list = await this.engine.araArchives();
    const refs = [];
    for (const a of list) {
      const bytes = fromBase64(a.data);
      const file = L.araFileName(a.factory, bytes);
      try {
        await folder.write(file, bytes);
        refs.push({ factory: a.factory, name: a.name, archive: a.archive, file });
      } catch {
        this.onAraMissing?.({ ...a, file, error: true });
      }
    }
    const kept = L.araArchivesOf(this.room).filter((o) => !list.some((a) => a.factory === o.factory));
    L.setAraArchives(this.world, this.roomId, [...refs, ...kept]);
  }

  // VST3 plug-ins (desktop app only; in the browser they stay in the song, silent).
  async syncPlugins() {
    await this.loadAra();
    const want = new Map();
    let changed = false;
    // A frozen track's plug-ins are let go of (their settings are in the song).
    for (const t of [...this.engineTracks(), ...this.returns()]) for (const p of t.plugins) want.set(`${t.lane}:${p.slot}`, p);
    // Racks' chains' VST3 instruments, on their chains' lanes.
    for (const t of this.engineTracks()) for (const c of L.chainPlugins(t)) want.set(`${c.lane}:-1`, c.plugin);
    for (const [key, p] of want) {
      // In the app: its own "In app", or marked stable while that mode is on (sandbox-mode.js).
      const inApp = runsInApp(p);
      const id = `${p.path}|${p.cid || ''}${inApp ? '|app' : ''}`;
      if (this.pluginPlaced.get(key) === id) continue;
      const [lane, slot] = key.split(':').map(Number);
      this.pluginPlaced.set(key, id);
      const r = await this.engine.setPlugin(lane, slot, p.path, p.cid, p.state ? fromBase64(p.state) : null, inApp);
      if (r?.error) this.pluginErrors.set(key, r.error);
      else this.pluginErrors.delete(key);
      // An export's recorder answers nothing: it keeps the live engine's ARA tracks.
      if (!this.offline) {
        if (r?.ara) this.pluginAra.set(key, r.ara);
        else this.pluginAra.delete(key);
      }
      this.pluginCrashed.delete(key);
      if (r?.editor) this.pluginEditors.add(key);
      else this.pluginEditors.delete(key);
      this.keepBuses(key, r);
      changed = true;
    }
    for (const key of [...this.pluginPlaced.keys()]) {
      if (want.has(key)) continue;
      const [lane, slot] = key.split(':').map(Number);
      this.pluginPlaced.delete(key);
      this.pluginErrors.delete(key);
      this.pluginEditors.delete(key);
      this.pluginCrashed.delete(key);
      this.pluginBuses.delete(key);
      if (!this.offline) this.pluginAra.delete(key);
      await this.engine.setPlugin(lane, slot);
      changed = true;
    }
    // What the engine said (errors, editors) shows once it has answered.
    if (changed) this.emit();
  }

  // W1: what a loaded plug-in said of its buses (an export's recorder answers nothing).
  keepBuses(key, r) {
    if (this.offline || !r) return;
    if (r.error || (!r.key && !r.outs?.length)) this.pluginBuses.delete(key);
    else this.pluginBuses.set(key, { key: r.key || null, outs: Array.isArray(r.outs) ? r.outs : [] });
  }

  // The plug-ins whose sandbox crashed, as the engine says ([[lane, slot]]): shown as
  // "crashed: reload" until reloaded.
  setCrashed(list) {
    const next = new Set(list.map(([lane, slot]) => `${lane}:${slot}`));
    for (const key of next) if (!this.pluginPlaced.has(key)) next.delete(key);
    const same = next.size === this.pluginCrashed.size && [...next].every((k) => this.pluginCrashed.has(k));
    this.pluginCrashed = next;
    if (!same) this.emit();
  }

  // Loads a crashed plug-in again, with the settings it last had (the engine keeps the last
  // ones it read; else the song's).
  async reloadPlugin(lane, slot) {
    const key = `${lane}:${slot}`;
    const t = this.owners().find((o) => o.lane === lane);
    const p = t?.plugins.find((x) => x.slot === slot) || (lane >= L.CHAIN_LANE ? this.engineTracks().flatMap(L.chainPlugins).find((c) => c.lane === lane)?.plugin : null);
    if (!p) return false;
    const kept = await this.engine.pluginState?.(lane, slot);
    const state = kept?.length ? kept : p.state ? fromBase64(p.state) : null;
    const r = await this.engine.setPlugin(lane, slot, p.path, p.cid, state, runsInApp(p));
    this.pluginCrashed.delete(key);
    this.keepBuses(key, r);
    if (r?.error) this.pluginErrors.set(key, r.error);
    else this.pluginErrors.delete(key);
    this.emit();
    return !r?.error;
  }

  // The isolated patches whose process crashed, as the engine says (their hex numbers): their
  // devices show a card with Restart.
  setPdCrashed(list) {
    const next = new Set(list);
    const same = next.size === this.pdCrashed.size && [...next].every((k) => this.pdCrashed.has(k));
    this.pdCrashed = next;
    if (!same) this.emit();
  }

  // Restarts a crashed patch (every device playing it) in a fresh process.
  async restartPatch(hash) {
    const r = await this.engine.pdRestart?.(hash);
    if (!r?.error) this.pdCrashed.delete(hash);
    this.emit();
    return !r?.error;
  }

  // Loads every plug-in again (after the sandbox setting changes), keeping their settings.
  async reloadPlugins() {
    await this.keepPluginStates();
    this.pluginPlaced = new Map();
    await this.syncPlugins();
  }

  // The messages that give a fresh desktop engine this song, for an export through it (with
  // the plug-ins): a full sync into a recorder, leaving out what belongs to playing live (the
  // loop, the metronome, recording, inputs). Plug-ins go with their settings as they are now.
  // `world`: another song to render in its place (a frozen slot's, freeze.js).
  async offlineMessages({ freezing = null, world = null } = {}) {
    await this.sync(); // every sample is in the live engine, which the offline one shares
    await this.keepPluginStates();
    const rec = new MessageRecorder(this.engine);
    const s = Object.assign(Object.create(Object.getPrototypeOf(this)), this, {
      engine: rec, syncing: null, emit: () => {}, offline: true, freezing, ...(world ? { world, numbers: new Map(this.numbers) } : {}),
      placed: new Map(), midiPlaced: new Map(), pluginPlaced: new Map(), pluginErrors: new Map(),
      pluginEditors: new Set(), pluginAra: new Map(this.pluginAra), araKey: null, autoPlaced: new PlacedByLane(), plugAutoPlaced: new Map(), routePlaced: new Map(), monitorPlaced: new Map(), extPlaced: new Map(),
      timingKey: null, timingTempo: null, // the offline engine starts with no tempo
    });
    await s.syncNow();
    const live = new Set(['punch', 'loop', 'metronome', 'countin', 'record', 'offset', 'arm', 'monitor', 'input', 'seek', 'play', 'stop', 'spectrum', 'editor', 'note', 'audition', 'control', 'midimapped', 'miditargets']);
    return rec.messages.filter((m) => !live.has(m.type));
  }

  // Reads every plug-in's settings into the song (before saving).
  async keepPluginStates() {
    if (!this.engine.native) return;
    for (const t of this.owners()) {
      if (t.frozen) continue; // its plug-ins aren't loaded; their settings are in the song
      for (const p of t.plugins) {
        if (this.pluginErrors.has(`${t.lane}:${p.slot}`)) continue;
        if (this.pluginCrashed.has(`${t.lane}:${p.slot}`)) continue; // the song keeps what it had
        const bytes = await this.engine.pluginState(t.lane, p.slot);
        if (bytes?.length) this.keepQuietly({ cmd: 'setPluginState', lane: t.lane, slot: p.slot, state: toBase64(bytes) });
      }
      for (const c of L.chainPlugins(t)) {
        const key = `${c.lane}:-1`;
        if (this.pluginErrors.has(key) || this.pluginCrashed.has(key)) continue;
        const bytes = await this.engine.pluginState(c.lane, -1);
        if (bytes?.length) this.keepQuietly({ cmd: 'setChainPluginState', lane: t.lane, rack: c.rack, index: c.chain, state: toBase64(bytes) });
      }
    }
  }

  // A device command (docs/song.md "Devices") as no undo step; without the Rust song (tests in
  // node), lite.js's own edit.
  keepQuietly(cmd) {
    if (this.store) { this.keepQuiet(); return this.store.applyQuiet(cmd); }
    const { cmd: name, lane, slot, rack, index, state } = cmd;
    return name === 'setPluginState' ? L.setPluginState(this.world, this.roomId, lane, slot, state) : L.setChainPluginState(this.world, this.roomId, lane, rack, index, state);
  }

  snapshot() {
    return JSON.stringify({ room: this.room, items: M.itemsIn(this.world, this.roomId) });
  }

  restore(text) {
    const { room, items } = JSON.parse(text);
    this.world.rooms = this.world.rooms.map((r) => (r.id === room.id ? room : r));
    this.world.items = [...this.world.items.filter((i) => i.room !== room.id), ...items];
  }

  // A change made live, as a MIDI controller turns a knob: shown at once and heard through
  // `push` (which tells the engine just what changed, cheaply); kept as one undo step, and the
  // engine brought fully in line, when it settles (settle(), or the next change).
  // `throttle`: the page is redrawn at most every LIVE_EMIT_MS for this change (the engine
  // still gets every one through `push`): a controller's glide moves a value every frame, and
  // each redraw of everything costs milliseconds. The last step of a glide redraws at once.
  live(label, fn, push, throttle = false) {
    if (!this.liveStep) this.liveStep = { label };
    const sources = this.roomId ? L.frozenSources(this.world, this.roomId) : null;
    const was = sources?.size ? this.snapshot() : null;
    const result = fn(this.world, this.roomId);
    if (was && this.refuseFrozen(sources, was)) return null;
    this.dirty = true;
    if (throttle) {
      this.liveEmit ||= setTimeout(() => { this.liveEmit = 0; this.emit(); }, LIVE_EMIT_MS);
    } else {
      clearTimeout(this.liveEmit);
      this.liveEmit = 0;
      this.emit();
    }
    push?.(this);
    return result;
  }

  // A live change's edits (made on the page's copy) handed to Rust as one undo step, with the
  // Rust commands `cmds` (what the gesture wrote when it ended: a recorded pass) in it.
  settle(cmds = null) {
    const s = this.liveStep;
    this.liveStep = null;
    if (!s || !this.store) return;
    this.store.begin(s.label);
    try {
      this.store.push();
      if (cmds?.length) this.store.apply(cmds.map((c) => ({ ...c, label: s.label })));
    } finally {
      if (this.store.end()) {
        this.keepStep({ label: s.label });
        this.sync();
      }
    }
  }

  // A new undo step (Rust made it): what the page keeps of it.
  keepStep(step) {
    this.undos.push(step);
    if (this.undos.length > UNDO_LIMIT) this.undos.shift();
    this.redos = [];
  }

  // Edits made on the page's copy outside any step (a plug-in's settings read back, a render
  // setting) handed to Rust without making one.
  // Only the room's fields when `lists` is false (a quick look before a Rust command). An edit
  // that moved entries of a list would make the steps before it no longer apply where they
  // did, so it becomes an undo step of its own (QUIET_STEP): the history is kept.
  keepQuiet({ lists = true } = {}) {
    if (!this.store) return false;
    this.settle();
    // (With no history yet, nothing can stop applying: it stays out of the history.)
    const history = this.undos.length > 0 || this.redos.length > 0;
    const done = this.store.push({ quiet: true, lists, stepIfMoved: history ? QUIET_STEP : null });
    if (done === 'step') this.keepStep({ label: QUIET_STEP });
    return !!done;
  }

  // Rust found the history no longer applies to the song and dropped it (an undo or redo it
  // couldn't make): none here either, and the person is told (onHistoryReset) and the count
  // goes in Report a problem.
  historyLost() {
    this.undos = [];
    this.redos = [];
    this.historyResets = (this.historyResets || 0) + 1;
    this.onHistoryReset?.();
  }

  // A tempo from outside (MIDI clock in, Ableton Link), as Live follows one: applied live and
  // never an undo step while it follows (a clock moves it every few beats, and each step would
  // push real edits out of the history). `label` names the step endFollow leaves.
  // While recording the tempo is held, not refused (the takes keep the beat they are played
  // to; the phase lock carries the beat meanwhile) and lands once recording stops (see
  // releaseFollow). Returns whether the song now has that tempo.
  followTempo(bpm, label = 'Tempo (sync)') {
    if (!this.roomId || !(bpm > 0)) return false;
    const was = this.tempo();
    if (Math.abs(was.bpm - bpm) < 0.005 && !was.points?.length) { this.followHeld = null; return true; }
    if (this.tempoLocked?.()) { this.followHeld = { bpm, label }; return false; }
    this.followHeld = null;
    this.settle();
    this.following ||= { label, bpm: was.bpm };
    // Rust's setTempo without a step (no compare of the copy: the copy follows its ops).
    const changes = { bpm: Math.round(bpm * 1000) / 1000 };
    if (this.store) { this.keepQuiet({ lists: false }); this.store.applyQuiet({ cmd: 'setTempo', changes }); } else L.setTempo(this.world, this.roomId, changes);
    this.dirty = true;
    this.liveEmit ||= setTimeout(() => { this.liveEmit = 0; this.emit(); }, LIVE_EMIT_MS);
    // The tempo now (the playhead keeps its beat); the clips that moved with their beats soon.
    this.sendTiming(this.tempo());
    this.syncSoon();
    return true;
  }

  // A tempo held while recording, applied now that recording stopped; true if there was one.
  releaseFollow() {
    const h = this.followHeld;
    if (!h || this.tempoLocked?.()) return false;
    return this.followTempo(h.bpm, h.label);
  }

  // Following stopped (the clock or Link switched off): one undo step back to the tempo the
  // song had when following began, or none if it ends where it began. The step keeps every
  // edit made meanwhile: it is the song as it is, at the old tempo.
  endFollow() {
    const f = this.following;
    this.following = null;
    this.followHeld = null;
    if (!f || !this.roomId || Math.abs(this.tempo().bpm - f.bpm) < 0.005) return false;
    this.settle();
    this.keepQuiet();
    // Rust's endFollow: one step from the song at the old tempo to the song as it is.
    this.store.begin(f.label);
    this.store.apply({ cmd: 'endFollow', bpm: f.bpm, label: f.label });
    if (this.store.end()) this.keepStep({ label: f.label });
    this.emit();
    return true;
  }

  // A frozen track's clips, slots, instrument and devices can't be edited (Live greys them):
  // the frozen recording would not follow. If the change just made (from `before`, a
  // snapshot of the page's copy, for a live change; otherwise the step under way in Rust;
  // `sources`: frozenSources then) edited one, it is taken back and onFrozenEdit told (the
  // page offers Unfreeze); true when refused. The one place every edit passes.
  refuseFrozen(sources, before = null) {
    if (!sources?.size) return false;
    const lane = L.frozenEdit(sources, L.frozenSources(this.world, this.roomId));
    if (lane == null) return false;
    if (before != null) this.restore(before);
    else this.store.abort();
    this.emit();
    this.onFrozenEdit?.(lane);
    return true;
  }

  // Makes a change to the song as one undoable step: `fn(world, roomId)` edits the page's
  // copy, and what it changed goes to Rust (songstore.js push) as the step.
  async change(label, fn) {
    if (!this.store) return fn(this.world, this.roomId);
    return this.step1(label, true, () => {
      this.ranRust = false;
      const result = fn(this.world, this.roomId);
      return { result, changed: this.store.push() || this.ranRust };
    });
  }

  // Track Delay (M29 W1; a return's too, M30): track `lane` heard `ms` later (negative: earlier), as one undo step
  // through Rust's setTrackDelay (nothing when it already has that delay).
  async setTrackDelay(lane, ms) {
    const t = L.isReturnLane(lane) ? this.returns()[lane - L.RETURN_LANE] : this.tracks()[lane];
    const v = L.trackDelayOf(ms);
    if (!t || v === L.trackDelayOf(t.trackDelay)) return null;
    return this.command('Track Delay', { cmd: 'setTrackDelay', lane, ms: v });
  }

  // A Rust command inside a change (`fn` of change()): what the change edited in JS so far goes
  // to Rust first, then the command runs in the same step and the copy follows it. Returns its
  // answer (a track command's, unwrapped: trackAnswer).
  rust(cmd) {
    this.store.push();
    this.ranRust = true;
    return this.trackAnswer(this.store.apply(cmd));
  }

  // A question about the song that Rust answers (Song::read's `ask`: ripple-song cmd/place.rs,
  // docs/song.md): the copy's edits made outside a step go over first (`fresh`), so it answers
  // about what the page shows. Null without the Rust song.
  ask(q, { fresh = true } = {}) {
    if (!this.store) return null;
    if (fresh) this.keepQuiet();
    return this.store.rs.read(q);
  }

  // A track command's answer ({ value, relanes }: ripple-song tracks.rs) as the page takes it:
  // its renumberings noted (relaneNow moves the engine's tracks with them), its value returned.
  trackAnswer(r) {
    if (Array.isArray(r)) return r.map((x) => this.trackAnswer(x));
    if (!r || typeof r !== 'object' || !('relanes' in r) || !('value' in r)) return r;
    L.noteRelanes(this.world, this.roomId, r.relanes);
    return r.value;
  }

  // Mixer and routing fields of tracks (`list`: [[lane, changes], ...]) as one step: Rust's
  // setTrack, setReturn (a return's lane) and setMaster (the master's); other fields through
  // lite.js's setTrack.
  async setTracks(label, list) {
    const cmd = ([lane, changes]) => {
      const fits = (keys) => Object.keys(changes).every((k) => keys.has(k));
      if (L.isTrackLane(lane)) return fits(L.MIXER_KEYS) ? { cmd: 'setTrack', lane, changes } : null;
      if (L.isReturnLane(lane)) return fits(RETURN_KEYS) ? { cmd: 'setReturn', index: lane - L.RETURN_LANE, changes } : null;
      if (L.isMasterLane(lane)) return fits(MASTER_KEYS) ? { cmd: 'setMaster', changes } : null;
      return null;
    };
    const cmds = list.map(cmd);
    if (!this.store || cmds.some((c) => !c)) {
      return this.change(label, (w, r) => { let out = null; for (const [lane, c] of list) out = L.setTrack(w, r, lane, c); return out; });
    }
    return this.command(label, cmds);
  }
  setTrack(label, lane, changes) { return this.setTracks(label, [[lane, changes]]); }

  // M30 (ripple-song cmd/returns.rs): a return's mixer fields, the master's, a return added
  // (`kind` 'reverb' or 'delay'; resolves with its index, or null at the most) or taken away.
  setReturn(label, index, changes) { return this.setTracks(label, [[L.RETURN_LANE + index, changes]]); }
  setMaster(label, changes) { return this.setTracks(label, [[L.MASTER_LANE, changes]]); }
  addReturn(kind = 'reverb') {
    if (!this.store) return this.change('Add return track', (w, r) => L.addReturn(w, r, kind));
    return this.command('Add return track', { cmd: 'addReturn', kind });
  }
  removeReturn(index) {
    if (!this.store) return this.change('Remove return', (w, r) => L.removeReturn(w, r, index));
    return this.command('Remove return', { cmd: 'removeReturn', index });
  }

  // Freeze and Flatten (M30, ripple-song cmd/freeze.rs): track `lane` frozen with its render
  // (`frozen`; `members`: a group's tracks' renders) or unfrozen (null); a frozen track
  // flattened (`seconds`: its recording's length), resolving with its new clip (or true).
  // Inside a change() (bounce.js) the same commands go through song.rust.
  setFrozen(label, lane, frozen, members = {}) {
    if (!this.store) return this.change(label, (w, r) => L.setFrozen(w, r, lane, frozen, members));
    this.keepQuiet({ lists: true }); // the clips the freeze was made from, as the copy has them
    return this.command(label, { cmd: 'setFrozen', lane, frozen, members });
  }
  flattenTrack(label, lane, seconds) {
    const c = { cmd: 'flattenTrack', lane, ...(seconds != null ? { seconds } : {}) };
    if (!this.store) return this.change(label, (w, r) => L.flattenTrack(w, r, lane, seconds != null ? { seconds } : {}));
    this.keepQuiet({ lists: true }); // its clips (to the bin), as the copy has them
    return this.command(label, c);
  }

  // A Rust command (docs/song.md; or a list of them) as one undoable step, the page's copy
  // following what it changed. Returns what the command returns. `then(result)`: the page's own
  // state set from it inside the step, before anything is drawn (a new track selected); it
  // doesn't edit the song (no compare of the copy follows, as change() makes).
  async command(label, cmd, then = null) {
    return this.step1(label, false, () => {
      const result = this.trackAnswer(this.store.apply(Array.isArray(cmd) ? cmd.map((c) => ({ ...c, label })) : { ...cmd, label }));
      then?.(result);
      return { result, changed: true };
    });
  }

  // Rust commands and then an edit in JS (`fn(world, roomId)`, of a family not yet in Rust:
  // the automation that moves with clips) as one undoable step. Returns what the commands return
  // (a track command's unwrapped: trackAnswer).
  async commandAnd(label, cmd, fn) {
    return this.step1(label, true, () => {
      const result = this.trackAnswer(this.store.apply(Array.isArray(cmd) ? cmd.map((c) => ({ ...c, label })) : { ...cmd, label }));
      fn(this.world, this.roomId, result);
      this.store.push();
      return { result, changed: true };
    });
  }

  // An edit in JS (`fn`, as change() takes; may be null) and then Rust commands, as one undoable
  // step. Returns what `fn` returns, or (with no `fn`) what the commands return.
  async edit(label, fn, cmds) {
    if (!cmds.length) return fn ? this.change(label, fn) : null;
    return this.step1(label, true, () => {
      const out = fn ? fn(this.world, this.roomId) : undefined;
      if (fn) this.store.push();
      const result = this.store.apply(cmds.map((c) => ({ ...c, label })));
      return { result: fn ? out : cmds.length === 1 ? result[0] : result, changed: true };
    });
  }

  // An edit in JS (`fn`, of a family not yet in Rust) and then a Rust command `cmd`, as one
  // undoable step. Returns what the command returns.
  async editThen(label, fn, cmd) {
    return this.step1(label, true, () => {
      fn(this.world, this.roomId);
      this.store.push();
      return { result: this.trackAnswer(this.store.apply({ ...cmd, label })), changed: true };
    });
  }

  // Envelopes written ([[lane, key, points], ...], core/lite.js setAutomation) as one undoable
  // step, after `fn` (an edit in JS, or null) and the Rust commands `cmds` (e.g. the clips'
  // moves the envelopes follow): ripple-song's setAutomation, a track's (M29), a return's or the
  // master's (M30).
  async writeAutomation(label, writes, fn = null, cmds = []) {
    if (!this.store) return this.change(label, (w, r) => { const out = fn?.(w, r); for (const [l, k, p] of writes) L.setAutomation(w, r, l, k, p); return out; });
    const all = [...cmds, ...writes.map(([lane, key, points]) => ({ cmd: 'setAutomation', lane, key, points }))];
    // A pass recorded while a controller's glide is under way joins its live step.
    if (this.liveStep) {
      this.liveStep.label = label;
      if (fn) this.live(label, fn);
      this.settle(all);
      return null;
    }
    return this.edit(label, fn, all);
  }

  // A Rust command written as a gesture ends (a recorded pass): its own undo step, or, while a
  // live change is under way (a controller's glide), part of that one, named `label`.
  commandLive(label, cmd) {
    if (!this.liveStep || !this.store) return this.command(label, cmd);
    this.liveStep.label = label;
    this.settle(Array.isArray(cmd) ? cmd : [cmd]);
    return Promise.resolve(null);
  }

  // One step: `run` makes it (in Rust, the copy in step) → { result, changed }. Refused (a
  // frozen track's edit, the beats moved while recording), it is taken back.
  // Edits made on the copy outside any step before it (`lists`: in the lists too) go to Rust
  // first, without one, so they aren't part of it.
  async step1(label, lists, run) {
    this.settle();
    this.keepQuiet({ lists });
    const tempo = this.roomId ? this.tempo() : null;
    const sources = this.roomId ? L.frozenSources(this.world, this.roomId) : null;
    L.takeRelanes(this.world); // only this change's renumberings count
    this.store.begin(label);
    let out;
    try {
      out = run();
    } catch (e) {
      this.store.discard(); // what the edit did to the copy before it threw
      this.store.abort();
      throw e;
    }
    const moves = L.takeRelanes(this.world);
    if (!out.changed) { this.store.end(); return out.result; }
    if (this.refuseFrozen(sources)) return null;
    // While recording, the beats stay where they are (as Live's warped clips do): a tempo
    // change would move the takes against what they were played to.
    if (tempo && this.tempoLocked?.() && L.movesBeats(tempo, this.tempo())) {
      this.store.abort();
      this.onTempoLocked?.();
      return null;
    }
    if (!this.store.end()) return out.result; // nothing changed after all
    // Recording MIDI only: the tempo may change, and what was played so far keeps its beats.
    if (tempo && this.onTempoMoved && L.movesBeats(tempo, this.tempo())) this.onTempoMoved(tempo, this.tempo());
    // Tracks renumbered: the engine moves them in one step (relaneNow), and so do undo and redo.
    const relane = moves.length && this.roomId ? L.relaneTable(moves, this.roomId, L.trackCount(this.world, this.roomId)) : null;
    this.keepStep({ label, ...(relane ? { relane } : {}) });
    this.dirty = true;
    if (relane) this.relaneNow(relane);
    this.emit();
    await this.sync(this.store.takeTouched());
    return out.result;
  }

  // The tracks were renumbered (`to`: old lane → new, core/lite.js relaneTable): the engine
  // moves each track as it is (EngineLink.relane), and what this side remembers sending each
  // lane moves with it, so the sync that follows sends only what really changed (the M21-M25
  // referees' O(1) renumbering: a 500-track insert no longer sends every track again). Only
  // between syncs (one under way reads lanes as they were); otherwise, or where the engine
  // can't, the sync sends everything renumbered, as before. Whether it was done.
  relaneNow(to) {
    if (this.offline || this.syncsWaiting > 0 || this.freezing != null || !this.engine.relane) return false;
    if (!this.engine.relane(to)) return false;
    const lane = (l) => relaneLane(to, l);
    const byLane = (m) => { const out = new Map(); for (const [k, v] of m) out.set(lane(k), v); return out; };
    const keyLane = (k, sep) => { const i = k.indexOf(sep); return i < 0 ? k : `${lane(Number(k.slice(0, i)))}${k.slice(i)}`; };
    const byKey = (m, sep) => { const out = new Map(); for (const [k, v] of m) out.set(keyLane(k, sep), v); return out; };
    // Clips go with their tracks: their keys (which start with the lane) say the new one, so
    // the sync doesn't take them off and put them back.
    const rekey = (k, was, now, sep) => (typeof k === 'string' && k.startsWith(`${was}${sep}`) ? `${now}${sep}${k.slice(String(was).length + sep.length)}` : k);
    for (const [id, v] of this.placed) {
      if (!Number.isInteger(v?.lane) || lane(v.lane) === v.lane) continue;
      const now = lane(v.lane);
      this.placed.set(id, { ...v, lane: now, key: rekey(v.key, v.lane, now, '|'), ...(v.liveKey ? { liveKey: rekey(v.liveKey, v.lane, now, '|') } : {}) });
    }
    for (const [id, v] of this.midiPlaced) {
      if (!Number.isInteger(v?.lane) || lane(v.lane) === v.lane) continue;
      const now = lane(v.lane);
      this.midiPlaced.set(id, { ...v, lane: now, key: rekey(v.key, `[${v.lane}`, `[${now}`, ',') });
    }
    this.pluginPlaced = byKey(this.pluginPlaced, ':');
    this.pluginErrors = byKey(this.pluginErrors, ':');
    this.pluginAra = byKey(this.pluginAra, ':');
    this.pluginEditors = new Set([...this.pluginEditors].map((k) => keyLane(k, ':')));
    this.pluginCrashed = new Set([...this.pluginCrashed].map((k) => keyLane(k, ':')));
    const auto = new PlacedByLane();
    for (const [k, v] of this.autoPlaced) auto.set(keyLane(k, ':'), v);
    this.autoPlaced = auto;
    this.plugAutoPlaced = byKey(this.plugAutoPlaced, '|');
    for (const k of ['routePlaced', 'monitorPlaced', 'extPlaced', 'laneSynced']) if (this[k]) this[k] = byLane(this[k]);
    if (this.chainLanes) {
      const out = new Map();
      for (const [l, list] of this.chainLanes) out.set(lane(l), list.map(lane));
      this.chainLanes = out;
    }
    return true;
  }

  async undo() { return this.step(true); }
  async redo() { return this.step(false); }
  // Rust's exact undo (or redo); the page's copy follows the ops it applied.
  async step(undo) {
    this.settle(); // (a live change becomes a step first, which clears what could be redone)
    const from = undo ? this.undos : this.redos, to = undo ? this.redos : this.undos;
    const s = from.at(-1);
    if (!s || !this.store) return null;
    const was = this.roomId ? this.tempo() : null;
    if ((undo ? this.store.undo() : this.store.redo()) == null) {
      this.historyLost();
      this.emit();
      return null;
    }
    from.pop();
    to.push(s);
    // An undo that would move the beats waits until recording stops.
    if (this.tempoLocked?.() && was && L.movesBeats(was, this.tempo())) {
      if (undo) this.store.redo();
      else this.store.undo();
      to.pop();
      from.push(s);
      this.onTempoLocked?.();
      return null;
    }
    // A step that renumbered the tracks: undone, they go back; redone, they move again.
    if (s.relane) this.relaneNow(undo ? L.relaneInverse(s.relane) : s.relane);
    if (was && this.onTempoMoved && L.movesBeats(was, this.tempo())) this.onTempoMoved(was, this.tempo());
    this.dirty = true;
    this.emit();
    await this.sync(this.store.takeTouched());
    return s.label;
  }

  // Adds an audio file as a new clip at `at` seconds on track `lane`.
  // Keeps a file's bytes with the song (saved in the .ripple file); returns its media id.
  async addFile(bytes, mime) {
    const id = M.newId('m');
    this.files[id] = { mime, data: toBase64(bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes)) };
    return id;
  }

  // Keeps a file under a fixed media id (the browser's factory sounds: the same sound is the
  // same id, so loading it twice keeps one copy).
  async addFileAs(id, bytes, mime) {
    if (!this.files[id]) this.files[id] = { mime, data: toBase64(bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes)) };
    return id;
  }

  // Keeps an audio file with the song for a Sampler or a pad: its media id and name, or an
  // Error's message for people if it isn't audio.
  async addSampleFile(file) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const id = M.newId('m');
    this.files[id] = { mime: file.type || 'audio/wav', data: toBase64(bytes) };
    const a = await this.media(id);
    if (!a) { delete this.files[id]; this.audio.delete(id); throw new Error(`${file.name} isn't audio this browser can read.`); }
    return { media: id, name: file.name.replace(/\.[a-z0-9]+$/i, '').slice(0, 80) };
  }

  async importFile(file, lane, at) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const id = M.newId('m');
    this.files[id] = { mime: file.type || 'audio/wav', data: toBase64(bytes) };
    const a = await this.media(id);
    if (!a) { delete this.files[id]; this.audio.delete(id); throw new Error(`${file.name} isn't audio this browser can read.`); }
    // A file with a clear beat warps to the song's tempo, like Ableton's auto-warp of loops.
    const b = a.buffer;
    const bl = b.getChannelData(0), br = b.numberOfChannels > 1 ? b.getChannelData(1) : bl;
    const bpm = a.seconds <= 600 ? await this.engine.detectTempo(bl, br).catch(() => null) : null;
    // A long one (30 s or more: a played song, not a loop) also gets a warp marker on every
    // bar, where its beats really are, so it keeps time with the song where the players drifted
    // (Ableton's auto-warp of long samples).
    const markers = bpm && a.seconds >= AUTO_WARP_SECONDS ? await this.autoWarp(id, bpm).catch(() => []) : [];
    return this.addClip({
      lane, at, media: id, mime: this.files[id].mime, seconds: Math.round(a.seconds * 1000) / 1000,
      takeName: 'Take 1', text: file.name.replace(/\.[a-z0-9]+$/i, ''),
      ...(bpm ? { warp: { on: true, bpm, ...(markers.length ? { markers } : {}) } } : {}),
    });
  }

  // An audio clip of a file the song keeps (`media`), as one undo step (Rust's addClip: never
  // onto a group track; `warp`: its warp settings). { lane, at, media, mime, seconds, takeName,
  // text, warp? } → the clip's item.
  async addClip(clip, label = 'Add audio') {
    return (await this.addClips([clip], label))?.[0] ?? null;
  }
  // Several, as one step; their items.
  async addClips(clips, label = 'Add audio') {
    const n = this.world.items.length;
    const done = await this.command(label, clips.map((c) => ({ cmd: 'addClip', ...c })));
    return done === null ? null : this.world.items.slice(n);
  }

  // Auto-warp markers for recording `media` at `bpm` ([{ s, b }]), from its beats and hits.
  async autoWarp(media, bpm) {
    const a = await this.media(media);
    if (!a?.buffer) return [];
    const b = a.buffer, left = b.getChannelData(0), right = b.numberOfChannels > 1 ? b.getChannelData(1) : left;
    const hits = await this.transients(media);
    return this.engine.autoWarp(media, left, right, { bpm, hits, beatsPerBar: 4 });
  }

  // Keeps recorded audio with the song as 48 kHz 32-bit float WAV and hands it to the engine:
  // { media, mime, seconds }.
  async keepAudio(left, right) {
    const mono = same(left, right);
    const id = M.newId('m');
    this.files[id] = { mime: 'audio/wav', data: toBase64(wavFloat32(left, mono ? null : right)) };
    // The engine already has the audio's shape; hand it over without decoding the WAV again.
    const buffer = await this.engine.bufferOf(left, right);
    this.audio.set(id, this.engine.addSample(buffer).then((sample) => ({ sample, peaks: peaksOf(buffer), seconds: buffer.duration, buffer })));
    return { media: id, mime: 'audio/wav', seconds: Math.round((left.length / RATE) * 1000) / 1000 };
  }

  // Adds recorded takes ({ track, start (frames), left, right }) as clips, one undo step.
  // The audio is kept as 48 kHz 32-bit float WAV, the standard project format. With `loop`
  // ({ start, end } frames: the loop was on while recording), a track that recorded two passes
  // or more gets one recording with a take per pass (take lanes, shown), playing the last.
  async addRecordings(takes, loop = null) {
    const { groups, plain } = loop ? splitPasses(takes, loop) : { groups: [], plain: takes };
    const keep = (left, right) => this.keepAudio(left, right);
    const placed = [];
    for (const t of plain) {
      if (!t.left.length) continue;
      placed.push({ ...(await keep(t.left, t.right)), lane: t.track, at: Math.round((t.start / RATE) * 1000) / 1000 });
    }
    const looped = [];
    for (const g of groups) {
      const list = [];
      for (const [i, t] of g.takes.entries()) list.push({ ...(await keep(t.left, t.right)), name: `Take ${i + 1}` });
      looped.push({ lane: g.track, at: g.at / RATE, takes: list });
    }
    if (!placed.length && !looped.length) return [];
    const count = this.audioClips().length;
    // Recordings are played in time with the song, so they warp at its tempo from the start.
    const bpm = this.tempo().bpm;
    const many = placed.length + looped.length > 1;
    // Plain takes: Rust's addClip each, warped at the song's tempo.
    if (!looped.length) {
      return this.addClips(placed.map((p, i) => ({
        lane: p.lane, at: p.at, media: p.media, mime: p.mime, seconds: p.seconds, takeName: 'Take 1', text: `Recording ${count + i + 1}`, warp: { on: true, bpm },
      })), many ? 'Record takes' : 'Record');
    }
    // Take groups (Rust's addTakeGroup) with the plain takes; their tracks show take lanes.
    const cmds = [
      ...placed.map((p, i) => ({
        cmd: 'addClip', lane: p.lane, at: p.at, media: p.media, mime: p.mime, seconds: p.seconds, takeName: 'Take 1', text: `Recording ${count + i + 1}`, warp: { on: true, bpm },
      })),
      ...looped.map((g, i) => ({ cmd: 'addTakeGroup', lane: g.lane, at: g.at, takes: g.takes, text: `Recording ${count + placed.length + i + 1}`, bpm })),
    ];
    const made = await this.command('Loop record', [...cmds, ...looped.map((g) => ({ cmd: 'setTrack', lane: g.lane, changes: { takeLanes: true } }))]);
    return made?.slice(0, cmds.length);
  }

  // What an export renders: every clip with its audio, the tracks' settings and the master,
  // from `start` to `end` seconds. See render.js.
  async renderJob(start, end) {
    const samples = [];
    const index = new Map();
    const clips = [];
    const keep = (k, b) => {
      if (!index.has(k)) {
        index.set(k, samples.length);
        samples.push({ left: b.getChannelData(0).slice(), right: (b.numberOfChannels > 1 ? b.getChannelData(1) : b.getChannelData(0)).slice() });
      }
      return index.get(k);
    };
    for (const e of engineClips(this.playedAudioClips(), this.tempo())) {
      const c = e.c;
      const a = await this.played(c);
      if (!a?.buffer) continue;
      const k = needsRender(c) ? this.renderKey(c) : `${c.media}@1`;
      keep(k, a.buffer);
      const { c: _, start: at, ...rest } = e;
      clips.push({ track: c.lane, sample: index.get(k), start: at, ...rest, lane: c.lane, id: c.id });
    }
    const tracks = this.engineTracks().map(this.withMidiFx.bind(this)).map((t) => ({ midifx: t.midifx, lane: t.lane, gain: t.gain, pan: t.pan, mute: t.mute, solo: t.solo, active: t.active, ...(L.sendsOnly(t) ? { sendsOnly: true } : {}), ...(t.trackDelay ? { trackDelay: t.trackDelay } : {}), sends: t.sends, sendsPre: t.sendsPre, eq: t.eq, comp: t.comp, saturator: t.saturator, gate: t.gate, utility: t.utility, autoFilter: t.autoFilter, chorus: t.chorus, phaser: t.phaser, reverb: t.reverb, delay: t.delay, multiband: t.multiband, glue: t.glue, limiter: t.limiter, eq8: t.eq8, redux: t.redux, chain: t.chain, output: t.output, route: L.routeOf(t), instrument: t.instrument, instrumentKind: t.instrumentKind, drift: t.drift, fm: t.fm, devicesMsg: L.devicesMessage(t.devices, this.engine.slotsOf?.(t.lane) || new L.DeviceSlots(), t.devCtx) }));
    // The Sampler's and the pads' samples, by their index in `samples`.
    const samplers = [], pads = [], wavetables = [], zones = [], instruments = [];
    for (const t of this.engineTracks()) {
      for (const x of L.instrumentTargets(t)) {
        if (x.off) continue;
        const inst = { track: x.lane, synth: x.synth, kind: x.kind, settings: x.settings };
        // A sample a registered instrument plays (the Granulator's) rides with it.
        if (L.INSTRUMENTS[x.kind]?.media && x.settings.media) {
          const a = await this.media(x.settings.media);
          if (a?.buffer) inst.sample = keep(`${x.settings.media}@1`, a.buffer);
        }
        instruments.push(inst);
        if (x.kind === 'wavetable') {
          const idx = [];
          for (const o of x.settings.osc) {
            const a = o.table === 'user' && o.media ? await this.wavetableMedia(o.media) : null;
            idx.push(a ? keep(`wt:${o.media}`, { numberOfChannels: 1, getChannelData: () => a.data }) : null);
          }
          wavetables.push({ track: x.lane, settings: x.settings, samples: idx });
        } else if (x.kind === 'sampler') {
          const s = x.settings;
          const a = s.media ? await this.media(s.media) : null;
          if (a?.buffer) samplers.push({ track: x.lane, sample: keep(`${s.media}@1`, a.buffer), settings: s });
          else samplers.push({ track: x.lane, sample: null, settings: s });
          for (let i = 0; i < s.zones.length; i++) {
            const z = s.zones[i];
            const za = await this.media(z.media);
            if (za?.buffer) zones.push({ track: x.lane, zone: i, sample: keep(`${z.media}@1`, za.buffer), settings: z });
          }
        } else if (x.kind === 'drums') {
          for (let i = 0; i < x.pads.length; i++) {
            const p = x.pads[i];
            const a = p.media ? await this.media(p.media) : null;
            if (a?.buffer) pads.push({ track: x.lane, pad: i, sample: keep(`${p.media}@1`, a.buffer), settings: p });
          }
        }
      }
    }
    const midi = this.playedMidiClips().map((c) => ({
      track: c.lane, start: Math.round(c.at * RATE), len: Math.round(c.len * RATE),
      notes: c.notes.map((n) => L.noteFrames(n, RATE)),
      controls: controlFrames(c.controls),
    }));
    const tempo = this.tempo();
    const midiClips = this.playedMidiClips();
    const automation = this.engineTracks().flatMap((t) => {
      const clips = midiClips.filter((c) => c.lane === t.lane).map((c) => (c.envelopes ? { ...c, envelopes: Object.fromEntries(Object.entries(c.envelopes).map(([k, v]) => [L.resolveKey(t, k), v])) } : c));
      return this.autoTargets(t, clips).map(({ key, param }) => ({ param, points: A.playedAutomation(t.automation[key], key, clips, tempo) }))
        .filter(({ points }) => points.length).map(({ param, points }) => ({
          track: t.lane, param, points: points.map(([s, v, c]) => [Math.round(s * RATE), v, c || 0]),
        }));
    });
    // Return tracks' automation, as tracks' (their devices by the live engine's slots, which
    // their chains are sent with too).
    const frames = (points) => points.map(([s, v, c]) => [Math.round(s * RATE), v, c || 0]);
    const returns = this.returns().map((r) => {
      const devicesMsg = L.devicesMessage(r.devices, this.engine.slotsOf?.(r.lane) || new L.DeviceSlots(), this.withMidiFx(r).devCtx);
      for (const { key, param } of this.ownerTargets(r)) if (r.automation[key]?.length) automation.push({ track: r.lane, param, points: frames(r.automation[key]) });
      return { ...r, devicesMsg };
    });
    // The master's goes with its chain (render.js applyMasterFx), so a pass over a pre-master
    // render plays it too: `auto` in timeline frames, `autoAt` the frame the render starts on,
    // `slots` its devices' engine slots.
    const master = L.masterOf(this.room);
    // Hybrid Reverbs' own impulse responses, by their owners' engine slots.
    const irs = [];
    for (const o of [...this.engineTracks(), ...this.returns(), { lane: L.MASTER_LANE, devices: L.masterDevices(master) }]) {
      const slots = this.engine.slotsOf?.(o.lane);
      for (const d of L.flatDevices(o.devices || [])) {
        if (d.kind !== 'hybrid' || d.space !== 'user' || !d.ir || slots?.slot(d.id) == null) continue;
        const a = await this.media(d.ir);
        if (a?.buffer) irs.push({ track: o.lane, slot: slots.slot(d.id), sample: keep(`${d.ir}@1`, a.buffer) });
      }
    }
    const masterFx = {
      ...master,
      slots: [...(this.engine.slotsOf?.(L.MASTER_LANE)?.map || [])],
      auto: this.ownerTargets(master).filter(({ key }) => master.automation[key]?.length).map(({ key, param }) => ({ param, points: frames(master.automation[key]) })),
      autoAt: Math.round(start * RATE),
    };
    return {
      tracks, samples, clips, midi, automation, samplers, pads, wavetables, zones, instruments, irs, master: master.gain, crossfader: master.crossfader, masterFx, returns,
      tempo: { bpm: tempo.bpm, beats: tempo.beats, unit: L.meterUnit(tempo.unit), offset: Math.round(tempo.startOffset * RATE) },
      tempoMap: tempoMapMessage(tempo),
      start: Math.round(start * RATE), end: Math.round(end * RATE),
      pd: await pdJobOf(this.engine, this.world, this.roomId), // the song's patches (render.js)
    };
  }

  // Every file the song uses: its recordings, and those only the session's slots or the
  // instruments play.
  usedMedia() {
    return new Set([...M.mediaOf(this.world, this.roomId), ...L.sessionMedia(this.room), ...L.instrumentMedia(this.world, this.roomId)]);
  }

  // Puts a saved version of this song (autosave.js loadVersion: { room, items, links,
  // comments, files, name }) in place of the song as it is, as one undoable step: the
  // version's audio joins the song's files (nothing is lost; undo brings the song back).
  async restoreVersion(v) {
    if (!v?.room || v.room.id !== this.roomId) return null;
    for (const [id, f] of Object.entries(v.files || {})) if (!this.files[id]) this.files[id] = f;
    this.replaced = (this.replaced || 0) + 1;
    return this.change(`Restore version "${v.name || 'Version'}"`, (w, roomId) => {
      const room = structuredClone(v.room);
      w.rooms = w.rooms.map((r) => (r.id === roomId ? room : r));
      w.items = [...w.items.filter((i) => i.room !== roomId), ...structuredClone(v.items || [])];
      w.links = [...w.links.filter((l) => l.room !== roomId), ...structuredClone(v.links || [])];
      w.comments = [...w.comments.filter((c) => c.room !== roomId), ...structuredClone(v.comments || [])];
      return room;
    });
  }

  // What autosave.js keeps: the song as a .ripple file holds it, its files by id.
  autosaveState() {
    return {
      title: this.room?.title || 'Untitled', room: this.room, items: M.itemsIn(this.world, this.roomId),
      links: M.linksIn(this.world, this.roomId), comments: M.commentsIn(this.world, this.roomId),
      media: [...this.usedMedia()].filter((id) => this.files[id]),
    };
  }

  // The song as a .ripple file: what Flowstate opens.
  // Written by Rust (every field kept, those no app here knows too); the files the song uses
  // from the page.
  save() {
    this.keepQuiet(); // edits made outside any step (plug-in settings read back)
    const used = this.usedMedia();
    const files = Object.fromEntries(Object.entries(this.files).filter(([k]) => used.has(k)));
    const text = this.store.save(files);
    this.dirty = false;
    this.emit();
    return { name: fileName(this.room.title), text };
  }
}
