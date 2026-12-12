// Modal Resonator (engine src/kinds/modal.rs, code 94): any sound strikes a bank of up to 64
// resonant modes (a string, beam, marimba bar, membrane, plate or pipe; Mutable Instruments
// Rings' modal resonator, MIT), heard in stereo through its odd and even modes. Its settings,
// pictures' arithmetic and presets live in core/drumsynth.js beside the Mallet instrument's,
// which plays the same bank.
import { registerDevice, kp } from './registry.js';
import * as D from '../drumsynth.js';

const pct = (v) => `${Math.round(v * 100)}%`;
const signed = (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const NOTE = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const noteName = (n) => { const r = Math.round(n); return `${NOTE[((r % 12) + 12) % 12]}${Math.floor(r / 12) - 2}`; };
const secs = (v) => { const s = D.bankSeconds(v); return s >= 1 ? `${s.toFixed(1)} s` : `${Math.round(s * 1000)} ms`; };

// The resonator's knobs, shared with the Mallet's card (app/web/lite/drumsynth-ui.js).
export const bankKnobs = (knob, choice) => [
  choice('Body', 'body', D.MODAL_BODIES, D.MODAL_BODY_NAMES, 'What rings: string, beam, marimba bar, membrane, plate or pipe'),
  knob('Inharm', 'inharmonicity', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
  knob('Material', 'material', { min: 0, max: 1, step: 0.005, reset: 0.3, show: (v) => (v < 0.35 ? `Wood ${pct(v)}` : v > 0.65 ? `Metal ${pct(v)}` : pct(v)) }),
  knob('Brightness', 'brightness', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
  knob('Decay', 'decay', { min: 0, max: 1, step: 0.005, reset: 0.5, show: secs }),
  knob('Position', 'position', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
  knob('Spread', 'spread', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
  knob('Modes', 'modes', { min: 4, max: 64, step: 0.2, whole: true, reset: 32, show: (v) => String(Math.round(v)) }),
];

function card({ device, fxKit, scope, grid, group, card: lay, on }) {
  return (x, live, commit) => {
    const d = device('Modal Resonator', 'modalfx', x.on, () => commit('Modal Resonator on/off', 'on', !x.on));
    const pic = scope('modalfx-modes', 200, 56);
    pic.title = 'The body’s modes and their levels (odd bright, even faint)';
    const draw = (s) => D.drawModes(pic, s, grid, [on(s, '#5ee3a1'), on(s, '#3b8f6c')]);
    const { num: knob, choice } = fxKit(x, live, commit, 'Modal Resonator', draw);
    const pitch = group('Pitch', knob('Note', 'note', { min: 12, max: 108, step: 0.15, reset: 48, show: noteName }));
    const res = group('Resonator', ...bankKnobs(knob, choice));
    const out = group('Output',
      knob('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      knob('Gain', 'gain', { min: -60, max: 24, step: 0.2, reset: 0, show: db }),
    );
    lay(d, pic, pitch, res, out);
    draw(x);
    return d;
  };
}

export default registerDevice({
  key: 'modalFx',
  about: 'Lets any sound strike a bank of up to 64 resonating modes, shaped like a string, a beam, a marimba bar, a membrane, a plate or a pipe. Tune it to a note and drums or noise ring like a pitched instrument. Odd and even modes are spread to the left and right.',
  kind: {
    code: 94, name: 'Modal Resonator', role: 'audio', settings: (x) => D.modalFxOf(x),
    layout: D.MODAL_FX_LAYOUT,
    params: [
      kp('note', 'Modal Resonator note', 12, 108, 'st'), kp('inharmonicity', 'Modal Resonator inharmonicity', -1, 1),
      kp('material', 'Modal Resonator material', 0, 1), kp('brightness', 'Modal Resonator brightness', 0, 1),
      kp('decay', 'Modal Resonator decay', 0, 1), kp('position', 'Modal Resonator position', 0, 1),
      kp('spread', 'Modal Resonator spread', 0, 1), kp('mix', 'Modal Resonator dry/wet', 0, 1), kp('gain', 'Modal Resonator gain', -60, 24, 'dB'),
    ],
  },
  card,
  check: { card: 'modalfx', heard: { mix: 1, gain: -24 } },
  presets: D.FACTORY_MODAL_FX,
});
