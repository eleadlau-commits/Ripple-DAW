// node --test app/web/lite/firstsound.test.mjs (after scripts/build-web.sh)
// The song the app starts with is synced before the engine runs (its audio context is made by
// the first Space or click). What the page sends meanwhile is held and handed over when the
// engine starts, so an instrument track made then sounds (M25 referee bug 1: it played silent,
// as the page remembered sending what the engine never heard). On the real engine (the
// AudioWorklet processor and ripple_wasm.wasm, run here in Node).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import * as L from '../../../core/lite.js';
import { Song } from './song.js';
import { EngineLink } from './engine.js';

const TRACKS = 32;
const BLOCK = 128;
const wasmUrl = new URL('../ripple_wasm.wasm', import.meta.url);

let Processor;
const links = [];
test.after(() => { for (const e of links) e.flusher?.port1.close(); });
globalThis.AudioWorkletProcessor ||= class { constructor() { this.port = { postMessage() {} }; } };
globalThis.registerProcessor = (_name, cls) => { Processor = cls; };
if (existsSync(wasmUrl)) await import('../engine-worklet.js');

// An engine link whose engine isn't made yet; `start()` makes it (as the first Space does).
function unstarted(wasm) {
  const e = new EngineLink({ tracks: TRACKS, clipsPerTrack: 64 });
  links.push(e);
  let proc = null;
  e.start = async () => {
    if (e.node) return;
    proc = new Processor({ processorOptions: { wasm, maxBlock: 1024, tracks: TRACKS, clipsPerTrack: 64 } });
    e.node = { port: { postMessage: (m) => proc.message(m) } };
    proc.port.postMessage = (m) => e.receive(m);
    e.sendHeld();
  };
  return { e, proc: () => proc };
}
const settle = async (song) => { await song.syncing; await new Promise((r) => setTimeout(r, 0)); song.engine.flush(); };
// The loudest sample of `blocks` blocks played from the start.
function loudest(e, proc, blocks = 400) {
  e.send({ type: 'seek', frame: 0, seq: 0 });
  e.send({ type: 'play' });
  e.flush();
  let peak = 0;
  for (let i = 0; i < blocks; i++) {
    const out = [[new Float32Array(BLOCK), new Float32Array(BLOCK)]];
    proc.process([], out);
    for (const ch of out[0]) for (const x of ch) peak = Math.max(peak, Math.abs(x));
  }
  return peak;
}
const NOTES = [48, 52, 55, 60].map((p, i) => ({ p, t: i * 0.25, d: 0.2, v: 110 }));

for (const how of ['instrument track (Ctrl+Alt+I)', 'insert MIDI track', 'drum synth']) {
  test(`the startup song, before the engine runs: ${how} sounds once it starts`, { skip: !existsSync(wasmUrl) && 'run scripts/build-web.sh first' }, async () => {
    const wasm = readFileSync(wasmUrl);
    const { e, proc } = unstarted(wasm);
    const song = new Song(e);
    song.newSong();
    await song.sync();
    let lane = 1;
    await song.change(how, () => {
      if (how === 'insert MIDI track') lane = song.rust({ cmd: 'insertTrack', lane: 1, midi: true }) ?? 1;
      else song.rust({ cmd: 'setTrackInstrument', lane, changes: { instrument: L.synthOf(null) } });
      if (how === 'drum synth') song.rust({ cmd: 'setInstrument', lane, kind: 'drumSynth' });
    });
    await song.command('Clip', { cmd: 'addMidiClip', ...{ lane, at: 0, len: 2, notes: NOTES } });
    await settle(song);
    assert.equal(e.node, null, 'nothing has started the engine yet');
    assert.ok(e.held?.some((m) => m[0].type === 'instrument' && m[0].track === lane && m[0].synth), 'the instrument is held for the engine');
    await e.start();
    e.flush();
    const peak = loudest(e, proc());
    assert.ok(peak > 0.01, `heard (peak ${peak.toFixed(4)})`);
    assert.equal(e.held, null, 'nothing held once it runs');
  });
}

test('an engine started before the song is synced hears the same', { skip: !existsSync(wasmUrl) && 'run scripts/build-web.sh first' }, async () => {
  const wasm = readFileSync(wasmUrl);
  const { e, proc } = unstarted(wasm);
  await e.start();
  const song = new Song(e);
  song.newSong();
  await song.command('Instrument', { cmd: 'setTrackInstrument', lane: 1, changes: { instrument: L.synthOf(null) } });
  await song.command('Clip', { cmd: 'addMidiClip', ...{ lane: 1, at: 0, len: 2, notes: NOTES } });
  await settle(song);
  assert.ok(loudest(e, proc()) > 0.01);
});
