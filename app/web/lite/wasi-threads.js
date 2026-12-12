// What ripple_wasm_threads.wasm (the engine's threads build, M23) imports: its shared memory, the
// page's clock, the few WASI calls Rust's standard library makes (wasi_snapshot_preview1), and
// `wasi.thread-spawn`, which starts one of the engine's worker threads as a Web Worker running
// the same module on the same memory (engine-thread.js). Used on the AudioWorklet's thread, in
// the Web Workers and in the Node tests alike, so it keeps to what all three have. Its patch
// devices' calls into Pure Data (`rpd_*`) go to the AudioWorklet's PdBridge; a worker thread
// has none (answers "no Pd"), and never makes them: the engine runs a song with a patch on the
// AudioWorklet's thread alone.
import { WASM_ENV } from './wasmenv.js';
import { PD_NONE } from './pd-bridge.js';

// The memory the page makes for it: 64 MB to start (the module asks for that much: engine
// .cargo/config.toml), growing up to 2 GB (the module allows 4).
export const INITIAL_PAGES = 1024;
export const MAX_PAGES = 32768;

export function threadsMemory() {
  return new WebAssembly.Memory({ initial: INITIAL_PAGES, maximum: MAX_PAGES, shared: true });
}

// `spawn(startArg)` starts a thread and returns its id (above 0), or a negative number when it
// can't. `pd`: the PdBridge on the AudioWorklet's thread (none on a worker).
export function wasiImports(memory, spawn = () => -1, pd = null) {
  const now = WASM_ENV.env.rl_now;
  const view = () => new DataView(memory.buffer);
  return {
    env: { memory, rl_now: now, ...(pd ? pd.imports() : PD_NONE) },
    wasi: { 'thread-spawn': (arg) => spawn(arg) },
    wasi_snapshot_preview1: {
      // Hash seeds only (Rust's HashMap; the engine keeps its own random numbers).
      random_get(ptr, len) {
        const u = new Uint8Array(memory.buffer, ptr, len);
        for (let i = 0; i < len; i++) u[i] = (Math.random() * 256) | 0;
        return 0;
      },
      environ_sizes_get(count, size) {
        view().setUint32(count, 0, true);
        view().setUint32(size, 0, true);
        return 0;
      },
      environ_get() { return 0; },
      clock_time_get(_id, _precision, out) {
        view().setBigUint64(out, BigInt(Math.round(now() * 1e6)), true);
        return 0;
      },
      // A panic's message (stderr), to the console.
      fd_write(fd, iovs, count, written) {
        const v = view();
        let text = '', total = 0;
        for (let i = 0; i < count; i++) {
          const ptr = v.getUint32(iovs + 8 * i, true), len = v.getUint32(iovs + 8 * i + 4, true);
          // (A copy: TextDecoder takes no view of shared memory.)
          text += new TextDecoder().decode(new Uint8Array(memory.buffer, ptr, len).slice());
          total += len;
        }
        v.setUint32(written, total, true);
        if (text.trim()) (fd === 2 ? console.error : console.log)(`ripple engine: ${text.trimEnd()}`);
        return 0;
      },
      proc_exit(code) { throw new Error(`ripple engine exited (${code})`); },
      sched_yield() { return 0; },
    },
  };
}

// Runs one of the engine's worker threads here (a Web Worker or a Node worker): it returns when
// the engine lets the thread go.
export function startThread({ module, memory, tid, arg }) {
  const instance = new WebAssembly.Instance(module, wasiImports(memory));
  instance.exports.wasi_thread_start(tid, arg);
}
