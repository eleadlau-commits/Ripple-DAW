// WAV files in the standard setup's project format: 48 kHz, 32-bit float. Recordings are saved
// this way, so a song's audio never loses quality between Lite and Flowstate.

import { RATE } from './engine.js';

// A WAV file (bytes) from one channel (mono) or two.
export function wavFloat32(left, right = null) {
  const channels = right ? 2 : 1;
  const frames = left.length;
  const dataBytes = frames * channels * 4;
  const buf = new ArrayBuffer(44 + dataBytes);
  const v = new DataView(buf);
  const text = (at, s) => { for (let i = 0; i < s.length; i++) v.setUint8(at + i, s.charCodeAt(i)); };
  text(0, 'RIFF');
  v.setUint32(4, 36 + dataBytes, true);
  text(8, 'WAVE');
  text(12, 'fmt ');
  v.setUint32(16, 16, true);
  v.setUint16(20, 3, true); // IEEE float
  v.setUint16(22, channels, true);
  v.setUint32(24, RATE, true);
  v.setUint32(28, RATE * channels * 4, true);
  v.setUint16(32, channels * 4, true);
  v.setUint16(34, 32, true);
  text(36, 'data');
  v.setUint32(40, dataBytes, true);
  const out = new Float32Array(buf, 44);
  if (right) for (let i = 0; i < frames; i++) { out[2 * i] = left[i]; out[2 * i + 1] = right[i]; }
  else out.set(left);
  return new Uint8Array(buf);
}

// Whether two channels hold the same audio (a mono input recorded to both sides).
export function same(a, b) {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}
