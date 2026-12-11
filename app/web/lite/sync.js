// Sync, as Live's: following MIDI clock (any input; midiclock.js keeps the phase), sending it
// (the desktop app, to every MIDI output, with a sync delay), and Ableton Link (the desktop app;
// engine/crates/ripple-native/src/link.rs keeps the beat in phase at the quantum; with Link
// Arrangement Sync on, as Live 13's, a start or jump in one app plays the others from the same
// bar: the desktop app tells the session ours and sends `locate` for theirs). Not saved
// with the song: the delay and the quantum are this computer's settings (localStorage), set in
// the Audio box.
//
// Outside tempos go through the song's live path (song.js followTempo): following never adds
// undo steps, and when it is switched off one step goes back to the tempo the song had (or
// none if it didn't move). While recording, the tempo is held, not refused, and following
// carries on: a tempo change under an audio take would move the beats against what was played,
// so the take keeps the tempo it began with, the phase lock holds the beat on the clock's
// meanwhile (the engine defers its nudges while it records, so takes are never split; at most
// a few milliseconds build up over a long take), and the held tempo lands when recording stops.

import { createClockIn } from './midiclock.js';
import { RATE } from './engine.js';
import * as L from '../../../core/lite.js';

export const SYNC_KEY = 'ripple.sync';
export const QUANTA = [1, 2, 4, 8];

// The saved settings: { clockDelay (ms, -500..500), quantum (1, 2, 4 or 8 beats), arrange
// (Link Arrangement Sync; off unless set) }.
export function syncSettings(text) {
  let v = {};
  try { v = JSON.parse(text || '{}') || {}; } catch { v = {}; }
  const d = Number(v.clockDelay);
  return {
    clockDelay: Number.isFinite(d) ? Math.max(-500, Math.min(500, Math.round(d * 10) / 10)) : 0,
    quantum: QUANTA.includes(Number(v.quantum)) ? Number(v.quantum) : 4,
    arrange: v.arrange === true,
  };
}

// Where Link Arrangement Sync puts the playhead: the arrangement's beat (quarter notes from bar
// one) as seconds on the song's time scale, through its tempo map.
export function locateTime(tempo, beat) {
  return Math.max(0, L.timeAt(L.tempoMap(tempo), beat));
}

// engine, song, ui ({ playing }), playStop(), seek(seconds), toast(text), connect() (opens MIDI
// inputs), storage (localStorage).
export function createSync({ engine, song, ui, playStop, seek, toast = () => {}, connect = async () => {}, storage = globalThis.localStorage }) {
  const st = { clockIn: false, clockOut: false, link: false, sentBpm: null, ...syncSettings(storage?.getItem?.(SYNC_KEY)) };

  function follow(bpm, label) {
    if (song.followTempo(bpm, label)) st.sentBpm = song.tempo().bpm;
  }

  // The engine's beat heard at `t` (seconds on performance.now's clock): the browser's (the
  // desktop app's messages bring their own).
  function beatAt(t) {
    if (!ui.playing || !song.room) return null;
    const ctx = engine.ctx;
    const late = (ctx?.outputLatency || 0) + (ctx?.baseLatency || 0);
    const ago = performance.now() / 1000 - t;
    const sec = engine.position() / RATE - ago - late;
    return L.beatAt(L.tempoMapOf(song.room), Math.max(0, sec));
  }

  const clockIn = createClockIn({
    tempo: (bpm) => follow(bpm, 'Tempo (MIDI clock)'),
    start: () => { seek(0); if (!ui.playing) playStop(); },
    continue: () => { if (!ui.playing) playStop(); },
    stop: () => { if (ui.playing) playStop(); },
    position: (beat) => { if (!ui.playing) seek(L.timeAt(L.tempoMapOf(song.room), beat)); },
    nudge: (frames) => engine.nudgePhase?.(frames),
    beatAt,
  }, { rate: RATE });

  function send() {
    engine.sync?.({
      clockOut: st.clockOut ? engine.status.sync?.outputs || [] : [],
      link: st.link,
      clockDelay: st.clockDelay,
      quantum: st.quantum,
      arrange: st.arrange,
    });
    globalThis.document?.getElementById('link-btn')?.classList.toggle('on', st.link);
  }

  function save() {
    try { storage?.setItem?.(SYNC_KEY, JSON.stringify({ clockDelay: st.clockDelay, quantum: st.quantum, arrange: st.arrange })); } catch { /* private mode */ }
  }

  // The Sync rows of the Audio box (made here, so the page's markup stays as it is).
  function mountSettings(box) {
    if (!box || box.querySelector('.sync-settings')) return;
    const wrap = document.createElement('div');
    wrap.className = 'sync-settings';
    wrap.innerHTML = `<h3>Sync</h3>
      <label>MIDI clock out sync delay <input id="sync-delay" type="number" min="-500" max="500" step="0.5"> ms</label>
      <label>Link quantum <select id="link-quantum">${QUANTA.map((q) => `<option value="${q}">${q} beat${q === 1 ? '' : 's'}</option>`).join('')}</select></label>
      <label><input id="link-arrange" type="checkbox"> Link Arrangement Sync</label>
      <p class="hint">Sync delay moves the clock sent to your MIDI gear later (positive) or earlier (negative), to line it up with what you hear. Link lines up the beat with the other apps' at the quantum; Arrangement Sync also plays every Ripple in the session from the same bar when one starts or jumps.</p>`;
    const row = box.querySelector('.row');
    box.insertBefore(wrap, row);
    const delay = wrap.querySelector('#sync-delay'), quantum = wrap.querySelector('#link-quantum'), arrange = wrap.querySelector('#link-arrange');
    delay.value = st.clockDelay;
    quantum.value = String(st.quantum);
    arrange.checked = st.arrange;
    arrange.onchange = () => { st.arrange = arrange.checked; save(); send(); };
    delay.onchange = () => { st.clockDelay = syncSettings(JSON.stringify({ clockDelay: delay.value })).clockDelay; delay.value = st.clockDelay; save(); send(); };
    quantum.onchange = () => { st.quantum = syncSettings(JSON.stringify({ quantum: quantum.value })).quantum; save(); send(); };
  }

  return {
    state: st,
    clock: clockIn,
    send,
    mountSettings,
    // One MIDI clock message (t seconds; `beat` the engine's heard beat at t when the desktop
    // app sent it).
    feed(data, t, beat) { if (st.clockIn) clockIn.feed(data, t, beat); },
    // Link's news: the session's tempo and transport, and (Arrangement Sync) where the
    // arrangement plays from, which comes before a start it goes with.
    link(m) {
      if (!st.link) return;
      if (m.bpm) follow(m.bpm, 'Tempo (Link)');
      if (m.locate != null && st.arrange && song.room) seek(locateTime(song.tempo(), m.locate));
      if (m.playing != null && m.playing !== ui.playing) playStop();
    },
    async setClockIn(on) {
      st.clockIn = on;
      if (on) await connect();
      else if (!st.link) song.endFollow();
    },
    setClockOut(on) { st.clockOut = on; send(); },
    setLink(on) {
      st.link = on;
      if (on) { st.sentBpm = song.tempo().bpm; engine.linkTempo?.(st.sentBpm); }
      else if (!st.clockIn) song.endFollow();
      send();
    },
    setClockDelay(ms) { st.clockDelay = syncSettings(JSON.stringify({ clockDelay: ms })).clockDelay; save(); send(); },
    setQuantum(q) { st.quantum = syncSettings(JSON.stringify({ quantum: q })).quantum; save(); send(); },
    setArrange(on) {
      st.arrange = !!on;
      const box = globalThis.document?.getElementById('link-arrange');
      if (box) box.checked = st.arrange;
      save();
      send();
    },
    // Every frame: the song's tempo to Link, and a tempo held through a recording once it ends.
    frame() {
      if (song.followHeld) song.releaseFollow();
      if (st.link && song.room && song.tempo().bpm !== st.sentBpm) { st.sentBpm = song.tempo().bpm; engine.linkTempo?.(st.sentBpm); }
    },
  };
}
