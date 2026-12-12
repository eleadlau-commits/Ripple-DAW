// Simulated hardware for the page's MIDI: a virtual Web MIDI system (navigator.requestMIDIAccess
// with scripted inputs and captured outputs) driven on a virtual clock, through the same path a
// USB keyboard, a drum machine's clock, a knob box and a Launchpad take in the browser
// (midi-input.js connect → message → onMessage / onClock, midiclock.js, midimap.js, surfaces/).
// The desktop app's own MIDI path is simulated in engine/crates/ripple-native/tests/sim_midi.rs.
// node --test app/web/lite/simhw.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { createMidiInput } from './midi-input.js';
import { createClockIn } from './midiclock.js';
import { createMidiMap } from './midimap.js';
import { createSurfaces } from './surfaces/index.js';
import { padNote, COLOR, MODE_CC } from './grid.js';

// A deterministic random source.
function rng(seed) {
  return () => { seed = (seed * 16807) % 2147483647; return seed / 2147483647; };
}

// The virtual MIDI system. `now` is the virtual clock (ms, performance.now()'s scale); inputs
// play scripts of { at (ms, when played: the message's timeStamp), late (ms, delivered after),
// bytes }; outputs keep what was sent, with the virtual time.
class VirtualMidi {
  constructor() {
    this.now = 0;
    this.inputs = new Map();
    this.outputs = new Map();
    this.sent = [];
    this.access = null;
  }
  install() {
    const self = this;
    Object.defineProperty(globalThis, 'navigator', {
      configurable: true,
      writable: true,
      value: { requestMIDIAccess: async () => (self.access = { inputs: self.inputs, outputs: self.outputs, onstatechange: null }) },
    });
    return this;
  }
  input(name) {
    const port = { name, id: name, onmidimessage: null };
    this.inputs.set(name, port);
    this.access?.onstatechange?.();
    return port;
  }
  output(name) {
    this.outputs.set(name, { name, id: name, send: (data) => this.sent.push({ device: name, data: [...data], t: this.now }) });
    this.access?.onstatechange?.();
  }
  // Plays a script on `port` in delivery order, moving the virtual clock to each delivery.
  play(port, script, each = () => {}) {
    const order = [...script].sort((a, b) => a.at + (a.late || 0) - (b.at + (b.late || 0)));
    for (const m of order) {
      this.now = m.at + (m.late || 0);
      each(this.now);
      port.onmidimessage?.({ data: Uint8Array.from(m.bytes), timeStamp: m.at });
    }
  }
}

test('a USB keyboard played while recording: notes, bend and mod wheel land where they were played, through delivery jitter', async () => {
  const midi = new VirtualMidi().install();
  const played = [];
  const engine = {
    noteOn: (l, p, v) => played.push(['on', l, p, v]),
    noteOff: (l, p) => played.push(['off', l, p]),
    control: (l, kind, n, v) => played.push(['cc', l, kind, n, v]),
  };
  const start = 1000; // the transport starts 1 s into the virtual clock (ms)
  const input = createMidiInput({
    engine,
    targets: () => [3],
    now: () => (midi.now - start) / 1000, // the transport's song seconds
    playing: () => true,
    clock: () => midi.now / 1000,
  });
  await input.connect();
  const keys = midi.input('Keystation 49');
  assert.ok(keys.onmidimessage, 'listening to the keyboard');
  input.startRecording();
  // Eight quarter notes at 120 bpm from beat 4 (2 s), 100 ms each, a bend rising and the mod
  // wheel between them; delivered 0 to 8 ms late (a busy browser), stamped when played.
  const rand = rng(11);
  const script = [];
  for (let k = 0; k < 8; k++) {
    const at = start + 2000 + k * 500;
    script.push({ at, bytes: [0x90, 60 + k, 100] });
    script.push({ at: at + 100, bytes: [0x80, 60 + k, 0] });
    script.push({ at: at + 250, bytes: [0xe0, 0, 64 + k * 8] });
    script.push({ at: at + 300, bytes: [0xb0, 1, k * 16] });
  }
  for (const m of script) m.late = rand() * 8;
  midi.play(keys, script);
  const notes = input.stopRecording(0, 8);
  assert.equal(notes.length, 8);
  const worst = Math.max(...notes.map((n, k) => Math.abs(n.t - (2 + k * 0.5))));
  console.log(`# keyboard (Web MIDI): notes ${(worst * 1000).toFixed(3)} ms from their beats at worst, through 8 ms of delivery jitter`);
  assert.ok(worst < 1e-9, `${worst * 1000} ms`);
  assert.ok(notes.every((n) => Math.abs(n.d - 0.1) < 1e-9), 'and their lengths');
  // The controllers as the clip's lanes (beats from the clip's start, 0.5 s a beat).
  const lanes = input.recordedLanes(0, 0.5);
  assert.deepEqual(lanes.bend.map(([t]) => +t.toFixed(9)), [0, 1, 2, 3, 4, 5, 6, 7].map((k) => 4.5 + k));
  assert.deepEqual(lanes.cc1.map(([t, v]) => [+t.toFixed(9), v]), [0, 1, 2, 3, 4, 5, 6, 7].map((k) => [4.6 + k, k * 16]));
  // And everything played on the armed track as it came in.
  assert.equal(played.filter((p) => p[0] === 'on').length, 8);
  assert.ok(played.filter((p) => p[0] === 'on').every((p) => p[1] === 3));
  assert.equal(played.filter((p) => p[0] === 'cc' && p[2] === 1).length, 8);
});

test('an MPE controller (Seaboard-like) through Web MIDI: each channel bends, slides and presses its own note, played and recorded into it (M20 bug 3)', async () => {
  const midi = new VirtualMidi().install();
  const played = [];
  const engine = {
    noteOn: (l, p, v) => played.push(['on', l, p, v]),
    noteOff: (l, p) => played.push(['off', l, p]),
    control: (l, kind, n, v) => played.push(['cc', l, kind, n, v]),
  };
  const start = 1000;
  const input = createMidiInput({ engine, targets: () => [2], now: () => (midi.now - start) / 1000, playing: () => true, clock: () => midi.now / 1000 });
  await input.connect();
  const sea = midi.input('Seaboard RISE 2');
  input.startRecording();
  // The controller configures itself first (MPE Configuration Message: lower zone, 15
  // members), as a Seaboard does: no setting needed. Then the referee's repro: a note on
  // channel 2 and one on channel 3, then +2 semitones on channel 2 only (48 a full bend), a
  // slide on channel 3, pressure on both; poly aftertouch on a third note on the master channel.
  const bend = (semis) => { const v = Math.round(8192 + (semis / 48) * 8192); return [v & 127, v >> 7]; };
  const rand = rng(5);
  const script = [
    { at: start + 100, bytes: [0xb0, 101, 0] }, { at: start + 100, bytes: [0xb0, 100, 6] }, { at: start + 100, bytes: [0xb0, 6, 15] },
    { at: start + 1000, bytes: [0x91, 60, 100] },
    { at: start + 1010, bytes: [0x92, 64, 90] },
  ];
  // The bend rises over 200 ms in 2 ms steps (an MPE stream is dense).
  for (let k = 0; k <= 100; k++) script.push({ at: start + 1200 + k * 2, bytes: [0xe1, ...bend((2 * k) / 100)] });
  script.push({ at: start + 1300, bytes: [0xb2, 74, 100] });
  script.push({ at: start + 1350, bytes: [0xd1, 80] }, { at: start + 1350, bytes: [0xd2, 40] });
  script.push({ at: start + 1500, bytes: [0x90, 67, 100] }, { at: start + 1600, bytes: [0xa0, 67, 127] }, { at: start + 1700, bytes: [0x80, 67, 0] });
  script.push({ at: start + 2000, bytes: [0x81, 60, 0] }, { at: start + 2000, bytes: [0x82, 64, 0] });
  for (const m of script) m.late = rand() * 6;
  midi.play(sea, script);
  assert.ok(input.mpe, 'the configuration message turned MPE on');
  // Played: the bends went to note 60 only, as its own (code 3), and nothing to the track.
  const exprs = played.filter((p) => p[0] === 'cc');
  assert.ok(exprs.every((p) => p[1] === 2 && p[2] >= 3), `only per-note events: ${JSON.stringify(exprs.filter((p) => p[2] < 3))}`);
  const bends = exprs.filter((p) => p[2] === 3);
  assert.ok(bends.length === 101 && bends.every((p) => p[3] === 60), 'every bend on note 60');
  assert.ok(Math.abs(bends.at(-1)[4] - 2) < 0.01, '+2 semitones');
  assert.deepEqual(exprs.filter((p) => p[2] === 4).map((p) => p[3]), [64], 'the slide on note 64');
  assert.deepEqual(exprs.filter((p) => p[2] === 5).map((p) => p[3]), [60, 64, 67], 'pressure on each, poly aftertouch on 67');
  // Recorded: each note keeps its own expression, from its start.
  const notes = input.stopRecording(0, 3);
  const by = Object.fromEntries(notes.map((n) => [n.p, n]));
  assert.deepEqual(Object.keys(by).map(Number).sort(), [60, 64, 67]);
  assert.ok(by[60].x.bend.length >= 100, 'the bend kept');
  assert.ok(Math.abs(by[60].x.bend[0][0] - 0.2) < 1e-9 && Math.abs(by[60].x.bend.at(-1)[1] - 2) < 0.01, 'from 200 ms in, to +2');
  assert.equal(by[64].x.bend, undefined, 'note 64 never bent');
  assert.deepEqual(by[64].x.slide.map(([t, v]) => [+t.toFixed(6), +v.toFixed(4)]), [[0.29, +(100 / 127).toFixed(4)]]);
  assert.ok(Math.abs(by[60].x.pressure[0][1] - 80 / 127) < 1e-9 && Math.abs(by[64].x.pressure[0][1] - 40 / 127) < 1e-9);
  assert.deepEqual(by[67].x.pressure, [[+(0.1).toFixed(9), 1]].map(([t, v]) => [by[67].x.pressure[0][0], v]));
  assert.ok(Math.abs(by[67].x.pressure[0][0] - 0.1) < 1e-9);
  // No track bend or pressure lane: it is all the notes' own.
  assert.deepEqual(input.recordedLanes(0, 0.5), {});
});

test('MPE off: a plain keyboard on channel 2 still bends the whole track', async () => {
  const midi = new VirtualMidi().install();
  const played = [];
  const engine = { noteOn() {}, noteOff() {}, control: (l, kind, n, v) => played.push([kind, n, v]) };
  const input = createMidiInput({ engine, targets: () => [0], now: () => 0 });
  await input.connect();
  const kb = midi.input('Keys');
  midi.play(kb, [{ at: 0, bytes: [0x91, 60, 100] }, { at: 1, bytes: [0xe1, 0, 96] }]);
  assert.deepEqual(played, [[1, 0, 0.5]]);
  // On by the setting: now the same bend is the note's own, ±48 semitones.
  input.setMpe(true);
  midi.play(kb, [{ at: 2, bytes: [0xe1, 0, 96] }]);
  assert.deepEqual(played.at(-1), [3, 60, 24]);
});

// The engine's transport as the page's clock follower drives it: its tempo set at once, its
// phase nudged (a frame every 64, slewed; more than 2400 frames at once), heard 20 ms after a
// nudge is sent, as the desktop app's are.
function followerEngine() {
  const eng = { playing: false, ref: 0, beat0: 0, bpm: 120, pending: [], nudges: [] };
  const landed = (p, t) => (p.dur > 0 ? Math.max(0, Math.min(1, (t - p.at) / p.dur)) : t >= p.at ? 1 : 0);
  eng.beatAt = (t) => {
    if (!eng.playing) return null;
    if (t < eng.ref) return eng.beat0;
    let b = eng.beat0 + ((t - eng.ref) * eng.bpm) / 60;
    for (const p of eng.pending) b += p.beats * landed(p, t);
    return b;
  };
  eng.rebase = (t) => {
    const b = eng.beatAt(t) ?? 0;
    eng.pending = eng.pending.filter((p) => landed(p, t) < 1).map((p) => {
      const f = landed(p, t);
      return f > 0 ? { at: t, dur: p.dur * (1 - f), beats: p.beats * (1 - f) } : p;
    });
    eng.beat0 = b;
    eng.ref = t;
  };
  return eng;
}

test('a drum machine\'s jittery MIDI clock through Web MIDI: the tempo followed through a change, the beat locked within 2 ms', async () => {
  const midi = new VirtualMidi().install();
  const eng = followerEngine();
  let now = 0; // seconds
  const follower = createClockIn({
    tempo: (b) => { eng.rebase(now); eng.bpm = b; },
    start: () => { eng.playing = true; eng.ref = now + 0.015; eng.beat0 = 0; eng.pending = []; },
    stop: () => { eng.playing = false; },
    nudge: (frames) => {
      eng.rebase(now + 0.02);
      eng.pending = [];
      eng.nudges.push([now, frames]);
      const dur = Math.abs(frames) > 2400 ? 0 : (Math.abs(frames) * 64) / 48000;
      eng.pending.push({ at: now + 0.02, dur, beats: (frames / 48000) * (eng.bpm / 60) });
    },
    beatAt: (t) => eng.beatAt(t),
  });
  const input = createMidiInput({
    engine: { noteOn() {}, noteOff() {} },
    targets: () => [],
    now: () => 0,
    clock: () => midi.now / 1000,
    onClock: (data, device, t) => { now = t; follower.feed(data, t); },
  });
  await input.connect();
  const drums = midi.input('TR-8S');
  // Three minutes: 124 bpm, then 131 from a minute on (the drummer's tempo knob), each tick's
  // stamp up to ±0.8 ms off the grid (the machine's own jitter) and delivered up to 3 ms late.
  const rand = rng(5);
  const script = [{ at: 500, bytes: [0xf2, 0, 0] }, { at: 501, bytes: [0xfa] }];
  let t = 0.502;
  while (t < 181) {
    const bpm = t < 61 ? 124 : 131;
    const at = (t + (rand() * 2 - 1) * 0.0008) * 1000;
    script.push({ at, late: rand() * 3, bytes: [0xf8] });
    t += 60 / (bpm * 24);
  }
  midi.play(drums, script);
  const st = follower.state;
  console.log(`# clock in (Web MIDI): ${follower.bpm} bpm at the end (131 played), last phase error ${(st.error * 1000).toFixed(3)} ms, ${st.nudges} nudges in 3 minutes, deadband ${(st.deadband * 1000).toFixed(2)} ms`);
  assert.ok(Math.abs(follower.bpm - 131) < 0.02, `${follower.bpm}`);
  assert.ok(Math.abs(eng.bpm - 131) < 0.02);
  assert.ok(Math.abs(st.error) < 0.002, `${st.error * 1000} ms`);
  // Locked, it keeps the beat with small slewed nudges (no jumps) before the change and once
  // it has settled after it; the change itself is caught up within a few seconds.
  const at = (from, to) => eng.nudges.filter(([s]) => s > from && s < to).map(([, f]) => f);
  const caught = at(61, 75);
  console.log(`# clock in (Web MIDI): the jump from 124 to 131 bpm caught up with nudges of ${caught.join(', ')} frames`);
  assert.ok(eng.nudges.length < 80, `${eng.nudges.length} nudges`);
  for (const f of [...at(5, 61), ...at(75, 999)]) assert.ok(Math.abs(f) <= 240, `a large nudge while locked: ${f}`);
  assert.ok(at(66, 999).every((f) => Math.abs(f) <= 240), 'settled within 5 s of the change');
});

test('the beat stays within 2 ms of a jittery clock, tick by tick, through a tempo change', async () => {
  // As above, but the phase checked at every tick as it happens (the engine model read at the
  // tick's own time, before later nudges exist).
  const midi = new VirtualMidi().install();
  const eng = followerEngine();
  let now = 0;
  const follower = createClockIn({
    tempo: (b) => { eng.rebase(now); eng.bpm = b; },
    start: () => { eng.playing = true; eng.ref = now + 0.015; eng.beat0 = 0; eng.pending = []; },
    nudge: (frames) => {
      eng.rebase(now + 0.02);
      eng.pending = [];
      eng.nudges.push(frames);
      const dur = Math.abs(frames) > 2400 ? 0 : (Math.abs(frames) * 64) / 48000;
      eng.pending.push({ at: now + 0.02, dur, beats: (frames / 48000) * (eng.bpm / 60) });
    },
    beatAt: (t) => eng.beatAt(t),
  });
  const errs = [];
  let beat = -1 / 24, change = 0;
  const input = createMidiInput({
    engine: { noteOn() {}, noteOff() {} },
    targets: () => [],
    now: () => 0,
    clock: () => midi.now / 1000,
    onClock: (data, device, t) => {
      now = t;
      if (data[0] === 0xf8) {
        beat += 1 / 24;
        const heard = eng.beatAt(t);
        if (heard != null && t > 15 && (t < 61 || t > change)) errs.push(((heard - beat) * 60000) / eng.bpm);
      }
      follower.feed(data, t);
    },
  });
  await input.connect();
  const drums = midi.input('Drum machine');
  const rand = rng(9);
  const script = [{ at: 990, bytes: [0xfa] }];
  let t = 1.0;
  while (t < 121) {
    const bpm = t < 61 ? 118 : 127;
    script.push({ at: (t + (rand() * 2 - 1) * 0.0008) * 1000, late: rand() * 3, bytes: [0xf8] });
    t += 60 / (bpm * 24);
  }
  change = 61 + 12; // the tempo change has 12 s to settle
  midi.play(drums, script);
  const abs = errs.map(Math.abs).sort((a, b) => a - b);
  const p95 = abs[Math.floor(abs.length * 0.95)], worst = abs.at(-1);
  console.log(`# clock in (Web MIDI): phase error at ${errs.length} ticks: 95% within ${p95.toFixed(3)} ms, worst ${worst.toFixed(3)} ms; ${eng.nudges.length} nudges`);
  // The clock's own ±0.8 ms of jitter is in the error; the lock keeps the mean on the beat.
  assert.ok(p95 < 2, `${p95} ms`);
  assert.ok(worst < 3, `${worst} ms`);
});

test('knobs: relative encoders step and pick-up waits for the knob, through Web MIDI and the MIDI map', async () => {
  const midi = new VirtualMidi().install();
  // The page's frames, on demand.
  // What the MIDI map touches of the page, stubbed (it only decorates in map mode).
  globalThis.document ??= { addEventListener() {}, querySelectorAll: () => [], body: { classList: { toggle() {} } } };
  globalThis.MutationObserver ??= class { observe() {} };
  const frames = [];
  globalThis.requestAnimationFrame = (f) => { frames.push(f); return frames.length; };
  let ft = 0;
  const pump = () => { for (let i = 0; i < 200 && frames.length; i++) frames.shift()((ft += 16)); };
  const values = new Map([['master:gain', 0.5], ['master:crossfader', 0.8]]);
  const control = {
    get: (t) => values.get(t) ?? null,
    set: (t, v) => values.set(t, v),
    press() {},
    settle() {},
    connect() {},
  };
  const song = {
    room: {
      midiMap: [
        { type: 'cc', channel: 0, number: 21, target: 'master:gain', encoder: 'twos', device: 'BeatStep' },
        { type: 'cc', channel: 0, number: 22, target: 'master:crossfader', takeover: 'pickup', device: 'BeatStep' },
      ],
    },
  };
  const map = createMidiMap({ song, change: async () => null, root: { hidden: true }, control });
  const played = [];
  const input = createMidiInput({
    engine: { noteOn() {}, noteOff() {}, control: (...a) => played.push(a) },
    targets: () => [0],
    now: () => 0,
    clock: () => midi.now / 1000,
    onMessage: (m) => map.handle(m),
  });
  await input.connect();
  const knobs = midi.input('BeatStep');
  // A relative encoder (two's complement): three clicks up, one down.
  midi.play(knobs, [1, 1, 1, 127].map((v, i) => ({ at: 10 + i, bytes: [0xb0, 21, v] })));
  pump();
  assert.ok(Math.abs(values.get('master:gain') - (0.5 + 2 / 128)) < 1e-9, `${values.get('master:gain')}`);
  // Pick-up: the knob at 0.2 while the crossfader is at 0.8 does nothing until it gets there.
  const turn = [0.2, 0.4, 0.6, 0.75, 0.85, 0.9].map((v, i) => ({ at: 100 + i * 10, bytes: [0xb0, 22, Math.round(v * 127)] }));
  midi.play(knobs, turn.slice(0, 4));
  pump();
  assert.equal(values.get('master:crossfader'), 0.8, 'not picked up yet');
  midi.play(knobs, turn.slice(4));
  pump();
  assert.ok(Math.abs(values.get('master:crossfader') - Math.round(0.9 * 127) / 127) < 1e-9, 'picked up, then with the knob');
  assert.equal(played.length, 0, 'mapped knobs are not played');
  delete globalThis.requestAnimationFrame;
});

test('a Launchpad: programmer mode and the session box lights out, a pad launches its clip and lights it', async () => {
  const midi = new VirtualMidi().install();
  const launched = [];
  const cells = new Map([['0:s1', 'full'], ['1:s2', 'full']]);
  const session = {
    gridCells: () => ({
      cols: [0, 1, 2],
      scenes: ['s1', 's2'],
      cell: (lane, id) => ({ state: cells.get(`${lane}:${id}`) || 'empty', color: '#ff7ac6' }),
      scene: () => 'scene',
    }),
    setBox() {},
    launchSlotOf: (lane, id) => { launched.push([lane, id]); cells.set(`${lane}:${id}`, 'playing'); },
    launchSceneOf() {},
  };
  let hub = null;
  const input = createMidiInput({
    engine: { noteOn() {}, noteOff() {} },
    targets: () => [],
    now: () => 0,
    clock: () => midi.now / 1000,
    onMessage: (m) => hub.handle(m),
  });
  hub = createSurfaces({ session, send: (d, m) => input.send(d, m), outputs: () => input.outputs() });
  await input.connect();
  const pads = midi.input('LPX MIDI');
  midi.output('LPX MIDI');
  midi.output('MIDIOUT2 (LPX MIDI)');
  hub.refresh();
  const out = () => midi.sent.filter((s) => s.device === 'LPX MIDI').map((s) => s.data);
  assert.deepEqual(out()[0], [0xf0, 0x00, 0x20, 0x29, 0x02, 0x0c, 0x0e, 0x01, 0xf7], 'programmer mode first');
  assert.ok(midi.sent.every((s) => s.device === 'LPX MIDI'), 'nothing to the second port');
  hub.refresh();
  const lights = out().slice(1);
  // Each LED a message sets: a note-on or CC (palette index) or a spec in the Launchpad X's RGB
  // SysEx (F0 00 20 29 02 0C 03 (03 led r g b)... F7).
  const leds = (msgs) => msgs.flatMap((m) => {
    if (m[0] !== 0xf0) return [{ led: m[1], kind: m[0] & 0xf0, anim: m[0] & 0x0f, v: m[2] }];
    const o = [];
    for (let i = 7; i + 4 < m.length; i += 5) o.push({ led: m[i + 1], rgb: m.slice(i + 2, i + 5) });
    return o;
  });
  // Every pad of the 8 × 8 box lit once: the two full slots in their colour (RGB), the rest off.
  const pads64 = leds(lights).filter((l) => l.led % 10 >= 1 && l.led % 10 <= 8 && l.led >= 11 && l.led <= 88);
  assert.equal(pads64.length, 64);
  assert.deepEqual(pads64.find((l) => l.led === padNote(0, 0)).rgb, [127, 61, 99], 'track 1, scene 1 in its colour');
  assert.ok(pads64.find((l) => l.led === padNote(1, 1)).rgb, 'track 2, scene 2');
  assert.deepEqual(leds(lights).find((l) => l.led === MODE_CC.session).rgb, [0, 127, 0], 'Session lit');
  // A pad pressed: its clip launches and its light pulses green; only that light is resent.
  const before = midi.sent.length;
  midi.play(pads, [{ at: 50, bytes: [0x90, padNote(0, 0), 100] }, { at: 120, bytes: [0x90, padNote(0, 0), 0] }]);
  hub.refresh();
  assert.deepEqual(launched, [[0, 's1']]);
  const sent = midi.sent.slice(before).map((s) => s.data);
  assert.deepEqual(sent, [[0x92, padNote(0, 0), COLOR.playing]], 'pulsing green, and nothing else resent');
  // Drum mode from its button: the pads light by block.
  midi.play(pads, [{ at: 200, bytes: [0xb0, MODE_CC.drum, 127] }]);
  const drum = leds(midi.sent.slice(before + 1).map((s) => s.data)).filter((l) => l.led >= 11 && l.led <= 88 && l.led % 10 >= 1 && l.led % 10 <= 8);
  assert.equal(drum.length, 64, 'every pad relit for drum mode');
  assert.equal(new Set(drum.map((l) => l.rgb.join())).size, 4, 'four blocks, four colours');
});
