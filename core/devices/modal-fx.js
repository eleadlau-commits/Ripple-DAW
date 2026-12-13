// Modal Resonator (engine src/kinds/modal.rs, code 94): any sound strikes a bank of up to 64
// resonant modes (a string, beam, marimba bar, membrane, plate or pipe; Mutable Instruments
// Rings' modal resonator, MIT), heard in stereo through its odd and even modes. Its settings,
// pictures' arithmetic and presets live in core/drumsynth.js beside the Mallet instrument's,
// which plays the same bank.
import { registerDevice } from './registry.js';
import generated from './generated/modalFx.js';
import * as D from '../drumsynth.js';
import { noteName } from '../notes.js';

const pct = (v) => `${Math.round(v * 100)}%`;
const signed = (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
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

export default registerDevice({ ...generated, card });
