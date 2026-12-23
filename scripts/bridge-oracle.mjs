// The page's engine sync as an oracle for ripple-bridge (engine/crates/ripple-bridge/tests/oracle.rs):
// for each song, what today's page (app/web/lite/song.js on the desktop's message list,
// native.js) sends a fresh engine when it opens the song, and the audio it hands over.
//
//   node scripts/bridge-oracle.mjs <out dir> [song files...]
//
// With no files: the demo (core/samples/demo.briktion), the templates (Beat, Song, Live set) and
// the songs scripts/bridge-songs.mjs makes (every instrument, effects, racks, grooves).
// Each song gets <out>/<name>/ with song.ripple (the song as opened), messages.json (the
// messages in order) and samples.bin ([count u32] then per sample [id u32][frames u32][left
// f32 × frames][right f32 × frames], little-endian). Build the wasm first (scripts/build-web.sh).

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, basename, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Song } from '../app/web/lite/song.js';
import { NativeLink } from '../app/web/lite/native.js';
import { parseWav } from '../app/web/lite/wavetables.js';
import { resample } from '../app/web/lite/spectral.js';
import { renderWith, transientsWith, stretchWith } from '../app/web/lite/warp.js';
import { WASM_ENV } from '../app/web/lite/wasmenv.js';
import { buildTemplate, TEMPLATES } from '../app/web/lite/templates/index.js';
import { slotInfo } from '../app/web/lite/session.js';
import * as L from '../core/lite.js';
import { extraSongs } from './bridge-songs.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const wasm = readFileSync(join(root, 'app/web/ripple_wasm.wasm'));
const warpWasm = new WebAssembly.Instance(new WebAssembly.Module(wasm), WASM_ENV).exports;

const buffer = (left, right) => ({ numberOfChannels: 2, length: left.length, duration: left.length / 48000, getChannelData: (c) => (c ? right : left) });

// The desktop's message list (native.js NativeLink) with every message kept and the audio kept
// here: what a fresh desktop engine is told.
export class Oracle extends NativeLink {
  constructor() {
    super({});
    this.messages = [];
    this.samples = [];
  }
  send(m) { this.messages.push(JSON.parse(JSON.stringify(m))); }
  ask(m) { this.send(m); return Promise.resolve({}); }
  async start() {}
  now() { return 0; }
  position() { return 0; }
  async decode(bytes) {
    const w = parseWav(bytes);
    if (!w) throw new Error('not a WAV');
    // A browser decodes to its context's rate (48 kHz); here the same resampler the bridge uses.
    const at48 = (x) => Float32Array.from(w.rate === 48000 ? x : resample(x, w.rate, 48000));
    return buffer(at48(w.channels[0]), at48(w.channels[1] || w.channels[0]));
  }
  async bufferOf(l, r) { return buffer(l, r); }
  async addSample(b) {
    const left = Float32Array.from(b.getChannelData(0));
    const right = Float32Array.from(b.numberOfChannels > 1 ? b.getChannelData(1) : b.getChannelData(0));
    this.samples.push({ left, right });
    return this.samples.length;
  }
  async warpRender(_id, l, r, opts) { return renderWith(warpWasm, l, r, opts); }
  async transients(_id, l, r) { return transientsWith(warpWasm, l, r); }
  async stretch(l, r, factor) { return stretchWith(warpWasm, l, r, factor); }
}

// What the page sends a fresh engine for the song `text`. `launch`: then, as session.js
// syncSlots and launch do, each lane's first scene's slot put in its table's first row and
// launched at frame 0 (the songs named slots*; tests/oracle.rs launches the same on its side).
export async function oracle(text, { launch = false } = {}) {
  const engine = new Oracle();
  const song = new Song(engine);
  await song.open(text);
  await song.sync();
  if (launch) {
    const ses = L.sessionOf(song.room);
    const ids = ses.scenes.map((x) => x.id);
    const owners = [...song.tracks(), ...L.returnsOf(song.room)];
    const lanes = Object.keys(ses.slots).map(Number).sort((a, b) => a - b);
    for (const lane of lanes) {
      const slot = ses.slots[lane]?.[ids[0]];
      const t = owners.find((o) => o.lane === lane);
      if (!slot || !t || t.group || !L.fitsTrack(t, slot)) continue;
      const c = await song.sessionClip(slot, { lane });
      if (c) engine.slot(lane, 0, c, slotInfo(slot, ids));
    }
    for (const lane of lanes) if (ses.slots[lane]?.[ids[0]]) engine.launchSlot(lane, 0, 0);
  }
  return { messages: engine.messages, samples: engine.samples };
}

function samplesBin(list) {
  const size = 4 + list.reduce((n, s) => n + 8 + 8 * s.left.length, 0);
  const buf = Buffer.alloc(size);
  let at = buf.writeUInt32LE(list.length, 0);
  list.forEach((s, i) => {
    at = buf.writeUInt32LE(i + 1, at);
    at = buf.writeUInt32LE(s.left.length, at);
    for (const ch of [s.left, s.right]) for (const x of ch) at = buf.writeFloatLE(x, at);
  });
  return buf;
}

async function main() {
  const [out, ...files] = process.argv.slice(2);
  if (!out) {
    console.error('usage: node scripts/bridge-oracle.mjs <out dir> [song files...]');
    process.exit(2);
  }
  const songs = [];
  if (files.length) {
    for (const f of files) songs.push([basename(f).replace(/\.[^.]+$/, ''), readFileSync(f, 'utf8')]);
  } else {
    songs.push(['demo', readFileSync(join(root, 'core/samples/demo.briktion'), 'utf8')]);
    for (const t of TEMPLATES) if (t.build) songs.push([`template-${t.id}`, buildTemplate(t.id, 1700000000000)]);
    songs.push(...(await extraSongs(Oracle)));
  }
  for (const [name, text] of songs) {
    const { messages, samples } = await oracle(text, { launch: name.startsWith('slots') });
    const d = join(out, name);
    mkdirSync(d, { recursive: true });
    writeFileSync(join(d, 'song.ripple'), text);
    writeFileSync(join(d, 'messages.json'), JSON.stringify(messages));
    writeFileSync(join(d, 'samples.bin'), samplesBin(samples));
    console.log(`${name}: ${messages.length} messages, ${samples.length} samples`);
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
