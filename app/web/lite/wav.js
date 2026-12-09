// WAV files in the standard setup's project format: 48 kHz, 32-bit float. Recordings are saved
// this way, so a song's audio never loses quality between Lite and Flowstate.

const RATE = 48000; // the standard rate (engine.js's RATE; not imported so workers can use this file)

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

// A WAV file of whole-number samples (16 or 24 bit) from Int32Arrays already quantised to `bits`.
export function wavPcm(left, right, bits) {
  const bytes = bits / 8, frames = left.length, dataBytes = frames * 2 * bytes;
  const buf = new ArrayBuffer(44 + dataBytes);
  const v = new DataView(buf);
  const text = (at, s) => { for (let i = 0; i < s.length; i++) v.setUint8(at + i, s.charCodeAt(i)); };
  text(0, 'RIFF'); v.setUint32(4, 36 + dataBytes, true); text(8, 'WAVE');
  text(12, 'fmt '); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 2, true);
  v.setUint32(24, RATE, true); v.setUint32(28, RATE * 2 * bytes, true); v.setUint16(32, 2 * bytes, true); v.setUint16(34, bits, true);
  text(36, 'data'); v.setUint32(40, dataBytes, true);
  let o = 44;
  for (let i = 0; i < frames; i++) {
    for (const x of [left[i], right[i]]) {
      if (bits === 16) { v.setInt16(o, x, true); o += 2; }
      else { v.setUint8(o, x & 0xff); v.setUint8(o + 1, (x >> 8) & 0xff); v.setUint8(o + 2, (x >> 16) & 0xff); o += 3; }
    }
  }
  return new Uint8Array(buf);
}
