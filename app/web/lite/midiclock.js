// Following MIDI clock, as Live's Sync in: the tempo from the ticks (24 a quarter note), Start,
// Continue and Stop for the transport, the Song Position Pointer for where to play from, and a
// phase-locked loop that keeps the song's beat on the clock's.
// Fed by Web MIDI in the browser and by the desktop app's own MIDI inputs (its `midiclock`
// messages, stamped where they were played, each with the beat the engine was heard on at its
// stamp), the same way. Sending clock is the desktop app's
// (engine/crates/ripple-native/src/clock.rs): steady timing needs a thread of its own.
//
// The loop, as a hardware PLL in two parts:
// - **Tempo** (the frequency): a least-squares line through the last 8 beats of tick times, so
//   USB jitter (a millisecond either way is normal) averages out. It is told when it has moved
//   by more than `tolerance` from the tempo last told, and at most once a beat, rounded to a
//   thousandth: a steady clock gives one tempo and then silence, it does not hunt.
// - **Phase**: each tick says where the clock's beat is (from the pointer, or 0 at Start, plus a
//   24th a tick). The engine's beat at the tick's time on the fitted line (the jitter taken out)
//   is compared with it; once a beat the mean error, if over the deadband, nudges the transport
//   (engine NudgePhase: slewed a frame every 64 and declicked, or at once when large). Measures
//   wait a few ticks after a nudge while it lands.
// - **Deadband** (from the noise): the page's heard beat is an estimate (the engine's position
//   extrapolated from its last status, plus the output latency), noisier than the desktop app's
//   stamps. The loop measures that noise as it goes (the scatter of the errors within a beat,
//   and between beats with no nudge in between) and leaves alone any error within three
//   standard errors of it (a quarter of a millisecond at the least, 1.2 ms at the most), so it
//   corrects the drift and not the noise: once every 8 beats at most, not once a beat (M18).
// The tempo goes to the song through its live path (song.js followTempo): following never
// fills the undo history.

// Ticks a quarter note.
export const PPQ = 24;
// Ticks the tempo's line is fitted through (8 beats).
export const FIT = PPQ * 8;
// Phase errors under this (seconds) are always left alone.
export const DEADBAND = 0.00025;
// The deadband never grows past this (seconds), however noisy the beat estimate.
export const MAX_DEADBAND = 0.0012;

// The deadband (seconds) for a noise of `noise` (the standard error of a beat's mean phase
// error, seconds): three of it, within [DEADBAND, MAX_DEADBAND].
export function deadband(noise) {
  return Math.max(DEADBAND, Math.min(MAX_DEADBAND, 3 * (Number.isFinite(noise) ? noise : 0)));
}

// The mean of `errs` and its standard error (the scatter over √n): { mean, se }.
export function meanAndError(errs) {
  const n = errs.length;
  const mean = errs.reduce((x, y) => x + y, 0) / n;
  if (n < 2) return { mean, se: 0 };
  const v = errs.reduce((x, y) => x + (y - mean) * (y - mean), 0) / (n - 1);
  return { mean, se: Math.sqrt(v / n) };
}
// Ticks to wait after a nudge before measuring again.
const SETTLE_TICKS = 8;

// The tempo the tick times (seconds, oldest first) say: their mean spacing, or null with fewer
// than half a beat of them.
export function clockBpm(times) {
  if (times.length < PPQ / 2 + 1) return null;
  const span = times[times.length - 1] - times[0];
  if (!(span > 0)) return null;
  return 60 / ((span / (times.length - 1)) * PPQ);
}

// The least-squares line t = a + b·n through tick times `times` (seconds) at tick numbers `ns`:
// { a, b } (b: seconds a tick), or null with fewer than two.
export function fitLine(ns, times) {
  const n = times.length;
  if (n < 2) return null;
  let sn = 0, st = 0;
  for (let i = 0; i < n; i++) { sn += ns[i]; st += times[i]; }
  const mn = sn / n, mt = st / n;
  let num = 0, den = 0;
  for (let i = 0; i < n; i++) { const d = ns[i] - mn; num += d * (times[i] - mt); den += d * d; }
  if (!(den > 0)) return null;
  const b = num / den;
  return { a: mt - b * mn, b };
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

// on: { tempo(bpm), start(), continue(), stop(), position(beat), nudge(frames),
// beatAt(t) → the engine's heard beat at time t (seconds), or null while stopped; used when a
// message doesn't bring its own }. opts: { tolerance (bpm), rate (frames a second) }.
export function createClockIn(on, { tolerance = 0.02, rate = 48000 } = {}) {
  let ns = [], times = [];
  let tick = 0; // ticks since the clock's beat `origin`
  let origin = 0, running = false;
  let told = null, sinceTold = 0;
  let errs = [], hold = 0;
  // The noise's variance (seconds², a beat's mean), and the last beat's mean (null after a nudge).
  let noiseVar = 0, last = null;
  const st = { error: null, nudges: 0, noise: 0, deadband: DEADBAND };

  function reset() { ns = []; times = []; errs = []; tick = 0; hold = 0; sinceTold = 0; last = null; }

  function onTick(t, beat) {
    ns.push(tick);
    times.push(t);
    if (times.length > FIT) { ns.shift(); times.shift(); }
    const line = times.length >= PPQ ? fitLine(ns, times) : null;
    // Tempo, at most once a beat.
    if (line && ++sinceTold >= PPQ) {
      sinceTold = 0;
      const bpm = 60 / (line.b * PPQ);
      if (bpm > 20 && bpm < 999 && (told == null || Math.abs(bpm - told) > tolerance)) {
        told = Math.round(bpm * 1000) / 1000;
        on.tempo?.(told);
      }
    }
    // Phase, while both roll.
    const heard = beat === undefined ? on.beatAt?.(t) : beat;
    if (running && line && heard != null && Number.isFinite(heard)) {
      if (hold > 0) hold--;
      else {
        const engineBps = (told || 60 / (line.b * PPQ)) / 60;
        const fitted = line.a + line.b * tick;
        const want = origin + tick / PPQ;
        errs.push(want - (heard + (fitted - t) * engineBps));
        if (errs.length >= PPQ) {
          const { mean, se } = meanAndError(errs);
          errs = [];
          const seconds = mean / engineBps;
          // Within the beat, and from one beat to the next (the difference of two means has
          // twice the variance); the larger, smoothed over a few beats.
          let v = (se / engineBps) ** 2;
          if (last != null) v = Math.max(v, (seconds - last) ** 2 / 2);
          noiseVar = noiseVar ? noiseVar + (v - noiseVar) * 0.25 : v;
          st.noise = Math.sqrt(noiseVar);
          st.deadband = deadband(st.noise);
          st.error = seconds;
          last = seconds;
          if (Math.abs(seconds) > st.deadband) {
            st.nudges++;
            hold = SETTLE_TICKS;
            last = null;
            on.nudge?.(Math.round(seconds * rate));
          }
        }
      }
    }
    tick++;
  }

  return {
    // One message, played at `t` seconds (any steady clock), with the engine's heard beat at
    // `t` if known (null: stopped; left out: on.beatAt is asked); true if it was clock.
    feed(data, t, beat = undefined) {
      const m = clockMessage(data);
      if (!m) return false;
      if (m.kind === 'tick') onTick(t, beat);
      else if (m.kind === 'position') {
        origin = m.beat;
        reset();
        on.position?.(m.beat);
      } else {
        if (m.kind === 'start') { origin = 0; reset(); running = true; }
        else if (m.kind === 'continue') { reset(); running = true; }
        else running = false;
        on[m.kind]?.();
      }
      return true;
    },
    get bpm() { return told; },
    // The last phase error measured (seconds, the clock ahead positive), nudges sent, and the
    // measured noise and the deadband it set (seconds).
    get state() { return st; },
  };
}
