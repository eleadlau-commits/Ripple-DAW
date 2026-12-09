// node --test app/web/lite/flac.test.mjs. Decodes with ffmpeg when it's installed (CI has it).
import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { writeFileSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { flacEncode, quantise } from './flac.js';

const hasFfmpeg = (() => { try { execFileSync('ffmpeg', ['-version'], { stdio: 'ignore' }); return true; } catch { return false; } })();

function signal(n) {
  const l = new Float32Array(n), r = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    l[i] = 0.5 * Math.sin(i * 0.01) + 0.1 * Math.sin(i * 0.37) + (i > n / 2 ? 0.05 * (Math.random() - 0.5) : 0);
    r[i] = 0.4 * Math.sin(i * 0.011);
  }
  for (let i = 1000; i < 6000; i++) { l[i] = 0; r[i] = 0; } // a silent stretch: constant subframes
  return [l, r];
}

function decode(bytes, bits) {
  const dir = mkdtempSync(join(tmpdir(), 'flac-'));
  try {
    writeFileSync(join(dir, 'a.flac'), bytes);
    const fmt = bits === 16 ? 's16le' : 's32le';
    const raw = execFileSync('ffmpeg', ['-v', 'error', '-i', join(dir, 'a.flac'), '-f', fmt, '-'], { maxBuffer: 1 << 28 });
    const v = bits === 16 ? new Int16Array(raw.buffer, raw.byteOffset, raw.length / 2) : new Int32Array(raw.buffer, raw.byteOffset, raw.length / 4);
    const shift = bits === 16 ? 1 : 2 ** 8; // ffmpeg widens 24-bit to the top of 32
    const l = [], r = [];
    for (let i = 0; i < v.length; i += 2) { l.push(v[i] / shift); r.push(v[i + 1] / shift); }
    return [l, r];
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

for (const bits of [16, 24]) {
  test(`${bits}-bit FLAC decodes to exactly the samples given`, { skip: !hasFfmpeg && 'no ffmpeg' }, () => {
    const n = 4096 * 3 + 1234; // a short last block too
    const [lf, rf] = signal(n);
    const l = quantise(lf, bits), r = quantise(rf, bits);
    const bytes = flacEncode(l, r, bits);
    assert.ok(bytes.length < n * 2 * (bits / 8) * 0.8, `compressed (${bytes.length} bytes)`);
    const [dl, dr] = decode(bytes, bits);
    assert.equal(dl.length, n);
    for (let i = 0; i < n; i++) {
      if (dl[i] !== l[i] || dr[i] !== r[i]) assert.fail(`sample ${i}: ${dl[i]},${dr[i]} vs ${l[i]},${r[i]}`);
    }
  });
}

test('the stream starts with fLaC and a STREAMINFO for 48 kHz stereo', () => {
  const b = flacEncode(new Int32Array(10), new Int32Array(10), 16);
  assert.equal(String.fromCharCode(...b.slice(0, 4)), 'fLaC');
  assert.equal(b[4], 0x80, 'last metadata block, STREAMINFO');
  // sample rate (20 bits) | channels-1 (3) | bps-1 (5): bytes 18..20
  const v = (b[18] << 16) | (b[19] << 8) | b[20];
  assert.equal(v >> 4, 48000);
  assert.equal((v >> 1) & 7, 1);
});

test('quantise rounds, clips and dithers by at most one step', () => {
  const q = quantise(new Float32Array([0, 0.5, 2, -2]), 16, false);
  assert.deepEqual([...q], [0, 16384, 32767, -32768]);
  const d = quantise(new Float32Array(1000).fill(0.25), 16);
  assert.ok(d.every((x) => Math.abs(x - 8192) <= 1));
});
