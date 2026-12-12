// What ripple_wasm.wasm imports: the page's clock, in milliseconds, for the CPU meters
// (engine/crates/ripple-wasm/src/cpu.rs). An AudioWorklet may have no `performance`; then the
// coarser Date.now (the meters average it over many blocks). And the calls its patch devices
// make into Pure Data (pd-bridge.js): with `pd` a PdBridge, forwarded to its Pd module; without
// one they answer "no Pd" (patches pass their sound through).
import { PD_NONE } from './pd-bridge.js';

const now = globalThis.performance?.now ? () => globalThis.performance.now() : () => Date.now();
export const wasmEnv = (pd = null) => ({ env: { rl_now: now, ...(pd ? pd.imports() : PD_NONE) } });
export const WASM_ENV = wasmEnv();
