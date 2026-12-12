// Step sequencing from a grid controller (Push's and Live 13's 16-step drum sequencer): the upper
// half of the pads is 32 steps of the selected drum, the lower left 4 × 4 the drums (press one to
// hear it and pick it), the lower right 4 × 4 the velocity new steps get (16 levels). A press on
// a step turns it on or off in the clip's step pattern (core/steps.js), which writes ordinary
// notes into the clip: one undo step each, and the piano roll's Steps view shows the same
// pattern.

import * as L from '../../../core/lite.js';

export const PAGE = 32; // steps on the pads at once
export const DEFAULT_STEPS = 16;

// What a pad is in step mode: { kind: 'step', s (on its page, 0..31) } | { kind: 'drum', i
// (0..15, from the bottom left) } | { kind: 'velocity', i (0..15) }.
export function stepPad(col, row) {
  if (row < 4) return { kind: 'step', s: row * 8 + col };
  const up = 7 - row; // 0 the bottom row
  return col < 4 ? { kind: 'drum', i: up * 4 + col } : { kind: 'velocity', i: up * 4 + col - 4 };
}

// The velocity of level i (0..15): 8 .. 127.
export const velocityLevel = (i) => Math.max(1, Math.min(127, Math.round(((i + 1) * 127) / 16)));
export const levelOf = (v) => Math.max(0, Math.min(15, Math.round((v * 16) / 127) - 1));

// The drum (pitch) a drum pad plays: a Drum Rack's 16 from 36, moved by `offset` (16 a bank).
export const drumOf = (i, offset = 0) => {
  const p = 36 + offset + i;
  return p >= 0 && p <= 127 ? p : null;
};

// The lane of `pitch` in a drum pattern: { steps, hits: Map s → velocity } (an empty 16-step
// lane where it has none).
export function laneView(seq, pitch) {
  const lane = seq?.mode === 'drum' ? seq.lanes.find((l) => l.p === pitch) : null;
  return { steps: lane?.steps ?? (seq?.lanes[0]?.steps || DEFAULT_STEPS), hits: new Map((lane?.hits || []).map((h) => [h.s, h.v])), rate: lane?.rate ?? 0.25 };
}

// The pattern after step `s` of `pitch` is pressed: on at `v` if it was off, else off. A clip
// with no pattern gets a drum one (16 steps of a 16th); a drum not in it gets its own lane.
// Returns null if nothing can change (a melodic pattern, or a step past the lane's length).
export function pressStep(seq, pitch, s, v) {
  let next = seq || L.newSeq('drum');
  if (next.mode !== 'drum') return null;
  let li = next.lanes.findIndex((l) => l.p === pitch);
  if (li < 0) {
    if (next.lanes.length >= L.MAX_LANES) return null;
    next = L.addSeqLane(next, pitch);
    li = next.lanes.findIndex((l) => l.p === pitch);
    if (li < 0) return null;
    next = L.setSeqLane(next, li, { steps: next.lanes[0].steps, rate: next.lanes[0].rate });
  }
  if (s >= next.lanes[li].steps) return null;
  return L.toggleStep(next, li, s, { v });
}

// The step playing now: the clip's beat `beat` in a lane of `steps` steps of `rate` beats.
export const stepNow = (beat, steps, rate = 0.25) => (beat == null || beat < 0 ? null : Math.floor(beat / rate + 1e-9) % steps);
