// A FLAC encoder for exports: 48 kHz stereo, 16 or 24 bit. Fixed linear predictors (orders 0 to
// 4), the best of the four stereo decorrelations per frame, Rice-coded residuals with a searched
// partition order. Not the smallest files FLAC can make, but lossless, fast and dependency-free.
//
// flacEncode(left, right, bits) → Uint8Array, where left and right are Int32Arrays of samples
// already quantised to `bits` (see quantise()).

const BLOCK = 4096;

class Bits {
  constructor(size = 1 << 16) {
    this.buf = new Uint8Array(size);
    this.pos = 0; // bytes written
    this.acc = 0; // pending bits (fewer than 8 between calls)
    this.n = 0;
  }
  ensure(more) {
    if (this.pos + more < this.buf.length) return;
    const b = new Uint8Array(Math.max(this.buf.length * 2, this.pos + more + 1024));
    b.set(this.buf.subarray(0, this.pos));
    this.buf = b;
  }
  // Writes the low `n` bits of `v`, most significant first.
  put(v, n) {
    if (n > 24) {
      this.put(Math.floor(v / 16777216) & ((1 << (n - 24)) - 1), n - 24);
      v %= 16777216;
      n = 24;
    }
    // Fewer than 8 bits pending plus at most 24 new ones: fits a 31-bit integer.
    let acc = (this.acc << n) | (v & ((1 << n) - 1));
    let k = this.n + n;
    if (this.pos + 4 >= this.buf.length) this.ensure(4);
    const buf = this.buf;
    while (k >= 8) {
      k -= 8;
      buf[this.pos++] = (acc >>> k) & 0xff;
    }
    this.acc = acc & ((1 << k) - 1);
    this.n = k;
  }
  // A signed value in `n` bits, two's complement.
  signed(v, n) { this.put(v < 0 ? v + 2 ** n : v, n); }
  // q zeros, then a one.
  unary(q) {
    while (q >= 24) { this.put(0, 24); q -= 24; }
    this.put(1, q + 1);
  }
  align() { if (this.n) this.put(0, 8 - this.n); }
  bytes() { return this.buf.subarray(0, this.pos); }
}

const CRC8 = new Uint8Array(256);
const CRC16 = new Uint16Array(256);
for (let i = 0; i < 256; i++) {
  let c = i;
  for (let k = 0; k < 8; k++) c = c & 0x80 ? ((c << 1) ^ 0x07) & 0xff : (c << 1) & 0xff;
  CRC8[i] = c;
  let d = i << 8;
  for (let k = 0; k < 8; k++) d = d & 0x8000 ? ((d << 1) ^ 0x8005) & 0xffff : (d << 1) & 0xffff;
  CRC16[i] = d;
}
const crc8 = (b, a, z) => { let c = 0; for (let i = a; i < z; i++) c = CRC8[c ^ b[i]]; return c; };
const crc16 = (b, a, z) => { let c = 0; for (let i = a; i < z; i++) c = ((c << 8) ^ CRC16[(c >> 8) ^ b[i]]) & 0xffff; return c; };

// Float samples (-1..1) to integers of `bits`, with triangular dither so quiet passages don't
// pick up distortion from rounding.
export function quantise(x, bits, dither = true) {
  const scale = 2 ** (bits - 1);
  const lo = -scale, hi = scale - 1;
  const out = new Int32Array(x.length);
  for (let i = 0; i < x.length; i++) {
    const d = dither ? Math.random() - Math.random() : 0;
    out[i] = Math.max(lo, Math.min(hi, Math.round(x[i] * scale + d)));
  }
  return out;
}

// The residual of a fixed predictor of `order` over x[0..n).
function residual(x, n, order, out) {
  for (let i = order; i < n; i++) {
    switch (order) {
      case 0: out[i] = x[i]; break;
      case 1: out[i] = x[i] - x[i - 1]; break;
      case 2: out[i] = x[i] - 2 * x[i - 1] + x[i - 2]; break;
      case 3: out[i] = x[i] - 3 * x[i - 1] + 3 * x[i - 2] - x[i - 3]; break;
      default: out[i] = x[i] - 4 * x[i - 1] + 6 * x[i - 2] - 4 * x[i - 3] + x[i - 4];
    }
  }
}

const zig = (r) => (r >= 0 ? 2 * r : -2 * r - 1);

// Rice parameter and estimated bits for `count` values summing to `sum`.
function rice(sum, count) {
  if (!count) return { k: 0, bits: 0 };
  const mean = sum / count;
  const k = mean >= 2 ? Math.min(30, Math.floor(Math.log2(mean))) : 0;
  return { k, bits: count * (k + 1) + Math.floor(sum / 2 ** k) };
}

// The cheapest partition order and Rice parameters for zigzagged residuals u[order..n).
function plan(u, n, order) {
  // Sums over the finest partitions, merged pairwise for coarser orders.
  let maxP = 0;
  while (maxP < 8 && n % (1 << (maxP + 1)) === 0 && n >> (maxP + 1) > order) maxP++;
  let sums = new Float64Array(1 << maxP);
  const size = n >> maxP;
  for (let j = 0; j < sums.length; j++) {
    let t = 0;
    for (let i = j === 0 ? order : j * size; i < (j + 1) * size; i++) t += u[i];
    sums[j] = t;
  }
  let best = null;
  for (let p = maxP; p >= 0; p--) {
    const parts = 1 << p, sz = n >> p;
    let bits = 0;
    const ks = new Array(parts);
    for (let j = 0; j < parts; j++) {
      const r = rice(sums[j], sz - (j === 0 ? order : 0));
      ks[j] = r.k;
      bits += 5 + r.bits;
    }
    if (!best || bits < best.bits) best = { p, ks, bits };
    if (p) {
      const next = new Float64Array(parts >> 1);
      for (let j = 0; j < next.length; j++) next[j] = sums[2 * j] + sums[2 * j + 1];
      sums = next;
    }
  }
  return best;
}

// Chooses and writes one channel's subframe. `bps` is this channel's sample size.
function subframe(w, x, n, bps, scratch) {
  let constant = true;
  for (let i = 1; i < n && constant; i++) constant = x[i] === x[0];
  if (constant) {
    w.put(0, 1); w.put(0, 6); w.put(0, 1);
    w.signed(x[0], bps);
    return;
  }
  // The predictor order with the smallest residual.
  const r = scratch.r, u = scratch.u;
  let order = 0, bestSum = Infinity;
  for (let o = 0; o <= Math.min(4, n - 1); o++) {
    residual(x, n, o, r);
    let t = 0;
    for (let i = o; i < n; i++) t += Math.abs(r[i]);
    if (t < bestSum) { bestSum = t; order = o; }
  }
  residual(x, n, order, r);
  for (let i = order; i < n; i++) u[i] = zig(r[i]);
  const pl = plan(u, n, order);
  if (!pl || order * bps + 6 + pl.bits >= n * bps) {
    w.put(0, 1); w.put(1, 6); w.put(0, 1);
    for (let i = 0; i < n; i++) w.signed(x[i], bps);
    return;
  }
  w.put(0, 1); w.put(8 + order, 6); w.put(0, 1); // SUBFRAME_FIXED
  for (let i = 0; i < order; i++) w.signed(x[i], bps);
  w.put(1, 2); // RICE2: 5-bit parameters
  w.put(pl.p, 4);
  const parts = 1 << pl.p, size = n / parts;
  w.ensure(size * 8);
  for (let j = 0; j < parts; j++) {
    const k = pl.ks[j], div = 2 ** k;
    w.put(k, 5);
    for (let i = j === 0 ? order : j * size; i < (j + 1) * size; i++) {
      const q = Math.floor(u[i] / div);
      if (q < 24 - k) w.put(div + (u[i] - q * div), q + 1 + k); // q zeros, a one, then k bits
      else {
        w.unary(q);
        if (k) w.put(u[i] - q * div, k);
      }
    }
  }
}

function utf8Number(w, v) {
  if (v < 0x80) return w.put(v, 8);
  const bytes = [];
  let lead = 0xc0, max = 0x1f;
  while (v > max) {
    bytes.unshift(0x80 | (v & 0x3f));
    v = Math.floor(v / 64);
    lead = (lead >> 1) | 0x80;
    max >>= 1;
  }
  w.put(lead | v, 8);
  for (const b of bytes) w.put(b, 8);
}

// Rough cost of a channel, to pick the stereo decorrelation: sum of order-2 residuals.
function roughCost(x, n) {
  let s = 0;
  for (let i = 2; i < n; i++) s += Math.abs(x[i] - 2 * x[i - 1] + x[i - 2]);
  return s;
}

export function flacEncode(left, right, bits) {
  const total = left.length;
  const w = new Bits(Math.max(1 << 16, total * 2));
  w.put(0x664c6143, 32); // "fLaC"
  // STREAMINFO, the last metadata block.
  w.put(1, 1); w.put(0, 7); w.put(34, 24);
  w.put(BLOCK, 16); w.put(BLOCK, 16);
  w.put(0, 24); w.put(0, 24); // frame sizes unknown
  w.put(48000, 20); w.put(1, 3); w.put(bits - 1, 5);
  w.put(Math.floor(total / 2 ** 32), 4); w.put(total % 2 ** 32, 32);
  for (let i = 0; i < 16; i++) w.put(0, 8); // MD5 not computed

  const L = new Int32Array(BLOCK), R = new Int32Array(BLOCK), M = new Int32Array(BLOCK), S = new Int32Array(BLOCK);
  const scratch = { r: new Float64Array(BLOCK), u: new Float64Array(BLOCK) };
  for (let f = 0, start = 0; start < total; f++, start += BLOCK) {
    const n = Math.min(BLOCK, total - start);
    for (let i = 0; i < n; i++) {
      L[i] = left[start + i];
      R[i] = right[start + i];
      S[i] = L[i] - R[i];
      M[i] = (L[i] + R[i]) >> 1;
    }
    const cl = roughCost(L, n), cr = roughCost(R, n), cs = roughCost(S, n), cm = roughCost(M, n);
    const options = [[cl + cr, 1, [L, bits], [R, bits]], [cl + cs, 8, [L, bits], [S, bits + 1]], [cs + cr, 9, [S, bits + 1], [R, bits]], [cm + cs, 10, [M, bits], [S, bits + 1]]];
    options.sort((a, b) => a[0] - b[0]);
    const [, assign, a, b] = options[0];

    w.align();
    const head = w.pos;
    w.put(0xfff8, 16);
    w.put(n === BLOCK ? 12 : 7, 4); // 4096, or 16-bit size at the end of the header
    w.put(10, 4); // 48 kHz
    w.put(assign === 1 ? 1 : assign, 4);
    w.put(bits === 16 ? 4 : 6, 3);
    w.put(0, 1);
    utf8Number(w, f);
    if (n !== BLOCK) w.put(n - 1, 16);
    w.put(crc8(w.buf, head, w.pos), 8);
    subframe(w, a[0], n, a[1], scratch);
    subframe(w, b[0], n, b[1], scratch);
    w.align();
    w.put(crc16(w.buf, head, w.pos), 16);
  }
  return w.bytes().slice();
}
