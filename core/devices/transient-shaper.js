// Transient Shaper (engine src/kinds/transient_shaper.rs, code 92): sharper or softer attacks,
// longer or shorter sustain, whatever the level, by differential envelope followers (the method
// the SPL Transient Designer's manual describes; Reiss and McPherson, Audio Effects, ch. 6), with
// an optional 2 ms lookahead and a dry/wet mix. With a sidechain (Live 13's) its followers hear
// other tracks (its `sidechain` in devices[], as a compressor's) and shape this one's sound by
// their hits. Its kind, card and factory presets
// (docs/devices.md), registered by one line in index.js.

import { registerDevice, kp, num, clamp } from './registry.js';

export const TRANSIENT_FLOATS = 8;

// ---- Settings ----

export function transientOf(x) {
  return {
    on: x?.on !== false,
    attack: clamp(num(x?.attack, 0), -1, 1),
    sustain: clamp(num(x?.sustain, 0), -1, 1),
    speed: clamp(num(x?.speed, 20), 1, 100),
    length: clamp(num(x?.length, 300), 20, 2000),
    lookahead: !!x?.lookahead,
    output: clamp(num(x?.output, 0), -24, 24),
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

// ---- Its picture as numbers ----

// The shaped envelope of a hit at time t (seconds): the hit's own (an instant rise and an
// exponential fall) times, roughly, the gain the shaper gives it: the attack's boost or cut over
// the first `speed` ms, the sustain's after it.
export function transientShape(s, t) {
  const hit = Math.exp(-t * 8);
  const att = Math.exp(-t / Math.max(0.001, s.speed / 1000));
  const sus = 1 - Math.exp(-t / 0.04);
  const db = clamp(s.attack * 12 * att + s.sustain * 12 * sus * Math.min(1, s.length / 300), -24, 24);
  return hit * 10 ** (db / 20);
}

// ---- Its card ----

const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const pct = (v) => `${Math.round(v * 100)}%`;
const signed = (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`;

function card({ device, fxKit, scope, grid, line, group, buttons, card: lay, on, sidechainSelect }) {
  return (x, live, commit, t) => {
    const d = device('Transient Shaper', 'transient', x.on, () => commit('Transient Shaper on/off', 'on', !x.on));
    const pic = scope('transient-shape', 140, 72);
    pic.title = 'A drum hit’s level over its first half second: as it comes in (faint) and shaped';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      const y = (v) => H - 3 - Math.min(1, v / 2) * (H - 6);
      line(g, W, (fx) => transientShape({ attack: 0, sustain: 0, speed: s.speed, length: s.length }, fx * 0.5), y, 'rgba(255,255,255,0.3)', 1);
      line(g, W, (fx) => transientShape(s, fx * 0.5), y, on(s, '#ffc857'));
    };
    const { num: knob, flag } = fxKit(x, live, commit, 'Transient Shaper', draw);
    const main = group('Shape',
      knob('Attack', 'attack', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      knob('Sustain', 'sustain', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
      knob('Speed', 'speed', { min: 1, max: 100, step: 0.02, reset: 20, show: ms, log: true }),
      knob('Length', 'length', { min: 20, max: 2000, step: 0.02, reset: 300, show: ms, log: true }),
    );
    const out = group('Output',
      knob('Output', 'output', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
      knob('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      buttons(flag('Lookahead', 'lookahead', 'Hear each hit 2 ms early so the very first cycle is shaped (adds 2 ms of latency)')),
      // Its sidechain: other tracks' hits shape this one (a track's own chain only).
      t && !t.ret && !t.master && sidechainSelect ? sidechainSelect(t, x) : null,
    );
    lay(d, pic, main, out);
    draw(x);
    return d;
  };
}

export default registerDevice({
  key: 'transientShaper',
  about: 'Makes attacks sharper or softer, and the sustain after them longer or shorter, whatever the level. A 2 ms lookahead lets it catch the very start of a hit. With a sidechain it listens to other tracks and shapes this one by their hits.',
  kind: {
    code: 92, name: 'Transient Shaper', role: 'audio', settings: (x) => transientOf(x),
    // TransientSettings::from_floats order.
    layout: ['on', 'attack', 'sustain', 'speed', 'length', 'lookahead', 'output', 'mix'],
    // It can listen to other tracks (core/lite.js KEYED_KINDS): then the track sidechain it
    // hears (1 + its index in sidechainsOf), 0 its own sound.
    keyed: true,
    floats: (x, ctx, v) => [...v, ctx?.key ?? 0],
    params: [kp('attack', 'Transient attack', -1, 1), kp('sustain', 'Transient sustain', -1, 1), kp('speed', 'Transient speed', 1, 100, 'ms', true), kp('length', 'Transient length', 20, 2000, 'ms', true), kp('output', 'Transient output', -24, 24, 'dB'), kp('mix', 'Transient dry/wet', 0, 1)],
  },
  card,
  check: { card: 'transient', heard: { attack: -1, sustain: -1, output: -12 } },
  presets: [
    ['Punchy Drums', { attack: 0.6, sustain: -0.2 }],
    ['Tight Room', { sustain: -0.7, length: 200 }],
    ['Soft Attack', { attack: -0.6, speed: 30 }],
    ['Long Sustain', { sustain: 0.6, length: 800 }],
    ['Snap (lookahead)', { attack: 0.8, speed: 10, lookahead: true }],
  ],
});
