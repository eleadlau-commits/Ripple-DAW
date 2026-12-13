// The page's recording and capture edits as they were in JavaScript before M30 songrec moved
// them into ripple-song (engine/crates/ripple-song/src/cmd/rec.rs): kept only as the oracle of
// core/tests/song-rs-rec.test.js. Each takes the command's arguments and edits a lite.js world.
// (app.js recordMidi, captureMidi, clipNotes, mergeIntoClip; session.js captureInto and
// landRecordings' MIDI slots; clipenv.js's slot envelope write; lite.js clipToSlot,
// slotToArrangement and compToArrangement are still lite.js's own and are called from here.)
import * as M from '../model.js';
import * as L from '../lite.js';

// mpe.js exprInBeats.
function exprInBeats(n, beats) {
  if (!n.x) return {};
  const out = {};
  for (const [k, pts] of Object.entries(n.x)) out[k] = pts.map(([s, v]) => [Math.max(0, beats(s)), v]);
  return out;
}

// capture.js quantizeBeats.
function quantizeBeats(notes, grid, origin = 0) {
  if (!(grid > 0)) return notes;
  return notes.map((n) => ({ ...n, t: Math.max(0, Math.round((n.t + origin) / grid) * grid - origin) }));
}

// app.js clipNotes.
function clipNotes(list, at, tm, grid = 0) {
  const b0 = L.beatAt(tm, at);
  const out = list.map((n) => {
    const b = L.beatAt(tm, n.t);
    return { p: n.p, t: b - b0, d: Math.max(1 / 64, L.beatAt(tm, n.t + n.d) - b), v: n.v, ...exprInBeats(n, (s) => L.beatAt(tm, n.t + s) - b) };
  });
  return quantizeBeats(out, grid, b0).filter((n) => n.t >= -1e-6);
}

// app.js mergeIntoClip.
function mergeIntoClip(w, c, notes, range, tm, grid, cc = {}) {
  let { at, len } = c;
  let old = c.notes;
  if (range[0] < at - 1e-6) {
    const shift = L.beatAt(tm, at) - L.beatAt(tm, range[0]);
    old = old.map((n) => ({ ...n, t: n.t + shift }));
    len += at - range[0];
    at = range[0];
  }
  if (range[1] > at + len) len = range[1] - at;
  const add = clipNotes(notes, at, tm, grid).map((n) => ({ ...n, t: n.t + c.offset }));
  const lanes = Object.keys(cc).length ? L.mergeLanes(c.cc || {}, cc) : undefined;
  return L.updateMidi(w, c.id, { at, len, notes: L.mergeNotes(old, add), cc: lanes });
}

// app.js recordMidi's and captureMidi's (playing) change.
export function recordMidi(w, r, { lanes, from, to, notes, grid = 0, merge = false, name = 'Recorded', cc }) {
  const range = [from, to];
  if (!(range[1] > range[0])) return [];
  const tm = L.tempoMapOf(M.roomOf(w, r));
  return lanes.map((lane) => {
    if (!L.tracksOf(w, r)[lane]?.instrument) return null;
    const under = merge && L.midiClipsOf(w, r).find((c) => c.lane === lane && c.at < range[1] - 1e-6 && c.at + c.len > range[0] + 1e-6);
    if (under) return mergeIntoClip(w, under, notes, range, tm, grid, cc);
    const c = L.addMidiClip(w, r, { lane, at: range[0], len: range[1] - range[0], name, notes: clipNotes(notes, range[0], tm, grid) });
    return cc ? c && L.updateMidi(w, c.id, { cc }) : c;
  });
}

// app.js captureMidi's change while stopped.
export function captureLoop(w, r, { lanes, at: pos, bars, notes, bpm }) {
  if (bpm != null) L.setTempo(w, r, { bpm });
  const tm = L.tempoMapOf(M.roomOf(w, r));
  const b = L.beatAt(tm, pos);
  const bar = L.barAt(tm, b + 1e-6);
  const at = L.timeAt(tm, bar.b0);
  const end = L.timeAt(tm, bar.b0 + bars * bar.beats);
  const list = lanes.map((lane) => L.addMidiClip(w, r, { lane, at, len: end - at, name: 'Captured', notes }));
  L.setLoop(w, r, { start: at, end, on: true });
  return list;
}

// session.js captureInto's change.
export function captureSlots(w, r, { lanes, notes, beats, from = 0, at, to, grid = 0 }) {
  if (at != null) {
    // app.js captureMidi (playing, Session View): the notes in beats from where they began.
    const tm = L.tempoMapOf(M.roomOf(w, r));
    beats = Math.max(0.25, L.beatAt(tm, to) - L.beatAt(tm, at));
    notes = clipNotes(notes, at, tm, grid);
  }
  const list = [];
  for (const lane of lanes) {
    if (!L.tracksOf(w, r)[lane]?.instrument) continue;
    let ses = L.sessionOf(M.roomOf(w, r));
    let i = ses.scenes.findIndex((sc, k) => k >= from && !ses.slots[lane]?.[sc.id]);
    if (i < 0) {
      L.addScene(w, r, { index: ses.scenes.length });
      ses = L.sessionOf(M.roomOf(w, r));
      i = ses.scenes.length - 1;
    }
    const scene = ses.scenes[i].id;
    if (L.setSlot(w, r, lane, scene, { kind: 'midi', name: 'Captured', notes, loop: beats })) list.push({ lane, scene, row: i });
  }
  return list;
}

// session.js landRecordings' MIDI slot (passesSlot's with passes), then setSlot.
export function recordSlot(w, r, { lane, scene, at, end, rate, notes: played, name, passes = [], pass = 0, take }) {
  const map = L.tempoMapOf(M.roomOf(w, r));
  const beatOf = (f) => L.beatAt(map, f / rate);
  const note = (n, b0) => ({ p: n.p, t: beatOf(at + n.t * rate) - b0, d: beatOf(at + (n.t + n.d) * rate) - beatOf(at + n.t * rate), v: n.v, ...exprInBeats(n, (s) => beatOf(at + (n.t + s) * rate) - beatOf(at + n.t * rate)) });
  let slot;
  if (passes.length > 1) {
    const loop = beatOf(at + pass) - beatOf(at);
    const takes = passes.map((ps, j) => {
      const b0 = beatOf(ps.from);
      const notes = played.filter((n) => { const f = at + n.t * rate; return f >= ps.from && f < ps.to; }).map((n) => note(n, b0));
      return { id: `t${j + 1}`, name: `Take ${j + 1}`, notes };
    });
    const k = take ?? takes.length - 1;
    slot = { kind: 'midi', name: name ?? 'Recording', loop, notes: takes[k].notes, takes, comp: [{ from: 0, to: loop, take: takes[k].id }] };
  } else {
    const b0 = beatOf(at);
    slot = { kind: 'midi', name: name ?? 'Recorded', loop: beatOf(end) - b0, notes: played.map((n) => note(n, b0)) };
  }
  return L.setSlot(w, r, lane, scene, slot);
}

// clipenv.js's (and autorec.js's clipTarget) write of a slot's clip envelope.
export function setSlotEnvelope(w, r, { lane, scene, key, points }) {
  const x = L.sessionSlot(M.roomOf(w, r), lane, scene);
  const envelopes = { ...(x?.envelopes || {}) };
  if (points?.length) envelopes[key] = points; else delete envelopes[key];
  return L.updateSlot(w, r, lane, scene, { envelopes });
}

export const clipToSlot = (w, r, { id, lane, scene }) => L.clipToSlot(w, r, id, lane, scene);
export const slotToArrangement = (w, r, { slot, lane, at, base, end, mime }) => L.slotToArrangement(w, r, slot, { lane, at, base, end, mime });
export const compToArrangement = (w, r, { lane, scene, at }) => L.compToArrangement(w, r, lane, scene, at);
