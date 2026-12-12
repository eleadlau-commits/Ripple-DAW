// Small shared pieces for effects round six's modules (overdrive.js to envelope-midi.js): the
// value labels their knobs show, and the card frame they share (a title bar, an optional
// picture, then groups of controls). A leaf module: it imports nothing, so the device modules
// stay loadable in node.

export const pct = (v) => `${Math.round(v * 100)}%`;
export const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
export const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
export const hz = (f) => (f >= 1000 ? `${(f / 1000).toFixed(f >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);
export const st = (v) => `${v > 0 ? '+' : ''}${Math.round(v)} st`;
export const signed = (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`;
export const ccName = (v) => (Math.round(v) ? `CC ${Math.round(v)}` : 'Off');

// Note values for synced times, in quarter notes, as a delay's choices.
export const NOTE_TIMES = [
  [1 / 16, '1/64'], [1 / 8, '1/32'], [1 / 6, '1/16T'], [1 / 4, '1/16'], [3 / 8, '1/16.'], [1 / 3, '1/8T'], [1 / 2, '1/8'],
  [3 / 4, '1/8.'], [2 / 3, '1/4T'], [1, '1/4'], [3 / 2, '1/4.'], [2, '1/2'], [3, '1/2.'], [4, '1 bar'], [8, '2 bars'],
].sort((a, b) => a[0] - b[0]);
export const nearestTime = (beats) => NOTE_TIMES.reduce((best, [b], i) => (Math.abs(Math.log(b / beats)) < Math.abs(Math.log(NOTE_TIMES[best][0] / beats)) ? i : best), 0);

// A delay time knob: a note value when `x[sync]`, else ms (`lo`..`hi`).
export function timeKnob({ param }, knob, x, live, commit, title, label, beatsKey, msKey, synced, lo = 1, hi = 2000, reset = 0.5) {
  if (synced) {
    return param(label, {
      get: () => nearestTime(x[beatsKey]), set: (v) => live(beatsKey, NOTE_TIMES[Math.round(v)][0]),
      commit: (v) => commit(title, beatsKey, NOTE_TIMES[Math.round(v)][0]), min: 0, max: NOTE_TIMES.length - 1, step: 0.05,
      reset: nearestTime(reset), show: (v) => NOTE_TIMES[Math.round(v)][1],
    });
  }
  return knob(label, msKey, { min: lo, max: hi, step: 0.02, reset: Math.min(hi, 250), show: ms, log: true });
}

// The card every module of this round makes: `body(x, k, extra)` returns its groups (k: the
// fxKit's num, choice, flag; extra: { live, commit, t }); `picture` ({ w, h, title, draw(canvas,
// settings) }) is drawn above them and again as a knob moves.
export function cardOf(kit, title, cls, body, picture = null) {
  const { device, fxKit, scope, card: lay, h } = kit;
  return (x, live, commit, t) => {
    const d = device(title, cls, x.on, () => commit(`${title} on/off`, 'on', !x.on));
    let pic = null;
    let draw = () => {};
    if (picture) {
      pic = scope(`${cls}-pic`, picture.w || 168, picture.h || 64);
      pic.title = picture.title;
      draw = (s) => picture.draw(pic, s, kit);
    }
    const k = fxKit(x, live, commit, title, draw);
    const groups = body(x, k, { live, commit, t, draw }).filter(Boolean);
    lay(d, pic || h('div', 'fx-nopic'), ...groups);
    draw(x);
    return d;
  };
}

// A curve picture: `f(fx)` (0..1 across) to 0..1 up.
export function drawCurve(canvas, kit, f, color, mid = false) {
  const g = canvas.getContext('2d');
  const W = canvas.width, H = canvas.height, r = devicePixelRatio;
  kit.grid(g, W, H, false);
  if (!mid) { g.clearRect(0, 0, W, H); }
  kit.line(g, W, f, (v) => H - 3 * r - Math.max(0, Math.min(1, v)) * (H - 6 * r), color);
}
