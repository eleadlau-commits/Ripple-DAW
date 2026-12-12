// Round four of the sound (M19 W5): Pedal, Erosion, Vinyl Distortion, Resonators, Spectrum and
// Tuner (engine fx4.rs), the LFO, Envelope Follower and Shaper modulators (modulators.rs), the
// Analog and Electric instruments (analog.rs, electric.rs) and the Sampler's Simpler modes
// (sampler.rs SimplerSettings). Each settings maker gives a device's saved fields, every value
// held to its range; core/lite.js DEVICE_KINDS reads them in each kind's engine order.
//
//   pedal        { on, type: PEDAL_KINDS, gain 0..1, output dB, bass, mid, treble -1..1,
//                midFreq: PEDAL_MIDS, sub, mix 0..1 }
//   erosion      { on, mode: EROSION_MODES, freq Hz, width 0..1, amount 0..1 }
//   vinyl        { on, traceDrive, traceFreq, traceWidth (oct), pinchDrive, pinchFreq,
//                pinchWidth, pinchSoft, pinchStereo, crackle, density }
//   resonators   { on, filter: RESONATOR_FILTERS, filterFreq, modeB, decay, color, width, note,
//                fine, gain1, res: [4 × { on, semis, cents, gain }] (II..V), mix, output }
//   spectrum, tuner  { on }: they only look (the engine copies what they hear to a probe).
//   lfo          { on, wave: LFO_WAVES, sync, rate Hz, beats, amount, offset, jitter, smooth,
//                invert, maps }
//   envFollower  { on, gain dB, rise ms, fall ms, amount, invert, maps }
//   shaper       { on, sync, rate Hz, beats, amount, offset, smooth, points: [{ x, y }] (2..16,
//                x in order), maps }
//                A modulator's `maps`: [{ device (an id on the same track), field (one of that
//                device's kindParams, or `param:<n>` of a plug-in), min, max }], written like a
//                rack macro's (the engine runs a modulator as a rack whose every macro is its
//                value).
//   analog       { osc: [2 × { wave, oct, semi, detune, width, level }], noise, noiseColor,
//                filter: [2 × { type, cutoff, res, drive, key, env }], routing, filter2,
//                filterEnv, amp ({ attack, decay, sustain, release } ms), lfo: [2 × { wave,
//                rate, dest, amount }], mono, glide, velAmp, velFilter, gain }
//   electric     { stiffness, force, noise, decay, color, bar, barDecay, damper, damperNoise,
//                symmetry, distance, gain }
//   the Sampler  + { mode: SIMPLER_MODES, fadeIn, fadeOut (ms), trigger (One-Shot and Slice
//                play to the end), slicePoly, warp (slices follow the song's tempo), sampleBpm,
//                slices: [starts as shares of the sample, in order] (up to MAX_SLICES) }

import { DEVICE_KINDS } from './devices/registry.js';

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const num = (v, d) => (Number.isFinite(Number(v)) ? Number(v) : d);
const pick = (list, v, d) => (list.includes(v) ? v : d);
const flag = (v, d) => (v == null ? d : !!v);
const adsr = (a, d) => ({
  attack: clamp(num(a?.attack, d.attack), 0.1, 20000),
  decay: clamp(num(a?.decay, d.decay), 1, 20000),
  sustain: clamp(num(a?.sustain, d.sustain), 0, 1),
  release: clamp(num(a?.release, d.release), 1, 20000),
});

export const PEDAL_KINDS = ['overdrive', 'distortion', 'fuzz'];
export const PEDAL_MIDS = ['low', 'mid', 'high'];
export function pedalOf(x) {
  return {
    on: !!x?.on,
    type: pick(PEDAL_KINDS, x?.type, 'overdrive'),
    gain: clamp(num(x?.gain, 0.5), 0, 1),
    output: clamp(num(x?.output, 0), -36, 12),
    bass: clamp(num(x?.bass, 0), -1, 1),
    mid: clamp(num(x?.mid, 0), -1, 1),
    midFreq: pick(PEDAL_MIDS, x?.midFreq, 'mid'),
    treble: clamp(num(x?.treble, 0), -1, 1),
    sub: !!x?.sub,
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

export const EROSION_MODES = ['noise', 'sine', 'wide'];
export function erosionOf(x) {
  return {
    on: !!x?.on,
    mode: pick(EROSION_MODES, x?.mode, 'noise'),
    freq: clamp(num(x?.freq, 6000), 800, 18000),
    width: clamp(num(x?.width, 0.5), 0.01, 1),
    amount: clamp(num(x?.amount, 0.3), 0, 1),
  };
}

export function vinylOf(x) {
  return {
    on: !!x?.on,
    traceDrive: clamp(num(x?.traceDrive, 0.4), 0, 1),
    traceFreq: clamp(num(x?.traceFreq, 4000), 50, 18000),
    traceWidth: clamp(num(x?.traceWidth, 2), 0.1, 4),
    pinchDrive: clamp(num(x?.pinchDrive, 0), 0, 1),
    pinchFreq: clamp(num(x?.pinchFreq, 2000), 50, 18000),
    pinchWidth: clamp(num(x?.pinchWidth, 1), 0.1, 4),
    pinchSoft: flag(x?.pinchSoft, true),
    pinchStereo: flag(x?.pinchStereo, true),
    crackle: clamp(num(x?.crackle, 0.2), 0, 1),
    density: clamp(num(x?.density, 0.3), 0, 1),
  };
}

export const RESONATOR_FILTERS = ['off', 'lowpass', 'bandpass', 'highpass', 'notch'];
// II..V of the five: a minor chord with its fifth and octave, as the engine's default.
const RES_DEFAULTS = [{ semis: 12, gain: 0.8 }, { semis: 7, gain: 0.7 }, { semis: 3, gain: 0.6 }, { semis: 19, gain: 0.5 }];
export function resonatorsOf(x) {
  return {
    on: !!x?.on,
    filter: pick(RESONATOR_FILTERS, x?.filter, 'off'),
    filterFreq: clamp(num(x?.filterFreq, 1000), 20, 18000),
    modeB: !!x?.modeB,
    decay: clamp(num(x?.decay, 0.5), 0, 1),
    color: clamp(num(x?.color, 0.5), 0, 1),
    width: clamp(num(x?.width, 1), 0, 1),
    note: clamp(num(x?.note, 48), 24, 108),
    fine: clamp(num(x?.fine, 0), -50, 50),
    gain1: clamp(num(x?.gain1, 1), 0, 1),
    res: RES_DEFAULTS.map((d, i) => {
      const r = Array.isArray(x?.res) ? x.res[i] : null;
      return {
        on: flag(r?.on, true),
        semis: clamp(Math.round(num(r?.semis, d.semis)), -24, 24),
        cents: clamp(num(r?.cents, 0), -50, 50),
        gain: clamp(num(r?.gain, d.gain), 0, 1),
      };
    }),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
    output: clamp(num(x?.output, 0), -36, 12),
  };
}
// A resonator's pitch (MIDI note) and level: I is the note, II..V are offsets from it.
export function resonatorNotes(s) {
  const out = [{ note: s.note + s.fine / 100, gain: s.gain1, on: true }];
  for (const r of s.res) out.push({ note: s.note + r.semis + (s.fine + r.cents) / 100, gain: r.gain, on: r.on });
  return out.map((r) => ({ ...r, note: s.modeB ? r.note - 12 : r.note }));
}

// Spectrum and Tuner only look: on by default.
export const meterOf = (x) => ({ on: x?.on !== false });

// ---- Modulators ----

export const MOD_MAPS = 32; // ripple_engine::chain::MACRO_MAPS
export const MOD_KINDS = ['lfo', 'envFollower', 'shaper'];
// A device module (core/devices/) that is a modulator says so on its kind (the MIDI Shaper).
export const isModulator = (kind) => MOD_KINDS.includes(kind) || !!DEVICE_KINDS[kind]?.modulator;
export const LFO_WAVES = ['sine', 'triangle', 'sawUp', 'sawDown', 'square', 'random', 'smooth'];
// Synced rates (beats per cycle) a modulator offers.
export const MOD_BEATS = [[0.0625, '1/64'], [0.125, '1/32'], [0.25, '1/16'], [0.5, '1/8'], [1, '1/4'], [2, '1/2'], [4, '1 bar'], [8, '2 bars'], [16, '4 bars'], [32, '8 bars'], [64, '16 bars']];
export function modMapsOf(list) {
  return (Array.isArray(list) ? list : []).filter((m) => typeof m?.device === 'string' && typeof m?.field === 'string')
    .slice(0, MOD_MAPS).map((m) => ({ device: m.device, field: m.field, min: num(m.min, 0), max: num(m.max, 1) }));
}
const beatsOf = (v, d) => clamp(num(v, d), 1 / 16, 64);
export function lfoOf(x) {
  return {
    on: !!x?.on,
    wave: pick(LFO_WAVES, x?.wave, 'sine'),
    sync: !!x?.sync,
    rate: clamp(num(x?.rate, 1), 0.01, 40),
    beats: beatsOf(x?.beats, 1),
    amount: clamp(num(x?.amount, 1), 0, 1),
    offset: clamp(num(x?.offset, 0), 0, 1),
    jitter: clamp(num(x?.jitter, 0), 0, 1),
    smooth: clamp(num(x?.smooth, 0), 0, 1),
    invert: !!x?.invert,
    maps: modMapsOf(x?.maps),
  };
}
export function envFollowerOf(x) {
  return {
    on: !!x?.on,
    gain: clamp(num(x?.gain, 0), -24, 24),
    rise: clamp(num(x?.rise, 10), 0.1, 1000),
    fall: clamp(num(x?.fall, 200), 1, 5000),
    amount: clamp(num(x?.amount, 1), 0, 1),
    invert: !!x?.invert,
    maps: modMapsOf(x?.maps),
  };
}
export const SHAPER_POINTS = 16;
const SHAPER_DEFAULT = [{ x: 0, y: 0 }, { x: 0.5, y: 1 }, { x: 1, y: 0 }];
export function shaperPoints(list) {
  const src = Array.isArray(list) && list.length >= 2 ? list : SHAPER_DEFAULT;
  let last = 0;
  return src.slice(0, SHAPER_POINTS).map((p) => {
    const x = clamp(num(p?.x, last), last, 1);
    last = x;
    return { x, y: clamp(num(p?.y, 0), 0, 1) };
  });
}
export function shaperOf(x) {
  return {
    on: !!x?.on,
    sync: flag(x?.sync, true),
    rate: clamp(num(x?.rate, 1), 0.01, 40),
    beats: beatsOf(x?.beats, 4),
    amount: clamp(num(x?.amount, 1), 0, 1),
    offset: clamp(num(x?.offset, 0), 0, 1),
    smooth: clamp(num(x?.smooth, 0), 0, 1),
    points: shaperPoints(x?.points),
    maps: modMapsOf(x?.maps),
  };
}
// The Shaper's level 0..1 at `phase` (0..1) before its amount: straight lines between the
// points (as modulators.rs shaper_at, without its smoothing).
export function shaperAt(points, phase) {
  const p = ((phase % 1) + 1) % 1;
  if (p <= points[0].x) return points[0].y;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1], b = points[i];
    if (p <= b.x) return b.x - a.x < 1e-6 ? b.y : a.y + ((p - a.x) / (b.x - a.x)) * (b.y - a.y);
  }
  return points.at(-1).y;
}
// The LFO's value 0..1 at `phase`, without jitter or smoothing (modulators.rs lfo_value); the
// random waves draw as steps of a fixed pattern.
const RANDOM = [0.3, -0.7, 0.9, -0.2, 0.55, -0.95, 0.1, -0.4];
export function modLfoAt(s, phase) {
  const p = (((phase + s.offset) % 1) + 1) % 1;
  const k = Math.floor(phase + s.offset);
  const r = (i) => RANDOM[((i % 8) + 8) % 8];
  const w = {
    sine: Math.sin(2 * Math.PI * p), triangle: 1 - 4 * Math.abs(p - 0.5), sawUp: 2 * p - 1, sawDown: 1 - 2 * p,
    square: p < 0.5 ? 1 : -1, random: r(k), smooth: r(k - 1) + (r(k) - r(k - 1)) * (0.5 - 0.5 * Math.cos(Math.PI * p)),
  }[s.wave] ?? 0;
  const v = s.invert ? -w : w;
  return clamp(0.5 + 0.5 * s.amount * v, 0, 1);
}

// ---- Instruments ----

export const ANALOG_WAVES = ['sine', 'saw', 'pulse', 'noise'];
export const ANALOG_FILTERS = ['lp12', 'lp24', 'bp', 'hp12', 'hp24', 'notch'];
export const ANALOG_ROUTINGS = ['serial', 'parallel', 'split'];
export const ANALOG_LFO_WAVES = ['sine', 'triangle', 'saw', 'square', 'random'];
export const ANALOG_LFO_DESTS = ['pitch', 'filter1', 'filter2', 'filters', 'width', 'amp'];
const OSC_DEFAULTS = [{ wave: 'saw', detune: 0, level: 0.7 }, { wave: 'pulse', detune: 7, level: 0.5 }];
const FILTER_DEFAULTS = [{ type: 'lp24', cutoff: 1800, key: 0.5, env: 2 }, { type: 'hp12', cutoff: 120, key: 0, env: 0 }];
const LFO_DEFAULTS = [{ wave: 'sine', rate: 5, dest: 'pitch' }, { wave: 'triangle', rate: 0.5, dest: 'filter1' }];
const two = (list, i) => (Array.isArray(list) ? list[i] : null);
export function analogOf(x) {
  return {
    osc: OSC_DEFAULTS.map((d, i) => {
      const o = two(x?.osc, i);
      return {
        wave: pick(ANALOG_WAVES, o?.wave, d.wave),
        oct: clamp(Math.round(num(o?.oct, 0)), -3, 3),
        semi: clamp(Math.round(num(o?.semi, 0)), -12, 12),
        detune: clamp(num(o?.detune, d.detune), -100, 100),
        width: clamp(num(o?.width, 0.5), 0.05, 0.95),
        level: clamp(num(o?.level, d.level), 0, 1),
      };
    }),
    noise: clamp(num(x?.noise, 0), 0, 1),
    noiseColor: clamp(num(x?.noiseColor, 0.5), 0, 1),
    filter: FILTER_DEFAULTS.map((d, i) => {
      const f = two(x?.filter, i);
      return {
        type: pick(ANALOG_FILTERS, f?.type, d.type),
        cutoff: clamp(num(f?.cutoff, d.cutoff), 20, 20000),
        res: clamp(num(f?.res, 0.25), 0, 1),
        drive: clamp(num(f?.drive, 0), 0, 1),
        key: clamp(num(f?.key, d.key), 0, 1),
        env: clamp(num(f?.env, d.env), -8, 8),
      };
    }),
    routing: pick(ANALOG_ROUTINGS, x?.routing, 'serial'),
    filter2: !!x?.filter2,
    filterEnv: adsr(x?.filterEnv, { attack: 2, decay: 600, sustain: 0.3, release: 400 }),
    amp: adsr(x?.amp, { attack: 2, decay: 800, sustain: 0.8, release: 300 }),
    lfo: LFO_DEFAULTS.map((d, i) => {
      const l = two(x?.lfo, i);
      return {
        wave: pick(ANALOG_LFO_WAVES, l?.wave, d.wave),
        rate: clamp(num(l?.rate, d.rate), 0.01, 40),
        dest: pick(ANALOG_LFO_DESTS, l?.dest, d.dest),
        amount: clamp(num(l?.amount, 0), 0, 1),
      };
    }),
    mono: !!x?.mono,
    glide: clamp(num(x?.glide, 0), 0, 5000),
    velAmp: clamp(num(x?.velAmp, 0.6), 0, 1),
    velFilter: clamp(num(x?.velFilter, 0.2), 0, 1),
    gain: clamp(num(x?.gain, -12), -60, 12),
  };
}
// Analog's numbers for the engine (analog.rs AnalogSettings::from_floats), and the same numbers
// as its device kind's layout (its parameters' holder, code 102).
const ADSR = (p) => ['attack', 'decay', 'sustain', 'release'].map((k) => `${p}.${k}`);
export const ANALOG_LAYOUT = [
  ...[0, 1].flatMap((i) => [[`osc.${i}.wave`, ANALOG_WAVES], `osc.${i}.oct`, `osc.${i}.semi`, `osc.${i}.detune`, `osc.${i}.width`, `osc.${i}.level`]),
  'noise', 'noiseColor',
  ...[0, 1].flatMap((i) => [[`filter.${i}.type`, ANALOG_FILTERS], `filter.${i}.cutoff`, `filter.${i}.res`, `filter.${i}.drive`, `filter.${i}.key`, `filter.${i}.env`]),
  ['routing', ANALOG_ROUTINGS], 'filter2', ...ADSR('filterEnv'), ...ADSR('amp'),
  ...[0, 1].flatMap((i) => [[`lfo.${i}.wave`, ANALOG_LFO_WAVES], `lfo.${i}.rate`, [`lfo.${i}.dest`, ANALOG_LFO_DESTS], `lfo.${i}.amount`]),
  'mono', 'glide', 'velAmp', 'velFilter', 'gain',
];
export function analogFloats(s) {
  const a = (e) => [e.attack, e.decay, e.sustain, e.release];
  return [
    ...s.osc.flatMap((o) => [ANALOG_WAVES.indexOf(o.wave), o.oct, o.semi, o.detune, o.width, o.level]),
    s.noise, s.noiseColor,
    ...s.filter.flatMap((f) => [ANALOG_FILTERS.indexOf(f.type), f.cutoff, f.res, f.drive, f.key, f.env]),
    ANALOG_ROUTINGS.indexOf(s.routing), s.filter2 ? 1 : 0,
    ...a(s.filterEnv), ...a(s.amp),
    ...s.lfo.flatMap((l) => [ANALOG_LFO_WAVES.indexOf(l.wave), l.rate, ANALOG_LFO_DESTS.indexOf(l.dest), l.amount]),
    s.mono ? 1 : 0, s.glide, s.velAmp, s.velFilter, s.gain,
  ];
}

const ELECTRIC_FIELDS = [['stiffness', 0.4], ['force', 0.6], ['noise', 0.2], ['decay', 0.5], ['color', 0.4], ['bar', 0.5], ['barDecay', 0.6], ['damper', 0.5], ['damperNoise', 0.2], ['symmetry', 0.35], ['distance', 0.4]];
export function electricOf(x) {
  const out = {};
  for (const [k, d] of ELECTRIC_FIELDS) out[k] = clamp(num(x?.[k], d), k === 'symmetry' ? -1 : 0, 1);
  out.gain = clamp(num(x?.gain, -6), -60, 12);
  return out;
}
// Electric's numbers for the engine (electric.rs ElectricSettings::from_floats).
export const electricFloats = (s) => [...ELECTRIC_FIELDS.map(([k]) => s[k]), s.gain];
// The same numbers as its device kind's layout (its parameters' holder, code 103).
export const ELECTRIC_LAYOUT = [...ELECTRIC_FIELDS.map(([k]) => k), 'gain'];

// ---- The Sampler's Simpler modes ----

export const SIMPLER_MODES = ['classic', 'oneShot', 'slice'];
export const MAX_SLICES = 128;
export const SIMPLER_FLOATS = 136; // ripple_engine::sampler::SIMPLER_FLOATS
// The Simpler fields of samplerOf.
export function simplerOf(x) {
  let last = 0;
  const slices = [];
  for (const v of Array.isArray(x?.slices) ? x.slices : []) {
    const s = Number(v);
    if (!Number.isFinite(s) || s < last || s >= 1 || slices.length >= MAX_SLICES) continue;
    if (slices.length && s - last < 1e-4) continue;
    slices.push(s);
    last = s;
  }
  return {
    mode: pick(SIMPLER_MODES, x?.mode, 'classic'),
    fadeIn: clamp(num(x?.fadeIn, 0), 0, 2000),
    fadeOut: clamp(num(x?.fadeOut, 0), 0, 2000),
    trigger: flag(x?.trigger, true),
    slicePoly: !!x?.slicePoly,
    warp: !!x?.warp,
    sampleBpm: clamp(num(x?.sampleBpm, 120), 20, 999),
    slices,
  };
}
// Slice starts from slices as [start, end] pairs (core/lite.js transientSlices, beatSlices).
export const slicesFrom = (pairs) => pairs.map(([a]) => a);
// The Simpler numbers for the engine (sampler.rs SimplerSettings::from_floats); warp: the
// slices' length factor (the sample's tempo over the song's), 1 when not warped.
export function simplerFloats(s, songBpm) {
  const v = new Array(SIMPLER_FLOATS).fill(0);
  const warp = s.warp && songBpm > 0 ? s.sampleBpm / songBpm : 0;
  v.splice(0, 7, SIMPLER_MODES.indexOf(s.mode), s.fadeIn, s.fadeOut, s.trigger ? 1 : 0, s.slicePoly ? 1 : 0, warp, s.slices.length);
  s.slices.forEach((x, i) => { v[8 + i] = x; });
  return v;
}

// ---- Probes: what a Spectrum or Tuner hears, for its card ----
//
// The engine has PROBES rings (fx4.rs); a meter writes to the one numbered in its settings
// (1..PROBES, 0 none). Numbers are handed out per meter (by its owner's DeviceSlots and its
// id) and given back when the meter goes.
export const PROBES = 16;
const probeOwners = new WeakMap(); // DeviceSlots → Map(id → probe)
const probeUsed = new Set();
export function keepProbes(slots, ids) {
  let m = probeOwners.get(slots);
  if (!m) probeOwners.set(slots, (m = new Map()));
  const live = new Set(ids);
  for (const [id, p] of [...m]) if (!live.has(id)) { m.delete(id); probeUsed.delete(p); }
  for (const id of ids) {
    if (m.has(id)) continue;
    let p = 1;
    while (probeUsed.has(p) && p <= PROBES) p++;
    if (p > PROBES) continue;
    m.set(id, p);
    probeUsed.add(p);
  }
  return m;
}
// The probe a meter writes to (0: none yet).
export const probeOf = (slots, id) => probeOwners.get(slots)?.get(id) ?? 0;

// A pitch in Hz as a note: { note (MIDI, rounded), name, cents }.
const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
export function pitchNote(hz, a4 = 440) {
  if (!(hz > 0)) return null;
  const n = 69 + 12 * Math.log2(hz / a4);
  const note = Math.round(n);
  return { note, name: `${NOTE_NAMES[((note % 12) + 12) % 12]}${Math.floor(note / 12) - 2}`, cents: Math.round((n - note) * 100) };
}
