# Ripple Lite

A DAW built to Ableton's standard: a Rust audio engine that runs natively on Windows (ASIO) and as
WebAssembly in the browser, with Ripple Flowstate (the songwriting workspace in the `DAW` repo)
sharing its song format.

**Status: M0, the engine spike.** The engine plays many tracks of clips with gain, pan, mute,
solo, fades and meters, never touching the allocator on the audio thread.

## Try it

**Windows, through your audio interface (ASIO):** download `ripple-host-windows` from the latest
CI run's artifacts, then in a terminal:

```
ripple-host devices
ripple-host play --demo 32 --buffer 128          32 tracks of test tones
ripple-host play --buffer 64 vocals.wav guitar.wav   48 kHz WAV files, one per track
```

It prints the engine's share of each audio callback and any late callbacks once a second.

**Browser:** `scripts/serve-web.sh`, then open http://localhost:8000 in Chrome.

## Build

```
cd engine
cargo test --workspace                       # includes the no-allocation check
cargo test --release -p ripple-engine        # adds the speed gate
cargo run --release -p ripple-engine --example bench
cargo build --release -p ripple-host --features asio   # Windows; needs Visual Studio and LLVM
```

See `CLAUDE.md` for the standard setup and the rules.
