// The UI benchmark (the native UI prototype's twin: engine/proto/native-ui). Builds the same
// 500-track song (24 MIDI clips of 32 notes per track, from the same generator), then plays the
// same 20 s script one step per frame: scroll down through every track and back, zoom in
// eightfold and out, scroll along the song. It reports frame intervals, the main thread's work
// per frame and the JavaScript heap, in the prototype's report shape.
//
// Start it with ?bench=ui in the browser, or RIPPLE_BENCH_UI=<report.json> for the desktop app
// (which writes the report there and closes). Not part of a normal session.

import { newId, updateRoom } from '../../../core/model.js';

export const TRACKS = 500, CLIPS_PER_TRACK = 24, NOTES_PER_CLIP = 32;
export const CLIP_BEATS = 32, CLIP_EVERY = 40, FRAMES = 1200, STEPS_PER_SECOND = 60;
export const TRACK_H = 72, RULER_H = 50;

// xorshift32, as the prototype's Rng.
export function rng(seed) {
  let x = seed >>> 0 || 1;
  const next = () => { x ^= x << 13; x >>>= 0; x ^= x >>> 17; x ^= x << 5; x >>>= 0; return x; };
  return { next, below: (n) => next() % n };
}

// The song as plain data: [{ name, clips: [{ at, len, name, notes: [{ t, d, p }] }] }] in beats.
export function benchSong() {
  const r = rng(0x5eed);
  const tracks = [];
  for (let l = 0; l < TRACKS; l++) {
    const clips = [];
    for (let c = 0; c < CLIPS_PER_TRACK; c++) {
      const notes = [];
      for (let n = 0; n < NOTES_PER_CLIP; n++) notes.push({ t: n, d: 0.5 + r.below(4) * 0.25, p: 48 + r.below(24) });
      clips.push({ at: c * CLIP_EVERY + (l % 8), len: CLIP_BEATS, name: `Clip ${c + 1}`, notes });
    }
    tracks.push({ name: `Track ${l + 1}`, clips });
  }
  return tracks;
}

// The script at a step, as the prototype's view_at (beats, pixels per beat, pixels down).
export function viewAt(step, height) {
  const t = step / STEPS_PER_SECOND;
  const maxY = Math.max(0, TRACKS * TRACK_H - (height - RULER_H));
  const ppb0 = 12;
  if (t < 8) return { scrollX: 0, ppb: ppb0, scrollY: (1 - Math.cos(Math.PI * t / 4)) / 2 * maxY };
  if (t < 14) {
    const ppb = ppb0 * 2 ** (3 * Math.sin(Math.PI * (t - 8) / 6));
    return { scrollX: 64 - (64 * ppb0) / ppb, ppb, scrollY: maxY / 2 };
  }
  return { scrollX: (t - 14) / 6 * 600, ppb: ppb0, scrollY: maxY / 2 };
}

export function stats(v) {
  if (!v.length) return null;
  const s = [...v].sort((a, b) => a - b);
  const q = (p) => s[Math.round((s.length - 1) * p)];
  const r = (x) => Math.round(x * 1000) / 1000;
  return { mean: r(s.reduce((a, b) => a + b, 0) / s.length), p50: r(q(0.5)), p95: r(q(0.95)), p99: r(q(0.99)), max: r(s.at(-1)) };
}

const frameP = () => new Promise((r) => requestAnimationFrame(r));
// When the main thread is free again after this frame's work (the frame loop, style, layout
// and paint): a message posted from a frame callback runs after them.
const afterFrame = () => new Promise((r) => { const ch = new MessageChannel(); ch.port1.onmessage = () => r(performance.now()); ch.port2.postMessage(0); });

export async function runUiBench(ripple) {
  const { song, L, view } = ripple;
  const t0 = performance.now();
  const data = benchSong();
  const bpm = 120, sec = 60 / bpm;
  // A JavaScript edit handed to the Rust song as one step (app.js jsEdit), as check-lite's big set.
  const edit = ripple.testEdit || ((label, fn) => song.change(label, fn));
  await edit('UI benchmark', (w, r) => {
    for (let l = 0; l < TRACKS; l++) L.setTrack(w, r, l, { name: data[l].name, instrument: L.synthOf(null) });
    // The clips go in as one list: adding 12,000 one at a time re-reads every clip each time.
    const midi = [];
    for (let l = 0; l < TRACKS; l++) {
      for (const c of data[l].clips) {
        midi.push({ id: newId('x'), lane: l, at: c.at * sec, len: c.len * sec, name: c.name, offset: 0, notes: c.notes.map((n) => ({ p: n.p, t: n.t * sec, d: n.d * sec, v: 100 })) });
      }
    }
    updateRoom(w, r, { midi });
  });
  // The arrangement gets the window, as in the prototype: the devices panel is hidden.
  document.body.classList.add('no-devices');
  dispatchEvent(new Event('resize'));
  const buildMs = performance.now() - t0;
  for (let i = 0; i < 30; i++) await frameP(); // settle
  const intervals = [], work = [];
  let last = null;
  const started = performance.now();
  for (let step = 0; step < FRAMES; step++) {
    const now = await frameP();
    if (last != null) intervals.push(now - last);
    last = now;
    const h = view.height;
    const v = viewAt(step, h);
    view.pps = v.ppb / sec;
    view.scrollX = v.scrollX * sec;
    view.scrollY = v.scrollY;
    const begun = performance.now();
    work.push((await afterFrame()) - begun);
  }
  const seconds = (performance.now() - started) / 1000;
  const mb = (x) => Math.round((x || 0) / 1048576 * 10) / 10;
  return {
    toolkit: 'page', frames: intervals.length, seconds: Math.round(seconds * 1000) / 1000,
    fps: Math.round(intervals.length / seconds * 10) / 10,
    interval: stats(intervals), work: stats(work),
    over16ms: intervals.filter((x) => x > 1000 / 60).length,
    over8ms: intervals.filter((x) => x > 1000 / 120).length,
    jsHeapMB: mb(performance.memory?.usedJSHeapSize), jsHeapTotalMB: mb(performance.memory?.totalJSHeapSize),
    buildMs: Math.round(buildMs * 10) / 10,
    window: [innerWidth, innerHeight], scale: devicePixelRatio, timeline: [view.width, view.height],
    tracks: song.tracks().length, clips: song.clips().length,
  };
}
