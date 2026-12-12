// Where things are on the timeline: time to pixels and back, lanes, the beat grid and snapping.
// Plain numbers only, so it can be tested without a screen.

import * as L from '../../../core/lite.js';

export const RULER_H = 50; // the time ruler across the top, in CSS pixels
export const LOOP_H = 12; // the loop brace's strip at the top of the ruler
export const SECTION_Y = 32; // the sections strip: from here to the ruler's foot
export const BARS_H = SECTION_Y; // the bar numbers' part of the ruler (loop strip included)
export const TRACK_H = 72;
export const TAKE_H = 30; // a take lane under its track
export const TEMPO_H = 64; // the tempo lane under the ruler, when it shows
export const WARP_H = 12; // the strip at the top of an audio clip's waveform where warp markers sit
export const MIN_PPS = 4; // pixels per second, zoomed out
export const MAX_PPS = 2000;

export class View {
  constructor() {
    this.pps = 60; // pixels per second
    this.scrollX = 0; // seconds at the left edge
    this.scrollY = 0; // pixels scrolled down through the tracks
    this.width = 800;
    this.height = 400;
    this.head = 0; // pixels under the ruler before the tracks (the tempo lane)
  }

  x(t) { return (t - this.scrollX) * this.pps; }
  time(x) { return this.scrollX + x / this.pps; }
  y(lane) { return RULER_H + this.head + this.top(this.row(lane)) - this.scrollY; }
  // Where the tracks start (under the ruler and the tempo lane).
  get tracksTop() { return RULER_H + this.head; }
  lane(y) {
    const row = this.rowAt(y - RULER_H - this.head + this.scrollY);
    return this.laneOfRow(row);
  }
  laneOfRow(row) {
    const rows = this.lanes;
    if (!rows || row < 0) return row;
    return row < rows.length ? rows[row] : rows[rows.length - 1] + 1 + (row - rows.length);
  }

  // Take lanes: `takes` maps a lane to how many take lanes show under it (TAKE_H each).
  setTakes(takes) {
    this.tops = null;
    this.takeRows = takes?.size ? takes : null;
    if (!this.takeRows) return;
    // The top of each row (from the first track's top), and of the row past the last lane.
    const last = Math.max(...this.takeRows.keys());
    const rows = this.row(last) + 1;
    this.tops = new Array(rows + 1);
    let y = 0;
    for (let r = 0; r <= rows; r++) {
      this.tops[r] = y;
      y += TRACK_H + (r < rows ? this.takesOf(this.laneOfRow(r)) * TAKE_H : 0);
    }
  }
  takesOf(lane) { return this.hidden(lane) ? 0 : this.takeRows?.get(lane) || 0; }
  // The top of a row in pixels from the first track's top.
  top(row) {
    const t = this.tops;
    if (!t || row < 0) return row * TRACK_H;
    return row < t.length ? t[row] : t[t.length - 1] + (row - t.length + 1) * TRACK_H;
  }
  rowAt(py) {
    const t = this.tops;
    if (!t || py < 0) return Math.floor(py / TRACK_H);
    if (py >= t[t.length - 1]) return t.length - 1 + Math.floor((py - t[t.length - 1]) / TRACK_H);
    let lo = 0, hi = t.length - 1; // t[lo] <= py < t[hi]
    while (hi - lo > 1) { const m = (lo + hi) >> 1; if (t[m] <= py) lo = m; else hi = m; }
    return lo;
  }
  // The take lane under y: { lane, take (0-based) }, or null on a track's own row.
  takeAt(y) {
    const lane = this.lane(y);
    const dy = y - this.y(lane) - TRACK_H;
    const n = this.takesOf(lane);
    if (dy < 0 || !n) return null;
    const take = Math.floor(dy / TAKE_H);
    return take < n ? { lane, take } : null;
  }
  // Pixels the take lanes add to the tracks' height.
  extra() { return this.takeRows ? [...this.takeRows.keys()].reduce((s, l) => s + this.takesOf(l) * TAKE_H, 0) : 0; }

  // Lanes folded away inside a group: they take no row. `count` is how many tracks there are.
  setHidden(hidden, count) {
    if (!hidden?.size) { this.lanes = this.rowOf = this.hiddenSet = null; return; }
    this.hiddenSet = hidden;
    this.lanes = [];
    this.rowOf = [];
    for (let l = 0; l < count; l++) {
      // A hidden lane sits on the row of the visible lane above it (its folded group).
      if (!hidden.has(l)) this.lanes.push(l);
      this.rowOf[l] = Math.max(0, this.lanes.length - 1);
    }
  }
  row(lane) {
    if (!this.rowOf) return lane;
    return lane < this.rowOf.length ? this.rowOf[lane] : this.lanes.length + (lane - this.rowOf.length);
  }
  hidden(lane) { return !!this.hiddenSet?.has(lane); }
  // How many rows the tracks take.
  rows(count) { return this.lanes ? this.lanes.length + Math.max(0, count - this.rowOf.length) : count; }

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
    const most = Math.max(0, RULER_H + this.head + lanes * TRACK_H + this.extra() - this.height + 24);
    this.scrollY = Math.max(0, Math.min(most, this.scrollY + dy));
  }

  // Keep time t on screen while playing: page along when it reaches the right edge.
  follow(t) {
    const x = this.x(t);
    if (x > this.width * 0.92 || x < 0) this.scrollX = Math.max(0, t - (this.width * 0.08) / this.pps);
  }
}

export const beatSeconds = (tempo) => 60 / tempo.bpm;
export const barSeconds = (tempo) => beatSeconds(tempo) * L.barQuarters(tempo);

// The grid step to draw at this zoom: the meter's beats (eighths in 7/8), or bars, or several
// bars, never closer than `minPx`.
export function gridStep(tempo, pps, minPx = 14) {
  const beat = beatSeconds(tempo) * 4 / L.meterUnit(tempo.unit);
  const bar = barSeconds(tempo);
  if (beat * pps >= minPx) {
    // Zoomed in: halve the beat (down to 1/16 of it) while lines stay comfortably apart.
    let step = beat;
    while (step / 2 * pps >= minPx * 2 && step > beat / 16) step /= 2;
    return step;
  }
  let step = bar;
  while (step * pps < minPx) step *= 2;
  return step;
}

// The same step under the tempo map, around time t: { beats } (a fraction or a whole beat) or
// { bars } (how many bars).
// A beat is the meter's (an eighth in 7/8); `beats` are quarter notes all the same.
export function gridUnit(tempo, pps, t = tempo.startOffset, minPx = 14) {
  const map = L.tempoMap(tempo);
  const q = 4 / L.barAt(map, L.beatAt(map, t)).unit;
  const beat = L.beatLength(map, t) * q;
  if (beat * pps >= minPx) {
    let step = 1;
    while ((step / 2) * beat * pps >= minPx * 2 && step > 1 / 16) step /= 2;
    return { beats: step * q };
  }
  const bar = L.barLength(map, t);
  let bars = 1;
  while (bars * bar * pps < minPx) bars *= 2;
  return { bars };
}

// The grid's lines from t0 to t1 (seconds): [{ t, bar (a bar's first beat), n (its number from
// 1) }], following the tempo map and the time signatures.
export function gridLines(tempo, t0, t1, pps, minPx = 14) {
  const map = L.tempoMap(tempo);
  const unit = gridUnit(tempo, pps, Math.max(t0, 0), minPx);
  const out = [];
  const b1 = L.beatAt(map, t1);
  if (unit.beats) {
    // Bar by bar, each counted from its first beat (a 7/8 bar starts half a quarter in).
    const b0 = L.beatAt(map, Math.max(0, t0));
    let bar = L.barAt(map, b0);
    const lo = bar.b0 + Math.floor((b0 - bar.b0) / unit.beats + 1e-9) * unit.beats - 1e-9;
    for (; bar.b0 <= b1 && out.length < 4000; bar = L.barAt(map, bar.b0 + bar.beats + 1e-9)) {
      for (let b = bar.b0; b < bar.b0 + bar.beats - 1e-9 && b <= b1; b += unit.beats) {
        const t = L.timeAt(map, b);
        if (t >= 0 && b >= lo) out.push({ t, bar: b === bar.b0, n: bar.bar + 1 });
      }
    }
    return out;
  }
  const first = L.barAt(map, L.beatAt(map, Math.max(0, t0))).bar;
  for (let bar = Math.floor(first / unit.bars) * unit.bars; out.length < 4000; bar += unit.bars) {
    const b = L.barBeatOf(map, bar);
    if (b > b1) break;
    const t = L.timeAt(map, b);
    if (t >= 0) out.push({ t, bar: true, n: bar + 1 });
  }
  return out;
}

// Snaps a time to the nearest grid line (beats at this zoom), on the tempo map from bar one.
export function snap(t, tempo, pps, minPx = 14) {
  const map = L.tempoMap(tempo);
  if (map.steady) {
    const step = gridStep(tempo, pps, minPx);
    const o = tempo.startOffset;
    return Math.max(0, o + Math.round((t - o) / step) * step);
  }
  const unit = gridUnit(tempo, pps, t, minPx);
  const b = L.beatAt(map, t);
  if (unit.beats) {
    const bar = L.barAt(map, b);
    const k = Math.round((b - bar.b0) / unit.beats);
    return Math.max(0, L.timeAt(map, Math.min(bar.b0 + bar.beats, bar.b0 + k * unit.beats)));
  }
  const { bar } = L.barAt(map, b);
  const lo = Math.floor(bar / unit.bars) * unit.bars;
  const [ta, tb] = [L.timeAt(map, L.barBeatOf(map, lo)), L.timeAt(map, L.barBeatOf(map, lo + unit.bars))];
  return Math.max(0, t - ta <= tb - t ? ta : tb);
}

// Bar and beat for a time, counting from 1 like a musician: "3.2" is bar 3, beat 2.
export function barBeat(t, tempo) {
  const map = L.tempoMap(tempo);
  // Half a millisecond's grace: times are kept to the millisecond.
  const b = Math.max(0, L.beatAt(map, t + 5e-4));
  const bar = L.barAt(map, b);
  return `${bar.bar + 1}.${Math.floor(((b - bar.b0) * bar.unit) / 4 + 1e-9) + 1}`;
}

// The tempo lane's scale: the bpm range it shows for these points, a little past their tempos.
export function tempoRange(points) {
  const bpms = points.map((p) => p.bpm);
  let lo = Math.min(...bpms), hi = Math.max(...bpms);
  const mid = (lo + hi) / 2, half = Math.max(20, (hi - lo) / 2 + 10);
  lo = Math.max(10, mid - half);
  hi = lo + 2 * half;
  return { lo, hi };
}
// A tempo's height in the lane (its top at RULER_H), and back.
export const tempoY = (bpm, r) => RULER_H + 6 + (1 - (bpm - r.lo) / (r.hi - r.lo)) * (TEMPO_H - 12);
export const tempoAtY = (y, r) => r.lo + (1 - (y - RULER_H - 6) / (TEMPO_H - 12)) * (r.hi - r.lo);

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
    if (c.lane === lane && !view.hidden(lane) && t >= c.at && t <= c.at + c.len && y - view.y(lane) < TRACK_H) return c;
  }
  return null;
}

// What a pointer at (x, y) would grab on a clip: its fade handles (the small squares at the top
// corners), its edges (trim), or its body. { clip, part: 'fadeIn' | 'fadeOut' | 'start' | 'end' | 'body' }
export const EDGE_PX = 6;
export const HANDLE_PX = 8;
export function grab(clips, view, x, y) {
  const c = hit(clips, view, x, y);
  if (!c) return null;
  const x0 = view.x(c.at), x1 = view.x(c.at + c.len);
  const top = view.y(c.lane) + 2;
  const fx0 = view.x(c.at + c.fadeIn), fx1 = view.x(c.at + c.len - c.fadeOut);
  if (y - top < HANDLE_PX + 2 && x1 - x0 > 4 * HANDLE_PX) {
    if (Math.abs(x - Math.max(x0 + HANDLE_PX / 2, fx0)) <= HANDLE_PX / 2 + 1) return { clip: c, part: 'fadeIn' };
    if (Math.abs(x - Math.min(x1 - HANDLE_PX / 2, fx1)) <= HANDLE_PX / 2 + 1) return { clip: c, part: 'fadeOut' };
  }
  if (x1 - x0 > 3 * EDGE_PX) {
    if (x - x0 <= EDGE_PX) return { clip: c, part: 'start' };
    if (x1 - x <= EDGE_PX) return { clip: c, part: 'end' };
  }
  return { clip: c, part: 'body' };
}

// The clips a box from (x0, y0) to (x1, y1) touches.
export function boxed(clips, view, x0, y0, x1, y1) {
  const [ta, tb] = [view.time(Math.min(x0, x1)), view.time(Math.max(x0, x1))];
  const [la, lb] = [view.lane(Math.min(y0, y1)), view.lane(Math.max(y0, y1))];
  return clips.filter((c) => c.lane >= la && c.lane <= lb && !view.hidden(c.lane) && c.at < tb && c.at + c.len > ta);
}
