// Where things are on the timeline: time to pixels and back, lanes, the beat grid and snapping.
// Plain numbers only, so it can be tested without a screen.

export const RULER_H = 32; // the time ruler across the top, in CSS pixels
export const TRACK_H = 72;
export const MIN_PPS = 4; // pixels per second, zoomed out
export const MAX_PPS = 2000;

export class View {
  constructor() {
    this.pps = 60; // pixels per second
    this.scrollX = 0; // seconds at the left edge
    this.scrollY = 0; // pixels scrolled down through the tracks
    this.width = 800;
    this.height = 400;
  }

  x(t) { return (t - this.scrollX) * this.pps; }
  time(x) { return this.scrollX + x / this.pps; }
  y(lane) { return RULER_H + lane * TRACK_H - this.scrollY; }
  lane(y) { return Math.floor((y - RULER_H + this.scrollY) / TRACK_H); }

  // Zoom by `factor`, keeping the time under pixel x where it is.
  zoom(factor, x = this.width / 2) {
    const t = this.time(x);
    this.pps = Math.max(MIN_PPS, Math.min(MAX_PPS, this.pps * factor));
    this.scrollX = Math.max(0, t - x / this.pps);
  }

  // Fit `seconds` of song into the width, with a little room at the end.
  fit(seconds) {
    this.pps = Math.max(MIN_PPS, Math.min(MAX_PPS, this.width / Math.max(4, seconds * 1.1)));
    this.scrollX = 0;
  }

  scrollBy(dx, dy, lanes) {
    this.scrollX = Math.max(0, this.scrollX + dx / this.pps);
    const most = Math.max(0, RULER_H + lanes * TRACK_H - this.height + 24);
    this.scrollY = Math.max(0, Math.min(most, this.scrollY + dy));
  }

  // Keep time t on screen while playing: page along when it reaches the right edge.
  follow(t) {
    const x = this.x(t);
    if (x > this.width * 0.92 || x < 0) this.scrollX = Math.max(0, t - (this.width * 0.08) / this.pps);
  }
}

export const beatSeconds = (tempo) => 60 / tempo.bpm;
export const barSeconds = (tempo) => beatSeconds(tempo) * tempo.beats;

// The grid step to draw at this zoom: beats, or bars, or several bars, never closer than `minPx`.
export function gridStep(tempo, pps, minPx = 14) {
  const beat = beatSeconds(tempo);
  const bar = barSeconds(tempo);
  if (beat * pps >= minPx) return beat;
  let step = bar;
  while (step * pps < minPx) step *= 2;
  return step;
}

// Snaps a time to the nearest grid line (beats at this zoom), measured from the song's start offset.
export function snap(t, tempo, pps) {
  const step = gridStep(tempo, pps);
  const o = tempo.startOffset;
  return Math.max(0, o + Math.round((t - o) / step) * step);
}

// Bar and beat for a time, counting from 1 like a musician: "3.2" is bar 3, beat 2.
export function barBeat(t, tempo) {
  const beat = beatSeconds(tempo);
  const n = Math.floor(Math.max(0, t - tempo.startOffset) / beat + 1e-6);
  return `${Math.floor(n / tempo.beats) + 1}.${(n % tempo.beats) + 1}`;
}

export function clock(t) {
  const s = Math.max(0, t);
  return `${Math.floor(s / 60)}:${(s % 60).toFixed(3).padStart(6, '0')}`;
}

// The clip under a point, top-most (last drawn) first.
export function hit(clips, view, x, y) {
  const lane = view.lane(y);
  const t = view.time(x);
  for (let i = clips.length - 1; i >= 0; i--) {
    const c = clips[i];
    if (c.lane === lane && t >= c.at && t <= c.at + c.len) return c;
  }
  return null;
}
