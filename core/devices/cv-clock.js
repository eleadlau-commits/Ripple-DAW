// CV Clock In and CV Clock Out (engine src/kinds/cv_clock.rs, codes 118 and 119): a modular's
// clock and the song's. Clock Out sends pulses on the song's beat while it plays (PPQN a quarter
// note, high for Width of each), a reset pulse when playback starts and a run gate while it
// plays. Clock In hears a clock on an input (a rising edge past the threshold is a pulse) and,
// when it follows, the song's tempo follows it (cv-card.js followClocks). As Max for Live's CV
// Clock In and Out (CV Tools, studied through Ableton's public pages only).
//
//   cvClockOut { out, ppqn (1..48), width (0.01..0.99), level (V), reset, run (outputs) }
//   cvClockIn { input, ppqn, threshold (V), follow }
import { registerDevice, kp, num, clamp, pick } from './registry.js';
import { channelOf, channelPick, volts, pct, desktopNote, reading, boardSlot, lay, PPQN, followClocks } from './cv-card.js';

const PPQN_NAMES = Object.fromEntries(PPQN.map((p) => [p, `${p} PPQN`]));

export function cvClockOutOf(x) {
  return {
    on: x?.on !== false, out: channelOf(x?.out), ppqn: pick(PPQN, Number(x?.ppqn), 24),
    width: clamp(num(x?.width, 0.5), 0.01, 0.99), level: clamp(num(x?.level, 5), 0, 10),
    reset: channelOf(x?.reset), run: channelOf(x?.run),
  };
}
export function cvClockInOf(x) {
  return {
    on: x?.on !== false, input: channelOf(x?.input), ppqn: pick(PPQN, Number(x?.ppqn), 24),
    threshold: clamp(num(x?.threshold, 1), 0.1, 10), follow: x?.follow !== false,
  };
}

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
      reading(kit, boardSlot(x.id), (w) => `${Math.round(w[0])} pulses${w[1] ? ' · running' : ''}`));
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
      reading(kit, boardSlot(x.id), (w) => (w[0] > 0 ? `${w[0].toFixed(2)} bpm` : 'No clock')));
    lay(kit, d, main, desktopNote(kit, 'It hears an interface’s input in the desktop app.'));
    return d;
  };
}

registerDevice({
  key: 'cvClockIn',
  about: 'Listens to a clock pulse from a modular on an interface input. When it follows, the song’s tempo follows the clock. A rising edge past the threshold counts as a pulse. Desktop app only.',
  kind: {
    code: 118, name: 'CV Clock In', role: 'audio', settings: (x) => cvClockInOf(x),
    // ClockInSettings::from_floats order; the board slot last.
    layout: ['on', 'input', ['ppqn', PPQN], 'threshold', 'follow'],
    params: [kp('threshold', 'CV Clock In threshold', 0.1, 10, 'V')],
    floats: (d, _ctx, v) => [...v, boardSlot(d.id)],
  },
  card: inCard,
  check: { card: 'cv-clock-in' },
  presets: [['24 PPQN', { input: 1, ppqn: 24 }], ['Quarter Notes', { input: 1, ppqn: 1 }], ['Sixteenths', { input: 1, ppqn: 4 }]],
});

export default registerDevice({
  key: 'cvClockOut',
  about: 'Sends the song’s beat to a modular as clock pulses on an interface output, with a reset pulse when playback starts and a run gate while it plays. Set the pulses per quarter note and their width. Desktop app only.',
  kind: {
    code: 119, name: 'CV Clock Out', role: 'audio', settings: (x) => cvClockOutOf(x),
    // ClockOutSettings::from_floats order; the board slot last.
    layout: ['on', 'out', ['ppqn', PPQN], 'width', 'level', 'reset', 'run'],
    params: [kp('width', 'CV Clock Out width', 0.01, 0.99), kp('level', 'CV Clock Out level', 0, 10, 'V')],
    floats: (d, _ctx, v) => [...v, boardSlot(d.id)],
  },
  card: outCard,
  check: { card: 'cv-clock-out' },
  presets: [
    ['24 PPQN Clock', { out: 3, ppqn: 24 }],
    ['Sixteenths, Reset and Run', { out: 3, ppqn: 4, reset: 4, run: 5 }],
    ['Quarter Note Triggers', { out: 3, ppqn: 1, width: 0.05 }],
  ],
});
