// Gated Delay (engine src/kinds/gated_delay.rs, code 74): a delay fed through a step gate. Each
// lit step of the pattern lets the sound into the delay for that step; the echoes then ring on
// through feedback. Its kind, card and factory presets (docs/devices.md), registered by one line
// in index.js.
//
// Sources (published; no code copied): Ableton's public Live 12 manual ("Gated Delay", Creative
// Extensions). See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp } from './registry.js';
import { cardOf, timeKnob, pct, ms, NOTE_TIMES, nearestTime } from './kit6.js';

export function gatedDelayOf(x) {
  return {
    on: x?.on !== false,
    sync: x?.sync !== false,
    beats: clamp(num(x?.beats, 0.75), 1 / 64, 8),
    ms: clamp(num(x?.ms, 300), 1, 2500),
    feedback: clamp(num(x?.feedback, 0.5), 0, 0.95),
    mix: clamp(num(x?.mix, 0.5), 0, 1),
    steps: Math.round(clamp(num(x?.steps, 16), 1, 16)),
    rate: clamp(num(x?.rate, 0.25), 1 / 32, 4),
    pattern: Math.round(clamp(num(x?.pattern, 5193), 0, 65535)),
    fade: clamp(num(x?.fade, 3), 0.5, 50),
  };
}

// Whether step `k` of the pattern is lit, and the pattern with it flipped.
export const stepLit = (pattern, k) => (pattern & (1 << k)) !== 0;
export const flipStep = (pattern, k) => (pattern ^ (1 << k)) & 0xffff;
// The step sounding at `quarters` into the song (gated_delay.rs step_open).
export const stepAt = (steps, rate, quarters) => {
  const n = Math.max(1, steps);
  return ((Math.floor(quarters / Math.max(1 / 64, rate)) % n) + n) % n;
};

function card(kit) {
  const { h } = kit;
  const STEP_RATES = NOTE_TIMES.filter(([b]) => b <= 4);
  return cardOf(kit, 'Gated Delay', 'gated-delay', (x, k, { live, commit }) => {
    const row = h('div', 'gd-steps');
    for (let i = 0; i < 16; i += 1) {
      const b = h('button', `gd-step${stepLit(x.pattern, i) ? ' on' : ''}${i >= x.steps ? ' off' : ''}`, '');
      b.dataset.step = i;
      b.title = `Step ${i + 1}: click to let the sound into the delay on this step, or not`;
      b.style.cssText = `width:9px;height:18px;margin:0 1px;padding:0;border-radius:2px;border:0;opacity:${i >= x.steps ? 0.3 : 1};background:${stepLit(x.pattern, i) ? '#ffb454' : '#2a2f3a'}`;
      b.onclick = (e) => { e.stopPropagation(); commit('Gated Delay step', 'pattern', flipStep(x.pattern, i)); };
      row.append(b);
    }
    return [
      kit.group('Gate', row,
        k.num('Steps', 'steps', { min: 1, max: 16, step: 0.1, reset: 16, show: (v) => `${Math.round(v)}` }),
        kit.param('Step', {
          get: () => nearestTime(x.rate), set: (v) => live('rate', STEP_RATES[Math.round(v)][0]),
          commit: (v) => commit('Gated Delay', 'rate', STEP_RATES[Math.round(v)][0]), min: 0, max: STEP_RATES.length - 1, step: 0.05,
          reset: nearestTime(0.25), show: (v) => STEP_RATES[Math.round(v)][1],
        }),
        k.num('Fade', 'fade', { min: 0.5, max: 50, step: 0.02, reset: 3, show: ms, log: true })),
      kit.group('Delay', timeKnob(kit, k.num, x, live, commit, 'Gated Delay', 'Time', 'beats', 'ms', x.sync, 1, 2500, 0.75),
        kit.buttons(k.flag('Sync', 'sync', 'A note value of the song’s tempo')),
        k.num('Feedback', 'feedback', { min: 0, max: 0.95, step: 0.005, reset: 0.5, show: pct }),
        k.num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct })),
    ];
  });
}

export default registerDevice({
  key: 'gatedDelay',
  about: 'A delay fed through a step gate. Each lit step lets the sound into the delay for that step, and the echoes then ring on through feedback. Use it for rhythmic echoes that follow a pattern you set.',
  kind: {
    code: 74, name: 'Gated Delay', role: 'audio', settings: (x) => gatedDelayOf(x),
    // GatedSettings::from_floats order.
    layout: ['on', 'sync', 'beats', 'ms', 'feedback', 'mix', 'steps', 'rate', 'pattern', 'fade'],
    params: [kp('feedback', 'Gated Delay feedback', 0, 0.95), kp('mix', 'Gated Delay dry/wet', 0, 1), kp('fade', 'Gated Delay fade', 0.5, 50, 'ms', true)],
  },
  card,
  check: { card: 'gated-delay', heard: { mix: 1, sync: false, ms: 2000 } },
  presets: [
    ['Off-Beat Throws', { pattern: 0b0100010001000100, beats: 0.75, feedback: 0.55 }],
    ['Snare Catcher', { pattern: 0b0001000000010000, beats: 0.5, feedback: 0.4 }],
    ['Stutter Trail', { pattern: 0xffff, rate: 0.125, steps: 8, beats: 0.25, feedback: 0.7 }],
    ['Sparse Dub', { pattern: 0b1000000010000000, beats: 1.5, feedback: 0.75, mix: 0.35 }],
  ],
});
