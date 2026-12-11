// Live's Monitor switch on a track header and its mixer strip: In plays what the track listens
// to (the interface's input, or its Audio From) all the time, Auto while it is armed, Off never.
// The track's `monitor` field (core/lite.js MONITOR_MODES), sent to the engine by song.js.

import * as L from '../../../core/lite.js';

const TITLES = {
  in: 'Monitor In: always hear what the track listens to (its input or Audio From), armed or not',
  auto: 'Monitor Auto: hear its input while the track is armed',
  off: 'Monitor Off: never hear its input (it still records it)',
};

// Three small buttons; `pick(mode)` is called with the one pressed.
export function monitorSwitch(mode, pick) {
  const box = document.createElement('span');
  box.className = 'monitor';
  box.title = 'Monitor';
  for (const m of L.MONITOR_MODES) {
    const b = document.createElement('button');
    b.className = `mon mon-${m}${m === mode ? ' on' : ''}`;
    b.textContent = L.MONITOR_NAMES[m];
    b.title = TITLES[m];
    b.dataset.monitor = m;
    b.onpointerdown = (e) => e.stopPropagation();
    b.onclick = (e) => { e.stopPropagation(); if (m !== mode) pick(m); };
    box.append(b);
  }
  return box;
}

// Whether a track can monitor at all: not a group (it plays its tracks), and not the MIDI of an
// instrument track routed elsewhere (it still hears its own notes, so it can).
export const canMonitor = (t) => !!t && !t.group && !t.ret && !t.master;
