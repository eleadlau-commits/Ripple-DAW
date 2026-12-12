// Capture MIDI and recording into MIDI clips, the parts that are plain arithmetic (so Node can
// test them): Live's Capture finds the tempo of what was played while stopped, loop recording
// folds each pass onto the loop, and record quantisation and overdub put the notes in a clip.
// node --test app/web/lite/capture.test.mjs

import { punchNotes } from '../../../core/lite.js';
import { attachExpression } from './mpe.js';
import { noteKey } from './midi-input.js';

// Onsets closer than this (seconds) are one chord.
const CHORD = 0.03;

// Note-on times (seconds) as onsets: sorted, with each chord's notes one onset.
export function onsetsOf(times) {
  const out = [];
  for (const t of [...times].sort((a, b) => a - b)) if (!out.length || t - out[out.length - 1] > CHORD) out.push(t);
  return out;
}

// How well onsets fit a grid of `step` seconds from the first (0..1).
function fit(onsets, step) {
  const t0 = onsets[0];
  let s = 0;
  for (const o of onsets) {
    const k = (o - t0) / step;
    const d = Math.abs(k - Math.round(k)) * step;
    s += Math.exp(-((d / 0.025) ** 2));
  }
  return s / onsets.length;
}

// The tempo of a phrase played freely (note-on times in seconds), as Live's Capture MIDI finds
// it when the transport is stopped: the phrase is taken to be a loop of a power-of-two number of
// bars of `beats` beats, its notes on a grid of quarters, eighths or sixteenths. Returns
// { bpm, bars } with bpm in lo..hi, or null when there are too few notes to tell.
export function detectTempo(times, { lo = 80, hi = 160, beats = 4 } = {}) {
  const onsets = onsetsOf(times);
  if (onsets.length < 3) return null;
  const iois = onsets.slice(1).map((t, i) => t - onsets[i]).sort((a, b) => a - b);
  const median = iois[Math.floor(iois.length / 2)];
  const span = onsets[onsets.length - 1] - onsets[0] + median; // the loop: up to the next first note
  const seeds = new Set();
  for (const bars of [1, 2, 4, 8, 16]) seeds.add((bars * beats * 60) / span);
  for (const div of [0.25, 0.5, 1, 2]) seeds.add((60 * div) / median);
  let best = null;
  for (const seed of seeds) {
    if (seed < lo * 0.97 || seed > hi * 1.03) continue;
    for (let bpm = Math.max(lo, seed * 0.97); bpm <= Math.min(hi, seed * 1.03); bpm += 0.05) {
      const beat = 60 / bpm;
      const grid = 0.5 * fit(onsets, beat) + 0.3 * fit(onsets, beat / 2) + 0.2 * fit(onsets, beat / 4);
      const bars = span / (beat * beats);
      const l = Math.log2(Math.max(bars, 1e-3));
      const length = 1 - 2 * Math.abs(l - Math.round(l));
      const score = grid + 0.35 * length;
      if (!best || score > best.score) best = { bpm, score, bars };
    }
  }
  if (!best) return null;
  const bpm = Math.round(best.bpm * 10) / 10;
  return { bpm, bars: barsOf(span, bpm, beats) };
}

// The power-of-two number of bars (1..64) a phrase of `seconds` fills at `bpm`.
export function barsOf(seconds, bpm, beats = 4) {
  const bars = seconds / ((60 / bpm) * beats);
  let n = 1;
  while (n < bars - 0.25 && n < 64) n *= 2;
  return n;
}

// Note events played while recording ({ p, v (0 an off), t: the song second the playhead was
// on, w?: seconds on a steady clock }) split into loop passes: each time the loop wraps a new
// pass begins. With `loopLen` (seconds) and steady times, the wraps are counted from the time
// that went by (a pass with nothing played in it counts too); else a playhead jumping back is
// a wrap. Returns each pass's notes [{ p, t, d, v, id? }] with t and d in song seconds; a note
// held over a wrap ends at the loop's end (`loopEnd`), or at `to` in the last pass. An event's
// `id` (an MPE note's channel plus one) keeps two fingers on one pitch two notes (noteKey), and
// stays on the note so attachExpression gives each its own expression (M22 referee bug 2).
export function passesOf(events, loopEnd, to, loopLen = 0) {
  const passes = [];
  let open = new Map(), notes = [], last = null;
  const close = (k, at) => {
    const n = open.get(k);
    if (!n) return;
    open.delete(k);
    notes.push({ p: n.p, t: n.t, d: Math.max(0.01, at - n.t), v: n.v, ...(n.id ? { id: n.id } : {}) });
  };
  const end = (at) => {
    for (const k of [...open.keys()]) close(k, at);
    passes.push(notes.sort((a, b) => a.t - b.t || a.p - b.p));
    notes = [];
    open = new Map();
  };
  for (const e of events) {
    if (last) {
      let wraps = 0;
      if (loopLen > 0 && e.w != null && last.w != null) wraps = Math.max(0, Math.round((last.t + (e.w - last.w) - e.t) / loopLen));
      else if (e.t < last.t - 0.05) wraps = 1;
      for (let i = 0; i < wraps; i++) end(loopEnd);
    }
    last = e;
    const k = noteKey(e.p, e.id);
    if (e.v > 0) { close(k, e.t); open.set(k, { p: e.p, t: e.t, v: e.v, id: e.id || 0 }); } else close(k, e.t);
  }
  end(Math.max(to, last?.t ?? to));
  return passes;
}

// An Arrangement take's notes (what recordMidi writes): the note events split into passes
// (passesOf), kept between the punch locators [in, out) (core/lite.js punchNotes), each with
// its own expression played while it was held (mpe.js attachExpression; `exprs` as
// midi-input.js records them, with their MPE ids). Returns { passes, notes }, notes in song
// seconds and without their ids (the song's notes don't keep them).
export function takeNotes(events, exprs, { loopEnd, to, loopLen = 0, punch = [-Infinity, Infinity] }) {
  const passes = passesOf(events, loopEnd, to, loopLen);
  const notes = attachExpression(punchNotes(passes.flat(), punch), exprs || []);
  return { passes, notes: notes.map((n) => { if (!('id' in n)) return n; const { id: _id, ...rest } = n; return rest; }) };
}

// Note starts in beats on a grid of `grid` beats (0: as played), counted from `origin` (the
// song beat a clip's beat 0 is on), so they land on the song's grid. Lengths stay.
export function quantizeBeats(notes, grid, origin = 0) {
  if (!(grid > 0)) return notes;
  return notes.map((n) => ({ ...n, t: Math.max(0, Math.round((n.t + origin) / grid) * grid - origin) }));
}

// The clip captured notes make while the transport ran: from the bar the first note is in to
// the bar after the last ends. notes: [{ t, d }] in song beats; barAt(b) → [start, length] in
// beats of the bar beat b is in. Returns { from, to } in beats.
export function capturedSpan(notes, barAt) {
  const first = Math.min(...notes.map((n) => n.t));
  const last = Math.max(...notes.map((n) => n.t + n.d));
  const [from] = barAt(first);
  let to = from;
  while (to < last - 1e-6) to += barAt(to)[1];
  return { from, to: Math.max(to, from + barAt(from)[1]) };
}
