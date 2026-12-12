// The app's side of the controller surface (surface.js): which track the pads play, which clip
// the step sequencer writes into, the mixer's tracks, the transport and the song's Custom
// Layouts, built from the app's own state so surface.js stays free of it (and testable).
//
// Steps go into the target track's MIDI clip: the one open in the piano roll if it is that
// track's, else the one under the playhead, else a new one-bar clip at the playhead's bar (made
// in the same undo step as the first step). Each press is one undo step.

import * as L from '../../../core/lite.js';
import { laneView, pressStep } from './surface-steps.js';
import { quantize as quantizeNotes } from './notes.js';

const RATE = 48000;

// song (song.js), ui, change(label, fn), engine, roll (pianoroll.js), session, commands,
// selectLane(lane), toast(text).
// clock() in seconds (note repeat runs on it while the song is stopped); quantizeSettings() the
// piano roll's Quantise settings ({ grid (0: a 16th), amount 0..100, start, end }).
export function createSurfaceHost({ song, ui, change, engine, roll = null, session = null, commands = null, selectLane = () => {}, toast = () => {}, clock = () => performance.now() / 1000, quantizeSettings = readQuantize }) {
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
    name: (lane) => ui.tracks[lane]?.name || `${lane + 1}`,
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

  // ---- Push depth (surface-depth.js) ----

  // The target track's clip: the slot playing in Session, else the arrangement clip the steps
  // write into, else the slot selected in Session on that track. { kind: 'slot', lane, scene,
  // slot } | { kind: 'arr', clip } | null.
  function clipOf(lane = target() ?? ui.lane) {
    if (lane == null || !song.room) return null;
    const playing = session?.state?.get?.(lane)?.playing?.scene;
    const slotAt = (scene) => (scene ? L.sessionSlot(song.room, lane, scene) : null);
    if (slotAt(playing)) return { kind: 'slot', lane, scene: playing, slot: slotAt(playing) };
    const c = stepClip(lane);
    if (c) return { kind: 'arr', clip: c };
    const sel = session?.sel;
    const scenes = L.sessionOf(song.room).scenes;
    const scene = sel && sel.lane === lane ? scenes[sel.scene]?.id : null;
    return slotAt(scene) ? { kind: 'slot', lane, scene, slot: slotAt(scene) } : null;
  }

  // The next empty slot below `scene` on `lane`, or null.
  function emptyBelow(lane, scene) {
    const ses = L.sessionOf(song.room);
    const i = ses.scenes.findIndex((s) => s.id === scene);
    return ses.scenes.slice(i + 1).find((s) => !ses.slots[lane]?.[s.id])?.id || null;
  }

  function quantized(notes) {
    const q = quantizeSettings() || {};
    return quantizeNotes(notes, new Set(), { grid: q.grid > 0 ? q.grid : 0.25, amount: (q.amount ?? 100) / 100, start: q.start ?? true, end: !!q.end });
  }
  const same = (a, b) => a.length === b.length && a.every((n, i) => Math.abs(n.t - b[i].t) < 1e-9 && Math.abs(n.d - b[i].d) < 1e-9);

  async function quantizeClip(c) {
    if (!c) { toast('Quantize: no clip on the track'); return null; }
    const notes = c.kind === 'slot' ? c.slot.notes : c.clip.notes;
    if ((c.kind === 'slot' && c.slot.kind !== 'midi') || !notes) { toast('Quantize: MIDI clips only'); return null; }
    const next = quantized(notes);
    if (same(notes, next)) { toast('Quantize: already on the grid'); return null; }
    const made = await change('Quantize (controller)', (w, r) => (c.kind === 'slot' ? L.updateSlot(w, r, c.lane, c.scene, { notes: next }) : L.updateMidi(w, c.clip.id, { notes: next })));
    if (made) toast(`Quantized ${notes.length} note${notes.length === 1 ? '' : 's'}`);
    return made;
  }

  async function copySlot(from, to) {
    const made = await change('Duplicate clip (controller)', (w, r) => L.copySlot(w, r, from, to));
    toast(made ? 'Duplicated the clip' : "Duplicate: that clip can't go there");
    return made;
  }

  const depth = {
    // The touch strip on the target tracks: armed ones hear it as a keyboard's (false: not taken
    // here) unless `all`; else the selected instrument track.
    strip(kind, value, all = false) {
      const armed = [...ui.armed].filter(instrument);
      if (armed.length && !all) return false;
      const lanes = armed.length ? armed : target() != null ? [target()] : [];
      if (!lanes.length) return false;
      for (const lane of lanes) engine.control?.(lane, kind === 'bend' ? 1 : 0, kind === 'bend' ? 0 : 1, value);
      return true;
    },
    // The beat now: the song's while it plays, else a free-running one at the song's tempo.
    beat() {
      if (ui.playing) return L.beatAt(tmap(), now());
      const bpm = (song.tempo?.() || song.room?.tempo)?.bpm || 120;
      return (clock() * bpm) / 60;
    },
    async duplicate() {
      const c = clipOf();
      if (!c) { toast('Duplicate: no clip on the track'); return null; }
      if (c.kind === 'arr') {
        const made = await change('Duplicate clip (controller)', (w) => L.copyClip(w, c.clip.id, { at: c.clip.at + c.clip.len }));
        if (made) toast('Duplicated the clip after itself');
        return made;
      }
      const to = emptyBelow(c.lane, c.scene);
      if (!to) { toast('Duplicate: no empty slot below'); return null; }
      const made = await copySlot({ lane: c.lane, scene: c.scene }, { lane: c.lane, scene: to });
      if (made && session?.state?.get?.(c.lane)?.playing?.scene === c.scene) session.launchSlotOf?.(c.lane, to);
      return made;
    },
    copySlot,
    async duplicateScene(id) {
      const made = await change('Duplicate scene', (w, r) => L.duplicateScene(w, r, id));
      toast(made ? 'Duplicated the scene' : 'Duplicate: no room for another scene');
      return made;
    },
    quantize: () => quantizeClip(clipOf()),
    quantizeSlot(lane, scene) {
      const slot = song.room ? L.sessionSlot(song.room, lane, scene) : null;
      return quantizeClip(slot ? { kind: 'slot', lane, scene, slot } : null);
    },
    // The target track's clip as the display draws it: { name, color, notes, len (beats), at
    // (the playhead, beats into it, or null) }.
    clip() {
      const lane = target() ?? ui.lane;
      const c = clipOf(lane);
      if (!c) return null;
      const color = ui.tracks[lane]?.color || null;
      if (c.kind === 'slot') {
        const p = session?.state?.get?.(lane)?.playing;
        const bpm = song.tempo?.()?.bpm || 120;
        const at = ui.playing && p?.scene === c.scene ? ((engine.position() - p.at) / RATE) * (bpm / 60) : null;
        return { name: c.slot.name, color, notes: c.slot.kind === 'midi' ? c.slot.notes : [], len: c.slot.loop, at };
      }
      const len = clipBeats(c.clip);
      const t = now();
      const at = ui.playing && t >= c.clip.at && t < c.clip.at + c.clip.len ? L.beatAt(tmap(), t) - L.beatAt(tmap(), c.clip.at) + (c.clip.offset || 0) : null;
      return { name: c.clip.name || 'MIDI', color, notes: c.clip.notes || [], len: len + (c.clip.offset || 0), at };
    },
    // A frame for Push 2's display: the desktop app writes it over USB.
    displayOut: engine.native && typeof engine.pushDisplay === 'function' ? (data) => engine.pushDisplay(data) : null,
    recLength: () => session?.recLength?.bars || 0,
    setRecLength(bars) {
      if (!session?.setRecLength) return;
      session.setRecLength(bars);
      toast(bars ? `Fixed Length: ${bars} bar${bars === 1 ? '' : 's'}` : 'Fixed Length off');
    },
  };

  return { target, stepClip, steps, mixer, transport, layouts, fast, depth, clipOf };
}

// The piano roll's Quantise settings, as it keeps them.
function readQuantize() {
  try { return JSON.parse(globalThis.localStorage?.getItem('ripple-lite:quantize') || '{}'); } catch { return {}; }
}
