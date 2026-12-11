// The MIDI effects' cards in the device panel (Live's MIDI effects, before the instrument):
// Arpeggiator, Chord, Scale, Note Length, Random and Velocity. They run in the engine
// (midifx.rs); here are their knobs. Each card is a device of the track's `midiChain`, with its
// settings in the track field of the same name (core/lite.js MIDI_FX_SETTINGS).

import * as L from '../../../core/lite.js';

const pct = (v) => `${Math.round(v * 100)}%`;
const STYLE_NAMES = { up: 'Up', down: 'Down', updown: 'Up/Down', random: 'Random', played: 'As played' };
const DIRECTIONS = ['Up', 'Down', 'Both'];
const NOTES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const nearestRate = (beats) => L.ARP_RATES.reduce((best, r) => (Math.abs(Math.log(r[0] / beats)) < Math.abs(Math.log(best[0] / beats)) ? r : best));
const semis = (v) => (Math.round(v) === 0 ? '—' : `${v > 0 ? '+' : ''}${Math.round(v)} st`);

// ui: { h, param, device, toggle, withAuto(key, fn) (builds fn's knobs as the track's device
// `key`, for automation) }; live(key, field, value) sounds a change, commit(label, key, field,
// value) makes it one undo step; change(label, fn) for the chain.
export function midiFxCards(t, { h, param, device, toggle, withAuto }, live, commit, change) {
  const cards = [];
  t.midiChain.forEach((key, i) => {
    const x = t[key];
    const name = L.MIDI_FX.find((d) => d.key === key).name;
    const el = withAuto(key, () => {
      const p = (label, field, o) => param(label, { get: () => x[field], set: (v) => live(key, field, v), commit: (v) => commit(name, key, field, v), field, ...o });
      const d = device(name, `midifx ${key}`, x.on, () => commit(`${name} on/off`, key, 'on', !x.on));
      const row = h('div', 'params');
      const button = (label, text, title, onClick) => {
        const box = h('label', 'param');
        box.append(h('small', null, label));
        const b = h('button', 'wave', text);
        b.title = title;
        b.onclick = (e) => { e.stopPropagation(); onClick(); };
        box.append(b);
        return box;
      };
      // A length on the note grid, dragged like a knob (log), shown and kept as a note value.
      const rate = (label, field, title) => {
        const el = param(label, {
          get: () => x[field], set: (v) => live(key, field, nearestRate(v)[0]), commit: (v) => commit(name, key, field, nearestRate(v)[0]),
          field, min: 1 / 32, max: 4, step: 0.03, log: true, reset: 0.25, show: (v) => nearestRate(v)[1],
        });
        el.title = title;
        const k = el.querySelector('.knob');
        k.dataset.rate = field;
        return el;
      };
      if (key === 'midiArp') {
        row.append(
          button('Style', STYLE_NAMES[x.style], 'The order it plays the held notes in. Click for the next', () => commit('Arpeggiator style', key, 'style', L.ARP_STYLES[(L.ARP_STYLES.indexOf(x.style) + 1) % L.ARP_STYLES.length])),
          rate('Rate', 'rate', 'How often it plays a note, on the song’s tempo'),
          p('Gate', 'gate', { min: 0.05, max: 1, step: 0.005, reset: 0.5, show: pct }),
          p('Octaves', 'octaves', { min: 1, max: 4, step: 0.05, reset: 1, show: (v) => `${Math.round(v)}` }),
        );
        const hold = toggle('Hold', x.hold, 'Hold: the notes play on after the keys go up, until a new chord', () => commit('Arpeggiator hold', key, 'hold', !x.hold));
        hold.classList.add('text');
        row.append(hold);
      } else if (key === 'midiChord') {
        x.shifts.forEach((s, j) => {
          row.append(param(`Shift ${j + 1}`, {
            get: () => x.shifts[j], set: (v) => live(key, 'shifts', x.shifts.map((y, k) => (k === j ? Math.round(v) : y))),
            commit: (v) => commit('Chord', key, 'shifts', x.shifts.map((y, k) => (k === j ? Math.round(v) : y))),
            min: -36, max: 36, step: 0.15, reset: 0, show: semis,
          }));
        });
      } else if (key === 'midiScale') {
        const follow = toggle('Clip scale', x.follow, 'Use the scale of the track’s clips (set in the piano roll); off: the root and scale here', () => commit('Scale follows the clip', key, 'follow', !x.follow));
        follow.classList.add('text');
        const pickSel = (label, choices, value, onChange) => {
          const box = h('label', 'param');
          box.append(h('small', null, label));
          const sel = h('select');
          for (const [v, text] of choices) { const o = new Option(text, String(v)); o.selected = v === value; sel.append(o); }
          sel.onpointerdown = (e) => e.stopPropagation();
          sel.onkeydown = (e) => e.stopPropagation();
          sel.onchange = () => { onChange(sel.value); sel.blur(); };
          box.append(sel);
          return box;
        };
        row.append(
          follow,
          pickSel('Root', NOTES.map((n, k) => [k, n]), x.root, (v) => commit('Scale root', key, 'root', Number(v))),
          pickSel('Scale', Object.entries(L.SCALES).map(([k, s]) => [k, s.name]), x.mode, (v) => commit('Scale', key, 'mode', v)),
        );
      } else if (key === 'midiLength') {
        row.append(rate('Length', 'beats', 'Every note lasts this long, however long its key is held'));
      } else if (key === 'midiRandom') {
        row.append(
          p('Chance', 'chance', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
          p('Choices', 'choices', { min: 1, max: 24, step: 0.1, reset: 1, show: (v) => `${Math.round(v)}` }),
          p('Interval', 'interval', { min: 1, max: 24, step: 0.1, reset: 12, show: semis }),
          button('Sign', DIRECTIONS[x.direction], 'Which way notes move: up, down or both. Click for the next', () => commit('Random direction', key, 'direction', (x.direction + 1) % 3)),
        );
      } else if (key === 'midiVelocity') {
        row.append(
          p('Drive', 'drive', { min: -1, max: 1, step: 0.005, reset: 0, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}` }),
          p('Out low', 'low', { min: 0, max: 1, step: 0.005, reset: 0, show: (v) => `${Math.round(v * 127)}` }),
          p('Out high', 'high', { min: 0, max: 1, step: 0.005, reset: 1, show: (v) => `${Math.round(v * 127)}` }),
          p('Random', 'random', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        );
      }
      d.append(row);
      return d;
    });
    el.dataset.midifx = key;
    // Its place in the chain: ‹ and › move it, × takes it out.
    const head = el.querySelector('.dev-head');
    const btn = (text, title, onClick, cls = '') => {
      const b = h('button', `dev-btn ${cls}`, text);
      b.title = title;
      b.onpointerdown = (e) => e.stopPropagation();
      b.onclick = (e) => { e.stopPropagation(); onClick(); };
      head.append(b);
    };
    if (i > 0) btn('‹', `Move the ${name} earlier`, () => change('Move MIDI effect', (w, r) => L.moveMidiFx(w, r, t.lane, key, i - 1)));
    if (i < t.midiChain.length - 1) btn('›', `Move the ${name} later`, () => change('Move MIDI effect', (w, r) => L.moveMidiFx(w, r, t.lane, key, i + 1)));
    btn('×', `Remove the ${name}`, () => change('Remove MIDI effect', (w, r) => L.removeMidiFx(w, r, t.lane, key)), 'dev-remove');
    cards.push(el);
  });
  return cards;
}
