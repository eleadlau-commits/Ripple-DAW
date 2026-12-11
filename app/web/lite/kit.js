// The factory sounds: drum one-shots synthesized here (no recorded samples, so nothing anyone
// owns), made the first time the browser needs them, a drum kit of them for the Drum Rack, and a
// two-bar beat to preview. 48 kHz mono floats; deterministic (a seeded noise), so the same
// sound has the same bytes, and its media id can be fixed: loading the kit twice keeps one copy.

import { wavFloat32 } from './wav.js';

const RATE = 48000;
const TAU = Math.PI * 2;

// A seeded noise in [-1, 1) (xorshift32).
function noise(seed) {
  let s = seed >>> 0 || 1;
  return () => {
    s ^= s << 13; s >>>= 0;
    s ^= s >>> 17;
    s ^= s << 5; s >>>= 0;
    return s / 2147483648 - 1;
  };
}

const buf = (seconds) => new Float32Array(Math.round(seconds * RATE));
const env = (t, decay) => Math.exp(-t / decay);
// A one-pole high-pass, in place.
function highpass(x, hz) {
  const a = 1 / (1 + (TAU * hz) / RATE);
  let px = 0, py = 0;
  for (let i = 0; i < x.length; i++) { const y = a * (py + x[i] - px); px = x[i]; py = y; x[i] = y; }
  return x;
}
function lowpass(x, hz) {
  const a = 1 - Math.exp((-TAU * hz) / RATE);
  let y = 0;
  for (let i = 0; i < x.length; i++) { y += a * (x[i] - y); x[i] = y; }
  return x;
}
// Scales to a peak of `peak`, with a short fade at the end so it never clicks off.
function finish(x, peak = 0.9) {
  let m = 0;
  for (const v of x) m = Math.max(m, Math.abs(v));
  const g = m > 0 ? peak / m : 0;
  const fade = Math.min(x.length, 240);
  for (let i = 0; i < x.length; i++) x[i] *= g * Math.min(1, (x.length - i) / fade);
  return x;
}

// A pitched drum: a sine falling from `hi` to `lo` Hz, with a click at the start.
function drum(seconds, hi, lo, sweep, decay, click = 0.3, seed = 1) {
  const x = buf(seconds);
  const n = noise(seed);
  let ph = 0;
  for (let i = 0; i < x.length; i++) {
    const t = i / RATE;
    const f = lo + (hi - lo) * Math.exp(-t / sweep);
    ph += (TAU * f) / RATE;
    x[i] = Math.sin(ph) * env(t, decay) + click * n() * env(t, 0.002);
  }
  return finish(x);
}

function metal(seconds, decay, hp, seed) {
  const n = noise(seed);
  const x = buf(seconds);
  for (let i = 0; i < x.length; i++) x[i] = n() * env(i / RATE, decay);
  return finish(highpass(highpass(x, hp), hp), 0.7);
}

export const SOUNDS = {
  kick: () => drum(0.6, 160, 46, 0.035, 0.22, 0.35, 11),
  snare: () => {
    const n = noise(23);
    const x = buf(0.35);
    let ph = 0;
    for (let i = 0; i < x.length; i++) {
      const t = i / RATE;
      ph += (TAU * (180 + 60 * Math.exp(-t / 0.01))) / RATE;
      x[i] = 0.55 * Math.sin(ph) * env(t, 0.05) + 0.8 * n() * env(t, 0.09);
    }
    return finish(highpass(x, 120));
  },
  clap: () => {
    const n = noise(37);
    const x = buf(0.4);
    for (let i = 0; i < x.length; i++) {
      const t = i / RATE;
      // Three quick hands, then the room.
      const burst = [0, 0.011, 0.022].reduce((a, s) => a + (t >= s ? env(t - s, 0.004) : 0), 0);
      x[i] = n() * (burst + 0.6 * env(Math.max(0, t - 0.025), 0.08) * (t >= 0.025 ? 1 : 0));
    }
    return finish(lowpass(highpass(x, 800), 6000));
  },
  hatClosed: () => metal(0.12, 0.022, 6000, 41),
  hatOpen: () => metal(0.6, 0.18, 6000, 43),
  crash: () => metal(2, 0.55, 3500, 47),
  rim: () => {
    const x = buf(0.08);
    const n = noise(53);
    for (let i = 0; i < x.length; i++) { const t = i / RATE; x[i] = Math.sin(TAU * 1700 * t) * env(t, 0.008) + 0.4 * n() * env(t, 0.003); }
    return finish(highpass(x, 400));
  },
  tomLow: () => drum(0.6, 130, 82, 0.06, 0.2, 0.15, 61),
  tomMid: () => drum(0.5, 190, 120, 0.05, 0.17, 0.15, 67),
  tomHigh: () => drum(0.45, 260, 170, 0.04, 0.14, 0.15, 71),
  cowbell: () => {
    const x = buf(0.4);
    for (let i = 0; i < x.length; i++) {
      const t = i / RATE;
      const sq = (f) => (Math.sin(TAU * f * t) >= 0 ? 1 : -1);
      x[i] = (sq(540) + sq(800)) * env(t, 0.09);
    }
    return finish(lowpass(highpass(x, 400), 3000), 0.6);
  },
};

export const SOUND_NAMES = {
  kick: 'Kick', snare: 'Snare', clap: 'Clap', hatClosed: 'Hat Closed', hatOpen: 'Hat Open', crash: 'Crash',
  rim: 'Rim', tomLow: 'Tom Low', tomMid: 'Tom Mid', tomHigh: 'Tom High', cowbell: 'Cowbell',
};

// The kit's pads (0 is C1, as Ableton's General MIDI drum layout): [pad, sound, choke group].
export const KIT_PADS = [
  [0, 'kick'], [1, 'rim'], [2, 'snare'], [3, 'clap'], [5, 'tomLow'], [6, 'hatClosed', 1],
  [7, 'tomMid'], [9, 'tomHigh'], [10, 'hatOpen', 1], [12, 'cowbell'], [13, 'crash'],
];

// The fixed media id of a factory sound.
export const mediaId = (key) => `m-ripple-${key}`;

// A two-bar beat at 120 bpm (16ths), mixed from the kit: 4 s.
export const BEAT_BPM = 120;
export function beat() {
  const step = (60 / BEAT_BPM / 4) * RATE;
  const out = new Float32Array(Math.round(32 * step));
  const pattern = {
    kick: [0, 6, 8, 16, 22, 24, 27], snare: [4, 12, 20, 28], hatClosed: [0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28], hatOpen: [30],
  };
  const level = { kick: 0.9, snare: 0.7, hatClosed: 0.35, hatOpen: 0.35 };
  for (const [k, steps] of Object.entries(pattern)) {
    const s = SOUNDS[k]();
    for (const at of steps) {
      const o = Math.round(at * step);
      for (let i = 0; i < s.length && o + i < out.length; i++) out[o + i] += s[i] * level[k];
    }
  }
  return finish(out, 0.9);
}

// Made once: key → WAV bytes (the project format: 48 kHz 32-bit float).
const made = new Map();
export function soundWav(key) {
  if (!made.has(key)) made.set(key, wavFloat32(key === 'beat' ? beat() : SOUNDS[key]()));
  return made.get(key);
}
