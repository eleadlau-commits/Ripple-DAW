// MIDI Monitor (engine src/kinds/midi_monitor.rs, MIDI code 46): shows what reaches it in a
// track's MIDI chain, the newest first, each with its time (the clock and the song's bar.beat):
// notes, controllers, bend and pressure, MPE's per-note ones by channel. It passes everything
// through. Freeze holds the list; Clear empties it. As Max for Live's MIDI Monitor (behaviour
// studied through Ableton's public manual only). Its board: cv-card.js.
import { registerDevice } from './registry.js';
import { boardSlot, monitorEntries, monitorLine, poll } from './cv-card.js';

export const midiMonitorOf = (x) => ({ on: x?.on !== false });

// What the card lists: the entries after the last Clear (count `since`), at most `limit`.
export function monitorSince(words, since, limit = 24) {
  const count = Math.round(words?.[0] || 0);
  return monitorEntries(words, Math.max(0, Math.min(limit, count - since)));
}

function card(kit) {
  return (x, live, commit) => {
    const d = kit.device('MIDI Monitor', 'midi-monitor', x.on, () => commit('MIDI Monitor on/off', 'on', !x.on));
    const list = kit.h('div', 'midi-monitor-list');
    list.dataset.midiMonitor = '';
    let frozen = false, since = 0, last = null;
    const show = (words) => {
      last = words;
      if (frozen) return;
      const rows = monitorSince(words, since).map((e) => {
        const row = kit.h('div', 'midi-monitor-row');
        for (const text of monitorLine(e)) row.append(kit.h('span', null, text));
        return row;
      });
      list.replaceChildren(...(rows.length ? rows : [kit.h('div', 'midi-monitor-row empty', 'Nothing yet: play some notes')]));
    };
    const slot = boardSlot(x.id);
    if (slot > 0 && kit.engine?.cvBoard) poll(list, () => kit.engine.cvBoard(slot).then((w) => w && show(w)));
    show(null);
    const freeze = kit.h('button', 'dev-on text', 'Freeze');
    freeze.title = 'Hold the list as it is';
    freeze.onclick = (e) => { e.stopPropagation(); frozen = !frozen; freeze.classList.toggle('on', frozen); if (!frozen && last) show(last); };
    const clear = kit.h('button', 'dev-on text', 'Clear');
    clear.title = 'Empty the list';
    clear.onclick = (e) => { e.stopPropagation(); since = Math.round(last?.[0] || 0); show(last); };
    const body = kit.h('div', 'plug-body');
    body.append(kit.buttons(freeze, clear), list);
    d.append(body);
    return d;
  };
}

export default registerDevice({
  key: 'midiMonitor',
  about: 'Shows the MIDI that reaches it, newest first, with the time and bar.beat: notes, controllers, pitch bend and pressure, and MPE’s per-note messages by channel. Everything passes through unchanged. Freeze holds the list and Clear empties it.',
  kind: {
    code: 46, name: 'MIDI Monitor', role: 'midi', settings: (x) => midiMonitorOf(x),
    // on, then its board slot.
    layout: ['on'],
    floats: (d, _ctx, v) => [...v, boardSlot(d.id)],
  },
  card,
  check: { card: 'midi-monitor' },
});
