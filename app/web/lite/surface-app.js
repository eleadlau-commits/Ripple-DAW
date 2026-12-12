// The app's side of the controller surface (surface.js): which track the pads play, which clip
// the step sequencer writes into, the mixer's tracks, the transport and the song's Custom
// Layouts, built from the app's own state so surface.js stays free of it (and testable).
//
// Steps go into the target track's MIDI clip: the one open in the piano roll if it is that
// track's, else the one under the playhead, else a new one-bar clip at the playhead's bar (made
// in the same undo step as the first step). Each press is one undo step.

import * as L from '../../../core/lite.js';
import { laneView, pressStep } from './surface-steps.js';

const RATE = 48000;

// song (song.js), ui, change(label, fn), engine, roll (pianoroll.js), session, commands,
// selectLane(lane), toast(text).
export function createSurfaceHost({ song, ui, change, engine, roll = null, session = null, commands = null, selectLane = () => {}, toast = () => {} }) {
  const instrument = (lane) => !!ui.tracks[lane]?.instrument;
  // The track the pads play and the steps write: the first armed instrument track, else the
  // selected one if it is an instrument.
  const target = () => {
    const armed = [...ui.armed].filter(instrument).sort((a, b) => a - b);
    return armed.length ? armed[0] : instrument(ui.lane) ? ui.lane : null;
  };
  const now = () => engine.position() / RATE;
  const tmap = () => L.tempoMapOf(song.room);
  const clipBeats = (c) => L.beatAt(tmap(), c.at + c.len) - L.beatAt(tmap(), c.at);

  // The clip the steps write into on `lane` now, or null.
  function stepClip(lane, w = song.world, r = song.roomId) {
    if (lane == null) return null;
    const clips = L.midiClipsOf(w, r).filter((c) => c.lane === lane);
    const open = roll?.id && clips.find((c) => c.id === roll.id);
    if (open) return open;
    const t = now();
    return clips.find((c) => c.at <= t + 1e-6 && t < c.at + c.len) || null;
  }

  // In memo: one look per frame is enough (the lights ask 17 times a refresh).
  let memo = { key: null, views: new Map() };
  const steps = {
    view(pitch) {
      const lane = target();
      const c = stepClip(lane);
      const key = `${song.room?.updated}|${lane}|${c?.id}|${Math.floor(now() * 64)}`;
      if (memo.key !== key) memo = { key, views: new Map() };
      if (memo.views.has(pitch)) return memo.views.get(pitch);
      const v = laneView(c?.seq || null, pitch);
      const t = now();
      // The beat from the pattern's start (it starts where the clip does).
      v.beat = c && ui.playing && t >= c.at && t < c.at + c.len ? L.beatAt(tmap(), t) - L.beatAt(tmap(), c.at) : null;
      memo.views.set(pitch, v);
      return v;
    },
    async press(pitch, s, v) {
      const lane = target();
      if (lane == null) { toast('Steps: arm or select an instrument track'); return null; }
      const label = 'Step (controller)';
      return change(label, (w, r) => {
        let c = stepClip(lane, w, r);
        if (!c) {
          const map = tmap();
          const bar = L.barAt(map, L.beatAt(map, Math.max(0, now())));
          const at = L.timeAt(map, bar.b0);
          c = L.addMidiClip(w, r, { lane, at, len: L.timeAt(map, bar.b0 + bar.beats) - at, name: 'Steps' });
          if (!c) return null;
        }
        const seq = pressStep(c.seq || null, pitch, s, v);
        if (!seq) return null;
        const span = { from: c.offset || 0, len: clipBeats(c) };
        return L.updateMidi(w, c.id, { seq, notes: L.applySeq(c.notes, c.seq || null, seq, span) });
      });
    },
  };

  const mixer = {
    lanes: () => session?.gridCells?.()?.cols || ui.tracks.map((_, i) => i),
    color: (lane) => ui.tracks[lane]?.color,
    selected: () => ui.lane,
    select: (lane) => selectLane(lane),
    sends: () => (song.room ? L.returnsOf(song.room).length : 2),
    // Push's Mute and Solo (surface.js): one track's, as one undo step; Master shows the master.
    toggle: (lane, key) => change(key === 'mute' ? 'Mute (controller)' : 'Solo (controller)', (w, r) => {
      const t = L.tracksOf(w, r)[lane];
      return t ? L.setTrack(w, r, lane, { [key]: !t[key] }) : null;
    }),
    master: () => commands?.run('master'),
  };

  const transport = {
    run: (id) => commands?.run(id),
    playing: () => !!ui.playing,
    recording: () => !!ui.recording,
    metronome: () => !!ui.metronome,
  };

  const layouts = () => (song.room ? L.surfaceLayoutsOf(song.room) : []);

  // The desktop app plays the pads itself (ripple-native surface.rs).
  const fast = {
    active: () => !!engine.native && typeof engine.surfacePads === 'function' && !!engine.nativeMidi?.(),
    tracks: () => { const t = target(); const armed = [...ui.armed].filter(instrument); return armed.length ? armed : t != null ? [t] : []; },
    set: (device, pairs, tracks) => engine.surfacePads(device, pairs, tracks),
  };

  return { target, stepClip, steps, mixer, transport, layouts, fast };
}
