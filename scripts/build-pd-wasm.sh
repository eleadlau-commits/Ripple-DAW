#!/usr/bin/env bash
# Builds libpd for the browser: Pd vanilla and libpd's wrapper (BSD-3, vendored in
# engine/crates/ripple-pd/vendor) and Ripple's shim (ripple-pd/csrc) as app/web/ripple_pd.wasm,
# a WebAssembly module of its own that the page loads when a song first needs a patch
# (app/web/lite/pd-bridge.js). The same sources and settings as the desktop's build
# (ripple-pd/build.rs: PDINSTANCE, PDTHREADS), for wasm32-wasi; csrc/wasm/ stands in for what
# WASI lacks (threads, sockets, signals), none of which a patch's sound needs.
#
# Needs clang and wasm-ld (LLVM 15 or later), wasi-libc and compiler-rt's wasm32 builtins:
# on Ubuntu `apt-get install clang lld wasi-libc libclang-rt-18-dev-wasm32` (WASI_SYSROOT
# and WASM_BUILTINS point elsewhere, e.g. into a wasi-sdk). Without them it says so and stops
# with status 2: the browser's patch devices then pass their sound through.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
pd="$here/engine/crates/ripple-pd"
v="$pd/vendor/libpd"
out="$here/app/web/ripple_pd.wasm"
CC="${CC_WASM:-clang}"
LD="${WASM_LD:-wasm-ld}"
sys="${WASI_SYSROOT:-/usr}"
inc="$sys/include/wasm32-wasi"
[ -d "$inc" ] || inc="$sys/include" # a wasi-sdk's sysroot
lib="$sys/lib/wasm32-wasi"
builtins="${WASM_BUILTINS:-$("$CC" -print-resource-dir 2>/dev/null)/lib/wasi/libclang_rt.builtins-wasm32.a}"
for need in "$inc/stdio.h" "$lib/libc.a" "$builtins"; do
  if [ ! -e "$need" ]; then
    echo "build-pd-wasm: $need is missing (install wasi-libc and libclang-rt-dev-wasm32): ripple_pd.wasm not built" >&2
    exit 2
  fi
done
command -v "$LD" >/dev/null || { echo "build-pd-wasm: $LD not found: ripple_pd.wasm not built" >&2; exit 2; }

obj="$here/engine/target/pd-wasm"
mkdir -p "$obj"
flags=(--target=wasm32-wasi -nostdlibinc -isystem "$inc" -O2 -w -fno-strict-aliasing
  -I"$pd/csrc/wasm" -include "$pd/csrc/wasm/ripple_wasi.h" -I"$pd/csrc" -I"$v/libpd_wrapper" -I"$v/pure-data/src"
  -D_WASI_EMULATED_PROCESS_CLOCKS -D_WASI_EMULATED_SIGNAL -D_WASI_EMULATED_GETPID -D_WASI_EMULATED_MMAN
  -DPD=1 -DPD_INTERNAL=1 -DUSEAPI_DUMMY=1 -DPDINSTANCE=1 -DPDTHREADS=1 -DLIBPD_NO_NUMERIC=1
  -DHAVE_UNISTD_H=1 -DHAVE_ALLOCA_H=1 -DHAVE_ENDIAN_H=1)
srcs=()
for f in "$v"/pure-data/src/*.c; do
  [ "$(basename "$f")" = m_memory.c ] || srcs+=("$f") # csrc/ripple_memory.c takes its place
done
for x in bob~ bonk~ choice fiddle~ loop~ lrshift~ pique sigmund~; do srcs+=("$v/pure-data/extra/$x/$x.c"); done
srcs+=("$v"/libpd_wrapper/{z_libpd,z_hooks,x_libpdreceive,s_libpdmidi}.c "$pd/csrc/ripple_pd.c" "$pd/csrc/ripple_memory.c")
objs=()
pids=()
for f in "${srcs[@]}"; do
  o="$obj/$(basename "$f" .c).o"
  objs+=("$o")
  # Only what changed (or its build settings: this script) is compiled again.
  if [ ! -e "$o" ] || [ "$f" -nt "$o" ] || [ "$0" -nt "$o" ] || [ -n "$(find "$pd/csrc" -newer "$o" -name '*.h' | head -1)" ]; then
    "$CC" "${flags[@]}" -c "$f" -o "$o" &
    pids+=($!)
    if [ "${#pids[@]}" -ge "$(nproc 2>/dev/null || echo 4)" ]; then wait "${pids[0]}"; pids=("${pids[@]:1}"); fi
  fi
done
for p in "${pids[@]}"; do wait "$p"; done
exports=(malloc free _initialize)
for f in init new open close symbol clear_log log_take tick float midi_in midi_out allocations defer_frees free_deferred; do exports+=("rpd_$f"); done
"$LD" --no-entry --gc-sections --strip-all -O2 -o "$out" "$lib/crt1-reactor.o" "${objs[@]}" -L"$lib" -lc -lm \
  -lwasi-emulated-signal -lwasi-emulated-process-clocks -lwasi-emulated-getpid -lwasi-emulated-mman "$builtins" \
  $(printf -- '--export=%s ' "${exports[@]}")
echo "Built app/web/ripple_pd.wasm ($(wc -c < "$out") bytes)"
