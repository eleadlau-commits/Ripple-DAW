// Looper (engine src/kinds/looper.rs, code 31): records what passes through it into a loop and
// plays it back, overdubbing on top, as a looper pedal does. Record, Overdub, Play and Stop wait
// for the next beat or bar while the song plays (Quantize); Record runs free or for a set number
// of bars, then plays. Feedback is how much of the loop each overdub keeps; Speed and Reverse
// play it faster, slower or backwards; Double, Half and Clear edit it. The loop itself lives in
// the engine (about 21 s of it) and is not saved with the song. Its kind, card and factory
// presets (docs/devices.md), registered by one line in index.js.

import { registerDevice, num } from './registry.js';
import generated, { settingsOf, LISTS } from './generated/looper.js';

export const LOOPER_STATES = LISTS.state;
export const LOOPER_BARS = LISTS.bars;
export const LOOPER_QUANTIZE = LISTS.quantize;
export const LOOPER_MONITOR = LISTS.monitor;

// ---- Settings ----

const count = (v) => Math.max(0, Math.round(num(v, 0)));
export const looperOf = settingsOf;

// What the big button does next from `state` (a looper pedal's one button): record, then
// overdub, then play, then overdub again.
export function looperNext(state) {
  return { stop: 'record', record: 'overdub', overdub: 'play', play: 'overdub' }[state] || 'record';
}

// ---- Its card ----

const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const pct = (v) => `${Math.round(v * 100)}%`;
const STATE_NAMES = { stop: 'Stop', record: 'Record', play: 'Play', overdub: 'Overdub' };
const BAR_NAMES = { 0: 'Free', 1: '1 bar', 2: '2 bars', 4: '4 bars', 8: '8 bars', 16: '16 bars' };
const QUANT_NAMES = { none: 'None', beat: 'Beat', bar: 'Bar' };
const MON_NAMES = { always: 'Always', never: 'Never', recording: 'Rec/OD' };
const STATE_HINTS = {
  record: 'Record a new loop (it waits for the next beat or bar while the song plays)',
  overdub: 'Play the loop and record on top of it',
  play: 'Play the loop',
  stop: 'Stop the loop (it is kept)',
};

function card({ h, device, fxKit, group, buttons, song, L }) {
  return (x, live, commit, t) => {
    const d = device('Looper', 'looper', x.on, () => commit('Looper on/off', 'on', !x.on));
    const edit = (label, patch) => song.command(label, { cmd: 'setDevice', lane: t?.lane, id: x.id, changes: patch });
    const button = (label, title, active, fn, data) => {
      const b = h('button', `toggle text${active ? ' on' : ''}`, label);
      b.title = title;
      b.dataset.looper = data;
      b.onclick = (e) => { e.stopPropagation(); fn(); };
      return b;
    };
    const big = button(STATE_NAMES[looperNext(x.state)], 'The one button: record, then overdub, then play, then overdub again', false, () => commit('Looper', 'state', looperNext(x.state)), 'next');
    big.classList.add('looper-big');
    const transport = group('Loop',
      buttons(big),
      buttons(...LOOPER_STATES.map((s) => button(STATE_NAMES[s], STATE_HINTS[s], x.state === s, () => commit(`Looper ${s}`, 'state', s), s))),
      buttons(
        button('Clear', 'Empty the loop and stop', false, () => edit('Clear loop', { clear: x.clear + 1, state: 'stop' }), 'clear'),
        button('x2', 'Double the loop: it plays twice, ready to overdub something longer', false, () => edit('Double loop', { double: x.double + 1 }), 'double'),
        button('/2', 'Keep the loop’s first half', false, () => edit('Halve loop', { half: x.half + 1 }), 'half'),
      ),
    );
    const { num: knob, choice, flag } = fxKit(x, live, commit, 'Looper');
    const how = group('Settings',
      choice('Record', 'bars', LOOPER_BARS, BAR_NAMES, 'How long a recording is: free (until you press again) or a number of bars, then it plays'),
      choice('Quantize', 'quantize', LOOPER_QUANTIZE, QUANT_NAMES, 'What a press waits for while the song plays'),
      choice('Monitor', 'monitor', LOOPER_MONITOR, MON_NAMES, 'When the input is heard: always, never, or while recording and overdubbing'),
      knob('Feedback', 'feedback', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      knob('Speed', 'speed', { min: -12, max: 12, step: 0.05, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} st` }),
      knob('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      buttons(flag('Reverse', 'reverse', 'Play the loop backwards')),
    );
    const body = h('div', 'plug-body');
    body.append(transport, how);
    d.append(body);
    return d;
  };
}

export default registerDevice({
  ...generated,
  card,
});
