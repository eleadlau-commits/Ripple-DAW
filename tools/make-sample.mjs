// Writes core/samples/demo.briktion: a small song in the shared format, as Flowstate would save
// it (recordings on lanes under the time scale, one free on the canvas), with tiny generated WAV
// takes. Both apps' tests open it. node tools/make-sample.mjs
import { writeFileSync } from 'node:fs';
import * as M from '../core/model.js';
import { pack, toBase64 } from '../core/bundle.js';

const RATE = 11025; // deliberately not 48 kHz: Lite converts on the way in

function wav(seconds, fn) {
  const n = Math.round(seconds * RATE);
  const buf = Buffer.alloc(44 + n * 2);
  buf.write('RIFF', 0); buf.writeUInt32LE(36 + n * 2, 4); buf.write('WAVE', 8);
  buf.write('fmt ', 12); buf.writeUInt32LE(16, 16); buf.writeUInt16LE(1, 20); buf.writeUInt16LE(1, 22);
  buf.writeUInt32LE(RATE, 24); buf.writeUInt32LE(RATE * 2, 28); buf.writeUInt16LE(2, 32); buf.writeUInt16LE(16, 34);
  buf.write('data', 36); buf.writeUInt32LE(n * 2, 40);
  for (let i = 0; i < n; i++) buf.writeInt16LE(Math.round(Math.max(-1, Math.min(1, fn(i / RATE))) * 32000), 44 + i * 2);
  return new Uint8Array(buf);
}

const beat = 0.5; // 120 bpm
const kick = (t) => { const p = t % beat; return Math.sin(2 * Math.PI * (50 + 120 * Math.exp(-p * 30)) * p) * Math.exp(-p * 12) * 0.9; };
const bass = (t) => Math.sin(2 * Math.PI * [55, 55, 65.4, 49][Math.floor(t / (beat * 2)) % 4] * t) * 0.5 * (1 - (t % beat) / beat * 0.5);
const pad = (t) => [220, 277.2, 329.6].reduce((s, f) => s + Math.sin(2 * Math.PI * f * t), 0) * 0.15 * Math.min(1, t * 2);
const idea = (t) => Math.sin(2 * Math.PI * 440 * t) * Math.exp(-((t * 4) % 1) * 3) * 0.4;

const w = M.emptyWorld();
const room = M.makeRoom(w, { title: 'Demo song', id: 'r-demo' }, 1765238400000);
room.ruler.seconds = 16;
const files = {};
const add = (id, seconds, fn, fields) => {
  files[id] = { mime: 'audio/wav', data: toBase64(wav(seconds, fn)) };
  return M.makeItem(w, room.id, { kind: 'memo', media: id, mime: 'audio/wav', seconds, takeName: 'Take 1', id: `i-${id}`, ...fields }, 1765238400000);
};
add('m-kick', 4, kick, { at: 0, lane: 0, text: 'Kick' });
add('m-bass', 4, bass, { at: 2, lane: 1, text: 'Bass' });
add('m-pad', 4, pad, { at: 4, lane: 2, text: 'Pad' });
add('m-idea', 2, idea, { at: null, text: 'Hook idea', x: 400, y: 120 });

const text = pack({ room, items: w.items, links: [], comments: [] }, files);
writeFileSync(new URL('../core/samples/demo.briktion', import.meta.url), text);
console.log(`core/samples/demo.briktion: ${(text.length / 1024).toFixed(0)} KB`);
