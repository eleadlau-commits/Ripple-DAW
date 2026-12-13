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
import generated, { settingsOf, layout, floatsOf, params } from './generated/cvTriggers.js';
import { channelOf, channelPick, volts, ms, desktopNote, lay } from './cv-card.js';
import { noteName } from '../notes.js';

export const TRIGGERS = 8;
const NOTES = Array.from({ length: TRIGGERS }, (_, k) => `note${k}`);

// Its settings, numbers and parameters are its manifest's (engine src/kinds/cv_triggers.rs).
export const cvTriggersOf = settingsOf;
// cv_triggers.rs CvTriggersSettings::from_floats order (its board slot, unused here, last).
export const CV_TRIGGERS_LAYOUT = layout;
export const cvTriggersFloats = floatsOf;
export const CV_TRIGGERS_PARAMS = params;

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
  ...generated,
  short: 'CV Trig',
  order: 41,
  desktop: true,
  card,
  presetId: 'fpct',
  presetTags: 'cv triggers preset',
});
