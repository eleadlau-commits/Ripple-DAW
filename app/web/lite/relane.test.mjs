// node --test app/web/lite/relane.test.mjs (after scripts/build-web.sh)
// Renumbering tracks in one step (M25 referee: EngineLink.relane, Song.relaneNow,
// ripple_engine::Command::Relane). Random songs go through random edits (inserting, moving,
// deleting and grouping tracks among the rest), undone and redone, on the real engine (the
// AudioWorklet processor and ripple_wasm.wasm, run here in Node). Then the song is opened
// afresh on another engine, and both play: every frame is the same, bit for bit, and what
// the page remembers sending each lane is what a fresh open sends. Seeded and bounded:
// RELANE_RUNS=<n> runs more songs, RELANE_SEED=<n> starts elsewhere.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import * as L from '../../../core/lite.js';
import { Song } from './song.js';
import { setUp, jsEdit, randomEdit } from './songsetup.mjs';
import { EngineLink } from './engine.js';
import { parseWav } from './wavetables.js';
import { wavFloat32 } from './wav.js';
import { toBase64 } from '../../../core/bundle.js';
import { rng, EDITS, richSong } from '../../../core/tests/random-song.js';

const RUNS = Number(process.env.RELANE_RUNS) || 8;
const SEED = Number(process.env.RELANE_SEED) || 1;
const STEPS = 40;
const TRACKS = 96; // the engine's lanes (the page's song stays well under)
const BLOCK = 128;
const PLAYED = 1500; // blocks: four seconds
const wasmUrl = new URL('../ripple_wasm.wasm', import.meta.url);

let Processor;
const links = []; // closed after the test (their flushers' channels would keep Node running)
test.after(() => { for (const e of links) e.flusher?.port1.close(); });
globalThis.AudioWorkletProcessor ||= class { constructor() { this.port = { postMessage() {} }; } };
globalThis.registerProcessor = (_name, cls) => { Processor = cls; };
if (existsSync(wasmUrl)) await import('../engine-worklet.js');

// Noise, so every clip that plays is heard (a misplaced one changes the mix).
const NOISE = (() => {
  let x = 12345;
  const next = () => { x ^= x << 13; x ^= x >>> 17; x ^= x << 5; return ((x >>> 0) / 4294967296 - 0.5) * 0.5; };
  const l = Float32Array.from({ length: 48000 }, next), r = Float32Array.from({ length: 48000 }, next);
  return { mime: 'audio/wav', data: toBase64(new Uint8Array(wavFloat32(l, r))) };
})();

// The page's engine link on a real engine: messages go straight to the processor, and its
// answers straight back. `relane` false: an engine that can't renumber (every renumbered
// track is sent again, as before).
function engine(wasm, relane = true) {
  const proc = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: TRACKS, clipsPerTrack: 64 } });
  const e = new EngineLink({ tracks: TRACKS, clipsPerTrack: 64 });
  links.push(e);
  e.node = { port: { postMessage: (m) => proc.message(m) } };
  proc.port.postMessage = (m) => e.receive(m);
  e.trackSentMap = new Map(); e.sendsSentMap = new Map(); e.devicesMemoMap = new Map(); e.generation = 1;
  const buffer = (left, right) => ({ numberOfChannels: 2, length: left.length, duration: left.length / 48000, getChannelData: (c) => (c ? right : left) });
  e.decode = async (bytes) => { const w = parseWav(bytes); return buffer(w.channels[0], w.channels[1] || w.channels[0]); };
  e.start = async () => {};
  if (!relane) e.canRelane = () => false;
  return { e, proc };
}
const settle = async (song) => { await song.syncing; await new Promise((r) => setTimeout(r, 0)); song.engine.flush(); };
// Drains the engine's queue while stopped (silent: nothing is heard or moves on).
function drain(proc) {
  const out = [[new Float32Array(BLOCK), new Float32Array(BLOCK)]];
  proc.process([], out);
}
// Plays `blocks` blocks from the start: every frame, left then right.
function play(link) {
  link.e.send({ type: 'seek', frame: 0, seq: 0 });
  link.e.send({ type: 'play' });
  link.e.flush();
  const out = [[new Float32Array(BLOCK), new Float32Array(BLOCK)]];
  const all = new Float32Array(2 * BLOCK * PLAYED);
  for (let b = 0; b < PLAYED; b++) {
    link.proc.process([], out);
    all.set(out[0][0], 2 * BLOCK * b);
    all.set(out[0][1], 2 * BLOCK * b + BLOCK);
  }
  return all;
}
const firstDifference = (a, b) => {
  const x = new Uint32Array(a.buffer), y = new Uint32Array(b.buffer);
  for (let i = 0; i < x.length; i++) if (x[i] !== y[i]) return i;
  return -1;
};

// What the page remembers sending, lane by lane (song.js and engine.js), as text.
const SONG_HELD = ['placed', 'midiPlaced', 'routePlaced', 'monitorPlaced', 'chainLanes'];
// (The devices' engine slots aren't compared: a track's history numbers them; the mix shows them.)
// (Nor are the instruments' settings: a lane keeps those of an instrument it no longer plays.)
const ENGINE_HELD = ['trackSentMap', 'instruments'];
function held(song) {
  const n = song.tracks().length;
  // Lanes past the song's tracks (and their racks' chain lanes) may hold what a plain track
  // has, or a chain's instrument let go of: as nothing.
  // So may a return taken away (left muted in the engine).
  const r = L.returnsOf(song.room).length;
  const keep = (k) => typeof k !== 'number' || k < n || (k >= L.RETURN_LANE && k < L.RETURN_LANE + r) || (k >= L.CHAIN_LANE && Math.floor((k - L.CHAIN_LANE) / L.CHAINS_PER_TRACK) < n);
  // A rack chain's instrument let go of is as one never made.
  const none = (k, v) => k >= L.CHAIN_LANE && v === '[null,"synth"]';
  const text = (m) => JSON.stringify([...(m || new Map()).entries()].filter(([k, v]) => keep(k) && !none(k, v)).map(([k, v]) => [k, v?.lane != null ? { ...v, at: undefined } : v]).sort((a, b) => String(a[0]).localeCompare(String(b[0]))));
  return {
    ...Object.fromEntries(SONG_HELD.map((k) => [k, text(song[k])])),
    ...Object.fromEntries(ENGINE_HELD.map((k) => [k, text(song.engine[k])])),
  };
}

const renumbering = new Set(['insert audio track', 'insert MIDI track', 'delete track', 'move tracks', 'group tracks', 'ungroup']);

test('tracks renumbered in one step leave the engine as a fresh open of the song does', { skip: !existsSync(wasmUrl) && 'run scripts/build-web.sh first' }, async () => {
  const wasm = readFileSync(wasmUrl);
  let relanes = 0, sounding = 0;
  for (let run = 0; run < RUNS; run++) {
    const seed = SEED + run;
    const R = rng(seed * 104729);
    const s = richSong(seed, 30);
    const a = engine(wasm, !process.env.RELANE_OFF);
    let sent = 0;
    const post = a.e.node.port.postMessage;
    a.e.node.port.postMessage = (m) => { if (m.type === 'relane' || (m.type === 'batch' && (m.json || '').includes('"relane"'))) sent++; post(m); };
    const song = new Song(a.e);
    song.adopt(s.world);
    song.roomId = s.roomId;
    song.files = { 'm-fuzz': NOISE };
    song.reset();
    // Every third track with a fader envelope of its own from the start (what the page placed for
    // each lane must follow its track through every renumbering: cleared at the end).
    await jsEdit(song, 'Envelopes', (w, r) => {
      for (const t of L.tracksOf(w, r)) if (t.lane % 3 === 0) L.setAutomation(w, r, t.lane, 'gain', [[0, 0.2 + 0.05 * t.lane], [2 + (t.lane % 5), 1.2]]);
    });
    if (process.env.RELANE_DEBUG) console.log('synced');
    await settle(song);
    drain(a.proc);
    const log = [];
    for (let i = 0; i < STEPS; i++) {
      const roll = R();
      if (roll < 0.15 && song.undos.length) { await song.undo(); log.push('undo'); } else if (roll < 0.25 && song.redos.length) { await song.redo(); log.push('redo'); } else {
        // Mostly renumberings, among other edits.
        const pool = R() < 0.7 ? EDITS.filter((e) => renumbering.has(e[0])) : EDITS;
        const edit = R.pick(pool);
        await randomEdit(song, edit, R);
        log.push(edit[0]);
      }
      if (process.env.RELANE_DEBUG) console.log(i, log.at(-1), song.tracks().length);
      await settle(song);
      drain(a.proc);
    }
    // Last, every track touched where the engine's memory of it lives: each device switched
    // (what the processor last gave each chain must be the track's own), and the fader's and
    // pan's envelopes cleared (what the page placed must be on the track's lane).
    for (const pass of [0, 1]) {
      await jsEdit(song, 'Touch every track', (w, r) => {
        for (const t of L.tracksOf(w, r)) {
          for (const d of L.flatDevices(t.devices)) L.setDevice(w, r, t.lane, d.id, { on: !d.on });
          if (!pass) continue;
          for (const k of ['gain', 'pan']) L.setAutomation(w, r, t.lane, k, []);
          // Heard: nothing muted, soloed or switched off.
          L.setTrack(w, r, t.lane, { mute: false, solo: false, active: true });
        }
        if (pass) L.setMaster(w, r, { gain: 1 });
      });
      await settle(song);
      drain(a.proc);
    }
    // (An envelope let go of puts the fader back at the next sync: one more, on both.)
    await song.sync();
    await settle(song);
    drain(a.proc);
    relanes += sent;
    // The same song opened afresh, on an engine of its own.
    const b = engine(wasm, false);
    const fresh = new Song(b.e);
    await fresh.open(song.save().text);
    await fresh.sync();
    await settle(fresh);
    drain(b.proc);
    const [ha, hb] = [held(song), held(fresh)];
    for (const k of Object.keys(ha)) {
      if (ha[k] === hb[k]) continue;
      const ea = new Map(JSON.parse(ha[k]).map(([x, v]) => [String(x), JSON.stringify(v)])), eb = new Map(JSON.parse(hb[k]).map(([x, v]) => [String(x), JSON.stringify(v)]));
      const diff = [...new Set([...ea.keys(), ...eb.keys()])].filter((x) => ea.get(x) !== eb.get(x)).map((x) => `${x}: ${ea.get(x)?.slice(0, 160)} | fresh ${eb.get(x)?.slice(0, 160)}`);
      assert.fail(`seed ${seed} (${log.join(' > ')}): ${k} held as sent differs:\n${diff.join('\n')}`);
    }
    const one = play(a), full = play(b);
    if (full.some((x) => Math.abs(x) > 1e-3)) sounding++;
    const at = firstDifference(one, full);
    assert.equal(at, -1, `seed ${seed} (${log.join(' > ')}): differs at frame ${Math.floor(at / 2 / BLOCK) * BLOCK + (at % BLOCK)} (block ${Math.floor(at / 2 / BLOCK)})`);
  }
  assert.ok(sounding >= RUNS / 2, `most songs sound (${sounding} of ${RUNS})`);
  if (process.env.RELANE_DEBUG) console.log("relanes", relanes);
  assert.ok(relanes >= RUNS, `the tracks were renumbered in one step (${relanes} times)`);
});
