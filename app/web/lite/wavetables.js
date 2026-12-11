// The Wavetable synth's tables on the page: reading a wavetable WAV as it was written (no
// resampling: its cycles of 2048 samples must stay 2048 long), and small pictures of every
// table's frames for the device's display. The engine makes the band-limited tables itself
// (ripple_engine::wavetable). node --test app/web/lite/wavetables.test.mjs

export const CYCLE = 2048; // samples per frame, the size wavetable WAVs use
export const MAX_FRAMES = 64; // the engine keeps at most this many (wavetable::MAX_FRAMES)

// A WAV file's audio as written: { rate, channels: [Float32Array, ...] }, or null if it isn't a
// WAV this reads (PCM 8/16/24/32 bit, or 32/64-bit float; WAVE_FORMAT_EXTENSIBLE too).
export function parseWav(bytes) {
  const b = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  if (b.length < 12) return null;
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const tag = (at) => String.fromCharCode(b[at], b[at + 1], b[at + 2], b[at + 3]);
  if (tag(0) !== 'RIFF' || tag(8) !== 'WAVE') return null;
  let fmt = null;
  let at = 12;
  while (at + 8 <= b.length) {
    const id = tag(at), size = v.getUint32(at + 4, true), body = at + 8;
    if (id === 'fmt ' && size >= 16) {
      let format = v.getUint16(body, true);
      if (format === 0xfffe && size >= 26) format = v.getUint16(body + 24, true); // extensible
      fmt = { format, channels: v.getUint16(body + 2, true), rate: v.getUint32(body + 4, true), bits: v.getUint16(body + 14, true) };
    } else if (id === 'data' && fmt) {
      const { format, channels, bits } = fmt;
      const bytesPer = bits / 8;
      if (!channels || ![8, 16, 24, 32, 64].includes(bits) || (format !== 1 && format !== 3)) return null;
      const end = Math.min(b.length, body + size);
      const frames = Math.floor((end - body) / (bytesPer * channels));
      const out = Array.from({ length: channels }, () => new Float32Array(frames));
      for (let i = 0; i < frames; i++) {
        for (let c = 0; c < channels; c++) {
          const p = body + (i * channels + c) * bytesPer;
          let x;
          if (format === 3) x = bits === 64 ? v.getFloat64(p, true) : v.getFloat32(p, true);
          else if (bits === 8) x = (b[p] - 128) / 128;
          else if (bits === 16) x = v.getInt16(p, true) / 32768;
          else if (bits === 24) x = ((b[p] | (b[p + 1] << 8) | (b[p + 2] << 16)) << 8 >> 8) / 8388608;
          else x = v.getInt32(p, true) / 2147483648;
          out[c][i] = x;
        }
      }
      return { rate: fmt.rate, channels: out };
    }
    at = body + size + (size & 1);
  }
  return null;
}

// How many frames a table of `samples` samples has, as the engine counts them.
export const framesIn = (samples) => Math.min(MAX_FRAMES, Math.max(1, Math.floor(samples / CYCLE)));

// One frame of a user table's samples (mono), `points` long, for the display.
export function userFrame(data, frame, points = 128) {
  const n = Math.floor(data.length / CYCLE);
  const out = new Float32Array(points);
  if (n < 1) {
    for (let i = 0; i < points; i++) out[i] = data.length ? data[Math.floor((i / points) * data.length)] : 0;
    return out;
  }
  const f = n > MAX_FRAMES ? Math.round((frame * (n - 1)) / (MAX_FRAMES - 1)) : frame;
  const base = Math.min(n - 1, f) * CYCLE;
  for (let i = 0; i < points; i++) out[i] = data[base + Math.floor((i / points) * CYCLE)];
  return out;
}

const TAU = Math.PI * 2;
// A built-in table's shape for the display: frame position x (0..1 across the table) at phase
// t (0..1). The same shapes the engine makes (wavetable.rs Wavetable::builtin), drawn plainly.
const SHAPES = {
  basic: (x, t) => {
    const f = x * 3, i = Math.min(2, Math.floor(f)), k = f - i;
    const s = [Math.sin(TAU * t), 1 - 4 * Math.abs(((t + 0.75) % 1) - 0.5), 2 * ((t + 0.5) % 1) - 1, t < 0.5 ? 1 : -1];
    return s[i] + (s[i + 1] - s[i]) * k;
  },
  pwm: (x, t) => (t < 0.5 - 0.45 * x ? 1 : -1),
  formant: (x, t) => {
    const vowels = [[800, 1150], [400, 1600], [270, 2300], [450, 800], [325, 700]];
    const f = x * 4, i = Math.min(3, Math.floor(f)), k = f - i;
    const f1 = vowels[i][0] + (vowels[i + 1][0] - vowels[i][0]) * k, f2 = vowels[i][1] + (vowels[i + 1][1] - vowels[i][1]) * k;
    let y = 0;
    for (let h = 1; h <= 40; h++) {
      const hz = 110 * h, peak = (c, w) => 1 / (1 + ((hz - c) / w) ** 2);
      y += ((peak(f1, 90) + 0.7 * peak(f2, 120) + 0.02) / h) * Math.sin(TAU * h * t);
    }
    return y * 1.6;
  },
  harmonics: (x, t) => {
    const top = Math.round(2 ** ((x * 23) / 3));
    let y = 0;
    for (let h = 1; h <= Math.min(top, 64); h++) y += Math.sin(TAU * h * t) / h;
    return y * 0.6;
  },
  sync: (x, t) => { const p = t * 2 ** (4 * x); return 2 * (p - Math.floor(p)) - 1; },
  fold: (x, t) => Math.sin((1 + 7 * x) * Math.sin(TAU * t) * Math.PI / 2),
};
export const BUILTIN_FRAMES = { basic: 4, pwm: 16, formant: 16, harmonics: 24, sync: 16, fold: 16 };

// Frames already worked out (the display draws the same back rows on every move of a knob,
// and some shapes sum dozens of harmonics a point): shared, so callers must not change them.
const made = new Map();
const MADE_MOST = 512;

// One frame of a built-in table at position `pos` (0..1), `points` long, peak 1. The same
// array comes back for the same arguments (read it, don't write it).
export function builtinFrame(name, pos, points = 128) {
  const key = `${name}|${pos}|${points}`;
  const had = made.get(key);
  if (had) return had;
  const out = makeFrame(name, pos, points);
  if (made.size >= MADE_MOST) made.delete(made.keys().next().value);
  made.set(key, out);
  return out;
}

function makeFrame(name, pos, points) {
  const f = SHAPES[name] || SHAPES.basic;
  const out = new Float32Array(points);
  let peak = 0;
  for (let i = 0; i < points; i++) { out[i] = f(pos, i / points); peak = Math.max(peak, Math.abs(out[i])); }
  if (peak > 0) for (let i = 0; i < points; i++) out[i] /= peak;
  return out;
}
