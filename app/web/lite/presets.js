// Presets: a built-in device's settings, or a whole instrument's (the synth, the Sampler, a
// Drum Rack kit), saved by name and loaded onto any track. As JSON:
//   { format: 'ripple-preset', v: 1, kind, name, settings, samples?: { [media]: { mime, data } } }
// kind is 'synth', 'sampler', 'drums', or a device's key ('eq', 'reverb', ...). A sampler or
// kit preset carries its audio (base64), so it loads into any song; the media ids are kept, so
// loading it twice keeps one copy of each file. Every value is made valid on the way in (the
// same rules as the song's), so an old or hand-edited preset can't break a track.
// node --test app/web/lite/presets.test.mjs

import * as L from '../../../core/lite.js';
import { KIT_PADS, SOUND_NAMES, mediaId } from './kit.js';

export const FORMAT = 'ripple-preset';
export const VERSION = 1;
export const INSTRUMENTS = ['synth', 'sampler', 'drums', 'wavetable'];
// Devices whose settings a preset can hold: every kind of the chain (core/lite.js DEVICE_KINDS:
// audio and MIDI effects, and the Audio Effect Rack with all it holds), not the plug-ins.
export const DEVICE_KINDS = [...new Set([...Object.keys(L.DEVICE_SETTINGS), ...L.AUDIO_KINDS, ...L.MIDI_KINDS, 'rack'])];
export const KIND_NAMES = {
  synth: 'Synth', sampler: 'Sampler', drums: 'Drum Rack', wavetable: 'Wavetable',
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
  if (kind === 'rack') {
    // A rack as it would sit on a track, without its own id (each load gets fresh ids).
    const { id, kind: _k, ...rest } = L.deviceOf({ ...(x || {}), id: 'rack', kind: 'rack' }) || {};
    return { ...rest, on: true };
  }
  if (L.DEVICE_SETTINGS[kind]) return { ...L.DEVICE_SETTINGS[kind](x), on: true };
  if (DEVICE_KINDS.includes(kind)) return { ...L.DEVICE_KINDS[kind].settings(x || null, false), on: true };
  throw new Error(`Not a preset kind: ${kind}`);
}

// The audio files a preset's settings play.
export function mediaOf(kind, settings) {
  if (kind === 'sampler') return settings.media ? [settings.media] : [];
  if (kind === 'drums') return [...new Set(settings.pads.map((p) => p.media).filter(Boolean))];
  if (kind === 'wavetable') return [...new Set(settings.osc.filter((o) => o.table === 'user' && o.media).map((o) => o.media))];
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
    const key = p.kind === 'synth' ? 'instrument' : p.kind;
    return L.setTrack(world, roomId, lane, { [key]: structuredClone(p.settings) });
  }
  // A device preset comes in as a new device at the end of the chain (racks with fresh ids).
  return L.insertDevice(world, roomId, lane, p.kind, { settings: structuredClone(p.settings) })?.track ?? null;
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

// The Ripple Kit: the factory one-shots (kit.js) on the pads; their audio is made when loaded.
export const FACTORY_KIT = makePreset('drums', 'Ripple Kit', {
  pads: Array.from({ length: L.PADS }, (_, i) => {
    const k = KIT_PADS.find(([p]) => p === i);
    return k ? { media: mediaId(k[1]), name: SOUND_NAMES[k[1]], choke: k[2] || 0, oneShot: true } : null;
  }),
});
