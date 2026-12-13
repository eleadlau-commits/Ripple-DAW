// CV Triggers (engine src/kinds/cv_triggers.rs, instrument code 20; parameters' holder 128):
// plays modular drum modules from the track's notes. Eight triggers, each answering one note
// (C1 up by default, a Drum Rack's first pads) with a pulse on an interface output: a trigger
// of a set length, or a gate held as long as the note, at a level that can follow the
// velocity. As Max for Live's CV Triggers (CV Tools, studied through Ableton's public pages
// only). It plays only in the desktop app.
//
//   cvTriggers { note0..note7, out0..out7 (outputs, 0 none), gate, length (ms), level (V),
//     velocity }
import { registerInstrument, kp, num, clamp } from './registry.js';
import { channelOf, channelPick, volts, ms, desktopNote, lay } from './cv-card.js';
import { noteName } from '../notes.js';

export const TRIGGERS = 8;
const NOTES = Array.from({ length: TRIGGERS }, (_, k) => `note${k}`);
const OUTS = Array.from({ length: TRIGGERS }, (_, k) => `out${k}`);

export function cvTriggersOf(x) {
  const out = {};
  NOTES.forEach((f, k) => { out[f] = clamp(Math.round(num(x?.[f], 36 + k)), 0, 127); });
  OUTS.forEach((f) => { out[f] = channelOf(x?.[f]); });
  out.gate = !!x?.gate;
  out.length = clamp(num(x?.length, 10), 1, 200);
  out.level = clamp(num(x?.level, 5), 0, 10);
  out.velocity = !!x?.velocity;
  return out;
}

// cv_triggers.rs CvTriggersSettings::from_floats order (its board slot, unused here, last).
export const CV_TRIGGERS_LAYOUT = [...NOTES, ...OUTS, 'gate', 'length', 'level', 'velocity', 'slot'];
export const cvTriggersFloats = (s) => CV_TRIGGERS_LAYOUT.map((k) => (typeof s[k] === 'boolean' ? (s[k] ? 1 : 0) : num(s[k], 0)));
export const CV_TRIGGERS_PARAMS = [
  ...NOTES.map((f, k) => kp(f, `CV Triggers note ${k + 1}`, 0, 127)),
  kp('length', 'CV Triggers length', 1, 200, 'ms'), kp('level', 'CV Triggers level', 0, 10, 'V'),
];

// The trigger(s) a note fires.
export const triggersFor = (s, note) => NOTES.map((f, k) => (s[f] === note ? k : -1)).filter((k) => k >= 0);

function card(kit) {
  const { h, group, buttons, kitFor, head, change, setInst } = kit;
  return function cvTriggersDevice(t) {
    const d = kit.device('CV Triggers', 'cv-triggers');
    head(d, t, 'cvTriggers');
    const { x, num: knob, flag } = kitFor(t, 'cvTriggers', cvTriggersOf, 'CV Triggers');
    const commit = (label, next) => change(label, (w, r) => setInst(w, r, t, { cvTriggers: { ...x, ...next } }));
    const rows = h('div', 'cv-triggers');
    for (let k = 0; k < TRIGGERS; k++) {
      const row = h('div', 'cv-trigger');
      row.dataset.cvTrigger = String(k);
      row.append(
        knob(`${k + 1}`, `note${k}`, { min: 0, max: 127, step: 0.1, whole: true, reset: 36 + k, show: noteName }),
        channelPick(kit, 'Out', `out${k}`, x[`out${k}`], 'Out', (v) => commit('CV Triggers out', { [`out${k}`]: v })),
      );
      rows.append(row);
    }
    const shape = group('Pulse',
      knob('Length', 'length', { min: 1, max: 200, step: 0.03, reset: 10, show: ms, log: true }),
      knob('Level', 'level', { min: 0, max: 10, step: 0.01, reset: 5, show: volts }),
      buttons(flag('Gate', 'gate', 'Held as long as the note (else a trigger of Length)'), flag('Velocity', 'velocity', 'The level follows how hard the note was played')));
    lay(kit, d, rows, shape, desktopNote(kit, 'CV Triggers plays modular drums through the interface in the desktop app; here it is silent.'));
    return d;
  };
}

export default registerInstrument({
  key: 'cvTriggers', name: 'CV Triggers', short: 'CV Trig', code: 20, order: 41, desktop: true,
  about: 'Plays modular drum modules from the track’s notes. Each of eight triggers answers one note with a pulse on an interface output: a short trigger, or a gate held as long as the note, at a level that can follow velocity. Desktop app only.',
  of: (x) => cvTriggersOf(x),
  floats: (s) => cvTriggersFloats(s),
  device: { code: 128, layout: CV_TRIGGERS_LAYOUT, params: CV_TRIGGERS_PARAMS },
  card,
  presets: [
    ['Eight Triggers', Object.fromEntries(OUTS.map((f, k) => [f, 3 + k]))],
    ['Three Drum Modules', { out0: 3, note1: 38, out1: 4, note2: 42, out2: 5 }],
    ['Gates', { gate: true, out0: 3, out1: 4, out2: 5, out3: 6 }],
  ],
  tags: 'instrument cv modular eurorack trigger gate drums tools', presetId: 'fpct', presetTags: 'cv triggers preset',
});
