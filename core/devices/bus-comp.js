// Bus Compressor (engine src/kinds/bus_comp.rs, code 126): a clean feed-forward compressor for
// gluing a mix or a group, of Ripple's own design, with stepped controls: ratio 2, 4 or 10,
// attack 0.1 to 30 ms, release 0.1 to 1.2 s or Auto (program-dependent), a detector high pass,
// makeup and a dry/wet mix. One of the five Classic dynamics and EQ devices (these model no
// named product). Its kind, card and factory presets (docs/devices.md).
//
// Sources (published; no code copied): Giannoulis, Massberg and Reiss (JAES 2012), §3.4 for
// the Auto release; R. Bristow-Johnson, "Audio EQ Cookbook". See THIRD_PARTY.md.

import { registerDevice, kp, num, clamp, pick } from './registry.js';
import { gainReduction, drawTransfer, fmtDb as db, fmtHz as hz, fmtPct as pct } from './classic-math.js';

// bus_comp.rs RATIOS, ATTACKS_MS, RELEASES_MS and Auto (sent as their index).
export const BUS_RATIOS = [2, 4, 10];
export const BUS_ATTACKS = [0.1, 0.3, 1, 3, 10, 30];
export const BUS_RELEASES = [0.1, 0.3, 0.6, 1.2, 'auto'];

// ---- Settings ----

export function busCompOf(x) {
  const rel = x?.release === 'auto' ? 'auto' : num(x?.release, NaN);
  return {
    on: x?.on !== false,
    threshold: clamp(num(x?.threshold, -10), -40, 0),
    ratio: pick(BUS_RATIOS, num(x?.ratio, 2), 2),
    attack: pick(BUS_ATTACKS, num(x?.attack, 3), 3),
    release: pick(BUS_RELEASES, rel, 'auto'),
    makeup: clamp(num(x?.makeup, 0), 0, 24),
    scHpf: clamp(num(x?.scHpf, 20), 20, 500),
    mix: clamp(num(x?.mix, 1), 0, 1),
  };
}

export const busCurve = (xDb, s) => gainReduction(xDb, s.threshold, s.ratio, 6);

// ---- Its card ----

const named = (list, f) => Object.fromEntries(list.map((v) => [v, f(v)]));

function card(kit) {
  const { device, fxKit, scope, group, card: lay, on } = kit;
  return (x, live, commit) => {
    const d = device('Bus Compressor', 'bus-comp', x.on, () => commit('Bus Compressor on/off', 'on', !x.on));
    const pic = scope('bus-comp-curve', 96, 72);
    pic.title = 'Out (up) for in (across), -60..0 dB, with the makeup';
    const draw = (s) => drawTransfer(kit, pic, (v) => busCurve(v, s) + s.makeup, on(s, '#8ab8ff'));
    const { num: knob, choice } = fxKit(x, live, commit, 'Bus Compressor', draw);
    const main = group('Bus Compressor',
      knob('Threshold', 'threshold', { min: -40, max: 0, step: 0.1, reset: -10, show: db }),
      choice('Ratio', 'ratio', BUS_RATIOS, named(BUS_RATIOS, (v) => `${v}:1`), 'How hard it turns down over the threshold'),
      knob('Makeup', 'makeup', { min: 0, max: 24, step: 0.1, reset: 0, show: db }),
    );
    const time = group('Time',
      choice('Attack', 'attack', BUS_ATTACKS, named(BUS_ATTACKS, (v) => `${v} ms`), 'How fast it turns down: slower lets the hits through'),
      choice('Release', 'release', BUS_RELEASES, named(BUS_RELEASES, (v) => (v === 'auto' ? 'Auto' : `${v} s`)), 'How fast it lets go; Auto follows the music (quick after a hit, slow after a long push)'),
      knob('SC high pass', 'scHpf', { min: 20, max: 500, step: 0.02, reset: 20, show: (v) => (v <= 20.5 ? 'Off' : hz(v)), log: true }),
      knob('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
    );
    lay(d, pic, main, time);
    draw(x);
    return d;
  };
}

export default registerDevice({
  key: 'busComp',
  about: 'A clean compressor for gluing a mix or a group together. Ratio is 2, 4 or 10, attack 0.1 to 30 ms, and release 0.1 to 1.2 s or Auto. A high pass keeps the low end from pumping it, and Dry/Wet blends in the uncompressed sound.',
  kind: {
    code: 126, name: 'Bus Compressor', role: 'audio', settings: (x) => busCompOf(x),
    // BusSettings::from_floats order; the ratio, attack and release go as their index.
    layout: ['on', 'threshold', ['ratio', BUS_RATIOS], ['attack', BUS_ATTACKS], ['release', BUS_RELEASES], 'makeup', 'scHpf', 'mix'],
    params: [
      kp('threshold', 'Bus threshold', -40, 0, 'dB'), kp('makeup', 'Bus makeup', 0, 24, 'dB'),
      kp('scHpf', 'Bus SC high pass', 20, 500, 'Hz', true), kp('mix', 'Bus dry/wet', 0, 1),
    ],
  },
  card,
  check: { card: 'bus-comp', heard: { threshold: -40, ratio: 10, attack: 0.1 } },
  presets: [
    ['Mix Glue', { threshold: -18, ratio: 2, attack: 10, release: 'auto', makeup: 2 }],
    ['Drum Bus Snap', { threshold: -22, ratio: 4, attack: 3, release: 0.1, makeup: 4, scHpf: 90 }],
    ['Gentle Master', { threshold: -12, ratio: 2, attack: 30, release: 'auto', makeup: 1, scHpf: 60 }],
    ['Pumping', { threshold: -30, ratio: 10, attack: 0.1, release: 0.3, makeup: 8 }],
    ['Parallel Squash', { threshold: -35, ratio: 10, attack: 1, release: 0.1, makeup: 10, mix: 0.35 }],
  ],
});
