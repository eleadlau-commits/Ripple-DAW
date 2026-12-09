// Track effects and returns, from the song's settings (core/lite.js) to the engine's exports.
// Shared by the AudioWorklet (what you hear) and the export worker (what you render).

// t: { sends, eq, comp } as tracksOf gives them.
export function applyTrackFx(w, lane, t) {
  if (t.sends) t.sends.forEach((amount, i) => w.rl_track_send(lane, i, amount));
  const e = t.eq;
  if (e) w.rl_track_eq(lane, e.on ? 1 : 0, e.cut, e.lowFreq, e.low, e.midFreq, e.mid, e.midQ, e.highFreq, e.high);
  const c = t.comp;
  if (c) w.rl_track_comp(lane, c.on ? 1 : 0, c.threshold, c.ratio, c.attack, c.release, c.knee, c.makeup);
}

// list: returnsOf(room).
export function applyReturns(w, list) {
  list.forEach((r, i) => {
    w.rl_return(i, r.gain, r.pan, r.mute ? 1 : 0);
    if (r.reverb) w.rl_reverb(r.reverb.size, r.reverb.damp, r.reverb.width, r.reverb.predelay);
    if (r.delay) w.rl_delay(r.delay.beats, r.delay.feedback, r.delay.pingPong ? 1 : 0, r.delay.tone);
  });
}

// True if any track sends anything to a return: the export then keeps the effects' tail.
export const usesReturns = (tracks, returns) => tracks.some((t) => !t.mute && t.sends?.some((s, i) => s > 0 && !returns[i]?.mute));
