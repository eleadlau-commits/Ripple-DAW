// Pure Data in the browser: the bridge between Ripple's engine (ripple_wasm.wasm) and libpd
// built as a module of its own (ripple_pd.wasm, scripts/build-pd-wasm.sh: Pd vanilla and
// libpd, BSD-3).
//
// The engine's patch devices (ripple-pd) call Pd through imports named as the desktop's C
// functions (rpd_init, rpd_tick, ...: engine/crates/ripple-pd/csrc/ripple_pd.h). Each module
// has a memory of its own, so the bridge forwards every call and copies what its pointers point
// at: a patch's text and names into Pd's memory when a patch loads (control side), and on the
// audio side a tick's 128 samples in and out, and the MIDI a patch sends. Those copies are plain
// loops over views made once (again only when a memory grows), so a tick makes no garbage.
//
// Until a module is loaded the imports answer "no Pd" (rpd_init 0, rpd_new 0): the engine then
// loads no patch, and its devices pass their sound through. The page loads the module when a
// song first needs a patch (engine.js sendPatches); every engine made for an export gets its own
// (render.js).

// The engine's imports with no Pd behind them.
export const PD_NONE = {
  rpd_init: () => 0, rpd_new: () => 0, rpd_open: () => 0, rpd_close: () => {}, rpd_symbol: () => 0,
  rpd_clear_log: () => {}, rpd_log_take: () => 0, rpd_tick: () => {}, rpd_float: () => 0,
  rpd_midi_in: () => {}, rpd_midi_out: () => 0, rpd_allocations: () => 0, rpd_defer_frees: () => {},
  rpd_free_deferred: () => {},
};

const BLOCK = 64;
const EVENTS = 256; // ripple_pd.h RPD_EVENTS
const LOG = 2048; // RPD_LOG

// WASI, as far as Pd needs it here: what it writes to stdout or stderr is dropped (patches print
// through their console instead), its clock is the page's, and it has no files or environment.
function wasi(memory) {
  const dv = () => new DataView(memory().buffer);
  const ENOSYS = 52, EBADF = 8;
  const now = globalThis.performance?.now ? () => globalThis.performance.now() : () => Date.now();
  const calls = {
    fd_write(fd, iov, n, out) {
      const d = dv();
      let total = 0;
      for (let i = 0; i < n; i++) total += d.getUint32(iov + 8 * i + 4, true);
      d.setUint32(out, total, true);
      return 0;
    },
    clock_time_get(_id, _precision, out) { dv().setBigUint64(out, BigInt(Math.round(now() * 1e6)), true); return 0; },
    environ_sizes_get(count, size) { const d = dv(); d.setUint32(count, 0, true); d.setUint32(size, 0, true); return 0; },
    environ_get: () => 0,
    args_sizes_get(count, size) { const d = dv(); d.setUint32(count, 0, true); d.setUint32(size, 0, true); return 0; },
    args_get: () => 0,
    fd_prestat_get: () => EBADF,
    fd_close: () => 0,
    proc_exit(code) { throw new Error(`Pd exited (${code})`); },
  };
  return new Proxy(calls, { get: (o, k) => o[k] || (() => ENOSYS) });
}

// Compiled modules by their bytes, so each engine an export makes doesn't compile Pd again.
const compiled = new WeakMap();
export function pdModule(x) {
  if (x instanceof WebAssembly.Module) return x;
  const key = x instanceof ArrayBuffer ? x : x.buffer;
  if (!compiled.has(key)) compiled.set(key, new WebAssembly.Module(x));
  return compiled.get(key);
}

export class PdBridge {
  constructor() {
    this.pd = null; // ripple_pd.wasm's exports, once loaded
    this.engine = null; // ripple_wasm.wasm's exports (attach)
    this.views = null;
  }

  // The engine whose memory the pointers it passes point into.
  attach(engine) { this.engine = engine; }

  // Loads Pd (bytes, or a compiled module): true when it runs. Before the engine sets it up
  // (its first rpd_init, from rl_pd_ready).
  load(x) {
    if (this.pd) return true;
    const inst = new WebAssembly.Instance(pdModule(x), { wasi_snapshot_preview1: wasi(() => inst.exports.memory) });
    const pd = inst.exports;
    pd._initialize?.();
    // Room in Pd's memory for a tick (in and out), the MIDI it sends and its log.
    this.inPtr = pd.malloc(2 * BLOCK * 4);
    this.outPtr = pd.malloc(2 * BLOCK * 4);
    this.evPtr = pd.malloc(EVENTS * 16);
    this.logPtr = pd.malloc(LOG);
    this.pd = pd;
    return true;
  }

  get loaded() { return !!this.pd; }

  // Views over both memories, made again only when one has grown.
  v() {
    const a = this.engine.memory.buffer, b = this.pd.memory.buffer;
    let v = this.views;
    if (!v || v.a !== a || v.b !== b) {
      v = this.views = { a, b, ef: new Float32Array(a), ei: new Int32Array(a), eu: new Uint8Array(a), pf: new Float32Array(b), pi: new Int32Array(b), pu: new Uint8Array(b) };
    }
    return v;
  }

  // Copies `n` bytes at `ptr` in the engine's memory into Pd's (NUL-terminated); Pd's pointer
  // (control side: allocates there).
  bytesIn(ptr, n) {
    const p = this.pd.malloc(n + 1);
    const v = this.v();
    v.pu.set(v.eu.subarray(ptr, ptr + n), p);
    v.pu[p + n] = 0;
    return p;
  }
  // A NUL-terminated string at `ptr` in the engine's memory, into Pd's.
  cstrIn(ptr) {
    const { eu } = this.v();
    let n = 0;
    while (eu[ptr + n]) n++;
    return this.bytesIn(ptr, n);
  }

  // The engine's imports, forwarded to Pd (or answering "no Pd" while it isn't loaded).
  imports() {
    const b = this;
    const pd = () => b.pd;
    return {
      rpd_init: () => (pd() ? pd().rpd_init() : 0),
      rpd_new: () => (pd() ? pd().rpd_new() : 0),
      rpd_open(x, text, len, name, dir) {
        if (!pd()) return 0;
        const t = b.bytesIn(text, len), n = b.cstrIn(name), d = b.cstrIn(dir);
        const canvas = pd().rpd_open(x, t, len, n, d);
        pd().free(t); pd().free(n); pd().free(d);
        return canvas;
      },
      rpd_close: (x, canvas) => { if (pd()) pd().rpd_close(x, canvas); },
      rpd_symbol(x, name) {
        if (!pd()) return 0;
        const n = b.cstrIn(name);
        const s = pd().rpd_symbol(x, n);
        pd().free(n);
        return s;
      },
      rpd_clear_log: (x) => { if (pd()) pd().rpd_clear_log(x); },
      rpd_log_take(x, buf, max) {
        if (!pd()) return 0;
        const n = pd().rpd_log_take(x, b.logPtr, Math.min(max, LOG));
        if (n) {
          const { eu, pu } = b.v();
          for (let i = 0; i < n; i++) eu[buf + i] = pu[b.logPtr + i];
        }
        return n;
      },
      // A tick: 128 samples in, Pd's tick, 128 out (audio side: no garbage).
      rpd_tick(x, input, output) {
        if (!pd()) return;
        let v = b.v();
        const ei = input >> 2, pi = b.inPtr >> 2;
        for (let i = 0; i < 2 * BLOCK; i++) v.pf[pi + i] = v.ef[ei + i];
        pd().rpd_tick(x, b.inPtr, b.outPtr);
        v = b.v(); // Pd allocates nothing in a tick, but if a patch made it grow, see it
        const eo = output >> 2, po = b.outPtr >> 2;
        for (let i = 0; i < 2 * BLOCK; i++) v.ef[eo + i] = v.pf[po + i];
      },
      rpd_float: (x, sym, value) => (pd() ? pd().rpd_float(x, sym, value) : 0),
      rpd_midi_in: (x, kind, channel, a, c) => { if (pd()) pd().rpd_midi_in(x, kind, channel, a, c); },
      rpd_midi_out(x, out, max) {
        if (!pd()) return 0;
        const n = pd().rpd_midi_out(x, b.evPtr, Math.min(max, EVENTS));
        if (n > 0) {
          const v = b.v();
          const eo = out >> 2, po = b.evPtr >> 2;
          for (let i = 0; i < 4 * n; i++) v.ei[eo + i] = v.pi[po + i];
        }
        return n;
      },
      rpd_allocations: () => (pd() ? pd().rpd_allocations() : 0),
      rpd_defer_frees: (on) => { if (pd()) pd().rpd_defer_frees(on); },
      rpd_free_deferred: () => { if (pd()) pd().rpd_free_deferred(); },
    };
  }
}

// ---- The engine's side, for the worklet and offline renders ----

// UTF-8 by hand: an AudioWorklet has no TextEncoder or TextDecoder.
export const utf8 = {
  encode(text) {
    const out = [];
    for (const ch of text) {
      const c = ch.codePointAt(0);
      if (c < 0x80) out.push(c);
      else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
      else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
      else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    }
    return Uint8Array.from(out);
  },
  decode(bytes) {
    let s = '';
    for (let i = 0; i < bytes.length;) {
      const b = bytes[i];
      const n = b < 0x80 ? 1 : b < 0xe0 ? 2 : b < 0xf0 ? 3 : 4;
      let c = n === 1 ? b : b & (0xff >> (n + 1));
      for (let k = 1; k < n; k++) c = (c << 6) | (bytes[i + k] & 63);
      s += String.fromCodePoint(c);
      i += n;
    }
    return s;
  },
};

// Hands a patch's text to an engine (ripple-wasm pd.rs rl_pd_text, rl_pd_register).
export function registerPatch(w, text) {
  if (!w.rl_pd_register || typeof text !== 'string' || !text) return;
  const bytes = utf8.encode(text);
  const ptr = w.rl_pd_text(bytes.length);
  new Uint8Array(w.memory.buffer, ptr, bytes.length).set(bytes);
  w.rl_pd_register(bytes.length);
}

// Every loaded patch's console (ripple_pd::console::reports_json): [{ hash, errors, text,
// allocating, dropped }].
export function consoleOf(w) {
  if (!w.rl_pd_console) return [];
  const n = w.rl_pd_console();
  const text = utf8.decode(new Uint8Array(w.memory.buffer, w.rl_pd_console_ptr(), n));
  try { return JSON.parse(text); } catch { return []; }
}

// A patch played through ripple_pd::probe's fixed program (the tests compare it with the
// desktop's): its samples, or null if it didn't load.
export function probe(w, text, ticks) {
  const bytes = utf8.encode(text);
  const at = w.rl_pd_text(bytes.length); // may grow the memory: the view after it
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const ptr = w.rl_pd_probe(bytes.length, ticks);
  return ptr ? new Float32Array(w.memory.buffer, ptr, ticks * 2 * BLOCK).slice() : null;
}
