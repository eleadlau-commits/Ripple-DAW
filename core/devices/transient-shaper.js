// Transient Shaper (engine src/kinds/transient_shaper.rs, code 92): sharper or softer attacks,
// longer or shorter sustain, whatever the level, by differential envelope followers (the method
// the SPL Transient Designer's manual describes; Reiss and McPherson, Audio Effects, ch. 6), with
// an optional 2 ms lookahead and a dry/wet mix. With a sidechain (Live 13's) its followers hear
// other tracks (its `sidechain` in devices[], as a compressor's) and shape this one's sound by
// their hits. Its kind, card and factory presets
// (docs/devices.md), registered by one line in index.js.

import { registerDevice, num, clamp } from './registry.js';
import generated, { settingsOf } from './generated/transientShaper.js';

export const TRANSIENT_FLOATS = 8;

// ---- Settings ----

export const transientOf = settingsOf;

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
  ...generated,
  kind: {
    ...generated.kind,
    // It can listen to other tracks (core/lite.js KEYED_KINDS): then the track sidechain it
    // hears (1 + its index in sidechainsOf), 0 its own sound.
    keyed: true,
    floats: (x, ctx, v) => [...v, ctx?.key ?? 0],
  },
  card,
});
