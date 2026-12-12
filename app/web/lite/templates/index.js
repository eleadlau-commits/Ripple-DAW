// The template songs the first-run flow (firstrun.js) and New from Template offer: Beat, Song
// and Live set, each a small song made here (no files to keep in step with the format), and
// Empty, the app's own new song. A template is built into a world of its own and packed as a
// .ripple file is, so it opens through the same path as any song (Song.open).
//
// Every sound is the app's own: the synth's factory presets and the Ripple Kit's one-shots
// (kit.js), made here, so a template plays at once and offline.

import * as M from '../../../../core/model.js';
import * as L from '../../../../core/lite.js';
import { pack, toBase64 } from '../../../../core/bundle.js';
import { FACTORY, FACTORY_KIT, applyPreset } from '../presets.js';
import { SOUND_NAMES, soundWav, mediaId } from '../kit.js';
import { fill } from './notes.js';
import beat from './beat.js';
import song from './song.js';
import live from './live.js';

// [{ id, name, about, title, hint, build? }]: the order the flow shows them in. Empty has no
// build. `hint`: what the toast says once it opens (what Space really does).
export const TEMPLATES = [
  beat,
  song,
  live,
  { id: 'empty', name: 'Empty', about: 'Eight tracks, two returns, nothing on them.', title: 'Untitled song', hint: 'New song' },
];

export const templateOf = (id) => TEMPLATES.find((t) => t.id === id) || null;

// What a template's build gets: the world and room, and small helpers that each make one
// thing. Times are in beats (quarter notes from bar one); a bar is 4 of them in 4/4.
export function kit(world, roomId) {
  const tm = () => L.tempoMap(L.tempoOf(M.roomOf(world, roomId)));
  const secs = (beats) => L.timeAt(tm(), beats);
  const preset = (name) => (name === 'kit' ? FACTORY_KIT : FACTORY.find((p) => p.name === name));
  return {
    world, roomId,
    secs,
    tempo: (bpm) => L.setTempo(world, roomId, { bpm }),
    // A track at `lane`: its name, a preset ('kit' or a synth preset's name; none: audio), and
    // any other settings (sends, color; `db`: its fader in dB, as the mixer shows it).
    track(lane, name, presetName, { db, ...extra } = {}) {
      L.setTrack(world, roomId, lane, { name, ...extra, ...(db != null ? { gain: L.fromDb(db) } : {}) });
      if (presetName) applyPreset(world, roomId, lane, preset(presetName));
      return lane;
    },
    // A MIDI clip on the time scale: from bar `bar` (1-based), `bars` long, its notes as
    // [beat, pitch, length, velocity] within the clip, repeated every `every` beats to fill it.
    clip(lane, bar, bars, name, notes, every = 0) {
      const start = (bar - 1) * 4, len = bars * 4;
      return L.addMidiClip(world, roomId, { lane, at: secs(start), len: secs(start + len) - secs(start), name, notes: fill(notes, len, every) });
    },
    // A Session slot: `bars` long, looping, its notes as clip() takes them.
    slot(lane, sceneId, bars, name, notes, every = 0) {
      return L.setSlot(world, roomId, lane, sceneId, { kind: 'midi', name, notes: fill(notes, bars * 4, every), loop: bars * 4 });
    },
    section(bar, name) { return L.addSection(world, roomId, secs((bar - 1) * 4), name); },
    loop(bar, bars) { return L.setLoop(world, roomId, { start: secs((bar - 1) * 4), end: secs((bar - 1 + bars) * 4), on: true }); },
    // The session's scenes: the first `names.length`, named (more are added when needed).
    scenes(names) {
      const room = M.roomOf(world, roomId);
      while (L.sessionOf(room).scenes.length < names.length) L.addScene(world, roomId, {});
      const list = L.sessionOf(M.roomOf(world, roomId)).scenes;
      names.forEach((n, i) => L.renameScene(world, roomId, list[i].id, n));
      return L.sessionOf(M.roomOf(world, roomId)).scenes.map((s) => s.id);
    },
  };
}

// The template as a .ripple file's text, with the kit's sounds in it when a track plays them.
export function buildTemplate(id, now = Date.now()) {
  const tpl = templateOf(id);
  if (!tpl?.build) return null;
  const world = M.emptyWorld();
  const room = M.makeRoom(world, { title: tpl.title, markers: [] }, now);
  tpl.build(kit(world, room.id));
  const files = {};
  const usesKit = L.tracksOf(world, room.id).some((t) => t.instrumentKind === 'drums' && t.instrument);
  if (usesKit) for (const key of Object.keys(SOUND_NAMES)) files[mediaId(key)] = { mime: 'audio/wav', data: toBase64(soundWav(key)) };
  const r = M.roomOf(world, room.id);
  return pack({ room: r, items: M.itemsIn(world, r.id), links: M.linksIn(world, r.id), comments: M.commentsIn(world, r.id) }, files);
}
