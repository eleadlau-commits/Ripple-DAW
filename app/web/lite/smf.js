// Standard MIDI Files (SMF, the MIDI Manufacturers Association's "Standard MIDI Files 1.0"):
// reading type 0 and 1 into tracks of notes and controllers with the file's tempo map and time
// signatures, and writing type 1 (a conductor track with the tempo map, then a track per
// part). Plain functions on bytes, so Node tests them; midifile.js wires them to the song.
//
// Beats here are quarter notes from bar one, as the song counts them (core/lite.js).

import * as L from '../../../core/lite.js';

// ---- Reading ----

// A file's chunks, events and meta events: { format, ppq (ticks a quarter note, or null),
// smpte ({ fps, tpf } for SMPTE time, or null), tracks: [{ name, events: [{ tick, kind:
// 'on' | 'off' | 'cc' | 'bend' | 'press' | 'program', ch, a, b }] }], tempos: [{ tick, uspq }],
// sigs: [{ tick, num, den }] }. Throws an Error people can read on a file that isn't one.
export function parseSmf(bytes) {
  const b = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const tag = (at) => String.fromCharCode(b[at], b[at + 1], b[at + 2], b[at + 3]);
  // A RIFF-wrapped file (RMID) holds the SMF in its 'data' chunk.
  let at = 0;
  if (b.length >= 12 && tag(0) === 'RIFF' && tag(8) === 'RMID') {
    at = 12;
    while (at + 8 <= b.length && tag(at) !== 'data') at += 8 + dv.getUint32(at + 4, true) + (dv.getUint32(at + 4, true) & 1);
    at += 8;
  }
  if (at + 14 > b.length || tag(at) !== 'MThd') throw new Error('not a MIDI file');
  const hlen = dv.getUint32(at + 4);
  const format = dv.getUint16(at + 8), count = dv.getUint16(at + 10), division = dv.getUint16(at + 12);
  if (format > 2) throw new Error(`MIDI file type ${format} isn't supported`);
  if (format === 2) throw new Error('MIDI file type 2 (independent patterns) isn\'t supported: save it as type 0 or 1');
  const smpte = division & 0x8000 ? { fps: -((division >> 8) << 24 >> 24) === 29 ? 29.97 : -((division >> 8) << 24 >> 24), tpf: division & 0xff } : null;
  const ppq = smpte ? null : division || 480;
  at += 8 + hlen;
  const tracks = [], tempos = [], sigs = [];
  while (at + 8 <= b.length && tracks.length < count + 16) {
    const id = tag(at), len = dv.getUint32(at + 4);
    const start = at + 8, end = Math.min(b.length, start + len);
    at = start + len;
    if (id !== 'MTrk') continue; // an unknown chunk is skipped, as the standard says
    const track = { name: '', events: [] };
    let p = start, tick = 0, status = 0;
    const vlq = () => {
      let v = 0;
      for (let i = 0; i < 4 && p < end; i++) { const c = b[p++]; v = (v << 7) | (c & 0x7f); if (!(c & 0x80)) break; }
      return v;
    };
    while (p < end) {
      tick += vlq();
      if (p >= end) break;
      let s = b[p];
      if (s & 0x80) p++; else if (!status) break; else s = status; // running status
      if (s === 0xff) {
        const type = b[p++], n = vlq(), data = b.subarray(p, Math.min(end, p + n));
        p += n;
        if (type === 0x2f) break;
        if (type === 0x51 && n >= 3) tempos.push({ tick, uspq: (data[0] << 16) | (data[1] << 8) | data[2] });
        else if (type === 0x58 && n >= 2) sigs.push({ tick, num: data[0], den: 2 ** data[1] });
        else if (type === 0x03 && !track.name) track.name = new TextDecoder('latin1').decode(data).replace(/\0/g, '').trim();
        status = 0;
        continue;
      }
      if (s === 0xf0 || s === 0xf7) { p += vlq(); status = 0; continue; }
      if (s >= 0xf1) { p += s === 0xf2 ? 2 : s === 0xf3 || s === 0xf1 ? 1 : 0; continue; }
      status = s;
      const hi = s & 0xf0, ch = s & 0x0f;
      const a = b[p++] & 0x7f;
      const two = hi !== 0xc0 && hi !== 0xd0;
      const v = two ? b[p++] & 0x7f : 0;
      if (hi === 0x90 && v > 0) track.events.push({ tick, kind: 'on', ch, a, b: v });
      else if (hi === 0x80 || hi === 0x90) track.events.push({ tick, kind: 'off', ch, a, b: v });
      else if (hi === 0xb0) track.events.push({ tick, kind: 'cc', ch, a, b: v });
      else if (hi === 0xe0) track.events.push({ tick, kind: 'bend', ch, a: ((v << 7) | a) - 8192, b: 0 });
      else if (hi === 0xd0) track.events.push({ tick, kind: 'press', ch, a, b: 0 });
      else if (hi === 0xc0) track.events.push({ tick, kind: 'program', ch, a, b: 0 });
    }
    track.end = tick;
    tracks.push(track);
  }
  if (!tracks.length) throw new Error('the MIDI file has no tracks');
  tempos.sort((x, y) => x.tick - y.tick);
  sigs.sort((x, y) => x.tick - y.tick);
  return { format, ppq, smpte, tracks, tempos, sigs };
}

const round6 = (x) => Math.round(x * 1e6) / 1e6;

// A tempo as round as the file allows: the fewest decimals within a part in five million.
export function roundBpm(bpm) {
  for (const k of [1, 10, 100, 1000]) { const r = Math.round(bpm * k) / k; if (Math.abs(r - bpm) <= bpm * 2e-7) return r; }
  return bpm;
}

// A file's tempo events ([{ b (beats), uspq }]) as the song's tempo points ([{ b, bpm, ramp? }],
// the first at beat 0). SMF has no ramps, so files carry them as runs of steps: events next to
// each other within a microsecond a beat are one tempo (the exact average over them: a
// writer's rounding carried from step to step, as tempoEvents does), and four or more evenly
// spaced steps a quarter beat or shorter whose tempos lie on a line are a ramp, its ends
// where the line puts them. A file Workspace wrote comes back as it was.
export function fileTempo(events) {
  const evs = events.filter((e) => e.uspq > 0).sort((x, y) => x.b - y.b);
  if (!evs.length || evs[0].b > 0) evs.unshift({ b: 0, uspq: evs[0]?.b > 0 ? evs[0].uspq : 500000 });
  const runs = [];
  for (const e of evs) {
    const r = runs[runs.length - 1];
    if (r && Math.abs(e.uspq - r.u0) <= 1) r.items.push(e);
    else if (r && e.b === r.b) { r.u0 = e.uspq; r.items = [e]; } // two at one beat: the later
    else runs.push({ b: e.b, u0: e.uspq, items: [e] });
  }
  const pts = runs.map((r, i) => {
    const next = runs[i + 1];
    if (!next) {
      // The last: as round a tempo as gives the same microseconds a beat.
      const exact = 60e6 / r.u0;
      const round = [1, 10, 100, 1000].map((k) => Math.round(exact * k) / k).find((x) => Math.round(60e6 / x) === r.u0);
      return { b: r.b, bpm: round ?? exact, len: Infinity };
    }
    let us = 0;
    r.items.forEach((e, j) => { us += e.uspq * ((r.items[j + 1]?.b ?? next.b) - e.b); });
    return { b: r.b, bpm: (60e6 * (next.b - r.b)) / us, len: next.b - r.b };
  });
  const out = [];
  for (let i = 0; i < pts.length;) {
    const h = pts[i].len;
    let j = i;
    if (h <= 0.25) while (j + 1 < pts.length && Math.abs(pts[j + 1].len - h) < 1e-6) j++;
    if (j - i >= 3) {
      // A least-squares line through each step's tempo at its middle.
      const xs = [], ys = [];
      for (let q = i; q <= j; q++) { xs.push(pts[q].b + h / 2); ys.push(pts[q].bpm); }
      const n = xs.length, mx = xs.reduce((a, x) => a + x, 0) / n, my = ys.reduce((a, y) => a + y, 0) / n;
      let sxy = 0, sxx = 0;
      for (let q = 0; q < n; q++) { sxy += (xs[q] - mx) * (ys[q] - my); sxx += (xs[q] - mx) ** 2; }
      const k = sxy / sxx, at = (x) => my + k * (x - mx);
      if (ys.every((y, q) => Math.abs(y - at(xs[q])) < 0.01)) {
        const end = pts[j].b + h;
        out.push({ b: pts[i].b, bpm: roundBpm(at(pts[i].b)), ramp: true });
        const after = pts[j + 1];
        const bpm = roundBpm(at(end));
        // The ramp ends on the next tempo; a step to another tempo there stays a step.
        if (!after || Math.abs(after.bpm - bpm) > 0.01) out.push({ b: end, bpm });
        else after.bpm = bpm;
        i = j + 1;
        continue;
      }
    }
    out.push({ b: pts[i].b, bpm: roundBpm(pts[i].bpm) });
    i++;
  }
  // The same tempo twice running is one.
  return out.filter((p, i) => i === 0 || p.ramp || out[i - 1].ramp || p.bpm !== out[i - 1].bpm)
    .map((p) => ({ ...p, b: round6(p.b), bpm: Math.max(20, Math.min(999, p.bpm)) }));
}

// What a file brings into the song: { tempo: the song's tempo fields from its tempo map and
// time signatures ({ bpm, beats, unit, points, sigs }; null when it has none), tracks: [{ name,
// channel, notes: [{ p, t, d, v }] (beats), cc: { [lane]: [[t, v]] }, first, last (beats) }],
// notes (how many), warnings: [text] }. A type 0 file's channels become tracks of their own;
// a type 1 file's tracks with notes are its tracks.
export function smfToSong(smf, fileName = 'MIDI') {
  const warnings = [];
  // Ticks to beats: by the quarter note, or for SMPTE time through seconds at 120 bpm.
  const beatOf = smf.ppq ? (tick) => round6(tick / smf.ppq) : (tick) => round6((tick / (smf.smpte.fps * smf.smpte.tpf)) * 2);
  // The tempo map (fileTempo): its steps, and the ramps they stand for.
  let tempo = null;
  if (smf.ppq && (smf.tempos.length || smf.sigs.length)) {
    const pts = fileTempo(smf.tempos.map((t) => ({ b: smf.ppq ? t.tick / smf.ppq : 0, uspq: t.uspq })));
    // Time signatures as they are (7/8, 6/8, 5/16...): bars counted through the signatures
    // before. Only a bottom past 16 or a top past 32 is brought to the nearest the song keeps.
    const sigs = [];
    let first = { beats: 4, unit: 4 }, barAt0 = 0, beatAt0 = 0, per = 4;
    for (const s of smf.sigs) {
      const m = { beats: Math.max(1, Math.min(32, s.num)), unit: L.meterUnit(s.den) };
      if (m.beats !== s.num || m.unit !== s.den) warnings.push(`${s.num}/${s.den} is kept as ${m.beats}/${m.unit}`);
      const q = L.barQuarters(m);
      const b = beatOf(s.tick);
      if (b <= 0) { first = m; per = q; continue; }
      const bars = Math.round((b - beatAt0) / per);
      if (Math.abs((b - beatAt0) / per - bars) > 1e-6) warnings.push('a time signature off the bar line is moved to the nearest bar');
      const bar = barAt0 + bars;
      beatAt0 += bars * per;
      barAt0 = bar;
      per = q;
      const sig = m.unit !== 4 ? { bar: bar + 1, ...m } : { bar: bar + 1, beats: m.beats };
      if (sigs.length && sigs[sigs.length - 1].bar === bar + 1) sigs[sigs.length - 1] = sig;
      else sigs.push(sig);
    }
    tempo = { bpm: pts[0].bpm, beats: first.beats, unit: first.unit, ramp: !!pts[0].ramp, points: pts.slice(1).map((p) => (p.ramp ? { b: p.b, bpm: p.bpm, ramp: true } : { b: p.b, bpm: p.bpm })), sigs: sigs.filter((x) => x.bar >= 2) };
  } else if (smf.smpte) warnings.push('SMPTE time: placed at 120 bpm');
  // The parts: type 0 by channel, type 1 by track (a track's channels kept together).
  const parts = [];
  if (smf.format === 0) {
    const t = smf.tracks[0];
    const chans = [...new Set(t.events.filter((e) => e.kind === 'on').map((e) => e.ch))].sort((a, b) => a - b);
    for (const ch of chans) parts.push({ name: chans.length > 1 ? `${t.name || fileName} ${ch + 1}` : t.name || fileName, channel: ch, events: t.events.filter((e) => e.ch === ch) });
  } else {
    smf.tracks.forEach((t, i) => {
      const on = t.events.find((e) => e.kind === 'on');
      if (on) parts.push({ name: t.name || `${fileName} ${i}`, channel: on.ch, events: t.events });
    });
  }
  let count = 0;
  const tracks = parts.map((part) => {
    const notes = [], open = new Map(), cc = {};
    const end = Math.max(0, ...part.events.map((e) => e.tick));
    const put = (lane, t, v) => {
      const list = (cc[lane] ||= []);
      const prev = list[list.length - 1];
      if (prev && prev[1] === v) return;
      // Controllers step: the line holds its value until the next one.
      if (prev && t > prev[0]) list.push([t, prev[1]]);
      if (prev && prev[0] === t) prev[1] = v; else list.push([t, v]);
    };
    for (const e of part.events) {
      const t = beatOf(e.tick);
      if (e.kind === 'on') {
        const key = e.ch * 128 + e.a;
        if (!open.has(key)) open.set(key, []);
        open.get(key).push({ p: e.a, t, v: e.b, tick: e.tick });
      } else if (e.kind === 'off') {
        const q = open.get(e.ch * 128 + e.a);
        const n = q?.shift(); // first on, first off
        if (n) notes.push({ p: n.p, t: n.t, d: Math.max(1 / 64, round6(beatOf(e.tick) - n.t)), v: Math.max(1, n.v) });
      } else if (e.kind === 'cc') put(`cc${e.a}`, t, e.b);
      else if (e.kind === 'bend') put('bend', t, e.a);
      else if (e.kind === 'press') put('press', t, e.a);
    }
    // A note never let go ends with its track.
    for (const q of open.values()) for (const n of q) notes.push({ p: n.p, t: n.t, d: Math.max(1 / 64, round6(beatOf(end) - n.t)), v: Math.max(1, n.v) });
    notes.sort((a, b) => a.t - b.t || a.p - b.p);
    count += notes.length;
    const first = notes.length ? notes[0].t : 0;
    const last = Math.max(first, ...notes.map((n) => n.t + n.d));
    return { name: String(part.name).slice(0, 60), channel: part.channel, notes, cc, first, last };
  }).filter((t) => t.notes.length);
  return { tempo, tracks, notes: count, warnings: [...new Set(warnings)] };
}

// Where a part goes on the song's bars: its clip from the bar its first note is in to the end
// of the bar its last note ends in, with its notes and controllers from the clip's start.
// (The oracle of ripple-song's importMidi, core/tests/song-place.test.js; the page asks Rust.)
// `map` the song's tempo map (core/lite.js tempoMap): { at, len (seconds), notes, cc }.
export function partClip(part, map) {
  const from = L.barAt(map, part.first).b0;
  const endBar = L.barAt(map, Math.max(part.first, part.last - 1e-9));
  const to = Math.max(endBar.b0 + endBar.beats, from + 1);
  const at = L.timeAt(map, from);
  const cc = {};
  for (const [lane, list] of Object.entries(part.cc)) {
    const pts = list.map(([t, v]) => [round6(t - from), v]).filter(([t]) => t >= 0 && t <= to - from);
    if (pts.length) cc[lane] = pts;
  }
  return {
    at, len: L.timeAt(map, to) - at,
    notes: part.notes.map((n) => ({ p: n.p, t: round6(n.t - from), d: n.d, v: n.v })),
    cc,
  };
}

// ---- Writing ----

const vlqBytes = (v) => {
  const out = [v & 0x7f];
  while ((v >>= 7) > 0) out.unshift((v & 0x7f) | 0x80);
  return out;
};

// A track chunk from events [{ tick, order, bytes }] (in tick order; `order` sorts events at
// one tick: meta first, then note offs, then the rest, then note ons).
// `end`: the tick the track ends on (End of Track), when later than its last event.
function trackChunk(events, end = 0) {
  events.sort((a, b) => a.tick - b.tick || a.order - b.order);
  const body = [];
  let last = 0;
  for (const e of events) {
    body.push(...vlqBytes(Math.max(0, e.tick - last)), ...e.bytes);
    last = Math.max(last, e.tick);
  }
  body.push(...vlqBytes(Math.max(0, end - last)), 0xff, 0x2f, 0);
  const head = [0x4d, 0x54, 0x72, 0x6b, (body.length >>> 24) & 0xff, (body.length >>> 16) & 0xff, (body.length >>> 8) & 0xff, body.length & 0xff];
  return [...head, ...body];
}

const text = (type, s) => {
  const bytes = [...new TextEncoder().encode(String(s || ''))].slice(0, 127);
  return [0xff, type, ...vlqBytes(bytes.length), ...bytes];
};

// Ticks a quarter note in files Workspace writes.
export const PPQ = 960;
// The steps a tempo ramp is written as, beats (SMF has no ramps).
const RAMP_STEP = 1 / 16;

// The tempo map as SMF tempo events: [{ b (beat), uspq }], up to beat `until` (the last one
// goes on from there). A ramp becomes steps of 1/16 beat, each as long as the ramp over it is,
// and a steady tempo a step a beat; the microseconds a beat each step rounds to are carried
// into the next, so every step starts where the song has it, to within a microsecond or so
// however long the song (a file of steady tempos alone drifts by up to half a microsecond a
// beat). Steps the same as the one before are left out: a tempo with whole microseconds a
// beat (120 bpm) is one event.
export function tempoEvents(tempo, until = 0) {
  const map = L.tempoMap(L.tempoOf({ tempo }));
  const out = [];
  let carry = 0; // µs·beats the written steps are behind the song
  map.segs.forEach((s, i) => {
    const next = map.segs[i + 1];
    const end = next ? next.b : Math.max(s.b + 1, until);
    const step = s.k ? RAMP_STEP : 1;
    for (let b0 = s.b; b0 < end - 1e-9; b0 += step) {
      const b1 = Math.min(end, b0 + step);
      const exact = ((L.timeAt(map, b1) - L.timeAt(map, b0)) * 1e6) / (b1 - b0); // µs a beat
      const u = Math.max(1, Math.min(0xffffff, Math.round(exact + carry / (b1 - b0))));
      out.push({ b: b0, uspq: u });
      carry += (exact - u) * (b1 - b0);
    }
  });
  return out.filter((e, i) => i === 0 || e.uspq !== out[i - 1].uspq);
}

// A type 1 file: a conductor track (the song's name, time signatures and tempo map), then one
// track per part. song: { name, tempo (core/lite.js tempoOf), tracks: [{ name, channel (0..15),
// notes: [{ p, t, d, v }] (beats from bar one), cc?: { [lane]: [[t, v]] } }] }. Bytes.
export function writeSmf({ name = 'Ripple Workspace', tempo, tracks }) {
  const t = L.tempoOf({ tempo });
  const tick = (b) => Math.max(0, Math.round(b * PPQ));
  const conductor = [{ tick: 0, order: 0, bytes: text(0x03, name) }];
  // A time signature: its top, its bottom as a power of two, MIDI clocks a click (one a note
  // of the bottom: 24 a quarter), 8 thirty-seconds a quarter.
  const sigAt = (m) => { const u = L.meterUnit(m.unit); return [0xff, 0x58, 4, m.beats, Math.log2(u), 96 / u, 8]; };
  conductor.push({ tick: 0, order: 0, bytes: sigAt(t) });
  const map = L.tempoMap(t);
  for (const s of t.sigs || []) conductor.push({ tick: tick(L.barBeatOf(map, s.bar - 1)), order: 0, bytes: sigAt(s) });
  const until = Math.max(0, ...tracks.flatMap((tr) => tr.notes.map((n) => n.t + n.d)));
  for (const e of tempoEvents(t, until)) conductor.push({ tick: tick(e.b), order: 0, bytes: [0xff, 0x51, 3, (e.uspq >> 16) & 0xff, (e.uspq >> 8) & 0xff, e.uspq & 0xff] });
  const chunks = [trackChunk(conductor)];
  for (const tr of tracks) {
    const ch = Math.max(0, Math.min(15, tr.channel | 0));
    const ev = [{ tick: 0, order: 0, bytes: text(0x03, tr.name) }];
    for (const n of tr.notes) {
      const on = tick(n.t), off = Math.max(on + 1, tick(n.t + n.d));
      const p = Math.max(0, Math.min(127, Math.round(n.p))), v = Math.max(1, Math.min(127, Math.round(n.v)));
      ev.push({ tick: on, order: 3, bytes: [0x90 | ch, p, v] }, { tick: off, order: 1, bytes: [0x80 | ch, p, 0] });
    }
    for (const [lane, pts] of Object.entries(tr.cc || {})) {
      for (const [at, v] of controllerSteps(pts)) {
        const k = tick(at);
        if (lane === 'bend') { const x = Math.max(0, Math.min(16383, Math.round(v) + 8192)); ev.push({ tick: k, order: 2, bytes: [0xe0 | ch, x & 0x7f, x >> 7] }); }
        else if (lane === 'press') ev.push({ tick: k, order: 2, bytes: [0xd0 | ch, Math.max(0, Math.min(127, Math.round(v)))] });
        else if (/^cc\d+$/.test(lane)) ev.push({ tick: k, order: 2, bytes: [0xb0 | ch, Number(lane.slice(2)) & 0x7f, Math.max(0, Math.min(127, Math.round(v)))] });
      }
    }
    chunks.push(trackChunk(ev));
  }
  const n = chunks.length;
  const head = [0x4d, 0x54, 0x68, 0x64, 0, 0, 0, 6, 0, 1, (n >> 8) & 0xff, n & 0xff, (PPQ >> 8) & 0xff, PPQ & 0xff];
  return new Uint8Array([...head, ...chunks.flat()]);
}

// Export Tempo and Time Signatures (Live 13's option in Export Audio): the tempo map of the
// exported range as a MIDI file to go with the audio, so the audio, brought unwarped into a DAW
// with it, lines up with its bars. Tick 0 is the range's start (seconds `start`, the audio's
// first sample), the file ends at `end`; it holds the time signature and tempo in force at the
// start and every change inside the range, and no notes. A type 1 file of one track. Bytes.
export function writeTempoSmf({ name = 'Ripple Workspace', tempo, start = 0, end }) {
  const t = L.tempoOf({ tempo });
  const map = L.tempoMap(t);
  const b0 = L.beatAt(map, Math.max(0, start)), b1 = L.beatAt(map, Math.max(start, end));
  const tick = (b) => Math.max(0, Math.round((b - b0) * PPQ));
  const ev = [{ tick: 0, order: 0, bytes: text(0x03, name) }];
  const sigBytes = (m) => { const u = L.meterUnit(m.unit); return [0xff, 0x58, 4, m.num ?? m.beats, Math.log2(u), 96 / u, 8]; };
  // Time signatures: the one in force at the start, then each bar that changes it.
  const first = L.barAt(map, b0 + 1e-9);
  ev.push({ tick: 0, order: 0, bytes: sigBytes(first) });
  for (const s of t.sigs || []) {
    const b = L.barBeatOf(map, s.bar - 1);
    if (b > b0 + 1e-9 && b < b1 - 1e-9) ev.push({ tick: tick(b), order: 0, bytes: sigBytes(s) });
  }
  // Tempos: the song's events (tempoEvents, from bar one), the one in force at the start at
  // tick 0; each set where its beat falls in the range.
  const all = tempoEvents(t, Math.max(0, b1));
  const tempoBytes = (u) => [0xff, 0x51, 3, (u >> 16) & 0xff, (u >> 8) & 0xff, u & 0xff];
  let at0 = all[0];
  for (const e of all) if (e.b <= b0 + 1e-9) at0 = e;
  ev.push({ tick: 0, order: 1, bytes: tempoBytes(at0.uspq) });
  for (const e of all) if (e.b > b0 + 1e-9 && e.b < b1 - 1e-9) ev.push({ tick: tick(e.b), order: 1, bytes: tempoBytes(e.uspq) });
  const chunk = trackChunk(ev, tick(b1));
  const head = [0x4d, 0x54, 0x68, 0x64, 0, 0, 0, 6, 0, 1, 0, 1, (PPQ >> 8) & 0xff, PPQ & 0xff];
  return new Uint8Array([...head, ...chunk]);
}

// The tempo file's name for an export named `base` ("Song" → "Song tempo.mid").
export const tempoFileName = (base) => `${base} tempo.mid`;

// A controller lane's straight lines as the values a MIDI file sends: each point, and between
// two points that differ a value every 1/32 beat where it changes. [[beat, value]].
export function controllerSteps(pts) {
  const out = [];
  const add = (t, v) => { if (!out.length || Math.round(out[out.length - 1][1]) !== Math.round(v) || out[out.length - 1][0] === t) out.push([t, v]); };
  pts.forEach(([t, v], i) => {
    add(t, v);
    const next = pts[i + 1];
    if (!next || next[0] <= t || next[1] === v) return;
    for (let x = t + 1 / 32; x < next[0] - 1e-9; x += 1 / 32) add(x, v + ((next[1] - v) * (x - t)) / (next[0] - t));
  });
  return out.filter((p, i) => i === out.length - 1 || out[i + 1][0] !== p[0]);
}

// ---- The song's MIDI as parts ----

// The beat a clip's edge (seconds) is on. The song keeps clips' places to the millisecond, so
// an edge within a millisecond of a 1/16 beat is on it.
export function clipBeat(map, t) {
  const b = L.beatAt(map, t), g = Math.round(b * 16) / 16;
  return Math.abs(L.timeAt(map, g) - t) <= 0.0006 ? g : b;
}

// A MIDI clip's notes and controllers on the song's beats (bar one at 0), as it plays: the
// notes that start inside it, cut at its end. `c` a clip as core/lite.js keeps it, `map` the
// song's tempo map. { notes, cc }.
export function clipPart(c, map) {
  const start = clipBeat(map, c.at), endBeat = clipBeat(map, c.at + c.len);
  const notes = [];
  for (const n of c.notes) {
    const t = start + (n.t - c.offset);
    if (n.t < c.offset || t >= endBeat - 1e-9) continue;
    notes.push({ p: n.p, t: round6(t), d: round6(Math.min(n.d, endBeat - t)), v: n.v });
  }
  const cc = {};
  for (const [lane, list] of Object.entries(c.cc || {})) {
    const pts = list.map(([t, v]) => [round6(start + t - c.offset), v]).filter(([t]) => t >= start - 1e-9 && t <= endBeat + 1e-9);
    if (pts.length) cc[lane] = pts;
  }
  return { notes, cc };
}

// What to write for `what`: { kind: 'clip', clip } (the clip alone, from its start, at the
// tempo where it starts), { kind: 'track', lane } or { kind: 'song' } (on the song's bars,
// with its tempo map). `room` the song, `clips` its MIDI clips (core/lite.js midiClipsOf),
// `tracks` its tracks. { name, tempo, tracks } for writeSmf, or null with nothing to write.
export function midiExport(what, { room, clips, tracks }) {
  const tempo = L.tempoOf(room), map = L.tempoMap(tempo);
  const title = room?.title || 'Untitled';
  const channelOf = (lane) => (tracks[lane]?.instrumentKind === 'drums' ? 9 : 0);
  if (what.kind === 'clip') {
    const c = what.clip;
    const part = clipPart(c, map), start = clipBeat(map, c.at);
    const shift = (b) => round6(b - start);
    const bar = L.barAt(map, start);
    return {
      name: c.name || 'MIDI',
      tempo: { bpm: Math.round(L.bpmAt(map, c.at) * 1e4) / 1e4, beats: bar.num, unit: bar.unit, startOffset: 0 },
      tracks: [{
        name: c.name || 'MIDI', channel: channelOf(c.lane),
        notes: part.notes.map((n) => ({ ...n, t: shift(n.t) })),
        cc: Object.fromEntries(Object.entries(part.cc).map(([k, l]) => [k, l.map(([t, v]) => [shift(t), v])])),
      }],
    };
  }
  const lanes = what.kind === 'track' ? [what.lane] : [...new Set(clips.map((c) => c.lane))].sort((a, b) => a - b);
  // Bar one starts at the song's start offset: beats count from there, as the file's do.
  const out = lanes.map((lane) => {
    const notes = [], cc = {};
    for (const c of clips.filter((x) => x.lane === lane).sort((a, b) => a.at - b.at)) {
      const p = clipPart(c, map);
      notes.push(...p.notes);
      for (const [k, l] of Object.entries(p.cc)) (cc[k] ||= []).push(...l);
    }
    notes.sort((a, b) => a.t - b.t || a.p - b.p);
    return { name: tracks[lane]?.name || `Track ${lane + 1}`, channel: channelOf(lane), notes, cc };
  }).filter((t) => t.notes.length || Object.keys(t.cc).length);
  if (!out.length) return null;
  return { name: what.kind === 'track' ? `${title} ${out[0].name}` : title, tempo: { ...tempo, startOffset: 0 }, tracks: out };
}
