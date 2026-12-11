// What ripple_wasm.wasm imports: the page's clock, in milliseconds, for the CPU meters
// (engine/crates/ripple-wasm/src/cpu.rs). An AudioWorklet may have no `performance`; then the
// coarser Date.now (the meters average it over many blocks).
const now = globalThis.performance?.now ? () => globalThis.performance.now() : () => Date.now();
export const WASM_ENV = { env: { rl_now: now } };
