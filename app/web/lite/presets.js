// Presets: a built-in device's settings, or a whole instrument's (the synth, the Sampler, a
// Drum Rack kit), saved by name and loaded onto any track. As JSON:
//   { format: 'ripple-preset', v: 1, kind, name, settings, samples?: { [media]: { mime, data } } }
// kind is 'synth', 'sampler', 'drums', or a device's key ('eq', 'reverb', ...). A sampler or
// kit preset carries its audio (base64), so it loads into any song; the media ids are kept, so
// loading it twice keeps one copy of each file. Every value is made valid on the way in (the
// same rules as the song's), so an old or hand-edited preset can't break a track.
// node --test app/web/lite/presets.test.mjs

import * as L from '../../../core/lite.js';
import * as DS from '../../../core/drumsynth.js';
import { KIT_PADS, SOUND_NAMES, mediaId } from './kit.js';

export const FORMAT = 'ripple-preset';
export const VERSION = 1;
// Every instrument a track can play (core/devices/registry.js INSTRUMENTS, picker order).
export const INSTRUMENTS = L.INSTRUMENT_KINDS;
// Devices whose settings a preset can hold: every kind of the chain (core/lite.js DEVICE_KINDS:
// audio and MIDI effects, and the Audio Effect Rack with all it holds), not the plug-ins.
// Instrument, Drum and MIDI Effect Racks are presets too (rack presets: chains, zones, macros,
// variations and every device inside, with the samples they play).
export const RACK_PRESETS = ['instrumentRack', 'drumRack', 'midiRack'];
export const DEVICE_KINDS = [...new Set([...Object.keys(L.DEVICE_SETTINGS), ...L.AUDIO_KINDS, ...L.MIDI_KINDS, 'rack', ...RACK_PRESETS])];
export const KIND_NAMES = {
  ...Object.fromEntries(INSTRUMENTS.map((k) => [k, L.INSTRUMENTS[k].name])),
  ...Object.fromEntries(L.DEVICES.map((d) => [d.key, d.name])),
  ...Object.fromEntries(DEVICE_KINDS.filter((k) => !L.DEVICE_SETTINGS[k]).map((k) => [k, L.DEVICE_KINDS[k].name])),
};

export const isKind = (k) => INSTRUMENTS.includes(k) || DEVICE_KINDS.includes(k);

// The settings for a kind, made valid.
export function settingsOf(kind, x) {
  if (kind === 'synth') return L.synthOf(x);
  if (kind === 'sampler') return L.samplerOf(x);
  if (kind === 'drums') return L.drumsOf(x);
  if (kind === 'wavetable') return L.wavetableOf(x);
  if (kind === 'drift') return L.driftOf(x);
  if (kind === 'fm') return L.fmOf(x);
  if (L.INSTRUMENTS[kind]) return L.INSTRUMENTS[kind].of(x);
  if (L.isRackKind(kind)) {
    // A rack as it would sit on a track, without its own id (each load gets fresh ids).
    const { id, kind: _k, uid: _u, ...rest } = L.deviceOf({ ...(x || {}), id: kind, kind }) || {};
    return { ...rest, on: true };
  }
  if (L.DEVICE_SETTINGS[kind]) return { ...L.DEVICE_SETTINGS[kind](x), on: true };
  // A device module that listens to a sidechain (Transient Shaper) keeps one, as on a track.
  if (DEVICE_KINDS.includes(kind)) return { ...L.DEVICE_KINDS[kind].settings(x || null, false), on: true, ...(L.DEVICE_MODULES[kind]?.kind?.keyed ? { sidechain: L.sidechainOf(x?.sidechain) } : {}) };
  throw new Error(`Not a preset kind: ${kind}`);
}

// The audio files a preset's settings play.
export function mediaOf(kind, settings) {
  if (kind === 'sampler' || L.INSTRUMENTS[kind]?.media) return settings.media ? [settings.media] : [];
  if (kind === 'drums') return [...new Set(settings.pads.map((p) => p.media).filter(Boolean))];
  if (kind === 'wavetable') return [...new Set(settings.osc.filter((o) => o.table === 'user' && o.media).map((o) => o.media))];
  if (RACK_PRESETS.includes(kind)) {
    // Every instrument inside, by what it plays.
    const inside = L.flatDevices(L.subChains(settings).flatMap((c) => c.devices));
    const of = (d) => (d.kind === 'drumSampler' ? (d.media ? [d.media] : []) : ['sampler', 'wavetable'].includes(d.kind) || L.INSTRUMENTS[d.kind]?.media ? mediaOf(d.kind, d) : []);
    return [...new Set(inside.flatMap(of))];
  }
  return [];
}

// A preset, made valid. samples: { [media]: { mime, data } }, only those its settings play.
export function makePreset(kind, name, settings, samples = {}) {
  if (!isKind(kind)) throw new Error(`Not a preset kind: ${kind}`);
  const s = settingsOf(kind, settings);
  const out = { format: FORMAT, v: VERSION, kind, name: String(name || KIND_NAMES[kind]).trim().slice(0, 80) || KIND_NAMES[kind], settings: s };
  const keep = {};
  for (const m of mediaOf(kind, s)) {
    const f = samples[m];
    if (f && typeof f.data === 'string') keep[m] = { mime: typeof f.mime === 'string' ? f.mime : 'audio/wav', data: f.data };
  }
  if (Object.keys(keep).length) out.samples = keep;
  return out;
}

export const encodePreset = (p) => JSON.stringify(makePreset(p.kind, p.name, p.settings, p.samples));

// A preset from JSON text (or an object); throws an Error people can read if it isn't one.
export function decodePreset(text) {
  let x;
  try { x = typeof text === 'string' ? JSON.parse(text) : text; } catch { throw new Error('This preset file is damaged.'); }
  if (x?.format !== FORMAT) throw new Error('Not a Ripple preset.');
  if (!(x.v <= VERSION)) throw new Error('This preset is from a newer Ripple Workspace.');
  if (!isKind(x.kind)) throw new Error(`Ripple Workspace has no ${x.kind} device.`);
  return makePreset(x.kind, x.name, x.settings, x.samples || {});
}

// A track's settings for `kind` as a preset (samples: the song's files, by media id): device
// `id`'s when given (each device has its own Save), else the first of that kind.
export function capture(track, kind, name, files = {}, id = null) {
  const dev = id ? L.findDevice(track.devices, id) : DEVICE_KINDS.includes(kind) ? L.flatDevices(track.devices).find((d) => d.kind === kind) : null;
  const settings = dev || (kind === 'synth' ? track.instrument : kind === 'sampler' ? track.sampler : kind === 'drums' ? track.drums : kind === 'wavetable' ? track.wavetable : track[kind]);
  if (!settings) throw new Error(`This track has no ${KIND_NAMES[kind] || kind}.`);
  return makePreset(kind, name, settings, files);
}

// Loads a preset onto a track (one undo step's worth of changes): an instrument becomes what
// the track plays (a VST3 instrument there makes way); a device preset adds a new device with
// its settings (any kind can be there more than once). Returns the track, or null (no such track, or a
// group track, which plays nothing). The preset's samples must already be in the song.
export function applyPreset(world, roomId, lane, p) {
  const t = L.ownerOf(world, roomId, lane);
  if (!t || t.group) return null;
  if (INSTRUMENTS.includes(p.kind)) {
    if (t.ret) return null; // a return track plays no instrument
    if (t.plugins.some((x) => x.slot === -1)) L.setPlugin(world, roomId, lane, -1, null);
    L.setInstrument(world, roomId, lane, p.kind);
    const key = L.INSTRUMENTS[p.kind].field;
    const settings = structuredClone(p.settings);
    // A preset of an instrument that plays a sample (the Granulator, Looplet) without a sample
    // of its own (the factory ones) keeps the one playing.
    if (L.INSTRUMENTS[p.kind].media && !settings.media) Object.assign(settings, { media: t[key]?.media ?? null, name: t[key]?.name ?? '' });
    return L.setTrack(world, roomId, lane, { [key]: settings });
  }
  // An Instrument or Drum Rack becomes what the track plays; a MIDI Effect Rack goes with its
  // MIDI effects (both make an audio track an instrument track).
  if (RACK_PRESETS.includes(p.kind)) {
    if (t.ret || t.master) return null;
    if (!t.instrument) L.setInstrument(world, roomId, lane, 'synth');
    if (p.kind !== 'midiRack' && L.ownerOf(world, roomId, lane).plugins.some((x) => x.slot === -1)) L.setPlugin(world, roomId, lane, -1, null);
  }
  // A device preset comes in as a new device at the end of the chain (racks with fresh ids).
  return L.insertDevice(world, roomId, lane, p.kind, { settings: structuredClone(p.settings) })?.track ?? null;
}

// Loads a preset into a rack's chain (`into`: { rack, chain }): a device preset as a new device
// at the chain's end, an instrument preset (not a kit) as the chain's instrument. Returns the
// track, or null when it can't go there.
export function applyPresetInto(world, roomId, lane, p, into) {
  const kind = L.INSTRUMENT_DEVICES.includes(p.kind) ? p.kind : INSTRUMENTS.includes(p.kind) ? null : p.kind;
  if (!kind) return null;
  return L.insertDevice(world, roomId, lane, kind, { into, settings: structuredClone(p.settings) })?.track ?? null;
}

// ---- Factory presets ----

const synth = (name, x) => makePreset('synth', name, x);
export const FACTORY = [
  synth('Bass', {
    osc1: 'saw', osc2: 'square', semis: -12, cents: 4, mix: 0.4, sub: 0.6, cutoff: 520, resonance: 0.35, filterEnv: 2.6,
    amp: { attack: 1, decay: 260, sustain: 0.75, release: 90 }, filter: { attack: 1, decay: 180, sustain: 0.1, release: 120 }, gain: -10,
  }),
  synth('Sub Bass', {
    osc1: 'sine', osc2: 'triangle', semis: 0, cents: 0, mix: 0.2, sub: 0.8, cutoff: 900, resonance: 0.05, filterEnv: 0,
    amp: { attack: 3, decay: 400, sustain: 0.9, release: 120 }, gain: -8,
  }),
  synth('Pad', {
    osc1: 'saw', osc2: 'saw', semis: 0, cents: 12, mix: 0.5, sub: 0.15, cutoff: 1400, resonance: 0.15, filterEnv: 1,
    amp: { attack: 900, decay: 1500, sustain: 0.8, release: 2200 }, filter: { attack: 1200, decay: 2000, sustain: 0.4, release: 2000 }, gain: -16,
  }),
  synth('Lead', {
    osc1: 'square', osc2: 'saw', semis: 7, cents: 6, mix: 0.35, sub: 0, cutoff: 3200, resonance: 0.3, filterEnv: 1.5,
    amp: { attack: 4, decay: 300, sustain: 0.8, release: 180 }, filter: { attack: 2, decay: 350, sustain: 0.4, release: 200 }, gain: -14,
  }),
  synth('Pluck', {
    osc1: 'saw', osc2: 'triangle', semis: 12, cents: 3, mix: 0.3, sub: 0.1, cutoff: 700, resonance: 0.4, filterEnv: 4,
    amp: { attack: 0.5, decay: 380, sustain: 0, release: 260 }, filter: { attack: 0.5, decay: 220, sustain: 0, release: 200 }, gain: -12,
  }),
  synth('Keys', {
    osc1: 'triangle', osc2: 'sine', semis: 12, cents: 2, mix: 0.25, sub: 0.2, cutoff: 2600, resonance: 0.1, filterEnv: 1.2,
    amp: { attack: 2, decay: 900, sustain: 0.35, release: 400 }, filter: { attack: 1, decay: 600, sustain: 0.2, release: 400 }, gain: -12,
  }),
];

// Wavetable factory presets: each starts from the defaults (wavetableOf) and changes a few things.
const osc = (a, b = {}) => [{ on: true, ...a }, { on: false, ...b }];
const mod = (source, dest, amount) => ({ source, dest, amount });
const wt = (name, x) => makePreset('wavetable', name, x);
export const FACTORY_WAVETABLE = [
  wt('Morph Pad', {
    osc: osc({ table: 'basic', position: 0.2, unison: 4, detune: 0.3, spread: 0.8, level: 0.7 }, { on: true, table: 'harmonics', position: 0.3, semis: 12, level: 0.4 }),
    filter: [{ type: 'lowpass', cutoff: 1800, resonance: 0.15, env: 1 }, { type: 'off' }],
    env: [{ attack: 900, decay: 1500, sustain: 0.8, release: 2200 }, { attack: 1200, decay: 2000, sustain: 0.5, release: 2000 }, { attack: 3000, decay: 2000, sustain: 1, release: 2000 }],
    lfo: [{ shape: 'sine', rate: 0.15 }, { shape: 'triangle', rate: 0.07 }],
    mods: [mod('lfo1', 'posA', 0.35), mod('env3', 'posB', 0.6), mod('lfo2', 'cutoff1', 0.1)],
    gain: -16,
  }),
  wt('Formant Lead', {
    osc: osc({ table: 'formant', position: 0, unison: 2, detune: 0.15, spread: 0.3 }),
    filter: [{ type: 'lowpass', cutoff: 6000, resonance: 0.2, env: 0.5 }, { type: 'off' }],
    env: [{ attack: 5, decay: 300, sustain: 0.85, release: 200 }],
    lfo: [{ shape: 'triangle', rate: 0.6 }],
    mods: [mod('lfo1', 'posA', 0.5), mod('modwheel', 'pitch', 0.02)],
    gain: -14,
  }),
  wt('Ladder Bass', {
    osc: osc({ table: 'basic', position: 0.66, level: 0.8 }, { on: true, table: 'pwm', position: 0.3, semis: -12, level: 0.5 }),
    sub: 0.5,
    filter: [{ type: 'ladder', cutoff: 280, resonance: 0.55, env: 3.2, key: 0.5 }, { type: 'off' }],
    env: [{ attack: 1, decay: 260, sustain: 0.75, release: 90 }, { attack: 1, decay: 180, sustain: 0.05, release: 120 }],
    gain: -10,
  }),
  wt('Supersaw', {
    osc: osc({ table: 'basic', position: 0.66, unison: 8, detune: 0.45, spread: 1, level: 0.8 }),
    filter: [{ type: 'lowpass', cutoff: 5200, resonance: 0.1, env: 0.8 }, { type: 'highpass', cutoff: 120 }],
    env: [{ attack: 8, decay: 600, sustain: 0.8, release: 400 }],
    gain: -16,
  }),
  wt('Sync Pluck', {
    osc: osc({ table: 'sync', position: 0.1, level: 0.8 }),
    filter: [{ type: 'lowpass', cutoff: 900, resonance: 0.35, env: 4 }, { type: 'off' }],
    env: [{ attack: 0.5, decay: 380, sustain: 0, release: 260 }, { attack: 0.5, decay: 220, sustain: 0, release: 200 }],
    mods: [mod('env2', 'posA', 0.7), mod('velocity', 'cutoff1', 0.2)],
    gain: -12,
  }),
  wt('Fold Growl', {
    osc: osc({ table: 'fold', position: 0.2, unison: 2, detune: 0.1 }),
    filter: [{ type: 'bandpass', cutoff: 1200, resonance: 0.4 }, { type: 'lowpass', cutoff: 3000 }],
    lfo: [{ shape: 'saw', rate: 4 }],
    mods: [mod('lfo1', 'posA', 0.4), mod('lfo1', 'cutoff1', 0.25)],
    gain: -14,
  }),
];

// ---- Round two factory presets: Drift, FM and the new effects ----

const drift = (name, x) => makePreset('drift', name, x);
export const FACTORY_DRIFT = [
  drift('Analog Bass', { osc1: 'saw', osc2: 'square', oct2: -1, level2: 0.6, cutoff: 420, resonance: 0.35, ladder: true, envAmount: 0.45, amp: { attack: 1, decay: 300, sustain: 0.8, release: 90 }, env2: { attack: 1, decay: 220, sustain: 0, release: 120 }, mode: 'mono', glide: 40, gain: -10 }),
  drift('Warm Pad', { osc1: 'shark', shape: 0.4, osc2: 'saw', detune: 0.12, level2: 0.6, cutoff: 1500, resonance: 0.1, envAmount: 0.2, drift: 0.6, amp: { attack: 700, decay: 1500, sustain: 0.8, release: 1800 }, env2: { attack: 1200, decay: 2000, sustain: 0.5, release: 1800 }, lfoAmount: 0.15, lfoRate: 0.3, mode: 'stereo', spread: 0.8, gain: -16 }),
  drift('Pulse Lead', { osc1: 'pulse', shape: 0.3, osc2: 'saw', oct2: 1, level2: 0.25, cutoff: 3500, resonance: 0.25, envAmount: 0.25, lfoDest: 'shape', lfoAmount: 0.3, lfoRate: 4, mode: 'mono', glide: 60, amp: { attack: 3, decay: 300, sustain: 0.85, release: 160 }, gain: -14 }),
  drift('Soft Keys', { osc1: 'triangle', shape: 0.2, osc2: 'sine', oct2: 1, level2: 0.3, cutoff: 2800, envAmount: 0.3, velocity: 0.8, modSource: 'velocity', modDest: 'cutoff', modAmount: 0.4, amp: { attack: 2, decay: 1100, sustain: 0.3, release: 450 }, env2: { attack: 1, decay: 600, sustain: 0.1, release: 400 }, gain: -12 }),
  drift('Noise Sweep', { osc1: 'saturated', level1: 0.3, level2: 0, noise: 0.8, cutoff: 600, resonance: 0.6, envAmount: 0.7, amp: { attack: 400, decay: 3000, sustain: 0.5, release: 2000 }, env2: { attack: 2500, decay: 3000, sustain: 0.2, release: 2000 }, gain: -18 }),
];

const op = (ratio, level, amp = {}, more = {}) => ({ ratio, level, amp: { attack: 1, decay: 800, sustain: 0.6, release: 300, ...amp }, ...more });
const fm = (name, x) => makePreset('fm', name, x);
export const FACTORY_FM = [
  fm('E. Piano', { algorithm: 4, ops: [op(1, 1, { decay: 1800, sustain: 0.2, release: 500 }), op(14, 0.25, { decay: 300, sustain: 0 }, { velocity: 0.9 }), op(1, 0.8, { decay: 2200, sustain: 0.3, release: 500 }), op(1, 0.3, { decay: 900, sustain: 0.1 })], gain: -12 }),
  fm('FM Bass', { algorithm: 0, ops: [op(1, 1, { decay: 400, sustain: 0.7, release: 80 }), op(1, 0.55, { decay: 250, sustain: 0.2 }), op(2, 0.2, { decay: 150, sustain: 0 }), op(1, 0)], feedback: 0.2, glide: 20, gain: -10 }),
  fm('Bell', { algorithm: 4, ops: [op(1, 1, { decay: 4000, sustain: 0, release: 2000 }), op(3.5, 0.45, { decay: 2500, sustain: 0 }), op(1, 0.6, { decay: 3000, sustain: 0, release: 2000 }), op(7.1, 0.25, { decay: 1200, sustain: 0 })], gain: -14 }),
  fm('Brass', { algorithm: 0, ops: [op(1, 1, { attack: 40, decay: 600, sustain: 0.8, release: 200 }), op(1, 0.5, { attack: 60, decay: 500, sustain: 0.6 }), op(1, 0.2, { attack: 80, decay: 400, sustain: 0.5 }), op(1, 0)], feedback: 0.35, vibrato: 0.1, lfoRate: 5.5, filter: 'lowpass', cutoff: 5000, gain: -14 }),
  fm('Organ', { algorithm: 7, ops: [op(1, 0.8, { attack: 3, sustain: 1, release: 60 }), op(2, 0.5, { attack: 3, sustain: 1, release: 60 }), op(3, 0.35, { attack: 3, sustain: 1, release: 60 }), op(4, 0.25, { attack: 3, sustain: 1, release: 60 })], vibrato: 0.08, lfoRate: 6.5, gain: -14 }),
  fm('Metal Pluck', { algorithm: 10, ops: [op(1, 1, { decay: 700, sustain: 0, release: 300 }), op(2.01, 0.4, { decay: 400, sustain: 0 }), op(3.98, 0.35, { decay: 350, sustain: 0 }), op(5.4, 0.5, { decay: 200, sustain: 0 })], feedback: 0.15, gain: -12 }),
];

// The new effects' factory presets, by device key (each starts from the device's defaults).
const fx = (kind, name, x) => makePreset(kind, name, x);
export const FACTORY_FX = [
  fx('echo', 'Tape Slap', { sync: false, timeL: 110, feedback: 0.15, wow: 0.3, flutter: 0.25, noise: 0.1, lowPass: 5000, mix: 0.3 }),
  fx('echo', 'Dub Delay', { beatsL: 0.75, feedback: 0.8, highPass: 300, lowPass: 2500, resonance: 0.35, reverb: 0.3, reverbLoop: true, mix: 0.4 }),
  fx('echo', 'Ping-Pong Eighths', { beatsL: 0.5, mode: 'pingPong', feedback: 0.5, wow: 0.05, flutter: 0.02, mix: 0.3 }),
  fx('echo', 'Ducked Vocal Echo', { beatsL: 0.75, beatsR: 1, link: false, feedback: 0.4, duck: 0.8, mix: 0.35 }),
  fx('drumBuss', 'Punchy Kit', { drive: 0.3, crunch: 0.15, transients: 0.4, boom: 0.25, boomFreq: 55 }),
  fx('drumBuss', 'Crushed Room', { driveType: 'hard', drive: 0.8, crunch: 0.6, damp: 6000, transients: -0.3, mix: 0.7 }),
  fx('drumBuss', '808 Boom', { drive: 0.15, boom: 0.6, boomFreq: 45, boomDecay: 0.7 }),
  fx('roar', 'Warm Saturation', { routing: 'single', shape1: 'tube', drive1: 9, mix: 0.8 }),
  fx('roar', 'Fold Growl', { routing: 'serial', shape1: 'fold', drive1: 18, filter1: 'bandpass', freq1: 900, res1: 0.5, shape2: 'soft', drive2: 6 }),
  fx('roar', 'Multiband Grit', { routing: 'multiband', shape1: 'soft', drive1: 6, shape2: 'tube', drive2: 12, shape3: 'crush', drive3: 4, level3: -6, comp: 0.3 }),
  fx('roar', 'Screaming Feedback', { routing: 'single', shape1: 'diode', drive1: 20, feedback: 0.6, fbTime: 12, fbFreq: 1800, mix: 0.6 }),
  fx('shifter', 'Octave Up', { mode: 'pitch', pitch: 12, mix: 0.5 }),
  fx('shifter', 'Fifth Below', { mode: 'pitch', pitch: -7, mix: 0.4 }),
  fx('shifter', 'Barber Pole', { mode: 'frequency', freq: 2, feedback: 0.6, mix: 0.5 }),
  fx('shifter', 'Ring Bells', { mode: 'ring', freq: 440, lfoAmount: 0.2, lfoRate: 0.3, mix: 0.6 }),
  fx('vocoder', 'Robot Voice', { carrier: 'saw', pitch: 45, bands: 24 }),
  fx('vocoder', 'Whisper', { carrier: 'noise', bands: 32, release: 40 }),
  fx('vocoder', 'Track Carrier', { carrier: 'external', bands: 40, unvoiced: 0.3 }),
  fx('hybrid', 'Concert Hall', { space: 'hall', decay: 2.8, size: 0.75, predelay: 25, mix: 0.3 }),
  fx('hybrid', 'Small Room', { space: 'room', decay: 0.7, size: 0.3, damp: 0.5, mix: 0.25 }),
  fx('hybrid', 'Bright Plate', { space: 'plate', decay: 1.8, damp: 0.15, mix: 0.3 }),
  fx('hybrid', 'Cathedral', { space: 'cathedral', decay: 5.5, size: 1, predelay: 60, blend: 0.3, mix: 0.35 }),
  fx('hybrid', 'Gated Drums', { space: 'gated', decay: 1, size: 0.5, mix: 0.4 }),
];

// The factory presets of devices in modules of their own (core/devices/, each module's
// `presets`), in their kinds' order.
export const FACTORY_DEVICES = Object.values(L.DEVICE_MODULES).sort((a, b) => (a.kind.code ?? 1e9) - (b.kind.code ?? 1e9))
  .flatMap((m) => (m.presets || []).map(([name, x]) => fx(m.key, name, x)));

// Round three effects' factory presets (each starts from the device's defaults; Auto Pan's are
// in its module).
export const FACTORY_FX3 = [
  fx('beatRepeat', 'Stutter Fill', { interval: 4, offset: 12, grid: 0.125, gate: 4, mixMode: 'insert' }),
  fx('beatRepeat', 'Halftime Repeats', { grid: 0.5, pitch: -12, pitchDecay: 0.3, gate: 8, mixMode: 'insert' }),
  fx('beatRepeat', 'Glitch Variation', { interval: 1, offset: 2, chance: 0.4, variation: 6, auto: true, gate: 2, mixMode: 'insert' }),
  fx('beatRepeat', 'Filtered Roll', { grid: 0.25, decay: 0.3, filter: true, freq: 2000, width: 2, gate: 16 }),
  fx('grainDelay', 'Shimmer', { pitch: 12, spray: 30, feedback: 0.6, freq: 40, mix: 0.35 }),
  fx('grainDelay', 'Octave Down Cloud', { pitch: -12, spray: 200, random: 0.1, freq: 20, feedback: 0.4 }),
  fx('grainDelay', 'Granular Smear', { time: 250, spray: 500, random: 0.4, freq: 100 }),
  fx('grainDelay', 'Synced Sparkle', { sync: true, beats: 0.75, pitch: 7, random: 0.2, feedback: 0.5 }),
  fx('amp', 'Clean Sparkle', { model: 'clean', gain: 0.3, treble: 0.7, presence: 0.6 }),
  fx('amp', 'Blues Crunch', { model: 'blues', gain: 0.6, middle: 0.7 }),
  fx('amp', 'Rock Rhythm', { model: 'rock', gain: 0.65, bass: 0.6, treble: 0.6 }),
  fx('amp', 'Lead Sustain', { model: 'lead', gain: 0.85, middle: 0.65, presence: 0.6 }),
  fx('amp', 'Heavy Chug', { model: 'heavy', gain: 0.9, bass: 0.7, middle: 0.3 }),
  fx('amp', 'Bass Grit', { model: 'bass', gain: 0.45, bass: 0.7 }),
  fx('cabinet', '4x12 Close', { speaker: '4x12' }),
  fx('cabinet', '2x12 Room', { speaker: '2x12', mic: 'condenser', position: 'far' }),
  fx('cabinet', '1x12 Off Axis', { speaker: '1x12', position: 'offAxis' }),
  fx('cabinet', 'Bass 4x10', { speaker: '4x10bass' }),
  fx('corpus', 'Marimba Body', { body: 'marimba', freq: 440, decay: 0.45, material: 0.7, mix: 0.6 }),
  fx('corpus', 'Steel Plate', { body: 'plate', freq: 180, decay: 0.7, material: 0.05 }),
  fx('corpus', 'Tuned String', { body: 'string', freq: 110, decay: 0.6, hit: 0.15 }),
  fx('corpus', 'Drum Membrane', { body: 'membrane', freq: 90, decay: 0.35, mix: 0.7 }),
  fx('corpus', 'Hollow Tube', { body: 'tube', freq: 330, decay: 0.5 }),
  fx('spectralResonator', 'Harmonic Drone', { pitch: 36, decay: 4000, harmonics: 32, mix: 0.6 }),
  fx('spectralResonator', 'Bell Shimmer', { pitch: 72, stretch: 0.6, harmonics: 16, decay: 2500 }),
  fx('spectralResonator', 'Unison Choir', { pitch: 48, unison: 4, detune: 20, tilt: -0.5 }),
  fx('spectralResonator', 'Metallic', { pitch: 60, stretch: -0.7, sharpness: 1 }),
  fx('spectralTime', 'Frozen Pad', { freeze: true, delay: false, fade: 400, mix: 1 }),
  fx('spectralTime', 'Spectral Echoes', { time: 375, feedback: 0.6, tilt: 0.4, delayMix: 0.6 }),
  fx('spectralTime', 'Smeared Shimmer', { spray: 0.7, shift: 120, feedback: 0.7, mix: 0.4 }),
  fx('spectralTime', 'Beat Freeze', { freeze: true, retrigger: true, freezeBeats: 1, fade: 30, delay: false, mix: 1 }),
];

// Round four's effects and modulators (core/sound4.js).
export const FACTORY_FX4 = [
  fx('pedal', 'Warm Overdrive', { type: 'overdrive', gain: 0.4, mid: 0.3, treble: -0.1 }),
  fx('pedal', 'Crunch Distortion', { type: 'distortion', gain: 0.6, bass: 0.2, treble: 0.2, output: -4 }),
  fx('pedal', 'Fuzz Wall', { type: 'fuzz', gain: 0.85, mid: -0.4, sub: true, output: -6 }),
  fx('pedal', 'Bass Drive', { type: 'overdrive', gain: 0.5, sub: true, midFreq: 'low', mix: 0.7 }),
  fx('erosion', 'Digital Grit', { mode: 'noise', freq: 9000, width: 0.3, amount: 0.4 }),
  fx('erosion', 'Ring Fizz', { mode: 'sine', freq: 3200, amount: 0.5 }),
  fx('erosion', 'Wide Hiss', { mode: 'wide', freq: 12000, width: 0.8, amount: 0.25 }),
  fx('vinyl', 'Old Record', { traceDrive: 0.5, crackle: 0.35, density: 0.4 }),
  fx('vinyl', 'Dusty Loop', { traceDrive: 0.3, pinchDrive: 0.25, crackle: 0.5, density: 0.6 }),
  fx('vinyl', 'Pinched Mids', { traceDrive: 0, pinchDrive: 0.6, pinchFreq: 1500, crackle: 0 }),
  fx('resonators', 'Minor Chord', { note: 48, decay: 0.6, mix: 0.5 }),
  fx('resonators', 'Octaves', { note: 36, res: [{ semis: 12 }, { semis: 24 }, { semis: -12 }, { semis: 19 }], decay: 0.7, color: 0.7 }),
  fx('resonators', 'Hollow Mode B', { note: 55, modeB: true, decay: 0.5, filter: 'bandpass', filterFreq: 800 }),
  fx('spectrum', 'Spectrum', {}),
  fx('tuner', 'Tuner', {}),
  fx('lfo', 'Slow Sine', { wave: 'sine', rate: 0.25, amount: 1 }),
  fx('lfo', 'Eighth Square', { wave: 'square', sync: true, beats: 0.5, amount: 0.8 }),
  fx('lfo', 'Random Steps', { wave: 'random', sync: true, beats: 0.25, smooth: 0.2 }),
  fx('envFollower', 'Fast Follow', { rise: 3, fall: 80, gain: 6 }),
  fx('envFollower', 'Ducking Follow', { rise: 5, fall: 250, invert: true }),
  fx('shaper', 'Ramp Up', { sync: true, beats: 4, points: [{ x: 0, y: 0 }, { x: 1, y: 1 }] }),
  fx('shaper', 'Pumping', { sync: true, beats: 1, points: [{ x: 0, y: 0 }, { x: 0.15, y: 1 }, { x: 1, y: 1 }] }),
  fx('shaper', 'Stutter Gate', { sync: true, beats: 1, points: [{ x: 0, y: 1 }, { x: 0.25, y: 1 }, { x: 0.26, y: 0 }, { x: 0.5, y: 0 }, { x: 0.51, y: 1 }, { x: 0.75, y: 1 }, { x: 0.76, y: 0 }, { x: 1, y: 0 }] }),
  fx('hybrid', 'Your Own Space', { space: 'user', decay: 2, mix: 0.3 }),
];

// Round four's instruments (core/sound4.js): Analog and Electric.
export const FACTORY_ANALOG = [
  makePreset('analog', 'Classic Bass', { osc: [{ wave: 'saw', level: 0.8 }, { wave: 'pulse', oct: -1, level: 0.6 }], filter: [{ type: 'lp24', cutoff: 380, res: 0.35, env: 3 }], filterEnv: { attack: 1, decay: 250, sustain: 0.1, release: 120 }, amp: { attack: 1, decay: 400, sustain: 0.8, release: 100 }, mono: true, glide: 30, gain: -10 }),
  makePreset('analog', 'Brass Stab', { osc: [{ wave: 'saw' }, { wave: 'saw', detune: 9 }], filter: [{ type: 'lp12', cutoff: 900, env: 3.5 }], filterEnv: { attack: 40, decay: 300, sustain: 0.4, release: 200 }, amp: { attack: 20, decay: 400, sustain: 0.8, release: 200 }, gain: -14 }),
  makePreset('analog', 'Wide Pad', { osc: [{ wave: 'saw', detune: -8 }, { wave: 'saw', detune: 8 }], filter: [{ type: 'lp24', cutoff: 1400, env: 1 }, { type: 'hp12', cutoff: 200 }], filter2: true, routing: 'serial', amp: { attack: 900, decay: 1500, sustain: 0.8, release: 1800 }, lfo: [{ wave: 'triangle', rate: 0.3, dest: 'filter1', amount: 0.2 }], gain: -16 }),
  makePreset('analog', 'Sync Lead', { osc: [{ wave: 'pulse', width: 0.3 }, { wave: 'saw', oct: 1, level: 0.3 }], filter: [{ type: 'lp24', cutoff: 3000, res: 0.3 }], lfo: [{ wave: 'sine', rate: 5.5, dest: 'pitch', amount: 0.04 }, { wave: 'triangle', rate: 0.4, dest: 'width', amount: 0.5 }], mono: true, glide: 60, gain: -14 }),
];
export const FACTORY_ELECTRIC = [
  makePreset('electric', 'Classic Tines', {}),
  makePreset('electric', 'Bell Piano', { stiffness: 0.7, bar: 0.8, color: 0.7, decay: 0.7, distance: 0.6 }),
  makePreset('electric', 'Bark Piano', { force: 0.9, symmetry: 0.7, distance: 0.15, gain: -9 }),
  makePreset('electric', 'Soft Felt', { stiffness: 0.1, force: 0.3, noise: 0.05, damper: 0.3, color: 0.2 }),
];

// The Granulator's (core/granular.js): settings without a sample, so they play the one loaded.
export const FACTORY_GRANULATOR = L.GRANULATOR_PRESETS.filter(([n]) => n !== 'Init').map(([name]) => makePreset('granulator', name, L.granulatorPreset(name)));
// The Drum Synth's voices and the Mallet's bodies (core/drumsynth.js).
export const FACTORY_DRUM_SYNTH = DS.FACTORY_DRUM_SYNTH.map(([name, x]) => makePreset('drumSynth', name, x));
export const FACTORY_MALLET = DS.FACTORY_MALLET.map(([name, x]) => makePreset('mallet', name, x));
// The Drum Synth Kit: a Drum Rack whose pads each play a Drum Synth voice (no samples).
export const FACTORY_DRUM_SYNTH_KIT = makePreset('drumRack', 'Drum Synth Kit', {
  name: 'Drum Synth Kit',
  chains: DS.DRUM_SYNTH_KIT.map(([note, name], i) => {
    const x = DS.FACTORY_DRUM_SYNTH.find(([n]) => n === name)[1];
    return { id: `pad-${i}`, name, note, choke: name.endsWith('Hat') ? 1 : 0, devices: [{ id: `drumSynth-${i}`, kind: 'drumSynth', on: true, ...DS.drumSynthOf(x) }] };
  }),
});
// Tension (core/tension.js TENSION_PRESETS): bowed, struck and plucked strings.
export const FACTORY_TENSION = L.TENSION_PRESETS.map((p) => makePreset('tension', p.name, p.settings));

// Every instrument's factory presets, by its key, for the browser: the lists above, and a
// module's own (core/devices/<name>.js `presets`).
export const FACTORY_INSTRUMENTS = {
  synth: FACTORY, wavetable: FACTORY_WAVETABLE, drift: FACTORY_DRIFT, fm: FACTORY_FM, analog: FACTORY_ANALOG, electric: FACTORY_ELECTRIC,
  granulator: FACTORY_GRANULATOR, drumSynth: FACTORY_DRUM_SYNTH, mallet: FACTORY_MALLET, tension: FACTORY_TENSION,
};
for (const [k, i] of Object.entries(L.INSTRUMENTS)) if (i.presets && !FACTORY_INSTRUMENTS[k]) FACTORY_INSTRUMENTS[k] = i.presets.map(([name, x]) => makePreset(k, name, x));

// Multiband and Mid-Side Racks: Audio Effect Racks split into bands or into mid and side.
const band = (name, devices = [], x = {}) => ({ name, volume: 1, pan: 0, devices, ...x });
const dev = (kind, id, x) => ({ id, kind, on: true, ...x });
export const FACTORY_SPLIT_RACKS = [
  makePreset('rack', 'Multiband Rack (3 bands)', { name: 'Multiband Rack', split: { kind: 'bands', bands: 3, crossovers: [250, 2500, 8000] }, chains: [band('Low < 250'), band('250–2.5k'), band('High > 2.5k')] }),
  makePreset('rack', 'Multiband Dynamics', {
    name: 'Multiband Dynamics', split: { kind: 'bands', bands: 3, crossovers: [120, 2500, 8000] },
    chains: [
      band('Low < 120', [dev('comp', 'comp', { threshold: -24, ratio: 3, attack: 30, release: 200, makeup: 2 })]),
      band('120–2.5k', [dev('comp', 'comp-2', { threshold: -20, ratio: 2, attack: 15, release: 150, makeup: 1 })]),
      band('High > 2.5k', [dev('comp', 'comp-3', { threshold: -22, ratio: 3, attack: 3, release: 80, makeup: 1.5 })]),
    ],
  }),
  makePreset('rack', 'Four Band Split', { name: 'Four Band Split', split: { kind: 'bands', bands: 4, crossovers: [100, 800, 5000] }, chains: [band('Low < 100'), band('100–800'), band('800–5k'), band('High > 5k')] }),
  makePreset('rack', 'Mid-Side Rack', { name: 'Mid-Side Rack', split: { kind: 'midSide' }, chains: [band('Mid'), band('Side')] }),
  makePreset('rack', 'Mid-Side Widener', { name: 'Mid-Side Widener', split: { kind: 'midSide' }, chains: [band('Mid'), band('Side', [dev('utility', 'utility', { gain: 4 })])] }),
  makePreset('rack', 'Mid-Side Air', {
    name: 'Mid-Side Air', split: { kind: 'midSide' },
    chains: [band('Mid', [dev('eq', 'eq', { cut: 30 })]), band('Side', [dev('eq', 'eq-2', { cut: 150, high: 3 })])],
  }),
];

// The Ripple Kit: the factory one-shots (kit.js) on the pads; their audio is made when loaded.
export const FACTORY_KIT = makePreset('drums', 'Ripple Kit', {
  pads: Array.from({ length: L.PADS }, (_, i) => {
    const k = KIT_PADS.find(([p]) => p === i);
    return k ? { media: mediaId(k[1]), name: SOUND_NAMES[k[1]], choke: k[2] || 0, oneShot: true } : null;
  }),
});

// ---- Character tags (the browser's tag filters, tags.js TAG_GROUPS) ----

// What a built-in preset sounds like, from its name and a few of its settings: a sound type
// for an instrument's preset (bass, pad, lead, keys, pluck, a drum) and character words for
// any (warm, bright, dark, ...). Plain words from the filters' groups; [] when nothing fits.
const NAME_WORDS = [
  [/\b(sub|bass|808|boom|growl)\b/i, ['bass']],
  [/\b(pad|choir|drone|cloud|strings?|texture|wash)\b/i, ['pad']],
  [/\b(lead|solo|scream)/i, ['lead']],
  [/\bpluck|\bharp|\bpizz/i, ['pluck', 'short']],
  [/\b(keys|piano|tines|organ|felt|rhodes|clav)/i, ['keys']],
  [/\b(bell|marimba|mallet|vibe|glock|metal|steel|ring)/i, ['metallic']],
  [/\bkick\b/i, ['kick']], [/\b(snare|clap|rim)\b/i, ['snare']], [/\b(hat|hihat|cymbal|crash|ride)\b/i, ['hat']],
  [/\b(tom|conga|bongo|cowbell|perc|shaker|wood|block)\b/i, ['perc']], [/\bkit\b/i, ['drums']],
  [/\b(warm|tube|tape|analog|vintage|dusty|old|felt)\b/i, ['warm']],
  [/\b(bright|air|sparkle|shimmer|glass|crisp)\b/i, ['bright']],
  [/\b(dark|deep|low|muffled|dub)\b/i, ['dark']],
  [/\b(soft|gentle|smooth|whisper)\b/i, ['soft']],
  [/\b(hard|punch|punchy|heavy|stab|brass)\b/i, ['hard']],
  [/\b(wide|super|unison|ping-pong|stereo|hall|cathedral)\b/i, ['wide']],
  [/\b(clean)\b/i, ['clean']],
  [/\b(grit|crush|crushed|fuzz|distortion|drive|overdrive|crunch|dirty|erosion|growl|fold|bark|hiss|noise|glitch|fizz)\b/i, ['dirty']],
  [/\b(morph|sweep|evolving|frozen|freeze|drone|cloud|smear|shimmer)\b/i, ['evolving']],
  [/\b(slap|gated|room|short|stutter|stab)\b/i, ['short']],
  [/\b(hall|cathedral|long|drone|frozen|sustain)\b/i, ['long']],
  [/\b(fx|riser|sweep|noise sweep|glitch)\b/i, ['fx']],
];
const firstNumber = (x, keys) => {
  for (const k of keys) {
    const v = k.split('.').reduce((o, p) => (o == null ? undefined : o[p]), x);
    if (typeof v === 'number' && Number.isFinite(v)) return v;
  }
  return null;
};
export function presetCharacter(p) {
  const tags = new Set();
  for (const [re, add] of NAME_WORDS) if (re.test(p?.name || '')) for (const t of add) tags.add(t);
  const s = p?.settings || {};
  const instrument = INSTRUMENTS.includes(p?.kind) || RACK_PRESETS.includes(p?.kind);
  if (instrument) {
    // Slow to start: a pad's; a long release: long; a cutoff low or high: dark or bright.
    const attack = firstNumber(s, ['amp.attack', 'env.0.attack', 'ops.0.amp.attack']);
    const release = firstNumber(s, ['amp.release', 'env.0.release', 'ops.0.amp.release']);
    const sustain = firstNumber(s, ['amp.sustain', 'env.0.sustain']);
    const cutoff = firstNumber(s, ['cutoff', 'filter.0.cutoff']);
    const unison = firstNumber(s, ['osc.0.unison']);
    if (attack != null && attack >= 300) { tags.add('evolving'); tags.add('soft'); if (![...tags].some((t) => ['bass', 'lead', 'keys', 'pluck'].includes(t))) tags.add('pad'); }
    if (release != null && release >= 1500) tags.add('long');
    if (sustain === 0 && attack != null && attack < 5) tags.add('short');
    if (cutoff != null && cutoff <= 600 && !tags.has('bright')) tags.add('dark');
    if (cutoff != null && cutoff >= 3000 && !tags.has('dark')) tags.add('bright');
    if (unison != null && unison >= 4) tags.add('wide');
    if (p.kind === 'drums' || p.kind === 'drumRack') tags.add('drums');
  } else {
    // An effect has no type, only characters.
    for (const t of ['bass', 'pad', 'lead', 'keys', 'pluck', 'kick', 'snare', 'hat', 'perc', 'drums']) tags.delete(t);
    const mix = firstNumber(s, ['mix']);
    if (mix != null && mix <= 0.3 && !tags.has('dirty')) tags.add('clean');
  }
  return [...tags].sort();
}
