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
//   room.tempo   { bpm, beats, unit?, startOffset }                    seconds stay the stored unit
//                The time signature is beats/unit (7/8: beats 7, unit 8; unit is 1, 2, 4, 8 or
//                16 and absent for 4, so every song saved before denominators keeps its meter,
//                its beats being quarter notes). bpm counts quarter notes whatever the unit.
//                The tempo map, when the song has one (Ableton's tempo automation): ramp? (the
//                first tempo glides to the first change), points? [{ b, bpm, ramp? }] tempo
//                changes at beat b (quarter notes from bar one, > 0), each gliding to the next
//                when ramp; sigs? [{ bar, beats, unit? }] time signatures from bar `bar` (counted from
//                1, >= 2) on. Things on the time scale stay in seconds and are moved to keep
//                their bars when the map changes.
//   room.loop    { start, end, on }                                    seconds; the loop brace
//   room.renderMatrix { on, ranges, sources, pattern }   the Export dialog's render matrix
//                (renderMatrixOf: ranges × tracks exported in one go)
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
//                automation key or mute, solo, arm; 'master:gain' | 'master:crossfader';
//                'transport:<play | stop | record | loop | metronome | punchin | punchout | boxup |
//                boxdown | boxleft | boxright>'; 'scene:<id>'; 'slot:<lane>:<scene id>'); min and
//                max are where 0 and 127 put it, as positions 0..1 of its travel; device: the
//                controller's name (null or missing: any); takeover: 'none' | 'pickup' | 'scale'
//                (Live's takeover modes: a knob that doesn't match the control jumps it, waits
//                to pick it up, or closes in on it); encoder: 'abs' (or missing) | 'twos' |
//                'sign' | 'offset' (relative encoders: two's complement, sign-magnitude,
//                binary offset)
//   track        instrument?: the built-in synth's settings (an instrument track)
//   track        instrumentKind?: 'sampler' | 'drums' | 'wavetable' | 'drift' | 'fm' (absent: the synth) plays an instrument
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
//   track        drumSynth?: the Drum Synth (instrumentKind 'drumSynth'), mallet?: the Mallet
//                (instrumentKind 'mallet'): core/drumsynth.js drumSynthOf, malletOf
//   track        drift?: the Drift synth (instrumentKind 'drift'), driftOf; fm?: the FM synth
//                (instrumentKind 'fm'), fmOf: { algorithm, ops: [4 × { ratio, fine, fixed, freq,
//                level, amp, velocity }], feedback, filter, cutoff, resonance, filterEnv,
//                filterAmp, lfoRate, vibrato, glide, gain }
//   track        tension?: Tension, a physical-model string (instrumentKind 'tension'), tensionOf
//                (core/tension.js)
//   track        plugins?: [{ slot, path, cid, name, instrument, state }] VST3 plug-ins (desktop
//                app): slot -1 plays the notes in place of the synth, 0..3 are effects in order;
//                state is the plug-in's own settings, base64
//   memo item    warp: { on, bpm, mode?, envelope?, transpose?, formants?, markers? } follows
//                the song's tempo, recorded at `bpm`; mode 'beats' | 'tones' | 'complex' |
//                'repitch' | 'complexpro' (absent: tones, as songs from before had it);
//                envelope 0..100 (Beats); transpose semitones (Beats, Complex, Complex Pro);
//                formants 0..100 (Complex Pro, absent 100); markers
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
//   track        active?: false the track is deactivated: it makes no sound and costs nothing (the
//                engine skips it whole, its voices let go, and a group's tracks with it); its
//                clips, devices and settings are kept for when it is switched on again
//   track        frozen?: { media?, at, len, warp?, hits?, slots? } Freeze (Live's Freeze Track): the
//                track's own sound (its clips, instrument and devices, before its fader)
//                rendered to a recording of the song (`media`, 48 kHz 32-bit float WAV) that
//                plays from `at` for `len` seconds in place of them, warped by beats through
//                warp { bpm, markers? } (the tempo it was rendered at, as a recording's warp)
//                so it follows the tempo, in Complex, starting afresh on its hits (hits: seconds
//                of the recording where its notes and clips start, so attacks land exactly);
//                a group freezes its bus (its tracks' sound through its devices) and its tracks
//                rest while it is frozen (frozenAway), except those that send to returns: each
//                of those is frozen with it (sends: true), its own recording playing into its
//                sends only (the group's holds what it gave the bus), so the returns hear what
//                they did live (M21 referee bug 1);
//                slots { [sceneId]: { media, len, bpm, key } }: each
//                Session slot's loop rendered, played in its place while the slot is as it
//                was (key: frozenSlotKey). Its clips, instrument, devices and plug-ins are
//                kept but bypassed until Unfreeze, and can't be edited meanwhile. Its fader,
//                pan, sends and routing still play. Flatten turns the recordings into a clip
//                and audio slots and drops what they were made from.
//   track        midiChain?: ['midiArp' | 'midiChord' | 'midiScale' | 'midiLength' | 'midiRandom' |
//                'midiVelocity', ...] the MIDI effects before the instrument, in order (Live's
//                MIDI effects), each with its settings in the track field of that name:
//                midiArp { on, style (ARP_STYLES), rate (beats), gate 0..1, octaves 1..4, hold };
//                midiChord { on, shifts [6 × semitones, 0 none] }; midiScale { on, follow (the
//                track's clip scale), root, mode }; midiLength { on, beats }; midiRandom { on,
//                chance 0..1, choices, interval, direction (0 up, 1 down, 2 both) };
//                midiVelocity { on, drive -1..1, low, high, random (0..1) }
//   room.midi[]  groove?: the id of a groove from GROOVES, applied as the clip plays
//   room.midi[] and MIDI slots  seq?: the clip's step pattern (Live 13's Step Sequencer), which
//                writes ordinary notes into it; see core/steps.js
//   room.ara?    [{ factory, name, archive, file }] ARA plug-ins' edits (desktop app): one per
//                document controller (ARA factory `factory`, the plug-in `name`), its archive
//                (written by a plug-in whose archive ID is `archive`) kept as `file` in the
//                song's own ARA folder (one folder per project). See araArchivesOf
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
//                Slots may have envelopes { [key]: [[t, v, curve?]] } (clip envelopes: an
//                audio slot's gain and pan at seconds of its recording, a MIDI slot's automation
//                keys at beats of its clip), envLoop (beats: the envelopes' unlinked length;
//                absent: linked, looping with the clip) and, MIDI slots, groove (a GROOVES id).
//                Arrangement clips (room.midi[], recordings) may have envLoop too.
//                Session loop recording's takes (M22): a slot may have takes [{ id, name,
//                media, seconds }] (audio: one recording per pass, each the loop's length) or
//                [{ id, name, notes }] (MIDI: each pass's notes in beats from the pass's start),
//                and comp [{ from, to, take }]: which take plays where (seconds of the takes
//                for audio, beats for MIDI), back to back from 0. The slot's own media (or
//                notes) is the comp as it plays: a recording rendered from the takes with
//                short crossfades where two meet (or one take's own recording), so everything
//                that plays a slot plays it unchanged. Slots without takes have neither field.
//   room.returns[] automation?: as a track's (absent when none)
//   track        monitor?: 'in' | 'off' (absent: 'auto'), Live's Monitor switch: In plays the
//                track's input (the interface's, or its Audio From) always, Auto while armed,
//                Off never
//   room.session scenes[].follow?: { on, time (beats after the scene launches), a, b
//                (SCENE_FOLLOWS), chanceA, chanceB (0..100) }, a scene's follow action
//   room.master  automation?: { gain?, [dev:<id>:<field>]: points } on MASTER_LANE (older songs'
//                eqLow, compThreshold... keys move to the first device of their kind on read)
//                room.session.quant: the global launch quantisation (LAUNCH_QUANTS, default '1':
//                a bar). A scene may have bpm and beats: launching it sets the song's tempo
//                and meter (Ableton's scene tempo and time signature).
//
// A Flowstate recording on the time scale (a memo with `at` set) is a clip; its `lane` is its
// track. Recordings free on the canvas (`at` null) are Lite's bin. Flowstate ignores the fields it
// doesn't know, so a song saved by Lite still opens there unchanged.

import * as S4 from './sound4.js';
import * as DS from './drumsynth.js';
import * as TS from './tension.js';
// The device registry: devices in modules of their own (core/devices/, docs/devices.md).
import { DEVICE_KINDS, DEVICE_MODULES } from './devices/index.js';
import { LFO_SHAPES, INSTRUMENTS, registerInstrument, instrumentKeys } from './devices/registry.js';
export { DEVICE_KINDS, DEVICE_MODULES, INSTRUMENTS };
export { registerDevice, registerInstrument, instrumentFloats } from './devices/registry.js';
export { autoPanOf } from './devices/auto-pan.js';
export * from './sound4.js';
import { seqOf } from './steps.js';
export * from './steps.js';
export { GRAIN_MODES, GRANULATOR_FLOATS, GRANULATOR_PRESETS, granulatorOf, granulatorFloats, granulatorPreset, grainWindow } from './granular.js';
import { granulatorOf } from './granular.js';
import { noteName, parseNote } from './notes.js';
export * from './tension.js';
// Control surface Custom Layouts (room.surfaceLayouts): see core/surface.js.
export * from './surface.js';
import { activeTake, addMarker, addTake, chooseTake, itemOf, itemsIn, makeItem, newId, removeItem, removeMarker, roomOf, updateItem, updateMarker, updateRoom } from './model.js';

export const RATE = 48000; // Ripple's one sample rate
export const MIN_TRACKS = 8;
// As many as the engine is made for (ripple-native's MIDI_TRACKS; the page's engine): a 500-track
// session edits as fast as an 8-track one (core/tests/tracks.test.js, check-lite).
export const MAX_TRACKS = 512;

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);
const mediaOf = (m) => (typeof m === 'string' && m ? m : null);
const nameOf = (n) => (typeof n === 'string' ? n.slice(0, 80) : '');
const share = (v, d) => clamp(num(v, d), 0, 1);

export const TRACK_COLORS = ['#46d1e0', '#6f8cff', '#b77dff', '#ff7ac6', '#ff6b6b', '#ffb547', '#f5e663', '#5ee3a1'];

// A time signature's bottom: 1, 2, 4, 8 or 16 (anything else is the nearest of them; none is 4).
export const METER_UNITS = [1, 2, 4, 8, 16];
export function meterUnit(u) {
  const v = num(u, 4);
  if (!(v > 0)) return 4;
  return METER_UNITS.reduce((best, x) => (Math.abs(Math.log2(x / v)) < Math.abs(Math.log2(best / v)) ? x : best), 4);
}
// A time signature's top: 1 to 32.
const meterBeats = (b, d = 4) => clamp(Math.round(num(b, d)), 1, 32);
// Quarter notes in a bar of beats/unit (3.5 for 7/8); `t` is a tempo or a sig ({ beats, unit? }).
export const barQuarters = (t) => (meterBeats(t?.beats) * 4) / meterUnit(t?.unit);
// A meter as text: '7/8'; and back from text ('7/8', '7', '7 8'), or null.
export const meterText = (t) => `${meterBeats(t?.beats)}/${meterUnit(t?.unit)}`;
export function parseMeter(text) {
  const m = String(text ?? '').trim().match(/^(\d+)\s*(?:[/\s]\s*(\d+))?$/);
  if (!m) return null;
  const beats = Number(m[1]), unit = m[2] == null ? 4 : Number(m[2]);
  if (!(beats >= 1 && beats <= 32) || !METER_UNITS.includes(unit)) return null;
  return { beats, unit };
}

export function tempoOf(room) {
  const t = room?.tempo || {};
  const out = {
    bpm: clamp(num(t.bpm, 120), 20, 999),
    beats: meterBeats(t.beats),
    startOffset: Math.max(0, num(t.startOffset, 0)),
  };
  if (meterUnit(t.unit) !== 4) out.unit = meterUnit(t.unit);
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
    .map((m) => (meterUnit(m?.unit) !== 4 ? { bar: Math.round(num(m?.bar, 0)), beats: meterBeats(m?.beats), unit: meterUnit(m?.unit) } : { bar: Math.round(num(m?.bar, 0)), beats: meterBeats(m?.beats) }))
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

// log1p and expm1 keep gentle ramps exact, where ln of a number next to 1 loses digits.
export function rampSeconds(bpm, k, x) {
  if (Math.abs(k) < 1e-12) return (x * 60) / bpm;
  return (60 / k) * Math.log1p(Math.max(1e-6 / bpm - 1, (k * x) / bpm));
}
export function rampBeats(bpm, k, sec) {
  if (Math.abs(k) < 1e-12) return (sec * bpm) / 60;
  return (bpm / k) * Math.expm1((k * sec) / 60);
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
  // Each: from bar `bar` (0 is bar one), starting on beat b: `beats` quarter notes a bar,
  // being `num` notes of 1/`unit`.
  const sig = (bar, b, m) => ({ bar, b, beats: barQuarters(m), num: meterBeats(m.beats), unit: meterUnit(m.unit) });
  const sigs = [sig(0, 0, tempo)];
  for (const m of tempo.sigs || []) {
    const last = sigs[sigs.length - 1];
    const bar = m.bar - 1;
    if (bar <= last.bar) continue;
    sigs.push(sig(bar, last.b + (bar - last.bar) * last.beats, m));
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
// A clip's place on the time scale (seconds, as saved) kept on the beat grid: to a millionth of
// a beat and back. A time on a bar line comes back as exactly that bar's time, so clips copied,
// duplicated or moved by whole bars stay on the line however often (rounding the seconds, as
// clips did, lost up to half a millisecond each time: 15 ms over 32 bars at 124 bpm).
export function gridTime(map, t) {
  const b = Math.round(beatAt(map, Math.max(0, num(t, 0))) * 1e6) / 1e6;
  return Math.max(0, timeAt(map, b));
}
// A clip's start and length (seconds) with both ends on the beat grid.
export function gridSpan(map, at, len) {
  const a = gridTime(map, at);
  return { at: a, len: gridTime(map, num(at, 0) + num(len, 0)) - a };
}
// The tempo at time t, bpm.
export function bpmAt(map, t) {
  const s = segAt(map.segs, 't', t);
  return t <= s.t ? s.bpm : s.bpm + s.k * rampBeats(s.bpm, s.k, t - s.t);
}
// Seconds a beat lasts at time t.
export const beatLength = (map, t) => 60 / bpmAt(map, t);
// The bar beat b is in: { bar (0 is bar one), b0 (its first beat), beats (its length in quarter
// notes), num and unit (its time signature: 7 and 8 for 7/8) }.
export function barAt(map, b) {
  const m = segAt(map.sigs, 'b', b);
  const n = Math.floor((b - m.b) / m.beats + 1e-9);
  return { bar: m.bar + n, b0: m.b + n * m.beats, beats: m.beats, num: m.num, unit: m.unit };
}
// The counted beats of the bar beat b is in (one a note of its unit: eighths in 7/8), as beats
// from bar one: where the bar grid and the metronome put their lines.
export function barTicks(map, b) {
  const { b0, num, unit } = barAt(map, b);
  return Array.from({ length: num }, (_, i) => b0 + (i * 4) / unit);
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

// A time signature of `beats`/`unit` (unit 4 when not given) from bar `bar` (counted from 1)
// on; bar 1 sets the song's. Null beats takes a change off.
export function setTimeSig(world, roomId, bar, beats, unit = 4) {
  bar = Math.max(1, Math.round(num(bar, 1)));
  const u = meterUnit(unit);
  return setTempoMap(world, roomId, (t) => {
    if (bar === 1) {
      const next = { ...t, beats };
      if (u !== 4) next.unit = u; else delete next.unit;
      return next;
    }
    const sigs = (t.sigs || []).filter((m) => m.bar !== bar);
    if (beats != null) sigs.push(u !== 4 ? { bar, beats, unit: u } : { bar, beats });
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
  const at = (t) => gridTime(b, timeAt(b, beatAt(a, t)));
  for (const item of itemsIn(world, room.id)) {
    if (item.kind === 'memo' && item.at != null && warpOf(item).on) updateItem(world, item.id, { at: at(item.at) });
    // Lyrics and notes hung on a moment of the song stay on that moment of the music.
    if (item.anchor?.to === 'ruler') updateItem(world, item.id, { anchor: { ...item.anchor, t: at(num(item.anchor.t, 0)) } });
  }
  // Flowstate's sections keep their bars too.
  if (Array.isArray(room.markers) && room.markers.length) updateRoom(world, room.id, { markers: room.markers.map((m) => ({ ...m, t: at(num(m.t, 0)) })) });
  if (Array.isArray(room.midi)) updateRoom(world, room.id, { midi: room.midi.map((c) => (c?.id ? { ...c, at: at(num(c.at, 0)), len: at(num(c.at, 0) + num(c.len, 0)) - at(num(c.at, 0)) } : c)) });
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

// ---- The render matrix (Export audio: ranges × tracks, every file in one go) ----
//
// room.renderMatrix { on, ranges: ['song' | 'loop' | 'selection' | 'section:<marker id>'],
// sources: ['master' | 'stems' (every track, group and return with something to play) |
// 'track:<lane>' (a track, group, or return as RETURN_LANE + r)], pattern }: what the Export
// dialog's matrix last rendered, kept with the song so the same batch is one click next time.

const MATRIX_RANGE = /^(song|loop|selection|section:[\w-]{1,80})$/;
const MATRIX_SOURCE = /^(master|stems|track:\d{1,5})$/;
export function renderMatrixOf(room) {
  const m = room?.renderMatrix && typeof room.renderMatrix === 'object' ? room.renderMatrix : {};
  const list = (v, re) => [...new Set((Array.isArray(v) ? v : []).filter((x) => typeof x === 'string' && re.test(x)))].slice(0, 256);
  return {
    on: !!m.on,
    ranges: m.ranges ? list(m.ranges, MATRIX_RANGE) : ['song'],
    sources: m.sources ? list(m.sources, MATRIX_SOURCE) : ['master'],
    pattern: typeof m.pattern === 'string' && m.pattern.trim() ? m.pattern.slice(0, 200) : '{song} {range} {track}',
  };
}
export function setRenderMatrix(world, roomId, m) {
  if (!roomOf(world, roomId)) return null;
  updateRoom(world, roomId, { renderMatrix: renderMatrixOf({ renderMatrix: m }) });
  return renderMatrixOf(roomOf(world, roomId));
}

// The ranges the matrix can render, seconds: [{ key, name, start, end }]: the whole song (to
// `end`), the loop and the time selection when there are ones, and each section to the next
// one (the last to the song's end). Names repeated get a number ("Verse 2").
export function matrixRanges(room, { end, loop = null, selection = null }) {
  const out = [{ key: 'song', name: 'Song', start: 0, end }];
  if (loop && loop.end > loop.start) out.push({ key: 'loop', name: 'Loop', start: loop.start, end: loop.end });
  if (selection && selection.end > selection.start) out.push({ key: 'selection', name: 'Selection', start: selection.start, end: selection.end });
  const secs = sectionsOf(room);
  const seen = new Map();
  secs.forEach((m, i) => {
    const to = i + 1 < secs.length ? secs[i + 1].t : end;
    if (!(to > m.t)) return;
    const base = String(m.name || 'Section').trim() || 'Section';
    const n = (seen.get(base) || 0) + 1;
    seen.set(base, n);
    out.push({ key: `section:${m.id}`, name: n > 1 ? `${base} ${n}` : base, start: m.t, end: to });
  });
  return out;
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
const autoInfo = (key) => AUTOMATABLE.find((a) => a.key === key) || (plugOfKey(key) ? { key, name: 'Plug-in', min: 0, max: 1, plugin: plugOfKey(key) } : null) || devInfo(key);
// What a lane's parameter is called: a plug-in's own name for it, kept when it was automated.
export function autoName(t, key) {
  const dk = devOfKey(key);
  if (dk) {
    const a = autoInfo(key);
    const kind = kindOfId(dk.id);
    const same = flatDevices(t.devices).filter((d) => d.kind === kind);
    const n = same.findIndex((d) => d.id === dk.id);
    const macro = a && isRackKind(kind) && /^macro\d+$/.test(dk.field) && findDevice(t.devices, dk.id)?.macros?.[Number(dk.field.slice(5))]?.name;
    // A patch device's parameters are named by its patch (DEVICE_KINDS paramName).
    const own = DEVICE_KINDS[kind]?.paramName?.(findDevice(t.devices, dk.id) || t[INSTRUMENTS[kind]?.field], dk.field);
    const named = own ? `${DEVICE_KINDS[kind].name}: ${own}` : null;
    const name = macro ? `${findDevice(t.devices, dk.id).name}: ${macro}` : named ?? a?.name ?? key;
    return same.length > 1 && n >= 0 && !macro ? `${name} ${n + 1}` : name;
  }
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
  const keys = [...AUTOMATABLE.map((a) => a.key), ...Object.keys(saved || {}).filter((k) => PLUG_KEY.test(k) || devInfo(k))];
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
  if (a?.devId) {
    const d = findDevice(t.devices, a.devId);
    if (isRackKind(d?.kind) && /^macro\d+$/.test(a.field)) return d.macros[Number(a.field.slice(5))]?.value ?? 0;
    return (d && getPath(d, a.field)) ?? a.min;
  }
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
  if (/^macro\d+$/.test(a.field)) return `${Math.round(v * 100)}%`;
  if (a.unit === 'st') return `${v > 0 ? '+' : ''}${v.toFixed(1)} st`;
  if (['mix', 'depth', 'amount', 'lfoAmount', 'feedback', 'envAmount', 'size', 'damp', 'resonance', 'chance', 'gate', 'low', 'high', 'random', 'wow', 'reverb', 'drive', 'crunch', 'boom', 'blend', 'transients'].includes(a.field)) return `${Math.round(v * 100)}%`;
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
// The master, as a lane: an owner of devices (the device helpers), of automation, and the
// engine's track number for it (ripple_engine::MASTER_TRACK, engine.js MASTER_TRACK, mixwasm.js
// MASTER). Its automation moves its fader and its devices' parameters (dev:<id>:<field>).
export const MASTER_LANE = 0xffff;
export const isMasterLane = (lane) => lane === MASTER_LANE;
export const isMasterKey = (key) => key === 'gain' || DEV_KEY.test(key);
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
export { LFO_SHAPES };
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
    // Vibrato (M22): one voice a side, both in step, no feedback: the pitch wobbles, unmixed.
    vibrato: !!x?.vibrato,
  };
}

// The Phaser's modes (M22): Phaser (all-pass stages), Flanger (a short swept delay mixed with
// the dry) and Doubler (a slower, longer swept delay). `time` is the Flanger's and Doubler's
// delay, ms.
export const PHASER_MODES = ['phaser', 'flanger', 'doubler'];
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
    mode: pick(PHASER_MODES, x?.mode, 'phaser'),
    time: clamp(num(x?.time, 2.5), 0.1, 40),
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

// ---- Round two devices: Echo, Drum Buss, Roar, Shifter, Vocoder, Hybrid Reverb ----
// (engine echo.rs, drumbuss.rs, roar.rs, shifter.rs, vocoder.rs, hybrid.rs; mixwasm.js turns
// each into the numbers its from_floats reads.) Every one starts off, at its defaults.

export const ECHO_MODES = ['stereo', 'pingPong', 'midSide'];
export function echoOf(x) {
  return {
    on: !!x?.on,
    sync: x?.sync !== false,
    beatsL: clamp(num(x?.beatsL, 0.75), 1 / 64, 8),
    beatsR: clamp(num(x?.beatsR, 0.75), 1 / 64, 8),
    timeL: clamp(num(x?.timeL, 375), 1, 5000),
    timeR: clamp(num(x?.timeR, 375), 1, 5000),
    link: x?.link !== false,
    feedback: clamp(num(x?.feedback, 0.45), 0, 1.1),
    input: clamp(num(x?.input, 0), -24, 24),
    mode: pick(ECHO_MODES, x?.mode, 'stereo'),
    highPass: clamp(num(x?.highPass, 80), 20, 4000),
    lowPass: clamp(num(x?.lowPass, 8000), 200, 20000),
    resonance: clamp(num(x?.resonance, 0.1), 0, 1),
    wow: clamp(num(x?.wow, 0.15), 0, 1),
    flutter: clamp(num(x?.flutter, 0.1), 0, 1),
    rate: clamp(num(x?.rate, 0.6), 0.05, 10),
    noise: clamp(num(x?.noise, 0), 0, 1),
    reverb: clamp(num(x?.reverb, 0), 0, 1),
    decay: clamp(num(x?.decay, 0.5), 0, 1),
    reverbLoop: !!x?.reverbLoop,
    duck: clamp(num(x?.duck, 0), 0, 1),
    duckRelease: clamp(num(x?.duckRelease, 250), 10, 3000),
    width: clamp(num(x?.width, 1), 0, 2),
    mix: clamp(num(x?.mix, 0.35), 0, 1),
    output: clamp(num(x?.output, 0), -36, 12),
  };
}

export const DRUM_BUSS_DRIVES = ['soft', 'medium', 'hard'];
export function drumBussOf(x) {
  return {
    on: !!x?.on,
    trim: clamp(num(x?.trim, 0), -36, 12),
    comp: x?.comp !== false,
    drive: clamp(num(x?.drive, 0.2), 0, 1),
    driveType: pick(DRUM_BUSS_DRIVES, x?.driveType, 'soft'),
    crunch: clamp(num(x?.crunch, 0), 0, 1),
    damp: clamp(num(x?.damp, 20000), 500, 20000),
    transients: clamp(num(x?.transients, 0), -1, 1),
    boom: clamp(num(x?.boom, 0), 0, 1),
    boomFreq: clamp(num(x?.boomFreq, 55), 30, 120),
    boomDecay: clamp(num(x?.boomDecay, 0.4), 0, 1),
    mix: clamp(num(x?.mix, 1), 0, 1),
    output: clamp(num(x?.output, 0), -36, 12),
  };
}

// Roar: three shaping stages (each `<setting><1..3>`), wired by `routing`, with feedback.
export const ROAR_ROUTINGS = ['single', 'serial', 'parallel', 'midSide', 'multiband'];
export const ROAR_SHAPES = ['soft', 'tube', 'diode', 'hard', 'fold', 'triFold', 'rectify', 'fractal', 'crush'];
export const ROAR_FILTERS = ['off', 'lowpass', 'bandpass', 'highpass', 'notch'];
const ROAR_STAGES = [{ shape: 'soft', drive: 12 }, { shape: 'tube', drive: 6 }, { shape: 'fold', drive: 3 }];
export function roarOf(x) {
  const out = {
    on: !!x?.on,
    routing: pick(ROAR_ROUTINGS, x?.routing, 'single'),
    input: clamp(num(x?.input, 0), -24, 24),
    oversample: pick([1, 2, 4], num(x?.oversample, 2), 2),
  };
  ROAR_STAGES.forEach((d, i) => {
    const n = i + 1;
    out[`on${n}`] = x?.[`on${n}`] !== false;
    out[`shape${n}`] = pick(ROAR_SHAPES, x?.[`shape${n}`], d.shape);
    out[`drive${n}`] = clamp(num(x?.[`drive${n}`], d.drive), -12, 48);
    out[`bias${n}`] = clamp(num(x?.[`bias${n}`], 0), -1, 1);
    out[`filter${n}`] = pick(ROAR_FILTERS, x?.[`filter${n}`], 'off');
    out[`freq${n}`] = clamp(num(x?.[`freq${n}`], 2000), 20, 20000);
    out[`res${n}`] = clamp(num(x?.[`res${n}`], 0.3), 0, 1);
    out[`level${n}`] = clamp(num(x?.[`level${n}`], 0), -36, 12);
  });
  return Object.assign(out, {
    feedback: clamp(num(x?.feedback, 0), 0, 1),
    fbTime: clamp(num(x?.fbTime, 50), 2, 1000),
    fbSync: !!x?.fbSync,
    fbBeats: clamp(num(x?.fbBeats, 0.25), 1 / 64, 2),
    fbFreq: clamp(num(x?.fbFreq, 1000), 20, 20000),
    lowFreq: clamp(num(x?.lowFreq, 200), 30, 2000),
    highFreq: clamp(num(x?.highFreq, 2500), 400, 16000),
    comp: clamp(num(x?.comp, 0), 0, 1),
    output: clamp(num(x?.output, 0), -36, 12),
    mix: clamp(num(x?.mix, 1), 0, 1),
  });
}

export const SHIFTER_MODES = ['pitch', 'frequency', 'ring'];
export function shifterOf(x) {
  return {
    on: !!x?.on,
    mode: pick(SHIFTER_MODES, x?.mode, 'pitch'),
    pitch: clamp(num(x?.pitch, 7), -24, 24),
    fine: clamp(num(x?.fine, 0), -50, 50),
    window: clamp(num(x?.window, 50), 10, 100),
    freq: clamp(num(x?.freq, 100), -5000, 5000),
    wide: !!x?.wide,
    feedback: clamp(num(x?.feedback, 0), 0, 0.95),
    lfoAmount: clamp(num(x?.lfoAmount, 0), 0, 1),
    lfoRate: clamp(num(x?.lfoRate, 0.5), 0.01, 20),
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

// Vocoder: the track's sound (the modulator) shapes a carrier: noise, a saw at `pitch` (MIDI
// note), other tracks (its `sidechain` in devices[], as a compressor's), itself, or a saw at its
// own pitch ('tracking', looked for between `trackLow` and `trackHigh` Hz). `unvoiced` lets noise
// through where the modulator is a hiss (`sensitivity`: how easily); `enhance` evens out the
// carrier's spectrum.
export const VOCODER_CARRIERS = ['noise', 'saw', 'external', 'modulator', 'tracking'];
export function vocoderOf(x) {
  return {
    on: !!x?.on,
    carrier: pick(VOCODER_CARRIERS, x?.carrier, 'noise'),
    bands: clamp(Math.round(num(x?.bands, 20)), 8, 40),
    low: clamp(num(x?.low, 80), 20, 2000),
    high: clamp(num(x?.high, 12000), 1000, 18000),
    bandwidth: clamp(num(x?.bandwidth, 1), 0.25, 3),
    formant: clamp(num(x?.formant, 0), -12, 12),
    attack: clamp(num(x?.attack, 3), 0.1, 300),
    release: clamp(num(x?.release, 80), 1, 3000),
    pitch: clamp(num(x?.pitch, 48), 12, 108),
    unvoiced: clamp(num(x?.unvoiced, 0), 0, 1),
    depth: clamp(num(x?.depth, 1), 0, 1),
    mix: clamp(num(x?.mix, 1), 0, 1),
    output: clamp(num(x?.output, 0), -36, 24),
    sensitivity: clamp(num(x?.sensitivity, 0.5), 0, 1),
    trackLow: clamp(num(x?.trackLow, 70), 50, 500),
    trackHigh: clamp(num(x?.trackHigh, 800), clamp(num(x?.trackLow, 70), 50, 500) * 1.5, 1500),
    enhance: !!x?.enhance,
  };
}

// Hybrid Reverb: a convolution reverb (its impulse response made from `space`, `decay`, `size`
// and `damp`) blended with the algorithmic Reverb (`blend` 1: all algorithmic).
// 'user': an impulse response of the person's own (`ir`, a WAV of the song, its name `irName`).
export const HYBRID_KINDS = ['hall', 'room', 'plate', 'chamber', 'cathedral', 'gated', 'user'];
export function hybridOf(x) {
  return {
    on: !!x?.on,
    space: pick(HYBRID_KINDS, x?.space, 'hall'),
    ...(mediaOf(x?.ir) ? { ir: mediaOf(x.ir), irName: nameOf(x?.irName) } : {}),
    decay: clamp(num(x?.decay, 2.5), 0.2, 6),
    size: clamp(num(x?.size, 0.6), 0, 1),
    damp: clamp(num(x?.damp, 0.4), 0, 1),
    predelay: clamp(num(x?.predelay, 10), 0, 300),
    width: clamp(num(x?.width, 1), 0, 1.5),
    lowCut: clamp(num(x?.lowCut, 80), 20, 2000),
    highCut: clamp(num(x?.highCut, 16000), 1000, 20000),
    blend: clamp(num(x?.blend, 0), 0, 1),
    mix: clamp(num(x?.mix, 0.3), 0, 1),
    output: clamp(num(x?.output, 0), -36, 12),
  };
}

// ---- End of round two devices ----

// ---- Round three devices: Auto Pan, Beat Repeat, Grain Delay, Amp, Cabinet, Corpus, Spectral
// Resonator, Spectral Time ----
// (engine autopan.rs, beatrepeat.rs, graindelay.rs, amp.rs, corpus.rs, spectral.rs; their
// layouts below are each from_floats order.) Every one starts off, at its defaults.

export const REPEAT_MIXES = ['mix', 'insert', 'gate'];
export function beatRepeatOf(x) {
  return {
    on: !!x?.on,
    interval: clamp(num(x?.interval, 4), 0.125, 16),
    offset: Math.round(clamp(num(x?.offset, 8), 0, 15)),
    grid: clamp(num(x?.grid, 0.25), 0.125, 4),
    variation: clamp(num(x?.variation, 0), 0, 10),
    auto: !!x?.auto,
    chance: clamp(num(x?.chance, 1), 0, 1),
    gate: Math.round(clamp(num(x?.gate, 8), 1, 64)),
    pitch: clamp(num(x?.pitch, 0), -48, 0),
    pitchDecay: clamp(num(x?.pitchDecay, 0), 0, 1),
    filter: !!x?.filter,
    freq: clamp(num(x?.freq, 1000), 50, 18000),
    width: clamp(num(x?.width, 5), 0.5, 9),
    volume: clamp(num(x?.volume, 0), -36, 6),
    decay: clamp(num(x?.decay, 0), 0, 1),
    mixMode: pick(REPEAT_MIXES, x?.mixMode, 'mix'),
    repeat: !!x?.repeat,
  };
}

export function grainDelayOf(x) {
  return {
    on: !!x?.on,
    sync: !!x?.sync,
    beats: clamp(num(x?.beats, 0.5), 0.125, 2),
    time: clamp(num(x?.time, 100), 1, 2000),
    freq: clamp(num(x?.freq, 60), 1, 150),
    pitch: clamp(num(x?.pitch, 0), -36, 12),
    random: clamp(num(x?.random, 0), 0, 1),
    spray: clamp(num(x?.spray, 20), 0, 500),
    feedback: clamp(num(x?.feedback, 0.3), 0, 0.95),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
  };
}

export const AMP_MODELS = ['clean', 'boost', 'blues', 'rock', 'lead', 'heavy', 'bass'];
export function ampOf(x) {
  const u = (k, d) => clamp(num(x?.[k], d), 0, 1);
  return {
    on: !!x?.on,
    model: pick(AMP_MODELS, x?.model, 'clean'),
    gain: u('gain', 0.5), bass: u('bass', 0.5), middle: u('middle', 0.5), treble: u('treble', 0.5),
    presence: u('presence', 0.5), volume: u('volume', 0.5),
    output: clamp(num(x?.output, 0), -36, 12),
    mix: u('mix', 1),
  };
}

export const CABINET_SPEAKERS = ['1x12', '2x12', '4x12', '4x10', '4x10bass'];
export const CABINET_MICS = ['dynamic', 'condenser'];
export const CABINET_POSITIONS = ['near', 'offAxis', 'far'];
export function cabinetOf(x) {
  return {
    on: !!x?.on,
    speaker: pick(CABINET_SPEAKERS, x?.speaker, '2x12'),
    mic: pick(CABINET_MICS, x?.mic, 'dynamic'),
    position: pick(CABINET_POSITIONS, x?.position, 'near'),
    mix: clamp(num(x?.mix, 1), 0, 1),
    output: clamp(num(x?.output, 0), -36, 12),
  };
}

export const CORPUS_BODIES = ['beam', 'marimba', 'string', 'membrane', 'plate', 'pipe', 'tube'];
// Corpus starts level-matched (E1): its wet sound 15 dB down, so a pad passes at about its own
// level (corpus.rs CorpusSettings::default). Saved devices keep the gain they were saved with.
export const CORPUS_GAIN = -15;
export function corpusOf(x) {
  const u = (k, d) => clamp(num(x?.[k], d), 0, 1);
  return {
    on: !!x?.on,
    body: pick(CORPUS_BODIES, x?.body, 'beam'),
    freq: clamp(num(x?.freq, 220), 20, 4000),
    fine: clamp(num(x?.fine, 0), -50, 50),
    decay: u('decay', 0.5),
    material: u('material', 0.3),
    inharmonic: clamp(num(x?.inharmonic, 0), -1, 1),
    ratio: u('ratio', 0.5),
    hit: u('hit', 0.3),
    listenL: u('listenL', 0.2),
    listenR: u('listenR', 0.7),
    brightness: clamp(num(x?.brightness, 0), -1, 1),
    bleed: u('bleed', 0),
    filterFreq: clamp(num(x?.filterFreq, 1000), 50, 16000),
    filterWidth: clamp(num(x?.filterWidth, 10), 0.5, 10),
    gain: clamp(num(x?.gain, CORPUS_GAIN), -36, 24),
    mix: u('mix', 0.5),
  };
}

export function spectralResonatorOf(x) {
  return {
    on: !!x?.on,
    pitch: clamp(num(x?.pitch, 48), 24, 108),
    decay: clamp(num(x?.decay, 800), 10, 20000),
    harmonics: Math.round(clamp(num(x?.harmonics, 24), 1, 64)),
    stretch: clamp(num(x?.stretch, 0), -1, 1),
    shift: clamp(num(x?.shift, 0), -24, 24),
    tilt: clamp(num(x?.tilt, -0.3), -1, 1),
    sharpness: clamp(num(x?.sharpness, 0.6), 0, 1),
    unison: Math.round(clamp(num(x?.unison, 1), 1, 4)),
    detune: clamp(num(x?.detune, 12), 0, 50),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
  };
}

export function spectralTimeOf(x) {
  return {
    on: !!x?.on,
    freeze: !!x?.freeze,
    retrigger: !!x?.retrigger,
    freezeBeats: clamp(num(x?.freezeBeats, 1), 0.25, 16),
    fade: clamp(num(x?.fade, 100), 0, 2000),
    delay: x?.delay !== false,
    sync: !!x?.sync,
    beats: clamp(num(x?.beats, 0.5), 0.125, 4),
    time: clamp(num(x?.time, 300), 20, 2000),
    feedback: clamp(num(x?.feedback, 0.5), 0, 0.95),
    tilt: clamp(num(x?.tilt, 0), -1, 1),
    spray: clamp(num(x?.spray, 0), 0, 1),
    mask: clamp(num(x?.mask, 0), -1, 1),
    shift: clamp(num(x?.shift, 0), -1000, 1000),
    stereo: clamp(num(x?.stereo, 0), 0, 1),
    delayMix: clamp(num(x?.delayMix, 0.5), 0, 1),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
  };
}

// ---- End of round three devices ----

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

// ---- Round two instruments: Drift and FM (engine drift.rs, fm.rs) ----

// Drift: two oscillators (the first with a Shape control), noise, a high pass and a 12 or 24 dB
// low pass that wander a little per voice, two envelopes, an LFO and one modulation slot.
export const DRIFT_WAVES = ['sine', 'triangle', 'shark', 'saw', 'pulse', 'saturated'];
export const DRIFT_WAVES2 = ['sine', 'triangle', 'saw', 'square'];
export const DRIFT_LFO_SHAPES = ['sine', 'triangle', 'saw', 'square', 'random'];
export const DRIFT_LFO_DESTS = ['pitch', 'cutoff', 'shape', 'amp'];
export const DRIFT_MOD_SOURCES = ['env2', 'lfo', 'velocity', 'modwheel', 'pressure'];
export const DRIFT_MOD_DESTS = ['pitch', 'cutoff', 'shape', 'osc2', 'amp'];
export const DRIFT_MODES = ['poly', 'mono', 'stereo'];
export function driftOf(x) {
  const oct = (v) => clamp(Math.round(num(v, 0)), -3, 3);
  return {
    osc1: pick(DRIFT_WAVES, x?.osc1, 'saw'),
    shape: clamp(num(x?.shape, 0), 0, 1),
    oct1: oct(x?.oct1),
    osc2: pick(DRIFT_WAVES2, x?.osc2, 'saw'),
    oct2: oct(x?.oct2),
    detune: clamp(num(x?.detune, 0.07), -12, 12),
    level1: clamp(num(x?.level1, 0.8), 0, 1),
    level2: clamp(num(x?.level2, 0.5), 0, 1),
    noise: clamp(num(x?.noise, 0), 0, 1),
    cutoff: clamp(num(x?.cutoff, 2400), 20, 20000),
    resonance: clamp(num(x?.resonance, 0.2), 0, 1),
    ladder: !!x?.ladder,
    hp: clamp(num(x?.hp, 10), 10, 2000),
    key: clamp(num(x?.key, 0.5), 0, 1),
    envAmount: clamp(num(x?.envAmount, 0.3), -1, 1),
    drift: clamp(num(x?.drift, 0.3), 0, 1),
    amp: adsrOf(x?.amp, { attack: 2, decay: 600, sustain: 0.7, release: 250 }),
    env2: adsrOf(x?.env2, { attack: 2, decay: 400, sustain: 0.2, release: 300 }),
    lfoRate: clamp(num(x?.lfoRate, 2), 0.01, 40),
    lfoShape: pick(DRIFT_LFO_SHAPES, x?.lfoShape, 'sine'),
    lfoAmount: clamp(num(x?.lfoAmount, 0), 0, 1),
    lfoDest: pick(DRIFT_LFO_DESTS, x?.lfoDest, 'cutoff'),
    modSource: pick(DRIFT_MOD_SOURCES, x?.modSource, 'velocity'),
    modDest: pick(DRIFT_MOD_DESTS, x?.modDest, 'cutoff'),
    modAmount: clamp(num(x?.modAmount, 0), -1, 1),
    velocity: clamp(num(x?.velocity, 0.6), 0, 1),
    mode: pick(DRIFT_MODES, x?.mode, 'poly'),
    glide: clamp(num(x?.glide, 0), 0, 5000),
    spread: clamp(num(x?.spread, 0.5), 0, 1),
    gain: clamp(num(x?.gain, -12), -60, 12),
  };
}

// FM: four sine operators (ratio of the note or a fixed frequency, level, envelope, velocity),
// wired by one of FM_ALGORITHMS (operator 4 can feed back on itself), then a filter.
export const FM_ALGORITHMS = 11;
export const FM_FILTERS = ['off', 'lowpass', 'highpass', 'bandpass'];
const FM_OPS = [{ level: 1, ratio: 1 }, { level: 0.35, ratio: 1 }, { level: 0, ratio: 2 }, { level: 0, ratio: 3 }];
export function fmOf(x) {
  return {
    algorithm: clamp(Math.round(num(x?.algorithm, 0)), 0, FM_ALGORITHMS - 1),
    ops: FM_OPS.map((d, i) => {
      const o = Array.isArray(x?.ops) ? x.ops[i] : null;
      return {
        ratio: clamp(num(o?.ratio, d.ratio), 0.5, 48),
        fine: clamp(num(o?.fine, 0), -1000, 1000),
        fixed: !!o?.fixed,
        freq: clamp(num(o?.freq, 440), 1, 20000),
        level: clamp(num(o?.level, d.level), 0, 1),
        amp: adsrOf(o?.amp, { attack: 1, decay: 800, sustain: 0.6, release: 300 }),
        velocity: clamp(num(o?.velocity, 0.5), 0, 1),
      };
    }),
    feedback: clamp(num(x?.feedback, 0), 0, 1),
    filter: pick(FM_FILTERS, x?.filter, 'off'),
    cutoff: clamp(num(x?.cutoff, 8000), 20, 20000),
    resonance: clamp(num(x?.resonance, 0.1), 0, 1),
    filterEnv: clamp(num(x?.filterEnv, 0), -1, 1),
    filterAmp: adsrOf(x?.filterAmp, { attack: 1, decay: 500, sustain: 0.3, release: 300 }),
    lfoRate: clamp(num(x?.lfoRate, 5), 0.01, 40),
    vibrato: clamp(num(x?.vibrato, 0), 0, 2),
    glide: clamp(num(x?.glide, 0), 0, 5000),
    gain: clamp(num(x?.gain, -12), -60, 12),
  };
}
// ---- End of round two instruments ----

// ---- The Sampler and the Drum Rack (engine sampler.rs) ----

// The instruments a track can play (core/devices/registry.js INSTRUMENTS): the six first ones
// here, every later one a module of its own (core/devices/, docs/devices.md), in picker order.
registerInstrument({ key: 'synth', name: 'Synth', code: 0, field: 'instrument', of: (x) => synthOf(x), order: 0, tags: 'instrument', presetId: 'fp', presetTags: 'synth preset' });
registerInstrument({ key: 'wavetable', name: 'Wavetable', code: 3, of: (x) => wavetableOf(x), order: 1, tags: 'instrument synth wavetable', presetId: 'fpw', presetTags: 'wavetable synth preset' });
registerInstrument({ key: 'drift', name: 'Drift', code: 4, of: (x) => driftOf(x), order: 2, tags: 'instrument synth analog drift', presetId: 'fpd', presetTags: 'drift synth preset' });
registerInstrument({ key: 'fm', name: 'FM', code: 5, of: (x) => fmOf(x), order: 3, tags: 'instrument synth fm operator', presetId: 'fpf', presetTags: 'fm synth preset' });
registerInstrument({ key: 'sampler', name: 'Sampler', code: 1, of: (x) => samplerOf(x), deep: ['amp', 'filterAmp'], order: 50, tags: 'instrument' });
registerInstrument({ key: 'drums', name: 'Drum Rack', code: 2, of: (x) => drumsOf(x), order: 60, tags: 'instrument kit drums', rack: true });
export const INSTRUMENT_KINDS = instrumentKeys();
// The registered engine instruments (rl_synth3): every instrument after the first six.
export const isSynth3 = (kind) => !!INSTRUMENTS[kind]?.floats;
const SYNTH3 = Object.values(INSTRUMENTS).filter((i) => i.floats);
// The track fields instruments keep their settings in (but the synth's, `instrument`).
const INSTRUMENT_FIELDS = INSTRUMENT_KINDS.map((k) => INSTRUMENTS[k].field).filter((f) => f !== 'instrument');
// An instrument's settings `now` with `changes` over them, its nested objects (`deep`) merged.
function mergeDeep(inst, now, changes) {
  const out = { ...now, ...changes };
  for (const k of inst.deep) out[k] = { ...(now?.[k] || {}), ...(changes[k] || {}) };
  return out;
}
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
    ...S4.simplerOf(x),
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

// A note's name, as Live names them (60 is C3, 36 is C1): the one convention (core/notes.js).
export { noteName, parseNote };

// Makes a track play `kind` ('synth', 'sampler' or 'drums'), or an audio track (null). Its
// sampler and pads are kept either way, so switching back finds them.
export function setInstrument(world, roomId, lane, kind) {
  const t = ownerOf(world, roomId, lane);
  if (!t) return null;
  if (!kind) return setTrack(world, roomId, lane, { instrument: null });
  // An Instrument Rack: the instrument it plays now becomes its first chain (Live's Group).
  if (kind === 'instrumentRack') {
    if (!t.instrument) setTrack(world, roomId, lane, { instrument: synthOf(null) });
    const now = ownerOf(world, roomId, lane);
    const top = topInstrument(now.devices);
    if (top?.kind === 'instrumentRack') return now;
    const inner = top && isPlainInstrument(top.kind) && top.kind !== 'drumSampler' ? [top] : [{ id: newDeviceId(now.devices, 'synth'), kind: 'synth', on: true, ...synthOf(now.instrument) }];
    const rack = { id: newDeviceId(now.devices, 'instrumentRack'), kind: 'instrumentRack', on: true, chains: [{ id: 'chain1', name: 'Chain 1', devices: inner }] };
    return setTrack(world, roomId, lane, { devices: now.devices.map((d) => (d === top ? rack : d)).concat(top ? [] : [rack]) });
  }
  // From an Instrument Rack (or a Drum Rack to another kind): the rack makes way for the instrument.
  const top = t.instrument ? topInstrument(t.devices) : null;
  if (top && isChainRack(top.kind) && (top.kind === 'instrumentRack' || kind !== 'drums') && (INSTRUMENT_KINDS.includes(kind) || kind === 'drumRack')) {
    return insertDevice(world, roomId, lane, kind === 'drums' ? 'drumRack' : kind)?.track ?? null;
  }
  if (kind === 'drumRack') kind = 'drums';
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
    for (const i of SYNTH3) if (i.media && t[i.field]?.media) out.add(t[i.field].media);
    // Instruments in racks' chains.
    for (const d of flatDevices(t.devices)) {
      if ((d.kind === 'sampler' || d.kind === 'drumSampler' || INSTRUMENTS[d.kind]?.media) && d.media) out.add(d.media);
      if (d.kind === 'sampler') for (const z of d.zones) out.add(z.media);
      if (d.kind === 'wavetable') for (const o of d.osc) if (o.table === 'user' && o.media) out.add(o.media);
    }
    if (t.frozen?.media) out.add(t.frozen.media);
    for (const f of Object.values(t.frozen?.slots || {})) out.add(f.media);
  }
  // Hybrid Reverbs' own impulse responses, on any track, return or the master.
  const room = roomOf(world, roomId);
  const owners = [...tracksOf(world, roomId), ...(room ? returnsOf(room) : []), ...(room ? [{ devices: masterDevices(masterOf(room)) }] : [])];
  for (const o of owners) for (const d of flatDevices(o.devices || [])) if (d.kind === 'hybrid' && d.ir) out.add(d.ir);
  return [...out];
}

// ---- Freeze and flatten ----

// A track's frozen recording (see `frozen` above), or null: the arrangement's recording
// (media, at, len, and warp: how it follows the tempo), its Session slots' (slots), or both.
export function frozenOf(x) {
  if (!x || typeof x !== 'object') return null;
  const slots = frozenSlotsOf(x.slots);
  const media = mediaOf(x.media);
  if (!media && !slots) return null;
  const out = media ? { media, at: Math.max(0, num(x.at, 0)), len: Math.max(0, num(x.len, 0)) } : {};
  const w = media && x.warp ? frozenWarpOf(x.warp) : null;
  if (w) out.warp = w;
  const hits = media ? hitsOf(x.hits, out.len) : null;
  if (hits) out.hits = hits;
  if (slots) out.slots = slots;
  if (media && x.sends === true) out.sends = true;
  return out;
}

// Whether a track plays into its sends only: a frozen group's track frozen with it because it
// sends to returns (`frozen.sends`). The engine leaves its own output out
// (Command::SetTrackSendsOnly).
// A render job's track carries it as `sendsOnly: true`.
export const sendsOnly = (t) => t?.sendsOnly === true || !!(t?.frozen?.sends && t.frozen.media);

// Whether a track sends anything to a return: a send turned up, or automated.
export const sendsUsed = (t) => (Array.isArray(t?.sends) && t.sends.some((v) => v > 0)) || Object.keys(t?.automation || {}).some(memberFreeKey);

// A frozen recording's hits: seconds inside it, sorted, each once (to 10 µs), at most MAX_HITS.
const MAX_HITS = 20000;
function hitsOf(x, len) {
  if (!Array.isArray(x)) return null;
  const out = [...new Set(x.filter((s) => Number.isFinite(s) && s >= 0 && s <= len).map((s) => Math.round(s * 1e5) / 1e5))].sort((a, b) => a - b).slice(0, MAX_HITS);
  return out.length ? out : null;
}

// Where a freeze's recording starts its attacks (seconds from the song's start, as the
// recording runs): each note of the frozen lanes' MIDI clips (`midi`: clips as midiViewsOf
// gives them, notes in seconds from the clip's start) and each of their audio clips' starts
// (`audio`: { lane, at, len }), exactly; and the hits found in the render (`found`, seconds)
// that are no nearer than `near` to one of those (what the MIDI effects or the recordings add).
// The recording then plays warped (Complex) with its attacks where they were, sample for
// sample, instead of where a detector heard them (a few ms late) or a grain put them.
export function freezeHits({ midi = [], audio = [], lanes, found = [], seconds = Infinity, near = 0.02 }) {
  const own = (c) => lanes.has(c.lane);
  const exact = [];
  for (const c of midi.filter(own)) {
    for (const n of c.notes || []) if (n.t >= 0 && n.t < c.len) exact.push(c.at + n.t);
  }
  for (const c of audio.filter(own)) exact.push(c.at);
  exact.sort((a, b) => a - b);
  const far = (s) => {
    let lo = 0, hi = exact.length;
    while (lo < hi) { const m = (lo + hi) >> 1; if (exact[m] < s) lo = m + 1; else hi = m; }
    return !(Math.abs((exact[lo] ?? Infinity) - s) < near || Math.abs((exact[lo - 1] ?? -Infinity) - s) < near);
  };
  return hitsOf([...exact, ...found.filter(far)], seconds) || [];
}

// A frozen recording's warp: the tempo it was rendered at (bpm) and, under a tempo map, warp
// markers [{ s, b }] (its second s on beat b counted from its start), as a recording's warp.
function frozenWarpOf(x) {
  const w = warpOf({ warp: { on: true, bpm: x?.bpm, markers: x?.markers } });
  return w.markers ? { bpm: w.bpm, markers: w.markers } : { bpm: w.bpm };
}

// A frozen track's Session slots by scene id: { media, len (s), bpm (the tempo it was rendered
// at), key (frozenSlotKey of the slot it was rendered from) }; null when none.
function frozenSlotsOf(x) {
  if (!x || typeof x !== 'object') return null;
  const out = {};
  for (const [id, s] of Object.entries(x)) {
    if (!s || !mediaOf(s.media) || typeof s.key !== 'string') continue;
    out[id] = { media: s.media, len: Math.max(0, num(s.len, 0)), bpm: clamp(num(s.bpm, 120), 20, 999), key: s.key.slice(0, 40) };
  }
  return Object.keys(out).length ? out : null;
}

// The warp a freeze rendered under `tempo` keeps, for `seconds` of recording from the song's
// start: where its beats fall, so it plays warped by beats (and follows the tempo) as Live's
// frozen clips do. Ramps are followed in eighths of a beat, as warpTimeMap does.
export function frozenWarp(tempo, seconds) {
  const tm = tempoMap(tempo);
  if (tm.segs.length === 1) return { bpm: tm.segs[0].bpm };
  const b0 = beatAt(tm, 0), end = beatAt(tm, Math.max(0, seconds));
  const bs = new Set([b0, end]);
  tm.segs.forEach((g, i) => {
    const next = tm.segs[i + 1]?.b ?? Infinity;
    if (g.b > b0 && g.b < end) bs.add(g.b);
    if (g.k !== 0) for (let b = Math.max(g.b, Math.ceil(b0 * 8) / 8); b < Math.min(next, end); b += 1 / 8) if (b > b0) bs.add(b);
  });
  const markers = [...bs].sort((a, b) => a - b).map((b) => ({ s: Math.max(0, timeAt(tm, b)), b: b - b0 }));
  return frozenWarpOf({ bpm: bpmAt(tm, Math.max(0, seconds)), markers });
}

// A frozen track's recording as the clip the engine plays (song.playedAudioClips). With a
// warp (frozenWarp) and the song's tempo no longer the one it was rendered at, it is a warped
// clip (Complex, as Live plays frozen audio, played warped in the engine as any Complex clip:
// placed by beats, its phases starting afresh on its hits), so it stays with the music; at
// that tempo, the recording as it is. `hits`: where its attacks are (song.transients takes
// them in place of a detector's).
export function frozenClipOf(lane, f, room = null) {
  const plain = { id: `frozen-${lane}`, frozen: true, lane, media: f.media, at: f.at, len: f.len, offset: 0, fadeIn: 0, fadeOut: 0, gain: 1, ...(f.hits ? { hits: f.hits } : {}) };
  if (!f.warp || !room || !(f.len > 0)) return plain;
  const w = { on: true, bpm: f.warp.bpm, mode: FROZEN_WARP_MODE, ...(f.warp.markers ? { markers: f.warp.markers } : {}) };
  const tm = tempoMapOf(room);
  const beat0 = beatAt(tm, f.at) - warpBeat(w, 0);
  const map = warpTimeMap(w, f.len, tm, beat0);
  // Within a sample or two of one to one (markers are kept to 10 µs): plays as rendered.
  if (map.every(([o, s]) => Math.abs(o - s) < 5e-5)) return plain;
  const length = clipOffset({ map }, f.len);
  return { ...plain, len: length, length, stretch: length / f.len, warp: w, map, beat0, raw: f.len };
}

// What identifies a slot's sound (its notes or recording, loop, groove, envelopes; not its
// name or launch and follow settings): a frozen slot plays in place of the slot it was
// rendered from while that slot is as it was.
export function frozenSlotKey(slot) {
  if (!slot) return '';
  const { name: _n, launch: _l, follow: _f, ...sound } = slot;
  const text = JSON.stringify(sound);
  // Two 32-bit FNV-1a hashes with different seeds.
  let a = 0x811c9dc5, b = 0x01000193 ^ text.length;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    a = Math.imul(a ^ c, 0x01000193);
    b = Math.imul(b ^ c, 0x01000193) ^ (b >>> 15);
  }
  return (a >>> 0).toString(16).padStart(8, '0') + (b >>> 0).toString(16).padStart(8, '0');
}

// The audio slot a frozen track plays in place of `slot` (its frozen render, looping as the
// slot did and stretched by tempo as a warped audio slot), or null when it has none.
export function frozenSlotOf(frozen, slot) {
  if (!frozen?.slots || !slot) return null;
  const key = frozenSlotKey(slot);
  const s = Object.values(frozen.slots).find((x) => x.key === key);
  if (!s) return null;
  return slotOf({
    kind: 'audio', media: s.media, name: slot.name, seconds: s.len, offset: 0, len: s.len, gain: 1,
    warp: { on: true, bpm: s.bpm }, loop: slot.loop, launch: slot.launch, follow: slot.follow,
  });
}

// The frozen tracks' recordings by lane, as tracksOf gives them (`frozen` of each track), read
// straight from the saved tracks: a sync asks several times, and normalising every track for it
// is most of a sync's time.
export function frozenLanesOf(world, roomId) {
  const room = roomOf(world, roomId);
  const saved = new Map();
  for (const t of Array.isArray(room?.tracks) ? room.tracks : []) {
    if (Number.isInteger(t?.lane) && t.lane >= 0 && t.lane < MAX_TRACKS) saved.set(t.lane, t);
  }
  const out = new Map();
  for (const [lane, t] of [...saved].sort((a, b) => a[0] - b[0])) {
    const f = frozenOf(t.frozen);
    if (f) out.set(lane, f);
  }
  return out;
}

// What a frozen track's recording was made from, as it stands: its sound-making settings
// (instrument, MIDI effects, devices, plug-ins: every track field but those after its fader),
// its clips and their envelopes, its device automation and its Session slots. Positions are
// in beats (`pos`, compared within a thousandth of a beat), so a tempo change, which keeps
// everything on its beat, changes nothing. Map lane → { text, pos } for the frozen lanes.
const AFTER_FADER = new Set(['lane', 'name', 'color', 'gain', 'pan', 'mute', 'solo', 'active', 'sends', 'sendsPre', 'folded', 'output', 'input', 'midiFrom', 'midiTo', 'xfade', 'monitor', 'frozen', 'takeLanes', 'arm', 'automation']);
const afterFaderKey = (k) => /^(gain|pan|mute|send[A-Z])$/.test(k);
// A frozen group's tracks play into its recording through their faders: only what doesn't
// reach the group (their look, sends, arm and monitoring) can change.
const MEMBER_FREE = new Set(['lane', 'name', 'color', 'solo', 'sends', 'sendsPre', 'folded', 'takeLanes', 'arm', 'monitor', 'input', 'xfade', 'extOut', 'frozen']);
const memberFreeKey = (k) => /^send[A-Z]/.test(k);
const MEMBER_LOCKED_SENDS = new Set([...MEMBER_FREE].filter((k) => k !== 'sends' && k !== 'sendsPre'));
export function frozenSources(world, roomId) {
  const out = new Map();
  const frozen = frozenLanesOf(world, roomId);
  if (!frozen.size) return out;
  const room = roomOf(world, roomId);
  const tm = tempoMapOf(room);
  const saved = new Map((Array.isArray(room.tracks) ? room.tracks : []).filter((t) => Number.isInteger(t?.lane)).map((t) => [t.lane, t]));
  const ses = room.session ? sessionOf(room) : null;
  const items = itemsIn(world, roomId).filter((i) => i.kind === 'memo' && i.at != null && !i.binned);
  const outOf = new Map([...saved].map(([l, t]) => [l, laneOrNull(t.output)]));
  // A group's tracks (nested ones too), from the saved tracks.
  const membersOf = (g) => [...saved.keys()].filter((l) => {
    const seen = new Set();
    for (let o = outOf.get(l); o != null && !seen.has(o); o = outOf.get(o)) { if (o === g) return true; seen.add(o); }
    return false;
  }).sort((a, b) => a - b);
  for (const lane of frozen.keys()) {
    const pos = [];
    const beat = (t) => { pos.push(beatAt(tm, num(t, 0))); return 0; };
    const settings = (t, free, freeKey) => [
      Object.keys(t).filter((k) => !free.has(k)).sort().map((k) => [k, t[k]]),
      Object.keys(t.automation || {}).filter((k) => !freeKey(k)).sort()
        .map((k) => [k, Array.isArray(t.automation[k]) ? t.automation[k].map((p) => [beat(p?.[0]), p?.[1], p?.[2] || 0]) : t.automation[k]]),
    ];
    const t = saved.get(lane) || {};
    const [own, auto] = settings(t, AFTER_FADER, afterFaderKey);
    // A frozen group: its tracks, with what reaches it of each, are what it was made from.
    const members = t.group ? membersOf(lane) : [];
    const lanes = new Set([lane, ...members]);
    // A track frozen with it for its sends (frozen.sends) plays them live; any other's are
    // locked (none of its sound is recorded for a return).
    const inner = members.map((l) => {
      const m = saved.get(l) || {};
      return [l, ...(frozenOf(m.frozen)?.sends ? settings(m, MEMBER_FREE, memberFreeKey) : settings(m, MEMBER_LOCKED_SENDS, () => false))];
    });
    const clips = items.filter((i) => lanes.has(Math.max(0, Math.round(num(i.lane, 0))))).sort((a, b) => (a.id < b.id ? -1 : 1)).map((i) => {
      const { at, updated: _u, ...rest } = i;
      // A recording that isn't warped stays in seconds through a tempo change.
      if (warpOf(i).on) beat(at); else pos.push(num(at, 0));
      return rest;
    });
    const midi = (Array.isArray(room.midi) ? room.midi : []).filter((c) => lanes.has(c?.lane)).map((c) => {
      const { at, len, ...rest } = c;
      beat(at);
      beat(num(at, 0) + num(len, 0));
      return rest;
    });
    const slots = [...lanes].map((l) => Object.entries(ses?.slots[l] || {}).sort((a, b) => (a[0] < b[0] ? -1 : 1)).map(([id, s]) => [id, frozenSlotKey(s)]));
    out.set(lane, { frozen: JSON.stringify(frozen.get(lane)), text: JSON.stringify([own, auto, clips, midi, slots, inner]), pos });
  }
  return out;
}

// The first lane frozen both before and after a change, with the same recording, whose
// sources (frozenSources) it changed, or null: an edit the frozen recording would not follow,
// refused (song.change). A change that brings another freeze (a version restored) is not one.
export function frozenEdit(before, after) {
  for (const [lane, a] of before) {
    const b = after.get(lane);
    if (!b || a.frozen !== b.frozen) continue;
    if (a.text !== b.text || a.pos.length !== b.pos.length || a.pos.some((x, i) => Math.abs(x - b.pos[i]) > 1e-3)) return lane;
  }
  return null;
}

// How a frozen recording is warped when the tempo changes (bug 8: Tones' grains put attacks a
// few ms early; Complex, starting afresh on the recording's exact hits, puts them on the frame).
export const FROZEN_WARP_MODE = 'complex';

// Whether a track can be frozen: an audio or instrument track, or a group (its bus: what its
// tracks play through its devices), not frozen already and not inside a frozen group (`tracks`,
// when given, to tell). In the browser (`desktop: false`) not one that plays hardware either
// (playsHardware: it would freeze to silence or dry). freezeRefusal says why not, for the card
// or the toast; canFreeze is whether it says nothing.
export const canFreeze = (t, tracks = null, env = {}) => !freezeRefusal(t, tracks, env);
export function freezeRefusal(t, tracks = null, { desktop = true } = {}) {
  if (!t) return 'There is no track to freeze';
  if (t.frozen) return `${t.name || 'The track'} is frozen already`;
  const above = tracks ? frozenGroupAbove(tracks, t.lane) : null;
  if (above != null) return `${t.name || 'The track'} is inside ${tracks[above]?.name || 'a group'}, which is frozen`;
  const lanes = tracks ? [t.lane, ...groupMembers(tracks, t.lane)] : [t.lane];
  if (!desktop && lanes.some((l) => playsHardware(tracks ? tracks[l] : t))) return HARDWARE_REFUSAL;
  return null;
}

// ---- Hardware in renders (M23 referee bug 2) ----
// A device that hears the audio interface (the engine's live_only) makes a sound that exists only
// while the interface plays: an External Audio Effect or External Instrument, and CV In, CV Clock
// In or CV Utility reading an input. An offline render (the browser's, or an export's engine)
// would leave the hardware out, so the desktop app renders a song with one in real time through
// the interface (ripple_native::export::render_realtime) and the browser refuses.
export const HARDWARE_REFUSAL = 'This track plays hardware: render it in the desktop app';
export const HARDWARE_EXPORT_REFUSAL = 'This song plays hardware: export it in the desktop app';
export function hearsInterface(d) {
  if (!d || d.on === false) return false;
  switch (d.kind) {
    case 'externalFx': case 'externalInstrument': return true;
    case 'cvIn': case 'cvClockIn': return Number(d.input) > 0;
    case 'cvUtility': return Number(d.inA) > 0 || Number(d.inB) > 0;
    default: return false;
  }
}
// Whether a track plays hardware: switched on, not frozen (its recording plays), with such a
// device in its chain or as its instrument.
export function playsHardware(t) {
  if (!t || !isActive(t) || t.frozen) return false;
  return flatDevices(t.devices).some(hearsInterface) || instrumentTargets(t).some((x) => !x.off && x.kind === 'externalInstrument');
}
// Whether a render hears hardware: of `lanes` (tracks, with a group's tracks; RETURN_LANE + r a
// return) or, with none, of the whole mix: every track, the returns and the master. Tracks resting
// in a frozen group make no sound.
export function rendersHardware(room, tracks, lanes = null) {
  const returns = returnsOf(room);
  const ret = (l) => l >= RETURN_LANE && flatDevices(returns[l - RETURN_LANE]?.devices).some(hearsInterface);
  const track = (l) => !!tracks[l] && frozenGroupAbove(tracks, l) == null && playsHardware(tracks[l]);
  if (lanes == null) {
    return tracks.some((t) => t && track(t.lane)) || returns.some((_, r) => ret(RETURN_LANE + r)) || flatDevices(masterOf(room).devices).some(hearsInterface);
  }
  return lanes.some((l) => ret(l) || [l, ...groupMembers(tracks, l)].some(track));
}

// The frozen group a track is inside (the outermost, if several), or null.
export function frozenGroupAbove(tracks, lane) {
  let out = null;
  for (const g of groupsOf(tracks, lane)) if (tracks[g]?.frozen) out = g;
  return out;
}

// A group's tracks, nested groups' included (not the group itself).
export const groupMembers = (tracks, lane) => (tracks[lane]?.group ? withMembers(tracks, [lane]).filter((l) => l !== lane) : []);

// Why a group can't be frozen yet, or null: a frozen group plays its bus's recording in the
// Arrangement, and its tracks rest, so their Session slots could not play.
export function groupFreezeBlock(world, roomId, lane) {
  const tracks = tracksOf(world, roomId);
  if (!tracks[lane]?.group) return null;
  const room = roomOf(world, roomId);
  const slots = room?.session ? sessionOf(room).slots : {};
  const busy = groupMembers(tracks, lane).find((l) => Object.keys(slots[l] || {}).length);
  return busy == null ? null : `${tracks[busy].name} has Session clips: freeze the group's tracks one by one`;
}

// The lanes whose own clips don't play: the frozen tracks' (their recording plays) and the
// tracks of frozen groups (the group's does), from the saved tracks (a sync asks often).
export function frozenAway(world, roomId) {
  const frozen = frozenLanesOf(world, roomId);
  const out = new Set(frozen.keys());
  if (!frozen.size) return out;
  const room = roomOf(world, roomId);
  const saved = (Array.isArray(room?.tracks) ? room.tracks : []).filter((t) => Number.isInteger(t?.lane));
  const outOf = new Map(saved.map((t) => [t.lane, laneOrNull(t.output)]));
  for (const t of saved) {
    const seen = new Set();
    for (let g = outOf.get(t.lane); g != null && !seen.has(g); g = outOf.get(g)) {
      seen.add(g);
      if (frozen.has(g)) { out.add(t.lane); break; }
    }
  }
  return out;
}

// The lanes the engine skips whole (Command::SetTrackActive): deactivated tracks, the tracks of
// a deactivated group, and the tracks of a frozen group (its recording plays for them). They
// make no sound and cost nothing. `except`: a group being frozen, whose tracks play for it.
export function restingLanes(tracks, except = null) {
  const out = new Set();
  for (const t of tracks) {
    if (!isActive(t)) { out.add(t.lane); continue; }
    // A frozen group's track frozen with it for its sends plays them (sendsOnly).
    const plays = sendsOnly(t);
    if (groupsOf(tracks, t.lane).some((g) => g !== except && (!isActive(tracks[g]) || (tracks[g].frozen && !plays)))) out.add(t.lane);
  }
  return out;
}
export const isActive = (t) => t?.active !== false;

// A frozen track as the engine plays it: its recording in place of its clips (the caller
// leaves them out), with no instrument, MIDI effects, devices or plug-ins (bypassed, as Live
// greys them); its fader, pan, sends and routing as they are.
export function frozenTrack(t) {
  if (!t?.frozen) return t;
  return { ...t, instrument: null, plugins: [], devices: [], midiChain: [] };
}

// A track as a freeze renders it: its own sound at unity (√2 at the centre of the equal-power
// pan law is 0 dB), unmuted, on no crossfader side, so the render's tap after its fader is its
// sound before it.
export function freezeRenderTrack(t) {
  return { ...t, gain: Math.SQRT2, pan: 0, mute: false, solo: false, xfade: null };
}

// What a freeze renders: from the song's start to the end of the track's last clip, plus
// `tail` seconds for its devices and instrument to ring out. `clips`: every clip of the song
// (audio and MIDI, with lane, at and len); `lane`: the track's, or a Set (a group's tracks).
// [start, end] seconds, or null with nothing to freeze.
export function freezeSpan(clips, lane, tail = 4) {
  const lanes = lane instanceof Set ? lane : new Set([lane]);
  const own = clips.filter((c) => lanes.has(c.lane));
  if (!own.length) return null;
  const end = Math.max(...own.map((c) => c.at + c.len));
  return [0, end + tail];
}

// Freezes track `lane` with its render `media` (`len` seconds from the song's start). A group:
// `members` { [lane]: recording } are its tracks frozen with it for their sends (frozen.sends);
// unfreezing a group unfreezes those too.
export function setFrozen(world, roomId, lane, frozen, members = {}) {
  const tracks = tracksOf(world, roomId);
  for (const l of groupMembers(tracks, lane)) {
    const f = frozen ? members[l] : null;
    if (f) setTrack(world, roomId, l, { frozen: frozenOf({ ...f, sends: true }) });
    else if (tracks[l]?.frozen?.sends) setTrack(world, roomId, l, { frozen: null });
  }
  return setTrack(world, roomId, lane, { frozen: frozen ? frozenOf(frozen) : null });
}

// Flatten (Live's Flatten): a frozen track's recording becomes its one audio clip (warped by
// beats as it played, when it follows the tempo) and its frozen slots its Session slots; its
// clips go to the bin (recordings) or away (MIDI), its slots that had no frozen recording go,
// and its instrument, MIDI effects, devices and plug-ins are dropped, so it is an audio track
// playing what it played. Returns the new clip (or, Session only, true).
export function flattenTrack(world, roomId, lane, { seconds } = {}) {
  const t = tracksOf(world, roomId)[lane];
  if (!t?.frozen) return null;
  if (t.group) return flattenGroup(world, roomId, lane, { seconds });
  const f = t.frozen;
  for (const c of clipsOf(world, roomId)) if (c.lane === lane) updateItem(world, c.id, { at: null });
  const room = roomOf(world, roomId);
  if (Array.isArray(room.midi)) updateRoom(world, roomId, { midi: room.midi.filter((c) => c.lane !== lane) });
  if (room.session) {
    writeSession(world, roomId, (ses) => {
      const row = ses.slots[lane] || {};
      const next = {};
      for (const [id, x] of Object.entries(row)) {
        const a = frozenSlotOf(f, x);
        if (a) next[id] = a;
      }
      if (Object.keys(next).length) ses.slots[lane] = next;
      else delete ses.slots[lane];
      return true;
    });
  }
  let item = true;
  if (f.media) {
    item = makeItem(world, roomId, {
      kind: 'memo', media: f.media, mime: 'audio/wav', seconds: Math.round((seconds ?? f.len) * 1000) / 1000,
      takeName: 'Take 1', text: `${t.name} (flattened)`, at: f.at, lane,
    });
    if (f.warp) setWarp(world, item.id, { on: true, mode: FROZEN_WARP_MODE, bpm: f.warp.bpm, markers: f.warp.markers });
  }
  setTrack(world, roomId, lane, { frozen: null, instrument: null, instrumentKind: 'synth', plugins: [], devices: [], midiChain: [] });
  return f.media ? itemOf(world, item.id) : item;
}

// Flatten for a frozen group (Live's Bounce Group in Place): its tracks are deleted (their
// recordings go to the bin, deleteTracks) and the group becomes an audio track playing its
// bus's recording as its one clip, its devices dropped (they are in the recording); its fader,
// pan, sends and routing stay. Returns the new clip, or null.
function flattenGroup(world, roomId, lane, { seconds } = {}) {
  const tracks = tracksOf(world, roomId);
  const t = tracks[lane];
  const f = t.frozen;
  if (!f.media) return null;
  const members = groupMembers(tracks, lane);
  deleteTracks(world, roomId, members);
  const at = lane - members.filter((l) => l < lane).length;
  setTrack(world, roomId, at, { frozen: null, group: false, folded: false, instrument: null, instrumentKind: 'synth', plugins: [], devices: [], midiChain: [] });
  const item = makeItem(world, roomId, {
    kind: 'memo', media: f.media, mime: 'audio/wav', seconds: Math.round((seconds ?? f.len) * 1000) / 1000,
    takeName: 'Take 1', text: `${t.name} (flattened)`, at: f.at, lane: at,
  });
  if (f.warp) setWarp(world, item.id, { on: true, mode: FROZEN_WARP_MODE, bpm: f.warp.bpm, markers: f.warp.markers });
  return itemOf(world, item.id);
}

// The interface's stereo pairs past 1/2 a track, a return or the cue can play to (the engine's
// EXT_PAIRS): pair k is outputs 2k+1 and 2k+2.
export const EXT_PAIRS = 8;
export const extOutOf = (v) => (Number.isInteger(v) && v >= 1 && v <= EXT_PAIRS ? v : 0);
// A pair's name, as Live's Audio To shows it: "Ext. Out 3/4" (0: the master).
export const extOutName = (k) => (k ? `Ext. Out ${2 * k + 1}/${2 * k + 2}` : 'Master');
// The pairs an interface of `channels` outputs has past 1/2.
export const extPairsOf = (channels) => Math.max(0, Math.min(EXT_PAIRS, Math.floor((Number(channels) || 2) / 2) - 1));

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
    // Runs in the app even while plug-ins run in sandboxes (its own opt-out; absent: sandboxed).
    ...(p.inApp === true ? { inApp: true } : {}),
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
  const t = normTrackFields(saved, lane);
  // The devices (devices[], or read from the per-kind fields of songs from before), and those
  // fields again from them.
  t.devices = devicesOf(saved, { midi: !!t.instrument && !t.group, plugins: t.plugins });
  Object.assign(t, legacyOf(t.devices, saved, false));
  instrumentFix(t);
  t.automation = migrateAutomation(t.automation, t.devices);
  return syncSidechains(t);
}

function normTrackFields(saved, lane) {
  return {
    lane,
    name: typeof saved?.name === 'string' && saved.name.trim() ? saved.name.trim().slice(0, 60) : `Track ${lane + 1}`,
    color: saved?.color || TRACK_COLORS[lane % TRACK_COLORS.length],
    gain: clamp(num(saved?.gain, 1), 0, 4),
    pan: clamp(num(saved?.pan, 0), -1, 1),
    mute: !!saved?.mute,
    solo: !!saved?.solo,
    active: saved?.active !== false,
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
    // Ext. Out: a track that would feed the master plays to the interface's pair `extOut`
    // instead (1: outputs 3/4, ...; 0: the master). The desktop app only.
    extOut: extOutOf(saved?.extOut),
    // compPre/gatePre: it listens before the source's fader and mute (a muted ghost kick keys).
    // compAlso/gateAlso: more tracks the same sidechain listens to, summed (up to two).
    sidechain: {
      comp: laneOrNull(saved?.sidechain?.comp), gate: laneOrNull(saved?.sidechain?.gate),
      compPre: !!saved?.sidechain?.compPre, gatePre: !!saved?.sidechain?.gatePre,
      compAlso: alsoOf(saved?.sidechain?.compAlso), gateAlso: alsoOf(saved?.sidechain?.gateAlso),
    },
    // Audio From: what it records and monitors in place of the audio input (another track, a
    // return, or 'master' for resampling) and where on it (Pre FX, Post FX, Post Mixer).
    input: inputOf(saved?.input),
    // MIDI From: a track whose notes it plays too, while armed; MIDI To: where its notes go
    // in place of its own instrument.
    midiFrom: laneOrNull(saved?.midiFrom),
    midiTo: laneOrNull(saved?.midiTo),
    // Its side of the crossfader: null, 'A' or 'B'.
    xfade: XFADE_SIDES.includes(saved?.xfade) ? saved.xfade : null,
    monitor: MONITOR_MODES.includes(saved?.monitor) ? saved.monitor : 'auto',
    instrument: saved?.instrument ? synthOf(saved.instrument) : null,
    instrumentKind: INSTRUMENT_KINDS.includes(saved?.instrumentKind) ? saved.instrumentKind : 'synth',
    sampler: samplerOf(saved?.sampler),
    drums: drumsOf(saved?.drums),
    wavetable: wavetableOf(saved?.wavetable),
    drift: driftOf(saved?.drift),
    fm: fmOf(saved?.fm),
    // Every registered instrument's settings (Analog, Electric, the Granulator, ...).
    ...Object.fromEntries(SYNTH3.map((i) => [i.field, i.of(saved?.[i.field])])),
    plugins: pluginsOf(saved?.plugins),
    automation: automationOf(saved?.automation),
    takeLanes: !!saved?.takeLanes,
    frozen: frozenOf(saved?.frozen),
    midiChain: midiChainOf(saved?.midiChain),
    ...Object.fromEntries(MIDI_FX.map((d) => [d.key, MIDI_FX_SETTINGS[d.key](saved?.[d.key])])),
    // Track Delay (M29, as Live's mixer has it): ms, later (+) or earlier (-); 0 isn't stored.
    trackDelay: trackDelayOf(saved?.trackDelay),
  };
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const laneOrNull = (v) => (Number.isInteger(v) && v >= 0 && v < MAX_TRACKS ? v : null);

// ---- Routing: Audio From and To, MIDI From and To, the crossfader ----

// The taps a track can be heard at, as Live names them (the engine's codes are their indices).
export const TAPS = [['pre', 'Pre FX'], ['post', 'Post FX'], ['mixer', 'Post Mixer']];
export const XFADE_SIDES = ['A', 'B'];
// Live's Monitor switch, as the engine names its modes (Monitor::In, Auto, Off).
export const MONITOR_MODES = ['in', 'auto', 'off'];
export const MONITOR_NAMES = { in: 'In', auto: 'Auto', off: 'Off' };
// The master in the engine's commands (ripple_engine::MASTER_TRACK): its free chain, and as
// an Audio From (resampling). The page names it MASTER_LANE.
export const MASTER_TRACK = MASTER_LANE;
const alsoOf = (v) => (Array.isArray(v) ? v.map(laneOrNull).filter((l) => l != null).slice(0, 2) : []);
export function inputOf(x) {
  // 'link': Link Audio's channel in the desktop app (an input of its own, not a track).
  const from = x?.from === 'master' || x?.from === 'link' ? x.from : laneOrNull(x?.from) ?? (isReturnLane(x?.from) ? x.from : null);
  const out = { from, tap: TAPS.some(([k]) => k === x?.tap) ? x.tap : 'mixer' };
  // W1: from a track, one of its instrument plug-in's extra outputs in place of the track
  // (0: outs 3-4, as the plug-in lists them; ripple_engine::PLUGIN_OUTS of them).
  if (laneOrNull(from) != null && Number.isInteger(x?.out) && x.out >= 0 && x.out < PLUGIN_OUTS) out.out = x.out;
  return out;
}
// How many extra outputs of one plug-in other tracks can hear (ripple_engine::PLUGIN_OUTS).
export const PLUGIN_OUTS = 15;
// A plug-in's extra output's name for the Audio From menus: "Kontakt 3-4" (its label, as the
// desktop app gives it, or worked out from its number when the plug-in hasn't said).
export const plugOutName = (name, outs, k) => `${name || 'Plug-in'} ${outs?.[k]?.label || `${3 + 2 * k}-${4 + 2 * k}`}`;
// What the engine takes for a track's Audio From: [lane (-1 none), tap code].
export function audioFromLane(input) {
  if (input?.from == null || input.from === 'link') return [-1, 2];
  const lane = input.from === 'master' ? MASTER_TRACK : input.from;
  return [lane, Math.max(0, TAPS.findIndex(([k]) => k === input.tap))];
}
// Every sidechain source of a track's compressor or gate ('comp', 'gate'), first one first: the
// track-level field, which is the first device of that kind's (what older readers know).
export const keysOf = (t, k) => [t.sidechain?.[k], ...(t.sidechain?.[`${k}Also`] || [])].filter((l) => l != null);

// ---- Sidechains: each compressor and gate device has its own ----

// A device's sidechain, `sidechain: { from: [lanes], pre }` on a compressor or gate in devices[]:
// up to KEY_SOURCES tracks, summed, heard after their faders, or before them with `pre`. The
// track-level `sidechain` (comp, compAlso, compPre, and the gate's) is still written, from the
// first compressor and the first gate at the top of the chain, and read into them when they
// have none of their own (songs from before).
export const SIDECHAIN_KINDS = ['comp', 'gate'];
// The devices that can have a sidechain of their own: the compressor and gate (their key), the
// Vocoder (its external carrier) and any registered device whose kind says `keyed` (the
// Transient Shaper). Each that listens takes one of its track's SIDECHAINS.
// A VST3 effect's entry (`plugin`) too (W1): its sidechain feeds the plug-in's sidechain input.
export const KEYED_KINDS = [...SIDECHAIN_KINDS, 'vocoder', 'plugin', ...Object.keys(DEVICE_MODULES).filter((k) => DEVICE_MODULES[k].kind?.keyed)];
// Whether a device listens to its sidechain now: a Vocoder only while its carrier is 'external'.
const listens = (d) => KEYED_KINDS.includes(d.kind) && (d.kind !== 'vocoder' || d.carrier === 'external');
// How many tracks one sidechain hears, and how many devices of one track can be keyed
// (ripple_engine::routing::KEY_SOURCES and SIDECHAINS).
export const KEY_SOURCES = 3;
export const SIDECHAINS = 4;
export function sidechainOf(x) {
  const from = (Array.isArray(x?.from) ? x.from : []).map(laneOrNull).filter((l, i, a) => l != null && a.indexOf(l) === i);
  return { from: from.slice(0, KEY_SOURCES), pre: !!x?.pre };
}
// The compressors, gates and Vocoders of a track that listen to other tracks, in chain order
// (racks' too), each with its engine sidechain (0..SIDECHAINS; the ones past that hear
// themselves, or a Vocoder its noise).
export function sidechainsOf(devices) {
  return keyableDevices(devices || []).filter((d) => listens(d) && d.sidechain?.from?.length).slice(0, SIDECHAINS);
}
// Every track a track's sidechains listen to (any device's, and the track-level field's).
export const allKeysOf = (t) => [...new Set([...keysOf(t, 'comp'), ...keysOf(t, 'gate'), ...keyableDevices(t.devices || []).filter(listens).flatMap((d) => d.sidechain?.from || [])])];
// The track-level field as the first compressor's and gate's sidechain; a device without one
// of its own takes the field's (a song from before devices had them). Changes `t` in place.
function syncSidechains(t) {
  const sc = t.sidechain;
  for (const k of SIDECHAIN_KINDS) {
    const d = t.devices.find((x) => x.kind === k);
    if (!d) continue;
    if (!d.sidechain) d.sidechain = sidechainOf({ from: keysOf(t, k), pre: sc[`${k}Pre`] });
    sc[k] = d.sidechain.from[0] ?? null;
    sc[`${k}Also`] = d.sidechain.from.slice(1);
    sc[`${k}Pre`] = d.sidechain.pre;
  }
  return t;
}
// Changes in the track-level form ({ comp, compAlso, compPre, ... }, merged into `sc`) as changes
// to the first compressor's and gate's sidechains.
function legacySidechain(devices, sc, changes) {
  let out = devices;
  for (const k of SIDECHAIN_KINDS) {
    if (![k, `${k}Also`, `${k}Pre`].some((f) => f in changes)) continue;
    const i = out.findIndex((d) => d.kind === k);
    if (i < 0) continue;
    const next = sidechainOf({ from: [sc[k], ...(sc[`${k}Also`] || [])], pre: sc[`${k}Pre`] });
    out = out.map((d, j) => (j === i ? { ...d, sidechain: next } : d));
  }
  return out;
}
// What holds a track's sidechain sources, for checking routes: each keyed device's sidechain,
// and the track-level field of a kind it has no device of. { get, set(lanes) }.
function sidechainHolders(t) {
  const out = keyableDevices(t.devices || []).filter((d) => KEYED_KINDS.includes(d.kind) && d.sidechain).map((d) => ({
    get: () => d.sidechain.from,
    set: (v) => { d.sidechain = { ...d.sidechain, from: v }; },
  }));
  for (const k of SIDECHAIN_KINDS) {
    if ((t.devices || []).some((d) => d.kind === k)) continue;
    out.push({
      get: () => keysOf(t, k),
      set: (v) => { t.sidechain[k] = v[0] ?? null; t.sidechain[`${k}Also`] = v.slice(1); },
    });
  }
  return out;
}

// The engine's routing message for a track (song.js, the export): `keys` the sources of each of
// its sidechains (SIDECHAINS × KEY_SOURCES lanes, -1 none) and `keyTaps` where each listens
// (1 post FX, before the fader: `pre`; 2 post mixer); the devices name their sidechain in their
// numbers (deviceFloats).
export function routeOf(t) {
  const [from, tap] = audioFromLane(t.input);
  const used = sidechainsOf(t.devices);
  const keys = Array.from({ length: SIDECHAINS }, (_, i) => Array.from({ length: KEY_SOURCES }, (_, j) => used[i]?.sidechain.from[j] ?? -1));
  return {
    from, tap, out: t.input?.out ?? -1, midiFrom: t.midiFrom ?? -1, midiTo: t.midiTo ?? -1,
    side: t.xfade === 'A' ? 1 : t.xfade === 'B' ? 2 : 0,
    keys, keyTaps: keys.map((_, i) => (used[i]?.sidechain.pre ? 1 : 2)),
  };
}

// Routes that can't be: a track sending into something that isn't a group, or round in a loop,
// goes to the master; a sidechain from itself or a track that isn't there listens to itself.
function fixRoutes(tracks) {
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

// Whether a track could take these route changes ({ output } or { sidechain: { comp } }) without
// a loop.
export function canRoute(tracks, lane, changes) {
  const next = tracks.map((t) => (t.lane === lane ? { ...t, ...changes, sidechain: { ...t.sidechain, ...changes.sidechain }, input: { ...t.input, ...changes.input } } : t));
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
  if (isMasterLane(lane)) return roomOf(world, roomId) ? masterTrack(roomOf(world, roomId)) : null;
  return tracksOf(world, roomId)[lane] || null;
}

// Every track the song shows: at least MIN_TRACKS, and enough for every lane in use.
export function tracksOf(world, roomId) {
  const room = roomOf(world, roomId);
  if (!room) return [];
  const saved = new Map((Array.isArray(room.tracks) ? room.tracks : []).filter((t) => Number.isInteger(t?.lane)).map((t) => [t.lane, t]));
  // The MIDI clips' lanes as normMidi reads them (without normalising every clip's notes).
  const midiLanes = (Array.isArray(room.midi) ? room.midi : []).filter((c) => c?.id).map((c) => clamp(Math.round(num(c.lane, 0)), 0, MAX_TRACKS - 1));
  const used = [...itemsIn(world, roomId).filter((i) => i.kind === 'memo' && i.at != null).map((i) => i.lane || 0), ...midiLanes, ...sessionLanes(room)];
  let count = MIN_TRACKS;
  for (const l of used) if (l + 1 > count) count = l + 1;
  for (const l of saved.keys()) if (l + 1 > count) count = l + 1;
  count = clamp(count, MIN_TRACKS, MAX_TRACKS);
  const views = Array.from({ length: count }, (_, lane) => normCached(saved.get(lane), lane));
  // The same kept tracks as last time: the same routes fixed (fixRoutes walks every route of
  // every track); copies of what it made are handed out.
  const last = fixedKept.get(room);
  if (last && last.views.length === views.length && last.views.every((v, i) => v === views[i])) return last.fixed.map(handedOut);
  const fixed = withUids(fixRoutes(views.map(workingTrack)));
  // Its devices are frozen and shared from here on (fixRoutes was the last to change them).
  for (const t of fixed) if (!Object.isFrozen(t.devices)) { for (const d of t.devices) Object.freeze(d); Object.freeze(t.devices); }
  fixedKept.set(room, { views, fixed: fixed.map(handedOut) });
  return fixed;
}
const fixedKept = new WeakMap(); // room → { views, fixed } of the last tracksOf

// The tracks with song-unique device uids (uidsFix). A track whose uids it fills is handed out
// with a kept stand-in of its own for those uids, so a sync that skips an unchanged track
// (song.js) still sends the new keys; the same uids give the same stand-in.
const uidKept = new WeakMap(); // kept track → Map(uids → stand-in)
const uidKeyed = (d) => /^(cv|external)/.test(d.kind) || d.kind === 'midiMonitor';
function withUids(tracks) {
  const lists = uidsFix(tracks.map((t) => ({ prefix: `t${t.lane}.`, devices: t.devices })));
  return tracks.map((t, i) => {
    if (lists[i] === t.devices) return t;
    const out = { ...t, devices: lists[i] };
    const kept = t[KEPT] || t;
    // By the uids as filled in, but for the lane they were filled in on (`t<lane>.`): a track
    // renumbered as it is (song.js relaneNow) keeps its stand-in, so a sync skips it. Not where
    // a device keys what the engine gets by its uid (CV devices, the MIDI Monitor, External
    // devices: their board slots and meters).
    const flat = flatDevices(lists[i]);
    const prefix = `t${t.lane}.`;
    const sig = flat.some(uidKeyed) ? flat.map((d) => d.uid).join(',') : flat.map((d) => (d.uid?.startsWith(prefix) ? d.uid.slice(prefix.length) : d.uid)).join(',');
    let byUids = uidKept.get(kept);
    if (!byUids) uidKept.set(kept, (byUids = new Map()));
    if (!byUids.has(sig)) { if (byUids.size > 8) byUids.clear(); byUids.set(sig, Object.freeze({})); }
    Object.defineProperty(out, KEPT, { value: byUids.get(sig) });
    return out;
  });
}

// Normalising a track is most of tracksOf's time (a tenth of a millisecond each: every device's
// defaults), so each saved track's is kept, by its text without its lane, name and colour
// (by text, not by object: undo brings back equal ones as new objects, a change may alter one
// in place, and inserting or moving a track renumbers and names the rest). The lane, name and
// colour are laid over the kept one. The kept ones are frozen, so nothing changes one by
// accident; tracksOf hands out copies of the parts its routing fix changes (workingTrack).
// The most recently used are kept, a full song's (MAX_TRACKS) and a few more at most: each is
// some 30 kB (every device's defaults), and every value a fader passes through as it is
// dragged makes one, so a long session must not keep thousands (M24 W6: the soak's heap grew
// by 1 MB a minute, towards 120 MB, when 4096 were kept).
const NORM_KEEP = MAX_TRACKS + 64;
// Each one's lane, name and colour laid over it (a shallow copy each, small): a few thousand.
const LAID_KEEP = 4096;
const normByText = new Map(); // saved track's JSON without lane, name and colour → { base on lane 0, laid: lane|name|colour → track }
function deepFreeze(o) {
  if (o && typeof o === 'object' && !Object.isFrozen(o)) {
    Object.freeze(o);
    for (const v of Object.values(o)) deepFreeze(v);
  }
  return o;
}
// A saved track's text without its lane, name and colour: field by field, each object's text
// kept while it is the same object (renumbering copies a track's top level and keeps its
// settings' objects, so a 500-track shift writes out almost nothing again). Saved songs are
// changed by making new objects (setTrack, remapLanes), never inside one already saved.
const textOf = new WeakMap();
function valueText(v) {
  if (!v || typeof v !== 'object') return JSON.stringify(v) ?? '';
  let s = textOf.get(v);
  if (s === undefined) textOf.set(v, (s = JSON.stringify(v)));
  return s;
}
function savedKey(saved) {
  let key = '';
  for (const k in saved) {
    if (k === 'lane' || k === 'name' || k === 'color' || !Object.hasOwn(saved, k) || saved[k] === undefined) continue;
    key += `${JSON.stringify(k)}:${valueText(saved[k])},`;
  }
  return key;
}
function normCached(saved, lane) {
  const real = saved && typeof saved === 'object';
  const key = real ? `{${savedKey(saved)}` : '';
  let kept = normByText.get(key);
  if (kept) {
    // Used now: it goes last, so the oldest unused go first.
    normByText.delete(key);
    normByText.set(key, kept);
  } else {
    if (normByText.size >= NORM_KEEP) normByText.delete(normByText.keys().next().value);
    let rest = saved;
    if (real) { const { lane: _, name: _n, color: _c, ...others } = saved; rest = { ...others, lane: 0 }; }
    kept = { base: deepFreeze(normTrack(rest, 0)), laid: new Map() };
    normByText.set(key, kept);
  }
  const named = typeof saved?.name === 'string' && saved.name.trim();
  const name = named ? named.slice(0, 60) : `Track ${lane + 1}`;
  const color = (real && saved.color) || TRACK_COLORS[lane % TRACK_COLORS.length];
  // The same one each time for the same lane, name and colour (tracksOf knows nothing changed).
  const at = `${lane}|${name}|${color}`;
  let t = kept.laid.get(at);
  if (!t) {
    if (kept.laid.size >= LAID_KEEP) kept.laid.clear();
    t = { ...kept.base, lane, name, color };
    // What it was made from is the kept settings themselves, whatever its lane, name and
    // colour (keptOf): a track renumbered or renamed is the same to the engine (song.js).
    Object.defineProperty(t, KEPT, { value: kept.base });
    Object.freeze(t);
    kept.laid.set(at, t);
  }
  return t;
}
// A normalised track to hand out: its own top level, sidechain, input and sidechained devices
// (fixRoutes and syncSidechains set those), sharing the rest.
function workingTrack(t) {
  const out = { ...t, sidechain: { ...t.sidechain }, input: { ...t.input } };
  if (hasSidechained(t)) out.devices = mapDevices(t.devices, (d) => (d.sidechain ? { ...d } : d));
  // The kept track it was made from, not copied along by a spread (a track made over from it
  // is another): the same one means the same saved settings (song.js syncs only what changed).
  Object.defineProperty(out, KEPT, { value: t[KEPT] || t });
  return out;
}
// Whether any of a track's devices listens to a sidechain (asked of each, every tracksOf).
const sidechainedOf = new WeakMap();
function hasSidechained(t) {
  const k = t.devices; // shared by the kept tracks made from one saved text
  let v = sidechainedOf.get(k);
  if (v === undefined) sidechainedOf.set(k, (v = keyableDevices(k).some((d) => d.sidechain)));
  return v;
}
// A fixed track to hand out again: its own top level, sidechain and input; the devices (frozen)
// shared.
function handedOut(t) {
  const out = { ...t, sidechain: { ...t.sidechain }, input: { ...t.input } };
  Object.defineProperty(out, KEPT, { value: t[KEPT] || t });
  return out;
}
// tracksOf's tracks' kept normalised track (keptOf), while unchanged the same object.
const KEPT = Symbol('kept');
export const keptOf = (t) => t?.[KEPT] || null;
// A track as the engine plays it switched off (`active: false`), keeping what it was made from
// (keptOf), so a sync still knows it unchanged; switched on, the track itself.
export function engineActive(t, active) {
  if (active || !t) return t;
  const out = { ...t, active: false };
  if (t[KEPT]) Object.defineProperty(out, KEPT, { value: t[KEPT] });
  return out;
}

// Changes one track's settings; only what differs from the defaults is stored.
export function setTrack(world, roomId, lane, changes) {
  if (isReturnLane(lane)) return setReturn(world, roomId, lane - RETURN_LANE, changes);
  if (isMasterLane(lane)) return setMaster(world, roomId, changes) && masterTrack(roomOf(world, roomId));
  const room = roomOf(world, roomId);
  if (!room || !Number.isInteger(lane) || lane < 0 || lane >= MAX_TRACKS) return null;
  const list = Array.isArray(room.tracks) ? room.tracks.filter((t) => t?.lane !== lane) : [];
  const current = (Array.isArray(room.tracks) ? room.tracks : []).find((t) => t?.lane === lane) || {};
  const merged = { ...current, ...changes };
  // EQ and compressor changes are merged into the settings already there.
  const now = normCached(current, lane); // read only (kept, frozen)
  if (changes.eq) merged.eq = { ...now.eq, ...changes.eq };
  for (const k of ['comp', 'saturator', 'gate', 'utility', ...EFFECT_KEYS]) if (changes[k]) merged[k] = { ...now[k], ...changes[k] };
  if (changes.instrument) merged.instrument = { ...(now.instrument || {}), ...changes.instrument };
  // Each instrument's settings (but the synth's and the Drum Rack's), its nested ones merged too.
  for (const i of Object.values(INSTRUMENTS)) if (i.field !== 'instrument' && !i.rack && changes[i.field]) merged[i.field] = mergeDeep(i, now[i.field], changes[i.field]);
  if (changes.sidechain) merged.sidechain = { ...now.sidechain, ...changes.sidechain };
  if (changes.input) merged.input = { ...now.input, ...changes.input };
  for (const d of MIDI_FX) if (changes[d.key]) merged[d.key] = { ...now[d.key], ...changes[d.key] };
  merged.devices = changes.devices || legacyChanges(now, changes, merged, false);
  if (changes.sidechain && !changes.devices) merged.devices = legacySidechain(merged.devices, merged.sidechain, changes.sidechain);
  const next = normTrack(merged, lane);
  const base = normCached(null, lane);
  const stored = { lane };
  for (const k of ['name', 'color', 'gain', 'pan', 'mute', 'solo', 'active', 'sends', 'sendsPre', 'eq', 'comp', 'saturator', 'gate', 'utility', ...EFFECT_KEYS, 'chain', 'group', 'folded', 'output', 'extOut', 'sidechain', 'input', 'midiFrom', 'midiTo', 'xfade', 'monitor', 'instrument', 'instrumentKind', ...INSTRUMENT_FIELDS, 'plugins', 'automation', 'takeLanes', 'frozen', 'midiChain', ...MIDI_FX.map((d) => d.key), 'devices', 'trackDelay']) if (!same(next[k], base[k])) stored[k] = next[k];
  if (Object.keys(stored).length > 1) list.push(stored);
  list.sort((a, b) => a.lane - b.lane);
  updateRoom(world, roomId, { tracks: list });
  return next;
}

// ---- Group tracks ----

// Shifts every lane at or past `at` by `by` (+1 makes room for a track there, -1 closes the gap
// a removed track leaves): clips, MIDI clips, track settings, and routes that name lanes.
function shiftLanes(world, roomId, at, by) {
  const gone = by < 0 ? at + by : null;
  remapLanes(world, roomId, (l) => (l === gone ? null : l >= at ? l + by : l));
}

// Renumbers the tracks: `to(lane)` is each old lane's new one, or null for a track taken away
// (its clips and slots must be gone already: what is left on it lands nowhere). Everything that
// names a lane follows: clips, MIDI clips, track settings, routes (Audio To, sidechains, Audio
// and MIDI From/To, on tracks, returns and the master), MIDI mappings and Session slots.
// One pass over each list, so a 500-track song renumbers in a millisecond or two.
function remapLanes(world, roomId, to) {
  const room = roomOf(world, roomId);
  noteRelane(world, roomId, to);
  const move = (l) => (Number.isInteger(l) && l >= 0 && l < RETURN_LANE ? to(l) : l);
  const moveList = (v) => v.map(move).filter((l) => l != null);
  for (const i of itemsIn(world, roomId)) {
    if (!Number.isInteger(i.lane)) continue;
    const l = move(i.lane);
    if (l != null && l !== i.lane) updateItem(world, i.id, { lane: l });
  }
  const midi = Array.isArray(room.midi) ? room.midi.map((c) => { const l = c ? move(c.lane) : null; return c && l != null && l !== c.lane ? { ...c, lane: l } : c; }) : room.midi;
  // A track or return with its routes renumbered: what didn't change stays the same object
  // (normCached knows it by that), and a track with nothing to renumber is itself.
  const sameList = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);
  const routes = (t) => {
    const n = { ...t };
    let changed = false;
    const set = (k, v) => { if (n[k] !== v) { n[k] = v; changed = true; } };
    if ('output' in t) set('output', move(t.output) ?? null);
    if (t.sidechain) {
      const sc = { ...t.sidechain, comp: move(t.sidechain.comp) ?? null, gate: move(t.sidechain.gate) ?? null };
      for (const k of ['compAlso', 'gateAlso']) if (Array.isArray(t.sidechain[k])) { const l = moveList(t.sidechain[k]); sc[k] = sameList(l, t.sidechain[k]) ? t.sidechain[k] : l; }
      if (Object.keys(sc).some((k) => sc[k] !== t.sidechain[k])) set('sidechain', sc);
    }
    if (Number.isInteger(t.input?.from)) { const from = move(t.input.from) ?? null; if (from !== t.input.from) set('input', { ...t.input, from }); }
    for (const k of ['midiFrom', 'midiTo']) if (k in t) set(k, move(t[k]) ?? null);
    if (Array.isArray(t.devices) && keyableDevices(t.devices).some((d) => Array.isArray(d.sidechain?.from))) {
      set('devices', mapDevices(t.devices, (d) => (Array.isArray(d.sidechain?.from) ? { ...d, sidechain: { ...d.sidechain, from: moveList(d.sidechain.from) } } : d)));
    }
    if (!changed) return t;
    return n;
  };
  const tracks = [];
  for (const t of Array.isArray(room.tracks) ? room.tracks : []) {
    const lane = Number.isInteger(t?.lane) ? move(t.lane) : t?.lane;
    if (lane == null) continue;
    const r = routes(t);
    tracks.push(r === t && lane === t?.lane ? t : { ...r, lane });
  }
  tracks.sort((x, y) => x.lane - y.lane);
  const changes = { tracks, ...(midi ? { midi } : {}) };
  if (Array.isArray(room.returns)) changes.returns = room.returns.map((r) => (r && typeof r === 'object' ? routes(r) : r));
  if (room.master && typeof room.master === 'object' && Array.isArray(room.master.devices)) changes.master = routes(room.master);
  updateRoom(world, roomId, changes);
  if (Array.isArray(room.midiMap)) {
    // Mappings follow their tracks; a removed track's go with it.
    const midiMap = midiMapOf(room).flatMap((m) => {
      const t = targetParts(m.target);
      if (t?.lane == null || isReturnLane(t.lane) || isMasterLane(t.lane)) return [m];
      const l = move(t.lane);
      if (l == null || l < 0 || l >= MAX_TRACKS) return [];
      const rest = m.target.split(':').slice(2).join(':');
      return [{ ...m, target: `${m.target.split(':')[0]}:${l}:${rest}` }];
    });
    updateRoom(world, roomId, { midiMap });
  }
  if (room.session?.slots) {
    const ses = sessionOf(room);
    const slots = {};
    for (const [lane, row] of Object.entries(ses.slots)) {
      const l = isReturnLane(Number(lane)) ? Number(lane) : move(Number(lane));
      if (l != null && slotLane(l)) slots[l] = row;
    }
    updateRoom(world, roomId, { session: { ...ses, slots } });
  }
}

// Renumberings as they happen (M25 referee), for the page to move what the engine holds per
// lane in one step instead of sending every renumbered track again (song.js relaneNow). Kept
// per world, never saved; takeRelanes hands them out and forgets them.
const relanesOf = new WeakMap(); // world → [{ roomId, n, map: Int32Array (old lane → new, -1 gone) }]
const RELANES_KEPT = 64;
function noteRelane(world, roomId, to) {
  let list = relanesOf.get(world);
  if (!list) relanesOf.set(world, (list = []));
  if (list.length >= RELANES_KEPT) { list.length = 0; list.push(null); return; } // too many: unknown
  const n = trackCount(world, roomId);
  const map = new Int32Array(n);
  for (let l = 0; l < n; l++) { const t = to(l); map[l] = Number.isInteger(t) && t >= 0 && t < MAX_TRACKS ? t : -1; }
  list.push({ roomId, n, map });
}
// The renumberings noted on `world` since last asked (null in the list: some were lost).
export function takeRelanes(world) {
  const list = relanesOf.get(world) || [];
  relanesOf.delete(world);
  return list;
}
// The renumberings `moves` (takeRelanes, one room's, in order) as one permutation of lanes
// 0..D-1 (old lane → new), D the larger of the track counts before and after (`after`): every
// track that stays goes where they put it; the lanes taken away, and those past the song,
// fill the lanes no track came to (new tracks), in order. Null if it can't be made (none, a
// lost one, another room's, or two tracks landing on one lane).
export function relaneTable(moves, roomId, after) {
  if (!moves.length || moves.some((m) => !m || m.roomId !== roomId)) return null;
  const before = moves[0].n;
  const D = Math.max(before, after);
  if (D > MAX_TRACKS) return null;
  const cur = Int32Array.from({ length: D }, (_, l) => (l < before ? l : -1));
  for (const m of moves) for (let l = 0; l < D; l++) if (cur[l] >= 0) cur[l] = cur[l] < m.n ? m.map[cur[l]] : -1;
  const hit = new Uint8Array(D);
  for (let l = 0; l < D; l++) {
    if (cur[l] < 0) continue;
    if (cur[l] >= D || hit[cur[l]]) return null;
    hit[cur[l]] = 1;
  }
  const free = [];
  for (let l = 0; l < D; l++) if (!hit[l]) free.push(l);
  let k = 0;
  const to = new Array(D);
  for (let l = 0; l < D; l++) to[l] = cur[l] >= 0 ? cur[l] : free[k++];
  return to.every((t, l) => t === l) ? null : to;
}
// A table's inverse (relaneTable's: new lane → old).
export function relaneInverse(to) {
  const back = new Array(to.length);
  to.forEach((t, l) => { back[t] = l; });
  return back;
}

// ---- Inserting, moving and deleting tracks (Ctrl+T, Ctrl+Shift+Alt+T, Alt+Up/Down, Ctrl+Delete) ----

// How many tracks the song has (tracksOf's count) without normalising them.
export function trackCount(world, roomId) {
  const room = roomOf(world, roomId);
  if (!room) return 0;
  let n = MIN_TRACKS;
  for (const t of Array.isArray(room.tracks) ? room.tracks : []) if (Number.isInteger(t?.lane) && t.lane < MAX_TRACKS) n = Math.max(n, t.lane + 1);
  for (const i of itemsIn(world, roomId)) if (i.kind === 'memo' && i.at != null) n = Math.max(n, (i.lane || 0) + 1);
  for (const c of Array.isArray(room.midi) ? room.midi : []) if (c?.id) n = Math.max(n, clamp(Math.round(num(c.lane, 0)), 0, MAX_TRACKS - 1) + 1);
  for (const l of sessionLanes(room)) n = Math.max(n, l + 1);
  return Math.min(n, MAX_TRACKS);
}

// The group a new or moved track at `lane` lands in, from the track above it: a group (open)
// takes it in; a track in a group, that group.
function groupAbove(tracks, lane) {
  const above = tracks[lane - 1];
  if (!above) return null;
  return above.group && !above.folded ? above.lane : above.output ?? null;
}

// Inserts a track at `lane` (Live's Insert Audio/MIDI Track: after the selected one), moving
// the ones from there down. `midi`: an instrument track (the built-in synth). It joins the group
// the track above it is in. Returns its lane, or null at MAX_TRACKS.
// `group` (a lane, or null for none) puts it in that group instead.
// Tracks keep their look when renumbered: a name or colour that came from the lane number
// (Track 3, the third colour) is written down for each of `lanes` before they move.
function keepLooks(world, roomId, lanes) {
  const room = roomOf(world, roomId);
  const list = Array.isArray(room.tracks) ? room.tracks.slice() : [];
  const at = new Map(list.map((t, i) => [t?.lane, i]));
  let changed = false;
  for (const l of lanes) {
    const i = at.get(l);
    const t = i == null ? { lane: l } : list[i];
    const name = typeof t.name === 'string' && t.name.trim() ? null : `Track ${l + 1}`;
    const color = t.color ? null : TRACK_COLORS[l % TRACK_COLORS.length];
    if (!name && !color) continue;
    const kept = { ...t, ...(name ? { name } : {}), ...(color ? { color } : {}) };
    if (i == null) list.push(kept);
    else list[i] = kept;
    changed = true;
  }
  if (changed) updateRoom(world, roomId, { tracks: list.sort((a, b) => a.lane - b.lane) });
}
const range = (a, b) => Array.from({ length: Math.max(0, b - a) }, (_, i) => a + i);

export function insertTrack(world, roomId, lane, { midi = false, name, group: inGroup } = {}) {
  const count = trackCount(world, roomId);
  if (count >= MAX_TRACKS) return null;
  const at = clamp(Math.round(num(lane, count)), 0, count);
  const tracks = tracksOf(world, roomId);
  const group = inGroup !== undefined ? (tracks[inGroup]?.group ? inGroup : null) : groupAbove(tracks, at);
  keepLooks(world, roomId, range(at, count));
  shiftLanes(world, roomId, at, 1);
  const fresh = { name: name || (midi ? 'MIDI' : 'Audio'), ...(group != null ? { output: group >= at ? group + 1 : group } : {}) };
  setTrack(world, roomId, at, fresh);
  if (midi) setInstrument(world, roomId, at, 'synth');
  return at;
}

// The lanes `lanes` stand for when moved or deleted: a group's tracks go with it (and theirs).
export function withMembers(tracks, lanes) {
  const out = new Set(lanes.filter((l) => tracks[l]));
  let grew = true;
  while (grew) {
    grew = false;
    for (const t of tracks) if (t.output != null && out.has(t.output) && !out.has(t.lane)) { out.add(t.lane); grew = true; }
  }
  return [...out].sort((a, b) => a - b);
}

// Moves tracks (with their groups' tracks) to just before the track now at `to` (past the
// last: to the end), as a drop between two tracks does; they keep their order, and the rest
// close up around them. Each moved
// track that wasn't moved with its group joins the group it lands in (or leaves its group).
// Returns the lanes they now have, or null if nothing moved.
export function moveTracks(world, roomId, lanes, to) {
  const tracks = tracksOf(world, roomId);
  const picked = withMembers(tracks, lanes);
  if (!picked.length) return null;
  const pickedSet = new Set(picked);
  const rest = tracks.map((t) => t.lane).filter((l) => !pickedSet.has(l));
  // Where they go among the rest: before the first of the rest at or past `to`.
  const before = rest.filter((l) => l < to).length;
  const order = [...rest.slice(0, before), ...picked, ...rest.slice(before)];
  if (order.every((l, i) => l === i)) return null;
  const where = new Map(order.map((l, i) => [l, i]));
  keepLooks(world, roomId, order.filter((l, i) => l !== i));
  remapLanes(world, roomId, (l) => where.get(l) ?? l);
  // Each moved track whose group didn't move with it joins the group where the block lands
  // (from the track just above it, which didn't move), or none.
  const now = tracksOf(world, roomId);
  const into = groupAbove(now, before);
  for (const l of picked) {
    const t = now[where.get(l)];
    if (t.output != null && pickedSet.has(order[t.output])) continue; // its group came along
    if ((t.output ?? null) !== into) setTrack(world, roomId, t.lane, { output: into });
  }
  return picked.map((l) => where.get(l));
}

// Deletes tracks (a group with its tracks): their clips go to the bin (recordings are never
// lost), their MIDI clips and slots go, and everything after closes up. Tracks that played into
// a deleted group play where it played. At least MIN_TRACKS stay (as empty tracks).
// Returns how many went, or 0.
export function deleteTracks(world, roomId, lanes) {
  const tracks = tracksOf(world, roomId);
  const picked = withMembers(tracks, lanes);
  if (!picked.length) return 0;
  const gone = new Set(picked);
  // Where a deleted group's outside listeners play now: the first kept track up its chain.
  const outOf = (l) => { let g = l; while (g != null && gone.has(g)) g = tracks[g].output; return g ?? null; };
  for (const t of tracks) if (!gone.has(t.lane) && t.output != null && gone.has(t.output)) setTrack(world, roomId, t.lane, { output: outOf(t.output) });
  for (const i of itemsIn(world, roomId)) if (i.kind === 'memo' && i.at != null && gone.has(i.lane || 0)) removeClip(world, i.id);
  const room = roomOf(world, roomId);
  if (Array.isArray(room.midi)) updateRoom(world, roomId, { midi: room.midi.filter((c) => !gone.has(c?.lane)) });
  if (room.session?.slots) {
    const ses = sessionOf(room);
    updateRoom(world, roomId, { session: { ...ses, slots: Object.fromEntries(Object.entries(ses.slots).filter(([l]) => !gone.has(Number(l)))) } });
  }
  updateRoom(world, roomId, { tracks: (roomOf(world, roomId).tracks || []).filter((t) => !gone.has(t?.lane)) });
  const keep = tracks.map((t) => t.lane).filter((l) => !gone.has(l));
  const where = new Map(keep.map((l, i) => [l, i]));
  keepLooks(world, roomId, keep.filter((l) => where.get(l) !== l));
  remapLanes(world, roomId, (l) => (gone.has(l) ? null : where.get(l) ?? l));
  return picked.length;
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
  keepLooks(world, roomId, range(at, before.length));
  shiftLanes(world, roomId, at, 1);
  setTrack(world, roomId, at, { name, color: before[at].color, group: true, output: parent != null && parent >= at ? parent + 1 : parent });
  for (const l of picked) setTrack(world, roomId, l + 1, { output: at });
  return at;
}

// Makes room for `count` new tracks just below track `lane` (Live puts what Separate Stems or
// Convert to MIDI make there), each going where that track goes (into its group). Returns the
// first new lane, or null when there's no room for that many more tracks.
export function insertTracks(world, roomId, lane, count = 1) {
  const before = tracksOf(world, roomId);
  if (!before[lane] || count < 1 || before.length + count > MAX_TRACKS) return null;
  const at = lane + 1;
  shiftLanes(world, roomId, at, count);
  const src = tracksOf(world, roomId)[lane];
  // A group track's new neighbours go into it; another track's go where it goes.
  const output = src.group ? lane : src.output;
  for (let l = at; l < at + count; l++) {
    // shiftLanes moved every setting past `at` along, so these lanes start out at their defaults.
    updateRoom(world, roomId, { tracks: (roomOf(world, roomId).tracks || []).filter((t) => t?.lane !== l) });
    if (output != null) setTrack(world, roomId, l, { output });
  }
  return at;
}

// A copy of recording clip `itemId` playing other audio (a stem of it): on `lane`, named
// `text`, its one take `media` (`seconds` long), with the original's place, trim, warp, fades,
// gain and envelopes, so it lines up with it sample for sample. Returns the new item.
export function stemItem(world, itemId, { lane, media, mime = 'audio/wav', seconds, text }, now = Date.now()) {
  const src = itemOf(world, itemId);
  if (!src || src.kind !== 'memo') return null;
  const copy = JSON.parse(JSON.stringify(src));
  copy.id = newId('i', now);
  copy.created = now;
  copy.updated = now;
  delete copy.takeGroup;
  const take = { id: newId('t', now), media, mime, seconds: Math.max(0, num(seconds, 0)), name: 'Take 1', created: now };
  copy.takes = [take];
  chooseTake(copy, take.id);
  if (text) copy.text = String(text).slice(0, 80);
  copy.lane = clamp(Math.round(num(lane, src.lane)), 0, MAX_TRACKS - 1);
  world.items.push(copy);
  return copy;
}

// Takes a group track away: its tracks go where it went (Ctrl+Shift+G).
export function ungroup(world, roomId, lane) {
  const tracks = tracksOf(world, roomId);
  const g = tracks[lane];
  if (!g?.group) return false;
  for (const t of tracks) if (t.output === lane) setTrack(world, roomId, t.lane, { output: g.output });
  for (const t of tracks) for (const k of ['comp', 'gate']) if (t.sidechain[k] === lane) setTrack(world, roomId, t.lane, { sidechain: { [k]: null } });
  for (const t of tracks) for (const k of ['compAlso', 'gateAlso']) if (t.sidechain[k].includes(lane)) setTrack(world, roomId, t.lane, { sidechain: { [k]: t.sidechain[k].filter((l) => l !== lane) } });
  for (const t of tracks) if (t.input.from === lane) setTrack(world, roomId, t.lane, { input: { from: null } });
  for (const t of tracksOf(world, roomId)) {
    if (!keyableDevices(t.devices).some((d) => d.sidechain?.from?.includes(lane))) continue;
    setTrack(world, roomId, t.lane, { devices: mapDevices(t.devices, (d) => (d.sidechain?.from?.includes(lane) ? { ...d, sidechain: { ...d.sidechain, from: d.sidechain.from.filter((l) => l !== lane) } } : d)) });
  }
  const room = roomOf(world, roomId);
  updateRoom(world, roomId, { tracks: (room.tracks || []).filter((t) => t?.lane !== lane) });
  shiftLanes(world, roomId, lane + 1, -1);
  return true;
}

// Adds a new device of kind `key` to a track's chain at `index` of its devices (the end if left
// out), switched on and at its defaults; any kind any number of times. Returns the track.
export function addDevice(world, roomId, lane, key, index) {
  return insertDevice(world, roomId, lane, key, { index })?.track ?? null;
}

// A device named by its id, or the first of a kind.
const pickDevice = (t, idOrKind) => (t ? findDevice(t.devices, idOrKind) || t.devices.find((d) => d.kind === idOrKind) || null : null);

// Takes a device out of a track's chain, by id (or the first of a kind); plug-ins stay.
export function removeDevice(world, roomId, lane, idOrKind) {
  const d = pickDevice(ownerOf(world, roomId, lane), idOrKind);
  return d ? deleteDevice(world, roomId, lane, d.id) : null;
}

// Moves a device (by id, or the first of a kind) to `index` of its track's devices.
export function moveDevice(world, roomId, lane, idOrKind, index) {
  const d = pickDevice(ownerOf(world, roomId, lane), idOrKind);
  return d ? placeDevice(world, roomId, lane, d.id, index) : null;
}

// ---- Warping: warp markers, modes and the clip's time map ----

export const WARP_MODES = ['beats', 'tones', 'complex', 'repitch', 'complexpro', 'texture'];
const r5 = (x) => Math.round(x * 1e5) / 1e5;

// A recording's warp: on, the tempo it was played at (bpm), its mode (Ableton's: Beats,
// Tones, Complex, Re-Pitch; songs from before modes were rendered as Tones), Beats' envelope
// (0..100, 100: each slice rings to its end), its transposition (semitones, -48..48, to the
// hundredth: Beats, Complex and Complex Pro), the formants Complex Pro keeps (0..100) and its
// warp markers [{ s, b }]: source second s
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
  const tr = Math.round(clamp(num(w.transpose, 0), -48, 48) * 100) / 100;
  if (tr) out.transpose = tr;
  if (w.formants != null) out.formants = clamp(Math.round(num(w.formants, 100)), 0, 100);
  // Texture's grain size and flux (0..100; engine stretch.rs texture_grain: 10 to 250 ms).
  if (w.grain != null) out.grain = clamp(Math.round(num(w.grain, 40)), 0, 100);
  if (w.flux != null) out.flux = clamp(Math.round(num(w.flux, 0)), 0, 100);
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
    // (A clip on the beat grid may start a hair before an eighth: no step of nothing there.)
    if (g.k !== 0) for (let b = Math.max(g.b, Math.ceil(beat0 * 8) / 8); b < Math.min(next, end); b += 1 / 8) if (b > beat0 + 1e-9) bs.add(b);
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
  // At most a day: a damaged length must not make the engine slice forever (song.js warpMarks).
  const raw = clamp(num(take.seconds, num(item.seconds, 0)), 0, 86_400);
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
    name: String(item.text || take.name || 'Recording').slice(0, 80),
    xfade: clamp(num(item.xfade, 0), 0, 60),
    envelopes: clipEnvelopesOf(item.envelopes),
    envLoop: envLoopOf(item.envLoop),
    stretch: raw > 0 ? length / raw : 1,
    warp: w,
    map,
    beat0,
    raw,
    src: [trimStart, trimEnd], // what of the recording it plays, its own seconds (ARA)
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
  if (at != null) changes.at = gridTime(tempoMapOf(roomOf(world, roomId)), at);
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
// A clip's trims (the recording's own seconds) to the nanosecond: a trim set from a bar line
// keeps the clip's length on the bar, where the millisecond would not.
const ns = (t) => Math.round(t * 1e9) / 1e9;

// The loop brace. Off with no length until someone sets it.
export function loopOf(room) {
  const l = room?.loop || {};
  const start = Math.max(0, num(l.start, 0));
  const end = Math.max(start, num(l.end, start));
  // Punch-in and punch-out: arrangement recording keeps only what falls after the loop's
  // start and before its end (each on its own), as Live's punch switches.
  return { start, end, on: !!l.on && end > start, ...(l.punchIn ? { punchIn: true } : {}), ...(l.punchOut ? { punchOut: true } : {}) };
}

// Notes (song seconds, { t, d }) inside the punch locators [in, out): those starting before
// punch-in or at or after punch-out go; one held past punch-out ends there.
export function punchNotes(notes, [pin, pout]) {
  return notes.filter((n) => n.t >= pin && n.t < pout).map((n) => (n.t + n.d > pout ? { ...n, d: pout - n.t } : n));
}

// The punch locators as the engine takes them (frames at `rate`; -1 off).
export function punchFrames(loop, rate) {
  return [loop.punchIn ? Math.round(loop.start * rate) : -1, loop.punchOut && loop.end > loop.start ? Math.round(loop.end * rate) : -1];
}

export function setLoop(world, roomId, changes) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const next = { ...loopOf(room), ...changes };
  // On the beat grid (gridTime), so a loop of whole bars is exactly that long.
  const map = tempoMapOf(room);
  const start = gridTime(map, next.start);
  const end = Math.max(start, gridTime(map, Math.max(num(next.start, 0), num(next.end, 0))));
  const punch = { ...(next.punchIn ? { punchIn: true } : {}), ...(next.punchOut ? { punchOut: true } : {}) };
  updateRoom(world, roomId, { loop: { start, end, on: !!next.on && end > start, ...punch } });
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
  const eq = eqOf(m.eq), comp = compOf({ ...GLUE, ...(m.comp || {}) }), limiter = limiterOf(m.limiter);
  // Songs from before devices[]: the EQ, the glue compressor and the limiter, in that order.
  let devices = Array.isArray(m.devices)
    ? chainFix(listOf(m.devices, false, new Set()))
    : [{ id: 'eq', kind: 'eq', ...eq }, { id: 'comp', kind: 'comp', ...comp }, { id: 'limiter', kind: 'limiter', ...limiter }];
  devices = uidsFix([{ prefix: 'm.', devices }])[0];
  const first = (k) => devices.find((d) => d.kind === k);
  return {
    gain: clamp(num(m.gain, 1), 0, 4),
    // The first EQ, compressor and limiter, as the fixed chain had them (the export's loudness
    // search sets the limiter).
    eq: first('eq') ? eqOf(first('eq')) : { ...eq, on: false },
    comp: first('comp') ? compOf(first('comp')) : { ...comp, on: false },
    limiter: first('limiter') ? limiterOf(first('limiter')) : { ...limiter, on: false },
    devices, lane: MASTER_LANE, master: true, name: 'Master', plugins: [], instrument: null,
    // What a track has that the master doesn't, so code for tracks can take it.
    pan: 0, sends: [], sendsPre: [],
    automation: masterAutomationOf(m.automation, devices),
    // The crossfader: -1 all A, 0 the middle, 1 all B.
    crossfader: clamp(num(m.crossfader, 0), -1, 1),
  };
};
// The master's automation: its fader and its devices' parameters. Keys saved before devices[]
// (eqLow, compThreshold...) move to the first device of their kind, as a track's do.
function masterAutomationOf(saved, devices) {
  const all = migrateAutomation(automationOf(saved), devices);
  return Object.fromEntries(Object.entries(all).filter(([k]) => isMasterKey(k)));
}

// The master as a track-like owner of automation (MASTER_LANE): what staticValue, setAutomation
// and the Automation Arm read. masterOf already is one.
export const masterTrack = (room) => masterOf(room);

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
  if (changes.crossfader != null) next.crossfader = clamp(num(changes.crossfader, 0), -1, 1);
  // The fixed chain's settings land on the first device of each kind.
  let devices = changes.devices ? chainFix(listOf(changes.devices, false, new Set())) : now.devices;
  for (const k of ['eq', 'comp', 'limiter']) {
    if (!changes[k] || changes.devices) continue;
    const i = devices.findIndex((d) => d.kind === k);
    if (i >= 0) devices = devices.map((d, j) => (j === i ? deviceOf({ ...d, ...changes[k] }) : d));
  }
  if (changes.devices || Array.isArray(saved.devices) || ['eq', 'comp', 'limiter'].some((k) => changes[k])) {
    next.devices = devices;
    const first = (k) => devices.find((d) => d.kind === k);
    if (first('eq')) next.eq = eqOf(first('eq'));
    if (first('comp')) next.comp = compOf(first('comp'));
    if (first('limiter')) next.limiter = limiterOf(first('limiter'));
  }
  if (changes.automation) {
    const a = masterAutomationOf(changes.automation, next.devices || now.devices);
    if (Object.keys(a).length) next.automation = a;
    else delete next.automation;
  }
  updateRoom(world, roomId, { master: next });
  return masterOf(room);
}

// The return tracks, as tracks are: { index, key 'A'.., lane (RETURN_LANE + index), ret: true,
// name, color, gain, pan, mute, solo, sends and sendsPre (to later returns only), eq, comp,
// saturator, gate, utility, reverb, delay (on and all wet unless saved otherwise), autoFilter,
// chorus, phaser, multiband, chain, plugins, automation (as a track's) }.
export function returnsOf(room) {
  const saved = Array.isArray(room?.returns) ? room.returns.slice(0, MAX_RETURNS) : [{}, {}];
  const out = saved.map((x, i) => normReturn(x, i));
  // Song-unique device uids (uidsFix), as tracks have.
  uidsFix(out.map((r) => ({ prefix: `r${r.index}.`, devices: r.devices }))).forEach((l, i) => { out[i].devices = l; });
  return out;
}

const FX_NAMES = { reverb: 'Reverb', delay: 'Delay' };
function normReturn(x, i) {
  const r = normReturnFields(x, i);
  r.devices = devicesOf(x, { wet: true, legacyChain: returnChainOf(x?.chain, i), plugins: r.plugins });
  Object.assign(r, legacyOf(r.devices, x, true));
  // Its devices' automation by instance (older keys, eqLow..., move to the first of the kind).
  r.automation = migrateAutomation(r.automation, r.devices);
  delete r.midiChain;
  for (const d of MIDI_FX) delete r[d.key];
  return r;
}

function normReturnFields(x, i) {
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
    chain, plugins: pluginsOf(x?.plugins), automation: automationOf(x?.automation),
    // Its side of the crossfader (kept only once set).
    xfade: XFADE_SIDES.includes(x?.xfade) ? x.xfade : null,
    // Ext. Out, as a track's.
    extOut: extOutOf(x?.extOut),
    // What a track has that a return doesn't, so code for tracks can take either.
    output: null, sidechain: { comp: null, gate: null, compPre: false, gatePre: false, compAlso: [], gateAlso: [] }, instrument: null, group: false,
    input: { from: null, tap: 'mixer' }, midiFrom: null, midiTo: null,
  };
}

// What a return keeps in the song: everything it is, but what is worked out from its place.
// The devices that came after returns are kept only once changed.
function storedReturn(r) {
  const { index, key, lane, ret, automation, output, sidechain, instrument, group, input, midiFrom, midiTo, ...rest } = r;
  if (rest.xfade == null) delete rest.xfade;
  if (!rest.extOut) delete rest.extOut;
  for (const k of ['autoFilter', 'chorus', 'phaser', 'multiband', 'glue', 'limiter', 'eq8', 'redux']) if (same(rest[k], DEVICE_SETTINGS[k](null))) delete rest[k];
  // Automation only once there is some, so songs without it are saved as before.
  if (Object.keys(automation || {}).length) rest.automation = automation;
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
  next.devices = changes.devices || legacyChanges(cur, changes, next, true);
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
  const rest = list.filter((_, j) => j !== index).map((r) => ({ ...r, sends: drop(r.sends), sendsPre: drop(r.sendsPre), automation: moveAuto(r.automation) }));
  writeReturns(world, roomId, rest);
  // Its envelope clips go with it; later returns' move up a lane.
  if (room.session?.slots) {
    writeSession(world, roomId, (ses) => {
      const slots = {};
      for (const [lane, row] of Object.entries(ses.slots)) {
        const l = Number(lane);
        if (!isReturnLane(l)) slots[l] = row;
        else if (l - RETURN_LANE > index) slots[l - 1] = row;
        else if (l - RETURN_LANE < index) slots[l] = row;
      }
      ses.slots = slots;
      return true;
    });
  }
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
    if (at != null) Object.assign(c, gridSpan(tempoMapOf(m.room), at, c.len));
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
  if (at != null) copy.at = gridTime(tempoMapOf(roomOf(world, src.room)), at);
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
  const src = (o) => ns(clipSource(c, o));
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
  const src = (o) => ns(clamp(clipSource(c, o), 0, c.raw));
  if (edge === 'start') {
    const at = clamp(t, c.at - c.offset, c.at + c.len - MIN);
    const start = c.offset + (at - c.at);
    return updateItem(world, itemId, { at: gridTime(tempoMapOf(roomOf(world, itemOf(world, itemId)?.room)), at), trim: { start: src(start), end: src(c.offset + c.len) } });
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
    ...noteOdds(n),
    ...noteExpr(n),
  };
}

// A note's own expression (MPE), each optional and kept only when it has points: `bend`
// [[t, semitones ±48]], `slide` [[t, 0..1]] (MPE's timbre) and `pressure` [[t, 0..1]], t in
// beats from the note's start, in time order. The engine hears them as per-note events; a VST3
// plug-in as note expression.
export const NOTE_EXPR = {
  bend: { code: 3, min: -48, max: 48, name: 'Bend' },
  slide: { code: 4, min: 0, max: 1, name: 'Slide' },
  pressure: { code: 5, min: 0, max: 1, name: 'Pressure' },
};
const EXPR_POINTS = 512; // per note and kind
export function noteExpr(n) {
  const out = {};
  for (const [key, a] of Object.entries(NOTE_EXPR)) {
    const list = n?.[key];
    if (!Array.isArray(list)) continue;
    const pts = list
      .filter((p) => Array.isArray(p) && Number.isFinite(Number(p[0])) && Number.isFinite(Number(p[1])))
      .map((p) => [Math.max(0, Math.round(Number(p[0]) * 10000) / 10000), clamp(Math.round(Number(p[1]) * 1000) / 1000, a.min, a.max)])
      .sort((x, y) => x[0] - y[0])
      .slice(0, EXPR_POINTS);
    if (pts.length) out[key] = pts;
  }
  return out;
}

// The notes' expression as engine steps [t (beats from `offset`, times `beat`), kind code,
// pitch, value], ramps between points in steps of about STEP_S, inside the notes and the span
// [0, len) beats.
export function noteExprSteps(notes, offset, len, beat) {
  const out = [];
  for (const n of notes) {
    for (const [key, a] of Object.entries(NOTE_EXPR)) {
      const pts = n[key];
      if (!pts?.length) continue;
      const push = (t, v) => {
        const b = n.t + Math.min(t, n.d) - offset;
        if (b >= 0 && b < len && t <= n.d) out.push([b * beat, a.code, n.p, v]);
      };
      for (let i = 0; i < pts.length; i++) {
        const [t, v] = pts[i];
        push(t, v);
        const next = pts[i + 1];
        if (!next || next[1] === v || next[0] <= t) continue;
        const steps = Math.min(64, Math.max(1, Math.round(((next[0] - t) * beat) / STEP_S)));
        for (let k = 1; k < steps; k++) push(t + ((next[0] - t) * k) / steps, v + ((next[1] - v) * k) / steps);
      }
    }
  }
  return out;
}

// A note's chance and velocity range (Live 12's probability and velocity deviation), both
// optional and kept only when they say something: `chance` 0..1 (in steps of 1%), the share of
// passes it plays in; `velRange` -127..127, how far its velocity can stray (up, or down if
// negative) each time it plays. The engine rolls both as the note comes round.
export function noteOdds(n) {
  const out = {};
  const c = Number(n?.chance);
  if (Number.isFinite(c) && c < 1) out.chance = clamp(Math.round(c * 100), 0, 100) / 100;
  const r = Math.round(Number(n?.velRange));
  if (Number.isFinite(r) && r !== 0) out.velRange = clamp(r, -127, 127);
  return out;
}

// The engine's number for a note's pitch: its chance and velocity range ride above the pitch
// (`ripple_engine::odds`): pitch + 128 * (lost + 101 * zigzag(range)), lost = 100 - chance %.
export function notePitchCode(n) {
  const lost = n.chance == null ? 0 : 100 - clamp(Math.round(n.chance * 100), 0, 100);
  const r = clamp(Math.round(n.velRange || 0), -127, 127);
  const zz = r >= 0 ? 2 * r : -2 * r - 1;
  return n.p + 128 * (lost + 101 * zz);
}

// A note (start and length in seconds) as the engine takes it: [start, length (frames), pitch
// code, velocity 0..1].
export const noteFrames = (n, rate) => [Math.round(n.t * rate), Math.max(1, Math.round(n.d * rate)), notePitchCode(n), n.v / 127];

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
    ...(seqOf(c.seq) ? { seq: seqOf(c.seq) } : {}),
    id: String(c.id),
    lane: clamp(Math.round(num(c.lane, 0)), 0, MAX_TRACKS - 1),
    at: Math.max(0, num(c.at, 0)),
    len: Math.max(0.05, num(c.len, 2)),
    offset: Math.max(0, num(c.offset, 0)),
    name: typeof c.name === 'string' ? c.name.slice(0, 60) : 'MIDI',
    notes: (Array.isArray(c.notes) ? c.notes : []).map(noteOf).sort((a, b) => a.t - b.t || a.p - b.p),
    ...withLanes(c.cc),
    ...withEnvelopes(c.envelopes),
    ...(c.envelopes && envLoopOf(c.envLoop) ? { envLoop: envLoopOf(c.envLoop) } : {}),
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

// Every MIDI clip as midiView shows it (tempo, groove pool), each worked out once while the
// clip, the tempo and the pool stay as they are (a clip changed is a new object: updateMidi).
// The views are frozen: they are shared.
const viewKept = new WeakMap(); // saved clip → { key, view }
export function midiViewsOf(world, roomId, tempo, pool = null) {
  const raw = roomOf(world, roomId)?.midi;
  if (!Array.isArray(raw)) return [];
  const key = JSON.stringify([tempo, pool]);
  const out = [];
  for (const c of raw) {
    if (!c?.id) continue;
    const kept = viewKept.get(c);
    if (kept?.key === key) { out.push(kept.view); continue; }
    const view = deepFreeze(midiView(normMidi(c), tempo, pool));
    viewKept.set(c, { key, view });
    out.push(view);
  }
  return out;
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
  const map = tempoMapOf(room);
  const clip = normMidi({ id: newId('x', now), lane, ...gridSpan(map, at, len ?? barLength(map, at)), name, notes, offset });
  updateRoom(world, roomId, { midi: [...midiClipsOf(world, roomId), clip] });
  return clip;
}

// Changes a MIDI clip: any of lane, at, len, offset, name, notes, scale, cc, groove ('' none),
// seq (its step pattern, core/steps.js; '' none).
export function updateMidi(world, id, changes) {
  const m = midiFind(world, id);
  if (!m) return null;
  const c = m.list[m.i];
  if (changes.lane != null && isGroupLane(world, m.room.id, changes.lane)) changes = { ...changes, lane: null };
  const defined = Object.fromEntries(Object.entries(changes).filter(([, v]) => v != null));
  // A new start or length lands on the beat grid (gridTime): the clip's end keeps its place.
  if (defined.at != null || defined.len != null) Object.assign(defined, gridSpan(tempoMapOf(m.room), num(defined.at ?? c.at, 0), Math.max(0.05, num(defined.len ?? c.len, 2))));
  m.list[m.i] = normMidi({ ...c, ...defined });
  if (changes.groove === '') delete m.list[m.i].groove;
  if (changes.seq === '') delete m.list[m.i].seq;
  if (changes.envLoop === 0) delete m.list[m.i].envLoop;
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
      notes.push({ p: n.p, t, d: Math.min(n.d * beat, c.len - t), v: n.v, ...noteOdds(n) });
    }
  } else {
    const b0 = beatAt(map, c.at) - c.offset;
    for (const n of c.notes) {
      const t = timeAt(map, b0 + n.t) - c.at;
      if (n.t < c.offset || t >= c.len) continue;
      const d = timeAt(map, b0 + n.t + n.d) - c.at - t;
      notes.push({ p: n.p, t: Math.max(0, t), d: Math.min(d, c.len - t), v: n.v, ...noteOdds(n) });
    }
  }
  // Controller steps in beats from the clip's start, then into seconds through the map.
  let controls;
  if (map.steady) {
    const beat = 60 / tempo.bpm;
    controls = controlSteps(c.cc, c.offset, c.len / beat, beat);
    const expr = noteExprSteps(c.notes, c.offset, c.len / beat, beat);
    if (expr.length) controls = [...controls, ...expr].sort((x, y) => x[0] - y[0]);
  } else {
    const a0 = beatAt(map, c.at);
    const span = beatAt(map, c.at + c.len) - a0;
    controls = [...controlSteps(c.cc, c.offset, span, 1), ...noteExprSteps(c.notes, c.offset, span, 1)]
      .sort((x, y) => x[0] - y[0])
      .map(([b, kind, number, value]) => [Math.max(0, timeAt(map, a0 + b) - c.at), kind, number, value]);
  }
  return { id: c.id, lane: c.lane, at: c.at, len: c.len, name: c.name, midi: true, notes, controls, offset: 0, fadeIn: 0, fadeOut: 0, beatOffset: c.offset, envelopes: c.envelopes || {}, ...(c.envLoop ? { envLoop: c.envLoop } : {}) };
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
const TRANSPORT = { play: 'Play', stop: 'Stop', record: 'Record', loop: 'Loop', metronome: 'Metronome', punchin: 'Punch-In', punchout: 'Punch-Out', boxup: 'Session box up', boxdown: 'Session box down', boxleft: 'Session box left', boxright: 'Session box right' };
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
  if (p[0] === 'master') return p[1] === 'gain' || p[1] === 'crossfader' ? 'continuous' : null;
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
  return { kind, master: true, key: p[1] };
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
  if (t.master) return t.key === 'crossfader' ? 'Crossfader' : 'Master: Volume';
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
  const what = m.type === 'cc' ? `CC ${m.number}` : m.type === 'bend' ? 'Pitch bend' : `Note ${noteName(m.number)}`;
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
  if (a.devId) {
    // A device instance's setting (dev:<id>:<field>), or a rack's macro.
    const d = findDevice(ownerOf(world, roomId, lane)?.devices, a.devId);
    if (!d) return null;
    if (d.kind === 'rack') return setMacro(world, roomId, lane, a.devId, Number(a.field.slice(5)), { value: clamp(v, 0, 1) });
    return setDevice(world, roomId, lane, a.devId, pathChange(d, a.field, clamp(v, a.min, a.max)));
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

// A clip's unlinked envelope length (Live's Linked/Unlinked clip envelopes), in beats: the
// envelopes loop on their own every `envLoop` beats from the clip's start; none (linked): they
// play with the clip (a slot's loop with its loop).
export const envLoopOf = (v) => (Number.isFinite(Number(v)) && Number(v) > 0 ? Math.round(clamp(Number(v), 1 / 16, 1024) * 1000) / 1000 : null);
// What any slot may carry besides its clip: clip envelopes (an audio slot's gain and pan at
// seconds of its recording, a MIDI slot's automation keys at beats of its clip) and their
// unlinked length.
function slotEnvelopes(x) {
  const out = withEnvelopes(x?.envelopes);
  const loop = envLoopOf(x?.envLoop);
  if (out.envelopes && loop) out.envLoop = loop;
  return out;
}

// A slot as saved, made valid; null if it holds nothing playable. An envelope clip (kind 'env',
// Live 13's on return tracks) holds clip envelopes only, on beats, looping every `loop` beats:
// it moves its return's devices and mixer while it plays.
export function slotOf(x) {
  if (x?.kind === 'env') {
    return {
      kind: 'env',
      name: typeof x.name === 'string' ? x.name.slice(0, 60) : 'Envelopes',
      loop: loopBeats(x.loop),
      ...slotEnvelopes(x),
      launch: launchOf(x.launch),
      follow: followOf(x.follow),
    };
  }
  if (x?.kind === 'midi') {
    return {
      kind: 'midi',
      name: typeof x.name === 'string' ? x.name.slice(0, 60) : 'MIDI',
      notes: (Array.isArray(x.notes) ? x.notes : []).map(noteOf).sort((a, b) => a.t - b.t || a.p - b.p),
      loop: loopBeats(x.loop),
      ...withLanes(x.cc),
      ...(GROOVES.some((g) => g.id === x.groove) ? { groove: x.groove } : {}),
      ...(seqOf(x.seq) ? { seq: seqOf(x.seq) } : {}),
      ...slotEnvelopes(x),
      ...slotTakesOf(x, 'midi'),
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
      ...slotEnvelopes(x),
      ...slotTakesOf(x, 'audio'),
      launch: launchOf(x.launch),
      follow: followOf(x.follow),
    };
  }
  return null;
}

// ---- Session takes and comping (loop recording into a slot keeps each pass) ----

export const MAX_SLOT_TAKES = 64;
const SLOT_EPS = 1e-6;

// A slot's takes and comp as saved, made valid: {} when it has none (so slots from before
// takes stay exactly as they were).
function slotTakesOf(x, kind) {
  if (!Array.isArray(x?.takes)) return {};
  const seen = new Set();
  const takes = [];
  for (const t of x.takes) {
    if (takes.length >= MAX_SLOT_TAKES || !t || typeof t.id !== 'string' || !t.id || seen.has(t.id)) continue;
    const name = typeof t.name === 'string' && t.name ? t.name.slice(0, 60) : `Take ${takes.length + 1}`;
    if (kind === 'audio') {
      if (typeof t.media !== 'string' || !t.media) continue;
      takes.push({ id: t.id, name, media: t.media, seconds: ms(Math.max(0, num(t.seconds, 0))) });
    } else {
      takes.push({ id: t.id, name, notes: (Array.isArray(t.notes) ? t.notes : []).map(noteOf).sort((a, b) => a.t - b.t || a.p - b.p) });
    }
    seen.add(t.id);
  }
  if (!takes.length) return {};
  const length = slotTakeLength({ kind, takes, loop: loopBeats(x.loop) });
  const comp = slotCompOf(x.comp, takes, length);
  return { takes, comp };
}

// How long a slot's takes are in the comp's unit: the shortest take's seconds (audio), the
// loop's beats (MIDI).
export function slotTakeLength(slot) {
  if (!slot?.takes?.length) return 0;
  if (slot.kind === 'midi') return slot.loop;
  return Math.min(...slot.takes.map((t) => t.seconds));
}

// A comp made valid: spans of known takes, in order, back to back from 0 to `length` (a gap is
// filled by the span before it, or the last take at the start).
function slotCompOf(comp, takes, length) {
  const ids = new Set(takes.map((t) => t.id));
  const list = (Array.isArray(comp) ? comp : [])
    .filter((c) => c && ids.has(c.take) && Number.isFinite(Number(c.from)) && Number.isFinite(Number(c.to)))
    .map((c) => ({ from: clamp(Number(c.from), 0, length), to: clamp(Number(c.to), 0, length), take: c.take }))
    .filter((c) => c.to - c.from > SLOT_EPS)
    .sort((a, b) => a.from - b.from);
  const out = [];
  for (const c of list) {
    const last = out[out.length - 1];
    const from = last ? last.to : 0;
    if (c.to <= from + SLOT_EPS) continue;
    if (last && last.take === c.take) { last.to = c.to; continue; }
    out.push({ from: ms6(from), to: ms6(c.to), take: c.take });
  }
  if (!out.length) return [{ from: 0, to: ms6(length), take: takes[takes.length - 1].id }];
  out[out.length - 1].to = ms6(length);
  return out;
}
const ms6 = (t) => Math.round(t * 1e6) / 1e6;

// The comp with the range `from` to `to` (in the takes' unit) played by take `take`: the
// spans around it keep their takes, and neighbours on the same take join up. Null when nothing
// would change (no such take, or a range too short).
export function compSpans(slot, take, from, to) {
  if (!slot?.takes?.some((t) => t.id === take)) return null;
  const length = slotTakeLength(slot);
  const a = clamp(Math.min(from, to), 0, length), b = clamp(Math.max(from, to), 0, length);
  if (b - a < (slot.kind === 'midi' ? 1 / 64 : 0.005)) return null;
  const now = slotCompOf(slot.comp, slot.takes, length);
  const next = [];
  for (const c of now) {
    if (c.to <= a + SLOT_EPS || c.from >= b - SLOT_EPS) { next.push(c); continue; }
    if (c.from < a - SLOT_EPS) next.push({ ...c, to: a });
    if (c.to > b + SLOT_EPS) next.push({ ...c, from: b });
  }
  next.push({ from: a, to: b, take });
  const out = slotCompOf(next, slot.takes, length);
  return JSON.stringify(out) === JSON.stringify(now) ? null : out;
}

// The take that plays at `t` (the takes' unit) of a slot's comp, or null.
export function compTakeOf(slot, t) {
  return (slot?.comp || []).find((c) => t >= c.from - SLOT_EPS && t < c.to)?.take ?? null;
}

// A MIDI comp's notes: each span's notes from its take (a note belongs where it starts).
export function compNotes(slot, comp = slot?.comp) {
  const byId = new Map((slot?.takes || []).map((t) => [t.id, t]));
  const out = [];
  for (const c of comp || []) {
    for (const n of byId.get(c.take)?.notes || []) if (n.t >= c.from - SLOT_EPS && n.t < c.to - SLOT_EPS) out.push({ ...n });
  }
  return out.sort((a, b) => a.t - b.t || a.p - b.p);
}

// A MIDI slot's notes after `from` to `to` was comped from take `take`: the notes outside the
// range stay as they are (edits to the comp are kept), those inside come from the take.
export function compNotesIn(slot, take, from, to) {
  const src = slot?.takes?.find((t) => t.id === take);
  if (!src) return slot?.notes || [];
  const inside = (n) => n.t >= from - SLOT_EPS && n.t < to - SLOT_EPS;
  return [...(slot.notes || []).filter((n) => !inside(n)), ...src.notes.filter(inside).map((n) => ({ ...n }))].sort((a, b) => a.t - b.t || a.p - b.p);
}

// The one take a whole comp plays, or null when it plays more than one.
export const compWhole = (slot) => (slot?.comp?.length === 1 ? slot.comp[0].take : null);

// Sets a slot's comp, and what plays it: { comp, media?, seconds? } (audio: the comp's
// recording) or { comp, notes? } (MIDI). One step. Returns the slot as stored, or null.
export function setSlotComp(world, roomId, lane, sceneId, { comp, media, seconds, notes }) {
  const room = roomOf(world, roomId);
  const x = room && sessionSlot(room, lane, sceneId);
  if (!x?.takes) return null;
  const next = { ...x, comp };
  if (x.kind === 'audio' && media) Object.assign(next, { media, seconds, offset: 0, len: Math.min(seconds, slotTakeLength(x)) });
  if (x.kind === 'midi') next.notes = notes ?? compNotes(x, comp);
  return setSlot(world, roomId, lane, sceneId, next);
}

// The slot as a plain clip, without its takes (Consolidate: the comp as a slot of its own).
export function slotWithoutTakes(slot) {
  if (!slot) return null;
  const { takes: _t, comp: _c, ...rest } = slot;
  return slotOf(rest);
}

// The first empty slot of `lane` below scene `sceneId` (a new scene at the end when there is
// none): its scene id. Used by Consolidate.
export function emptySlotBelow(world, roomId, lane, sceneId, now = Date.now()) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  let ses = sessionOf(room);
  const from = Math.max(0, ses.scenes.findIndex((sc) => sc.id === sceneId));
  const hit = ses.scenes.find((sc, k) => k > from && !ses.slots[lane]?.[sc.id]);
  if (hit) return hit.id;
  const made = addScene(world, roomId, { index: from + 1 }, now);
  return made?.id ?? null;
}

// Consolidate comp to a new slot: the comp of slot (lane, sceneId) as a clip of its own (no
// takes) in the next empty slot below. Returns { scene, slot } or null.
export function consolidateComp(world, roomId, lane, sceneId, now = Date.now()) {
  const room = roomOf(world, roomId);
  const x = room && sessionSlot(room, lane, sceneId);
  if (!x?.takes) return null;
  const scene = emptySlotBelow(world, roomId, lane, sceneId, now);
  const plain = slotWithoutTakes({ ...x, name: `${x.name} comp`.slice(0, 80) });
  const slot = scene && setSlot(world, roomId, lane, scene, plain);
  return slot ? { scene, slot } : null;
}

// Comp to Arrangement: the slot's takes onto its track at `at` (seconds), comped as in the
// slot. Audio: a take group (take lanes, shown) whose main lane plays the comp; MIDI: a clip
// holding the comp's notes, a loop long. Returns the clips made.
export function compToArrangement(world, roomId, lane, sceneId, at, now = Date.now()) {
  const room = roomOf(world, roomId);
  const x = room && sessionSlot(room, lane, sceneId);
  if (!x) return [];
  const tempo = tempoOf(room);
  if (x.kind === 'midi') {
    const loop = slotTiming(x, tempo).loop;
    return slotToArrangement(world, roomId, x, { lane, at, end: at + loop });
  }
  if (!x.takes) return slotToArrangement(world, roomId, x, { lane, at, end: at + Math.min(slotTiming(x, tempo).loop, slotTiming(x, tempo).len) });
  const item = addTakeGroup(world, roomId, {
    lane, at, text: x.name, bpm: x.warp.on ? x.warp.bpm : null,
    takes: x.takes.map((t) => ({ media: t.media, mime: 'audio/wav', seconds: t.seconds, name: t.name })),
  }, now);
  if (!item) return [];
  setTrack(world, roomId, lane, { takeLanes: true });
  const g = takeGroupOf(world, roomId, item.id);
  const ids = new Map(x.takes.map((t, i) => [t.id, g.takes[i]?.id]));
  const f = g.stretch || 1;
  for (const c of x.comp) compRange(world, roomId, g.id, ids.get(c.take), g.origin + c.from * f, g.origin + c.to * f, now);
  if (x.gain !== 1) for (const s of takeGroupOf(world, roomId, g.id)?.segments || []) updateItem(world, s.id, { gain: x.gain }, now);
  return takeGroupOf(world, roomId, g.id)?.segments || [];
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
    if (!slotLane(l) || !row || typeof row !== 'object') continue;
    for (const [id, x] of Object.entries(row)) {
      const slot = ids.has(id) ? slotOf(x) : null;
      if (slot && (slot.kind === 'env') === isReturnLane(l)) (slots[l] ||= {})[id] = slot;
    }
  }
  return { scenes, slots, quant: LAUNCH_QUANTS.includes(saved?.quant) ? saved.quant : '1' };
}

// A scene as saved: its id and name, and its tempo and meter if it sets them.
function sceneOf(sc) {
  const out = { id: sc.id, name: typeof sc.name === 'string' ? sc.name.slice(0, 60) : '' };
  if (sc.bpm != null && Number.isFinite(Number(sc.bpm))) out.bpm = clamp(Math.round(Number(sc.bpm) * 100) / 100, 20, 999);
  if (sc.beats != null && Number.isFinite(Number(sc.beats))) out.beats = meterBeats(sc.beats);
  if (out.beats != null && meterUnit(sc.unit) !== 4) out.unit = meterUnit(sc.unit);
  if (sc.follow && typeof sc.follow === 'object') out.follow = sceneFollowOf(sc.follow);
  return out;
}

// A scene's follow action (Live's, per scene): `time` beats after it launches, A or B by their
// chances launches another scene (or stops).
export const SCENE_FOLLOWS = ['none', 'stop', 'again', 'previous', 'next', 'first', 'last', 'any', 'other'];
export function sceneFollowOf(x) {
  const act = (a, d) => (SCENE_FOLLOWS.includes(a) ? a : d);
  return {
    on: !!x?.on,
    time: clamp(Math.round(num(x?.time, 16) * 4) / 4, 0.25, 4096),
    a: act(x?.a, 'next'), b: act(x?.b, 'none'),
    chanceA: clamp(Math.round(num(x?.chanceA, 100)), 0, 100), chanceB: clamp(Math.round(num(x?.chanceB, 0)), 0, 100),
  };
}

// Sets some of a scene's follow action ({ on?, time?, a?, b?, chanceA?, chanceB? }).
export function setSceneFollow(world, roomId, id, changes) {
  return writeSession(world, roomId, (ses) => {
    const i = ses.scenes.findIndex((x) => x.id === id);
    if (i < 0) return null;
    const follow = sceneFollowOf({ ...sceneFollowOf(ses.scenes[i].follow), ...changes });
    ses.scenes[i] = sceneOf({ ...ses.scenes[i], follow });
    return ses.scenes[i].follow;
  });
}

// Which scene a scene's follow action launches: its index in `count` scenes, -1 to stop, or
// null for none. r (0..1) is the dice for the chances, r2 for Any and Other.
export function sceneFollowTarget(follow, index, count, r = Math.random(), r2 = Math.random()) {
  if (!follow?.on || count <= 0) return null;
  const total = follow.chanceA + follow.chanceB;
  if (total <= 0) return null;
  const action = r * total < follow.chanceA ? follow.a : follow.b;
  switch (action) {
    case 'stop': return -1;
    case 'again': return index;
    case 'previous': return (index - 1 + count) % count;
    case 'next': return (index + 1) % count;
    case 'first': return 0;
    case 'last': return count - 1;
    case 'any': return Math.min(count - 1, Math.floor(r2 * count));
    case 'other': return count < 2 ? index : (index + 1 + Math.min(count - 2, Math.floor(r2 * (count - 1)))) % count;
    default: return null;
  }
}

// The global launch quantisation (LAUNCH_QUANTS).
export function setSessionQuant(world, roomId, quant) {
  if (!LAUNCH_QUANTS.includes(quant)) return null;
  return writeSession(world, roomId, (ses) => { ses.quant = quant; return quant; });
}

// A scene's tempo and meter ({ bpm, beats, unit }; null takes one off): launching it sets the
// song's.
export function setSceneTempo(world, roomId, id, { bpm, beats, unit } = {}) {
  return writeSession(world, roomId, (ses) => {
    const i = ses.scenes.findIndex((x) => x.id === id);
    if (i < 0) return null;
    const next = { ...ses.scenes[i] };
    if (bpm !== undefined) { if (bpm == null) delete next.bpm; else next.bpm = bpm; }
    if (beats !== undefined) { if (beats == null) { delete next.beats; delete next.unit; } else next.beats = beats; }
    if (unit !== undefined && beats !== null) { if (unit == null) delete next.unit; else next.unit = unit; }
    ses.scenes[i] = sceneOf(next);
    return ses.scenes[i];
  });
}

// Lanes that hold slots: the tracks', and the returns' (RETURN_LANE + r: envelope clips only).
const slotLane = (l) => Number.isInteger(l) && ((l >= 0 && l < MAX_TRACKS) || isReturnLane(l));
// The track or return a slot's lane belongs to.
export const slotOwner = (world, roomId, lane) => (isReturnLane(lane) ? returnsOf(roomOf(world, roomId))[lane - RETURN_LANE] : tracksOf(world, roomId)[lane]);

// The slot of a lane in a scene, or null.
export const sessionSlot = (room, lane, sceneId) => sessionOf(room).slots[lane]?.[sceneId] || null;
// Lanes with a clip in a slot.
const sessionLanes = (room) => (room?.session ? Object.keys(sessionOf(room).slots).map(Number).filter((l) => l < MAX_TRACKS) : []);
// The recordings session slots play (kept with the song when saved).
export const sessionMedia = (room) => new Set(Object.values(sessionOf(room).slots).flatMap((row) => Object.values(row)).filter((x) => x.kind === 'audio').flatMap((x) => [x.media, ...(x.takes || []).map((t) => t.media)]));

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
  if (!x || !slotLane(lane) || (x.kind === 'env') !== isReturnLane(lane)) return null;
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
  if (!fitsTrack(slotOwner(world, roomId, to.lane), x)) return null;
  const made = setSlot(world, roomId, to.lane, to.scene, x);
  if (made && move) clearSlot(world, roomId, from.lane, from.scene);
  return made;
}
export const moveSlot = (world, roomId, from, to) => copySlot(world, roomId, from, to, true);

// Whether a track can hold the clip: notes on an instrument track, audio on any other (and
// nothing on a group track); a return track holds envelope clips only.
export const fitsTrack = (track, slot) => !!track && !track.group && (track.ret ? slot.kind === 'env' : slot.kind !== 'env' && (slot.kind === 'midi') === !!track.instrument);

// An envelope clip of one bar for a return's slot (it moves the return's devices and mixer).
export function emptyEnvSlot(room, name = 'Envelopes') {
  return slotOf({ kind: 'env', name, loop: barQuarters(tempoOf(room)) });
}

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
    const envelopes = c.envelopes && Object.fromEntries(Object.entries(c.envelopes).map(([k, ps]) => [k, ps.map((p) => [Math.max(0, p[0] - c.offset), ...p.slice(1)])]));
    return slotOf({ kind: 'midi', name: c.name, notes, loop: len, cc: lanesIn(c.cc, c.offset, c.offset + len, -c.offset), groove: c.groove, envelopes, envLoop: c.envLoop, seq: c.offset < 1e-9 ? c.seq : undefined });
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
    envelopes: c.envelopes, envLoop: c.envLoop,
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
  return slotOf({ kind: 'midi', name, notes: [], loop: barQuarters(tempoOf(room)) });
}

// A slot's notes, its name, its loop, its gain, its groove ('' none), its clip envelopes, their
// unlinked length (0: linked), or some of its launch or follow settings:
// { notes?, name?, loop?, gain?, groove?, envelopes?, envLoop?, launch?, follow? }.
export function updateSlot(world, roomId, lane, sceneId, changes) {
  const room = roomOf(world, roomId);
  const x = room && sessionSlot(room, lane, sceneId);
  if (!x) return null;
  const defined = Object.fromEntries(Object.entries(changes).filter(([k, v]) => v != null && ['notes', 'name', 'loop', 'gain', 'cc', 'groove', 'envelopes', 'envLoop', 'seq'].includes(k)));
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
  if (slot.kind === 'env') return out;
  if (slot.kind === 'audio') {
    const f = slot.warp.on ? slot.warp.bpm / tempo.bpm : 1;
    Object.assign(out, { stretch: f, offset: slot.offset * f, len: slot.len * f, fadeIn: slot.fadeIn * f, fadeOut: slot.fadeOut * f });
  } else {
    out.notes = slot.notes.filter((n) => n.t < slot.loop).map((n) => ({ p: n.p, t: n.t * beat, d: Math.min(n.d, slot.loop - n.t) * beat, v: n.v, ...noteOdds(n) }));
    out.controls = controlSteps(slot.cc, 0, slot.loop, beat);
    const expr = noteExprSteps(slot.notes, 0, slot.loop, beat);
    if (expr.length) out.controls = [...out.controls, ...expr].sort((x, y) => x[0] - y[0]);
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
    const c = addMidiClip(world, roomId, { lane, at, len: end - at, name: x.name, notes });
    // Its envelopes keep looping as they did in the slot: with its loop, or on their own. The
    // clip starts `at - base` into the loop, so its points move back by that much.
    if (c && x.envelopes) {
      const into = ((at - base) / beat) % (x.envLoop || x.loop);
      return [updateMidi(world, c.id, { offset: into, notes: c.notes.map((n) => ({ ...n, t: n.t + into })), envelopes: x.envelopes, envLoop: x.envLoop || x.loop, groove: x.groove })];
    }
    if (c && x.groove) return [updateMidi(world, c.id, { groove: x.groove })];
    return c ? [c] : [];
  }
  const f = t.stretch;
  for (let k = first; base + k * loop < end; k++) {
    const s = base + k * loop;
    const from = Math.max(s, at);
    const to = Math.min(s + Math.min(loop, t.len), end);
    if (to - from < 1e-3) continue;
    const item = makeItem(world, roomId, { kind: 'memo', media: x.media, mime, seconds: x.seconds, takeName: 'Take 1', text: x.name, at: gridTime(tempoMapOf(roomOf(world, roomId)), from), lane });
    setWarp(world, item.id, x.warp);
    trimClip(world, item.id, { start: x.offset + (from - s) / f, end: x.offset + (to - s) / f });
    updateItem(world, item.id, { gain: x.gain, fade: { in: from === s ? x.fadeIn : 0, out: to === s + t.len ? x.fadeOut : 0 }, ...(x.envelopes ? { envelopes: x.envelopes } : {}), ...(x.envLoop ? { envLoop: x.envLoop } : {}) });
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

// Adds a MIDI effect at `index` among the MIDI effects (the end if left out), switched on.
// Only instrument tracks take them.
export function addMidiFx(world, roomId, lane, key, index) {
  if (!MIDI_FX_KEYS.includes(key)) return null;
  return insertDevice(world, roomId, lane, key, { index })?.track ?? null;
}
export function removeMidiFx(world, roomId, lane, idOrKind) {
  return removeDevice(world, roomId, lane, idOrKind);
}
export const moveMidiFx = (world, roomId, lane, idOrKind, index) => moveDevice(world, roomId, lane, idOrKind, index);

// The scale a Scale device that follows uses: the first of the track's clips that has one on.
export function clipScaleOf(world, roomId, lane) {
  // Only the clips that have a scale are normalised (a sync asks for every track).
  const raw = roomOf(world, roomId)?.midi;
  for (const m of Array.isArray(raw) ? raw : []) {
    if (!m?.id || !m.scale) continue;
    const c = normMidi(m);
    if (c.lane === lane && c.scale?.on) return c.scale;
  }
  return null;
}

// clipScaleOf for every lane at once: lane → its clip scale (lanes without one left out).
export function clipScalesOf(world, roomId) {
  const out = new Map();
  const raw = roomOf(world, roomId)?.midi;
  for (const m of Array.isArray(raw) ? raw : []) {
    if (!m?.id || !m.scale) continue;
    const c = normMidi(m);
    if (c.scale?.on && !out.has(c.lane)) out.set(c.lane, c.scale);
  }
  return out;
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

// ---- Free device chains: devices[] ----
//
//   track, return and room.master  devices?: [{ id, kind, on, ...settings }] the devices in the
//                order they run (Live's device chain): MIDI effects first (before the
//                instrument), then audio effects; any kind any number of times. `kind` is a key
//                of DEVICE_KINDS; the settings are that kind's (eqOf, compOf...), flat on the
//                device. A VST3 insert is { id, kind: 'plugin', on, slot } (its plug-in in
//                `plugins`). An Audio Effect Rack is { id, kind: 'rack', on, chains: [{ id, name,
//                volume (gain 0..4), pan, mute, solo, devices: [...] }] (up to 8), macros: [32 ×
//                { name, value 0..1, maps: [{ device (an id inside it), field, min, max, curve?
//                (-1..1, absent 0: a straight line), shape? ('s': an S-curve; absent: a power
//                curve) }] }], macroCount? (the macros shown, 1..32; absent: 8, as every song
//                from before had) }. A map onto one of the rack's own macros (device: the rack's
//                id, field 'macro<k>') is a modulation: it adds min..max to that macro.
//                Without `devices` (songs from before) the devices are read from the per-kind
//                fields and `chain`/`midiChain`, with ids equal to their kinds; those fields
//                are still written, from the first device of each kind, so older versions
//                open the song. Automation and MIDI mapping keys address a device as
//                `dev:<id>:<field>`; an id starts with its kind (`eq`, `eq-2`).
//
// Adding a kind: an entry in DEVICE_KINDS (its engine code, name, role, settings maker and the
// layout of the numbers the engine reads, ripple_engine::chain::KINDS), its automatable
// parameters (AUTOMATABLE, or `params` on the entry), and a card in app/web/lite/devices.js
// (DEVICE_CARDS). Nothing else changes: chains, racks, macros, presets, automation and the
// engine's messages are the same for every kind.

const MB_FIELDS = BANDS.flatMap((b) => ['Above', 'Ratio', 'Below', 'Up', 'Attack', 'Release', 'Gain'].map((k) => `${b}${k}`));
const EQ8_FIELDS = Array.from({ length: EQ8_BANDS }, (_, i) => [`bands.${i}.on`, [`bands.${i}.type`, EQ8_TYPES], `bands.${i}.freq`, `bands.${i}.gain`, `bands.${i}.q`]).flat();
// The engine's numbers for the free chain (ripple_engine::chain): floats per device, slots per
// owner, where device parameters' automation codes start, and racks' sizes.
export const DEVICE_FLOATS = 96;
export const DEVICE_SLOTS = 64;
export const UNIT_PARAMS_AT = 0x10000;
export const RACK_CHAINS = 8;
export const MACROS = 32;
export const MACRO_MAPS = 64;
// The macros a rack shows when it doesn't say (racks from before Live 13's 32 had 8).
export const DEFAULT_MACROS = 8;
export const INSERT_BASE = 0x8000;
const RACK_DEPTH = 3;

// ---- Racks of chains: Instrument Racks, Drum Racks, MIDI Effect Racks (Live's) ----
//
//   devices[]    { id, kind: 'synth' | 'sampler' | 'wavetable' | 'drift' | 'fm', on, ...settings }
//                an instrument track's instrument as a device (synthOf, samplerOf, wavetableOf,
//                driftOf, fmOf, flat on it), after the MIDI effects and before the audio ones.
//                Its per-kind track fields (instrument, instrumentKind, sampler, wavetable, drift,
//                fm, drums) are still written from it, so older versions play it; a song without
//                one gets it from those fields on read.
//                { id, kind: 'instrumentRack', on, name, chains: [{ id, name, volume (gain 0..4),
//                pan, mute, solo, key, vel, sel: zones { lo, hi, fadeLo, fadeHi } (0..127; a fade
//                is how many steps in from its end the level takes to reach full), devices:
//                [an instrument, ...audio devices] }] (up to INST_CHAINS), macros (as a rack's),
//                selector 0..127, variations: [{ name, values: [up to 32 macro values] }] (a
//                variation from before has 8: recalling it leaves the others), roundRobin? (true:
//                each note goes to the next chain in turn that takes it, the selector left out) }
//                in the instrument's place: a note plays every chain whose key and velocity zones
//                it falls in and whose chain-select zone holds the selector.
//                { id, kind: 'drumRack', on, name, chains (pads): [{ id, name, note (the note it
//                receives), choke 0..16, volume, pan, mute, solo, sends: [DRUM_RETURNS × 0..1],
//                devices: [an instrument (a 'drumSampler': padOf's settings), ...audio] }] (up to
//                DRUM_CHAINS), returns: [{ id, name, volume, pan, mute, devices }] (up to
//                DRUM_RETURNS), macros, selector, variations }; a pad plays its instrument at C1 (a
//                Drum Sampler) or C3 (any other). Songs from before (instrumentKind 'drums', the
//                16 pads of `drums`) read as one, a pad chain per loaded pad on notes 36..51.
//                { id, kind: 'midiRack', on, name, chains: [{ id, name, mute, solo, key, vel, sel,
//                devices: [MIDI effects] }], macros, selector, variations } among the MIDI effects.
//                A plug-in entry ({ kind: 'plugin', slot }) may sit in an Instrument or Drum Rack's
//                chain; a macro maps one of its parameters as field `param:<id>` (0..1).

export const INST_CHAINS = 16;
export const MIDI_CHAINS = 16;
export const DRUM_CHAINS = 128;
export const DRUM_RETURNS = 6;
export const MAX_VARIATIONS = 16;
// Where the engine's lanes for racks' chains start (ripple_engine::racks::CHAIN_LANE): chain c of
// track `lane`'s Instrument or Drum Rack plays as the instrument of lane chainLane(lane, c).
export const CHAIN_LANE = 0x10000;
export const CHAINS_PER_TRACK = 128;
export const chainLane = (lane, c) => CHAIN_LANE + lane * CHAINS_PER_TRACK + c;
const CHAIN_RACKS = ['instrumentRack', 'drumRack', 'midiRack'];
export const RACK_KINDS = ['rack', ...CHAIN_RACKS];
export const isRackKind = (kind) => RACK_KINDS.includes(kind);
export const isChainRack = (kind) => CHAIN_RACKS.includes(kind);
// The built-in instruments a chain (or an instrument track) can hold, as device kinds.
export const INSTRUMENT_DEVICES = [...INSTRUMENT_KINDS.filter((k) => !INSTRUMENTS[k].rack), 'drumSampler'];
export const isPlainInstrument = (kind) => INSTRUMENT_DEVICES.includes(kind);
// What plays an instrument track's notes: a built-in instrument, an Instrument Rack or a Drum Rack.
export const isInstrumentKind = (kind) => isPlainInstrument(kind) || kind === 'instrumentRack' || kind === 'drumRack';
// What runs before the instrument: MIDI effects, MIDI Effect Racks.
export const isMidiSide = (kind) => DEVICE_KINDS[kind]?.role === 'midi' || kind === 'midiRack';

// A rack of chains' kind: macros and the chain selector are its parameters.
function chainRackKind(code, name, role) {
  return {
    code, name, role, settings: (x) => ({ on: x?.on !== false }), layout: [],
    params: [...Array.from({ length: MACROS }, (_, i) => ({ field: `macro${i}`, name: `Macro ${i + 1}`, min: 0, max: 1, unit: '' })), { field: 'selector', name: 'Chain Selector', min: 0, max: 127, unit: '' }],
    floats: (x) => [...x.macros.map((m) => m.value), x.selector],
  };
}

// An automatable parameter of a kind (DEVICE_KINDS `params`).
const kp = (field, name, min, max, unit = '', log = false) => ({ field, name, min, max, unit, log });
// Round four (core/sound4.js): a meter's second number is its probe (devicesMessage hands them
// out); a Shaper's points go after its first eight numbers.
const meterKind = (code, name) => ({ code, name, role: 'audio', settings: (x) => S4.meterOf(x), layout: ['on'], floats: (x, ctx) => [x.on ? 1 : 0, ctx?.probe ?? 0] });
const RES_FIELDS = [0, 1, 2, 3].flatMap((i) => [`res.${i}.on`, `res.${i}.semis`, `res.${i}.cents`, `res.${i}.gain`]);
const MOD_PARAMS = (name) => [kp('rate', `${name} rate`, 0.01, 40, 'Hz', true), kp('amount', `${name} amount`, 0, 1), kp('offset', `${name} offset`, 0, 1)];

// ---- The built-in instruments' parameters (M19, referee gap G1) ----
//
// What automation, rack macros, clip envelopes and knob surfaces move on the built-in
// instruments. Each instrument has a holder of these numbers in its owner's engine chain
// (ripple_engine::instparams: the same fields in the same order, checked by
// core/tests/instparams.test.js) in a slot of its own past the devices' (instrumentSlots); the
// engine lays them over the instrument's settings.
const adsrParams = (path, label) => [
  kp(`${path}.attack`, `${label} attack`, 0.1, 10000, 'ms', true), kp(`${path}.decay`, `${label} decay`, 1, 20000, 'ms', true),
  kp(`${path}.sustain`, `${label} sustain`, 0, 1), kp(`${path}.release`, `${label} release`, 1, 20000, 'ms', true),
];
const INST_PARAMS = {
  synth: [
    kp('cutoff', 'Synth cutoff', 20, 20000, 'Hz', true), kp('resonance', 'Synth resonance', 0, 0.98), kp('filterEnv', 'Synth filter envelope', -8, 8, 'oct'),
    kp('mix', 'Synth osc 2', 0, 1), kp('sub', 'Synth sub', 0, 1), kp('cents', 'Synth detune', -100, 100, 'ct'),
    ...adsrParams('amp', 'Synth amp'), kp('filter.attack', 'Synth filter attack', 0.1, 10000, 'ms', true), kp('filter.decay', 'Synth filter decay', 1, 20000, 'ms', true),
    kp('gain', 'Synth volume', -48, 12, 'dB'),
  ],
  sampler: [
    kp('transpose', 'Sampler transpose', -48, 48, 'st'), kp('fine', 'Sampler fine', -100, 100, 'ct'), kp('start', 'Sampler start', 0, 1),
    kp('cutoff', 'Sampler cutoff', 20, 20000, 'Hz', true), kp('resonance', 'Sampler resonance', 0, 0.98), kp('filterEnv', 'Sampler filter envelope', -8, 8, 'oct'),
    ...adsrParams('amp', 'Sampler amp'), kp('gain', 'Sampler volume', -48, 12, 'dB'), kp('pan', 'Sampler pan', -1, 1),
  ],
  wavetable: [
    kp('osc.0.position', 'Wavetable osc 1 position', 0, 1), kp('osc.1.position', 'Wavetable osc 2 position', 0, 1),
    kp('osc.0.level', 'Wavetable osc 1 level', 0, 1), kp('osc.1.level', 'Wavetable osc 2 level', 0, 1), kp('osc.0.detune', 'Wavetable unison detune', 0, 1),
    kp('sub', 'Wavetable sub', 0, 1), kp('noise', 'Wavetable noise', 0, 1),
    kp('filter.0.cutoff', 'Wavetable filter 1 cutoff', 20, 20000, 'Hz', true), kp('filter.0.resonance', 'Wavetable filter 1 resonance', 0, 1),
    kp('filter.0.env', 'Wavetable filter 1 envelope', -8, 8, 'oct'), kp('filter.0.drive', 'Wavetable filter 1 drive', 0, 24, 'dB'),
    kp('filter.1.cutoff', 'Wavetable filter 2 cutoff', 20, 20000, 'Hz', true), kp('filter.1.resonance', 'Wavetable filter 2 resonance', 0, 1),
    ...adsrParams('env.0', 'Wavetable amp'), kp('lfo.0.rate', 'Wavetable LFO 1 rate', 0.01, 40, 'Hz', true), kp('lfo.1.rate', 'Wavetable LFO 2 rate', 0.01, 40, 'Hz', true),
    kp('mods.0.amount', 'Wavetable mod 1 amount', -1, 1), kp('mods.1.amount', 'Wavetable mod 2 amount', -1, 1), kp('gain', 'Wavetable volume', -48, 12, 'dB'),
  ],
  drift: [
    kp('shape', 'Drift shape', 0, 1), kp('detune', 'Drift osc 2 detune', -12, 12, 'st'), kp('level1', 'Drift osc 1 level', 0, 1), kp('level2', 'Drift osc 2 level', 0, 1),
    kp('noise', 'Drift noise', 0, 1), kp('cutoff', 'Drift cutoff', 20, 20000, 'Hz', true), kp('resonance', 'Drift resonance', 0, 1), kp('hp', 'Drift high pass', 10, 2000, 'Hz', true),
    kp('envAmount', 'Drift filter envelope', -1, 1), kp('drift', 'Drift drift', 0, 1), kp('lfoRate', 'Drift LFO rate', 0.01, 40, 'Hz', true), kp('lfoAmount', 'Drift LFO amount', 0, 1),
    kp('modAmount', 'Drift mod amount', -1, 1), ...adsrParams('amp', 'Drift amp'), kp('glide', 'Drift glide', 0, 5000, 'ms'), kp('spread', 'Drift spread', 0, 1),
    kp('gain', 'Drift volume', -60, 12, 'dB'),
  ],
  fm: [
    ...[0, 1, 2, 3].map((k) => kp(`ops.${k}.level`, `FM operator ${k + 1} level`, 0, 1)),
    ...[1, 2, 3].map((k) => kp(`ops.${k}.ratio`, `FM operator ${k + 1} ratio`, 0.5, 48, '', true)),
    kp('feedback', 'FM feedback', 0, 1), kp('cutoff', 'FM cutoff', 20, 20000, 'Hz', true), kp('resonance', 'FM resonance', 0, 1),
    kp('filterEnv', 'FM filter envelope', -1, 1), kp('lfoRate', 'FM vibrato rate', 0.01, 40, 'Hz', true), kp('vibrato', 'FM vibrato', 0, 2, 'st'),
    kp('glide', 'FM glide', 0, 5000, 'ms'), kp('gain', 'FM volume', -60, 12, 'dB'),
  ],
  drumSampler: [
    kp('tune', 'Drum Sampler tune', -48, 48, 'st'), kp('gain', 'Drum Sampler volume', -48, 12, 'dB'), kp('pan', 'Drum Sampler pan', -1, 1),
    kp('start', 'Drum Sampler start', 0, 1), ...adsrParams('amp', 'Drum Sampler amp'),
  ],
};
// A built-in instrument's kind: its holder's code, and its parameters as its layout.
function instrumentKind(code, name, settings, params) {
  return { code, name, role: 'instrument', settings, layout: params.map((p) => p.field), params };
}

// The built-in kinds (a device in a module of its own registers itself: core/devices/).
Object.assign(DEVICE_KINDS, {
  eq: { code: 1, name: 'EQ', role: 'audio', settings: (x) => eqOf(x), layout: ['on', 'cut', 'lowFreq', 'low', 'midFreq', 'mid', 'midQ', 'highFreq', 'high'] },
  // A compressor's and a gate's last number is the track sidechain it hears (1 + its index in
  // sidechainsOf), 0 for its own sound.
  comp: { code: 2, name: 'Compressor', role: 'audio', settings: (x) => compOf(x), layout: ['on', 'threshold', 'ratio', 'attack', 'release', 'knee', 'makeup'], floats: (x, ctx, v) => [...v, ctx?.key ?? 0] },
  saturator: { code: 3, name: 'Saturator', role: 'audio', settings: (x) => saturatorOf(x), layout: ['on', ['curve', CURVES], 'drive', 'tone', 'mix', 'output', 'oversample'] },
  gate: { code: 4, name: 'Gate', role: 'audio', settings: (x) => gateOf(x), layout: ['on', 'threshold', 'return', 'range', 'attack', 'hold', 'release'], floats: (x, ctx, v) => [...v, ctx?.key ?? 0] },
  utility: { code: 5, name: 'Utility', role: 'audio', settings: (x) => utilityOf(x), layout: ['on', 'gain', 'width', 'bassMono', 'mono', 'invertLeft', 'invertRight', 'dc'] },
  reverb: { code: 6, name: 'Reverb', role: 'audio', settings: (x, wet) => reverbOf(x, wet), layout: ['on', 'size', 'damp', 'width', 'predelay', 'mix'] },
  delay: {
    code: 7, name: 'Delay', role: 'audio', settings: (x, wet) => delayOf(x, wet), layout: ['on', 'sync', 'beats', 'time', 'feedback', 'pingPong', 'tone', 'mix'],
    // Automating the time takes it off the tempo, as the fixed device's automation did.
    floats: (x, ctx, v) => { if (ctx?.automated?.has('time')) v[1] = 0; return v; },
  },
  autoFilter: { code: 8, name: 'Auto Filter', role: 'audio', settings: (x) => autoFilterOf(x), layout: ['on', ['type', FILTER_TYPES], 'cutoff', 'resonance', 'drive', 'lfoAmount', ['lfoShape', LFO_SHAPES], 'lfoSync', 'lfoRate', 'lfoBeats', 'lfoStereo', 'envAmount', 'envAttack', 'envRelease', 'mix'] },
  chorus: { code: 9, name: 'Chorus', role: 'audio', settings: (x) => chorusOf(x), layout: ['on', 'ensemble', 'rate', 'depth', 'feedback', 'mix', 'vibrato'] },
  phaser: { code: 10, name: 'Phaser', role: 'audio', settings: (x) => phaserOf(x), layout: ['on', 'poles', 'freq', 'rate', 'sync', 'beats', 'depth', 'feedback', 'mix', ['mode', PHASER_MODES], 'time'] },
  multiband: { code: 11, name: 'Multiband', role: 'audio', settings: (x) => multibandOf(x), layout: ['on', 'lowFreq', 'highFreq', 'amount', 'output', ...MB_FIELDS] },
  glue: { code: 12, name: 'Glue Compressor', role: 'audio', settings: (x) => glueOf(x), layout: ['on', 'threshold', 'ratio', 'attack', 'release', 'makeup', 'range', 'clip', 'mix'] },
  limiter: { code: 13, name: 'Limiter', role: 'audio', settings: (x) => trackLimiterOf(x), layout: ['on', 'gain', 'ceiling', 'release'] },
  eq8: { code: 14, name: 'EQ Eight', role: 'audio', settings: (x) => eq8Of(x), layout: ['on', 'output', ...EQ8_FIELDS] },
  redux: { code: 15, name: 'Redux', role: 'audio', settings: (x) => reduxOf(x), layout: ['on', 'bits', 'rate', 'mix'] },
  // Effects round two (ripple_engine::fx2): each layout is its settings' from_floats order.
  echo: {
    code: 16, name: 'Echo', role: 'audio', settings: (x) => echoOf(x),
    layout: ['on', 'sync', 'beatsL', 'beatsR', 'timeL', 'timeR', 'link', 'feedback', 'input', ['mode', ECHO_MODES], 'highPass', 'lowPass', 'resonance', 'wow', 'flutter', 'rate', 'noise', 'reverb', 'decay', 'reverbLoop', 'duck', 'duckRelease', 'width', 'mix', 'output'],
    params: [
      kp('feedback', 'Echo feedback', 0, 1.1), kp('lowPass', 'Echo low pass', 200, 20000, 'Hz', true), kp('highPass', 'Echo high pass', 20, 4000, 'Hz', true),
      kp('wow', 'Echo wow', 0, 1), kp('reverb', 'Echo reverb', 0, 1), kp('mix', 'Echo dry/wet', 0, 1),
    ],
  },
  drumBuss: {
    code: 17, name: 'Drum Buss', role: 'audio', settings: (x) => drumBussOf(x),
    layout: ['on', 'trim', 'comp', 'drive', ['driveType', DRUM_BUSS_DRIVES], 'crunch', 'damp', 'transients', 'boom', 'boomFreq', 'boomDecay', 'mix', 'output'],
    params: [
      kp('drive', 'Drum Buss drive', 0, 1), kp('crunch', 'Drum Buss crunch', 0, 1), kp('damp', 'Drum Buss damp', 500, 20000, 'Hz', true),
      kp('transients', 'Drum Buss transients', -1, 1), kp('boom', 'Drum Buss boom', 0, 1), kp('mix', 'Drum Buss dry/wet', 0, 1),
    ],
  },
  roar: {
    code: 18, name: 'Roar', role: 'audio', settings: (x) => roarOf(x),
    layout: ['on', ['routing', ROAR_ROUTINGS], 'input', 'oversample',
      ...[1, 2, 3].flatMap((n) => [`on${n}`, [`shape${n}`, ROAR_SHAPES], `drive${n}`, `bias${n}`, [`filter${n}`, ROAR_FILTERS], `freq${n}`, `res${n}`, `level${n}`]),
      'feedback', 'fbTime', 'fbSync', 'fbBeats', 'fbFreq', 'lowFreq', 'highFreq', 'comp', 'output', 'mix'],
    params: [
      kp('input', 'Roar input', -24, 24, 'dB'), kp('drive1', 'Roar drive', -12, 48, 'dB'), kp('freq1', 'Roar filter', 20, 20000, 'Hz', true),
      kp('feedback', 'Roar feedback', 0, 1), kp('mix', 'Roar dry/wet', 0, 1),
    ],
  },
  shifter: {
    code: 19, name: 'Shifter', role: 'audio', settings: (x) => shifterOf(x),
    layout: ['on', ['mode', SHIFTER_MODES], 'pitch', 'fine', 'window', 'freq', 'wide', 'feedback', 'lfoAmount', 'lfoRate', 'mix'],
    params: [kp('pitch', 'Shifter pitch', -24, 24, 'st'), kp('freq', 'Shifter frequency', -5000, 5000, 'Hz'), kp('mix', 'Shifter dry/wet', 0, 1)],
  },
  vocoder: {
    code: 20, name: 'Vocoder', role: 'audio', settings: (x) => vocoderOf(x),
    layout: ['on', ['carrier', VOCODER_CARRIERS], 'bands', 'low', 'high', 'bandwidth', 'formant', 'attack', 'release', 'pitch', 'unvoiced', 'depth', 'mix', 'output', 'sensitivity', 'trackLow', 'trackHigh', 'enhance'],
    params: [kp('formant', 'Vocoder formant', -12, 12, 'st'), kp('depth', 'Vocoder depth', 0, 1), kp('mix', 'Vocoder dry/wet', 0, 1), kp('unvoiced', 'Vocoder unvoiced', 0, 1), kp('sensitivity', 'Vocoder sensitivity', 0, 1)],
    // Then the track sidechain it hears as its carrier (1 + its index in sidechainsOf), 0 none.
    floats: (x, ctx, v) => [...v, ctx?.key ?? 0],
  },
  hybrid: {
    code: 21, name: 'Hybrid Reverb', role: 'audio', settings: (x) => hybridOf(x),
    layout: ['on', ['space', HYBRID_KINDS], 'decay', 'size', 'damp', 'predelay', 'width', 'lowCut', 'highCut', 'blend', 'mix', 'output'],
    params: [kp('predelay', 'Hybrid pre-delay', 0, 300, 'ms'), kp('blend', 'Hybrid blend', 0, 1), kp('mix', 'Hybrid dry/wet', 0, 1)],
  },
  // Effects round three (ripple_engine::fx3, codes 22..29).
  // autoPan: core/devices/auto-pan.js (the reference device module).
  beatRepeat: {
    code: 23, name: 'Beat Repeat', role: 'audio', settings: (x) => beatRepeatOf(x),
    layout: ['on', 'interval', 'offset', 'grid', 'variation', 'auto', 'chance', 'gate', 'pitch', 'pitchDecay', 'filter', 'freq', 'width', 'volume', 'decay', ['mixMode', REPEAT_MIXES], 'repeat'],
    params: [kp('chance', 'Beat Repeat chance', 0, 1), kp('variation', 'Beat Repeat variation', 0, 10), kp('pitch', 'Beat Repeat pitch', -48, 0, 'st'), kp('decay', 'Beat Repeat decay', 0, 1), kp('freq', 'Beat Repeat filter', 50, 18000, 'Hz', true), kp('volume', 'Beat Repeat volume', -36, 6, 'dB'), kp('repeat', 'Beat Repeat repeat', 0, 1)],
  },
  grainDelay: {
    code: 24, name: 'Grain Delay', role: 'audio', settings: (x) => grainDelayOf(x),
    layout: ['on', 'sync', 'beats', 'time', 'freq', 'pitch', 'random', 'spray', 'feedback', 'mix'],
    params: [kp('time', 'Grain Delay time', 1, 2000, 'ms', true), kp('freq', 'Grain Delay frequency', 1, 150, 'Hz', true), kp('pitch', 'Grain Delay pitch', -36, 12, 'st'), kp('random', 'Grain Delay random pitch', 0, 1), kp('spray', 'Grain Delay spray', 0, 500, 'ms'), kp('feedback', 'Grain Delay feedback', 0, 0.95), kp('mix', 'Grain Delay dry/wet', 0, 1)],
  },
  amp: {
    code: 25, name: 'Amp', role: 'audio', settings: (x) => ampOf(x),
    layout: ['on', ['model', AMP_MODELS], 'gain', 'bass', 'middle', 'treble', 'presence', 'volume', 'output', 'mix'],
    params: [kp('gain', 'Amp gain', 0, 1), kp('bass', 'Amp bass', 0, 1), kp('middle', 'Amp middle', 0, 1), kp('treble', 'Amp treble', 0, 1), kp('presence', 'Amp presence', 0, 1), kp('volume', 'Amp volume', 0, 1), kp('mix', 'Amp dry/wet', 0, 1)],
  },
  cabinet: {
    code: 26, name: 'Cabinet', role: 'audio', settings: (x) => cabinetOf(x),
    layout: ['on', ['speaker', CABINET_SPEAKERS], ['mic', CABINET_MICS], ['position', CABINET_POSITIONS], 'mix', 'output'],
    params: [kp('mix', 'Cabinet dry/wet', 0, 1), kp('output', 'Cabinet output', -36, 12, 'dB')],
  },
  corpus: {
    code: 27, name: 'Corpus', role: 'audio', settings: (x) => corpusOf(x),
    layout: ['on', ['body', CORPUS_BODIES], 'freq', 'fine', 'decay', 'material', 'inharmonic', 'ratio', 'hit', 'listenL', 'listenR', 'brightness', 'bleed', 'filterFreq', 'filterWidth', 'gain', 'mix'],
    params: [kp('freq', 'Corpus tune', 20, 4000, 'Hz', true), kp('decay', 'Corpus decay', 0, 1), kp('material', 'Corpus material', 0, 1), kp('hit', 'Corpus hit', 0, 1), kp('brightness', 'Corpus brightness', -1, 1), kp('inharmonic', 'Corpus inharmonics', -1, 1), kp('mix', 'Corpus dry/wet', 0, 1)],
  },
  spectralResonator: {
    code: 28, name: 'Spectral Resonator', role: 'audio', settings: (x) => spectralResonatorOf(x),
    layout: ['on', 'pitch', 'decay', 'harmonics', 'stretch', 'shift', 'tilt', 'sharpness', 'unison', 'detune', 'mix'],
    params: [kp('pitch', 'Spectral Resonator pitch', 24, 108, 'st'), kp('decay', 'Spectral Resonator decay', 10, 20000, 'ms', true), kp('stretch', 'Spectral Resonator stretch', -1, 1), kp('shift', 'Spectral Resonator shift', -24, 24, 'st'), kp('mix', 'Spectral Resonator dry/wet', 0, 1)],
  },
  spectralTime: {
    code: 29, name: 'Spectral Time', role: 'audio', settings: (x) => spectralTimeOf(x),
    layout: ['on', 'freeze', 'retrigger', 'freezeBeats', 'fade', 'delay', 'sync', 'beats', 'time', 'feedback', 'tilt', 'spray', 'mask', 'shift', 'stereo', 'delayMix', 'mix'],
    params: [kp('freeze', 'Spectral Time freeze', 0, 1), kp('time', 'Spectral Time delay', 20, 2000, 'ms', true), kp('feedback', 'Spectral Time feedback', 0, 0.95), kp('tilt', 'Spectral Time tilt', -1, 1), kp('spray', 'Spectral Time spray', 0, 1), kp('shift', 'Spectral Time shift', -1000, 1000, 'Hz'), kp('mix', 'Spectral Time dry/wet', 0, 1)],
  },
  // Round four (core/sound4.js; engine fx4.rs and modulators.rs, codes from 78: 68..77 are kept
  // for instruments' kinds).
  pedal: {
    code: 78, name: 'Pedal', role: 'audio', settings: (x) => S4.pedalOf(x),
    layout: ['on', ['type', S4.PEDAL_KINDS], 'gain', 'output', 'bass', 'mid', ['midFreq', S4.PEDAL_MIDS], 'treble', 'sub', 'mix'],
    params: [kp('gain', 'Pedal gain', 0, 1), kp('output', 'Pedal output', -36, 12, 'dB'), kp('bass', 'Pedal bass', -1, 1), kp('mid', 'Pedal mid', -1, 1), kp('treble', 'Pedal treble', -1, 1), kp('mix', 'Pedal dry/wet', 0, 1)],
  },
  erosion: {
    code: 79, name: 'Erosion', role: 'audio', settings: (x) => S4.erosionOf(x),
    layout: ['on', ['mode', S4.EROSION_MODES], 'freq', 'width', 'amount'],
    params: [kp('freq', 'Erosion frequency', 800, 18000, 'Hz', true), kp('width', 'Erosion width', 0.01, 1), kp('amount', 'Erosion amount', 0, 1)],
  },
  vinyl: {
    code: 80, name: 'Vinyl Distortion', role: 'audio', settings: (x) => S4.vinylOf(x),
    layout: ['on', 'traceDrive', 'traceFreq', 'traceWidth', 'pinchDrive', 'pinchFreq', 'pinchWidth', 'pinchSoft', 'pinchStereo', 'crackle', 'density'],
    params: [kp('traceDrive', 'Vinyl tracing drive', 0, 1), kp('traceFreq', 'Vinyl tracing frequency', 50, 18000, 'Hz', true), kp('pinchDrive', 'Vinyl pinch drive', 0, 1), kp('pinchFreq', 'Vinyl pinch frequency', 50, 18000, 'Hz', true), kp('crackle', 'Vinyl crackle', 0, 1), kp('density', 'Vinyl crackle density', 0, 1)],
  },
  resonators: {
    code: 81, name: 'Resonators', role: 'audio', settings: (x) => S4.resonatorsOf(x),
    layout: ['on', ['filter', S4.RESONATOR_FILTERS], 'filterFreq', 'modeB', 'decay', 'color', 'width', 'note', 'fine', 'gain1', ...RES_FIELDS, 'mix', 'output'],
    params: [kp('filterFreq', 'Resonators filter', 20, 18000, 'Hz', true), kp('decay', 'Resonators decay', 0, 1), kp('color', 'Resonators color', 0, 1), kp('width', 'Resonators width', 0, 1), kp('note', 'Resonators note', 24, 108, 'st'), kp('mix', 'Resonators dry/wet', 0, 1)],
  },
  spectrum: meterKind(82, 'Spectrum'),
  tuner: meterKind(83, 'Tuner'),
  lfo: {
    code: 84, name: 'LFO', role: 'audio', settings: (x) => S4.lfoOf(x),
    layout: ['on', ['wave', S4.LFO_WAVES], 'sync', 'rate', 'beats', 'amount', 'offset', 'jitter', 'smooth', 'invert'],
    params: [...MOD_PARAMS('LFO'), kp('jitter', 'LFO jitter', 0, 1), kp('smooth', 'LFO smooth', 0, 1)],
  },
  envFollower: {
    code: 85, name: 'Envelope Follower', role: 'audio', settings: (x) => S4.envFollowerOf(x),
    layout: ['on', 'gain', 'rise', 'fall', 'amount', 'invert'],
    params: [kp('gain', 'Envelope Follower gain', -24, 24, 'dB'), kp('rise', 'Envelope Follower rise', 0.1, 1000, 'ms', true), kp('fall', 'Envelope Follower fall', 1, 5000, 'ms', true), kp('amount', 'Envelope Follower amount', 0, 1)],
  },
  shaper: {
    code: 86, name: 'Shaper', role: 'audio', settings: (x) => S4.shaperOf(x),
    layout: ['on', 'sync', 'rate', 'beats', 'amount', 'offset', 'count', 'smooth'],
    params: MOD_PARAMS('Shaper'),
    floats: (x, ctx, v) => [...v.slice(0, 6), x.points.length, x.smooth, ...x.points.flatMap((p) => [p.x, p.y]), ...new Array(2 * (S4.SHAPER_POINTS - x.points.length)).fill(0)],
  },
  midiArp: { code: 32, name: 'Arpeggiator', role: 'midi', settings: (x) => MIDI_FX_SETTINGS.midiArp(x), layout: ['on', ['style', ARP_STYLES], 'rate', 'gate', 'octaves', 'hold'] },
  midiChord: { code: 33, name: 'Chord', role: 'midi', settings: (x) => MIDI_FX_SETTINGS.midiChord(x), layout: ['on', 'shifts.0', 'shifts.1', 'shifts.2', 'shifts.3', 'shifts.4', 'shifts.5'] },
  midiScale: {
    code: 34, name: 'Scale', role: 'midi', settings: (x) => MIDI_FX_SETTINGS.midiScale(x), layout: ['on', 'root', 'mode'],
    // A Scale that follows takes the track's clip scale (clipScaleOf); the mode goes as a mask.
    floats: (x, ctx) => { const key = x.follow && ctx?.clipScale ? ctx.clipScale : x; return [x.on ? 1 : 0, key.root, scaleMask(key.mode)]; },
  },
  midiLength: { code: 35, name: 'Note Length', role: 'midi', settings: (x) => MIDI_FX_SETTINGS.midiLength(x), layout: ['on', 'beats'] },
  midiRandom: { code: 36, name: 'Random', role: 'midi', settings: (x) => MIDI_FX_SETTINGS.midiRandom(x), layout: ['on', 'chance', 'choices', 'interval', 'direction'] },
  midiVelocity: { code: 37, name: 'Velocity', role: 'midi', settings: (x) => MIDI_FX_SETTINGS.midiVelocity(x), layout: ['on', 'drive', 'low', 'high', 'random'] },
  rack: {
    code: 64, name: 'Audio Effect Rack', role: 'rack', settings: (x) => ({ on: x?.on !== false }), layout: [],
    params: Array.from({ length: MACROS }, (_, i) => ({ field: `macro${i}`, name: `Macro ${i + 1}`, min: 0, max: 1, unit: '' })),
    // The macros, then per chain volume, pan, mute, solo, then the split
    // (ripple_engine::chain::RACK_FLOATS, SPLIT_AT).
    floats: (x) => [
      ...x.macros.map((m) => m.value),
      ...Array.from({ length: RACK_CHAINS }, (_, i) => { const c = x.chains[i]; return c ? [c.volume, c.pan, c.mute ? 1 : 0, c.solo ? 1 : 0] : [1, 0, 0, 0]; }).flat(),
      ...TS.splitFloats(x.split),
    ],
  },
  // Racks of chains (core/lite.js "Racks of chains"; ripple_engine::racks): their numbers are
  // the macros, then the chain selector (ripple_engine::chain::CHAIN_RACK_FLOATS).
  instrumentRack: chainRackKind(65, 'Instrument Rack', 'instrumentRack'),
  drumRack: chainRackKind(66, 'Drum Rack', 'instrumentRack'),
  midiRack: chainRackKind(67, 'MIDI Effect Rack', 'midiRack'),
  // The built-in instruments as devices (an instrument track's instrument, or one in a rack's
  // chain). The engine plays them as the track's instrument or a chain lane's
  // (instrumentTargets), with their per-kind settings; their code is their parameters' holder
  // (instrumentKind).
  synth: instrumentKind(96, 'Synth', (x) => ({ on: x?.on !== false, ...synthOf(x) }), INST_PARAMS.synth),
  sampler: instrumentKind(97, 'Sampler', (x) => ({ on: x?.on !== false, ...samplerOf(x) }), INST_PARAMS.sampler),
  wavetable: instrumentKind(98, 'Wavetable', (x) => ({ on: x?.on !== false, ...wavetableOf(x) }), INST_PARAMS.wavetable),
  drift: instrumentKind(99, 'Drift', (x) => ({ on: x?.on !== false, ...driftOf(x) }), INST_PARAMS.drift),
  fm: instrumentKind(100, 'FM', (x) => ({ on: x?.on !== false, ...fmOf(x) }), INST_PARAMS.fm),
  // The registered instruments' (Analog, Electric, Drum Synth, ...) are written by their
  // modules (core/devices/registry.js registerInstrument).
  drumSampler: instrumentKind(101, 'Drum Sampler', (x) => ({ on: x?.on !== false, ...drumSamplerOf(x) }), INST_PARAMS.drumSampler),
  plugin: { code: null, name: 'Plug-in', role: 'plugin', settings: (x) => ({ on: x?.on !== false }), layout: [] },
});
export const isMidiKind = (kind) => DEVICE_KINDS[kind]?.role === 'midi';
// What a device is called on its card: a rack its name, others their kind's ("Compressor 2"
// for a second one, by its id).
export function deviceName(d) {
  if (isRackKind(d?.kind)) return d.name || DEVICE_KINDS[d.kind].name;
  const base = DEVICE_KINDS[d?.kind]?.name || 'Device';
  const n = /-(\d+)$/.exec(d?.id || '');
  return n ? `${base} ${n[1]}` : base;
}
// The kinds a person adds from the "+" menu: audio effects, then MIDI effects.
// In code order (the order they were made in), wherever their kind was registered.
const byCode = (role) => Object.keys(DEVICE_KINDS).filter((k) => DEVICE_KINDS[k].role === role).sort((a, b) => DEVICE_KINDS[a].code - DEVICE_KINDS[b].code);
export const AUDIO_KINDS = byCode('audio');
export const MIDI_KINDS = byCode('midi');

// A dotted path's parts, split once (deviceFloats reads every device's layout on each sync).
const PATH_PARTS = new Map();
const getPath = (o, path) => {
  let parts = PATH_PARTS.get(path);
  if (!parts) PATH_PARTS.set(path, (parts = path.split('.')));
  let a = o;
  for (const k of parts) {
    if (a == null) return a;
    a = a[k];
  }
  return a;
};
// The change to a device that sets the setting at a dotted path ('cutoff', 'amp.attack',
// 'ops.1.level') to v: its top key with what is under it copied (setDevice merges top keys).
export function pathChange(d, path, v) {
  const [k, ...rest] = path.split('.');
  if (!rest.length) return { [k]: v };
  const inner = (o, parts) => {
    if (!parts.length) return v;
    const [h, ...t] = parts;
    if (Array.isArray(o)) return o.map((x, i) => (String(i) === h ? inner(x, t) : x));
    return { ...(o || {}), [h]: inner(o?.[h], t) };
  };
  return { [k]: inner(d?.[k], rest) };
}
// A device's automatable parameters: { field, name, min, max, unit, log }.
export function kindParams(kind) {
  const k = DEVICE_KINDS[kind];
  if (!k) return [];
  return k.params || AUTOMATABLE.filter((a) => a.device === kind).map(({ field, name, min, max, unit, log }) => ({ field, name, min, max, unit, log }));
}
// One device's automatable parameters: its kind's, a rack's macros cut to the ones it shows.
export function deviceParams(d) {
  const all = kindParams(d?.kind);
  if (!isRackKind(d?.kind)) return all;
  const n = macroCountOf(d);
  return all.filter((p) => { const k = macroIndexOf(p.field); return k == null || k < n; });
}
// Where a setting sits in its kind's numbers (-1 if it isn't one); a rack's macro n is n.
export function layoutIndex(kind, field) {
  if (CHAIN_RACKS.includes(kind) && field === 'selector') return MACROS;
  if (isRackKind(kind)) { const m = /^macro(\d+)$/.exec(field); return m && Number(m[1]) < MACROS ? Number(m[1]) : -1; }
  return (DEVICE_KINDS[kind]?.layout || []).findIndex((e) => (Array.isArray(e) ? e[0] : e) === field);
}
// A device's settings as the numbers the engine reads (ripple_engine::chain::KINDS). ctx:
// { clipScale, automated: Set of fields } where a kind needs them.
export function deviceFloats(d, ctx = null) {
  const k = DEVICE_KINDS[d.kind];
  if (!k) return [];
  const v = k.layout.map((e) => {
    const [path, list] = Array.isArray(e) ? e : [e, null];
    const x = path === 'on' ? d.on : getPath(d, path);
    if (list) return Math.max(0, list.indexOf(x));
    return typeof x === 'boolean' ? (x ? 1 : 0) : num(x, 0);
  });
  return k.floats ? k.floats(d, ctx, v) : v;
}

const ID = /^[A-Za-z][\w.-]{0,47}$/;
// The kind a device id names (ids start with their kind).
export const kindOfId = (id) => (typeof id === 'string' ? id.split('-')[0] : null);
const DEV_KEY = /^dev:([A-Za-z][\w.-]{0,47}):([A-Za-z][\w.]{0,31})$/;
export const devKey = (id, field) => `dev:${id}:${field}`;
export function devOfKey(key) {
  const m = DEV_KEY.exec(key);
  return m ? { id: m[1], field: m[2] } : null;
}
function devInfo(key) {
  const p = devOfKey(key);
  if (!p) return null;
  const kind = kindOfId(p.id);
  const a = kindParams(kind).find((x) => x.field === p.field);
  return a ? { key, ...a, device: kind, devId: p.id } : null;
}

function rackChainOf(c, i, wet, ids, depth) {
  return {
    id: typeof c?.id === 'string' && ID.test(c.id) ? c.id : `chain${i + 1}`,
    name: nameOf(c?.name) || `Chain ${i + 1}`,
    volume: clamp(num(c?.volume, 1), 0, 4),
    pan: clamp(num(c?.pan, 0), -1, 1),
    mute: !!c?.mute,
    solo: !!c?.solo,
    devices: listOf(c?.devices, wet, ids, depth + 1).filter((d) => d.kind !== 'plugin' && !isMidiKind(d.kind)),
  };
}
function macroOf(m, i) {
  return {
    name: nameOf(m?.name) || `Macro ${i + 1}`,
    value: clamp(num(m?.value, 0), 0, 1),
    maps: (Array.isArray(m?.maps) ? m.maps : []).filter((x) => typeof x?.device === 'string' && typeof x?.field === 'string')
      .slice(0, MACRO_MAPS).map(macroMapOf),
  };
}
// One macro mapping, made valid: its curve and shape only when they bend it.
function macroMapOf(x) {
  const out = { device: x.device, field: x.field, min: num(x.min, 0), max: num(x.max, 1) };
  const curve = clamp(num(x.curve, 0), -1, 1);
  if (curve) out.curve = curve;
  if (x.shape === 's') out.shape = 's';
  return out;
}
// A rack's macros as saved (up to 32; a song from before has 8), and how many it shows.
const macrosOf = (d) => Array.from({ length: MACROS }, (_, i) => macroOf(Array.isArray(d.macros) ? d.macros[i] : null, i));
export const macroCountOf = (r) => clamp(Math.round(num(r?.macroCount, DEFAULT_MACROS)), 1, MACROS);
const withMacroCount = (out, d) => {
  const n = macroCountOf(d);
  if (n !== DEFAULT_MACROS) out.macroCount = n;
  return out;
};

// One device as saved, made valid (null when it isn't one). `ids` collects the ids seen, so a
// repeat is dropped; `wet`: a return's defaults (its reverb and delay all wet).
export function deviceOf(d, wet = false, ids = new Set(), depth = 0) {
  const out = deviceBodyOf(d, wet, ids, depth);
  // Its song-unique key (uidsFix), kept as saved.
  if (out && out.kind !== 'plugin' && isUid(d.uid)) out.uid = d.uid;
  return out;
}
function deviceBodyOf(d, wet, ids, depth) {
  const k = DEVICE_KINDS[d?.kind];
  if (!k || typeof d.id !== 'string' || !ID.test(d.id) || ids.has(d.id)) return null;
  ids.add(d.id);
  if (d.kind === 'plugin') {
    const out = { id: d.id, kind: 'plugin', on: d.on !== false, slot: clamp(Math.round(num(d.slot, 0)), 0, INSERTS - 1) };
    // W1: the tracks its sidechain input hears (as a compressor's sidechain), if any.
    if (d.sidechain && typeof d.sidechain === 'object') out.sidechain = sidechainOf(d.sidechain);
    return out;
  }
  if (CHAIN_RACKS.includes(d.kind)) return chainRackOf(d, wet, ids, depth);
  if (d.kind === 'rack') {
    if (depth >= RACK_DEPTH) return null;
    const chains = (Array.isArray(d.chains) ? d.chains : []).slice(0, RACK_CHAINS).map((c, i) => rackChainOf(c, i, wet, ids, depth));
    const out = withMacroCount({ id: d.id, kind: 'rack', on: d.on !== false, name: nameOf(d.name) || 'Audio Effect Rack', chains, macros: macrosOf(d) }, d);
    // A Multiband or Mid-Side Rack (core/tension.js splitOf); absent: its chains run in parallel.
    const split = TS.splitOf(d.split);
    if (split) out.split = split;
    return out;
  }
  const s = k.settings(d, wet);
  const out = { id: d.id, kind: d.kind, ...s, on: d.on == null ? s.on : !!d.on };
  if (KEYED_KINDS.includes(d.kind) && d.sidechain && typeof d.sidechain === 'object') out.sidechain = sidechainOf(d.sidechain);
  // A Vocoder saved with a carrier track of its own (`source`, `sourcePre`) has it as its sidechain.
  else if (d.kind === 'vocoder' && laneOrNull(d.source) != null) out.sidechain = sidechainOf({ from: [d.source], pre: d.sourcePre });
  return out;
}
function listOf(list, wet, ids, depth = 0) {
  return (Array.isArray(list) ? list : []).map((d) => deviceOf(d, wet, ids, depth)).filter(Boolean);
}

// A rack's chains (a Drum Rack's return chains after its pads), and a rack with them replaced.
export const subChains = (d) => (d.kind === 'drumRack' ? [...d.chains, ...(d.returns || [])] : d.chains || []);
export function withSubChains(d, list) {
  if (d.kind !== 'drumRack') return { ...d, chains: list };
  const n = d.chains.length;
  return { ...d, chains: list.slice(0, n), returns: list.slice(n) };
}
// Every plug-in entry of a chain, inside racks too.
export function allPlugins(list) {
  const out = [];
  const walk = (l) => { for (const d of l || []) { if (d.kind === 'plugin') out.push(d); else if (isRackKind(d.kind)) for (const c of subChains(d)) walk(c.devices); } };
  walk(list);
  return out;
}

// A Drum Sampler's settings: a pad's (padOf), without the choke group (its chain has that).
export function drumSamplerOf(x) {
  const { choke, ...p } = padOf(x);
  return p;
}
// A zone (0..127): lo..hi, with fades inside its ends that fit it.
export function zoneRangeOf(z, lo = 0, hi = 127) {
  const k = (v, d) => clamp(Math.round(num(v, d)), 0, 127);
  const a = k(z?.lo, lo), b = Math.max(a, k(z?.hi, hi));
  return { lo: a, hi: b, fadeLo: clamp(Math.round(num(z?.fadeLo, 0)), 0, b - a), fadeHi: clamp(Math.round(num(z?.fadeHi, 0)), 0, b - a) };
}
// Variations keep as many values as they were stored with (8 from before 32 macros; recalling
// one leaves the macros past them as they are).
function variationsOf(v) {
  return (Array.isArray(v) ? v : []).slice(0, MAX_VARIATIONS).map((x, i) => ({
    name: nameOf(x?.name) || `Variation ${i + 1}`,
    values: (Array.isArray(x?.values) ? x.values : []).slice(0, MACROS).map((y) => clamp(num(y, 0), 0, 1)),
  }));
}
const chainIdOf = (c, i) => (typeof c?.id === 'string' && ID.test(c.id) ? c.id : `chain${i + 1}`);
// One chain of an Instrument, Drum or MIDI Effect Rack, made valid.
function rackChainOfKind(kind, c, i, wet, ids) {
  const base = {
    id: chainIdOf(c, i), name: nameOf(c?.name) || (kind === 'drumRack' ? noteName(clamp(Math.round(num(c?.note, 36 + i)), 0, 127)) : `Chain ${i + 1}`),
    volume: clamp(num(c?.volume, 1), 0, 4), pan: clamp(num(c?.pan, 0), -1, 1), mute: !!c?.mute, solo: !!c?.solo,
  };
  const all = listOf(c?.devices, wet, ids, 1);
  if (kind === 'midiRack') return { ...base, key: zoneRangeOf(c?.key), vel: zoneRangeOf(c?.vel, 1), sel: zoneRangeOf(c?.sel), devices: all.filter((d) => isMidiKind(d.kind)) };
  const inst = all.find((d) => isPlainInstrument(d.kind) && (kind === 'drumRack' || d.kind !== 'drumSampler'));
  const fx = all.filter((d) => ['audio', 'rack', 'plugin'].includes(DEVICE_KINDS[d.kind]?.role));
  const devices = inst ? [inst, ...fx] : fx;
  // A VST3 instrument playing the chain (in place of a built-in one): { path, cid, name, state }.
  const plug = c?.plugin ? pluginOf({ ...c.plugin, slot: -1, instrument: true }) : null;
  if (plug) base.plugin = plug;
  if (kind === 'drumRack') {
    return {
      ...base, note: clamp(Math.round(num(c?.note, 36 + i)), 0, 127), choke: clamp(Math.round(num(c?.choke, 0)), 0, 16),
      sends: Array.from({ length: DRUM_RETURNS }, (_, r) => share(Array.isArray(c?.sends) ? c.sends[r] : 0, 0)), devices,
    };
  }
  return { ...base, key: zoneRangeOf(c?.key), vel: zoneRangeOf(c?.vel, 1), sel: zoneRangeOf(c?.sel), devices };
}
// An Instrument, Drum or MIDI Effect Rack as saved, made valid (only at the top of a chain).
function chainRackOf(d, wet, ids, depth) {
  if (depth > 0) return null;
  const max = d.kind === 'drumRack' ? DRUM_CHAINS : d.kind === 'midiRack' ? MIDI_CHAINS : INST_CHAINS;
  const chains = (Array.isArray(d.chains) ? d.chains : []).slice(0, max).map((c, i) => rackChainOfKind(d.kind, c, i, wet, ids));
  const out = withMacroCount({
    id: d.id, kind: d.kind, on: d.on !== false, name: nameOf(d.name) || DEVICE_KINDS[d.kind].name, chains,
    macros: macrosOf(d),
    selector: clamp(Math.round(num(d.selector, 0)), 0, 127),
    variations: variationsOf(d.variations),
  }, d);
  if (d.roundRobin === true && d.kind !== 'drumRack') out.roundRobin = true;
  if (d.kind === 'drumRack') {
    out.returns = (Array.isArray(d.returns) ? d.returns : []).slice(0, DRUM_RETURNS).map((r, i) => ({
      id: typeof r?.id === 'string' && ID.test(r.id) ? r.id : `return${i + 1}`, name: nameOf(r?.name) || `Return ${RETURN_KEYS[i]}`,
      volume: clamp(num(r?.volume, 1), 0, 4), pan: clamp(num(r?.pan, 0), -1, 1), mute: !!r?.mute,
      devices: listOf(r?.devices, wet, ids, 1).filter((x) => ['audio', 'rack', 'plugin'].includes(DEVICE_KINDS[x.kind]?.role)),
    }));
  }
  return out;
}

// The instrument (or Instrument or Drum Rack) at the top of a track's devices, or null.
export const topInstrument = (devices) => (devices || []).find((d) => isInstrumentKind(d.kind) && d.kind !== 'drumSampler') || null;
// A chain's instrument (its first device, when that is one), or null.
export const chainInstrument = (c) => (c?.devices?.[0] && isPlainInstrument(c.devices[0].kind) ? c.devices[0] : null);

// A Drum Rack holding these pads (drumsOf's): one chain per loaded pad, on its note, with a Drum
// Sampler and the pad's choke group. Given `rack`, its chains on those notes take the pads'
// settings (keeping their effects and sends), and new pads become chains.
export function drumRackFromPads(pads, rack = null, ids = null) {
  const used = ids || new Set();
  const fresh = (kind) => { let id = kind; for (let n = 2; used.has(id); n++) id = `${kind}-${n}`; used.add(id); return id; };
  if (rack) for (const x of flatDevices([rack])) used.add(x.id);
  if (rack) for (const c of subChains(rack)) used.add(c.id);
  let chains = rack ? rack.chains.slice() : [];
  pads.forEach((p, i) => {
    const note = FIRST_PAD + i;
    const at = chains.findIndex((c) => c.note === note);
    const was = at >= 0 ? chains[at] : null;
    if (!p.media && !(was && chainInstrument(was)?.kind === 'drumSampler')) return;
    const inst = chainInstrument(was);
    const sampler = { id: inst?.kind === 'drumSampler' ? inst.id : fresh('drumSampler'), kind: 'drumSampler', on: inst?.on ?? true, ...drumSamplerOf(p) };
    const c = { ...(was || { id: fresh('pad'), name: p.name || noteName(note), note, volume: 1, pan: 0, mute: false, solo: false, sends: Array(DRUM_RETURNS).fill(0), devices: [] }), choke: p.choke };
    if (!was && p.name) c.name = p.name;
    c.devices = [sampler, ...(c.devices || []).filter((d) => !isPlainInstrument(d.kind))];
    if (at >= 0) chains[at] = c;
    else chains.push(c);
  });
  chains = chains.slice(0, DRUM_CHAINS);
  const base = rack || { id: fresh('drumRack'), kind: 'drumRack', on: true, name: 'Drum Rack', macros: [], returns: [], selector: 0, variations: [] };
  return { ...base, chains };
}
// The 16 pads of `drums` (older versions' Drum Rack) from a Drum Rack's chains on notes 36..51
// that hold a Drum Sampler.
export function drumsFromRack(rack) {
  const pads = Array.from({ length: PADS }, () => padOf(null));
  for (const c of rack?.chains || []) {
    const i = c.note - FIRST_PAD, inst = chainInstrument(c);
    if (i >= 0 && i < PADS && inst?.kind === 'drumSampler' && !pads[i].media) pads[i] = padOf({ ...inst, choke: c.choke });
  }
  return { pads };
}
// Each instrument device's track field and settings maker (but the Drum Rack's), from the registry.
const INST_FIELD = Object.fromEntries(Object.values(INSTRUMENTS).filter((i) => !i.rack).map((i) => [i.key, i.field]));
const INST_SETTINGS = Object.fromEntries(Object.values(INSTRUMENTS).filter((i) => !i.rack).map((i) => [i.key, i.of]));
// The per-kind track fields an instrument device writes (for older versions).
function instrumentFields(d) {
  if (!d) return {};
  if (d.kind === 'drumRack') return { instrumentKind: 'drums', drums: drumsFromRack(d) };
  if (d.kind === 'instrumentRack') return instrumentFields(d.chains.map(chainInstrument).find((x) => x && x.kind !== 'drumSampler') || null);
  if (!INST_FIELD[d.kind]) return {};
  return { instrumentKind: d.kind, [INST_FIELD[d.kind]]: INST_SETTINGS[d.kind](d) };
}
// The instrument device a track had before devices held it, from its per-kind fields.
function legacyInstrument(t, list) {
  const kind = t.instrumentKind;
  const ids = allIds(list);
  if (kind === 'drums') return drumRackFromPads(t.drums.pads, null, ids);
  const k = INST_FIELD[kind] ? kind : 'synth';
  return { id: newDeviceId(list, k), kind: k, on: true, ...INST_SETTINGS[k](t[INST_FIELD[k]]) };
}
// An instrument track's devices with its instrument in them (from its per-kind fields if they
// have none), and those fields written again from it. Changes `t` in place.
function instrumentFix(t) {
  if (!t.instrument || t.group) return t;
  let inst = topInstrument(t.devices);
  if (!inst) {
    inst = legacyInstrument(t, t.devices);
    const midiEnd = t.devices.filter((d) => isMidiSide(d.kind)).length;
    t.devices = [...t.devices.slice(0, midiEnd), inst, ...t.devices.slice(midiEnd)];
  }
  const f = instrumentFields(inst);
  // The synth's settings are also what marks an instrument track: kept unless it plays the synth.
  Object.assign(t, f, f.instrument ? {} : { instrument: t.instrument });
  return t;
}
// Changes in the per-kind form (instrument, instrumentKind, sampler, wavetable, drift, fm,
// drums) as changes to an instrument track's instrument device.
function legacyInstrumentChanges(devs, changes, merged) {
  const i = devs.findIndex((d) => isInstrumentKind(d.kind) && d.kind !== 'drumSampler');
  if (i < 0 || !merged.instrument) return devs;
  let d = devs[i];
  const kind = changes.instrumentKind;
  const now = instrumentFields(d).instrumentKind;
  if (kind && kind !== now && INSTRUMENT_KINDS.includes(kind)) {
    if (kind === 'drums') d = drumRackFromPads(drumsOf(merged.drums).pads, null, allIds(devs));
    else d = { id: newDeviceId(devs.filter((x) => x !== d), kind), kind, on: true, ...INST_SETTINGS[kind](merged[INST_FIELD[kind]]) };
  } else {
    for (const [k, field] of Object.entries(INST_FIELD)) if (changes[field] && d.kind === k) d = { ...d, ...INST_SETTINGS[k](merged[field]) };
    if (changes.drums && d.kind === 'drumRack') d = drumRackFromPads(drumsOf(merged.drums).pads, d);
  }
  return d === devs[i] ? devs : devs.map((x, j) => (j === i ? d : x));
}

// One instrument device of a track (its top one, or one in a rack's chain) changed in the
// per-kind form a card edits ({ instrument }, { sampler }, { wavetable }, { drift }, { fm }, or
// for a Drum Sampler { pad }), merged as setTrack merges those fields.
export function setInstrumentDevice(world, roomId, lane, id, changes) {
  const t = ownerOf(world, roomId, lane);
  const d = t && findDevice(t.devices, id);
  if (!d || !isPlainInstrument(d.kind)) return null;
  let next = d;
  if (d.kind === 'synth' && changes.instrument) next = { ...d, ...synthOf({ ...synthOf(d), ...changes.instrument }) };
  const inst = INSTRUMENTS[d.kind];
  if (inst && d.kind !== 'synth' && changes[inst.field]) next = { ...d, ...inst.of(mergeDeep(inst, inst.of(d), changes[inst.field])) };
  if (d.kind === 'drumSampler' && changes.pad) { const now = drumSamplerOf(d); next = { ...d, ...drumSamplerOf({ ...now, ...changes.pad, amp: { ...now.amp, ...(changes.pad.amp || {}) } }) }; }
  return setDevice(world, roomId, lane, id, next);
}

// What the engine plays an instrument track's notes with, lane by lane: { lane, kind (the
// engine's: 'synth' | 'sampler' | 'drums' | 'wavetable' | 'drift' | 'fm'), synth, settings, pads? }
// for the track's own instrument (its lane) or, when an Instrument or Drum Rack plays, the track
// as a silent instrument and each chain's instrument on its chain lane ({ lane, off: true } for a
// chain without one, so what it held goes).
export function instrumentTargets(t) {
  if (!t?.instrument || t.group) return [];
  const one = (lane, d, chain = true, plug = null) => {
    // A chain played by a VST3 instrument: its built-in lane rests (the plug-in plays).
    // An instrument switched off (its own or a chain's) rests: its lane plays nothing.
    if (plug || !d || (chain && !d.on) || d.on === false) return { lane, off: true };
    // A Drum Sampler: pad 0 of a Drum Rack on its chain's lane (its chain chokes, not the pad).
    if (d.kind === 'drumSampler') return { lane, kind: 'drums', synth: synthOf(null), pads: [{ ...drumSamplerOf(d), choke: 0 }] };
    return { lane, kind: d.kind, synth: d.kind === 'synth' ? synthOf(d) : synthOf(t.instrument), settings: INST_SETTINGS[d.kind](d) };
  };
  const top = topInstrument(t.devices);
  if (top && (top.kind === 'instrumentRack' || top.kind === 'drumRack')) {
    return [{ lane: t.lane, kind: 'synth', synth: synthOf(t.instrument), rack: true }, ...top.chains.map((c, i) => one(chainLane(t.lane, i), chainInstrument(c), true, c.plugin))];
  }
  return [one(t.lane, top || legacyInstrument(t, t.devices), false)];
}

// A rack of chains' layout as the engine's numbers (ripple_engine::racks::ChainLayout::from_floats):
// per chain its key, velocity and select zones, volume, pan, mute, solo, choke, play note (255:
// as it came), sends, then its effects' entries; then a Drum Rack's returns.
const ZONE_FLOATS = (z) => [z.lo, z.hi, z.fadeLo, z.fadeHi];
export function chainLayoutFloats(d, entries) {
  const out = [];
  const all = { lo: 0, hi: 127, fadeLo: 0, fadeHi: 0 };
  for (const c of d.chains) {
    const drum = d.kind === 'drumRack';
    const key = drum ? { lo: c.note, hi: c.note, fadeLo: 0, fadeHi: 0 } : c.key;
    const inst = chainInstrument(c);
    const play = drum ? (inst?.kind === 'drumSampler' ? FIRST_PAD : 60) : 255;
    const fx = entries(c.devices);
    out.push(...ZONE_FLOATS(key), ...ZONE_FLOATS(c.vel || all), ...ZONE_FLOATS(c.sel || all), c.volume, c.pan, c.mute ? 1 : 0, c.solo ? 1 : 0, drum ? c.choke : 0, play,
      ...Array.from({ length: DRUM_RETURNS }, (_, r) => (drum ? c.sends[r] : 0)), fx.length, ...fx);
  }
  for (const r of d.returns || []) {
    const fx = entries(r.devices);
    out.push(r.volume, r.pan, r.mute ? 1 : 0, fx.length, ...fx);
  }
  // Round Robin (ChainLayout::round_robin).
  out.push(d.roundRobin ? 1 : 0);
  return out;
}

// Macro variations (Live 12): store the macros' values as a variation, recall one, take one
// away; randomise the macros that move something.
export function storeVariation(world, roomId, lane, rackId, name) {
  const r = findDevice(ownerOf(world, roomId, lane)?.devices, rackId);
  if (!isRackKind(r?.kind) || (r.variations || []).length >= MAX_VARIATIONS) return null;
  const list = r.variations || [];
  return setDevice(world, roomId, lane, rackId, { variations: [...list, { name: name || `Variation ${list.length + 1}`, values: r.macros.map((m) => m.value) }] });
}
export function recallVariation(world, roomId, lane, rackId, index) {
  const r = findDevice(ownerOf(world, roomId, lane)?.devices, rackId);
  const v = r?.variations?.[index];
  if (!v) return null;
  return setDevice(world, roomId, lane, rackId, { macros: r.macros.map((m, i) => ({ ...m, value: v.values[i] ?? m.value })) });
}
export function deleteVariation(world, roomId, lane, rackId, index) {
  const r = findDevice(ownerOf(world, roomId, lane)?.devices, rackId);
  if (!r?.variations?.[index]) return null;
  return setDevice(world, roomId, lane, rackId, { variations: r.variations.filter((_, i) => i !== index) });
}
export function randomizeMacros(world, roomId, lane, rackId, random = Math.random) {
  const r = findDevice(ownerOf(world, roomId, lane)?.devices, rackId);
  if (!isRackKind(r?.kind)) return null;
  return setDevice(world, roomId, lane, rackId, { macros: r.macros.map((m) => (m.maps.length ? { ...m, value: Math.round(random() * 1000) / 1000 } : m)) });
}

// Every device of a chain, racks' too (each rack before what it holds), plug-ins left out.
export function flatDevices(list) {
  const out = [];
  const walk = (l) => { for (const d of l || []) { if (d.kind === 'plugin') continue; out.push(d); if (isRackKind(d.kind)) for (const c of subChains(d)) walk(c.devices); } };
  walk(list);
  return out;
}
// The same with the plug-ins' entries in their places (W1: a VST3 effect can be keyed).
function keyableDevices(list) {
  const out = [];
  const walk = (l) => { for (const d of l || []) { out.push(d); if (isRackKind(d.kind)) for (const c of subChains(d)) walk(c.devices); } };
  walk(list);
  return out;
}
export const findDevice = (list, id) => flatDevices(list).find((d) => d.id === id) || (list || []).find((d) => d.id === id) || null;
const allIds = (list) => new Set([...flatDevices(list).map((d) => d.id), ...allPlugins(list).map((d) => d.id), ...flatDevices(list).filter((d) => isRackKind(d.kind)).flatMap((r) => subChains(r).map((c) => c.id))]);
// An id for a new device of `kind` that the chain doesn't use: the kind itself, then kind-2...
// (unique within its track only; `uid` is the song-unique key).
export function newDeviceId(list, kind) {
  const used = allIds(list);
  if (!used.has(kind)) return kind;
  for (let n = 2; ; n++) if (!used.has(`${kind}-${n}`)) return `${kind}-${n}`;
}

// ---- Song-unique device keys ----
//
// A device's `id` is unique within its track only, so two tracks' MIDI Monitors are both
// `midiMonitor`. What must tell devices apart across the song (a CV device's or MIDI Monitor's
// board slot, an External device's meter, ping and latency) keys by `uid` instead: a field of its
// own (no saved field renamed), kept as saved, left off when a device is made or copied, and
// filled in (uidsFix) wherever one is missing or already taken, so a song from before has unique
// keys as soon as it loads and keeps them the next time its track is saved. A filled uid is its
// place and id (`t3.midiMonitor`, `r0.eq`, `m.limiter`), so the same song gives the same keys.
const UID = /^[\w.~-]{1,64}$/;
export const isUid = (u) => typeof u === 'string' && UID.test(u);
// The key a device is told apart by across the song: its uid, or (a device not yet in a song)
// its id.
export const deviceKey = (d) => (isUid(d?.uid) ? d.uid : d?.id ?? '');
// A device (a rack: with what it holds) without uids, as a copy or a new device starts.
function withoutUids(d) {
  return mapDevices([d], (x) => { if (!('uid' in x)) return x; const { uid: _u, ...rest } = x; return rest; })[0];
}
// Owners' devices ([{ prefix, devices }], in order) with every device's uid unique among them:
// the first of a uid keeps it; one missing or taken gets `${prefix}${id}` (then ~2, ~3...).
// Returns the devices lists, the same list where nothing changed.
export function uidsFix(owners) {
  const seen = new Set();
  const flats = owners.map(({ devices }) => flatDevices(devices));
  // Whether each device keeps its uid (the first of each); an owner all of whose devices do is
  // left as it is.
  const keeps = flats.map((all) => all.map((d) => isUid(d.uid) && !seen.has(d.uid) && !!seen.add(d.uid)));
  return owners.map(({ prefix, devices }, i) => {
    if (keeps[i].every(Boolean)) return devices;
    // The same list filled the same way as last time, while none of its uids is taken.
    const kept = keeps[i].map(Number).join('');
    const done = filledOf.get(devices)?.get(prefix);
    if (done && done.kept === kept && done.uids.every((u) => !seen.has(u))) { for (const u of done.uids) seen.add(u); return done.list; }
    const keep = new Set(flats[i].filter((_, j) => keeps[i][j]));
    const uids = [];
    const list = mapDevices(devices, (d) => {
      if (d.kind === 'plugin' || keep.has(d)) return d;
      const base = `${prefix}${d.id}`.slice(0, 60);
      let uid = base;
      for (let n = 2; seen.has(uid); n++) uid = `${base}~${n}`;
      seen.add(uid);
      uids.push(uid);
      return { ...d, uid };
    });
    if (Object.isFrozen(devices)) {
      let byPrefix = filledOf.get(devices);
      if (!byPrefix) filledOf.set(devices, (byPrefix = new Map()));
      if (byPrefix.size > 64) byPrefix.clear();
      byPrefix.set(prefix, { kept, uids, list });
    }
    return list;
  });
}
const filledOf = new WeakMap(); // a (frozen, shared) devices list → Map(prefix → { uids, list })

// A chain made valid: MIDI effects first (only on instrument tracks), at most DEVICE_SLOTS devices
// for the engine, and one entry per plug-in in a slot (`plugins`), added at the end if missing.
function chainFix(list, { midi = false, plugins = [] } = {}) {
  // MIDI effects (and MIDI Effect Racks) and the instrument only on instrument tracks: the MIDI
  // side first, then one instrument (or Instrument or Drum Rack), then the audio devices.
  let out = list.filter((d) => (isMidiSide(d.kind) || isInstrumentKind(d.kind) ? midi : true));
  const inst = out.find((d) => isInstrumentKind(d.kind) && d.kind !== 'drumSampler');
  out = [...out.filter((d) => isMidiSide(d.kind)), ...(inst ? [inst] : []), ...out.filter((d) => !isMidiSide(d.kind) && !isInstrumentKind(d.kind))];
  const slots = new Set(plugins.filter((p) => p.slot >= 0).map((p) => p.slot));
  const seen = new Set();
  // A plug-in may sit in an Instrument or Drum Rack's chain (a macro can then move it); each
  // slot is run once.
  const keepPlug = (d) => slots.has(d.slot) && !seen.has(d.slot) && seen.add(d.slot);
  const nest = (l) => l.filter((d) => d.kind !== 'plugin' || keepPlug(d)).map((d) => (CHAIN_RACKS.includes(d.kind) ? withSubChains(d, subChains(d).map((c) => ({ ...c, devices: nest(c.devices) }))) : d));
  out = nest(out);
  for (const s of [...slots].sort((a, b) => a - b)) if (!seen.has(s)) out.push({ id: newDeviceId(out, `plug${s}`), kind: 'plugin', on: true, slot: s });
  // The engine's slots: what doesn't fit is dropped from the end.
  let n = 0;
  const fit = (l) => l.filter((d) => {
    if (d.kind === 'plugin') return true;
    if (n >= DEVICE_SLOTS) return false;
    n++;
    if (isRackKind(d.kind)) subChains(d).forEach((c) => { c.devices = fit(c.devices); });
    return true;
  });
  return fit(out);
}

// A track's (return's) devices from what it saved: its `devices`, or from before them its
// per-kind settings in the order of `chain` (`legacyChain`) and `midiChain`.
export function devicesOf(saved, { wet = false, midi = false, legacyChain = null, plugins = [] } = {}) {
  if (Array.isArray(saved?.devices)) return chainFix(listOf(saved.devices, wet, new Set()), { midi, plugins });
  const out = [];
  for (const k of midiChainOf(saved?.midiChain)) out.push({ id: k, kind: k, ...MIDI_FX_SETTINGS[k](saved?.[k]) });
  for (const k of legacyChain || chainOf(saved?.chain)) {
    if (k === 'plugins') {
      for (const p of plugins) if (p.slot >= 0) out.push({ id: `plug${p.slot}`, kind: 'plugin', on: true, slot: p.slot });
    } else out.push({ id: k, kind: k, ...DEVICE_SETTINGS[k](saved?.[k], wet) });
  }
  return chainFix(out, { midi, plugins });
}

// The per-kind fields a track had before devices[], from its devices: each kind's first device
// at the top (or what was saved, for a kind it doesn't run), `chain` and `midiChain`.
function legacyOf(devices, saved, wet) {
  const top = devices.filter((d) => !isRackKind(d.kind) && !isInstrumentKind(d.kind));
  const out = {};
  for (const k of Object.keys(DEVICE_SETTINGS)) {
    const d = top.find((x) => x.kind === k);
    out[k] = d ? DEVICE_SETTINGS[k](d, wet) : DEVICE_SETTINGS[k](saved?.[k], wet);
  }
  for (const d of MIDI_FX) {
    const x = top.find((y) => y.kind === d.key);
    out[d.key] = MIDI_FX_SETTINGS[d.key](x || saved?.[d.key]);
  }
  const chain = [];
  for (const d of top) {
    const k = d.kind === 'plugin' ? 'plugins' : d.kind;
    if (!isMidiKind(k) && !chain.includes(k)) chain.push(k);
  }
  out.chain = chainOf(chain);
  out.midiChain = midiChainOf(top.map((d) => d.kind));
  return out;
}

// Old automation keys (eqMid...) as keys of the first device of their kind; MIDI mapping
// targets read through the same.
function migrateAutomation(auto, devices) {
  const out = {};
  for (const [k, v] of Object.entries(auto)) {
    const a = AUTOMATABLE.find((x) => x.key === k && x.device);
    const d = a && devices.find((x) => x.kind === a.device);
    if (d) out[devKey(d.id, a.field)] ??= v;
    else out[k] ??= v;
  }
  return out;
}
// A legacy device key (eqMid) on a track as the key of the device it moves now.
export function resolveKey(t, key) {
  const a = AUTOMATABLE.find((x) => x.key === key && x.device);
  const d = a && t?.devices?.find((x) => x.kind === a.device);
  return d ? devKey(d.id, a.field) : key;
}

// A chain with one device (anywhere in it, racks too) changed by `f` (which returns the new
// device, or null to take it out).
export function mapDevices(list, f) {
  const walk = (l) => l.flatMap((d) => {
    const n = f(d);
    if (!n) return [];
    if (isRackKind(n.kind)) return [withSubChains(n, subChains(n).map((c) => ({ ...c, devices: walk(c.devices || []) })))];
    return [n];
  });
  return walk(list);
}

// Where a device sits: the list holding it (the top, or a rack's chain) and its index.
export function placeOf(list, id) {
  const walk = (l, rack, chain) => {
    const i = l.findIndex((d) => d.id === id);
    if (i >= 0) return { list: l, index: i, rack, chain };
    for (const d of l) if (isRackKind(d.kind)) { const sub = subChains(d); for (let c = 0; c < sub.length; c++) { const r = walk(sub[c].devices, d.id, c); if (r) return r; } }
    return null;
  };
  return walk(list || [], null, null);
}

// Replaces the list at a place (the top, or rack `rack`'s chain `chain`) in a chain.
function withList(list, rack, chain, f) {
  if (rack == null) return f(list);
  return mapDevices(list, (d) => (d.id === rack ? withSubChains(d, subChains(d).map((c, i) => (i === chain ? { ...c, devices: f(c.devices) } : c))) : d));
}

const ownerDevices = (world, roomId, lane) => ownerOf(world, roomId, lane)?.devices || null;
const setDevices = (world, roomId, lane, devices, extra = {}) => setTrack(world, roomId, lane, { devices, ...extra });

// Adds a new device of `kind` (switched on, at its defaults or `settings`) at `index` of the top
// of the chain (the end if left out), or of rack `into.rack`'s chain `into.chain`. Returns
// { track, id } or null. MIDI effects go on instrument tracks only, before the instrument.
export function insertDevice(world, roomId, lane, kind, { index, into, settings, id: wantId } = {}) {
  const t = ownerOf(world, roomId, lane);
  const k = DEVICE_KINDS[kind];
  if (!t || !k || kind === 'plugin') return null;
  const host = into ? findDevice(t.devices, into.rack) : null;
  if (into && !isRackKind(host?.kind)) return null;
  const instTrack = !!t.instrument && !t.group && !t.ret && !t.master;
  // What may go where: MIDI effects before an instrument (or into a MIDI Effect Rack's chain),
  // an instrument in an instrument track's place (or a chain's of an Instrument or Drum Rack),
  // audio devices after it (or into any rack's chain but a MIDI Effect Rack's).
  if (host?.kind === 'midiRack' ? k.role !== 'midi' : host && (k.role === 'midi' || isChainRack(kind) || (isPlainInstrument(kind) && host.kind === 'rack'))) return null;
  if (!host && (isMidiSide(kind) || isInstrumentKind(kind)) && !instTrack) return null;
  if (!host && kind === 'drumSampler') return null;
  if (host?.kind === 'instrumentRack' && kind === 'drumSampler') return null;
  if (flatDevices(t.devices).length >= DEVICE_SLOTS) return null;
  // A new device: never the uid of what its settings came from (a preset, a copy).
  if (settings && 'uid' in settings) { const { uid: _u, ...rest } = settings; settings = rest; }
  const id = wantId && !allIds(t.devices).has(wantId) && kindOfId(wantId) === kind ? wantId : newDeviceId(t.devices, kind);
  // A rack's chains and devices (a preset's, say) get ids of their own on this track.
  const fresh = isRackKind(kind) && settings?.chains ? copyDevice({ ...settings, id, kind, chains: settings.chains.map((c) => ({ ...c, devices: c.devices || [] })), returns: (settings.returns || []).map((c) => ({ ...c, devices: c.devices || [] })) }, [...t.devices, { id, kind: 'plugin' }]) : null;
  const firstChain = kind === 'instrumentRack' ? [{ name: 'Chain 1', devices: [{ id: newDeviceId([...t.devices, { id, kind: 'plugin' }], 'synth'), kind: 'synth', on: true, ...synthOf(null) }] }] : kind === 'drumRack' ? [] : [{ name: 'Chain 1' }];
  const base = isRackKind(kind)
    ? { ...settings, id, kind, on: true, chains: fresh?.chains || firstChain, returns: fresh?.returns || [], macros: fresh?.macros ?? settings?.macros }
    : { ...k.settings(settings || null, !!t.ret), ...(settings || {}), id, kind, on: true, ...(KEYED_KINDS.includes(kind) && !t.ret && !t.master ? { sidechain: sidechainOf(settings?.sidechain) } : {}) };
  const d = deviceOf(base, !!t.ret, allIds(t.devices));
  if (!d) return null;
  let devices;
  if (!host && isInstrumentKind(kind)) {
    // The instrument is swapped.
    const top = topInstrument(t.devices);
    devices = top ? t.devices.map((x) => (x === top ? d : x)) : [...t.devices.filter((x) => isMidiSide(x.kind)), d, ...t.devices.filter((x) => !isMidiSide(x.kind))];
  } else {
    devices = withList(t.devices, into?.rack ?? null, into?.chain ?? 0, (l) => {
      if (isPlainInstrument(kind)) return [d, ...l.filter((x) => !isPlainInstrument(x.kind))];
      const midiEnd = l.filter((x) => isMidiSide(x.kind) || isInstrumentKind(x.kind)).length;
      const instEnd = l.filter((x) => isPlainInstrument(x.kind)).length;
      const [lo, hi] = isMidiSide(kind) ? [0, l.filter((x) => isMidiSide(x.kind)).length] : [into ? instEnd : midiEnd, l.length];
      const at = clamp(index == null ? hi : index, lo, hi);
      return [...l.slice(0, at), d, ...l.slice(at)];
    });
  }
  const track = setDevices(world, roomId, lane, devices);
  return track ? { track, id } : null;
}

// Takes a device out (with what it holds, and their automation and macro mappings).
export function deleteDevice(world, roomId, lane, id) {
  const t = ownerOf(world, roomId, lane);
  const d = t && findDevice(t.devices, id);
  if (!d || d.kind === 'plugin') return null;
  // The instrument of an instrument track is swapped, not taken out.
  if (!t.ret && !t.master && topInstrument(t.devices)?.id === id) return null;
  const gone = new Set([id, ...flatDevices(isRackKind(d.kind) ? subChains(d).flatMap((c) => c.devices) : []).map((x) => x.id)]);
  const devices = mapDevices(t.devices, (x) => (gone.has(x.id) ? null : isRackKind(x.kind) ? { ...x, macros: x.macros.map((m) => ({ ...m, maps: m.maps.filter((p) => !gone.has(p.device)) })) } : x));
  const automation = Object.fromEntries(Object.entries(t.automation || {}).filter(([k]) => !gone.has(devOfKey(k)?.id)));
  return setDevices(world, roomId, lane, devices, t.ret || t.master ? {} : { automation });
}

// Changes one device's settings (merged), anywhere in the chain.
export function setDevice(world, roomId, lane, id, changes) {
  const t = ownerOf(world, roomId, lane);
  if (!t || !findDevice(t.devices, id)) return null;
  return setDevices(world, roomId, lane, mapDevices(t.devices, (d) => (d.id === id ? { ...d, ...changes, id, kind: d.kind } : d)));
}

// A copy of a device (a rack with copies of what it holds), new ids throughout.
function copyDevice(d, list) {
  const taken = allIds(list);
  const fresh = (kind) => { let id = newDeviceId([...list, ...[...taken].map((x) => ({ id: x, kind: 'plugin' }))], kind); taken.add(id); return id; };
  const map = new Map();
  const walk = (x) => {
    const id = fresh(x.kind === 'plugin' ? 'plug' : x.kind);
    map.set(x.id, id);
    if (!isRackKind(x.kind)) return { ...x, id };
    return withSubChains({ ...x, id }, subChains(x).map((c) => ({ ...c, id: fresh('chain'), devices: c.devices.map(walk) })));
  };
  // The copy is told apart from the original: its uids are filled in afresh (uidsFix).
  const out = withoutUids(walk(d));
  // Its macros now move the copies.
  return mapDevices([out], (x) => (isRackKind(x.kind) && x.macros ? { ...x, macros: x.macros.map((m) => ({ ...m, maps: (m.maps || []).map((p) => ({ ...p, device: map.get(p.device) || p.device })) })) } : x))[0];
}

// Duplicates a device right after itself (Ctrl+D). Returns { track, id } or null.
export function duplicateDevice(world, roomId, lane, id) {
  const t = ownerOf(world, roomId, lane);
  const at = t && placeOf(t.devices, id);
  if (!at || at.list[at.index].kind === 'plugin') return null;
  if (flatDevices(t.devices).length + flatDevices([at.list[at.index]]).length > DEVICE_SLOTS) return null;
  const copy = copyDevice(at.list[at.index], t.devices);
  const devices = withList(t.devices, at.rack, at.chain, (l) => [...l.slice(0, at.index + 1), copy, ...l.slice(at.index + 1)]);
  const track = setDevices(world, roomId, lane, devices);
  return track ? { track, id: copy.id } : null;
}

// Moves a device to `index` of the top (or of rack `into.rack`'s chain `into.chain`). MIDI
// effects stay before the audio ones, and only audio effects go into racks.
export function placeDevice(world, roomId, lane, id, index, into = null) {
  const t = ownerOf(world, roomId, lane);
  const at = t && placeOf(t.devices, id);
  if (!at) return null;
  const d = at.list[at.index];
  const host = into ? findDevice(t.devices, into.rack) : null;
  if (into && (!host || d.id === into.rack || (isRackKind(d.kind) && findDevice([d], into.rack)))) return null;
  // MIDI effects into MIDI Effect Racks only; instruments and racks of chains stay where they
  // can play (an instrument into an Instrument or Drum Rack's chain, in its first place); a
  // plug-in into an Instrument or Drum Rack's chain only.
  if (host?.kind === 'midiRack' ? !isMidiKind(d.kind) : host && (isMidiSide(d.kind) || isChainRack(d.kind) || (d.kind === 'plugin' && host.kind === 'rack') || (isPlainInstrument(d.kind) && host.kind === 'rack'))) return null;
  if (!into && at.rack != null && (isMidiKind(d.kind) || isPlainInstrument(d.kind))) return null;
  if (topInstrument(t.devices)?.id === id && into) return null;
  if (isPlainInstrument(d.kind) && into) {
    const target = subChains(host)[into.chain];
    if (!target || (chainInstrument(target) && chainInstrument(target).id !== id)) return null;
    index = 0;
  }
  let devices = withList(t.devices, at.rack, at.chain, (l) => l.filter((x) => x.id !== id));
  const same = (at.rack ?? null) === (into?.rack ?? null) && (at.chain ?? 0) === (into?.chain ?? 0);
  devices = withList(devices, into?.rack ?? null, into?.chain ?? 0, (l) => {
    const i = clamp(index ?? l.length, 0, l.length);
    return [...l.slice(0, i), d, ...l.slice(i)];
  });
  if (same && at.index === index) return t;
  return setDevices(world, roomId, lane, devices);
}

// Puts devices (by id, at the top) into a new Audio Effect Rack in the first one's place
// (Ctrl+G on devices). Returns { track, id }.
export function groupDevices(world, roomId, lane, ids) {
  const t = ownerOf(world, roomId, lane);
  if (!t) return null;
  const picked = t.devices.filter((d) => ids.includes(d.id) && !isMidiKind(d.kind) && d.kind !== 'plugin');
  if (!picked.length || flatDevices(t.devices).length >= DEVICE_SLOTS) return null;
  const id = newDeviceId(t.devices, 'rack');
  const cid = newDeviceId(t.devices, 'chain');
  const rack = deviceOf({ id, kind: 'rack', on: true, chains: [{ id: cid, name: 'Chain 1', devices: picked }] }, !!t.ret);
  const first = t.devices.indexOf(picked[0]);
  const devices = t.devices.flatMap((d, i) => (i === first ? [rack] : picked.includes(d) ? [] : [d]));
  const track = setDevices(world, roomId, lane, devices);
  return track ? { track, id } : null;
}

// A rack's chains: add one (empty, or with these settings), change one, take one out.
export function addRackChain(world, roomId, lane, rackId, chain = {}) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  const max = { rack: RACK_CHAINS, instrumentRack: INST_CHAINS, midiRack: MIDI_CHAINS, drumRack: DRUM_CHAINS }[r?.kind];
  if (!isRackKind(r?.kind) || r.chains.length >= max) return null;
  const n = r.chains.length + 1;
  const used = allIds(t.devices);
  let cid = `chain${n}`;
  for (let k = n + 1; used.has(cid); k++) cid = `chain${k}`;
  return setDevice(world, roomId, lane, rackId, { chains: [...r.chains, { name: `Chain ${n}`, ...chain, id: cid }] });
}
// A Drum Rack's pad on `note`: its chain's Drum Sampler takes these settings (padOf's: a sample
// loaded on the pad, say); a pad with no chain gets one. Returns the track.
export function setDrumPad(world, roomId, lane, rackId, note, changes) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  if (r?.kind !== 'drumRack' || !Number.isInteger(note) || note < 0 || note > 127) return null;
  const at = r.chains.findIndex((c) => c.note === note);
  const used = allIds(t.devices);
  const fresh = (kind) => { let id = kind; for (let n = 2; used.has(id); n++) id = `${kind}-${n}`; used.add(id); return id; };
  let chains = r.chains;
  if (at < 0) {
    if (r.chains.length >= DRUM_CHAINS) return null;
    chains = [...r.chains, { id: fresh('pad'), name: changes.name || noteName(note), note, devices: [{ id: fresh('drumSampler'), kind: 'drumSampler', on: true, ...drumSamplerOf(changes) }] }];
  } else {
    const c = r.chains[at], inst = chainInstrument(c);
    const sampler = inst?.kind === 'drumSampler' ? { ...inst, ...drumSamplerOf({ ...inst, ...changes, amp: { ...inst.amp, ...(changes.amp || {}) } }) } : { id: fresh('drumSampler'), kind: 'drumSampler', on: true, ...drumSamplerOf(changes) };
    chains = r.chains.map((x, i) => (i === at ? { ...x, ...(changes.name && inst?.kind === 'drumSampler' ? { name: changes.name } : {}), devices: [sampler, ...x.devices.filter((d) => !isPlainInstrument(d.kind))] } : x));
  }
  return setDevice(world, roomId, lane, rackId, { chains });
}
// A Drum Rack's return chains: add one, change one, take one out (pads' sends to it go too).
export function addDrumReturn(world, roomId, lane, rackId) {
  const r = findDevice(ownerOf(world, roomId, lane)?.devices, rackId);
  if (r?.kind !== 'drumRack' || r.returns.length >= DRUM_RETURNS) return null;
  const used = allIds(ownerOf(world, roomId, lane).devices);
  let id = `return${r.returns.length + 1}`;
  for (let n = r.returns.length + 2; used.has(id); n++) id = `return${n}`;
  return setDevice(world, roomId, lane, rackId, { returns: [...r.returns, { id, name: `Return ${RETURN_KEYS[r.returns.length]}`, devices: [] }] });
}
export function setDrumReturn(world, roomId, lane, rackId, index, changes) {
  const r = findDevice(ownerOf(world, roomId, lane)?.devices, rackId);
  if (r?.kind !== 'drumRack' || !r.returns[index]) return null;
  return setDevice(world, roomId, lane, rackId, { returns: r.returns.map((x, i) => (i === index ? { ...x, ...changes } : x)) });
}
export function removeDrumReturn(world, roomId, lane, rackId, index) {
  const r = findDevice(ownerOf(world, roomId, lane)?.devices, rackId);
  if (r?.kind !== 'drumRack' || !r.returns[index]) return null;
  const gone = new Set(flatDevices(r.returns[index].devices).map((d) => d.id));
  return setDevice(world, roomId, lane, rackId, {
    returns: r.returns.filter((_, i) => i !== index),
    chains: r.chains.map((c) => ({ ...c, sends: [...c.sends.slice(0, index), ...c.sends.slice(index + 1), 0] })),
    macros: r.macros.map((m) => ({ ...m, maps: m.maps.filter((p) => !gone.has(p.device)) })),
  });
}
export function setRackChain(world, roomId, lane, rackId, index, changes) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  if (!isRackKind(r?.kind) || !r.chains[index]) return null;
  return setDevice(world, roomId, lane, rackId, { chains: r.chains.map((c, i) => (i === index ? { ...c, ...changes } : c)) });
}
// A VST3 instrument for chain `index` of an Instrument or Drum Rack ({ path, cid, name, state? }),
// or none (null). It plays the chain's notes in place of the chain's built-in instrument, which
// goes (as a track's built-in instrument goes for a VST3 one).
export function setChainPlugin(world, roomId, lane, rackId, index, plugin) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  const c = r?.chains?.[index];
  if (!c || !['instrumentRack', 'drumRack'].includes(r.kind)) return null;
  const next = plugin ? pluginOf({ ...plugin, slot: -1, instrument: true }) : null;
  if (plugin && !next) return null;
  const { plugin: _was, ...rest } = c;
  const devices = next ? c.devices.filter((d) => !isPlainInstrument(d.kind)) : c.devices;
  return setDevice(world, roomId, lane, rackId, { chains: r.chains.map((x, i) => (i === index ? (next ? { ...rest, devices, plugin: next } : rest) : x)) });
}
// Keeps a chain's VST3 instrument's settings (base64) in the song, without an undo step.
export function setChainPluginState(world, roomId, lane, rackId, index, state) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  const c = r?.chains?.[index];
  if (!c?.plugin || c.plugin.state === state) return null;
  return setDevice(world, roomId, lane, rackId, { chains: r.chains.map((x, i) => (i === index ? { ...x, plugin: { ...x.plugin, state } } : x)) });
}
// The VST3 instruments a track's Instrument or Drum Rack's chains play: [{ lane (the chain's
// engine lane), slot (-1), rack, chain, plugin }].
export function chainPlugins(t) {
  if (!t?.instrument || t.group) return [];
  const top = topInstrument(t.devices);
  if (!top || !['instrumentRack', 'drumRack'].includes(top.kind)) return [];
  return top.chains.map((c, i) => (c.plugin ? { lane: chainLane(t.lane, i), slot: -1, rack: top.id, chain: i, plugin: c.plugin } : null)).filter(Boolean);
}
// An Audio Effect Rack's split (Multiband and Mid-Side Racks, core/tension.js): `split` is
// { kind: 'bands' | 'midSide', bands?, crossovers? } over the one it has, or null for parallel
// chains. The rack gets a chain for each band (named for it) it has none for; chains past the
// bands stay, silent, until the split has room for them again.
export function setRackSplit(world, roomId, lane, rackId, split) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  if (r?.kind !== 'rack') return null;
  const next = split ? TS.splitOf({ ...(r.split || {}), ...split }) : null;
  const names = TS.splitNames(next);
  const auto = (c) => /^Chain \d+$/.test(c.name) || TS.SPLIT_NAME.test(c.name);
  const chains = r.chains.map((c, i) => (names[i] && auto(c) ? { ...c, name: names[i] } : c));
  const used = allIds(t.devices);
  for (let i = chains.length; i < names.length; i++) {
    let cid = `chain${i + 1}`;
    for (let k = i + 2; used.has(cid); k++) cid = `chain${k}`;
    used.add(cid);
    chains.push({ id: cid, name: names[i], volume: 1, pan: 0, mute: false, solo: false, devices: [] });
  }
  return setDevice(world, roomId, lane, rackId, { split: next, chains });
}
export function removeRackChain(world, roomId, lane, rackId, index) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  if (!isRackKind(r?.kind) || !r.chains[index]) return null;
  const gone = new Set(flatDevices(r.chains[index].devices).map((d) => d.id));
  const macros = r.macros.map((m) => ({ ...m, maps: m.maps.filter((p) => !gone.has(p.device)) }));
  return setDevice(world, roomId, lane, rackId, { chains: r.chains.filter((_, i) => i !== index), macros });
}
// Macro `m` of a rack: its value, name, or a mapping to `field` of device `device` (inside the
// rack) between min and max (by default the parameter's whole range); `unmap` takes one off.
export function setMacro(world, roomId, lane, rackId, m, changes) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  if (!isRackKind(r?.kind) || !r.macros[m]) return null;
  return setDevice(world, roomId, lane, rackId, { macros: r.macros.map((x, i) => (i === m ? { ...x, ...changes } : x)) });
}
export function mapMacro(world, roomId, lane, rackId, m, device, field, range = null) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  const inside = isRackKind(r?.kind) ? subChains(r).flatMap((c) => c.devices) : [];
  // A VST3 plug-in's parameter (`param:<id>`, normalised 0..1): one in the rack's chains, or any
  // of the track's plug-in inserts.
  const plug = /^param:\d+$/.test(field) && (allPlugins(inside).find((x) => x.id === device) || allPlugins(t.devices).find((x) => x.id === device));
  // Another of the rack's own macros: this one modulates it (adds 0..1 to it by default).
  const own = isRackKind(r?.kind) && device === rackId ? macroIndexOf(field) : null;
  const target = plug || (isRackKind(r?.kind) && findDevice(inside, device));
  const p = plug || own != null ? { min: 0, max: 1 } : target && kindParams(target.kind).find((x) => x.field === field);
  if (!p || !r.macros[m] || own === m || (own != null && !r.macros[own])) return null;
  const maps = [...r.macros[m].maps.filter((x) => !(x.device === device && x.field === field)), { device, field, min: range?.min ?? p.min, max: range?.max ?? p.max }];
  // A parameter follows one macro.
  const macros = r.macros.map((x, i) => (i === m ? { ...x, maps } : { ...x, maps: x.maps.filter((y) => !(y.device === device && y.field === field)) }));
  return setDevice(world, roomId, lane, rackId, { macros });
}
export function unmapMacro(world, roomId, lane, rackId, m, device, field) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  if (!isRackKind(r?.kind) || !r.macros[m]) return null;
  return setMacro(world, roomId, lane, rackId, m, { maps: r.macros[m].maps.filter((x) => !(x.device === device && x.field === field)) });
}

// Which macro a field names ('macro<k>'), or null.
export function macroIndexOf(field) {
  const m = /^macro(\d+)$/.exec(field || '');
  return m && Number(m[1]) < MACROS ? Number(m[1]) : null;
}

// A macro mapping's curve (Live 13), as ripple_engine::dsp::macro_curve: where macro position x
// (0..1) puts the mapping between its min and max. `amount` -1..1 (0 a straight line) bends it
// by an exponent 8^amount; an S-curve ('s') bends each half, mirrored about the middle.
export function macroCurve(x, amount = 0, shape) {
  const v = Number.isFinite(x) ? clamp(x, 0, 1) : 0;
  if (!amount || !Number.isFinite(amount)) return v;
  const e = 8 ** clamp(amount, -1, 1);
  if (shape !== 's') return v ** e;
  return v < 0.5 ? 0.5 * (2 * v) ** e : 1 - 0.5 * (2 - 2 * v) ** e;
}
// Its inverse: the macro position that puts the mapping at y (0..1 of its range).
export function macroCurveInverse(y, amount = 0, shape) {
  return macroCurve(y, amount ? -amount : 0, shape);
}

// What a parameter is set to on a device, as the rack's macros leave it: the mapping's value at
// macro position v (through its curve).
export function macroValue(map, v) {
  const p = kindParams(kindOfId(map.device)).find((x) => x.field === map.field);
  const t = macroCurve(v, map.curve, map.shape);
  if (p?.log && map.min > 0 && map.max > 0) return map.min * (map.max / map.min) ** t;
  return map.min + (map.max - map.min) * t;
}

// A rack's macros as they move what they map: each one's set value plus what other macros add
// to it (one level: a modulation reads its source as set), within 0..1 (the engine's drive_over).
export function modulatedMacros(r) {
  const set = r.macros.map((m) => m.value);
  const out = set.slice();
  r.macros.forEach((m, i) => {
    for (const p of m.maps) {
      const k = p.device === r.id ? macroIndexOf(p.field) : null;
      if (k != null && k !== i && k < out.length) out[k] = clamp(out[k] + p.min + (p.max - p.min) * macroCurve(set[i], p.curve, p.shape), 0, 1);
    }
  });
  return out;
}

// One mapping of macro `m` changed (min, max, curve, shape).
export function setMacroMap(world, roomId, lane, rackId, m, device, field, changes) {
  const r = findDevice(ownerOf(world, roomId, lane)?.devices, rackId);
  if (!isRackKind(r?.kind) || !r.macros[m]?.maps.some((x) => x.device === device && x.field === field)) return null;
  const maps = r.macros[m].maps.map((x) => (x.device === device && x.field === field ? macroMapOf({ ...x, ...changes }) : x));
  return setMacro(world, roomId, lane, rackId, m, { maps });
}

// How many macros a rack shows (1..32; Live's + and - on the macros). The hidden ones keep their
// values and mappings.
export function setMacroCount(world, roomId, lane, rackId, n) {
  const r = findDevice(ownerOf(world, roomId, lane)?.devices, rackId);
  if (!isRackKind(r?.kind)) return null;
  const count = clamp(Math.round(num(n, DEFAULT_MACROS)), 1, MACROS);
  if (count === macroCountOf(r)) return null;
  return setDevice(world, roomId, lane, rackId, { macroCount: count });
}

// Moves macro `from` to place `to` (Live 13's reordering): its name, value and mappings go with
// it, and so does everything that names it by its number: the owner's automation, its clips'
// and Session slots' envelopes, MIDI mappings, other macros' modulations of it, variations.
export function moveMacro(world, roomId, lane, rackId, from, to) {
  const t = ownerOf(world, roomId, lane);
  const r = t && findDevice(t.devices, rackId);
  if (!isRackKind(r?.kind) || from === to || !r.macros[from] || !r.macros[to]) return null;
  const order = r.macros.map((_, i) => i);
  order.splice(to, 0, ...order.splice(from, 1));
  const where = new Map(order.map((old, now) => [old, now])); // old index → new index
  const field = (f) => { const k = macroIndexOf(f); return k == null ? f : `macro${where.get(k)}`; };
  const key = (k) => { const d = devOfKey(k); return d && d.id === rackId ? devKey(rackId, field(d.field)) : k; };
  const rekey = (o) => (o && typeof o === 'object' && !Array.isArray(o) ? Object.fromEntries(Object.entries(o).map(([k, v]) => [key(k), v])) : o);
  const macros = order.map((old) => ({ ...r.macros[old], maps: r.macros[old].maps.map((p) => (p.device === rackId ? { ...p, field: field(p.field) } : p)) }));
  const variations = (r.variations || []).map((v) => ({ ...v, values: order.map((old) => v.values[old] ?? r.macros[old].value) }));
  const changes = { macros, ...(r.variations ? { variations } : {}) };
  const devices = mapDevices(t.devices, (d) => (d.id === rackId ? { ...d, ...changes, id: d.id, kind: d.kind } : d));
  const extra = t.automation && !t.ret && !t.master ? { automation: rekey(t.automation) } : {};
  const out = setDevices(world, roomId, lane, devices, extra);
  if (!out) return null;
  const room = roomOf(world, roomId);
  if (Array.isArray(room.midi) && !isReturnLane(lane) && !isMasterLane(lane)) {
    updateRoom(world, roomId, { midi: room.midi.map((c) => (c?.lane === lane && c.envelopes ? { ...c, envelopes: rekey(c.envelopes) } : c)) });
  }
  const row = room.session?.slots?.[lane];
  if (row) {
    const ses = sessionOf(room);
    const slots = { ...ses.slots, [lane]: Object.fromEntries(Object.entries(ses.slots[lane] || {}).map(([id, x]) => [id, x?.envelopes ? { ...x, envelopes: rekey(x.envelopes) } : x])) };
    updateRoom(world, roomId, { session: { ...ses, slots } });
  }
  if (Array.isArray(room.midiMap)) {
    const pre = `track:${lane}:`;
    updateRoom(world, roomId, { midiMap: midiMapOf(room).map((m) => (m.target?.startsWith(pre) ? { ...m, target: pre + key(m.target.slice(pre.length)) } : m)) });
  }
  return ownerOf(world, roomId, lane);
}

// Changes in the per-kind form (eq: {...}, chain: [...], midiChain: [...]) as changes to the
// devices: a kind's settings go to its first device; a new `chain` keeps the devices of the
// kinds it names, in its order (a kind it adds comes in as a new device), and drops the rest.
function legacyChanges(now, changes, merged, wet) {
  let devs = now.devices;
  const kinds = [...Object.keys(DEVICE_SETTINGS), ...MIDI_FX.map((d) => d.key)];
  for (const k of kinds) {
    if (!changes[k]) continue;
    const i = devs.findIndex((d) => d.kind === k);
    if (i >= 0) devs = devs.map((d, j) => (j === i ? { ...d, ...changes[k], id: d.id, kind: k } : d));
  }
  const rebuild = (keys, isMidi) => {
    const keep = devs.filter((d) => (isMidiKind(d.kind) || d.kind === 'midiRack') !== isMidi);
    const out = [];
    for (const k of keys) {
      if (k === 'plugins') { out.push(...devs.filter((d) => d.kind === 'plugin')); continue; }
      const have = devs.filter((d) => d.kind === k);
      if (have.length) out.push(...have);
      else out.push({ id: newDeviceId(devs, k), kind: k, ...(isMidi ? MIDI_FX_SETTINGS[k](merged[k]) : DEVICE_SETTINGS[k](merged[k], wet)) });
    }
    if (!isMidi) out.push(...devs.filter((d) => d.kind === 'rack'));
    else out.push(...devs.filter((d) => d.kind === 'midiRack'));
    return isMidi ? [...out, ...keep] : [...keep, ...out];
  };
  if (changes.chain) devs = rebuild(chainOf(changes.chain), false);
  if (changes.midiChain) devs = rebuild(midiChainOf(changes.midiChain), true);
  if (!wet) devs = legacyInstrumentChanges(devs, changes, merged);
  return devs;
}

// The engine's message for an owner's devices (mixwasm.js applyDevices, the desktop's
// 'devices'): every device with its slot (`slots`: a DeviceSlots), code, on and numbers; the
// top's order and each rack's chains as slot numbers (a VST3 insert as INSERT_BASE + its slot);
// each rack's macro mappings as [macro, target slot, float index, min, max, log, curve, S-curve]. ctx as
// deviceFloats takes it, with automated: Map of id → Set of fields.
export function devicesMessage(devices, slots, ctx = {}) {
  // A built-in instrument's parameters' holder sits past the devices' slots (instrumentSlots);
  // it runs nothing, so it is in no order.
  const flat = flatDevices(devices).filter((d) => DEVICE_KINDS[d.kind].code != null);
  slots.keep(flat.filter((d) => !isPlainInstrument(d.kind)).map((d) => d.id));
  slots.pin(instrumentSlots(devices));
  const entry = (d) => (d.kind === 'plugin' ? (d.on ? INSERT_BASE + d.slot : null) : DEVICE_KINDS[d.kind]?.code == null || isPlainInstrument(d.kind) ? null : slots.slot(d.id));
  const order = (l) => l.map(entry).filter((x) => x != null);
  const keyed = ctx.sidechains === false ? [] : sidechainsOf(devices).map((d) => d.id);
  // Spectrum and Tuner meters each get a probe of the engine's to write what they hear to.
  const probes = S4.keepProbes(slots, flat.filter((d) => d.kind === 'spectrum' || d.kind === 'tuner').map((d) => d.id));
  const units = flat.filter((d) => slots.slot(d.id) != null).map((d) => ({ slot: slots.slot(d.id), code: DEVICE_KINDS[d.kind].code, on: !!d.on, floats: deviceFloats(d, { ...ctx, automated: ctx.automated?.get(d.id), key: keyed.indexOf(d.id) + 1, probe: probes.get(d.id) ?? 0 }) }));
  const plugs = allPlugins(devices);
  // A mapping of macro `mi` to one parameter of a device among `inside` (a VST3's as
  // `param:<n>`, 0..1, by its insert slot), or to another of its rack `r`'s own macros (a
  // modulation), as [macro, target slot, float index, min, max, log, curve, S-curve].
  const mapping = (mi, p, inside, r = null) => {
    const bend = [clamp(num(p.curve, 0), -1, 1), p.shape === 's' ? 1 : 0];
    const pm = /^param:(\d+)$/.exec(p.field);
    if (pm) {
      const plug = plugs.find((x) => x.id === p.device) || inside.find((x) => x.id === p.device && x.kind === 'plugin');
      return plug ? [mi, INSERT_BASE + plug.slot, Number(pm[1]), clamp(p.min, 0, 1), clamp(p.max, 0, 1), 0, ...bend] : null;
    }
    if (r && p.device === r.id) {
      const k = macroIndexOf(p.field);
      return k == null || k === mi || slots.slot(r.id) == null ? null : [mi, slots.slot(r.id), k, clamp(p.min, -1, 1), clamp(p.max, -1, 1), 0, ...bend];
    }
    const target = findDevice(inside, p.device);
    const index = target ? layoutIndex(target.kind, p.field) : -1;
    const log = !!kindParams(target?.kind).find((x) => x.field === p.field)?.log;
    // A device without an engine slot (an instrument) can't be reached this way.
    const slot = target ? slots.slot(target.id) : null;
    return index < 0 || slot == null ? null : [mi, slot, index, p.min, p.max, log ? 1 : 0, ...bend];
  };
  const racks = flat.filter((d) => isRackKind(d.kind)).map((r) => {
    const inside = subChains(r).flatMap((c) => c.devices);
    return {
      slot: slots.slot(r.id),
      chains: r.kind === 'rack' ? r.chains.map((c) => order(c.devices)) : [],
      maps: r.macros.flatMap((m, mi) => m.maps.map((p) => mapping(mi, p, inside, r)).filter(Boolean)).slice(0, MACRO_MAPS),
    };
  });
  // Modulators (LFO, Envelope Follower, Shaper) run as racks without chains whose every macro
  // is their value: their maps reach any device of the same owner (ripple_engine::chain).
  for (const d of flat) {
    if (!S4.isModulator(d.kind) || slots.slot(d.id) == null) continue;
    racks.push({ slot: slots.slot(d.id), chains: [], maps: d.maps.map((p) => mapping(0, p, flat)).filter(Boolean).slice(0, MACRO_MAPS) });
  }
  // Instrument, Drum and MIDI Effect Racks' chains (ripple_engine::racks::ChainLayout).
  const chains = flat.filter((d) => isChainRack(d.kind) && slots.slot(d.id) != null).map((r) => ({
    slot: slots.slot(r.id), chains: r.chains.length, returns: (r.returns || []).length, floats: chainLayoutFloats(r, order),
  }));
  // W1: the sidechain each insert slot's plug-in hears (-1 none), sent while any is keyed.
  // (Only with plug-ins in the chain; an emptied slot's key is let go of with its plug-in.)
  const plugKeys = Array.from({ length: INSERTS }, (_, s) => keyed.indexOf(plugs.find((p) => p.slot === s)?.id));
  return { units, order: order(devices), racks, chains, ...(plugs.length ? { plugKeys } : {}) };
}

// Which engine slot each device of one owner has: kept while the device lives, so a device keeps
// its state (a reverb's tail) when the chain changes around it.
export class DeviceSlots {
  constructor(size = DEVICE_SLOTS) { this.size = size; this.map = new Map(); this.pinned = new Map(); }
  // The instruments' holders' slots (instrumentSlots), worked out afresh each time.
  pin(map) { this.pinned = map; }
  // Lets go of the slots of devices that are gone; gives new ones the lowest free slots.
  keep(ids) {
    const live = new Set(ids);
    for (const id of [...this.map.keys()]) if (!live.has(id)) this.map.delete(id);
    const used = new Set(this.map.values());
    for (const id of ids) {
      if (this.map.has(id)) continue;
      let s = 0;
      while (used.has(s)) s++;
      if (s >= this.size) continue;
      this.map.set(id, s);
      used.add(s);
    }
  }
  slot(id) { return this.map.get(id) ?? this.pinned.get(id) ?? null; }
}

// Where each built-in instrument's parameters' holder sits in its owner's engine chain
// (ripple_engine::chain::FreeChain::params_slot): the owner's own instrument at DEVICE_SLOTS,
// its Instrument or Drum Rack's chain c's at DEVICE_SLOTS + 1 + c. Map of id -> slot.
export function instrumentSlots(devices) {
  const out = new Map();
  const top = topInstrument(devices);
  if (top && isPlainInstrument(top.kind)) out.set(top.id, DEVICE_SLOTS);
  else if (top && isChainRack(top.kind)) {
    top.chains.forEach((c, i) => { const d = chainInstrument(c); if (d && i < CHAINS_PER_TRACK) out.set(d.id, DEVICE_SLOTS + 1 + i); });
  }
  return out;
}

// The automation code of a device parameter, for the engine (Param::Unit).
export const unitParam = (slot, kind, field) => {
  const i = layoutIndex(kind, field);
  return slot == null || i < 0 ? null : UNIT_PARAMS_AT + slot * DEVICE_FLOATS + i;
};

// The master's devices with the fixed chain's settings in their places: `m.eq`, `m.comp` and
// `m.limiter` (masterOf's, or an export's loudness search's) on the first device of each kind;
// a limiter switched on where there is none goes at the end. `off` switches every device off
// (a render before the master).
export function masterDevices(m, off = false) {
  let list = Array.isArray(m?.devices) ? m.devices : [{ id: 'eq', kind: 'eq', ...eqOf(m?.eq) }, { id: 'comp', kind: 'comp', ...compOf(m?.comp) }, { id: 'limiter', kind: 'limiter', ...limiterOf(m?.limiter) }];
  for (const k of ['eq', 'comp', 'limiter']) {
    if (!m?.[k]) continue;
    const i = list.findIndex((d) => d.kind === k);
    if (i >= 0) list = list.map((d, j) => (j === i ? { ...d, ...m[k], id: d.id, kind: k } : d));
    else if (k === 'limiter' && m.limiter.on) list = [...list, { ...trackLimiterOf(m.limiter), id: newDeviceId(list, 'limiter'), kind: 'limiter' }];
  }
  return off ? mapDevices(list, (d) => ({ ...d, on: false })) : list;
}

// ---- ARA (desktop app): plug-ins such as Melodyne that edit the song's clips ----

// The song's ARA archives (room.ara): [{ factory, name, archive, file }], each a document
// controller's edits kept as a file of the song's ARA folder. Unknown entries are left out.
export function araArchivesOf(room) {
  const list = Array.isArray(room?.ara) ? room.ara : [];
  const str = (v, n = 200) => (typeof v === 'string' ? v.slice(0, n) : '');
  const out = [];
  for (const a of list) {
    const factory = str(a?.factory);
    const file = str(a?.file);
    // A file of the song's folder: a plain name, nothing that climbs out of it.
    if (!factory || !file || /[\\/]|^\.\.?$/.test(file) || out.some((x) => x.factory === factory)) continue;
    out.push({ factory, name: str(a?.name, 80) || factory, archive: str(a?.archive), file });
  }
  return out;
}

// Keeps the song's ARA archives (no undo step of its own: as a plug-in's settings). Null when
// nothing changed.
export function setAraArchives(world, roomId, list) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const next = araArchivesOf({ ara: list });
  if (JSON.stringify(next) === JSON.stringify(araArchivesOf(room))) return null;
  updateRoom(world, roomId, next.length ? { ara: next } : { ara: undefined });
  return next;
}

// An archive's file name in the ARA folder: its factory's ID made safe, then a hash of its
// bytes, so a version keeps the file it was saved with and the same edits are one file.
export function araFileName(factory, bytes) {
  let h = 0x811c9dc5;
  for (let i = 0; i < bytes.length; i++) h = Math.imul(h ^ bytes[i], 0x01000193) >>> 0;
  const safe = String(factory).replace(/[^A-Za-z0-9._-]+/g, '_').slice(0, 60) || 'ara';
  return `${safe}-${h.toString(16).padStart(8, '0')}.araarchive`;
}

// ---- Track Delay (M29; added here at the end, additively) ----

// A track heard later (+) or earlier (-) than the rest, milliseconds, as Live's mixer has it:
// the field `trackDelay` (not stored at 0). Set through ripple-song's `setTrackDelay` command
// (engine/crates/ripple-song/src/cmd/trackdelay.rs); the engine takes it in frames
// (ripple_engine::trackdelay: later in a line of the track's own, earlier through delay
// compensation, so at most the compensation's room early). Not automatable, as in Live.
export const TRACK_DELAY_MAX_MS = 1000;
export function trackDelayOf(v) {
  return typeof v === 'number' && Number.isFinite(v) && v !== 0 ? clamp(v, -TRACK_DELAY_MAX_MS, TRACK_DELAY_MAX_MS) : 0;
}
// The delay in frames at 48 kHz (what the engine is sent), and back.
export const trackDelayFrames = (t) => Math.round(trackDelayOf(t?.trackDelay) * 48);
export const trackDelayMs = (frames) => frames / 48;
// As the mixer shows it: in ms (two decimals) or, with the toggle, in samples.
export function trackDelayText(ms, samples = false) {
  const v = trackDelayOf(ms);
  if (samples) return `${Math.round(v * 48)} smp`;
  return `${(Math.round(v * 100) / 100).toFixed(2)} ms`;
}
