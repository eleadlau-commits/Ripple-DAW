// Ripple Lite's view of a song: tracks, clips and tempo, read from and written to the same song
// format Flowstate uses (model.js, format 2). Lite only adds fields, never renames one:
//
//   room.tracks  [{ lane, name?, color?, gain?, pan?, mute?, solo?, sends?, sendsPre?, eq?, comp? }]
//                only lanes someone changed; sends [A, B, ...] linear 0..1, one per return (up
//                to MAX_RETURNS); sendsPre [bool, ...]: that send is before the fader (else after);
//                eq { on, cut, lowFreq, low, midFreq, mid, midQ, highFreq, high } (Hz, dB);
//                comp { on, threshold, ratio, attack, release, knee, makeup } (dB, ms)
//   room.returns [{ gain, pan, mute, reverb }, { gain, pan, mute, delay }]   A and B, as older
//                songs have them; a return may also have name, color, solo, sends, sendsPre (to
//                later returns only), eq, comp, saturator, gate, utility, reverb, delay,
//                autoFilter, chorus, phaser, multiband, chain (its devices in order) and plugins,
//                as a track's. Up to MAX_RETURNS; none saved: A (reverb) and B (delay). An entry
//                without a chain is an older song's: A runs the reverb, B the delay.
//   track and return  reverb { on, size, damp, width, predelay (ms), mix }; delay { on, sync,
//                beats, time (ms), feedback, pingPong, tone, mix }: the same devices everywhere. A
//                return's without `on` or `mix` (all saved before they had them) is on and all
//                wet; a track's is off, 30% wet.
//   room.tempo   { bpm, beats, startOffset }                           seconds stay the stored unit
//                The tempo map, when the song has one (Ableton's tempo automation): ramp? (the
//                first tempo glides to the first change), points? [{ b, bpm, ramp? }] tempo
//                changes at beat b (quarter notes from bar one, > 0), each gliding to the next
//                when ramp; sigs? [{ bar, beats }] time signatures from bar `bar` (counted from
//                1, >= 2) on. Things on the time scale stay in seconds and are moved to keep
//                their bars when the map changes.
//   room.loop    { start, end, on }                                    seconds; the loop brace
//   room.master  { gain }                                              linear, 0 to 4
//   room.midi    [{ id, lane, at, len, offset, name, notes: [{ p, t, d, v }] }]   MIDI clips:
//                at and len in seconds like audio clips; offset, and each note's start t and
//                length d, in beats of the song's tempo; p the MIDI note, v velocity 1..127;
//                scale? { on, root 0..11 (C..B), mode (a key of SCALES) }: the clip's key, which
//                the piano roll highlights, folds to and snaps new notes to while `on`;
//                cc? { [lane]: [[t, v], ...] }: controller lanes, lane 'bend' (pitch bend, v
//                -8192..8191), 'press' (channel pressure, 0..127) or 'cc<N>' (CC N, 0..127); t in
//                beats like a note's; straight lines between points, two points at one t a step
//   room.midiMap [{ type: 'cc' | 'note' | 'bend', channel (0..15, -1 any), number, target, min,
//                max, device?, takeover?, encoder? }]
//                MIDI mapping (Ableton's MIDI map mode): a controller or key moves one of the
//                page's controls. `target` names it (targetInfo: 'track:<lane>:<key>' with an
//                automation key or mute, solo, arm; 'master:gain'; 'transport:<play | stop |
//                record | loop | metronome>'; 'scene:<id>'; 'slot:<lane>:<scene id>'); min and
//                max are where 0 and 127 put it, as positions 0..1 of its travel; device: the
//                controller's name (null or missing: any); takeover: 'none' | 'pickup' | 'scale'
//                (Live's takeover modes: a knob that doesn't match the control jumps it, waits
//                to pick it up, or closes in on it); encoder: 'abs' (or missing) | 'twos' |
//                'sign' | 'offset' (relative encoders: two's complement, sign-magnitude,
//                binary offset)
//   track        instrument?: the built-in synth's settings (an instrument track)
//   track        instrumentKind?: 'sampler' | 'drums' | 'wavetable' (absent: the synth) plays an instrument
//                track's notes; sampler?: { media, name, root, transpose, fine, start, end, loop,
//                loopStart, loopEnd, oneShot, amp, velocity, filter, cutoff, resonance, filterEnv,
//                filterAmp, gain, pan, loopXfade, zones } (positions 0..1 of the sample; zones:
//                [{ media, name, lo, hi, vlo, vhi, root, start, end, tune, gain }], see zoneOf); drums?: { pads: [16 ×
//                { media, name, gain, pan, tune, amp, oneShot, choke, velocity, start, end }] }
//                on notes 36..51. `media` names a file of the song, as a take's does.
//   track        wavetable?: the Wavetable synth (instrumentKind 'wavetable'): { osc: [2 × { on,
//                table (WAVETABLES, or 'user' with media: a wavetable WAV of the song), name,
//                position 0..1, semis, cents, level, pan, unison 1..8, detune, spread }], sub,
//                noise, filter: [2 × { type (WT_FILTERS), cutoff, resonance, env (octaves),
//                key, drive (dB) }], parallel, env: [3 × adsr] (1: volume), lfo: [2 × { shape,
//                rate }], mods: [8 × { source (MOD_SOURCES), dest (MOD_DESTS), amount -1..1 }],
//                velocity, gain }
//   track        plugins?: [{ slot, path, cid, name, instrument, state }] VST3 plug-ins (desktop
//                app): slot -1 plays the notes in place of the synth, 0..3 are effects in order;
//                state is the plug-in's own settings, base64
//   memo item    warp: { on, bpm, mode?, envelope?, markers? } follows the song's tempo,
//                recorded at `bpm`; mode 'beats' | 'tones' | 'complex' | 'repitch' (absent:
//                tones, as songs from before had it); envelope 0..100 (Beats); markers
//                [{ s, b }]: warp markers, the recording's second s pinned to beat b of it.
//                trim stays in the recording's own seconds
//   memo item    trim: { start, end } (seconds into the take), fade: { in, out } (seconds), gain
//   memo item    xfade?: seconds — a crossfade with the clip it meets (or overlaps) at its start on
//                its track, centred on its start, both sides equal-power (Ableton's arrangement
//                crossfades); envelopes?: { gain?, pan? } its clip envelopes, [[s, v], ...] at
//                seconds s of the recording (as trim): gain linear 0..1 times the clip's gain, pan
//                -1..1 (a balance). See core/arrange.js
//   room.midi[]  envelopes?: { [automation key]: [[b, v], ...] } MIDI clip envelopes for the
//                track's device parameters, at beats b of the clip (as its notes); within the clip
//                they take the place of the track's automation
//   memo item    takeGroup?: id — loop recording's take lanes (Ableton 12): the item's takes
//                (model.js) are the passes, one per pass, every one starting at the loop's start.
//                The comp in the main lane is one or more segments, each a copy of that item (so
//                it shares the audio) playing one take over a part of it, with short
//                crossfades where two meet; every segment carries the same takeGroup.
//   track        takeLanes?: true shows the track's takes as lanes under it
//   track        midiChain?: ['midiArp' | 'midiChord' | 'midiScale' | 'midiLength' | 'midiRandom' |
//                'midiVelocity', ...] the MIDI effects before the instrument, in order (Live's
//                MIDI effects), each with its settings in the track field of that name:
//                midiArp { on, style (ARP_STYLES), rate (beats), gate 0..1, octaves 1..4, hold };
//                midiChord { on, shifts [6 × semitones, 0 none] }; midiScale { on, follow (the
//                track's clip scale), root, mode }; midiLength { on, beats }; midiRandom { on,
//                chance 0..1, choices, interval, direction (0 up, 1 down, 2 both) };
//                midiVelocity { on, drive -1..1, low, high, random (0..1) }
//   room.midi[]  groove?: the id of a groove from GROOVES, applied as the clip plays
//   room.groove  { amount 0..1.3, grooves: { [id]: { timing, random, velocity } } } the groove
//                pool: its global amount and each groove's amounts (0..1)
//   room.session { scenes: [{ id, name }], slots: { [lane]: { [sceneId]: slot } } }   the Session
//                view's clip grid. A track is its lane (tracks have no other id), so slots move
//                with lanes as clips do. An audio slot { kind: 'audio', media, name, offset,
//                len, seconds, gain, fadeIn, fadeOut, warp, loop } references a recording like a
//                clip does (offset, len, fades in the recording's own seconds, warp { on, bpm });
//                a MIDI slot { kind: 'midi', name, notes: [{ p, t, d, v }], loop } holds notes
//                in beats like room.midi. `loop` is the loop's length in beats. Absent: 8
//                empty scenes. Every slot also has launch { mode ('trigger' | 'gate' | 'toggle'
//                | 'repeat'), quant ('global' or a LAUNCH_QUANTS value), legato, velocity 0..1 }
//                and follow { on, linked, times (linked: after this many loops), time (beats,
//                unlinked), a, b (FOLLOW_ACTIONS), chanceA, chanceB (0..100), jumpA, jumpB (scene
//                ids for 'jump') }, as Ableton's clip launch and follow action settings.
//                room.session.quant: the global launch quantisation (LAUNCH_QUANTS, default '1':
//                a bar). A scene may have bpm and beats: launching it sets the song's tempo
//                and meter (Ableton's scene tempo and time signature).
//
// A Flowstate recording on the time scale (a memo with `at` set) is a clip; its `lane` is its
// track. Recordings free on the canvas (`at` null) are Lite's bin. Flowstate ignores the fields it
// doesn't know, so a song saved by Lite still opens there unchanged.

import { activeTake, addMarker, addTake, chooseTake, itemOf, itemsIn, makeItem, newId, removeItem, removeMarker, roomOf, updateItem, updateMarker, updateRoom } from './model.js';

export const RATE = 48000; // Ripple's one sample rate
export const MIN_TRACKS = 8;
export const MAX_TRACKS = 64;

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);
const mediaOf = (m) => (typeof m === 'string' && m ? m : null);
const nameOf = (n) => (typeof n === 'string' ? n.slice(0, 80) : '');
const share = (v, d) => clamp(num(v, d), 0, 1);

export const TRACK_COLORS = ['#46d1e0', '#6f8cff', '#b77dff', '#ff7ac6', '#ff6b6b', '#ffb547', '#f5e663', '#5ee3a1'];

export function tempoOf(room) {
  const t = room?.tempo || {};
  const out = {
    bpm: clamp(num(t.bpm, 120), 20, 999),
    beats: clamp(Math.round(num(t.beats, 4)), 1, 16),
    startOffset: Math.max(0, num(t.startOffset, 0)),
  };
  // The tempo map (only songs that have one carry these): the first stretch glides to the
  // first change when `ramp`; changes at beats from bar one; time signatures from a bar on.
  if (t.ramp) out.ramp = true;
  const points = (Array.isArray(t.points) ? t.points : [])
    .map((p) => ({ b: beats16(num(p?.b, 0)), bpm: clamp(num(p?.bpm, 120), 20, 999), ramp: !!p?.ramp }))
    .filter((p) => p.b > 0)
    .sort((a, b) => a.b - b.b)
    .filter((p, i, a) => i === a.length - 1 || a[i + 1].b !== p.b)
    .map((p) => (p.ramp ? p : { b: p.b, bpm: p.bpm }));
  if (points.length) out.points = points;
  const sigs = (Array.isArray(t.sigs) ? t.sigs : [])
    .map((m) => ({ bar: Math.round(num(m?.bar, 0)), beats: clamp(Math.round(num(m?.beats, 4)), 1, 16) }))
    .filter((m) => m.bar >= 2)
    .sort((a, b) => a.bar - b.bar)
    .filter((m, i, a) => i === a.length - 1 || a[i + 1].bar !== m.bar);
  if (sigs.length) out.sigs = sigs;
  if (!out.points) delete out.ramp;
  return out;
}

export function setTempo(world, roomId, changes) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const was = tempoOf(room);
  updateRoom(world, roomId, { tempo: tempoOf({ tempo: { ...was, ...changes } }) });
  const now = tempoOf(room);
  if (tempoKey(now) !== tempoKey(was)) keepBeats(world, room, was, now);
  return now;
}

// ---- The tempo map: beats and seconds both ways through steps and ramps ----
//
// Bar one starts at startOffset. Beats count quarter notes from there (negative before it).
// A stretch of tempo starts at beat `b` and time `t` (s) at `bpm`, changing by `k` bpm a beat
// (0: steady): a ramp's seconds are the integral of 60/bpm, (60/k)·ln(bpm(x)/bpm). The engine
// does the same in frames (dsp.rs TempoMap).

// What decides where the beats fall (not the time signature or bar one's place).
const tempoKey = (t) => JSON.stringify([t.bpm, !!t.ramp, t.points || []]);

// ---- The beat-locked transport ----
//
// A tempo change keeps the song's place in beats, as Live's transport does: what keepBeats
// moves (MIDI, warped audio, automation, sections, the loop) and the playhead move together.

// Whether going from tempo `was` to `now` moves the beats (and so keepBeats runs).
export const movesBeats = (was, now) => tempoKey(tempoOf({ tempo: was })) !== tempoKey(tempoOf({ tempo: now }));

// The time (seconds) of the beat that is at time `t` under tempo `was`, under tempo `now`.
export function keepBeatAt(was, now, t) {
  return Math.max(0, timeAt(tempoMap(tempoOf({ tempo: now })), beatAt(tempoMap(tempoOf({ tempo: was })), t)));
}

// The song's tempo after `changes` (a scene's bpm and meter, as setTempo makes it).
export const tempoAfter = (was, changes) => tempoOf({ tempo: { ...was, ...changes } });

export function rampSeconds(bpm, k, x) {
  if (Math.abs(k) < 1e-9) return (x * 60) / bpm;
  return (60 / k) * Math.log(Math.max(1e-6, bpm + k * x) / bpm);
}
export function rampBeats(bpm, k, sec) {
  if (Math.abs(k) < 1e-9) return (sec * bpm) / 60;
  return (bpm / k) * (Math.exp((k * sec) / 60) - 1);
}

const maps = new Map();
// The map for a tempo (tempoOf's), kept for the next call with the same one.
export function tempoMap(tempo) {
  const key = JSON.stringify(tempo);
  const hit = maps.get(key);
  if (hit) return hit;
  const pts = [{ b: 0, bpm: tempo.bpm, ramp: !!tempo.ramp }, ...(tempo.points || [])];
  const segs = [];
  let t = tempo.startOffset;
  pts.forEach((p, i) => {
    const next = pts[i + 1];
    const k = next && p.ramp ? (next.bpm - p.bpm) / (next.b - p.b) : 0;
    segs.push({ b: p.b, t, bpm: p.bpm, k });
    if (next) t += rampSeconds(p.bpm, k, next.b - p.b);
  });
  const sigs = [{ bar: 0, b: 0, beats: tempo.beats }];
  for (const m of tempo.sigs || []) {
    const last = sigs[sigs.length - 1];
    const bar = m.bar - 1;
    if (bar <= last.bar) continue;
    sigs.push({ bar, b: last.b + (bar - last.bar) * last.beats, beats: m.beats });
  }
  const map = { tempo, segs, sigs, steady: segs.length === 1 && sigs.length === 1 };
  if (maps.size > 64) maps.clear();
  maps.set(key, map);
  return map;
}
// A room's tempo map, kept per tempo object (a change to the tempo replaces the object), so
// the many calls a frame makes skip tempoOf and the key tempoMap builds.
const roomMaps = new WeakMap();
export const tempoMapOf = (room) => {
  const t = room?.tempo;
  if (!t || typeof t !== 'object') return tempoMap(tempoOf(room));
  let map = roomMaps.get(t);
  if (!map) roomMaps.set(t, (map = tempoMap(tempoOf(room))));
  return map;
};

const segAt = (list, key, v) => {
  let lo = 0, hi = list.length - 1;
  while (lo < hi) { const m = (lo + hi + 1) >> 1; if (list[m][key] <= v) lo = m; else hi = m - 1; }
  return list[lo];
};

// The beat at time t (seconds on the time scale).
export function beatAt(map, t) {
  const s = segAt(map.segs, 't', t);
  const sec = t - s.t;
  return s.b + rampBeats(s.bpm, sec < 0 ? 0 : s.k, sec);
}
// The time (seconds) beat b falls on.
export function timeAt(map, b) {
  const s = segAt(map.segs, 'b', b);
  const x = b - s.b;
  return s.t + rampSeconds(s.bpm, x < 0 ? 0 : s.k, x);
}
// The tempo at time t, bpm.
export function bpmAt(map, t) {
  const s = segAt(map.segs, 't', t);
  return t <= s.t ? s.bpm : s.bpm + s.k * rampBeats(s.bpm, s.k, t - s.t);
}
// Seconds a beat lasts at time t.
export const beatLength = (map, t) => 60 / bpmAt(map, t);
// The bar beat b is in: { bar (0 is bar one), b0 (its first beat), beats }.
export function barAt(map, b) {
  const m = segAt(map.sigs, 'b', b);
  const n = Math.floor((b - m.b) / m.beats + 1e-9);
  return { bar: m.bar + n, b0: m.b + n * m.beats, beats: m.beats };
}
// The beat bar `bar` (0 is bar one) starts on.
export function barBeatOf(map, bar) {
  const sigs = map.sigs;
  let m = sigs[0];
  for (const x of sigs) if (x.bar <= bar) m = x;
  return m.b + (bar - m.bar) * m.beats;
}
// Seconds the bar at time t lasts.
export function barLength(map, t) {
  const { b0, beats } = barAt(map, beatAt(map, t));
  return timeAt(map, b0 + beats) - timeAt(map, b0);
}

// Changes the tempo map, keeping everything that follows the tempo on its bars.
function setTempoMap(world, roomId, fn) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const was = tempoOf(room);
  const next = tempoOf({ tempo: fn(structuredClone(was)) });
  updateRoom(world, roomId, { tempo: next });
  if (tempoKey(next) !== tempoKey(was)) keepBeats(world, room, was, next);
  return next;
}

// A tempo change at beat b (from bar one): bpm from there on, or gliding there from the change
// before when that one ramps. At beat 0 it sets the song's first tempo.
export function addTempoPoint(world, roomId, b, bpm, ramp = false) {
  b = beats16(Math.max(0, num(b, 0)));
  return setTempoMap(world, roomId, (t) => {
    if (b <= 0) return { ...t, bpm };
    const points = (t.points || []).filter((p) => p.b !== b);
    points.push({ b, bpm, ramp });
    return { ...t, points };
  });
}

// Moves tempo change i (0 is the song's first tempo, which stays on beat 0) to beat b and bpm.
// It stays between its neighbours.
export function moveTempoPoint(world, roomId, i, { b, bpm }) {
  return setTempoMap(world, roomId, (t) => {
    if (i <= 0) return bpm == null ? t : { ...t, bpm };
    const points = t.points || [];
    const p = points[i - 1];
    if (!p) return t;
    const lo = i > 1 ? points[i - 2].b + 1 / 16 : 1 / 16;
    const hi = i < points.length ? points[i].b - 1 / 16 : Infinity;
    if (b != null) p.b = clamp(beats16(b), lo, hi);
    if (bpm != null) p.bpm = bpm;
    return t;
  });
}

export function removeTempoPoint(world, roomId, i) {
  return setTempoMap(world, roomId, (t) => {
    if (i <= 0 || !t.points?.[i - 1]) return t;
    t.points.splice(i - 1, 1);
    return t;
  });
}

// Whether the stretch from tempo change i (0: the first) glides to the next change's tempo.
export function setTempoRamp(world, roomId, i, ramp) {
  return setTempoMap(world, roomId, (t) => {
    if (i <= 0) return { ...t, ramp: !!ramp };
    const p = t.points?.[i - 1];
    if (p) p.ramp = !!ramp;
    return t;
  });
}

// The song's tempo changes as points: [{ i, b, bpm, ramp, t }] (i 0 is the first tempo).
export function tempoPoints(room) {
  const tempo = tempoOf(room);
  const map = tempoMap(tempo);
  return [{ b: 0, bpm: tempo.bpm, ramp: !!tempo.ramp }, ...(tempo.points || [])].map((p, i) => ({ i, b: p.b, bpm: p.bpm, ramp: !!p.ramp, t: timeAt(map, p.b) }));
}

// A time signature of `beats` a bar from bar `bar` (counted from 1) on; bar 1 sets the song's.
export function setTimeSig(world, roomId, bar, beats) {
  bar = Math.max(1, Math.round(num(bar, 1)));
  return setTempoMap(world, roomId, (t) => {
    if (bar === 1) return { ...t, beats };
    const sigs = (t.sigs || []).filter((m) => m.bar !== bar);
    if (beats != null) sigs.push({ bar, beats });
    return { ...t, sigs };
  });
}
export const removeTimeSig = (world, roomId, bar) => setTimeSig(world, roomId, bar, null);

// What follows the tempo keeps its place in bars when the tempo changes, as in a DAW: MIDI
// clips, warped recordings, automation, sections, lyrics hung on the time scale and the loop.
// Recordings that aren't warped stay where they are.
function keepBeats(world, room, was, now) {
  const a = tempoMap(was), b = tempoMap(now);
  // To the microsecond (not the millisecond, as edits round): a tempo dragged through many
  // steps leaves everything on its beat, as the engine keeps it.
  const us = (x) => Math.round(x * 1e6) / 1e6;
  const at = (t) => us(Math.max(0, timeAt(b, beatAt(a, t))));
  for (const item of itemsIn(world, room.id)) {
    if (item.kind === 'memo' && item.at != null && warpOf(item).on) updateItem(world, item.id, { at: at(item.at) });
    // Lyrics and notes hung on a moment of the song stay on that moment of the music.
    if (item.anchor?.to === 'ruler') updateItem(world, item.id, { anchor: { ...item.anchor, t: at(num(item.anchor.t, 0)) } });
  }
  // Flowstate's sections keep their bars too.
  if (Array.isArray(room.markers) && room.markers.length) updateRoom(world, room.id, { markers: room.markers.map((m) => ({ ...m, t: at(num(m.t, 0)) })) });
  if (Array.isArray(room.midi)) updateRoom(world, room.id, { midi: room.midi.map((c) => (c?.id ? { ...c, at: at(num(c.at, 0)), len: us(at(num(c.at, 0) + num(c.len, 0)) - at(num(c.at, 0))) } : c)) });
  if (Array.isArray(room.tracks) && room.tracks.some((t) => t?.automation)) {
    const move = (x) => Object.fromEntries(Object.entries(x).map(([k, ps]) => [k, Array.isArray(ps) ? ps.map((p) => [at(num(p?.[0], 0)), p?.[1], ...(p?.[2] ? [p[2]] : [])]) : ps]));
    updateRoom(world, room.id, { tracks: room.tracks.map((t) => (t?.automation ? { ...t, automation: move(t.automation) } : t)) });
  }
  const l = loopOf(room);
  if (l.end > l.start) updateRoom(world, room.id, { loop: { start: at(l.start), end: at(l.end), on: l.on } });
}

// ---- The draft (Flowstate's finished track: what its pane plays on Home) ----

export const draftOf = (room) => (room?.finished?.media ? room.finished : null);

// The song's draft from an export: { media, mime, seconds, name }.
export function setDraft(world, roomId, { media, mime, seconds, name }) {
  if (!roomOf(world, roomId) || !media) return null;
  updateRoom(world, roomId, { finished: { media, mime: mime || 'audio/wav', seconds: Math.max(0, num(seconds, 0)), name: String(name || 'Draft').slice(0, 120) } });
  return draftOf(roomOf(world, roomId));
}

// ---- Sections (Flowstate's markers on the time scale) ----

export const sectionsOf = (room) => (Array.isArray(room?.markers) ? room.markers.filter((m) => m?.id && Number.isFinite(m.t)).slice().sort((a, b) => a.t - b.t) : []);

// The time scale reaches past t (Flowstate keeps sections within its length).
function reach(world, room, t) {
  const r = room.ruler || {};
  if (t > (r.seconds ?? 120) - 1) updateRoom(world, room.id, { ruler: { ...r, seconds: Math.min(3600, Math.ceil(t + 30)) } });
}

export function addSection(world, roomId, t, name = 'Section') {
  const room = roomOf(world, roomId);
  if (!room) return null;
  reach(world, room, t);
  return addMarker(world, roomId, Math.max(0, t), name);
}

export function moveSection(world, roomId, id, t) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  reach(world, room, t);
  return updateMarker(world, roomId, id, { t: Math.max(0, t) });
}

// A new name; an empty one removes the section.
export function renameSection(world, roomId, id, name) {
  if (!String(name ?? '').trim()) return removeMarker(world, roomId, id);
  return updateMarker(world, roomId, id, { name });
}

// ---- Automation ----

// What a track's automation can move: its fader, pan and sends, then its built-in devices'
// parameters. `param` is the engine's number (Param::index: the devices follow DeviceParam::ALL,
// and their ranges match its). `device` and `field` say where the set value lives on the track;
// `log` draws the lane on a log scale (frequencies, times), `unit` labels the value.
// Where the engine numbers sends C onwards (engine MORE_SENDS_AT).
export const MORE_SENDS_AT = 128;
const dev = (device, field, name, min, max, unit, log = false) => ({ key: device + field[0].toUpperCase() + field.slice(1), name, device, field, min, max, unit, log });
export const AUTOMATABLE = [
  { key: 'gain', name: 'Volume', min: 0, max: 4 },
  { key: 'pan', name: 'Pan', min: -1, max: 1 },
  { key: 'sendA', name: 'Send A', min: 0, max: 1, send: 0 },
  { key: 'sendB', name: 'Send B', min: 0, max: 1, send: 1 },
  dev('eq', 'cut', 'EQ low cut', 0, 1000, 'Hz', true),
  dev('eq', 'lowFreq', 'EQ low frequency', 20, 1000, 'Hz', true),
  dev('eq', 'low', 'EQ low', -24, 24, 'dB'),
  dev('eq', 'midFreq', 'EQ mid frequency', 50, 18000, 'Hz', true),
  dev('eq', 'mid', 'EQ mid', -24, 24, 'dB'),
  dev('eq', 'midQ', 'EQ mid Q', 0.1, 18, '', true),
  dev('eq', 'highFreq', 'EQ high frequency', 1000, 20000, 'Hz', true),
  dev('eq', 'high', 'EQ high', -24, 24, 'dB'),
  dev('comp', 'threshold', 'Compressor threshold', -60, 0, 'dB'),
  dev('comp', 'ratio', 'Compressor ratio', 1, 100, ':1', true),
  dev('comp', 'attack', 'Compressor attack', 0.1, 300, 'ms', true),
  dev('comp', 'release', 'Compressor release', 5, 3000, 'ms', true),
  dev('comp', 'makeup', 'Compressor makeup', -12, 36, 'dB'),
  dev('saturator', 'drive', 'Saturator drive', 0, 36, 'dB'),
  dev('saturator', 'tone', 'Saturator tone', -12, 12, 'dB'),
  dev('saturator', 'mix', 'Saturator dry/wet', 0, 1, ''),
  dev('saturator', 'output', 'Saturator output', -24, 12, 'dB'),
  dev('gate', 'threshold', 'Gate threshold', -80, 0, 'dB'),
  dev('gate', 'range', 'Gate range', -80, 0, 'dB'),
  dev('gate', 'release', 'Gate release', 1, 3000, 'ms', true),
  dev('utility', 'gain', 'Utility gain', -36, 36, 'dB'),
  dev('utility', 'width', 'Utility width', 0, 4, ''),
  // Added later, at the end so saved automation keeps its numbers (DeviceParam::FilterCutoff on).
  dev('autoFilter', 'cutoff', 'Auto Filter cutoff', 20, 20000, 'Hz', true),
  dev('autoFilter', 'resonance', 'Auto Filter resonance', 0, 1, ''),
  dev('autoFilter', 'drive', 'Auto Filter drive', 0, 24, 'dB'),
  dev('autoFilter', 'lfoAmount', 'Auto Filter LFO amount', 0, 1, ''),
  dev('autoFilter', 'lfoRate', 'Auto Filter LFO rate', 0.01, 40, 'Hz', true),
  dev('autoFilter', 'envAmount', 'Auto Filter envelope', -1, 1, ''),
  dev('autoFilter', 'mix', 'Auto Filter dry/wet', 0, 1, ''),
  dev('chorus', 'rate', 'Chorus rate', 0.01, 20, 'Hz', true),
  dev('chorus', 'depth', 'Chorus depth', 0, 1, ''),
  dev('chorus', 'feedback', 'Chorus feedback', -0.9, 0.9, ''),
  dev('chorus', 'mix', 'Chorus dry/wet', 0, 1, ''),
  dev('phaser', 'freq', 'Phaser frequency', 20, 18000, 'Hz', true),
  dev('phaser', 'rate', 'Phaser rate', 0.01, 40, 'Hz', true),
  dev('phaser', 'depth', 'Phaser depth', 0, 1, ''),
  dev('phaser', 'feedback', 'Phaser feedback', -0.95, 0.95, ''),
  dev('phaser', 'mix', 'Phaser dry/wet', 0, 1, ''),
  dev('reverb', 'size', 'Reverb size', 0, 1, ''),
  dev('reverb', 'damp', 'Reverb damping', 0, 1, ''),
  dev('reverb', 'mix', 'Reverb dry/wet', 0, 1, ''),
  dev('delay', 'time', 'Delay time', 1, 4000, 'ms', true),
  dev('delay', 'feedback', 'Delay feedback', 0, 0.95, ''),
  dev('delay', 'tone', 'Delay tone', 200, 20000, 'Hz', true),
  dev('delay', 'mix', 'Delay dry/wet', 0, 1, ''),
  dev('multiband', 'lowFreq', 'Multiband low crossover', 30, 2000, 'Hz', true),
  dev('multiband', 'highFreq', 'Multiband high crossover', 400, 16000, 'Hz', true),
  dev('multiband', 'amount', 'Multiband amount', 0, 1, ''),
  dev('multiband', 'lowGain', 'Multiband low gain', -24, 24, 'dB'),
  dev('multiband', 'midGain', 'Multiband mid gain', -24, 24, 'dB'),
  dev('multiband', 'highGain', 'Multiband high gain', -24, 24, 'dB'),
  dev('multiband', 'output', 'Multiband output', -24, 24, 'dB'),
  // The MIDI effects (engine midifx.rs; DeviceParam::ArpRate on).
  dev('midiArp', 'rate', 'Arpeggiator rate', 1 / 32, 4, 'beats', true),
  dev('midiArp', 'gate', 'Arpeggiator gate', 0.05, 1, ''),
  dev('midiLength', 'beats', 'Note Length', 1 / 64, 16, 'beats', true),
  dev('midiRandom', 'chance', 'Random chance', 0, 1, ''),
  dev('midiVelocity', 'drive', 'Velocity drive', -1, 1, ''),
  dev('midiVelocity', 'low', 'Velocity out low', 0, 1, ''),
  dev('midiVelocity', 'high', 'Velocity out high', 0, 1, ''),
  dev('midiVelocity', 'random', 'Velocity random', 0, 1, ''),
  // Sends C onwards came later: their engine numbers start at MORE_SENDS_AT (Param::index), so
  // older songs' numbers stay the same. The rest are numbered in order.
  ...'CDEFGH'.split('').map((k, i) => ({ key: `send${k}`, name: `Send ${k}`, min: 0, max: 1, send: i + 2, param: MORE_SENDS_AT + i })),
].map(((n) => (a) => (a.param != null ? a : { ...a, param: n++ }))(0));
const AUTO_POINTS = 4000; // per envelope
// A plug-in's parameter: `plug:<slot>:<id>` (slot -1 the instrument), normalised 0..1.
const PLUG_KEY = /^plug:(-1|\d):(\d+)$/;
export const plugKey = (slot, id) => `plug:${slot}:${id}`;
export function plugOfKey(key) {
  const m = PLUG_KEY.exec(key);
  return m ? { slot: Number(m[1]), id: Number(m[2]) } : null;
}
const autoInfo = (key) => AUTOMATABLE.find((a) => a.key === key) || (plugOfKey(key) ? { key, name: 'Plug-in', min: 0, max: 1, plugin: plugOfKey(key) } : null);
// What a lane's parameter is called: a plug-in's own name for it, kept when it was automated.
export function autoName(t, key) {
  const p = plugOfKey(key);
  if (!p) return autoInfo(key)?.name ?? key;
  const plug = t.plugins.find((x) => x.slot === p.slot);
  return `${plug?.name || 'Plug-in'}: ${plug?.names?.[p.id] || `#${p.id}`}`;
}

// An envelope's points, [[seconds, value, curve?], ...]: valid, in range, in time order. The
// curve (-1..1, kept only when not 0) bends the segment from that point to the next (curveShape).
export function pointsOf(list, key) {
  const a = autoInfo(key);
  if (!a || !Array.isArray(list)) return [];
  return list
    .filter((p) => Array.isArray(p) && Number.isFinite(Number(p[0])) && Number.isFinite(Number(p[1])))
    .map((p) => {
      const c = Number(p[2]);
      const out = [ms(Math.max(0, Number(p[0]))), clamp(Number(p[1]), a.min, a.max)];
      if (Number.isFinite(c) && Math.abs(c) >= 0.001) out.push(Math.round(clamp(c, -1, 1) * 1000) / 1000);
      return out;
    })
    .sort((x, y) => x[0] - y[0])
    .slice(0, AUTO_POINTS);
}

// A track's automation: { gain?, pan?, sendA?, sendB? }, only envelopes that have points.
export function automationOf(saved) {
  const out = {};
  const keys = [...AUTOMATABLE.map((a) => a.key), ...Object.keys(saved || {}).filter((k) => PLUG_KEY.test(k))];
  for (const key of keys) {
    const p = pointsOf(saved?.[key], key);
    if (p.length) out[key] = p;
  }
  return out;
}

// Replaces one envelope of a track (no points: no automation).
export function setAutomation(world, roomId, lane, key, points) {
  const t = ownerOf(world, roomId, lane);
  if (!t || !autoInfo(key)) return null;
  const automation = { ...t.automation, [key]: pointsOf(points, key) };
  if (!automation[key].length) delete automation[key];
  return setTrack(world, roomId, lane, { automation });
}

// How strongly a full curve (±1) bends (engine dsp::CURVE_K).
export const CURVE_K = 6;
// Where a curved segment is at u (0..1 of its time), as 0..1 of the way between its values: u
// for curve 0, above for a curve above 0 (moves early), below for one below 0 (moves late). The
// engine plays the same (dsp::curve_shape).
export function curveShape(u, c) {
  if (!(u > 0)) return 0;
  if (u >= 1) return 1;
  const k = CURVE_K * clamp(c || 0, -1, 1);
  if (Math.abs(k) < 1e-4) return u;
  return (1 - Math.exp(-k * u)) / (1 - Math.exp(-k));
}

// An envelope's value at time t: lines (or curves) between points, flat before and after (as
// the engine plays it). null without points.
export function valueAt(points, t) {
  if (!points?.length) return null;
  if (t <= points[0][0]) return points[0][1];
  const last = points[points.length - 1];
  if (t >= last[0]) return last[1];
  // The first point after t, by binary search (t is inside the lane here).
  let lo = 1, i = points.length - 1;
  while (lo < i) { const m = (lo + i) >> 1; if (points[m][0] <= t) lo = m + 1; else i = m; }
  const [ta, va, c] = points[i - 1], [tb, vb] = points[i];
  return va + (vb - va) * curveShape((t - ta) / (tb - ta), c);
}

// The curve that bends segment i (points i to i + 1) so its middle sits `dy` (0..1 of the lane,
// up positive) above where it is now: Alt-drag on a segment (Live's curved segments). The
// curve works on values, as the engine plays it; the drag is in the lane's own scale.
export function curveFor(points, i, key, dy) {
  const a = points[i], b = points[i + 1];
  if (!a || !b) return 0;
  const [va, vb] = [a[1], b[1]];
  if (Math.abs(vb - va) < 1e-9) return 0; // a flat segment has nothing to bend
  const mid = va + (vb - va) * curveShape(0.5, a[2] || 0);
  const vm = autoValue(key, autoY(key, mid) + dy);
  const want = clamp((vm - va) / (vb - va), 0.0001, 0.9999);
  if (want >= curveShape(0.5, 1)) return 1;
  if (want <= curveShape(0.5, -1)) return -1;
  let lo = -1, hi = 1;
  for (let n = 0; n < 40; n++) { const m = (lo + hi) / 2; if (curveShape(0.5, m) < want) lo = m; else hi = m; }
  return Math.round(((lo + hi) / 2) * 1000) / 1000;
}

// Segment i bent to `curve` (0 straight again).
export function bendSegment(points, i, curve) {
  return points.map((p, k) => (k === i ? (Math.abs(curve) >= 0.001 ? [p[0], p[1], curve] : [p[0], p[1]]) : [...p]));
}

// Fewer points for the same line (Ramer-Douglas-Peucker, Ramer 1972 / Douglas & Peucker 1973):
// keeps the first and last, then each point that is more than `tol` (0..1 of the lane, measured
// up and down at its time) from the line between the points kept on either side. Written
// automation is thinned with it; a curved segment's point and its neighbour are kept.
export function thinPoints(points, key, tol = 0.004) {
  if (points.length <= 2) return points.map((p) => [...p]);
  const y = points.map((p) => autoY(key, p[1]));
  const keep = new Uint8Array(points.length);
  keep[0] = keep[points.length - 1] = 1;
  points.forEach((p, i) => { if (p[2] || points[i - 1]?.[2]) keep[i] = 1; });
  // Thin between each two points that must stay.
  const stack = [];
  for (let i = 0, last = 0; i < points.length; i++) if (keep[i] && i > last) { stack.push([last, i]); last = i; }
  while (stack.length) {
    const [a, b] = stack.pop();
    if (b - a < 2) continue;
    const ta = points[a][0], tb = points[b][0];
    let worst = -1, far = tol;
    for (let i = a + 1; i < b; i++) {
      const u = tb > ta ? (points[i][0] - ta) / (tb - ta) : 0;
      const d = Math.abs(y[i] - (y[a] + (y[b] - y[a]) * u));
      if (d > far) { far = d; worst = i; }
    }
    if (worst >= 0) { keep[worst] = 1; stack.push([a, worst], [worst, b]); }
  }
  return points.filter((_, i) => keep[i]).map((p) => [...p]);
}

// Automation written by moving a control while recording (Live's automation arm): the envelope
// `base` with the stretch from `t0` to `t1` replaced by `written` ([[t, v]], thinned here), as
// Live's touch writing does: just before t0 the old line's value, the written values, the last
// one held to t1, then back to the old line just after t1. With no old envelope, it starts from
// `before` (the value the control had) and keeps the last written value after t1.
export function writeAutomation(base, written, key, t0, t1, before) {
  if (!written.length) return base.map((p) => [...p]);
  const EPS = 0.001;
  const t1b = Math.max(t1, written[written.length - 1][0]);
  const old = base.length ? (t) => valueAt(base, t) : null;
  const startV = old ? old(t0 - EPS) : before;
  const keepBefore = base.filter((p) => p[0] < t0 - EPS * 1.5).map((p) => [...p]);
  const keepAfter = base.filter((p) => p[0] > t1b + EPS * 1.5).map((p) => [...p]);
  const rec = thinPoints([...written.map(([t, v]) => [t, v]), [t1b, written[written.length - 1][1]]], key);
  const out = [...keepBefore];
  if (startV != null && t0 - EPS >= 0) out.push([t0 - EPS, startV]);
  out.push(...rec);
  if (old) out.push([t1b + EPS, old(t1b + EPS)]);
  out.push(...keepAfter);
  return pointsOf(out, key);
}

// A simpler envelope that draws nearly the same line (the "Simplify Envelope" command).
export const simplifyPoints = (points, key) => thinPoints(points, key, 0.01);

// Where a value sits in an automation lane, 0 (bottom) to 1 (top), and back. Volume is drawn
// in dB, -60 to +6 dB (the bottom is silence); frequencies and times on a log scale (a range from
// 0, the low cut's "off", is logarithmic from 20 Hz with 0 at the bottom); the rest linearly.
const DB_LO = -60, DB_HI = 6, LOG_FLOOR = 20;
export function autoY(key, v) {
  const a = autoInfo(key);
  if (key === 'gain') return v <= 0 ? 0 : clamp((20 * Math.log10(v) - DB_LO) / (DB_HI - DB_LO), 0, 1);
  if (a.log) {
    const lo = a.min > 0 ? a.min : LOG_FLOOR;
    if (v < lo) return 0;
    return clamp(Math.log(v / lo) / Math.log(a.max / lo), 0, 1);
  }
  return clamp((v - a.min) / (a.max - a.min), 0, 1);
}
export function autoValue(key, y) {
  const a = autoInfo(key);
  y = clamp(y, 0, 1);
  if (key === 'gain') return y <= 0.002 ? 0 : 10 ** ((DB_LO + y * (DB_HI - DB_LO)) / 20);
  if (a.log) {
    const lo = a.min > 0 ? a.min : LOG_FLOOR;
    if (a.min <= 0 && y <= 0.002) return a.min;
    return lo * (a.max / lo) ** y;
  }
  return a.min + y * (a.max - a.min);
}

// A track's value of `key` with no automation (the fader, pan, send or device setting as set).
export function staticValue(t, key) {
  if (key === 'gain') return t.gain;
  if (key === 'pan') return t.pan;
  const pk = plugOfKey(key);
  if (pk) return t.plugins.find((x) => x.slot === pk.slot)?.values?.[pk.id] ?? 0.5;
  const a = autoInfo(key);
  if (a?.send != null) return t.sends[a.send] ?? 0;
  return a ? t[a.device]?.[a.field] ?? a.min : 0;
}

// What a lane's value reads as: "-6.0 dB", "1.20 kHz", "4.0:1", "35%".
export function autoText(key, v) {
  const a = autoInfo(key);
  if (!a?.device) return null;
  if (a.unit === 'Hz') return v >= 1000 ? `${(v / 1000).toFixed(2)} kHz` : v > 0 && v < 20 ? `${v.toFixed(2)} Hz` : `${Math.round(v)} Hz`;
  if (a.unit === 'dB') return `${v.toFixed(1)} dB`;
  if (a.unit === 'ms') return `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`;
  if (a.unit === ':1') return `${v.toFixed(1)}:1`;
  if (a.unit === 'beats') return `${+v.toFixed(3)} beats`;
  if (['mix', 'depth', 'amount', 'lfoAmount', 'feedback', 'envAmount', 'size', 'damp', 'resonance', 'chance', 'gate', 'low', 'high', 'random'].includes(a.field)) return `${Math.round(v * 100)}%`;
  if (a.field === 'width') return `${Math.round(v * 100)}%`;
  return v.toFixed(2);
}

// ---- Effects ----

// The two returns every song starts with (and all that older songs have).
export const RETURNS = [{ key: 'A', name: 'Reverb' }, { key: 'B', name: 'Delay' }];
// Return tracks: up to MAX_RETURNS, A to H. The engine and the page name return r as track
// RETURN_LANE + r (engine RETURN_LANE).
export const MAX_RETURNS = 8;
export const RETURN_LANE = 0x1000;
export const RETURN_KEYS = ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H'];
export const isReturnLane = (lane) => Number.isInteger(lane) && lane >= RETURN_LANE && lane < RETURN_LANE + MAX_RETURNS;
const RETURN_COLORS = ['#7d8cff', '#5ee3a1', '#ffb547', '#ff7ac6', '#46d1e0', '#b77dff', '#ff6b6b', '#f5e663'];

export function eqOf(e) {
  return {
    on: !!e?.on,
    cut: clamp(num(e?.cut, 0), 0, 1000),
    lowFreq: clamp(num(e?.lowFreq, 120), 20, 1000),
    low: clamp(num(e?.low, 0), -24, 24),
    midFreq: clamp(num(e?.midFreq, 1000), 50, 18000),
    mid: clamp(num(e?.mid, 0), -24, 24),
    midQ: clamp(num(e?.midQ, 0.9), 0.1, 18),
    highFreq: clamp(num(e?.highFreq, 8000), 1000, 20000),
    high: clamp(num(e?.high, 0), -24, 24),
  };
}

export function compOf(c) {
  return {
    on: !!c?.on,
    threshold: clamp(num(c?.threshold, -18), -60, 0),
    ratio: clamp(num(c?.ratio, 4), 1, 100),
    attack: clamp(num(c?.attack, 10), 0.1, 300),
    release: clamp(num(c?.release, 120), 5, 3000),
    knee: clamp(num(c?.knee, 6), 0, 24),
    makeup: clamp(num(c?.makeup, 0), -12, 36),
  };
}

// Saturator curves (engine devices::Curve): tape is an arctangent, fold a sine wavefolder.
// `oversample`: 1 (anti-aliased by its antiderivative), 2 or 4 times the rate (a little latency,
// compensated).
export const CURVES = ['warm', 'soft', 'hard', 'tape', 'fold'];
export const OVERSAMPLE = [1, 2, 4];
export function saturatorOf(x) {
  return {
    on: !!x?.on,
    curve: CURVES.includes(x?.curve) ? x.curve : 'warm',
    drive: clamp(num(x?.drive, 6), 0, 36),
    tone: clamp(num(x?.tone, 0), -12, 12),
    mix: clamp(num(x?.mix, 1), 0, 1),
    output: clamp(num(x?.output, 0), -24, 12),
    oversample: OVERSAMPLE.includes(x?.oversample) ? x.oversample : 1,
  };
}

export function gateOf(g) {
  return {
    on: !!g?.on,
    threshold: clamp(num(g?.threshold, -40), -80, 0),
    return: clamp(num(g?.return, 3), 0, 24),
    range: clamp(num(g?.range, -80), -80, 0),
    attack: clamp(num(g?.attack, 0.5), 0.02, 100),
    hold: clamp(num(g?.hold, 20), 0, 1000),
    release: clamp(num(g?.release, 100), 1, 3000),
  };
}

export function utilityOf(u) {
  return {
    on: !!u?.on,
    gain: clamp(num(u?.gain, 0), -36, 36),
    width: clamp(num(u?.width, 1), 0, 4),
    mono: !!u?.mono,
    bassMono: clamp(num(u?.bassMono, 0), 0, 500),
    invertLeft: !!u?.invertLeft,
    invertRight: !!u?.invertRight,
    dc: !!u?.dc,
  };
}

// Glue Compressor (a bus compressor): ratio 2, 4 or 10; `release` 0 is auto (a fast and a slow
// release blended); `range` limits how far it turns down; `clip` soft-clips into 0 dBFS; `mix`
// for parallel compression.
export const GLUE_RATIOS = [2, 4, 10];
export function glueOf(x) {
  return {
    on: !!x?.on,
    threshold: clamp(num(x?.threshold, -12), -40, 0),
    ratio: GLUE_RATIOS.includes(x?.ratio) ? x.ratio : 4,
    attack: clamp(num(x?.attack, 3), 0.01, 30),
    release: clamp(num(x?.release, 0), 0, 1200),
    makeup: clamp(num(x?.makeup, 0), 0, 24),
    range: clamp(num(x?.range, -40), -70, 0),
    clip: !!x?.clip,
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

// The Limiter on a track: the master's brickwall limiter (it looks ahead where the engine
// compensates latency, the desktop app's).
export function trackLimiterOf(x) {
  return {
    on: !!x?.on,
    gain: clamp(num(x?.gain, 0), 0, 24),
    ceiling: clamp(num(x?.ceiling, -0.3), -24, 0),
    release: clamp(num(x?.release, 100), 1, 1000),
  };
}

// EQ Eight: eight bands, each a type (engine inserts::BandKind order), frequency, gain and Q.
export const EQ8_TYPES = ['lowCut48', 'lowCut12', 'lowShelf', 'bell', 'notch', 'highShelf', 'highCut12', 'highCut48'];
export const EQ8_BANDS = 8;
const EQ8_DEFAULT = [
  ['lowCut48', 30, false], ['lowShelf', 100, true], ['bell', 250, true], ['bell', 500, true],
  ['bell', 1000, true], ['bell', 2500, true], ['highShelf', 6000, true], ['highCut12', 18000, false],
];
export function eq8BandOf(b, i) {
  const [type, freq, on] = EQ8_DEFAULT[i] ?? EQ8_DEFAULT[4];
  return {
    on: b?.on == null ? on : !!b.on,
    type: pick(EQ8_TYPES, b?.type, type),
    freq: clamp(num(b?.freq, freq), 10, 22000),
    gain: clamp(num(b?.gain, 0), -15, 15),
    q: clamp(num(b?.q, 0.71), 0.1, 18),
  };
}
export function eq8Of(x) {
  const bands = Array.isArray(x?.bands) ? x.bands : [];
  return {
    on: !!x?.on,
    output: clamp(num(x?.output, 0), -24, 24),
    bands: Array.from({ length: EQ8_BANDS }, (_, i) => eq8BandOf(bands[i], i)),
  };
}

// The gain of one EQ Eight band at `f` Hz, in dB (the Robert Bristow-Johnson cookbook, as the
// engine's inserts::band_coefs; 48 kHz), for drawing its curve.
const BUTTER8_Q = [0.5097956, 0.6013449, 0.8999762, 2.5629154];
function biquadOf(kind, f0, gain, q) {
  const w = (2 * Math.PI * clamp(f0, 10, 48000 * 0.49)) / 48000, c = Math.cos(w), al = Math.sin(w) / (2 * Math.max(q, 0.05));
  const A = 10 ** (gain / 40);
  if (kind === 'hp') return [[(1 + c) / 2, -(1 + c), (1 + c) / 2], [1 + al, -2 * c, 1 - al]];
  if (kind === 'lp') return [[(1 - c) / 2, 1 - c, (1 - c) / 2], [1 + al, -2 * c, 1 - al]];
  if (kind === 'notch') return [[1, -2 * c, 1], [1 + al, -2 * c, 1 - al]];
  if (kind === 'bell') return [[1 + al * A, -2 * c, 1 - al * A], [1 + al / A, -2 * c, 1 - al / A]];
  const k = 2 * Math.sqrt(A) * al, sg = kind === 'hs' ? -1 : 1;
  return [
    [A * (A + 1 - sg * (A - 1) * c + k), sg * 2 * A * (A - 1 - sg * (A + 1) * c), A * (A + 1 - sg * (A - 1) * c - k)],
    [A + 1 + sg * (A - 1) * c + k, -sg * 2 * (A - 1 + sg * (A + 1) * c), A + 1 + sg * (A - 1) * c - k],
  ];
}
function biquadDb([b, a], f) {
  const w = (2 * Math.PI * f) / 48000;
  const re = (v) => v[0] + v[1] * Math.cos(w) + v[2] * Math.cos(2 * w), im = (v) => -(v[1] * Math.sin(w) + v[2] * Math.sin(2 * w));
  return 10 * Math.log10((re(b) ** 2 + im(b) ** 2) / (re(a) ** 2 + im(a) ** 2));
}
export function eq8BandDb(band, f) {
  if (!band.on) return 0;
  const { type, freq, gain, q } = band;
  if (type === 'lowCut48' || type === 'highCut48') {
    const res = q / Math.SQRT1_2;
    return BUTTER8_Q.reduce((sum, bq, k) => sum + biquadDb(biquadOf(type === 'lowCut48' ? 'hp' : 'lp', freq, 0, k === 3 ? bq * res : bq), f), 0);
  }
  if ((type === 'bell' || type === 'lowShelf' || type === 'highShelf') && gain === 0) return 0;
  const kind = { lowCut12: 'hp', highCut12: 'lp', lowShelf: 'ls', highShelf: 'hs', bell: 'bell', notch: 'notch' }[type];
  return biquadDb(biquadOf(kind, freq, gain, q), f);
}
export const eq8Db = (x, f) => x.output + x.bands.reduce((s, b) => s + eq8BandDb(b, f), 0);

// Redux: bit depth (1..16) and the rate it samples at (Hz), with dry/wet.
export function reduxOf(x) {
  return {
    on: !!x?.on,
    bits: clamp(num(x?.bits, 8), 1, 16),
    rate: clamp(num(x?.rate, 8000), 100, 48000),
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

// Auto Filter: a state-variable filter whose cutoff an LFO (free in Hz, or synced to the tempo:
// one cycle every `lfoBeats` beats) and the sound's own level move, in octaves.
export const FILTER_TYPES = ['lowpass', 'highpass', 'bandpass', 'notch'];
export const LFO_SHAPES = ['sine', 'triangle', 'sawUp', 'sawDown', 'square', 'random'];
const pick = (list, v, d) => (list.includes(v) ? v : d);
export function autoFilterOf(x) {
  return {
    on: !!x?.on,
    type: pick(FILTER_TYPES, x?.type, 'lowpass'),
    cutoff: clamp(num(x?.cutoff, 2000), 20, 20000),
    resonance: clamp(num(x?.resonance, 0.3), 0, 1),
    drive: clamp(num(x?.drive, 0), 0, 24),
    lfoAmount: clamp(num(x?.lfoAmount, 0), 0, 1),
    lfoShape: pick(LFO_SHAPES, x?.lfoShape, 'sine'),
    lfoSync: !!x?.lfoSync,
    lfoRate: clamp(num(x?.lfoRate, 1), 0.01, 40),
    lfoBeats: clamp(num(x?.lfoBeats, 1), 1 / 16, 16),
    lfoStereo: clamp(num(x?.lfoStereo, 0), 0, 360),
    envAmount: clamp(num(x?.envAmount, 0), -1, 1),
    envAttack: clamp(num(x?.envAttack, 5), 0.1, 1000),
    envRelease: clamp(num(x?.envRelease, 200), 1, 3000),
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

export function chorusOf(x) {
  return {
    on: !!x?.on,
    ensemble: !!x?.ensemble,
    rate: clamp(num(x?.rate, 0.8), 0.01, 20),
    depth: clamp(num(x?.depth, 0.5), 0, 1),
    feedback: clamp(num(x?.feedback, 0), -0.9, 0.9),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
  };
}

export const PHASER_POLES = [2, 4, 6, 8, 10, 12];
export function phaserOf(x) {
  return {
    on: !!x?.on,
    poles: pick(PHASER_POLES, num(x?.poles, 4), 4),
    freq: clamp(num(x?.freq, 800), 20, 18000),
    rate: clamp(num(x?.rate, 0.5), 0.01, 40),
    sync: !!x?.sync,
    beats: clamp(num(x?.beats, 4), 1 / 16, 16),
    depth: clamp(num(x?.depth, 0.6), 0, 1),
    feedback: clamp(num(x?.feedback, 0.3), -0.95, 0.95),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
  };
}

// The Reverb and Delay: one device each, on tracks, groups and returns. `wet` gives a return's
// defaults: on and all wet (`mix` 1), which is how older songs' returns A and B sounded (they
// saved no `on` or `mix`); a track's start off at 30%. The rest as those returns had them.
export function reverbOf(x, wet = false) {
  return {
    on: x?.on == null ? wet : !!x.on,
    size: clamp(num(x?.size, 0.7), 0, 1),
    damp: clamp(num(x?.damp, 0.4), 0, 1),
    width: clamp(num(x?.width, 1), 0, 1),
    predelay: clamp(num(x?.predelay, 20), 0, 200),
    mix: clamp(num(x?.mix, wet ? 1 : 0.3), 0, 1),
  };
}

// `sync`: the time is `beats` of the tempo (all older songs' returns had); otherwise `time` ms.
export function delayOf(x, wet = false) {
  return {
    on: x?.on == null ? wet : !!x.on,
    sync: x?.sync !== false,
    beats: clamp(num(x?.beats, 0.75), 1 / 16, 4),
    time: clamp(num(x?.time, 375), 1, 4000),
    feedback: clamp(num(x?.feedback, 0.35), 0, 0.95),
    pingPong: x?.pingPong !== false,
    tone: clamp(num(x?.tone, 6000), 200, 20000),
    mix: clamp(num(x?.mix, wet ? 1 : 0.3), 0, 1),
  };
}

// Multiband Dynamics: three bands split at `lowFreq` and `highFreq`; per band (low, mid, high)
// turned down above `<band>Above` by `<band>Ratio` and brought up below `<band>Below` by
// `<band>Up` (1: not at all), then `<band>Gain`. `amount` scales the dynamics, like OTT's depth.
export const BANDS = ['low', 'mid', 'high'];
const BAND_TIMES = { low: [20, 150], mid: [10, 100], high: [5, 80] };
export function multibandOf(x) {
  const out = {
    on: !!x?.on,
    lowFreq: clamp(num(x?.lowFreq, 200), 30, 2000),
    highFreq: clamp(num(x?.highFreq, 2500), 400, 16000),
    amount: clamp(num(x?.amount, 1), 0, 1),
    output: clamp(num(x?.output, 0), -24, 24),
  };
  for (const b of BANDS) {
    out[`${b}Above`] = clamp(num(x?.[`${b}Above`], -18), -60, 0);
    out[`${b}Ratio`] = clamp(num(x?.[`${b}Ratio`], 3), 1, 100);
    out[`${b}Below`] = clamp(num(x?.[`${b}Below`], -40), -80, 0);
    out[`${b}Up`] = clamp(num(x?.[`${b}Up`], 1), 1, 10);
    out[`${b}Attack`] = clamp(num(x?.[`${b}Attack`], BAND_TIMES[b][0]), 0.1, 300);
    out[`${b}Release`] = clamp(num(x?.[`${b}Release`], BAND_TIMES[b][1]), 5, 3000);
    out[`${b}Gain`] = clamp(num(x?.[`${b}Gain`], 0), -24, 24);
  }
  return out;
}

// The settings maker for each built-in device a track holds (by its key); `wet`: a return's.
export const DEVICE_SETTINGS = {
  eq: (x) => eqOf(x), comp: (x) => compOf(x), saturator: (x) => saturatorOf(x), gate: (x) => gateOf(x), utility: (x) => utilityOf(x),
  autoFilter: (x) => autoFilterOf(x), chorus: (x) => chorusOf(x), phaser: (x) => phaserOf(x), multiband: (x) => multibandOf(x),
  reverb: (x, wet) => reverbOf(x, wet), delay: (x, wet) => delayOf(x, wet),
  glue: (x) => glueOf(x), limiter: (x) => trackLimiterOf(x), eq8: (x) => eq8Of(x), redux: (x) => reduxOf(x),
};
// The ones the engine takes as numbers (mixwasm.js effectFloats).
export const EFFECT_KEYS = ['autoFilter', 'chorus', 'phaser', 'reverb', 'delay', 'multiband', 'glue', 'limiter', 'eq8', 'redux'];

// A track's devices, in the order they run (a return's and a group's too). Each kind once; the
// plug-in slots are one device.
export const DEVICES = [
  { key: 'plugins', name: 'Plug-ins' },
  { key: 'eq', name: 'EQ' },
  { key: 'comp', name: 'Compressor' },
  { key: 'saturator', name: 'Saturator' },
  { key: 'gate', name: 'Gate' },
  { key: 'utility', name: 'Utility' },
  { key: 'autoFilter', name: 'Auto Filter' },
  { key: 'chorus', name: 'Chorus' },
  { key: 'phaser', name: 'Phaser' },
  { key: 'reverb', name: 'Reverb' },
  { key: 'delay', name: 'Delay' },
  { key: 'multiband', name: 'Multiband' },
  { key: 'glue', name: 'Glue Compressor' },
  { key: 'limiter', name: 'Limiter' },
  { key: 'eq8', name: 'EQ Eight' },
  { key: 'redux', name: 'Redux' },
];
const DEVICE_KEYS = DEVICES.map((d) => d.key);
export const DEFAULT_CHAIN = ['plugins', 'eq', 'comp'];
function returnChainOf(c, index) {
  // An older song's return: A ran the reverb, B the delay.
  if (!Array.isArray(c)) return ['plugins', index % 2 === 0 ? 'reverb' : 'delay'];
  const out = [];
  for (const k of c) if (DEVICE_KEYS.includes(k) && !out.includes(k)) out.push(k);
  if (!out.includes('plugins')) out.unshift('plugins');
  return out;
}
export function chainOf(c) {
  if (!Array.isArray(c)) return DEFAULT_CHAIN.slice();
  const out = [];
  for (const k of c) if (DEVICE_KEYS.includes(k) && !out.includes(k)) out.push(k);
  if (!out.includes('plugins')) out.unshift('plugins'); // always there: it holds the VST3 slots
  return out;
}

// The built-in synth (engine synth.rs). Waves: 'sine', 'triangle', 'saw', 'square'.
export const WAVES = ['sine', 'triangle', 'saw', 'square'];
const adsrOf = (a, d) => ({
  attack: clamp(num(a?.attack, d.attack), 0.1, 10000),
  decay: clamp(num(a?.decay, d.decay), 1, 20000),
  sustain: clamp(num(a?.sustain, d.sustain), 0, 1),
  release: clamp(num(a?.release, d.release), 1, 20000),
});
export function synthOf(x) {
  const wave = (w, d) => (WAVES.includes(w) ? w : d);
  return {
    osc1: wave(x?.osc1, 'saw'),
    osc2: wave(x?.osc2, 'saw'),
    semis: clamp(Math.round(num(x?.semis, 0)), -24, 24),
    cents: clamp(num(x?.cents, 7), -100, 100),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
    sub: clamp(num(x?.sub, 0), 0, 1),
    cutoff: clamp(num(x?.cutoff, 2400), 20, 20000),
    resonance: clamp(num(x?.resonance, 0.2), 0, 0.98),
    filterEnv: clamp(num(x?.filterEnv, 2), -8, 8),
    velocityFilter: clamp(num(x?.velocityFilter, 1), 0, 4),
    amp: adsrOf(x?.amp, { attack: 3, decay: 300, sustain: 0.7, release: 250 }),
    filter: adsrOf(x?.filter, { attack: 2, decay: 400, sustain: 0.2, release: 300 }),
    gain: clamp(num(x?.gain, -12), -48, 12),
  };
}

// ---- The Wavetable synth (engine wavetable.rs) ----

// The built-in tables, in the engine's order (wavetable::BUILTINS); 'user' plays `media`, a
// wavetable WAV of the song (cycles of 2048 samples).
export const WAVETABLES = ['basic', 'pwm', 'formant', 'harmonics', 'sync', 'fold'];
export const WT_FILTERS = ['off', 'lowpass', 'highpass', 'bandpass', 'notch', 'ladder'];
export const WT_LFO_SHAPES = ['sine', 'triangle', 'saw', 'square', 'random'];
export const MOD_SOURCES = ['none', 'env2', 'env3', 'lfo1', 'lfo2', 'velocity', 'key', 'modwheel', 'pressure', 'random'];
export const MOD_DESTS = ['none', 'posA', 'posB', 'pitchA', 'pitchB', 'pitch', 'cutoff1', 'cutoff2', 'res1', 'res2', 'levelA', 'levelB', 'volume', 'pan'];
export const MOD_SLOTS = 8;
export const UNISON = 8;
const WT_OSC = [
  { on: true, table: 'basic', position: 0, level: 0.8 },
  { on: false, table: 'basic', position: 0.5, level: 0.8 },
];
const WT_FILTER = [
  { type: 'lowpass', cutoff: 4000, env: 2 },
  { type: 'off', cutoff: 200, env: 0 },
];
const WT_ENV = [
  { attack: 2, decay: 400, sustain: 0.8, release: 300 },
  { attack: 2, decay: 500, sustain: 0.3, release: 400 },
  { attack: 500, decay: 1000, sustain: 0.5, release: 500 },
];
const WT_LFO = [{ shape: 'sine', rate: 2 }, { shape: 'triangle', rate: 0.3 }];
const at = (list, i) => (Array.isArray(list) ? list[i] : null);
function wtOscOf(x, d) {
  const media = mediaOf(x?.media);
  return {
    on: x?.on == null ? d.on : !!x.on,
    table: x?.table === 'user' && media ? 'user' : pick(WAVETABLES, x?.table, d.table),
    media,
    name: nameOf(x?.name),
    position: share(x?.position, d.position),
    semis: clamp(Math.round(num(x?.semis, 0)), -48, 48),
    cents: clamp(num(x?.cents, 0), -100, 100),
    level: share(x?.level, d.level),
    pan: clamp(num(x?.pan, 0), -1, 1),
    unison: clamp(Math.round(num(x?.unison, 1)), 1, UNISON),
    detune: share(x?.detune, 0.25),
    spread: share(x?.spread, 0.5),
  };
}
export function wavetableOf(x) {
  return {
    osc: WT_OSC.map((d, i) => wtOscOf(at(x?.osc, i), d)),
    sub: share(x?.sub, 0),
    noise: share(x?.noise, 0),
    filter: WT_FILTER.map((d, i) => {
      const f = at(x?.filter, i);
      return {
        type: pick(WT_FILTERS, f?.type, d.type),
        cutoff: clamp(num(f?.cutoff, d.cutoff), 20, 20000),
        resonance: share(f?.resonance, 0.2),
        env: clamp(num(f?.env, d.env), -8, 8),
        key: share(f?.key, 0),
        drive: clamp(num(f?.drive, 0), 0, 24),
      };
    }),
    parallel: !!x?.parallel,
    env: WT_ENV.map((d, i) => adsrOf(at(x?.env, i), d)),
    lfo: WT_LFO.map((d, i) => ({ shape: pick(WT_LFO_SHAPES, at(x?.lfo, i)?.shape, d.shape), rate: clamp(num(at(x?.lfo, i)?.rate, d.rate), 0.01, 40) })),
    mods: Array.from({ length: MOD_SLOTS }, (_, i) => {
      const m = at(x?.mods, i);
      return { source: pick(MOD_SOURCES, m?.source, 'none'), dest: pick(MOD_DESTS, m?.dest, 'none'), amount: clamp(num(m?.amount, 0), -1, 1) };
    }),
    velocity: share(x?.velocity, 0.6),
    gain: clamp(num(x?.gain, -12), -48, 12),
  };
}

// ---- The Sampler and the Drum Rack (engine sampler.rs) ----

export const INSTRUMENT_KINDS = ['synth', 'sampler', 'drums', 'wavetable'];
export const FILTERS = ['off', 'lowpass', 'highpass'];
export const PADS = 16;
export const FIRST_PAD = 36; // the first pad's note (C1)

export function samplerOf(x) {
  const start = share(x?.start, 0);
  const loopStart = share(x?.loopStart, 0);
  return {
    media: mediaOf(x?.media),
    name: nameOf(x?.name),
    root: clamp(Math.round(num(x?.root, 60)), 0, 127),
    transpose: clamp(Math.round(num(x?.transpose, 0)), -48, 48),
    fine: clamp(num(x?.fine, 0), -100, 100),
    start,
    end: Math.max(start + 0.001, share(x?.end, 1)),
    loop: !!x?.loop,
    loopStart,
    loopEnd: Math.max(loopStart + 0.001, share(x?.loopEnd, 1)),
    oneShot: !!x?.oneShot,
    amp: adsrOf(x?.amp, { attack: 1, decay: 500, sustain: 1, release: 200 }),
    velocity: share(x?.velocity, 0.6),
    filter: FILTERS.includes(x?.filter) ? x.filter : 'off',
    cutoff: clamp(num(x?.cutoff, 8000), 20, 20000),
    resonance: clamp(num(x?.resonance, 0.2), 0, 0.98),
    filterEnv: clamp(num(x?.filterEnv, 0), -8, 8),
    filterAmp: adsrOf(x?.filterAmp, { attack: 1, decay: 400, sustain: 0, release: 300 }),
    gain: clamp(num(x?.gain, 0), -48, 12),
    pan: clamp(num(x?.pan, 0), -1, 1),
    loopXfade: share(x?.loopXfade, 0),
    zones: (Array.isArray(x?.zones) ? x.zones : []).map(zoneOf).filter(Boolean).slice(0, ZONES),
  };
}

// The Sampler's key/velocity zones (engine sampler::ZONES): each its own sample (`media`) over
// keys lo..hi and velocities vlo..vhi (1..127, inclusive), around `root`, from `start` to `end`
// (shares of its sample). While there are zones they play in place of the Sampler's sample.
export const ZONES = 32;
export function zoneOf(z) {
  const media = mediaOf(z?.media);
  if (!media) return null;
  const key = (v, d) => clamp(Math.round(num(v, d)), 0, 127);
  const lo = key(z?.lo, 0), hi = Math.max(lo, key(z?.hi, 127));
  const vlo = clamp(Math.round(num(z?.vlo, 1)), 1, 127), vhi = Math.max(vlo, clamp(Math.round(num(z?.vhi, 127)), 1, 127));
  const start = share(z?.start, 0);
  return {
    media, name: nameOf(z?.name), lo, hi, vlo, vhi, root: key(z?.root, 60),
    start, end: Math.max(start + 0.0001, share(z?.end, 1)),
    tune: clamp(num(z?.tune, 0), -48, 48), gain: clamp(num(z?.gain, 0), -48, 12),
  };
}

// Samples dropped together on the Sampler: one key each, chromatically up from `first`, each
// at its own pitch on its key (Ableton's Sampler maps a multi-sample drop the same way).
export function chromaticZones(list, first = 60) {
  return list.slice(0, ZONES).map((m, i) => zoneOf({ media: m.media, name: m.name, lo: first + i, hi: first + i, root: first + i, start: m.start ?? 0, end: m.end ?? 1 }));
}

// Slice points (shares of the sample, within start..end) from transients at `hits` seconds
// in a sample `seconds` long: a slice starts at the start and at each hit at least `gap`
// seconds after the last; at most ZONES slices.
export function transientSlices(hits, seconds, start = 0, end = 1, gap = 0.05) {
  const cuts = [start];
  for (const h of [...hits].sort((a, b) => a - b)) {
    const x = h / seconds;
    if (x <= start || x >= end) continue;
    if ((x - cuts.at(-1)) * seconds >= gap) cuts.push(x);
  }
  return toSlices(cuts.slice(0, ZONES), end);
}

// Slice points every `beats` beats of a sample `seconds` long at `bpm` (a loop warped to the
// song, or played at its own speed), within start..end; at most ZONES slices.
export function beatSlices(seconds, bpm, beats, start = 0, end = 1) {
  const step = (beats * 60) / bpm / seconds;
  const cuts = [];
  if (!(step > 0)) return toSlices([start], end);
  for (let x = start; x < end - 1e-6 && cuts.length < ZONES; x += step) cuts.push(x);
  return toSlices(cuts, end);
}

const toSlices = (cuts, end) => cuts.map((a, i) => [a, i + 1 < cuts.length ? cuts[i + 1] : end]);

// Slices of one sample as zones, one key each up from `first` (36: C1, where a Drum Rack's
// pads start), each played at its own pitch.
export function sliceZones(media, name, slices, first = 36) {
  return slices.slice(0, ZONES).map(([start, end], i) => zoneOf({ media, name: `${name || 'Slice'} ${i + 1}`, lo: first + i, hi: first + i, root: first + i, start, end }));
}

// Slice to Drum Rack: the Sampler's zones (its slices) on the pads in order, one-shot, and the
// track plays the Drum Rack. The first 16 fit; the zones stay on the Sampler.
export function slicesToDrumRack(world, roomId, lane) {
  const t = ownerOf(world, roomId, lane);
  if (!t || !t.sampler.zones.length) return null;
  const pads = Array.from({ length: PADS }, (_, i) => {
    const z = t.sampler.zones[i];
    return z ? padOf({ media: z.media, name: z.name, start: z.start, end: z.end, tune: z.tune, gain: z.gain, oneShot: true }) : padOf(null);
  });
  setTrack(world, roomId, lane, { drums: { pads } });
  return setInstrument(world, roomId, lane, 'drums');
}

export function padOf(x) {
  const start = share(x?.start, 0);
  return {
    media: mediaOf(x?.media),
    name: nameOf(x?.name),
    gain: clamp(num(x?.gain, 0), -48, 12),
    pan: clamp(num(x?.pan, 0), -1, 1),
    tune: clamp(num(x?.tune, 0), -48, 48),
    amp: adsrOf(x?.amp, { attack: 0.1, decay: 1000, sustain: 1, release: 60 }),
    oneShot: x?.oneShot !== false,
    choke: clamp(Math.round(num(x?.choke, 0)), 0, 16),
    velocity: share(x?.velocity, 0.6),
    start,
    end: Math.max(start + 0.001, share(x?.end, 1)),
  };
}

export const drumsOf = (x) => ({ pads: Array.from({ length: PADS }, (_, i) => padOf(Array.isArray(x?.pads) ? x.pads[i] : null)) });

// A pad's note name, as Ableton names them (36 is C1).
export const noteName = (n) => `${['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'][n % 12]}${Math.floor(n / 12) - 2}`;

// Makes a track play `kind` ('synth', 'sampler' or 'drums'), or an audio track (null). Its
// sampler and pads are kept either way, so switching back finds them.
export function setInstrument(world, roomId, lane, kind) {
  const t = ownerOf(world, roomId, lane);
  if (!t) return null;
  if (!kind) return setTrack(world, roomId, lane, { instrument: null });
  return setTrack(world, roomId, lane, { instrument: t.instrument || synthOf(null), instrumentKind: INSTRUMENT_KINDS.includes(kind) ? kind : 'synth' });
}

// Changes one Drum Rack pad (0..15).
export function setPad(world, roomId, lane, pad, changes) {
  const t = ownerOf(world, roomId, lane);
  if (!t || !Number.isInteger(pad) || pad < 0 || pad >= PADS) return null;
  const pads = t.drums.pads.map((p, i) => (i === pad ? padOf({ ...p, ...changes, amp: { ...p.amp, ...(changes.amp || {}) } }) : p));
  return setTrack(world, roomId, lane, { drums: { pads } });
}

// The files the tracks' samplers and pads play: they belong to the song like its takes.
export function instrumentMedia(world, roomId) {
  const out = new Set();
  for (const t of tracksOf(world, roomId)) {
    if (t.sampler.media) out.add(t.sampler.media);
    for (const z of t.sampler.zones) out.add(z.media);
    for (const p of t.drums.pads) if (p.media) out.add(p.media);
    for (const o of t.wavetable.osc) if (o.table === 'user' && o.media) out.add(o.media);
  }
  return [...out];
}

// The effect slots a track has for plug-ins (after the instrument, before the EQ).
export const INSERTS = 4;

function pluginOf(p) {
  if (!p || typeof p.path !== 'string' || !p.path) return null;
  const slot = Number.isInteger(p.slot) && p.slot >= -1 && p.slot < INSERTS ? p.slot : null;
  if (slot == null) return null;
  return {
    slot,
    path: p.path,
    cid: typeof p.cid === 'string' && /^[0-9a-f]{32}$/.test(p.cid) ? p.cid : null,
    name: typeof p.name === 'string' && p.name ? p.name.slice(0, 80) : p.path.split(/[\\/]/).pop().replace(/\.vst3$/i, ''),
    instrument: !!p.instrument,
    state: typeof p.state === 'string' ? p.state : null,
    // The names of its automated parameters, and their values as last set (0..1), by id.
    names: idMap(p.names, (v) => (typeof v === 'string' ? v.slice(0, 60) : null)),
    values: idMap(p.values, (v) => (Number.isFinite(Number(v)) ? clamp(Number(v), 0, 1) : null)),
  };
}

const idMap = (o, f) => Object.fromEntries(Object.entries(o && typeof o === 'object' ? o : {}).filter(([k]) => /^\d+$/.test(k)).map(([k, v]) => [k, f(v)]).filter(([, v]) => v != null));

// Remembers a plug-in parameter's name (and its value now) for its automation lane.
export function nameParam(world, roomId, lane, slot, id, name, value) {
  const t = ownerOf(world, roomId, lane);
  const p = t?.plugins.find((x) => x.slot === slot);
  if (!p) return null;
  const next = { ...p, names: { ...p.names, [id]: name }, values: value == null ? p.values : { ...p.values, [id]: value } };
  return setTrack(world, roomId, lane, { plugins: t.plugins.map((x) => (x.slot === slot ? next : x)) });
}

const pluginsOf = (list) => {
  const bySlot = new Map();
  for (const p of Array.isArray(list) ? list : []) {
    const q = pluginOf(p);
    if (q) bySlot.set(q.slot, q);
  }
  return [...bySlot.values()].sort((a, b) => a.slot - b.slot);
};

// Puts a VST3 plug-in in a track's slot ({ path, cid, name, instrument, state? }), or empties it (null).
export function setPlugin(world, roomId, lane, slot, plugin) {
  const t = ownerOf(world, roomId, lane);
  if (!t) return null;
  const rest = t.plugins.filter((p) => p.slot !== slot);
  const was = t.plugins.find((p) => p.slot === slot);
  const next = plugin ? pluginOf({ ...plugin, slot }) : null;
  // A different plug-in (or none) there: the old one's automation goes with it.
  const same = was && next && was.path === next.path && was.cid === next.cid;
  const automation = same ? t.automation : Object.fromEntries(Object.entries(t.automation).filter(([k]) => plugOfKey(k)?.slot !== slot));
  return setTrack(world, roomId, lane, { plugins: next ? [...rest, same ? { ...next, names: was.names, values: was.values } : next] : rest, automation });
}

// Keeps a plug-in's settings (base64) in the song, without an undo step of its own.
export function setPluginState(world, roomId, lane, slot, state) {
  const t = ownerOf(world, roomId, lane);
  const p = t?.plugins.find((x) => x.slot === slot);
  if (!p || p.state === state) return null;
  return setTrack(world, roomId, lane, { plugins: t.plugins.map((x) => (x.slot === slot ? { ...x, state } : x)) });
}

const sendsOf = (s) => RETURN_KEYS.map((_, i) => clamp(num(Array.isArray(s) ? s[i] : 0, 0), 0, 1));
const presOf = (s) => RETURN_KEYS.map((_, i) => !!(Array.isArray(s) && s[i]));

function normTrack(saved, lane) {
  return {
    lane,
    name: typeof saved?.name === 'string' && saved.name.trim() ? saved.name.trim().slice(0, 60) : `Track ${lane + 1}`,
    color: saved?.color || TRACK_COLORS[lane % TRACK_COLORS.length],
    gain: clamp(num(saved?.gain, 1), 0, 4),
    pan: clamp(num(saved?.pan, 0), -1, 1),
    mute: !!saved?.mute,
    solo: !!saved?.solo,
    sends: sendsOf(saved?.sends),
    sendsPre: presOf(saved?.sendsPre),
    eq: eqOf(saved?.eq),
    comp: compOf(saved?.comp),
    saturator: saturatorOf(saved?.saturator),
    gate: gateOf(saved?.gate),
    utility: utilityOf(saved?.utility),
    autoFilter: autoFilterOf(saved?.autoFilter),
    chorus: chorusOf(saved?.chorus),
    phaser: phaserOf(saved?.phaser),
    reverb: reverbOf(saved?.reverb),
    delay: delayOf(saved?.delay),
    multiband: multibandOf(saved?.multiband),
    glue: glueOf(saved?.glue),
    limiter: trackLimiterOf(saved?.limiter),
    eq8: eq8Of(saved?.eq8),
    redux: reduxOf(saved?.redux),
    chain: chainOf(saved?.chain),
    // Groups: a group track plays what its tracks send it; `output` is the group a track sends
    // into (null: the master). `sidechain` is the track a compressor or gate listens to.
    group: !!saved?.group,
    folded: !!saved?.folded,
    output: laneOrNull(saved?.output),
    // compPre/gatePre: it listens before the source's fader and mute (a muted ghost kick keys).
    sidechain: {
      comp: laneOrNull(saved?.sidechain?.comp), gate: laneOrNull(saved?.sidechain?.gate),
      compPre: !!saved?.sidechain?.compPre, gatePre: !!saved?.sidechain?.gatePre,
    },
    instrument: saved?.instrument ? synthOf(saved.instrument) : null,
    instrumentKind: INSTRUMENT_KINDS.includes(saved?.instrumentKind) ? saved.instrumentKind : 'synth',
    sampler: samplerOf(saved?.sampler),
    drums: drumsOf(saved?.drums),
    wavetable: wavetableOf(saved?.wavetable),
    plugins: pluginsOf(saved?.plugins),
    automation: automationOf(saved?.automation),
    takeLanes: !!saved?.takeLanes,
    midiChain: midiChainOf(saved?.midiChain),
    ...Object.fromEntries(MIDI_FX.map((d) => [d.key, MIDI_FX_SETTINGS[d.key](saved?.[d.key])])),
  };
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const laneOrNull = (v) => (Number.isInteger(v) && v >= 0 && v < MAX_TRACKS ? v : null);

// Routes that can't be: a track sending into something that isn't a group, or round in a loop,
// goes to the master; a sidechain from itself or a track that isn't there listens to itself.
function fixRoutes(tracks) {
  for (const t of tracks) {
    if (t.output != null && (t.output === t.lane || !tracks[t.output]?.group)) t.output = null;
    for (const k of ['comp', 'gate']) if (t.sidechain[k] != null && (t.sidechain[k] === t.lane || !tracks[t.sidechain[k]])) t.sidechain[k] = null;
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
    const wanted = tracks.map((t) => ({ ...t.sidechain }));
    for (const t of tracks) t.sidechain = { ...t.sidechain, comp: null, gate: null };
    tracks.forEach((t, i) => {
      for (const k of ['comp', 'gate']) {
        if (wanted[i][k] == null) continue;
        t.sidechain[k] = wanted[i][k];
        if (routesLoop(tracks)) t.sidechain[k] = null;
      }
    });
  }
  return tracks;
}

// Whether the tracks' routes make a loop the engine would refuse: a track has to play after its
// group's tracks and after the tracks its sidechains listen to.
export function routesLoop(tracks) {
  const n = tracks.length;
  const after = (t) => [t.sidechain?.comp, t.sidechain?.gate].filter((k) => k != null);
  const indeg = new Array(n).fill(0);
  const edges = Array.from({ length: n }, () => []); // from → to: from runs first
  for (const t of tracks) {
    if (t.output != null && t.output < n) { edges[t.lane].push(t.output); indeg[t.output]++; }
    for (const k of after(t)) if (k < n) { edges[k].push(t.lane); indeg[t.lane]++; }
  }
  const queue = indeg.flatMap((d, i) => (d === 0 ? [i] : []));
  for (let i = 0; i < queue.length; i++) for (const to of edges[queue[i]]) if (--indeg[to] === 0) queue.push(to);
  return queue.length < n;
}

// Whether a track could take these route changes ({ output } or { sidechain: { comp } }) without
// a loop.
export function canRoute(tracks, lane, changes) {
  const next = tracks.map((t) => (t.lane === lane ? { ...t, ...changes, sidechain: { ...t.sidechain, ...changes.sidechain } } : t));
  return !routesLoop(next);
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

// The track on `lane`, or the return on RETURN_LANE + r.
export function ownerOf(world, roomId, lane) {
  if (isReturnLane(lane)) return returnsOf(roomOf(world, roomId))[lane - RETURN_LANE] || null;
  return tracksOf(world, roomId)[lane] || null;
}

// Every track the song shows: at least MIN_TRACKS, and enough for every lane in use.
export function tracksOf(world, roomId) {
  const room = roomOf(world, roomId);
  if (!room) return [];
  const saved = new Map((Array.isArray(room.tracks) ? room.tracks : []).filter((t) => Number.isInteger(t?.lane)).map((t) => [t.lane, t]));
  const used = [...itemsIn(world, roomId).filter((i) => i.kind === 'memo' && i.at != null).map((i) => i.lane || 0), ...midiClipsOf(world, roomId).map((c) => c.lane), ...sessionLanes(room)];
  const count = clamp(Math.max(MIN_TRACKS, ...used.map((l) => l + 1), ...[...saved.keys()].map((l) => l + 1)), MIN_TRACKS, MAX_TRACKS);
  return fixRoutes(Array.from({ length: count }, (_, lane) => normTrack(saved.get(lane), lane)));
}

// Changes one track's settings; only what differs from the defaults is stored.
export function setTrack(world, roomId, lane, changes) {
  if (isReturnLane(lane)) return setReturn(world, roomId, lane - RETURN_LANE, changes);
  const room = roomOf(world, roomId);
  if (!room || !Number.isInteger(lane) || lane < 0 || lane >= MAX_TRACKS) return null;
  const list = Array.isArray(room.tracks) ? room.tracks.filter((t) => t?.lane !== lane) : [];
  const current = (Array.isArray(room.tracks) ? room.tracks : []).find((t) => t?.lane === lane) || {};
  const merged = { ...current, ...changes };
  // EQ and compressor changes are merged into the settings already there.
  const now = normTrack(current, lane);
  if (changes.eq) merged.eq = { ...now.eq, ...changes.eq };
  for (const k of ['comp', 'saturator', 'gate', 'utility', ...EFFECT_KEYS]) if (changes[k]) merged[k] = { ...now[k], ...changes[k] };
  if (changes.instrument) merged.instrument = { ...(now.instrument || {}), ...changes.instrument };
  if (changes.sampler) merged.sampler = { ...now.sampler, ...changes.sampler, amp: { ...now.sampler.amp, ...(changes.sampler.amp || {}) }, filterAmp: { ...now.sampler.filterAmp, ...(changes.sampler.filterAmp || {}) } };
  if (changes.wavetable) merged.wavetable = { ...now.wavetable, ...changes.wavetable };
  if (changes.sidechain) merged.sidechain = { ...now.sidechain, ...changes.sidechain };
  for (const d of MIDI_FX) if (changes[d.key]) merged[d.key] = { ...now[d.key], ...changes[d.key] };
  const next = normTrack(merged, lane);
  const base = normTrack(null, lane);
  const stored = { lane };
  for (const k of ['name', 'color', 'gain', 'pan', 'mute', 'solo', 'sends', 'sendsPre', 'eq', 'comp', 'saturator', 'gate', 'utility', ...EFFECT_KEYS, 'chain', 'group', 'folded', 'output', 'sidechain', 'instrument', 'instrumentKind', 'sampler', 'drums', 'wavetable', 'plugins', 'automation', 'takeLanes', 'midiChain', ...MIDI_FX.map((d) => d.key)]) if (!same(next[k], base[k])) stored[k] = next[k];
  if (Object.keys(stored).length > 1) list.push(stored);
  list.sort((a, b) => a.lane - b.lane);
  updateRoom(world, roomId, { tracks: list });
  return next;
}

// ---- Group tracks ----

// Shifts every lane at or past `at` by `by` (+1 makes room for a track there, -1 closes the gap
// a removed track leaves): clips, MIDI clips, track settings, and routes that name lanes.
function shiftLanes(world, roomId, at, by) {
  const room = roomOf(world, roomId);
  const move = (l) => (Number.isInteger(l) && l >= at ? l + by : l);
  for (const i of itemsIn(world, roomId)) if (Number.isInteger(i.lane) && i.lane >= at) updateItem(world, i.id, { lane: i.lane + by });
  const midi = Array.isArray(room.midi) ? room.midi.map((c) => (c && c.lane >= at ? { ...c, lane: c.lane + by } : c)) : room.midi;
  const tracks = (Array.isArray(room.tracks) ? room.tracks : []).map((t) => {
    const n = { ...t, lane: move(t.lane) };
    if ('output' in t) n.output = move(t.output);
    if (t.sidechain) n.sidechain = { ...t.sidechain, comp: move(t.sidechain.comp), gate: move(t.sidechain.gate) };
    return n;
  });
  updateRoom(world, roomId, { tracks, ...(midi ? { midi } : {}) });
  if (Array.isArray(room.midiMap)) {
    // Mappings follow their tracks; a removed track's go with it.
    const gone = by < 0 ? at + by : null;
    const midiMap = midiMapOf(room).flatMap((m) => {
      const t = targetParts(m.target);
      if (t?.lane == null || isReturnLane(t.lane)) return [m];
      if (t.lane === gone) return [];
      const to = move(t.lane);
      const rest = m.target.split(':').slice(2).join(':');
      return to >= 0 && to < MAX_TRACKS ? [{ ...m, target: `${m.target.split(':')[0]}:${to}:${rest}` }] : [];
    });
    updateRoom(world, roomId, { midiMap });
  }
  if (room.session?.slots) {
    const ses = sessionOf(room);
    const slots = {};
    for (const [lane, row] of Object.entries(ses.slots)) {
      const l = Number(lane);
      if (by < 0 && l === at + by) continue; // the lane that was taken away
      const to = move(l);
      if (to >= 0 && to < MAX_TRACKS) slots[to] = row;
    }
    updateRoom(world, roomId, { session: { ...ses, slots } });
  }
}

// Puts tracks into a new group track, made just above the first of them (Ctrl+G). Returns the
// group's lane, or null if there's no room for another track.
export function groupTracks(world, roomId, lanes, name = 'Group') {
  const before = tracksOf(world, roomId);
  const picked = [...new Set(lanes)].filter((l) => before[l]).sort((a, b) => a - b);
  // At the cap the last track has clips or settings (that's why it exists): shifting would lose it.
  if (!picked.length || before.length >= MAX_TRACKS) return null;
  const at = picked[0];
  // The new group goes where the picked tracks went (if they all went to the same place).
  const outs = new Set(picked.map((l) => before[l].output));
  const parent = outs.size === 1 ? [...outs][0] : null;
  shiftLanes(world, roomId, at, 1);
  setTrack(world, roomId, at, { name, color: before[at].color, group: true, output: parent != null && parent >= at ? parent + 1 : parent });
  for (const l of picked) setTrack(world, roomId, l + 1, { output: at });
  return at;
}

// Takes a group track away: its tracks go where it went (Ctrl+Shift+G).
export function ungroup(world, roomId, lane) {
  const tracks = tracksOf(world, roomId);
  const g = tracks[lane];
  if (!g?.group) return false;
  for (const t of tracks) if (t.output === lane) setTrack(world, roomId, t.lane, { output: g.output });
  for (const t of tracks) for (const k of ['comp', 'gate']) if (t.sidechain[k] === lane) setTrack(world, roomId, t.lane, { sidechain: { [k]: null } });
  const room = roomOf(world, roomId);
  updateRoom(world, roomId, { tracks: (room.tracks || []).filter((t) => t?.lane !== lane) });
  shiftLanes(world, roomId, lane + 1, -1);
  return true;
}

// Adds a device to a track's chain at `index` (the end if left out), switched on and at its
// defaults. One of each: a device already there just moves.
export function addDevice(world, roomId, lane, key, index) {
  const t = ownerOf(world, roomId, lane);
  if (!t || !DEVICE_KEYS.includes(key)) return null;
  const chain = t.chain.filter((k) => k !== key);
  chain.splice(index == null ? chain.length : clamp(index, 0, chain.length), 0, key);
  const changes = { chain };
  if (!t.chain.includes(key) && key !== 'plugins') {
    // A return's reverb and delay start all wet; everything else as on a track.
    changes[key] = { ...DEVICE_SETTINGS[key](null, !!t.ret), on: true };
  }
  return setTrack(world, roomId, lane, changes);
}

// Takes a device out of a track's chain (the plug-in slots stay).
export function removeDevice(world, roomId, lane, key) {
  const t = ownerOf(world, roomId, lane);
  if (!t || key === 'plugins') return null;
  return setTrack(world, roomId, lane, { chain: t.chain.filter((k) => k !== key) });
}

// Moves a device to `index` in its track's chain.
export function moveDevice(world, roomId, lane, key, index) {
  const t = ownerOf(world, roomId, lane);
  if (!t || !t.chain.includes(key)) return null;
  return addDevice(world, roomId, lane, key, index);
}

// ---- Warping: warp markers, modes and the clip's time map ----

export const WARP_MODES = ['beats', 'tones', 'complex', 'repitch'];
const r5 = (x) => Math.round(x * 1e5) / 1e5;

// A recording's warp: on, the tempo it was played at (bpm), its mode (Ableton's: Beats,
// Tones, Complex, Re-Pitch; songs from before modes were rendered as Tones), Beats' envelope
// (0..100, 100: each slice rings to its end) and its warp markers [{ s, b }]: source second s
// is pinned to beat b (counted from the recording's start). Between markers the audio
// stretches; outside them it plays at `bpm`.
export function warpOf(item) {
  const w = item?.warp || {};
  const markers = [];
  for (const m of Array.isArray(w.markers) ? w.markers : []) {
    const s = r5(Math.max(0, num(m?.s, NaN))), b = r5(num(m?.b, NaN));
    if (Number.isFinite(s) && Number.isFinite(b)) markers.push({ s, b });
  }
  markers.sort((x, y) => x.s - y.s);
  // Both increasing: a marker out of order is dropped.
  const kept = markers.filter((m, i) => i === 0 || (m.s > markers[i - 1].s && m.b > markers[i - 1].b));
  const out = { on: !!w.on, bpm: clamp(num(w.bpm, 120), 20, 999) };
  if (WARP_MODES.includes(w.mode)) out.mode = w.mode;
  if (w.envelope != null) out.envelope = clamp(Math.round(num(w.envelope, 100)), 0, 100);
  if (kept.length) out.markers = kept;
  return out;
}
export const warpMode = (w) => w?.mode || 'tones';

// Beats from the recording's start at its second s, through its warp markers.
export function warpBeat(w, s) {
  const r = w.bpm / 60, m = w.markers || [];
  if (!m.length) return s * r;
  if (s <= m[0].s) return m[0].b + (s - m[0].s) * r;
  const last = m[m.length - 1];
  if (s >= last.s) return last.b + (s - last.s) * r;
  let i = 0;
  while (m[i + 1].s <= s) i++;
  return m[i].b + ((s - m[i].s) * (m[i + 1].b - m[i].b)) / (m[i + 1].s - m[i].s);
}
// The recording's second at beat b of it (warpBeat backwards).
export function warpSecond(w, b) {
  const r = w.bpm / 60, m = w.markers || [];
  if (!m.length) return b / r;
  if (b <= m[0].b) return m[0].s + (b - m[0].b) / r;
  const last = m[m.length - 1];
  if (b >= last.b) return last.s + (b - last.b) / r;
  let i = 0;
  while (m[i + 1].b <= b) i++;
  return m[i].s + ((b - m[i].b) * (m[i + 1].s - m[i].s)) / (m[i + 1].b - m[i].b);
}

// How much longer a warped recording plays than it was recorded (1 when not warped), at the
// song's first tempo and without markers: the average stretch.
export function stretchOf(item, room) {
  const w = warpOf(item);
  return w.on && room ? w.bpm / tempoOf(room).bpm : 1;
}

export function setWarp(world, itemId, changes) {
  const item = itemOf(world, itemId);
  if (!item) return null;
  const next = warpOf({ warp: { ...warpOf(item), ...changes } });
  return updateItem(world, itemId, { warp: next });
}

// An item with its warp markers changed: the clip's start and end keep their beats (and so
// their place in the song) while the recording under them follows the markers, as Ableton's
// start and end markers do. Returns the changes for updateItem.
export function rewarp(item, markers) {
  const was = warpOf(item);
  const next = warpOf({ warp: { ...was, markers } });
  const changes = { warp: { ...next, markers: next.markers } };
  if (!was.on || !item.trim) return changes;
  const keep = (s) => (s == null ? s : ms(Math.max(0, warpSecond(next, warpBeat(was, s)))));
  changes.trim = { start: keep(num(item.trim.start, 0)), end: item.trim.end == null ? item.trim.end : keep(num(item.trim.end, 0)) };
  return changes;
}

// A warp marker on the recording's second s, where it plays now (so nothing moves yet). The
// first one brings one on the recording's start with it, so a drag always has a neighbour on
// each side. Returns its index, or the index of one already within 5 ms.
export function addWarpMarker(world, itemId, s) {
  const item = itemOf(world, itemId);
  if (!item) return null;
  const w = warpOf(item);
  // A clip that wasn't warped warps at the tempo where it is, so it plays as it did.
  const room = roomOf(world, item.room);
  if (!w.on && room) w.bpm = Math.round(bpmAt(tempoMapOf(room), num(item.at, 0)) * 100) / 100;
  const markers = w.markers || [];
  const near = markers.findIndex((m) => Math.abs(m.s - s) < 0.005);
  if (near >= 0) return near;
  if (!markers.length && s > 0.005) markers.push({ s: 0, b: r5(warpBeat(w, 0)) });
  markers.push({ s: r5(Math.max(0, s)), b: r5(warpBeat(w, s)) });
  markers.sort((a, b) => a.s - b.s);
  setWarp(world, itemId, { on: true, bpm: w.bpm, markers });
  return markers.findIndex((m) => Math.abs(m.s - s) < 1e-4);
}

// Warp marker i moved to beat b (of the recording), between its neighbours: the markers as
// they would be.
export function movedMarkers(w, i, b) {
  const markers = (w.markers || []).map((m) => ({ ...m }));
  const m = markers[i];
  if (!m) return markers;
  const gap = 1 / 64;
  const lo = i > 0 ? markers[i - 1].b + gap : -Infinity;
  const hi = i + 1 < markers.length ? markers[i + 1].b - gap : Infinity;
  m.b = r5(clamp(num(b, m.b), lo, hi));
  return markers;
}

// Moves warp marker i to beat b (of the recording), between its neighbours: the audio between
// them stretches to fit.
export function moveWarpMarker(world, itemId, i, b) {
  const item = itemOf(world, itemId);
  const w = item && warpOf(item);
  if (!w?.markers?.[i]) return null;
  return updateItem(world, itemId, rewarp(item, movedMarkers(w, i, b)));
}

export function removeWarpMarker(world, itemId, i) {
  const item = itemOf(world, itemId);
  const w = item && warpOf(item);
  if (!w?.markers?.[i]) return null;
  const markers = w.markers.filter((_, j) => j !== i);
  return updateItem(world, itemId, rewarp(item, markers.length ? markers : undefined));
}

// A clip's time map: where its recording's seconds fall in what it plays. [[o, s], ...] with
// o seconds into the rendered audio (which starts with the recording's start) and s seconds of
// the recording, both increasing; straight lines between (and on past the ends). Ramps in the
// tempo map are followed in eighths of a beat.
export function warpTimeMap(w, raw, map, beat0) {
  const bs = new Set([beat0, beat0 + warpBeat(w, raw)]);
  for (const m of w.markers || []) if (m.s > 0 && m.s < raw) bs.add(beat0 + m.b);
  const end = beat0 + warpBeat(w, raw);
  map.segs.forEach((g, i) => {
    const next = map.segs[i + 1]?.b ?? Infinity;
    if (g.b > beat0 && g.b < end) bs.add(g.b);
    if (g.k !== 0) for (let b = Math.max(g.b, Math.ceil(beat0 * 8) / 8); b < Math.min(next, end); b += 1 / 8) if (b > beat0) bs.add(b);
  });
  const t0 = timeAt(map, beat0);
  return [...bs].sort((a, b) => a - b).map((b) => [timeAt(map, b) - t0, warpSecond(w, b - beat0)]);
}

const lerpMap = (pts, x, from, to) => {
  if (pts.length < 2) return x;
  // Binary search: under a tempo ramp a clip's map has a point every eighth of a beat.
  let i = 0, hi = pts.length - 2;
  while (i < hi) { const m = (i + hi + 1) >> 1; if (pts[m][from] <= x) i = m; else hi = m - 1; }
  const [a, b] = [pts[i], pts[i + 1]];
  return a[to] + ((x - a[from]) * (b[to] - a[to])) / (b[from] - a[from]);
};
// The recording's second at `o` seconds into a clip's rendered audio, and back.
export const clipSource = (c, o) => lerpMap(c.map, o, 0, 1);
export const clipOffset = (c, s) => lerpMap(c.map, s, 1, 0);

// A recording on the time scale as a clip, or null. Times are on the time scale: a warped
// clip's offset, len and length are those of the audio it plays (its recording through its
// markers and the song's tempo map); `map` turns them into the recording's own seconds.
export function clipOf(item, room = null) {
  if (item?.kind !== 'memo' || item.at == null) return null;
  const take = activeTake(item);
  if (!take?.media) return null;
  const raw = Math.max(0, num(take.seconds, num(item.seconds, 0)));
  const w = warpOf(item);
  const at = Math.max(0, num(item.at, 0));
  const trimStart = clamp(num(item.trim?.start, 0), 0, raw);
  const trimEnd = clamp(num(item.trim?.end, raw), trimStart, raw);
  let map = [[0, 0], [raw || 1, raw || 1]];
  let beat0 = null;
  if (w.on && room) {
    const tm = tempoMapOf(room);
    beat0 = beatAt(tm, at) - warpBeat(w, trimStart);
    map = warpTimeMap(w, raw, tm, beat0);
  }
  const c = { map };
  const length = clipOffset(c, raw);
  const start = clipOffset(c, trimStart);
  const len = Math.max(0, clipOffset(c, trimEnd) - start);
  return {
    id: item.id,
    lane: Math.max(0, Math.round(num(item.lane, 0))),
    at,
    media: take.media,
    take: take.id,
    length,
    offset: start,
    len,
    gain: clamp(num(item.gain, 1), 0, 4),
    fadeIn: clamp(num(item.fade?.in, 0), 0, len),
    fadeOut: clamp(num(item.fade?.out, 0), 0, len),
    name: (item.text || take.name || 'Recording').slice(0, 80),
    xfade: clamp(num(item.xfade, 0), 0, 60),
    envelopes: clipEnvelopesOf(item.envelopes),
    stretch: raw > 0 ? length / raw : 1,
    warp: w,
    map,
    beat0,
    raw,
  };
}

const clipOfId = (world, id) => { const item = itemOf(world, id); return clipOf(item, item ? roomOf(world, item.room) : null); };

export const clipsOf = (world, roomId) => {
  const room = roomOf(world, roomId);
  return itemsIn(world, roomId).filter((i) => !i.binned).map((i) => clipOf(i, room)).filter(Boolean);
};

// Recordings not on the time scale: Lite's bin, ready to drag onto a track.
export const binOf = (world, roomId) => itemsIn(world, roomId).filter((i) => i.kind === 'memo' && i.at == null && !i.binned && activeTake(i));

// Group tracks hold no clips: a clip moved onto one stays on its own track.
const isGroupLane = (world, roomId, lane) => !!tracksOf(world, roomId)[lane]?.group;

// Where a new clip aimed at `lane` goes: the lane itself, or for a group, its first track (or
// failing that the first ordinary track below it); null if there is none.
export function clipLane(tracks, lane) {
  if (!tracks[lane]?.group) return lane;
  const child = tracks.find((t) => t.output === lane && !t.group);
  if (child) return child.lane;
  return tracks.find((t) => t.lane > lane && !t.group)?.lane ?? null;
}

export function moveClip(world, itemId, { at, lane }) {
  const m = midiFind(world, itemId);
  const roomId = m ? m.room.id : itemOf(world, itemId)?.room;
  if (lane != null && isGroupLane(world, roomId, Math.round(num(lane, 0)))) {
    // A clip already on a track stays there; one from the bin goes to the group's first track.
    const placed = m ? true : itemOf(world, itemId)?.at != null;
    lane = placed ? null : clipLane(tracksOf(world, roomId), Math.round(num(lane, 0)));
  }
  if (m) return updateMidi(world, itemId, { at, lane });
  const changes = {};
  if (at != null) changes.at = Math.max(0, Math.round(num(at, 0) * 1000) / 1000);
  if (lane != null) changes.lane = clamp(Math.round(num(lane, 0)), 0, MAX_TRACKS - 1);
  return updateItem(world, itemId, changes);
}

export function trimClip(world, itemId, { start, end }) {
  return updateItem(world, itemId, { trim: { start: Math.max(0, num(start, 0)), end: Math.max(0, num(end, 0)) } });
}

export function fadeClip(world, itemId, { fadeIn, fadeOut }) {
  return updateItem(world, itemId, { fade: { in: Math.max(0, num(fadeIn, 0)), out: Math.max(0, num(fadeOut, 0)) } });
}

const ms = (t) => Math.round(t * 1000) / 1000;

// The loop brace. Off with no length until someone sets it.
export function loopOf(room) {
  const l = room?.loop || {};
  const start = Math.max(0, num(l.start, 0));
  const end = Math.max(start, num(l.end, start));
  return { start, end, on: !!l.on && end > start };
}

export function setLoop(world, roomId, changes) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const next = { ...loopOf(room), ...changes };
  const start = ms(Math.max(0, num(next.start, 0)));
  const end = ms(Math.max(start, num(next.end, start)));
  updateRoom(world, roomId, { loop: { start, end, on: !!next.on && end > start } });
  return loopOf(roomOf(world, roomId));
}

// The master: its chain (EQ, glue compressor, limiter, in that order) and fader.
// A glue compressor's starting point: gentle, slow enough to keep the transients.
const GLUE = { threshold: -12, ratio: 2, attack: 10, release: 200, knee: 6, makeup: 0 };
export const limiterOf = (l) => ({
  on: !!l?.on,
  gain: clamp(num(l?.gain, 0), 0, 24),
  ceiling: clamp(num(l?.ceiling, -1), -12, 0),
  release: clamp(num(l?.release, 100), 1, 1000),
});
export const masterOf = (room) => {
  const m = room?.master || {};
  return {
    gain: clamp(num(m.gain, 1), 0, 4),
    eq: eqOf(m.eq),
    comp: compOf({ ...GLUE, ...(m.comp || {}) }),
    limiter: limiterOf(m.limiter),
  };
};

// Changes the master: { gain?, eq?: {...}, comp?: {...}, limiter?: {...} }, each merged into
// what is there.
export function setMaster(world, roomId, changes) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const now = masterOf(room);
  const saved = room.master || {};
  const next = { ...saved };
  if (changes.gain != null) next.gain = clamp(num(changes.gain, 1), 0, 4);
  if (changes.eq) next.eq = eqOf({ ...now.eq, ...changes.eq });
  if (changes.comp) next.comp = compOf({ ...now.comp, ...changes.comp });
  if (changes.limiter) next.limiter = limiterOf({ ...now.limiter, ...changes.limiter });
  updateRoom(world, roomId, { master: next });
  return masterOf(room);
}

// The return tracks, as tracks are: { index, key 'A'.., lane (RETURN_LANE + index), ret: true,
// name, color, gain, pan, mute, solo, sends and sendsPre (to later returns only), eq, comp,
// saturator, gate, utility, reverb, delay (on and all wet unless saved otherwise), autoFilter,
// chorus, phaser, multiband, chain, plugins, automation (none yet) }.
export function returnsOf(room) {
  const saved = Array.isArray(room?.returns) ? room.returns.slice(0, MAX_RETURNS) : [{}, {}];
  return saved.map((x, i) => normReturn(x, i));
}

const FX_NAMES = { reverb: 'Reverb', delay: 'Delay' };
function normReturn(x, i) {
  const chain = returnChainOf(x?.chain, i);
  const sends = sendsOf(x?.sends).map((v, j) => (j > i ? v : 0));
  return {
    index: i, key: RETURN_KEYS[i], lane: RETURN_LANE + i, ret: true,
    name: typeof x?.name === 'string' && x.name.trim() ? x.name.trim().slice(0, 60) : FX_NAMES[chain.find((k) => FX_NAMES[k])] || 'Return',
    color: typeof x?.color === 'string' && x.color ? x.color : RETURN_COLORS[i % RETURN_COLORS.length],
    gain: clamp(num(x?.gain, 1), 0, 4), pan: clamp(num(x?.pan, 0), -1, 1), mute: !!x?.mute, solo: !!x?.solo,
    sends, sendsPre: presOf(x?.sendsPre),
    eq: eqOf(x?.eq), comp: compOf(x?.comp), saturator: saturatorOf(x?.saturator), gate: gateOf(x?.gate), utility: utilityOf(x?.utility),
    reverb: reverbOf(x?.reverb, true), delay: delayOf(x?.delay, true),
    autoFilter: autoFilterOf(x?.autoFilter), chorus: chorusOf(x?.chorus), phaser: phaserOf(x?.phaser), multiband: multibandOf(x?.multiband),
    glue: glueOf(x?.glue), limiter: trackLimiterOf(x?.limiter), eq8: eq8Of(x?.eq8), redux: reduxOf(x?.redux),
    chain, plugins: pluginsOf(x?.plugins), automation: {},
    // What a track has that a return doesn't, so code for tracks can take either.
    output: null, sidechain: { comp: null, gate: null, compPre: false, gatePre: false }, instrument: null, group: false,
  };
}

// What a return keeps in the song: everything it is, but what is worked out from its place.
// The devices that came after returns are kept only once changed.
function storedReturn(r) {
  const { index, key, lane, ret, automation, output, sidechain, instrument, group, ...rest } = r;
  for (const k of ['autoFilter', 'chorus', 'phaser', 'multiband', 'glue', 'limiter', 'eq8', 'redux']) if (same(rest[k], DEVICE_SETTINGS[k](null))) delete rest[k];
  return rest;
}

function writeReturns(world, roomId, list) {
  updateRoom(world, roomId, { returns: list.map((r, i) => storedReturn(normReturn(r, i))) });
}

// Changes one return's settings; device changes are merged into what is there.
export function setReturn(world, roomId, index, changes) {
  const room = roomOf(world, roomId);
  const list = returnsOf(room);
  const cur = list[index];
  if (!room || !cur) return null;
  const next = { ...cur, ...changes };
  for (const k of ['eq', 'comp', 'saturator', 'gate', 'utility', ...EFFECT_KEYS]) if (changes[k]) next[k] = { ...cur[k], ...changes[k] };
  list[index] = next;
  writeReturns(world, roomId, list);
  return returnsOf(roomOf(world, roomId))[index];
}

// Adds a return track at the end (Ctrl+Alt+T), with the reverb or the delay. Returns its
// index, or null when there are MAX_RETURNS already.
export function addReturn(world, roomId, kind = 'reverb') {
  const room = roomOf(world, roomId);
  const list = returnsOf(room);
  if (!room || list.length >= MAX_RETURNS) return null;
  const fx = FX_NAMES[kind] ? kind : 'reverb';
  list.push({ chain: ['plugins', fx], name: FX_NAMES[fx] });
  writeReturns(world, roomId, list);
  return list.length - 1;
}

// Takes a return track away: the sends to it go, and those to later returns move up a letter
// (their automation too).
export function removeReturn(world, roomId, index) {
  const room = roomOf(world, roomId);
  const list = returnsOf(room);
  if (!room || !list[index]) return false;
  const drop = (a) => a.filter((_, j) => j !== index).concat([a[0] === true || a[0] === false ? false : 0]);
  const keys = AUTOMATABLE.filter((a) => a.send != null);
  const moveAuto = (auto) => {
    const out = {};
    for (const [k, v] of Object.entries(auto || {})) {
      const a = keys.find((x) => x.key === k);
      if (!a) out[k] = v;
      else if (a.send > index) out[keys[a.send - 1].key] = v;
      else if (a.send < index) out[k] = v;
    }
    return out;
  };
  for (const t of tracksOf(world, roomId)) {
    if (!t.sends.some((v) => v > 0) && !t.sendsPre.some(Boolean) && !keys.some((a) => t.automation[a.key])) continue;
    setTrack(world, roomId, t.lane, { sends: drop(t.sends), sendsPre: drop(t.sendsPre), automation: moveAuto(t.automation) });
  }
  const rest = list.filter((_, j) => j !== index).map((r) => ({ ...r, sends: drop(r.sends), sendsPre: drop(r.sendsPre) }));
  writeReturns(world, roomId, rest);
  return true;
}

// Gain in decibels and back. Silence is -Infinity dB.
export const toDb = (g) => (g > 0 ? 20 * Math.log10(g) : -Infinity);
export const fromDb = (db) => (db <= -70 ? 0 : 10 ** (db / 20));

// A copy of a clip placed at `at` on `lane` (both optional). It shares the original's audio.
export function copyClip(world, itemId, { at, lane } = {}, now = Date.now()) {
  const m = midiFind(world, itemId);
  if (m) {
    const c = JSON.parse(JSON.stringify(m.list[m.i]));
    c.id = newId('x', now);
    if (at != null) c.at = at;
    if (lane != null) c.lane = lane;
    c.lane = clipLane(tracksOf(world, m.room.id), c.lane) ?? m.list[m.i].lane;
    m.list.push(normMidi(c));
    updateRoom(world, m.room.id, { midi: m.list });
    return m.list[m.list.length - 1];
  }
  const src = itemOf(world, itemId);
  if (!src) return null;
  const copy = JSON.parse(JSON.stringify(src));
  copy.id = newId('i', now);
  copy.created = now;
  copy.updated = now;
  copy.x = num(src.x, 200) + 24;
  copy.y = num(src.y, 160) + 24;
  if (at != null) copy.at = ms(Math.max(0, num(at, 0)));
  if (lane != null) copy.lane = clamp(Math.round(num(lane, 0)), 0, MAX_TRACKS - 1);
  if (copy.lane != null) copy.lane = clipLane(tracksOf(world, src.room), copy.lane) ?? src.lane;
  world.items.push(copy);
  return copy;
}

// Splits a clip at time `t` (seconds on the time scale). The left part keeps the item; the right
// part is a new item. Returns it, or null when `t` isn't inside the clip.
export function splitClip(world, itemId, t, now = Date.now()) {
  const m = midiFind(world, itemId);
  if (m) {
    const c = m.list[m.i];
    if (t <= c.at + 0.001 || t >= c.at + c.len - 0.001) return null;
    const tm = tempoMapOf(m.room);
    const beats = beatAt(tm, t) - beatAt(tm, c.at);
    const right = copyClip(world, itemId, { at: t }, now);
    updateMidi(world, right.id, { len: c.at + c.len - t, offset: c.offset + beats });
    updateMidi(world, itemId, { len: t - c.at });
    return midiFind(world, right.id).list.find((x) => x.id === right.id);
  }
  const c = clipOfId(world, itemId);
  if (!c || t <= c.at + 0.001 || t >= c.at + c.len - 0.001) return null;
  // Trims are kept in the recording's own seconds.
  const src = (o) => ms(clipSource(c, o));
  const cut = c.offset + (t - c.at);
  const right = copyClip(world, itemId, { at: t }, now);
  right.trim = { start: src(cut), end: src(c.offset + c.len) };
  right.fade = { in: 0, out: c.fadeOut };
  updateItem(world, itemId, { trim: { start: src(c.offset), end: src(cut) }, fade: { in: c.fadeIn, out: 0 } }, now);
  return right;
}

// Drags one edge of a clip to time `t`. The left edge moves the clip's start and its trim
// together, so the audio stays where it was on the time scale.
export function resizeClip(world, itemId, edge, t) {
  const m = midiFind(world, itemId);
  if (m) {
    const c = m.list[m.i];
    const MIN = 0.05;
    if (edge === 'start') {
      // The notes stay where they are on the time scale; a MIDI clip can grow both ways.
      const tm = tempoMapOf(m.room);
      const b0 = beatAt(tm, c.at) - c.offset; // the clip's beat 0
      const at = clamp(t, Math.max(0, timeAt(tm, b0)), c.at + c.len - MIN);
      return updateMidi(world, itemId, { at, len: c.at + c.len - at, offset: Math.max(0, beatAt(tm, at) - b0) });
    }
    return updateMidi(world, itemId, { len: Math.max(MIN, t - c.at) });
  }
  const c = clipOfId(world, itemId);
  if (!c) return null;
  const MIN = 0.01;
  const src = (o) => ms(clamp(clipSource(c, o), 0, c.raw));
  if (edge === 'start') {
    const at = clamp(t, c.at - c.offset, c.at + c.len - MIN);
    const start = c.offset + (at - c.at);
    return updateItem(world, itemId, { at: ms(Math.max(0, at)), trim: { start: src(start), end: src(c.offset + c.len) } });
  }
  const end = clamp(c.offset + (t - c.at), c.offset + MIN, c.length);
  return updateItem(world, itemId, { trim: { start: src(c.offset), end: src(end) } });
}

// ---- MIDI clips ----

export function noteOf(n) {
  return {
    p: clamp(Math.round(num(n?.p, 60)), 0, 127),
    t: Math.max(0, num(n?.t, 0)),
    d: Math.max(1 / 64, num(n?.d, 1)),
    v: clamp(Math.round(num(n?.v, 100)), 1, 127),
  };
}

// The scales a MIDI clip can be in: steps above the root.
export const SCALES = {
  major: { name: 'Major', steps: [0, 2, 4, 5, 7, 9, 11] },
  minor: { name: 'Minor', steps: [0, 2, 3, 5, 7, 8, 10] },
  dorian: { name: 'Dorian', steps: [0, 2, 3, 5, 7, 9, 10] },
  phrygian: { name: 'Phrygian', steps: [0, 1, 3, 5, 7, 8, 10] },
  lydian: { name: 'Lydian', steps: [0, 2, 4, 6, 7, 9, 11] },
  mixolydian: { name: 'Mixolydian', steps: [0, 2, 4, 5, 7, 9, 10] },
  locrian: { name: 'Locrian', steps: [0, 1, 3, 5, 6, 8, 10] },
  'harmonic-minor': { name: 'Harmonic Minor', steps: [0, 2, 3, 5, 7, 8, 11] },
  'melodic-minor': { name: 'Melodic Minor', steps: [0, 2, 3, 5, 7, 9, 11] },
  'major-pentatonic': { name: 'Major Pentatonic', steps: [0, 2, 4, 7, 9] },
  'minor-pentatonic': { name: 'Minor Pentatonic', steps: [0, 3, 5, 7, 10] },
  blues: { name: 'Minor Blues', steps: [0, 3, 5, 6, 7, 10] },
  'whole-tone': { name: 'Whole Tone', steps: [0, 2, 4, 6, 8, 10] },
  diminished: { name: 'Half-Whole Diminished', steps: [0, 1, 3, 4, 6, 7, 9, 10] },
};

export function scaleOf(s) {
  return {
    on: !!s?.on,
    root: clamp(Math.round(num(s?.root, 0)), 0, 11),
    mode: Object.hasOwn(SCALES, s?.mode) ? s.mode : 'major',
  };
}

function normMidi(c) {
  return {
    ...(c.scale ? { scale: scaleOf(c.scale) } : {}),
    ...(GROOVES.some((g) => g.id === c.groove) ? { groove: c.groove } : {}),
    id: String(c.id),
    lane: clamp(Math.round(num(c.lane, 0)), 0, MAX_TRACKS - 1),
    at: Math.max(0, Math.round(num(c.at, 0) * 1000) / 1000),
    len: Math.max(0.05, num(c.len, 2)),
    offset: Math.max(0, num(c.offset, 0)),
    name: typeof c.name === 'string' ? c.name.slice(0, 60) : 'MIDI',
    notes: (Array.isArray(c.notes) ? c.notes : []).map(noteOf).sort((a, b) => a.t - b.t || a.p - b.p),
    ...withLanes(c.cc),
    ...withEnvelopes(c.envelopes),
  };
}

// A clip's envelopes as saved, made valid: { [key]: [[t, v], ...] } in time order, empty lanes
// left out. Audio clips have gain and pan (their own seconds); MIDI clips any automation key
// (beats). Extra entries in a point (a curve, say) are kept.
const ENV_POINTS = 2000;
export function clipEnvelopesOf(e) {
  const out = {};
  if (!e || typeof e !== 'object') return out;
  for (const [key, list] of Object.entries(e)) {
    if (!Array.isArray(list) || !/^[a-zA-Z0-9:-]{1,40}$/.test(key)) continue;
    const pts = list.filter((p) => Array.isArray(p) && Number.isFinite(p[0]) && Number.isFinite(p[1]))
      .map((p) => [Math.max(0, p[0]), p[1], ...p.slice(2)]).sort((a, b) => a[0] - b[0]).slice(0, ENV_POINTS);
    if (pts.length) out[key] = pts;
  }
  return out;
}
function withEnvelopes(e) {
  const out = clipEnvelopesOf(e);
  return Object.keys(out).length ? { envelopes: out } : {};
}

export const midiClipsOf = (world, roomId) => (Array.isArray(roomOf(world, roomId)?.midi) ? roomOf(world, roomId).midi.filter((c) => c?.id).map(normMidi) : []);

function midiFind(world, id) {
  for (const room of world.rooms || []) {
    if (!Array.isArray(room.midi)) continue;
    const i = room.midi.findIndex((c) => c?.id === id);
    if (i >= 0) return { room, list: room.midi.map(normMidi), i };
  }
  return null;
}

export const isMidi = (world, id) => !!midiFind(world, id);

// A new MIDI clip (seconds for at and len). Returns it.
export function addMidiClip(world, roomId, { lane = 0, at = 0, len, name = 'MIDI', notes = [], offset = 0 }, now = Date.now()) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  lane = clipLane(tracksOf(world, roomId), lane);
  if (lane == null) return null;
  const clip = normMidi({ id: newId('x', now), lane, at, len: len ?? barLength(tempoMapOf(room), at), name, notes, offset });
  updateRoom(world, roomId, { midi: [...midiClipsOf(world, roomId), clip] });
  return clip;
}

// Changes a MIDI clip: any of lane, at, len, offset, name, notes, scale, cc, groove ('' none).
export function updateMidi(world, id, changes) {
  const m = midiFind(world, id);
  if (!m) return null;
  const c = m.list[m.i];
  if (changes.lane != null && isGroupLane(world, m.room.id, changes.lane)) changes = { ...changes, lane: null };
  const defined = Object.fromEntries(Object.entries(changes).filter(([, v]) => v != null));
  m.list[m.i] = normMidi({ ...c, ...defined });
  if (changes.groove === '') delete m.list[m.i].groove;
  updateRoom(world, m.room.id, { midi: m.list });
  return m.list[m.i];
}

// Takes a clip off the time scale: a recording goes to the bin, a MIDI clip is deleted.
export function removeClip(world, id) {
  const m = midiFind(world, id);
  if (!m) return updateItem(world, id, { at: null });
  m.list.splice(m.i, 1);
  updateRoom(world, m.room.id, { midi: m.list });
  return true;
}

// A MIDI clip as the timeline and the engine see it: notes in seconds from the clip's start,
// only those that start inside it, cut at its end.
// Notes are in beats, so under a tempo map they go through it.
export function midiView(c, tempo, pool = null) {
  const map = tempoMap(tempo);
  const notes = [];
  // A groove moves the notes (in beats) as the clip plays; the clip keeps them where they are.
  if (c.groove && pool) c = { ...c, notes: grooveNotes(c.notes, c.groove, pool, beatAt(map, c.at) - c.offset) };
  if (map.steady) {
    const beat = 60 / tempo.bpm;
    for (const n of c.notes) {
      const t = (n.t - c.offset) * beat;
      if (t < 0 || t >= c.len) continue;
      notes.push({ p: n.p, t, d: Math.min(n.d * beat, c.len - t), v: n.v });
    }
  } else {
    const b0 = beatAt(map, c.at) - c.offset;
    for (const n of c.notes) {
      const t = timeAt(map, b0 + n.t) - c.at;
      if (n.t < c.offset || t >= c.len) continue;
      const d = timeAt(map, b0 + n.t + n.d) - c.at - t;
      notes.push({ p: n.p, t: Math.max(0, t), d: Math.min(d, c.len - t), v: n.v });
    }
  }
  // Controller steps in beats from the clip's start, then into seconds through the map.
  let controls;
  if (map.steady) {
    const beat = 60 / tempo.bpm;
    controls = controlSteps(c.cc, c.offset, c.len / beat, beat);
  } else {
    const a0 = beatAt(map, c.at);
    controls = controlSteps(c.cc, c.offset, beatAt(map, c.at + c.len) - a0, 1)
      .map(([b, kind, number, value]) => [Math.max(0, timeAt(map, a0 + b) - c.at), kind, number, value]);
  }
  return { id: c.id, lane: c.lane, at: c.at, len: c.len, name: c.name, midi: true, notes, controls, offset: 0, fadeIn: 0, fadeOut: 0, beatOffset: c.offset, envelopes: c.envelopes || {} };
}

// ---- Controller lanes (pitch bend, CCs, pressure) in MIDI clips ----

// The lanes the piano roll offers first; any CC 0..127 can have one too.
export const CC_LANES = [
  { key: 'bend', name: 'Pitch Bend' },
  { key: 'cc1', name: 'Mod Wheel (CC 1)' },
  { key: 'cc7', name: 'Volume (CC 7)' },
  { key: 'cc11', name: 'Expression (CC 11)' },
  { key: 'cc64', name: 'Sustain (CC 64)' },
  { key: 'press', name: 'Channel Pressure' },
];
const CC_NAMES = { 0: 'Bank Select', 1: 'Mod Wheel', 2: 'Breath', 4: 'Foot', 5: 'Portamento Time', 7: 'Volume', 8: 'Balance', 10: 'Pan', 11: 'Expression', 64: 'Sustain', 65: 'Portamento', 66: 'Sostenuto', 67: 'Soft Pedal', 71: 'Resonance', 74: 'Cutoff' };
const LANE_KEY = /^(bend|press|cc(\d{1,3}))$/;
const LANE_POINTS = 4000; // per lane

// What a lane is: kind (the engine's: 0 a CC, 1 pitch bend, 2 pressure), number, its range and
// where it rests. null for a key that isn't a lane.
export function laneInfo(key) {
  const m = LANE_KEY.exec(String(key));
  if (!m) return null;
  if (key === 'bend') return { key, name: 'Pitch Bend', short: 'Bend', kind: 1, number: 0, min: -8192, max: 8191, rest: 0 };
  if (key === 'press') return { key, name: 'Channel Pressure', short: 'Pressure', kind: 2, number: 0, min: 0, max: 127, rest: 0 };
  const n = Number(m[2]);
  if (n > 127) return null;
  const known = CC_NAMES[n];
  return { key, name: known ? `${known} (CC ${n})` : `CC ${n}`, short: `CC ${n}`, kind: 0, number: n, min: 0, max: 127, rest: n === 7 ? 100 : n === 11 ? 127 : 0 };
}

// A lane's points as saved, made valid: [[t, v]] in time order, in range (a step keeps its two
// points in the order they were given).
export function lanePoints(list, key) {
  const a = laneInfo(key);
  if (!a || !Array.isArray(list)) return [];
  return list
    .filter((p) => Array.isArray(p) && Number.isFinite(Number(p[0])) && Number.isFinite(Number(p[1])))
    .map((p) => [Math.max(0, Math.round(Number(p[0]) * 10000) / 10000), clamp(Math.round(Number(p[1])), a.min, a.max)])
    .map((p, i) => [p, i])
    .sort((x, y) => x[0][0] - y[0][0] || x[1] - y[1])
    .map(([p]) => p)
    .slice(0, LANE_POINTS);
}

// A clip's lanes: { [key]: points }, only lanes that have points.
export function ccLanesOf(cc) {
  const out = {};
  if (!cc || typeof cc !== 'object') return out;
  for (const [k, list] of Object.entries(cc)) {
    const p = lanePoints(list, k);
    if (p.length) out[k] = p;
  }
  return out;
}
function withLanes(cc) {
  const lanes = ccLanesOf(cc);
  return Object.keys(lanes).length ? { cc: lanes } : {};
}

// A lane's value at beat t (lines between points, flat before the first and after the last;
// at a step's time, the later point's value). null without points.
export function laneValueAt(points, t) {
  if (!points?.length) return null;
  if (t < points[0][0]) return points[0][1];
  let i = 0;
  while (i + 1 < points.length && points[i + 1][0] <= t) i++;
  const [ta, va] = points[i];
  const next = points[i + 1];
  if (!next) return va;
  return va + ((next[1] - va) * (t - ta)) / (next[0] - ta);
}

// A value of a lane as the engine takes it: 0..1, a bend's -1..1.
export const laneNorm = (info, v) => (info.kind === 1 ? clamp(v / 8192, -1, 1) : clamp(v / 127, 0, 1));

// The steps a clip's lanes send, for the engine: [[seconds from the clip's start, kind, number,
// value 0..1 (a bend's -1..1)]] in time order, inside the clip (`offset` and `len` in beats,
// `beat` seconds a beat). A line is sent as steps about every 5 ms, never finer than the
// lane's own resolution; a lane that starts before the clip's offset sends its value at 0.
const STEP_S = 0.005;
export function controlSteps(cc, offset, len, beat) {
  const out = [];
  for (const [key, points] of Object.entries(ccLanesOf(cc))) {
    const a = laneInfo(key);
    const res = a.kind === 1 ? 32 : 1; // a bend moves in steps of 32 of its 16384
    const push = (t, v) => { if (t >= 0 && t < len) out.push([t * beat, a.kind, a.number, laneNorm(a, v)]); };
    // Flat before its first point: nothing is sent until then (the instrument keeps what it had).
    if (points[0][0] < offset) push(0, laneValueAt(points, offset));
    for (let i = 0; i < points.length; i++) {
      const [t, v] = points[i];
      if (t - offset >= len) break;
      push(t - offset, v);
      const next = points[i + 1];
      if (!next || next[1] === v || next[0] <= t) continue;
      const nt = next[0] - offset;
      if (nt <= 0) continue;
      const span = (next[0] - t) * beat;
      const n = Math.min(256, Math.max(1, Math.floor(Math.abs(next[1] - v) / res)), Math.max(1, Math.round(span / STEP_S)));
      for (let k = 1; k < n; k++) {
        const tt = t + ((next[0] - t) * k) / n;
        if (tt - offset < 0) continue;
        push(tt - offset, Math.round(v + ((next[1] - v) * k) / n));
      }
    }
  }
  return out.sort((x, y) => x[0] - y[0]);
}

// The lanes' points from beat `from` to `to` (a stretch of the clip copied with its notes):
// each lane's points inside it, moved by `by` beats, plus its value at the edges so the copy
// sounds the same. { [key]: points }.
export function lanesIn(cc, from, to, by = 0) {
  const out = {};
  for (const [key, points] of Object.entries(ccLanesOf(cc))) {
    const inside = points.filter(([t]) => t >= from && t < to);
    if (!inside.length && !(points[0][0] < from && points[points.length - 1][0] >= from)) continue;
    const list = [];
    if (!inside.length || inside[0][0] > from) list.push([from, laneValueAt(points, from)]);
    list.push(...inside);
    out[key] = list.map(([t, v]) => [t + by, v]);
  }
  return out;
}

// The lanes with `add` (from lanesIn) laid over them: each lane's points between its first and
// last added point give way to the added ones.
export function mergeLanes(cc, add) {
  const out = ccLanesOf(cc);
  for (const [key, list] of Object.entries(ccLanesOf(add))) {
    const lo = list[0][0], hi = list[list.length - 1][0];
    out[key] = lanePoints([...(out[key] || []).filter(([t]) => t < lo || t > hi), ...list], key);
  }
  return out;
}

// ---- MIDI mapping (Ableton's MIDI map mode) ----

const MAP_MAX = 512;
const TRANSPORT = { play: 'Play', stop: 'Stop', record: 'Record', loop: 'Loop', metronome: 'Metronome' };
const BUTTON_KEYS = new Set(['mute', 'solo', 'arm']);

export const TAKEOVERS = { none: 'None', pickup: 'Pick-up', scale: 'Value scaling' };
export const ENCODERS = { abs: 'Absolute', twos: "Relative (2's comp.)", sign: 'Relative (sign-mag.)', offset: 'Relative (offset)' };
const MAP_TYPES = new Set(['cc', 'note', 'bend']);

// One mapping as saved, made valid; null if it maps nothing.
export function mappingOf(m) {
  if (!m || !MAP_TYPES.has(m.type) || typeof m.target !== 'string' || !targetKind(m.target)) return null;
  const out = {
    type: m.type,
    channel: clamp(Math.round(num(m.channel, -1)), -1, 15),
    number: m.type === 'bend' ? 0 : clamp(Math.round(num(m.number, 0)), 0, 127),
    target: m.target,
    min: clamp(num(m.min, 0), 0, 1),
    max: clamp(num(m.max, 1), 0, 1),
  };
  if (typeof m.device === 'string' && m.device) out.device = m.device.slice(0, 120);
  if (TAKEOVERS[m.takeover] && m.takeover !== 'none') out.takeover = m.takeover;
  if (ENCODERS[m.encoder] && m.encoder !== 'abs' && m.type === 'cc') out.encoder = m.encoder;
  return out;
}

export function midiMapOf(room) {
  return (Array.isArray(room?.midiMap) ? room.midiMap : []).map(mappingOf).filter(Boolean).slice(0, MAP_MAX);
}

// What a target is: 'continuous' (a fader, knob or send: a CC moves it along min..max), 'button'
// (mute, solo, arm, transport, a slot or a scene: a key or a CC past half way presses it), or
// null when it names nothing.
export function targetKind(target) {
  const p = String(target).split(':');
  if (p[0] === 'master') return p[1] === 'gain' ? 'continuous' : null;
  if (p[0] === 'transport') return TRANSPORT[p[1]] ? 'button' : null;
  if (p[0] === 'scene') return p[1] ? 'button' : null;
  if (p[0] === 'slot') return Number.isInteger(Number(p[1])) && p[2] ? 'button' : null;
  if (p[0] === 'track') {
    const lane = Number(p[1]);
    if (!Number.isInteger(lane) || lane < 0 || (lane >= MAX_TRACKS && !isReturnLane(lane))) return null;
    const key = p.slice(2).join(':');
    if (BUTTON_KEYS.has(key)) return 'button';
    return autoInfo(key) ? 'continuous' : null;
  }
  return null;
}

// A target's parts: { kind, lane?, key?, scene?, action? }.
export function targetParts(target) {
  const p = String(target).split(':');
  const kind = targetKind(target);
  if (!kind) return null;
  if (p[0] === 'track') return { kind, lane: Number(p[1]), key: p.slice(2).join(':') };
  if (p[0] === 'slot') return { kind, lane: Number(p[1]), scene: p.slice(2).join(':') };
  if (p[0] === 'scene') return { kind, scene: p.slice(1).join(':') };
  if (p[0] === 'transport') return { kind, action: p[1] };
  return { kind, master: true };
}

// What a target is called: "2 Bass: Volume", "Master: Volume", "Transport: Play", "Scene 3".
export function targetName(target, room) {
  const t = targetParts(target);
  if (!t) return String(target);
  const tracks = room ? tracksOfRoom(room) : [];
  const trackName = (lane) => {
    if (isReturnLane(lane)) return `Return ${RETURN_KEYS[lane - RETURN_LANE]}`;
    return `${lane + 1} ${tracks[lane]?.name || ''}`.trim();
  };
  if (t.master) return 'Master: Volume';
  if (t.action) return `Transport: ${TRANSPORT[t.action]}`;
  const scenes = sessionOf(room).scenes;
  const sceneName = (id) => { const i = scenes.findIndex((s) => s.id === id); return i < 0 ? 'Scene' : scenes[i].name || `Scene ${i + 1}`; };
  if (t.scene != null && t.lane == null) return `Launch ${sceneName(t.scene)}`;
  if (t.scene != null) return `${trackName(t.lane)}: ${sceneName(t.scene)} slot`;
  const keyName = { mute: 'Mute', solo: 'Solo', arm: 'Arm' }[t.key];
  return `${trackName(t.lane)}: ${keyName || (tracks[t.lane] ? autoName(tracks[t.lane], t.key) : autoInfo(t.key)?.name || t.key)}`;
}
const tracksOfRoom = (room) => {
  try { return tracksOf({ rooms: [room], items: [] }, room.id); } catch { return []; }
};

// The message a mapping listens to, for people: "CC 7", "Note C3", "Pitch bend", with its
// channel.
export function messageName(m) {
  const names = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
  const what = m.type === 'cc' ? `CC ${m.number}` : m.type === 'bend' ? 'Pitch bend' : `Note ${names[m.number % 12]}${Math.floor(m.number / 12) - 1}`;
  return m.channel < 0 ? what : `${what} · Ch ${m.channel + 1}`;
}

// Whether a mapping hears a message (`channel` 0..15) from `device` (its name; a mapping
// without one hears every device, and so does a message whose device isn't known).
export const mapHears = (m, type, channel, number, device) => m.type === type && (type === 'bend' || m.number === number) && (m.channel < 0 || m.channel === channel) && (!m.device || device == null || m.device === device);

// A relative encoder's step from its raw value (0..127): +1 clockwise, -1 the other way, more
// when turned fast. 'twos': 1..63 up, 127..65 down (two's complement); 'sign': 1..63 up,
// 65..127 down (bit 6 the sign); 'offset': 65.. up, ..63 down (64 the centre).
export function encoderSteps(encoder, raw) {
  raw = clamp(Math.round(raw), 0, 127);
  if (encoder === 'twos') return raw < 64 ? raw : raw - 128;
  if (encoder === 'sign') return raw & 64 ? -(raw & 63) : raw & 63;
  if (encoder === 'offset') return raw - 64;
  return 0;
}
// How far one encoder step moves a control along its travel.
export const ENCODER_STEP = 1 / 128;

// Where a controller's move takes a continuous control, by the mapping's takeover mode, or null
// for not at all (Live's takeover). `v` and `prev` are the controller's new and last value
// (0..1; prev null before it was heard), `cur` the control's position now (0..1). None: to the
// controller's place, a jump if they differ. Pick-up: nothing until the controller reaches or
// passes the control's place, then with it. Value scaling: the control moves the same way as
// the controller, scaled so the two meet at the travel's ends.
export function takeoverPosition(m, v, prev, cur) {
  if (m.encoder) {
    const steps = encoderSteps(m.encoder, Math.round(v * 127));
    return clamp(cur + steps * ENCODER_STEP * Math.sign(m.max - m.min || 1), Math.min(m.min, m.max), Math.max(m.min, m.max));
  }
  const goal = mapPosition(m, v);
  const mode = m.takeover || 'none';
  if (mode === 'none' || cur == null) return goal;
  const near = Math.abs(goal - cur) <= 0.01;
  if (mode === 'pickup') {
    if (near) return goal;
    if (prev == null) return null;
    const was = mapPosition(m, prev);
    return Math.sign(was - cur) !== Math.sign(goal - cur) ? goal : null;
  }
  // Value scaling, in the mapping's own range (u: 0 at min, 1 at max).
  if (prev == null || near) return near ? goal : null;
  const span = m.max - m.min;
  if (Math.abs(span) < 1e-9) return goal;
  const u = clamp((cur - m.min) / span, 0, 1);
  let next;
  if (v > prev) next = prev >= 1 ? 1 : u + ((v - prev) * (1 - u)) / (1 - prev);
  else if (v < prev) next = prev <= 0 ? 0 : u - ((prev - v) * u) / prev;
  else return null;
  return m.min + span * clamp(next, 0, 1);
}

// Where a controller's value (0..1) puts a continuous target: along min..max (max below min
// turns it upside down).
export const mapPosition = (m, v) => m.min + (m.max - m.min) * clamp(v, 0, 1);

// Maps a message to a target (the mapping table's new row): a message moves one target, so
// any mapping of the same message goes; so does any other mapping of a continuous target
// (one controller each, as Ableton). Returns the mapping.
export function addMapping(world, roomId, m) {
  const room = roomOf(world, roomId);
  const made = mappingOf({ min: 0, max: 1, ...m });
  if (!room || !made) return null;
  const continuous = targetKind(made.target) === 'continuous';
  const sameDevice = (x) => !x.device || !made.device || x.device === made.device;
  const list = midiMapOf(room).filter((x) => !(x.type === made.type && x.number === made.number && sameDevice(x) && (x.channel === made.channel || x.channel < 0 || made.channel < 0)) && !(continuous && x.target === made.target));
  updateRoom(world, roomId, { midiMap: [...list, made].slice(-MAP_MAX) });
  return made;
}

// Changes mapping `i` (min, max, channel), or takes it away (`changes` null).
export function updateMapping(world, roomId, i, changes) {
  const room = roomOf(world, roomId);
  const list = midiMapOf(room);
  if (!room || !list[i]) return null;
  if (changes == null) list.splice(i, 1);
  else list[i] = mappingOf({ ...list[i], ...changes }) || list[i];
  updateRoom(world, roomId, { midiMap: list });
  return changes == null ? true : list[i];
}

// Takes away every mapping of a target.
export function unmapTarget(world, roomId, target) {
  const room = roomOf(world, roomId);
  const list = midiMapOf(room);
  const kept = list.filter((m) => m.target !== target);
  if (!room || kept.length === list.length) return false;
  updateRoom(world, roomId, { midiMap: kept });
  return true;
}

// A track's (or a return's) value of a continuous key as a position along its travel, 0..1,
// and the value at a position: what a mapped controller moves. The fader's travel is in dB.
export const targetY = (key, v) => autoY(key, v);
export const targetValue = (key, y) => autoValue(key, y);

// Sets a track's (or a return's) value of an automation key as the knob would: the fader, pan,
// a send or a device setting. Plug-ins' values live in the plug-in.
export function setStaticValue(world, roomId, lane, key, v) {
  const a = autoInfo(key);
  if (!a || a.plugin) return null;
  if (key === 'gain' || key === 'pan') return setTrack(world, roomId, lane, { [key]: clamp(v, a.min, a.max) });
  if (a.send != null) {
    const t = isReturnLane(lane) ? returnsOf(roomOf(world, roomId))[lane - RETURN_LANE] : tracksOf(world, roomId)[lane];
    if (!t) return null;
    const sends = [...t.sends];
    while (sends.length <= a.send) sends.push(0);
    sends[a.send] = clamp(v, 0, 1);
    return setTrack(world, roomId, lane, { sends });
  }
  return setTrack(world, roomId, lane, { [a.device]: { [a.field]: clamp(v, a.min, a.max) } });
}

// The song's end: the last clip's end, in seconds.
export const endOf = (clips) => clips.reduce((m, c) => Math.max(m, c.at + c.len), 0);

// Whether a track sounds, given every track's mute and solo.
export function audible(tracks, lane) {
  const anySolo = tracks.some((t) => t.solo);
  const t = tracks[lane];
  return !!t && !t.mute && (!anySolo || t.solo);
}

// ---- Session view (Ableton's clip-launch grid) ----

export const SCENES = 8; // a new song's scenes
const MAX_SCENES = 256;
const defaultScenes = () => Array.from({ length: SCENES }, (_, i) => ({ id: `scene-${i + 1}`, name: '' }));
const beats16 = (b) => Math.round(b * 16) / 16;
export const loopBeats = (b) => clamp(beats16(num(b, 4)), 1 / 4, 4096);

// Launch quantisation: none, bars (8 to 1), then note values (a beat is a quarter note;
// T: triplet). Ableton's list.
export const LAUNCH_QUANTS = ['none', '8', '4', '2', '1', '1/2', '1/2T', '1/4', '1/4T', '1/8', '1/8T', '1/16', '1/16T', '1/32'];
export const LAUNCH_MODES = ['trigger', 'gate', 'toggle', 'repeat'];
export const FOLLOW_ACTIONS = ['none', 'stop', 'again', 'previous', 'next', 'first', 'last', 'any', 'other', 'jump'];

// A quantisation's grid in beats, with `beats` to a bar; null for none ('global' must be
// resolved first).
export function quantBeats(q, beats = 4) {
  if (q === 'none' || !LAUNCH_QUANTS.includes(q)) return null;
  if (!q.includes('/')) return Number(q) * beats;
  const [, d] = q.match(/^1\/(\d+)/);
  return (4 / Number(d)) * (q.endsWith('T') ? 2 / 3 : 1);
}

export function launchOf(x) {
  return {
    mode: LAUNCH_MODES.includes(x?.mode) ? x.mode : 'trigger',
    quant: x?.quant === 'global' || LAUNCH_QUANTS.includes(x?.quant) ? x.quant : 'global',
    legato: !!x?.legato,
    velocity: clamp(num(x?.velocity, 0), 0, 1),
  };
}

export function followOf(x) {
  const act = (a) => (FOLLOW_ACTIONS.includes(a) ? a : 'none');
  const scene = (id) => (typeof id === 'string' && id ? id : null);
  return {
    on: !!x?.on,
    linked: x?.linked !== false,
    times: clamp(Math.round(num(x?.times, 1)), 1, 999),
    time: clamp(beats16(num(x?.time, 4)), 1 / 16, 4096),
    a: act(x?.a ?? 'next'),
    b: act(x?.b ?? 'none'),
    chanceA: clamp(Math.round(num(x?.chanceA, 100)), 0, 100),
    chanceB: clamp(Math.round(num(x?.chanceB, 0)), 0, 100),
    jumpA: scene(x?.jumpA),
    jumpB: scene(x?.jumpB),
  };
}

// A slot as saved, made valid; null if it holds nothing playable.
export function slotOf(x) {
  if (x?.kind === 'midi') {
    return {
      kind: 'midi',
      name: typeof x.name === 'string' ? x.name.slice(0, 60) : 'MIDI',
      notes: (Array.isArray(x.notes) ? x.notes : []).map(noteOf).sort((a, b) => a.t - b.t || a.p - b.p),
      loop: loopBeats(x.loop),
      ...withLanes(x.cc),
      launch: launchOf(x.launch),
      follow: followOf(x.follow),
    };
  }
  if (x?.kind === 'audio' && typeof x.media === 'string' && x.media) {
    const seconds = Math.max(0, num(x.seconds, num(x.offset, 0) + num(x.len, 0)));
    const offset = clamp(num(x.offset, 0), 0, seconds);
    const len = clamp(num(x.len, seconds - offset), 0, seconds - offset);
    return {
      kind: 'audio',
      media: x.media,
      name: typeof x.name === 'string' ? x.name.slice(0, 80) : 'Recording',
      offset: ms(offset),
      len: ms(len),
      seconds: ms(seconds),
      gain: clamp(num(x.gain, 1), 0, 4),
      fadeIn: ms(clamp(num(x.fadeIn, 0), 0, len)),
      fadeOut: ms(clamp(num(x.fadeOut, 0), 0, len)),
      warp: warpOf(x),
      loop: loopBeats(x.loop),
      launch: launchOf(x.launch),
      follow: followOf(x.follow),
    };
  }
  return null;
}

// The song's session: scenes in order, and the slots that hold a clip, by lane then scene.
export function sessionOf(room) {
  const saved = room?.session;
  const seen = new Set();
  const scenes = (Array.isArray(saved?.scenes) ? saved.scenes : defaultScenes())
    .filter((sc) => typeof sc?.id === 'string' && sc.id && !seen.has(sc.id) && seen.add(sc.id))
    .slice(0, MAX_SCENES)
    .map(sceneOf);
  if (!scenes.length) scenes.push(...defaultScenes().slice(0, 1));
  const ids = new Set(scenes.map((sc) => sc.id));
  const slots = {};
  for (const [lane, row] of Object.entries(saved?.slots && typeof saved.slots === 'object' ? saved.slots : {})) {
    const l = Number(lane);
    if (!Number.isInteger(l) || l < 0 || l >= MAX_TRACKS || !row || typeof row !== 'object') continue;
    for (const [id, x] of Object.entries(row)) {
      const slot = ids.has(id) ? slotOf(x) : null;
      if (slot) (slots[l] ||= {})[id] = slot;
    }
  }
  return { scenes, slots, quant: LAUNCH_QUANTS.includes(saved?.quant) ? saved.quant : '1' };
}

// A scene as saved: its id and name, and its tempo and meter if it sets them.
function sceneOf(sc) {
  const out = { id: sc.id, name: typeof sc.name === 'string' ? sc.name.slice(0, 60) : '' };
  if (sc.bpm != null && Number.isFinite(Number(sc.bpm))) out.bpm = clamp(Math.round(Number(sc.bpm) * 100) / 100, 20, 999);
  if (sc.beats != null && Number.isFinite(Number(sc.beats))) out.beats = clamp(Math.round(Number(sc.beats)), 1, 16);
  return out;
}

// The global launch quantisation (LAUNCH_QUANTS).
export function setSessionQuant(world, roomId, quant) {
  if (!LAUNCH_QUANTS.includes(quant)) return null;
  return writeSession(world, roomId, (ses) => { ses.quant = quant; return quant; });
}

// A scene's tempo and meter ({ bpm, beats }; null takes one off): launching it sets the song's.
export function setSceneTempo(world, roomId, id, { bpm, beats } = {}) {
  return writeSession(world, roomId, (ses) => {
    const i = ses.scenes.findIndex((x) => x.id === id);
    if (i < 0) return null;
    const next = { ...ses.scenes[i] };
    if (bpm !== undefined) { if (bpm == null) delete next.bpm; else next.bpm = bpm; }
    if (beats !== undefined) { if (beats == null) delete next.beats; else next.beats = beats; }
    ses.scenes[i] = sceneOf(next);
    return ses.scenes[i];
  });
}

// The slot of a lane in a scene, or null.
export const sessionSlot = (room, lane, sceneId) => sessionOf(room).slots[lane]?.[sceneId] || null;
// Lanes with a clip in a slot.
const sessionLanes = (room) => (room?.session ? Object.keys(sessionOf(room).slots).map(Number) : []);
// The recordings session slots play (kept with the song when saved).
export const sessionMedia = (room) => new Set(Object.values(sessionOf(room).slots).flatMap((row) => Object.values(row)).filter((x) => x.kind === 'audio').map((x) => x.media));

function writeSession(world, roomId, fn) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const ses = sessionOf(room);
  const out = fn(ses);
  if (out === null) return null;
  updateRoom(world, roomId, { session: ses });
  return out;
}

// A new scene at `index` (the end if not given). Returns it.
export function addScene(world, roomId, { index, name = '' } = {}, now = Date.now()) {
  return writeSession(world, roomId, (ses) => {
    if (ses.scenes.length >= MAX_SCENES) return null;
    const scene = { id: newId('sc', now), name: String(name).slice(0, 60) };
    const at = clamp(Math.round(num(index, ses.scenes.length)), 0, ses.scenes.length);
    ses.scenes.splice(at, 0, scene);
    return scene;
  });
}

export function renameScene(world, roomId, id, name) {
  return writeSession(world, roomId, (ses) => {
    const sc = ses.scenes.find((x) => x.id === id);
    if (!sc) return null;
    sc.name = String(name ?? '').trim().slice(0, 60);
    return sc;
  });
}

// Removes a scene and its slots (the last scene stays).
export function deleteScene(world, roomId, id) {
  return writeSession(world, roomId, (ses) => {
    const i = ses.scenes.findIndex((x) => x.id === id);
    if (i < 0 || ses.scenes.length <= 1) return null;
    ses.scenes.splice(i, 1);
    for (const row of Object.values(ses.slots)) delete row[id];
    return true;
  });
}

// A copy of a scene and its slots, just below it (Ctrl+D). Returns the new scene.
export function duplicateScene(world, roomId, id, now = Date.now()) {
  return writeSession(world, roomId, (ses) => {
    const i = ses.scenes.findIndex((x) => x.id === id);
    if (i < 0 || ses.scenes.length >= MAX_SCENES) return null;
    const scene = { ...ses.scenes[i], id: newId('sc', now) };
    ses.scenes.splice(i + 1, 0, scene);
    for (const row of Object.values(ses.slots)) if (row[id]) row[scene.id] = JSON.parse(JSON.stringify(row[id]));
    return scene;
  });
}

// Puts a clip in a slot (replacing what was there). Returns it as stored.
export function setSlot(world, roomId, lane, sceneId, slot) {
  const x = slotOf(slot);
  if (!x || !Number.isInteger(lane) || lane < 0 || lane >= MAX_TRACKS) return null;
  return writeSession(world, roomId, (ses) => {
    if (!ses.scenes.some((sc) => sc.id === sceneId)) return null;
    (ses.slots[lane] ||= {})[sceneId] = x;
    return x;
  });
}

export function clearSlot(world, roomId, lane, sceneId) {
  return writeSession(world, roomId, (ses) => {
    if (!ses.slots[lane]?.[sceneId]) return null;
    delete ses.slots[lane][sceneId];
    if (!Object.keys(ses.slots[lane]).length) delete ses.slots[lane];
    return true;
  });
}

// Copies the clip in slot `from` ({ lane, scene }) to slot `to`; with `move`, `from` is emptied.
export function copySlot(world, roomId, from, to, move = false) {
  const room = roomOf(world, roomId);
  const x = room && sessionSlot(room, from.lane, from.scene);
  if (!x || (from.lane === to.lane && from.scene === to.scene)) return null;
  if (!fitsTrack(tracksOf(world, roomId)[to.lane], x)) return null;
  const made = setSlot(world, roomId, to.lane, to.scene, x);
  if (made && move) clearSlot(world, roomId, from.lane, from.scene);
  return made;
}
export const moveSlot = (world, roomId, from, to) => copySlot(world, roomId, from, to, true);

// Whether a track can hold the clip: notes on an instrument track, audio on any other (and
// nothing on a group track).
export const fitsTrack = (track, slot) => !!track && !track.group && (slot.kind === 'midi') === !!track.instrument;

// An arrangement clip (a recording or a MIDI clip on the time scale) as a slot, looping its
// length; null if there is no such clip.
export function slotFromClip(world, clipId) {
  const m = midiFind(world, clipId);
  if (m) {
    const c = m.list[m.i];
    const tm = tempoMapOf(m.room);
    const len = beatAt(tm, c.at + c.len) - beatAt(tm, c.at);
    const notes = c.notes
      .map((n) => ({ ...n, t: n.t - c.offset }))
      .filter((n) => n.t >= -1e-9 && n.t < len)
      .map((n) => ({ ...n, t: Math.max(0, n.t), d: Math.min(n.d, len - Math.max(0, n.t)) }));
    return slotOf({ kind: 'midi', name: c.name, notes, loop: len, cc: lanesIn(c.cc, c.offset, c.offset + len, -c.offset) });
  }
  const item = itemOf(world, clipId);
  const room = item ? roomOf(world, item.room) : null;
  const c = clipOf(item, room);
  if (!c) return null;
  const f = c.stretch;
  const tm = tempoMapOf(room);
  const start = clipSource(c, c.offset), end = clipSource(c, c.offset + c.len);
  return slotOf({
    kind: 'audio', media: c.media, name: c.name, offset: start, len: end - start, seconds: c.raw,
    gain: c.gain, fadeIn: c.fadeIn / f, fadeOut: c.fadeOut / f, warp: c.warp, loop: beatAt(tm, c.at + c.len) - beatAt(tm, c.at),
  });
}

// Copies an arrangement clip into a slot. Returns the slot, or null (no such clip, or it
// doesn't fit the track: notes need an instrument track).
export function clipToSlot(world, roomId, clipId, lane, sceneId) {
  const x = slotFromClip(world, clipId);
  if (!x || !fitsTrack(tracksOf(world, roomId)[lane], x)) return null;
  return setSlot(world, roomId, lane, sceneId, x);
}

// An empty MIDI clip of one bar, for a slot on an instrument track.
export function emptyMidiSlot(room, name = 'MIDI') {
  return slotOf({ kind: 'midi', name, notes: [], loop: tempoOf(room).beats });
}

// A slot's notes, its name, its loop, its gain, or some of its launch or follow settings:
// { notes?, name?, loop?, gain?, launch?, follow? }.
export function updateSlot(world, roomId, lane, sceneId, changes) {
  const room = roomOf(world, roomId);
  const x = room && sessionSlot(room, lane, sceneId);
  if (!x) return null;
  const defined = Object.fromEntries(Object.entries(changes).filter(([k, v]) => v != null && ['notes', 'name', 'loop', 'gain', 'cc'].includes(k)));
  // Launch and follow settings change a field or more at a time.
  if (changes.launch) defined.launch = { ...x.launch, ...changes.launch };
  if (changes.follow) defined.follow = { ...x.follow, ...changes.follow };
  return setSlot(world, roomId, lane, sceneId, { ...x, ...defined });
}

// A slot's loop length in seconds, and an audio slot's place in its recording as the engine
// plays it (seconds on the time scale: stretched when warped), at the song's tempo.
export function slotTiming(slot, tempo) {
  const beat = 60 / tempo.bpm;
  const out = { loop: slot.loop * beat };
  if (slot.kind === 'audio') {
    const f = slot.warp.on ? slot.warp.bpm / tempo.bpm : 1;
    Object.assign(out, { stretch: f, offset: slot.offset * f, len: slot.len * f, fadeIn: slot.fadeIn * f, fadeOut: slot.fadeOut * f });
  } else {
    out.notes = slot.notes.filter((n) => n.t < slot.loop).map((n) => ({ p: n.p, t: n.t * beat, d: Math.min(n.d, slot.loop - n.t) * beat, v: n.v }));
    out.controls = controlSteps(slot.cc, 0, slot.loop, beat);
  }
  return out;
}

// Writes what a slot played into the arrangement (Ableton's session recorded into the
// arrangement): on `lane`, from `at` to `end` (seconds), its loop counted from `base` (at most
// `at`). An audio slot becomes a clip per time round its loop (each trimmed to what played,
// warped as the slot is); a MIDI slot one clip holding its notes as they came round. Returns
// the clips made.
export function slotToArrangement(world, roomId, slot, { lane, at, base = at, end, mime = 'audio/wav' }) {
  const room = roomOf(world, roomId);
  const x = slotOf(slot);
  if (!room || !x || !(end > at)) return [];
  const tempo = tempoOf(room);
  const t = slotTiming(x, tempo);
  const loop = t.loop;
  if (!(loop > 0)) return [];
  const first = Math.max(0, Math.floor((at - base) / loop - 1e-9));
  const made = [];
  if (x.kind === 'midi') {
    const beat = 60 / tempo.bpm;
    const notes = [];
    for (let k = first; base + k * loop < end; k++) {
      const s = base + k * loop;
      for (const n of t.notes) {
        const on = s + n.t;
        if (on < at - 1e-9 || on >= end) continue;
        notes.push({ p: n.p, t: (on - at) / beat, d: Math.min(n.d, end - on) / beat, v: n.v });
      }
    }
    const c = addMidiClip(world, roomId, { lane, at: ms(at), len: end - at, name: x.name, notes });
    return c ? [c] : [];
  }
  const f = t.stretch;
  for (let k = first; base + k * loop < end; k++) {
    const s = base + k * loop;
    const from = Math.max(s, at);
    const to = Math.min(s + Math.min(loop, t.len), end);
    if (to - from < 1e-3) continue;
    const item = makeItem(world, roomId, { kind: 'memo', media: x.media, mime, seconds: x.seconds, takeName: 'Take 1', text: x.name, at: ms(from), lane });
    setWarp(world, item.id, x.warp);
    trimClip(world, item.id, { start: x.offset + (from - s) / f, end: x.offset + (to - s) / f });
    updateItem(world, item.id, { gain: x.gain, fade: { in: from === s ? x.fadeIn : 0, out: to === s + t.len ? x.fadeOut : 0 } });
    made.push(itemOf(world, item.id));
  }
  return made;
}

// ---- Take lanes and comping ----

export const COMP_FADE = 0.01; // seconds: the crossfade where two comp segments meet
const EDGE_FADE = 0.003; // seconds: a comp's own ends, where it cuts into a take
const EPS = 1e-6;

// A loop recording: its passes as one recording with a take each (the last one chosen, as
// Ableton puts the last pass in the main lane), on `lane` from `at` (the loop's start).
// takes: [{ media, mime, seconds, name? }]. `bpm`: warped at that tempo (it was played to it).
export function addTakeGroup(world, roomId, { lane, at, takes, text = 'Recording', bpm = null }, now = Date.now()) {
  if (!takes?.length) return null;
  const [first, ...rest] = takes;
  const item = makeItem(world, roomId, {
    kind: 'memo', media: first.media, mime: first.mime, seconds: first.seconds, takeName: first.name || 'Take 1', text, at, lane,
  }, now);
  rest.forEach((t, i) => addTake(world, item, { media: t.media, mime: t.mime, seconds: t.seconds, name: t.name || `Take ${i + 2}` }, now));
  item.takeGroup = item.id;
  if (bpm) setWarp(world, item.id, { on: true, bpm });
  return item;
}

// Where a segment's comp range begins and ends: its own edges, or the middle of the crossfade
// where it overlaps its neighbour.
function rangesOf(segs) {
  return segs.map((s, i) => {
    const prev = segs[i - 1], next = segs[i + 1];
    const end = s.at + s.len;
    const from = prev && prev.at + prev.len > s.at + EPS ? (s.at + prev.at + prev.len) / 2 : s.at;
    const to = next && next.at < end - EPS ? (next.at + end) / 2 : end;
    return { from, to, take: s.take, src: s.id };
  });
}

// The take groups on the time scale (on `lane` only, when given): [{ id, lane, origin (where
// the takes start, s), length (s), stretch, takes: [{ id, name, media, seconds }], segments
// (clips in place, by time), ranges: [{ from, to, take, src }] (the comp, by time) }].
// A segment moved off its place on the takes stays a clip but is no longer part of the comp.
export function takeGroupsOf(world, roomId, lane = null) {
  const room = roomOf(world, roomId);
  if (!room) return [];
  const byGroup = new Map();
  for (const i of itemsIn(world, roomId)) {
    if (!i.takeGroup || i.kind !== 'memo' || i.at == null || i.binned) continue;
    if (!byGroup.has(i.takeGroup)) byGroup.set(i.takeGroup, []);
    byGroup.get(i.takeGroup).push(i);
  }
  const out = [];
  for (const [id, items] of byGroup) {
    const ref = items.find((i) => i.id === id) || items[0];
    const rc = clipOf(ref, room);
    if (!rc || (lane != null && rc.lane !== lane)) continue;
    const origin = rc.at - rc.offset;
    const segments = items.map((i) => clipOf(i, room))
      .filter((c) => c && c.lane === rc.lane && Math.abs(c.at - c.offset - origin) < 1e-4)
      .sort((a, b) => a.at - b.at || a.len - b.len);
    out.push({
      id, ref: ref.id, lane: rc.lane, origin, length: rc.length, stretch: rc.stretch,
      takes: (ref.takes || []).map((t) => ({ id: t.id, name: t.name, media: t.media, seconds: t.seconds })),
      segments, ranges: rangesOf(segments),
    });
  }
  return out.sort((a, b) => a.lane - b.lane || a.origin - b.origin);
}

export const takeGroupOf = (world, roomId, id) => takeGroupsOf(world, roomId).find((g) => g.id === id) || null;

// Comp: the range from `from` to `to` (seconds on the time scale) of take group `groupId`
// plays take `takeId` in the main lane. The ranges around it keep their takes; ranges that
// meet crossfade over COMP_FADE; neighbours on the same take join up. Returns the segment
// that now plays the range, or null when nothing changed.
export function compRange(world, roomId, groupId, takeId, from, to, now = Date.now()) {
  const g = takeGroupOf(world, roomId, groupId);
  if (!g || !g.takes.some((t) => t.id === takeId)) return null;
  const a = Math.max(from, g.origin), b = Math.min(to, g.origin + g.length);
  if (b - a < 0.005) return null;
  const under = g.ranges.find((r) => r.from <= a + EPS && r.to > a) || g.ranges[0];
  const next = [];
  for (const r of g.ranges) {
    if (r.to <= a + EPS || r.from >= b - EPS) { next.push(r); continue; }
    if (r.from < a - EPS) next.push({ ...r, to: a });
    if (r.to > b + EPS) next.push({ ...r, from: b });
  }
  next.push({ from: a, to: b, take: takeId, src: under?.src ?? g.segments[0]?.id ?? g.ref, made: true });
  next.sort((x, y) => x.from - y.from);
  // Neighbours on the same take that meet become one.
  const joined = [];
  for (const r of next) {
    const last = joined[joined.length - 1];
    if (last && last.take === r.take && Math.abs(last.to - r.from) < EPS) {
      last.to = r.to;
      last.made ||= r.made;
    } else joined.push({ ...r });
  }
  const segs = writeComp(world, roomId, g, joined, now);
  return segs[joined.findIndex((r) => r.made)] || null;
}

// Writes ranges as the group's segments: each reuses the item it came from when it can
// (keeping its id, gain and comments), else is a copy of it.
function writeComp(world, roomId, g, ranges, now) {
  const end = g.origin + g.length, h = COMP_FADE / 2;
  const old = new Map(g.segments.map((s) => [s.id, s]));
  const used = new Set();
  const out = ranges.map((r, i) => {
    const left = i > 0 && Math.abs(ranges[i - 1].to - r.from) < EPS;
    const right = i + 1 < ranges.length && Math.abs(ranges[i + 1].from - r.to) < EPS;
    const at = left ? Math.max(g.origin, r.from - h) : r.from;
    const stop = right ? Math.min(end, r.to + h) : r.to;
    const src = old.get(r.src) || g.segments[0];
    // A comp's own ends keep the fade they had where they are the segment's own ends.
    const fadeIn = left ? r.from + h - at : src && Math.abs(src.at - r.from) < EPS ? src.fadeIn : r.from > g.origin + EPS ? EDGE_FADE : 0;
    const fadeOut = right ? stop - (r.to - h) : src && Math.abs(src.at + src.len - r.to) < EPS ? src.fadeOut : r.to < end - EPS ? EDGE_FADE : 0;
    let item = src && !used.has(src.id) ? itemOf(world, src.id) : null;
    if (item) used.add(item.id);
    else {
      item = JSON.parse(JSON.stringify(itemOf(world, src?.id ?? g.ref)));
      item.id = newId('i', now);
      item.created = now;
      world.items.push(item);
    }
    chooseTake(item, r.take);
    const f = g.stretch || 1;
    updateItem(world, item.id, {
      at: Math.max(0, at), lane: g.lane, takeGroup: g.id,
      trim: { start: (at - g.origin) / f, end: (stop - g.origin) / f },
      fade: { in: Math.min(fadeIn, stop - at), out: Math.min(fadeOut, stop - at) },
    }, now);
    return item;
  });
  for (const s of g.segments) if (!used.has(s.id)) removeItem(world, s.id, {}, now);
  return out;
}

// The take a time on a group's main lane plays, or null where the comp has a gap.
export function compTakeAt(group, t) {
  return group?.ranges.find((r) => t >= r.from - EPS && t < r.to)?.take ?? null;
}

// ---- MIDI effects (engine midifx.rs): before a track's instrument ----

export const MIDI_FX = [
  { key: 'midiArp', name: 'Arpeggiator' },
  { key: 'midiChord', name: 'Chord' },
  { key: 'midiScale', name: 'Scale' },
  { key: 'midiLength', name: 'Note Length' },
  { key: 'midiRandom', name: 'Random' },
  { key: 'midiVelocity', name: 'Velocity' },
];
export const ARP_STYLES = ['up', 'down', 'updown', 'random', 'played'];
// The arpeggiator's rates and Note Length's lengths, in beats, as note values.
export const ARP_RATES = [[1 / 32, '1/128'], [1 / 16, '1/64'], [0.125, '1/32'], [1 / 6, '1/16T'], [0.25, '1/16'], [1 / 3, '1/8T'], [0.5, '1/8'], [2 / 3, '1/4T'], [1, '1/4'], [2, '1/2'], [4, '1 bar']];
const MIDI_FX_KEYS = MIDI_FX.map((d) => d.key);
const SHIFTS = 6;
export const MIDI_FX_SETTINGS = {
  midiArp: (x) => ({
    on: x?.on !== false && !!x, style: pick(ARP_STYLES, x?.style, 'up'), rate: clamp(num(x?.rate, 0.25), 1 / 32, 4),
    gate: clamp(num(x?.gate, 0.5), 0.05, 1), octaves: clamp(Math.round(num(x?.octaves, 1)), 1, 4), hold: !!x?.hold,
  }),
  midiChord: (x) => ({
    on: x?.on !== false && !!x,
    shifts: Array.from({ length: SHIFTS }, (_, i) => clamp(Math.round(num(Array.isArray(x?.shifts) ? x.shifts[i] : [4, 7][i] ?? 0, 0)), -36, 36)),
  }),
  midiScale: (x) => ({ on: x?.on !== false && !!x, follow: x?.follow !== false, root: clamp(Math.round(num(x?.root, 0)), 0, 11), mode: Object.hasOwn(SCALES, x?.mode) ? x.mode : 'major' }),
  midiLength: (x) => ({ on: x?.on !== false && !!x, beats: clamp(num(x?.beats, 0.25), 1 / 64, 16) }),
  midiRandom: (x) => ({
    on: x?.on !== false && !!x, chance: clamp(num(x?.chance, 0.5), 0, 1), choices: clamp(Math.round(num(x?.choices, 1)), 1, 24),
    interval: clamp(Math.round(num(x?.interval, 12)), 1, 24), direction: clamp(Math.round(num(x?.direction, 0)), 0, 2),
  }),
  midiVelocity: (x) => ({
    on: x?.on !== false && !!x, drive: clamp(num(x?.drive, 0), -1, 1), low: clamp(num(x?.low, 0), 0, 1),
    high: clamp(num(x?.high, 1), 0, 1), random: clamp(num(x?.random, 0), 0, 1),
  }),
};
export function midiChainOf(c) {
  const out = [];
  for (const k of Array.isArray(c) ? c : []) if (MIDI_FX_KEYS.includes(k) && !out.includes(k)) out.push(k);
  return out;
}
export const isMidiFx = (key) => MIDI_FX_KEYS.includes(key);

// Adds a MIDI effect to a track's chain at `index` (the end if left out), switched on; one
// already there just moves. Only instrument tracks take them.
export function addMidiFx(world, roomId, lane, key, index) {
  const t = tracksOf(world, roomId)[lane];
  if (!t || !t.instrument || !MIDI_FX_KEYS.includes(key)) return null;
  const chain = t.midiChain.filter((k) => k !== key);
  chain.splice(index == null ? chain.length : clamp(index, 0, chain.length), 0, key);
  const changes = { midiChain: chain };
  if (!t.midiChain.includes(key)) changes[key] = { ...MIDI_FX_SETTINGS[key]({}), on: true };
  return setTrack(world, roomId, lane, changes);
}
export function removeMidiFx(world, roomId, lane, key) {
  const t = tracksOf(world, roomId)[lane];
  if (!t) return null;
  return setTrack(world, roomId, lane, { midiChain: t.midiChain.filter((k) => k !== key) });
}
export const moveMidiFx = (world, roomId, lane, key, index) => addMidiFx(world, roomId, lane, key, index);

// The scale a Scale device that follows uses: the first of the track's clips that has one on.
export function clipScaleOf(world, roomId, lane) {
  const c = midiClipsOf(world, roomId).find((m) => m.lane === lane && m.scale?.on);
  return c ? c.scale : null;
}

// A scale's notes as a 12-bit mask (bit 0 the root).
export const scaleMask = (mode) => (SCALES[mode] || SCALES.major).steps.reduce((m, s) => m | (1 << s), 0);

// A track's MIDI effects as the numbers the engine reads (midifx.rs MidiFxSettings::from_floats);
// clipScale: the scale a following Scale device takes (clipScaleOf).
export function midiFxFloats(t, clipScale = null) {
  const v = new Array(48).fill(0);
  const chain = midiChainOf(t?.midiChain);
  v[0] = chain.length;
  chain.forEach((k, i) => { v[1 + i] = MIDI_FX_KEYS.indexOf(k); });
  const S = (k) => MIDI_FX_SETTINGS[k](t?.[k] ?? {});
  const a = S('midiArp'), c = S('midiChord'), sc = S('midiScale'), l = S('midiLength'), r = S('midiRandom'), ve = S('midiVelocity');
  const on = (k, x) => (chain.includes(k) && x.on ? 1 : 0);
  v.splice(8, 6, on('midiArp', a), ARP_STYLES.indexOf(a.style), a.rate, a.gate, a.octaves, a.hold ? 1 : 0);
  v.splice(16, 7, on('midiChord', c), ...c.shifts);
  const key = sc.follow && clipScale ? clipScale : sc;
  v.splice(24, 3, on('midiScale', sc), key.root, scaleMask(key.mode));
  v.splice(28, 2, on('midiLength', l), l.beats);
  v.splice(32, 5, on('midiRandom', r), r.chance, r.choices, r.interval, r.direction);
  v.splice(40, 5, on('midiVelocity', ve), ve.drive, ve.low, ve.high, ve.random);
  return v;
}

// ---- Grooves: swing applied to MIDI clips as they play (Live's groove pool) ----

// Generated swing grooves: `base` beats a step (8ths or 16ths), and where the second step of
// each pair lands, as a share of the pair (0.5 straight).
export const GROOVES = [8, 16].flatMap((div) => [54, 58, 62, 66, 71].map((pc) => ({
  id: `swing${div}-${pc}`, name: `Swing ${div}ths ${pc}%`, base: div === 8 ? 0.5 : 0.25, swing: pc / 100,
})));
const grooveAmounts = (x) => ({ timing: clamp(num(x?.timing, 1), 0, 1), random: clamp(num(x?.random, 0), 0, 1), velocity: clamp(num(x?.velocity, 0), 0, 1) });
export function groovePoolOf(room) {
  const g = room?.groove;
  return {
    amount: clamp(num(g?.amount, 1), 0, 1.3),
    grooves: Object.fromEntries(GROOVES.map((x) => [x.id, grooveAmounts(g?.grooves?.[x.id])])),
  };
}
export function setGroovePool(world, roomId, { amount, groove, changes } = {}) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const now = groovePoolOf(room);
  const saved = { amount: amount != null ? clamp(num(amount, 1), 0, 1.3) : now.amount, grooves: { ...(room.groove?.grooves || {}) } };
  if (groove && GROOVES.some((g) => g.id === groove)) saved.grooves[groove] = grooveAmounts({ ...now.grooves[groove], ...changes });
  updateRoom(world, roomId, { groove: saved });
  return groovePoolOf(roomOf(world, roomId));
}

// Where a note at beat `b` (of the song) goes under a swing of `base` and `swing`: the second
// step of each pair moves to `swing` of the pair, and everything between follows in straight
// lines, so a note on the beat stays put.
export function swingBeat(b, base, swing) {
  const pair = 2 * base, k = Math.floor(b / pair + 1e-9), pos = b - k * pair;
  const mid = pair * swing;
  const to = pos < base ? pos * (mid / base) : mid + (pos - base) * ((pair - mid) / base);
  return k * pair + to;
}
// How close `b` is to an off-step of the groove: 1 on it, 0 a half step or more away.
const offness = (b, base) => {
  const pos = ((b / base) % 2 + 2) % 2; // 0 on a pair's first step, 1 on its second
  return clamp(1 - Math.abs(pos - 1) * 2, 0, 1);
};
// A note's own repeatable "random" -1..1 (the same each time it plays).
const noteRandom = (n, i) => {
  let h = (Math.round(n.t * 960) * 73856093) ^ (n.p * 19349663) ^ (i * 83492791);
  h = Math.imul(h ^ (h >>> 13), 0x5bd1e995);
  return ((h ^ (h >>> 15)) >>> 0) / 2147483648 - 1;
};
// A clip's notes with a groove from the pool applied (`b0`: the song beat its beat 0 is on).
export function grooveNotes(notes, id, pool, b0 = 0) {
  const g = GROOVES.find((x) => x.id === id);
  if (!g) return notes;
  const p = pool?.grooves?.[id] || grooveAmounts(null), amount = pool?.amount ?? 1;
  return notes.map((n, i) => {
    const b = b0 + n.t;
    let t = n.t + (swingBeat(b, g.base, g.swing) - b) * p.timing * amount;
    if (p.random > 0) t += noteRandom(n, i) * p.random * amount * g.base * 0.2;
    const v = p.velocity > 0 ? clamp(Math.round(n.v * (1 - 0.4 * p.velocity * amount * offness(b, g.base) * (g.swing - 0.5) * 4)), 1, 127) : n.v;
    return { ...n, t: Math.max(0, t), v };
  });
}
// Writes a clip's groove into its notes and takes the groove off (Live's Commit).
export function commitGroove(world, id) {
  const m = midiFind(world, id);
  if (!m) return null;
  const c = m.list[m.i];
  if (!c.groove) return c;
  const b0 = beatAt(tempoMapOf(m.room), c.at) - c.offset;
  const notes = grooveNotes(c.notes, c.groove, groovePoolOf(m.room), b0);
  return updateMidi(world, id, { notes, groove: '' });
}

// ---- Recording into MIDI clips: overdub, record quantisation ----

// Record quantisation (Live's): none, or a grid in beats.
export const REC_QUANTS = [['none', 0], ['1/4', 1], ['1/8', 0.5], ['1/8T', 1 / 3], ['1/16', 0.25], ['1/16T', 1 / 6], ['1/32', 0.125]];
// Notes' starts on a grid of `grid` beats (0: as played), each keeping its length.
export function quantizeStarts(notes, grid) {
  if (!(grid > 0)) return notes;
  return notes.map((n) => ({ ...n, t: Math.max(0, Math.round(n.t / grid) * grid) }));
}
// Notes played over a clip merged into it (MIDI arrangement overdub): `notes` in beats of the
// clip; a new note on the same key and beat as an old one takes its place.
export function mergeNotes(old, notes) {
  const out = old.filter((o) => !notes.some((n) => n.p === o.p && Math.abs(n.t - o.t) < 1 / 64));
  return [...out, ...notes].map(noteOf).sort((a, b) => a.t - b.t || a.p - b.p);
}
