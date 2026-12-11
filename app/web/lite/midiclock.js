// Following MIDI clock, as Live's Sync in: the tempo from the ticks (24 a quarter note), Start,
// Continue and Stop for the transport, and the Song Position Pointer for where to play from.
// Fed by Web MIDI in the browser and by the desktop app's own MIDI inputs (its `midiclock`
// messages, stamped where they were played), the same way. Sending clock is the desktop app's
// (engine/crates/ripple-native/src/clock.rs): steady timing needs a thread of its own.

// Ticks a quarter note.
export const PPQ = 24;

// The tempo the tick times (seconds, oldest first) say: their mean spacing, or null with fewer
// than half a beat of them.
export function clockBpm(times) {
  if (times.length < PPQ / 2 + 1) return null;
  const span = times[times.length - 1] - times[0];
  if (!(span > 0)) return null;
  return 60 / ((span / (times.length - 1)) * PPQ);
}

// What a clock message means: { kind: 'tick' | 'start' | 'continue' | 'stop' } or
// { kind: 'position', beat } (quarter notes from bar one), or null.
export function clockMessage(data) {
  switch (data[0]) {
    case 0xf8: return { kind: 'tick' };
    case 0xfa: return { kind: 'start' };
    case 0xfb: return { kind: 'continue' };
    case 0xfc: return { kind: 'stop' };
    case 0xf2: return { kind: 'position', beat: (((data[2] & 0x7f) << 7) | (data[1] & 0x7f)) / 4 };
    default: return null;
  }
}

// on: { tempo(bpm), start(), continue(), stop(), position(beat) }. The tempo is told once a
// beat, when it moved by more than `tolerance` bpm (rounded to a hundredth).
export function createClockIn(on, { tolerance = 0.1 } = {}) {
  let times = [];
  let told = null, since = 0;
  return {
    // One message, played at `t` seconds (any steady clock); true if it was clock.
    feed(data, t) {
      const m = clockMessage(data);
      if (!m) return false;
      if (m.kind === 'tick') {
        times.push(t);
        if (times.length > PPQ * 2) times = times.slice(-PPQ * 2);
        if (++since >= PPQ) {
          since = 0;
          const bpm = clockBpm(times);
          if (bpm && (told == null || Math.abs(bpm - told) > tolerance)) {
            told = Math.round(bpm * 100) / 100;
            on.tempo?.(told);
          }
        }
      } else if (m.kind === 'position') on.position?.(m.beat);
      else {
        if (m.kind !== 'stop') { times = []; since = 0; }
        on[m.kind]?.();
      }
      return true;
    },
    get bpm() { return told; },
  };
}
