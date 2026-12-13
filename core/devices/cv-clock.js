// CV Clock In and CV Clock Out (engine src/kinds/cv_clock.rs, codes 118 and 119): a modular's
// clock and the song's. Clock Out sends pulses on the song's beat while it plays (PPQN a quarter
// note, high for Width of each), a reset pulse when playback starts and a run gate while it
// plays. Clock In hears a clock on an input (a rising edge past the threshold is a pulse) and,
// when it follows, the song's tempo follows it (cv-card.js followClocks). As Max for Live's CV
// Clock In and Out (CV Tools, studied through Ableton's public pages only).
//
//   cvClockOut { out, ppqn (1..48), width (0.01..0.99), level (V), reset, run (outputs) }
//   cvClockIn { input, ppqn, threshold (V), follow }
import { registerDevice } from './registry.js';
import generated, { settingsOf } from './generated/cvClockOut.js';
import clockIn, { settingsOf as clockInOf } from './generated/cvClockIn.js';
import { channelPick, volts, pct, desktopNote, reading, boardSlot, lay, PPQN, followClocks } from './cv-card.js';

const PPQN_NAMES = Object.fromEntries(PPQN.map((p) => [p, `${p} PPQN`]));

export const cvClockOutOf = settingsOf;
export const cvClockInOf = clockInOf;

// The frames between pulses at `bpm` (48 kHz).
export const pulseFrames = (bpm, ppqn) => (48000 * 60) / (bpm * ppqn);

function outCard(kit) {
  return (x, live, commit) => {
    const d = kit.device('CV Clock Out', 'cv-clock-out', x.on, () => commit('CV Clock Out on/off', 'on', !x.on));
    const { num: knob, choice } = kit.fxKit(x, live, commit, 'CV Clock Out');
    const chan = (label, f, hint) => channelPick(kit, label, f, x[f], 'Out', (v) => commit(`CV Clock Out ${label.toLowerCase()}`, f, v), hint);
    const main = kit.group('Clock',
      choice('Rate', 'ppqn', PPQN, PPQN_NAMES, 'Pulses a quarter note'),
      knob('Width', 'width', { min: 0.01, max: 0.99, step: 0.005, reset: 0.5, show: pct }),
      knob('Level', 'level', { min: 0, max: 10, step: 0.01, reset: 5, show: volts }),
      chan('Clock', 'out', 'Where the clock’s pulses go'), chan('Reset', 'reset', 'A pulse when playback starts'), chan('Run', 'run', 'High while the song plays'),
      reading(kit, boardSlot(x), (w) => `${Math.round(w[0])} pulses${w[1] ? ' · running' : ''}`));
    lay(kit, d, main, desktopNote(kit, 'Its pulses reach the interface in the desktop app.'));
    return d;
  };
}

function inCard(kit) {
  return (x, live, commit) => {
    followClocks(kit);
    const d = kit.device('CV Clock In', 'cv-clock-in', x.on, () => commit('CV Clock In on/off', 'on', !x.on));
    const { num: knob, choice, flag } = kit.fxKit(x, live, commit, 'CV Clock In');
    const main = kit.group('Clock',
      channelPick(kit, 'Input', 'input', x.input, 'In', (v) => commit('CV Clock In input', 'input', v)),
      choice('Rate', 'ppqn', PPQN, PPQN_NAMES, 'Pulses a quarter note the clock sends'),
      knob('Threshold', 'threshold', { min: 0.1, max: 10, step: 0.01, reset: 1, show: volts }),
      kit.buttons(flag('Follow', 'follow', 'The song’s tempo follows the clock it hears')),
      reading(kit, boardSlot(x), (w) => (w[0] > 0 ? `${w[0].toFixed(2)} bpm` : 'No clock')));
    lay(kit, d, main, desktopNote(kit, 'It hears an interface’s input in the desktop app.'));
    return d;
  };
}

registerDevice({
  ...clockIn,
  kind: {
    ...clockIn.kind,
    floats: (d, _ctx, v) => [...v, boardSlot(d)],
  },
  card: inCard,
});

export default registerDevice({
  ...generated,
  kind: {
    ...generated.kind,
    floats: (d, _ctx, v) => [...v, boardSlot(d)],
  },
  card: outCard,
});
