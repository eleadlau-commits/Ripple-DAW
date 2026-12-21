// The page's FLAC encoder (app/web/lite/flac.js) over raw samples, for ripple-bridge's test
// that its port writes the same bytes: node scripts/flac-of.mjs <in.bin> <out.flac> <bits>.
// in.bin: [frames u32] then left i32s, right i32s.
import { readFileSync, writeFileSync } from 'node:fs';
import { flacEncode } from '../app/web/lite/flac.js';

const [input, output, bits] = process.argv.slice(2);
const b = readFileSync(input);
const n = b.readUInt32LE(0);
const ch = (k) => Int32Array.from({ length: n }, (_, i) => b.readInt32LE(4 + 4 * (k * n + i)));
writeFileSync(output, flacEncode(ch(0), ch(1), Number(bits)));
